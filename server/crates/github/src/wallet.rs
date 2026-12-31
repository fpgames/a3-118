use std::{
    collections::BTreeMap,
    fmt,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use a3_core::Person;
use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Client, header::ACCEPT};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use tokio::sync::{Mutex, mpsc};
use tracing::warn;

use crate::{GitHubError, LoginSettings, api::Api};

const TIMEOUT: Duration = Duration::from_secs(20);
const EARLY_MS: u64 = 5 * 60_000;
const FOR_APPS: &str = "ghu_";

#[derive(Clone, Serialize, Deserialize)]
struct Pass {
    id: u64,
    name: String,
    access: String,
    until_ms: Option<u64>,
    refresh: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub email: String,
}

pub type Stamped = (Person, Option<String>);

#[derive(Clone)]
pub struct Wallet {
    http: Client,
    web: String,
    base: String,
    id: String,
    secret: String,
    lock: Arc<RandomizedNonceKey>,
    known: Arc<Mutex<BTreeMap<String, Pass>>>,
    keeping: mpsc::UnboundedSender<Stamped>,
}

#[derive(Deserialize)]
struct Granted {
    access_token: Option<String>,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct Who {
    login: String,
    id: u64,
}

impl fmt::Debug for Wallet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Wallet")
    }
}

impl Wallet {
    pub(crate) fn new(
        (web, base): (String, String),
        settings: LoginSettings,
        sign_key: &str,
        keeping: mpsc::UnboundedSender<Stamped>,
    ) -> Result<Self, GitHubError> {
        let mut mac = Hmac::<Sha256>::new_from_slice(sign_key.as_bytes()).expect("HMAC 的钥匙多长都行");
        mac.update(b"a3-118 people");
        let lock = RandomizedNonceKey::new(&AES_256_GCM, &mac.finalize().into_bytes());
        let lock = Arc::new(lock.map_err(|_| GitHubError::Unreadable("锁登录凭据的钥匙不对"))?);
        let http = Client::builder().timeout(TIMEOUT).build()?;
        let LoginSettings { address: _, id, secret } = settings;
        Ok(Self { http, web, base, id, secret, lock, known: Arc::default(), keeping })
    }

    pub async fn recall(&self, kept: impl IntoIterator<Item = (Person, String)>) {
        let mut known = self.known.lock().await;
        for (person, sealed) in kept {
            if let Some(pass) = self.open(&person, &sealed) {
                known.insert(place(&person), pass);
            } else {
                warn!(%person, "存着的登录凭据打不开，要重新登录一次");
            }
        }
    }

    pub(crate) async fn enter(&self, code: &str) -> Result<Person, GitHubError> {
        let granted = self.grant(json!({ "code": code })).await?;
        let token = granted.access_token.clone().ok_or(GitHubError::Unauthorized)?;
        let theirs = Api::person(self.base.clone(), token)?;
        let Who { login, id } = theirs.get("/user").await?.ok_or(GitHubError::Unauthorized)?;
        let person = Person::parse(&login).map_err(|_| GitHubError::Unreadable("用户名"))?;
        if let Some(pass) = pass(id, login, granted) {
            let mut known = self.known.lock().await;
            self.keep(&person, Some(&pass));
            known.insert(place(&person), pass);
        }
        Ok(person)
    }

    pub async fn author(&self, person: &Person) -> Option<Author> {
        let known = self.known.lock().await;
        let Pass { id, name, .. } = known.get(&place(person))?;
        Some(Author { name: name.clone(), email: format!("{id}+{name}@users.noreply.github.com") })
    }

    pub(crate) async fn voice(&self, person: &Person) -> Result<Option<Api>, GitHubError> {
        let token = self.token(person).await?;
        token.map(|token| Api::person(self.base.clone(), token)).transpose()
    }

    pub(crate) async fn token(&self, person: &Person) -> Result<Option<String>, GitHubError> {
        let mut known = self.known.lock().await;
        let Some(pass) = known.get(&place(person)) else { return Ok(None) };
        if pass.until_ms.is_none_or(|until_ms| now_ms() + EARLY_MS < until_ms) {
            return Ok(Some(pass.access.clone()));
        }
        let Pass { id, name, refresh, .. } = pass.clone();
        let renewed = match refresh {
            Some(refresh) => {
                let asked = json!({ "grant_type": "refresh_token", "refresh_token": refresh });
                self::pass(id, name, self.grant(asked).await?)
            }
            None => None,
        };
        self.keep(person, renewed.as_ref());
        let Some(renewed) = renewed else {
            warn!(%person, "登录凭据过期了，先用工厂的名义写，等再登录一次");
            known.remove(&place(person));
            return Ok(None);
        };
        let access = renewed.access.clone();
        known.insert(place(person), renewed);
        Ok(Some(access))
    }

