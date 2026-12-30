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

pub type Script = Arc<dyn Fn(&Value) -> Vec<Value> + Send + Sync>;

pub fn delivered(work: &Value, verdict: &str, note: &str) -> Value {
    let team = work.get("team").and_then(Value::as_bool).unwrap_or_default();
    let session = if team { "s-worker" } else { "s-main" };
    let mut body = json!({ "kind": "delivered", "session": session, "verdict": verdict, "note": note });
    if !team && verdict == "passed" {
        body.as_object_mut().unwrap().insert("pull".to_owned(), "## 做了什么\n\n一盏灯".into());
    }
    body
}

impl Machine {
    pub fn start(server: &str, token: &str, script: Script) -> Self {
        let (seen, replies) = (Arc::<Mutex<Vec<Value>>>::default(), Arc::<Mutex<Vec<Value>>>::default());
        let (server, token) = (server.to_owned(), token.to_owned());
        let hands = Hands { server, token, script, seen: seen.clone(), replies: replies.clone() };
        Self { seen, replies, task: tokio::spawn(hands.work()) }
    }

    pub fn diligent(server: &str, token: &str) -> Self {
        Self::start(server, token, Arc::new(|work| vec![delivered(work, "passed", "做好了")]))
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
    script: Script,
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
        let main = work.get("session").and_then(Value::as_str).unwrap_or("s-main").to_owned();
        self.seen.lock().unwrap().push(work.clone());
        let post = |path: &str, body: &Value| {
            let url = format!("{}/v1/runs/{run}/{path}", self.server);
            http.post(url).bearer_auth(&self.token).json(body).send()
        };
        if post("session", &json!({ "session": main })).await.is_err() {
            return;
        }
        let bodies = (self.script)(&work);
        for body in bodies {
            let Ok(reply) = post("result", &body).await else { return };
            let accepted = reply.status().is_success();
            let reply = reply.json().await.unwrap_or_default();
            self.replies.lock().unwrap().push(reply);
            if accepted {
                return;
            }
        }
    }
}
