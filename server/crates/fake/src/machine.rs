use std::{
    pin::pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::{task::JoinHandle, time::sleep};

const BREATH: Duration = Duration::from_millis(10);

pub struct Machine {
    seen: Arc<Mutex<Vec<Value>>>,
    replies: Arc<Mutex<Vec<Value>>>,
    task: JoinHandle<()>,
}

impl Drop for Machine {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Machine {
    pub fn start(server: &str, token: &str, answers: &[&str]) -> Self {
        let (seen, replies) = (Arc::<Mutex<Vec<Value>>>::default(), Arc::<Mutex<Vec<Value>>>::default());
        let answers: Vec<_> = answers.iter().map(|answer| (*answer).to_owned()).collect();
        let hands = Hands {
            server: server.to_owned(),
            token: token.to_owned(),
            answers,
            seen: seen.clone(),
            replies: replies.clone(),
        };
        Self { seen, replies, task: tokio::spawn(hands.work()) }
    }

    pub fn seen(&self) -> Vec<Value> {
        self.seen.lock().unwrap().clone()
    }

    pub fn replies(&self) -> Vec<Value> {
        self.replies.lock().unwrap().clone()
    }
}

struct Hands {
    server: String,
    token: String,
    answers: Vec<String>,
    seen: Arc<Mutex<Vec<Value>>>,
    replies: Arc<Mutex<Vec<Value>>>,
}

impl Hands {
    async fn work(self) {
        let http = reqwest::Client::new();
        loop {
            sleep(BREATH).await;
            let request = http.get(format!("{}/v1/work", self.server)).bearer_auth(&self.token);
            let Ok(reply) = request.send().await else { continue };
            let mut parts = pin!(reply.bytes_stream());
            let mut heard = String::new();
            while let Some(Ok(part)) = parts.next().await {
                heard.push_str(str::from_utf8(&part).unwrap());
                while let Some((block, rest)) = heard.split_once("\n\n") {
                    let work = block.contains("event: work").then(|| block.to_owned());
                    heard = rest.to_owned();
                    if let Some(work) = work {
                        let data = work.lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
                        self.answer(&http, serde_json::from_str(data).unwrap()).await;
                    }
                }
            }
        }
    }

    async fn answer(&self, http: &reqwest::Client, work: Value) {
        let run = work.get("run").and_then(Value::as_str).unwrap().to_owned();
        self.seen.lock().unwrap().push(work);
        for answer in &self.answers {
            let body = json!({ "kind": "answered", "session": "s-1", "answer": answer });
            let url = format!("{}/v1/runs/{run}/result", self.server);
            let Ok(reply) = http.post(url).bearer_auth(&self.token).json(&body).send().await else { return };
            let accepted = reply.status().is_success();
            let reply = reply.json().await.unwrap_or_default();
            self.replies.lock().unwrap().push(reply);
            if accepted {
                return;
            }
        }
    }
}
