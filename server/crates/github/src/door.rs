use std::fmt;

use a3_core::{Person, RepoId};
use reqwest::{Client, header::ACCEPT};
use serde::Deserialize;
use serde_json::json;

use crate::{Config, GitHubError, api::Api};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Writer,
    Admin,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoginConfigError {
    #[error("A3_ADDRESS 要写成 https:// 开头的网址，后面不带路径")]
    Address,
    #[error("A3_LOGIN_ID 和 A3_LOGIN_SECRET 要一起写")]
    Login,
}

#[derive(Clone, Default)]
pub struct LoginSettings {
    pub address: String,
    pub id: String,
    pub secret: String,
}

#[derive(Clone)]
pub struct Door {
    http: Client,
    api: Api,
    base: String,
    web: String,
    address: String,
    id: String,
    secret: String,
}

#[derive(Deserialize)]
struct Pass {
    access_token: Option<String>,
}

#[derive(Deserialize)]
struct Who {
    login: String,
}

#[derive(Default, Deserialize)]
struct Allowed {
    push: bool,
}

#[derive(Deserialize)]
struct Known {
    full_name: String,
    #[serde(default)]
    permissions: Allowed,
}

#[derive(Deserialize)]
struct Permission {
    permission: String,
}

impl fmt::Debug for Door {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.address)
    }
}

impl Door {
    pub fn new(config: &Config, settings: LoginSettings) -> Result<Self, LoginConfigError> {
        let LoginSettings { address, id, secret } = settings;
        let address = address.trim_end_matches('/').to_owned();
        let host = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://127.0.0.1:"));
        if !host.is_some_and(|host| !host.is_empty() && !host.contains(['/', '?', '#', ' '])) {
            return Err(LoginConfigError::Address);
        }
        if id.is_empty() || secret.is_empty() {
            return Err(LoginConfigError::Login);
        }
        let web = config.web.clone();
        let api =
            Api::new(config.api.clone(), config.token.clone()).map_err(|_| LoginConfigError::Address)?;
        let (http, base) = (Client::new(), config.api.clone());
        Ok(Self { http, api, base, web, address, id, secret })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn way_in(&self, state: &str) -> String {
        let back = format!("{}/login/callback", self.address);
        let query = [("client_id", self.id.as_str()), ("redirect_uri", &back), ("state", state)];
        let query = query.map(|(name, value)| format!("{name}={}", plain(value))).join("&");
        format!("{}/login/oauth/authorize?{query}", self.web)
    }

    pub async fn who(&self, code: &str) -> Result<Person, GitHubError> {
        let body = json!({ "client_id": self.id, "client_secret": self.secret, "code": code });
        let request = self.http.post(format!("{}/login/oauth/access_token", self.web)).json(&body);
        let reply = request.header(ACCEPT, "application/json").send().await?;
        let pass: Pass = reply.json().await.map_err(|_| GitHubError::Unreadable("登录的回复"))?;
        let token = pass.access_token.ok_or(GitHubError::Unauthorized)?;
        let theirs = Api::new(self.base.clone(), token)?;
        let who: Who = theirs.get("/user").await?.ok_or(GitHubError::Unauthorized)?;
        Person::parse(&who.login).map_err(|_| GitHubError::Unreadable("用户名"))
    }

    pub async fn find(&self, repo: &RepoId) -> Result<Option<RepoId>, GitHubError> {
        let found: Option<Known> = self.api.get(&format!("/repos/{repo}")).await?;
        let found = found.filter(|found| found.permissions.push);
        found
            .map(|found| RepoId::parse(&found.full_name))
            .transpose()
            .map_err(|_| GitHubError::Unreadable("项目名"))
    }

    pub async fn role(&self, repo: &RepoId, person: &Person) -> Result<Option<Role>, GitHubError> {
        let path = format!("/repos/{repo}/collaborators/{person}/permission");
        let found: Option<Permission> = self.api.get(&path).await?;
        Ok(match found.as_ref().map(|found| found.permission.as_str()) {
            Some("admin") => Some(Role::Admin),
            Some("write" | "maintain") => Some(Role::Writer),
            _ => None,
        })
    }
}

fn plain(text: &str) -> String {
    text.bytes().fold(String::new(), |plain, byte| {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            format!("{plain}{}", char::from(byte))
        } else {
            format!("{plain}%{byte:02X}")
        }
    })
}
