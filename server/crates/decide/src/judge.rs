use std::{collections::BTreeMap, error::Error, sync::Arc, time::Duration};

use reqwest::{Client, StatusCode, header::HOST, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    Config,
    tunnel::{Tunnel, TunnelError},
};

const LONGEST: Duration = Duration::from_secs(20);
const SHOWN: usize = 200;

pub type Verdicts = BTreeMap<String, Answer>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type")]
pub enum Question {
    #[serde(rename = "noul")]
    Likely { instructions: String },
    #[serde(rename = "choice")]
    Choice { instructions: String, criteria: BTreeMap<String, String> },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type")]
pub enum Answer {
    #[serde(rename = "noul")]
    Likely { noul: f64 },
    #[serde(rename = "choice")]
    Choice { choice: String, probabilities: BTreeMap<String, f64> },
}

impl Answer {
    fn fits(&self, question: &Question) -> bool {
        let sure = |chance: &f64| (0.0..=1.0).contains(chance);
        match (self, question) {
            (Self::Likely { noul }, Question::Likely { .. }) => sure(noul),
            (Self::Choice { choice, probabilities }, Question::Choice { criteria, .. }) => {
                criteria.contains_key(choice)
                    && criteria.keys().all(|option| probabilities.get(option).is_some_and(sure))
            }
            _ => false,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DecideError {
    #[error("SSH 通道没通。{0}")]
    Tunnel(#[from] TunnelError),
    #[error("连不上决策模型：{0}")]
    Network(String),
    #[error("决策模型不认这把密钥，或者它没有权限（{0}）")]
    Unauthorized(u16),
    #[error("决策模型按地区拒绝了（451）")]
    Region,
    #[error("决策模型忙不过来，过一会儿再问（429）")]
    Busy,
    #[error("决策模型不同意，回了 {status}：{message}")]
    Refused { status: u16, message: String },
    #[error("决策模型的回答对不上问题")]
    Unreadable,
    #[error("{} 秒没问到结果", LONGEST.as_secs())]
    Slow,
}

impl From<reqwest::Error> for DecideError {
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
struct Reply {
    answers: Verdicts,
}

#[derive(Debug, Clone)]
pub struct Judge {
    config: Arc<Config>,
}

impl Judge {
    pub fn new(config: Config) -> Self {
        Self { config: Arc::new(config) }
    }

    pub fn way(&self) -> String {
        self.config.way()
    }

    pub async fn ask(
        &self,
        state: &Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<Verdicts, DecideError> {
        timeout(LONGEST, self.send(state, questions)).await.map_err(|_| DecideError::Slow)?
    }

    async fn send(
        &self,
        state: &Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<Verdicts, DecideError> {
        let Config { url, host, port, key, model, ssh } = &*self.config;
        let tunnel = match ssh {
            Some(ssh) => Some(Tunnel::open(ssh, host, *port).await?),
            None => None,
        };
        let mut address = url.clone();
        let client = Client::builder().redirect(Policy::none());
        let client = if let Some(Tunnel { entrance, .. }) = &tunnel {
            if address.set_port(Some(entrance.port())).is_err() {
                return Err(DecideError::Network("地址换不成通道的入口".to_owned()));
            }
            client.no_proxy().resolve(host, *entrance)
        } else {
            client
        };
        let body = json!({ "model": model, "state": state, "questions": questions });
        let reply = client
            .build()?
            .post(address)
            .header(HOST, self.config.authority())
            .bearer_auth(key)
            .json(&body)
            .send()
            .await?;
        let status = reply.status();
        if !status.is_success() {
            return Err(match status {
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    DecideError::Unauthorized(status.as_u16())
                }
                StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS => DecideError::Region,
                StatusCode::TOO_MANY_REQUESTS => DecideError::Busy,
                other => {
                    let message = reply.text().await.unwrap_or_default();
                    let message = message.replace(key.as_str(), "…").chars().take(SHOWN).collect();
                    DecideError::Refused { status: other.as_u16(), message }
                }
            });
        }
        let bytes = reply.bytes().await?;
        let Reply { mut answers } = serde_json::from_slice(&bytes).map_err(|_| DecideError::Unreadable)?;
        answers.retain(|name, _| questions.contains_key(name));
        let all = questions
            .iter()
            .all(|(name, question)| answers.get(name).is_some_and(|answer| answer.fits(question)));
        if all { Ok(answers) } else { Err(DecideError::Unreadable) }
    }
}
