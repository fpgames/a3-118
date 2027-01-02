use std::time::Duration;

use a3_gateway::Secret;
use a3_protocol::{
    CommandOrder, EventView, Failure, FileLink, InstallCode, MachineView, OrderView, PlaceOrder, ResultReply,
    RoundView, RunState, RunView, Say, SayReply, Shop,
};
use serde::{Serialize, de::DeserializeOwned};
use tokio::time::{Instant, sleep};

const TIMEOUT: Duration = Duration::from_secs(20);
const PLACE_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(500);

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("连不上 Server：{0}")]
    Network(#[from] reqwest::Error),
    #[error("Server 不同意：{0}")]
    Refused(String),
    #[error("{0} 等到时间了还没有回答，稍后用 show 再看")]
    TooSlow(String),
}

pub struct Client {
    http: reqwest::Client,
    server: String,
    admin: Secret,
    project: Option<String>,
}

impl Client {
    pub fn new(server: &str, admin: Secret) -> Result<Self, ClientError> {
        let http = reqwest::Client::builder().timeout(TIMEOUT).build()?;
        Ok(Self { http, server: server.trim_end_matches('/').to_owned(), admin, project: None })
    }

    #[must_use]
    pub fn on(self, project: Option<String>) -> Self {
        Self { project, ..self }
    }

    pub async fn say(&self, say: &Say) -> Result<String, ClientError> {
        let SayReply { run } = self.call(self.http.post(self.at("/v1/admin/say")), Some(say)).await?;
        Ok(run)
    }

    pub async fn place(&self, order: &PlaceOrder) -> Result<OrderView, ClientError> {
        self.call(self.http.post(self.within("/orders")).timeout(PLACE_TIMEOUT), Some(order)).await
    }

    pub async fn command(&self, number: u64, order: &CommandOrder) -> Result<OrderView, ClientError> {
        let path = self.within(&format!("/orders/{number}/commands"));
        self.call(self.http.post(path), Some(order)).await
    }

    pub async fn events(&self, number: u64) -> Result<Vec<EventView>, ClientError> {
        self.call(self.http.get(self.within(&format!("/orders/{number}/events"))), None::<&()>).await
    }

    pub async fn shop(&self) -> Result<Shop, ClientError> {
        self.call(self.http.get(self.within("/shop")), None::<&()>).await
    }

    pub async fn orders(&self) -> Result<Vec<OrderView>, ClientError> {
        self.call(self.http.get(self.within("/orders")), None::<&()>).await
    }

    pub async fn order(&self, number: u64) -> Result<OrderView, ClientError> {
        self.call(self.http.get(self.within(&format!("/orders/{number}"))), None::<&()>).await
    }

    pub async fn show(&self, run: &str) -> Result<RunView, ClientError> {
        self.call(self.http.get(self.at(&format!("/v1/runs/{run}"))), None::<&()>).await
    }

    pub async fn link(&self, run: &str, number: u32) -> Result<FileLink, ClientError> {
        self.call(self.http.get(self.at(&format!("/v1/runs/{run}/files/{number}"))), None::<&()>).await
    }

    pub async fn machines(&self) -> Result<Vec<MachineView>, ClientError> {
        self.call(self.http.get(self.at("/v1/machines")), None::<&()>).await
    }

    pub async fn reset(&self) -> Result<String, ClientError> {
        let InstallCode { code } = self.call(self.http.post(self.at("/v1/admin/reset")), None::<&()>).await?;
        Ok(code)
    }

    pub async fn rounds(&self) -> Result<Vec<RoundView>, ClientError> {
        self.call(self.http.get(self.at("/v1/admin/rounds")), None::<&()>).await
    }

    pub async fn back_to(&self, round: u64) -> Result<(), ClientError> {
        let path = self.at(&format!("/v1/admin/rounds/{round}"));
        let _: ResultReply = self.call(self.http.post(path), None::<&()>).await?;
        Ok(())
    }

    pub async fn unbind(&self) -> Result<(), ClientError> {
        let _: ResultReply = self.call(self.http.post(self.at("/v1/admin/unbind")), None::<&()>).await?;
        Ok(())
    }

    pub async fn announce_plugin(&self, minimum: &str) -> Result<bool, ClientError> {
        self.call(self.http.put(self.at("/v1/admin/plugin-update")), Some(&minimum)).await
    }

    pub async fn wait(&self, run: &str, limit: Duration) -> Result<RunView, ClientError> {
        let deadline = Instant::now() + limit;
        loop {
            let view = self.show(run).await?;
            if matches!(view.state, RunState::Finished { .. }) {
                return Ok(view);
            }
            if Instant::now() >= deadline {
                return Err(ClientError::TooSlow(run.to_owned()));
            }
            sleep(POLL).await;
        }
    }

    fn within(&self, path: &str) -> String {
        let project = self.project.as_ref().map(|project| format!("/projects/{project}")).unwrap_or_default();
        self.at(&format!("/v1{project}{path}"))
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.server)
    }

    async fn call<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
        body: Option<&impl Serialize>,
    ) -> Result<T, ClientError> {
        let request = request.bearer_auth(self.admin.reveal());
        let request = if let Some(body) = body { request.json(body) } else { request };
        let response = request.send().await?;
        let status = response.status();
        if status.is_success() {
            return Ok(response.json().await?);
        }
        let message = match response.json::<Failure>().await {
            Ok(failure) => failure.message,
            Err(_) => status.to_string(),
        };
        Err(ClientError::Refused(message))
    }
}
