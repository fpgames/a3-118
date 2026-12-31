use std::time::Duration;

use a3_core::RepoId;
use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::{
    Body, Client, Response, Url,
    header::{ACCEPT, AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE, USER_AGENT},
};

use crate::{Config, GitHubError, keyring::Keyring};

const CONNECT_LIMIT: Duration = Duration::from_secs(20);
const SILENCE_LIMIT: Duration = Duration::from_secs(120);
const READ: &str = "git-upload-pack";
const PROTOCOL: &str = "git-protocol";

#[derive(Debug, Default)]
pub struct Heading {
    pub protocol: Option<String>,
    pub encoding: Option<String>,
}

#[derive(Clone)]
pub struct Mirror {
    http: Client,
    base: String,
    keyring: Keyring,
    repo: RepoId,
}

impl Mirror {
    pub fn new(config: &Config) -> Result<Self, GitHubError> {
        let http = Client::builder().connect_timeout(CONNECT_LIMIT).read_timeout(SILENCE_LIMIT).build()?;
        let base = format!("{}/{}.git", config.web, config.repo);
        Ok(Self { http, base, keyring: config.keyring.clone(), repo: config.repo.clone() })
    }

    pub async fn branches(&self, heading: Heading) -> Result<Response, GitHubError> {
        let url = Url::parse_with_params(&format!("{}/info/refs", self.base), [("service", READ)]);
        let url = url.map_err(|_| GitHubError::Unreadable("仓库的地址"))?;
        self.send(self.http.get(url), heading).await
    }

    pub async fn objects(&self, heading: Heading, wanted: Body) -> Result<Response, GitHubError> {
        let request = self.http.post(format!("{}/{READ}", self.base)).body(wanted);
        let request = request
            .header(CONTENT_TYPE, format!("application/x-{READ}-request"))
            .header(ACCEPT, format!("application/x-{READ}-result"));
        self.send(request, heading).await
    }

    async fn send(
        &self,
        request: reqwest::RequestBuilder,
        Heading { protocol, encoding }: Heading,
    ) -> Result<Response, GitHubError> {
        let token = self.keyring.token(&self.repo).await?;
        let pass = format!("Basic {}", BASE64_STANDARD.encode(format!("x-access-token:{token}")));
        let mut request = request.header(AUTHORIZATION, pass).header(USER_AGENT, "git/a3-118");
        if let Some(protocol) = protocol {
            request = request.header(PROTOCOL, protocol);
        }
        if let Some(encoding) = encoding {
            request = request.header(CONTENT_ENCODING, encoding);
        }
        let reply = request.send().await?;
        let status = reply.status();
        if status.is_success() {
            return Ok(reply);
        }
        Err(match status.as_u16() {
            401 => {
                self.keyring.renew(&self.repo, &token).await;
                GitHubError::Unauthorized
            }
            code @ 500.. => GitHubError::Down(code),
            status => GitHubError::Refused { status, message: "代码拉不下来".to_owned() },
        })
    }
}
