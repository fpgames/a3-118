use std::{fmt, time::Duration};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use reqwest::{
    Client,
    header::{ACCEPT, USER_AGENT},
};
use serde::Deserialize;
use serde_json::json;

use crate::{GitHubError, api};

const TIMEOUT: Duration = Duration::from_secs(20);
const LONGEST_OWNER: usize = 39;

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
        json!({
            "name": self.name,
            "url": self.address,
            "redirect_url": format!("{}/install/app", self.address),
            "callback_urls": [format!("{}/login/callback", self.address)],
            "hook_attributes": { "url": format!("{}/healthz", self.address), "active": false },
            "public": true,
            "default_events": [],
            "default_permissions": {
                "metadata": "read",
                "contents": "write",
                "issues": "write",
                "pull_requests": "write",
                "checks": "read",
                "statuses": "read",
                "actions": "read",
            },
        })
        .to_string()
    }
}

impl Made {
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
        for owner in ["", "a/b", "a b", "../x"] {
            assert_eq!(Recipe { owner: Some(owner), ..theirs }.page(), None, "{owner}");
        }
    }
}