    pub(crate) async fn forget(&self, person: &Person) {
        if self.known.lock().await.remove(&place(person)).is_some() {
            self.keep(person, None);
        }
    }

    async fn grant(&self, asked: serde_json::Value) -> Result<Granted, GitHubError> {
        let mut body = json!({ "client_id": self.id, "client_secret": self.secret });
        if let (Some(body), Some(asked)) = (body.as_object_mut(), asked.as_object()) {
            body.extend(asked.clone());
        }
        let request = self.http.post(format!("{}/login/oauth/access_token", self.web)).json(&body);
        let reply = request.header(ACCEPT, "application/json").send().await?;
        if reply.status().is_server_error() {
            return Err(GitHubError::Down(reply.status().as_u16()));
        }
        reply.json().await.map_err(|_| GitHubError::Unreadable("登录的回复"))
    }

    fn keep(&self, person: &Person, pass: Option<&Pass>) {
        let sealed = pass.and_then(|pass| self.close(person, pass));
        drop(self.keeping.send((person.clone(), sealed)));
    }

    fn close(&self, person: &Person, pass: &Pass) -> Option<String> {
        let mut text = serde_json::to_vec(pass).ok()?;
        let nonce = self.lock.seal_in_place_append_tag(Aad::from(place(person)), &mut text).ok()?;
        Some(BASE64_STANDARD.encode([&nonce.as_ref()[..], &text].concat()))
    }

    fn open(&self, person: &Person, sealed: &str) -> Option<Pass> {
        let mut all = BASE64_STANDARD.decode(sealed).ok()?;
        let mut text = all.split_off(NONCE_LEN.min(all.len()));
        let nonce = Nonce::try_assume_unique_for_key(&all).ok()?;
        let text = self.lock.open_in_place(nonce, Aad::from(place(person)), &mut text).ok()?;
        serde_json::from_slice(text).ok()
    }
}

fn pass(id: u64, name: String, granted: Granted) -> Option<Pass> {
    let access = granted.access_token.filter(|token| token.starts_with(FOR_APPS))?;
    let until_ms = granted.expires_in.map(|seconds| now_ms() + seconds * 1000);
    Some(Pass { id, name, access, until_ms, refresh: granted.refresh_token })
}

fn place(person: &Person) -> String {
    person.as_str().to_ascii_lowercase()
}

fn now_ms() -> u64 {
    let passed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(passed.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use a3_core::Person;
    use tokio::sync::mpsc;

    use super::{Author, Granted, Wallet, pass};
    use crate::LoginSettings;

    fn wallet(sign_key: &str) -> Wallet {
        let (keeping, _) = mpsc::unbounded_channel();
        let site = ("https://github.com".to_owned(), "https://api.github.com".to_owned());
        Wallet::new(site, LoginSettings::default(), sign_key, keeping).unwrap()
    }

    fn granted(token: &str) -> Granted {
        let refresh_token = Some("ghr_long".to_owned());
        Granted { access_token: Some(token.to_owned()), expires_in: Some(100_000), refresh_token }
    }

    #[tokio::test]
    async fn a_kept_login_opens_only_with_the_same_key_for_the_same_person() {
        let (ours, someone) = (wallet(&"k".repeat(40)), Person::parse("Some-One").unwrap());
        assert!(pass(7, "Some-One".to_owned(), granted("gho_plain")).is_none(), "只留 App 的登录凭据");
        let kept = pass(7, "Some-One".to_owned(), granted("ghu_secret")).unwrap();
        let sealed = ours.close(&someone, &kept).unwrap();
        assert!(!sealed.contains("ghu_") && sealed != ours.close(&someone, &kept).unwrap());
        assert_eq!(ours.open(&someone, &sealed).unwrap().access, "ghu_secret");
        assert!(ours.open(&Person::parse("another").unwrap(), &sealed).is_none());
        assert!(wallet(&"x".repeat(40)).open(&someone, &sealed).is_none());
        assert!(ours.open(&someone, "").is_none() && ours.open(&someone, "AAAA").is_none());

        ours.recall([(Person::parse("some-one").unwrap(), sealed)]).await;
        let email = "7+Some-One@users.noreply.github.com".to_owned();
        assert_eq!(ours.author(&someone).await, Some(Author { name: "Some-One".to_owned(), email }));
        ours.forget(&someone).await;
        assert_eq!(ours.author(&someone).await, None);
    }
}
