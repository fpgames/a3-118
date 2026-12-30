use std::{error::Error, time::Duration};

use reqwest::{
    Method, RequestBuilder, Response, StatusCode,
    header::{ACCEPT, HeaderMap, LINK, RETRY_AFTER, USER_AGENT},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{Leak, TemplateError};

const TIMEOUT: Duration = Duration::from_secs(20);
const JSON: &str = "application/vnd.github+json";
const RAW: &str = "application/vnd.github.raw+json";
const VERSION: (&str, &str) = ("X-GitHub-Api-Version", "2022-11-28");
const PAGE_LIMIT: usize = 1000;

#[derive(Debug, thiserror::Error)]
pub enum GitHubError {
    #[error("连不上 GitHub：{0}")]
    Network(String),
    #[error("GitHub 自己出错了，回了 {0}")]
    Down(u16),
    #[error("用得太频繁，GitHub 让等一会儿")]
    Limited { wait_s: Option<u64> },
    #[error("和别的改动撞上了")]
    Conflict,
    #[error("GitHub 的密钥不对，或者过期了")]
    Unauthorized,
    #[error("GitHub 不同意，回了 {status}：{message}")]
    Refused { status: u16, message: String },
    #[error("看不懂 GitHub 回的内容：{0}")]
    Unreadable(&'static str),
    #[error(transparent)]
    Leaked(#[from] Leak),
    #[error(transparent)]
    Template(#[from] TemplateError),
}

impl GitHubError {
    pub fn is_passing(&self) -> bool {
        match self {
            Self::Network(_) | Self::Down(_) | Self::Limited { .. } | Self::Conflict => true,
            Self::Unauthorized
            | Self::Refused { .. }
            | Self::Unreadable(_)
            | Self::Leaked(_)
            | Self::Template(_) => false,
        }
    }

    pub fn wait_s(&self) -> Option<u64> {
        if let Self::Limited { wait_s } = self { *wait_s } else { None }
    }

    pub(crate) fn is_already_there(&self) -> bool {
        matches!(self, Self::Refused { status: 422, .. })
    }
}

impl From<reqwest::Error> for GitHubError {
    fn from(error: reqwest::Error) -> Self {
        let error = error.without_url();
        let mut reason = error.to_string();
        let mut cause = error.source();
        while let Some(inner) = cause {
            reason = format!("{reason}，{inner}");
            cause = inner.source();
        }
        Self::Network(reason)
    }
}

#[derive(Deserialize)]
struct Complaint {
    message: String,
}

#[derive(Clone)]
pub(crate) struct Api {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Api {
    pub fn new(base: String, token: String) -> Result<Self, GitHubError> {
        Ok(Self { http: reqwest::Client::builder().timeout(TIMEOUT).build()?, base, token })
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<Option<T>, GitHubError> {
        let reply = self.request(Method::GET, &self.at(path)).send().await?;
        if reply.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        read(accepted(reply).await?).await.map(Some)
    }

    pub async fn text(&self, path: &str) -> Result<Option<String>, GitHubError> {
        let reply = self.request_as(RAW, Method::GET, &self.at(path)).send().await?;
        if reply.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(accepted(reply).await?.text().await?))
    }

    pub async fn list<T: DeserializeOwned>(&self, path: &str) -> Result<Vec<T>, GitHubError> {
        let mut items = Vec::new();
        let mut next = Some(self.at(path));
        for _ in 0..PAGE_LIMIT {
            let Some(page) = next.take() else { return Ok(items) };
            let reply = accepted(self.request(Method::GET, &page).send().await?).await?;
            next = next_page(reply.headers()).filter(|page| page.starts_with(&self.base));
            items.extend(read::<Vec<T>>(reply).await?);
        }
        Err(GitHubError::Unreadable("列表太长，翻不完"))
    }

    pub async fn send<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &Value,
    ) -> Result<T, GitHubError> {
        read(accepted(self.request(method, &self.at(path)).json(body).send().await?).await?).await
    }

    pub async fn remove(&self, path: &str) -> Result<(), GitHubError> {
        accepted(self.request(Method::DELETE, &self.at(path)).send().await?).await.map(|_| ())
    }

    pub async fn mutate(&self, query: &str, variables: Value) -> Result<Value, GitHubError> {
        let root = self.base.strip_suffix("/v3").unwrap_or(&self.base);
        let request = self.request(Method::POST, &format!("{root}/graphql"));
        let body = json!({ "query": query, "variables": variables });
        let reply: Value = read(accepted(request.json(&body).send().await?).await?).await?;
        let problem = reply.pointer("/errors/0");
        let part = |name: &str| problem.and_then(|problem| problem.get(name)).and_then(Value::as_str);
        match (problem, part("type")) {
            (None, _) => Ok(reply),
            (Some(_), Some("RATE_LIMITED")) => Err(GitHubError::Limited { wait_s: None }),
            (Some(_), _) => {
                let message = part("message").unwrap_or("没有写原因").to_owned();
                Err(GitHubError::Refused { status: 200, message })
            }
        }
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn request(&self, method: Method, url: &str) -> RequestBuilder {
        self.request_as(JSON, method, url)
    }

    fn request_as(&self, accept: &str, method: Method, url: &str) -> RequestBuilder {
        let (name, value) = VERSION;
        let request = self.http.request(method, url).bearer_auth(&self.token);
        request.header(USER_AGENT, "a3-118").header(ACCEPT, accept).header(name, value)
    }
}

async fn read<T: DeserializeOwned>(reply: Response) -> Result<T, GitHubError> {
    let bytes = reply.bytes().await?;
    serde_json::from_slice(&bytes).map_err(|_| GitHubError::Unreadable("字段对不上"))
}

async fn accepted(reply: Response) -> Result<Response, GitHubError> {
    let status = reply.status();
    if status.is_success() {
        return Ok(reply);
    }
    let headers = reply.headers();
    let number = |name: &str| headers.get(name)?.to_str().ok()?.parse::<u64>().ok();
    let (wait_s, left) = (number(RETRY_AFTER.as_str()), number("x-ratelimit-remaining"));
    let message = reply.json::<Complaint>().await.map(|complaint| complaint.message).unwrap_or_default();
    let limited = wait_s.is_some() || left == Some(0) || message.contains("rate limit");
    Err(match status {
        StatusCode::UNAUTHORIZED => GitHubError::Unauthorized,
        StatusCode::TOO_MANY_REQUESTS => GitHubError::Limited { wait_s },
        StatusCode::FORBIDDEN if limited => GitHubError::Limited { wait_s },
        StatusCode::CONFLICT => GitHubError::Conflict,
        other if other.is_server_error() => GitHubError::Down(other.as_u16()),
        other => GitHubError::Refused { status: other.as_u16(), message },
    })
}

fn next_page(headers: &HeaderMap) -> Option<String> {
    let links = headers.get(LINK)?.to_str().ok()?;
    links.split(',').find_map(|link| {
        let (url, kind) = link.split_once(';')?;
        let url = url.trim().strip_prefix('<')?.strip_suffix('>')?;
        kind.contains("rel=\"next\"").then(|| url.to_owned())
    })
}
