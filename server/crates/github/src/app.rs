use std::{fmt, time::Duration};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use reqwest::{
    Client, StatusCode,
    header::{ACCEPT, USER_AGENT},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{GitHubError, api, keyring::Keyring};

const TIMEOUT: Duration = Duration::from_secs(20);
const LONGEST_OWNER: usize = 39;
const NO_CODE: &str = "0";
const WANTED: [(&str, &str, &str); 6] = [
    ("contents", "write", "Contents 读写"),
    ("issues", "write", "Issues 读写"),
    ("pull_requests", "write", "Pull requests 读写"),
    ("checks", "read", "Checks 只读"),
    ("statuses", "read", "Commit statuses 只读"),
    ("actions", "read", "Actions 只读"),
];

pub struct Recipe<'a> {
    pub web: &'a str,
    pub address: &'a str,
    pub name: &'a str,
    pub owner: Option<&'a str>,
    pub state: &'a str,
}

#[derive(Clone)]
pub struct Made {
    pub id: String,
    pub key: String,
    pub login_id: String,
    pub login_secret: String,
}

pub struct Existing<'a> {
    pub base: &'a str,
    pub web: &'a str,
    pub address: &'a str,
}

#[derive(Debug, thiserror::Error)]
pub enum Unfit {
    #[error("私钥看不懂。要用 GitHub 上下载的那个 .pem 文件，从头到尾都要")]
    Key,
    #[error("GitHub 上没有这个 Client ID。它是 Iv 开头的那一串，不是 App ID")]
    Id,
    #[error("client secret 不对，或者在 GitHub 上删掉了")]
    Secret,
    #[error("这个 App 没写工厂的回调地址。去 GitHub 上把 {0} 加进 Callback URL")]
    Callback(String),
    #[error("私钥不是这个 App 的，或者在 GitHub 上删掉了")]
    Pair,
    #[error("这个 App 还缺权限：{0}。去 GitHub 上补好再来")]
    Permissions(String),
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

#[derive(Deserialize)]
struct Answered {
    error: Option<String>,
}

#[derive(Deserialize)]
struct Converted {
    id: u64,
    client_id: String,
    client_secret: String,
    pem: String,
}

impl fmt::Debug for Made {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.id)
    }
}

impl Recipe<'_> {
    pub fn page(&self) -> Option<String> {
        let plain = |name: &&str| {
            (1..=LONGEST_OWNER).contains(&name.len())
                && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        };
        let whose = match self.owner {
            None => String::new(),
            Some(owner) => format!("/organizations/{}", Some(owner).filter(plain)?),
        };
        Some(format!("{}{whose}/settings/apps/new?state={}", self.web, self.state))
    }

    pub fn manifest(&self) -> String {
        let wanted = WANTED.map(|(name, level, _)| (name.to_owned(), Value::from(level)));
        let mut permissions: Map<String, Value> = wanted.into_iter().collect();
        permissions.insert("metadata".to_owned(), "read".into());
        json!({
            "name": self.name,
            "url": self.address,
            "redirect_url": format!("{}/install/app", self.address),
            "callback_urls": [format!("{}/login/callback", self.address)],
            "hook_attributes": { "url": format!("{}/healthz", self.address), "active": false },
            "public": true,
            "default_events": [],
            "default_permissions": permissions,
        })
        .to_string()
    }
}

impl Existing<'_> {
    pub async fn check(&self, app: &Made) -> Result<(), Unfit> {
        let keyring = Keyring::app(app.id.clone(), &app.key, self.base.to_owned()).map_err(|_| Unfit::Key)?;
        self.check_login(app).await?;
        let about = match keyring.about().await {
            Err(GitHubError::Unauthorized) => return Err(Unfit::Pair),
            about => about?.ok_or(Unfit::Pair)?,
        };
        let has = |name: &str, level: &str| {
            about.permissions.get(name).is_some_and(|given| given == level || given == "write")
        };
        let missing = WANTED.iter().filter(|(name, level, _)| !has(name, level));
        let missing: Vec<_> = missing.map(|(_, _, shown)| *shown).collect();
        if missing.is_empty() { Ok(()) } else { Err(Unfit::Permissions(missing.join("、"))) }
    }

    async fn check_login(&self, app: &Made) -> Result<(), Unfit> {
        let back = format!("{}/login/callback", self.address);
        let asked = json!({
            "client_id": app.login_id,
            "client_secret": app.login_secret,
            "code": NO_CODE,
            "redirect_uri": back,
        });
        let http = Client::builder().timeout(TIMEOUT).build().map_err(GitHubError::from)?;
        let request = http.post(format!("{}/login/oauth/access_token", self.web)).json(&asked);
        let reply = request.header(USER_AGENT, "a3-118").header(ACCEPT, "application/json").send().await;
        let reply = reply.map_err(GitHubError::from)?;
        if reply.status() == StatusCode::NOT_FOUND {
            return Err(Unfit::Id);
        }
        let Answered { error } = api::read(api::accepted(reply).await?).await?;
        match error.as_deref() {
            Some("incorrect_client_credentials") => Err(Unfit::Secret),
            Some("redirect_uri_mismatch") => Err(Unfit::Callback(back)),
            _ => Ok(()),
        }
    }
}

impl Made {
    pub fn already(client_id: &str, client_secret: &str, pem: &str) -> Self {
        Self {
            id: client_id.trim().to_owned(),
            key: BASE64_STANDARD.encode(pem.trim()),
            login_id: client_id.trim().to_owned(),
            login_secret: client_secret.trim().to_owned(),
        }
    }

    pub async fn claim(base: &str, code: &str) -> Result<Self, GitHubError> {
        if code.is_empty() || !code.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
            return Err(GitHubError::Unauthorized);
        }
        let http = Client::builder().timeout(TIMEOUT).build()?;
        let request = http.post(format!("{base}/app-manifests/{code}/conversions"));
        let request = request.header(USER_AGENT, "a3-118").header(ACCEPT, "application/vnd.github+json");
        let Converted { id, client_id, client_secret, pem } =
            api::read(api::accepted(request.send().await?).await?).await?;
        Ok(Self {
            id: id.to_string(),
            key: BASE64_STANDARD.encode(pem),
            login_id: client_id,
            login_secret: client_secret,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Recipe;

    #[test]
    fn an_app_is_made_under_a_person_or_an_organisation() {
        let recipe = Recipe {
            web: "https://github.com",
            address: "https://a3-118.example.com",
            name: "a3-118-7",
            owner: None,
            state: "abc",
        };
        assert_eq!(recipe.page().as_deref(), Some("https://github.com/settings/apps/new?state=abc"));
        let theirs = Recipe { owner: Some("some-org"), ..recipe };
        let page = "https://github.com/organizations/some-org/settings/apps/new?state=abc";
        assert_eq!(theirs.page().as_deref(), Some(page));
        let manifest = theirs.manifest();
        assert!(manifest.contains("https://a3-118.example.com/login/callback"), "{manifest}");
        assert!(manifest.contains(r#""pull_requests":"write""#) && manifest.contains(r#""metadata":"read""#));
        for owner in ["", "a/b", "a b", "../x"] {
            assert_eq!(Recipe { owner: Some(owner), ..theirs }.page(), None, "{owner}");
        }
    }
}
