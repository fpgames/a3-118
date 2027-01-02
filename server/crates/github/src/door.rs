use std::fmt;

use a3_core::{Person, RepoId};
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::{Config, GitHubError, Stamped, Wallet, api::Api, keyring::Keyring};

const PAGE: usize = 100;
const PAGES: usize = 20;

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
    keyring: Keyring,
    wallet: Wallet,
    base: String,
    web: String,
    address: String,
    id: String,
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
struct Installed {
    installations: Vec<Place>,
}

#[derive(Deserialize)]
struct Place {
    id: u64,
}

#[derive(Deserialize)]
struct Shelf {
    repositories: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
    full_name: String,
    private: bool,
    #[serde(default)]
    permissions: Held,
}

#[derive(Default, Deserialize)]
struct Held {
    #[serde(default)]
    admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub repo: RepoId,
    pub private: bool,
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
    pub fn new(
        config: &Config,
        settings: LoginSettings,
        keeping: mpsc::UnboundedSender<Stamped>,
    ) -> Result<Self, LoginConfigError> {
        let LoginSettings { address, id, secret } = settings.clone();
        let address = address.trim_end_matches('/').to_owned();
        let host = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://127.0.0.1:"));
        if !host.is_some_and(|host| !host.is_empty() && !host.contains(['/', '?', '#', ' '])) {
            return Err(LoginConfigError::Address);
        }
        if id.is_empty() || secret.is_empty() {
            return Err(LoginConfigError::Login);
        }
        let (web, base, keyring) = (config.web.clone(), config.api.clone(), config.keyring.clone());
        let wallet = Wallet::new((web.clone(), base.clone()), settings, &config.sign_key, keeping);
        let wallet = wallet.map_err(|_| LoginConfigError::Login)?;
        Ok(Self { keyring, wallet, base, web, address, id })
    }

    pub fn wallet(&self) -> Wallet {
        self.wallet.clone()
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
        self.wallet.enter(code).await
    }

    fn at(&self, repo: &RepoId) -> Result<Api, GitHubError> {
        Api::repo(self.base.clone(), self.keyring.clone(), repo.clone())
    }

    pub async fn knows(&self, person: &Person) -> bool {
        !self.keyring.is_app() || self.wallet.author(person).await.is_some()
    }

    pub async fn more(&self) -> Result<Option<String>, GitHubError> {
        Ok(self.keyring.page().await?.map(|page| format!("{page}/installations/new")))
    }

    pub async fn offers(&self, person: &Person) -> Result<Vec<Offer>, GitHubError> {
        let Some(theirs) = self.wallet.voice(person).await? else { return Ok(Vec::new()) };
        let installed: Option<Installed> = theirs.get("/user/installations?per_page=100").await?;
        let mut offers = Vec::new();
        for Place { id } in installed.into_iter().flat_map(|installed| installed.installations) {
            for page in 1..=PAGES {
                let path = format!("/user/installations/{id}/repositories?per_page={PAGE}&page={page}");
                let found: Option<Shelf> = theirs.get(&path).await?;
                let listed = found.map(|shelf| shelf.repositories).unwrap_or_default();
                let last = listed.len() < PAGE;
                let mine = listed.into_iter().filter(|listed| listed.permissions.admin);
                offers.extend(mine.filter_map(|Listed { full_name, private, .. }| {
                    Some(Offer { repo: RepoId::parse(&full_name).ok()?, private })
                }));
                if last {
                    break;
                }
            }
        }
        offers.sort_by_cached_key(|offer| offer.repo.as_str().to_ascii_lowercase());
        Ok(offers)
    }

    pub async fn find(&self, repo: &RepoId) -> Result<Option<RepoId>, GitHubError> {
        let found: Option<Known> = match self.at(repo)?.get(&format!("/repos/{repo}")).await {
            Err(GitHubError::Refused { status: 404, .. }) => return Ok(None),
            found => found?,
        };
        let found = found.filter(|found| self.keyring.is_app() || found.permissions.push);
        found
            .map(|found| RepoId::parse(&found.full_name))
            .transpose()
            .map_err(|_| GitHubError::Unreadable("项目名"))
    }

    pub async fn role(&self, repo: &RepoId, person: &Person) -> Result<Option<Role>, GitHubError> {
        let path = format!("/repos/{repo}/collaborators/{person}/permission");
        let found: Option<Permission> = self.at(repo)?.get(&path).await?;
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
