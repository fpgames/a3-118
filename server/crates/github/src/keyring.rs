use std::{
    collections::BTreeMap,
    fmt,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use a3_core::RepoId;
use aws_lc_rs::{rand::SystemRandom, rsa::KeyPair, signature::RSA_PKCS1_SHA256};
use base64::{
    Engine as _,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;
use tokio::{
    sync::{Mutex, OnceCell},
    time::Instant,
};

use crate::{ConfigError, GitHubError, api::Api};

const KEPT: Duration = Duration::from_mins(50);
const EARLIER_S: u64 = 60;
const LASTS_S: u64 = 8 * 60;

#[derive(Clone)]
pub(crate) struct Keyring(Arc<Source>);

enum Source {
    Fixed(String),
    App(Box<App>),
}

struct App {
    id: String,
    pair: KeyPair,
    base: String,
    known: Mutex<BTreeMap<RepoId, (String, Instant)>>,
    about: OnceCell<About>,
}

#[derive(Deserialize)]
struct Installation {
    id: u64,
}

#[derive(Clone, Deserialize)]
pub(crate) struct About {
    pub html_url: String,
    #[serde(default)]
    pub permissions: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Lent {
    token: String,
}

impl fmt::Debug for Keyring {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("***")
    }
}

impl Keyring {
    pub fn fixed(token: String) -> Self {
        Self(Arc::new(Source::Fixed(token)))
    }

    pub fn app(id: String, key: &str, base: String) -> Result<Self, ConfigError> {
        let pair = read(key).ok_or(ConfigError::AppKey)?;
        let app = App { id, pair, base, known: Mutex::default(), about: OnceCell::new() };
        Ok(Self(Arc::new(Source::App(Box::new(app)))))
    }

    pub fn is_app(&self) -> bool {
        matches!(*self.0, Source::App(_))
    }

    pub async fn page(&self) -> Result<Option<String>, GitHubError> {
        Ok(self.about().await?.map(|about| about.html_url))
    }

    pub async fn about(&self) -> Result<Option<About>, GitHubError> {
        let Source::App(app) = &*self.0 else { return Ok(None) };
        let look = async || {
            let about: Option<About> = Api::person(app.base.clone(), app.badge()?)?.get("/app").await?;
            about.ok_or(GitHubError::Unauthorized)
        };
        Ok(Some(app.about.get_or_try_init(look).await?.clone()))
    }

    pub async fn token(&self, repo: &RepoId) -> Result<String, GitHubError> {
        let app = match &*self.0 {
            Source::Fixed(token) => return Ok(token.clone()),
            Source::App(app) => app,
        };
        let mut known = app.known.lock().await;
        if let Some((token, until)) = known.get(repo)
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let token = app.borrow(repo).await?;
        known.insert(repo.clone(), (token.clone(), Instant::now() + KEPT));
        Ok(token)
    }

    pub async fn renew(&self, repo: &RepoId, stale: &str) -> bool {
        let Source::App(app) = &*self.0 else { return false };
        let mut known = app.known.lock().await;
        if known.get(repo).is_some_and(|(token, _)| token == stale) {
            known.remove(repo);
        }
        true
    }
}

impl App {
    async fn borrow(&self, repo: &RepoId) -> Result<String, GitHubError> {
        let api = Api::person(self.base.clone(), self.badge()?)?;
        let missing = || GitHubError::Refused {
            status: 404,
            message: format!("工厂的 GitHub App 没有装到 {repo} 上，去 GitHub 上勾选它"),
        };
        let found: Option<Installation> = api.get(&format!("/repos/{repo}/installation")).await?;
        let Installation { id } = found.ok_or_else(missing)?;
        let path = format!("/app/installations/{id}/access_tokens");
        let lent: Lent = api.send(Method::POST, &path, &json!({ "repositories": [repo.name()] })).await?;
        Ok(lent.token)
    }

    fn badge(&self) -> Result<String, GitHubError> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |passed| passed.as_secs());
        let part = |value: serde_json::Value| BASE64_URL_SAFE_NO_PAD.encode(value.to_string());
        let head = part(json!({ "alg": "RS256", "typ": "JWT" }));
        let claims = part(json!({ "iss": self.id, "iat": now - EARLIER_S, "exp": now + LASTS_S }));
        let signed = format!("{head}.{claims}");
        let mut sign = vec![0; self.pair.public_modulus_len()];
        let done = self.pair.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), signed.as_bytes(), &mut sign);
        done.map_err(|_| GitHubError::Unreadable("App 的私钥签不了名"))?;
        Ok(format!("{signed}.{}", BASE64_URL_SAFE_NO_PAD.encode(sign)))
    }
}

fn read(key: &str) -> Option<KeyPair> {
    let pem = String::from_utf8(BASE64_STANDARD.decode(key.trim()).ok()?).ok()?;
    let inside = pem.lines().map(str::trim).filter(|line| !line.starts_with("-----"));
    let der = BASE64_STANDARD.decode(inside.collect::<String>()).ok()?;
    KeyPair::from_der(&der).or_else(|_| KeyPair::from_pkcs8(&der)).ok()
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::{
        encoding::AsDer,
        rsa::{KeyPair, KeySize},
        signature::{KeyPair as _, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey},
    };
    use base64::{
        Engine as _,
        prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
    };
    use serde_json::Value;

    use super::{Keyring, Source};

    #[test]
    fn a_badge_is_signed_by_the_key_and_lasts_a_few_minutes() {
        let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let der = BASE64_STANDARD.encode(pair.as_der().unwrap().as_ref());
        let pem = format!("-----开头-----\n{der}\n-----结尾-----\n");
        let base = "https://api.github.com".to_owned();
        let ring = Keyring::app("Iv1".to_owned(), &BASE64_STANDARD.encode(pem), base.clone()).unwrap();
        assert_eq!(format!("{ring:?}"), "***");
        let Source::App(app) = &*ring.0 else { panic!() };
        let badge = app.badge().unwrap();
        let (signed, sign) = badge.rsplit_once('.').unwrap();
        let sign = BASE64_URL_SAFE_NO_PAD.decode(sign).unwrap();
        let public = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pair.public_key().as_ref());
        public.verify(signed.as_bytes(), &sign).unwrap();
        let claims = BASE64_URL_SAFE_NO_PAD.decode(signed.split_once('.').unwrap().1).unwrap();
        let claims: Value = serde_json::from_slice(&claims).unwrap();
        let at = |name: &str| claims.get(name).and_then(Value::as_u64).unwrap();
        assert!(at("exp") - at("iat") <= 600, "GitHub 只收十分钟以内的");
        for bad in ["", "not base64!", &BASE64_STANDARD.encode("-----开头-----\nAAAA\n")] {
            assert!(Keyring::app("Iv1".to_owned(), bad, base.clone()).is_err());
        }
    }
}
