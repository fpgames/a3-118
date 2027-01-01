use std::{
    collections::BTreeMap,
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
    remarks: Arc<Mutex<Vec<Value>>>,
    tidied: Arc<Mutex<Vec<Value>>>,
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
        let asked = work.get("text").and_then(Value::as_str).unwrap_or_default();
        let order: String =
            asked.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
        let pull = format!("## 做了什么\n\n一盏灯\n\nCloses #{order}");
        body.as_object_mut().unwrap().insert("pull".to_owned(), pull.into());
    }
    body
}

fn listed(provider: (&str, &str), engines: &[(&str, &str)], names: &[(&str, &str, &str)]) -> Vec<Value> {
    let ((provider, provider_name), mut models) = (provider, Vec::new());
    for (id, name, about) in names {
        for (engine, engine_name) in engines {
            let efforts = ["low", "medium", "high"].map(|id| json!({ "id": id, "name": id }));
            models.push(json!({
                "id": id, "name": name, "about": about, "engine": engine, "engine_name": engine_name,
                "provider": provider, "provider_name": provider_name, "efforts": efforts,
                "permissions": ["ask", "auto", "bypassPermissions"],
                "usual_effort": "medium", "speeds": ["on"], "shown": !name.contains("旧"),
            }));
        }
    }
    models
}

pub fn catalog() -> Value {
    let engines = [("claude_code", "Claude Code"), ("codex", "Codex"), ("pi", "Pi")];
    let team = listed(
        ("team", "团队共用"),
        &engines,
        &[
            ("north/large", "North 大号", "想得最久，适合拆需求和做检查"),
            ("north/small", "North 小号", "快，适合改字和整理"),
            ("river/fast", "River 快版", "出东西快"),
            ("river/old", "River 旧版", "留着对比"),
        ],
    );
    let own = listed(("own-key", "自己的密钥"), &engines[1..2], &[("coast-2", "Coast 2", "写代码顺手")]);
    let studio = listed(("studio", "画室"), &engines[..1], &[("north/large", "North 大号", "")]);
    let shared = listed(("coast", "Coast"), &engines[1..], &[("coast-3", "Coast 3", "刚出的")]);
    let place = |kind: &str, name: &str, device: Option<&str>, models: Vec<Value>| json!({ "kind": kind, "name": name, "device": device, "models": models });
    let liked = |provider: &str, model: &str, engine: &str| json!({ "provider": provider, "model": model, "engine": engine, "fast": "off" });
    let away = json!({
        "kind": "computer", "name": "客厅那台", "device": "device-2", "problem": "不在线", "models": [],
    });
    json!({
        "places": [
            place("own", "这台电脑", None, team.into_iter().chain(own).collect()),
            place("computer", "画室那台", Some("device-1"), studio),
            away,
            place("computer", "书房那台", Some("device-3"), Vec::new()),
            place("share", "Coast · 小林分享", Some("share:1"), shared),
        ],
        "groups": [{ "id": "group-1", "name": "省着用" }],
        "favorites": [liked("team", "north/large", "claude_code")],
        "recents": [liked("own-key", "coast-2", "codex"), liked("team", "river/fast", "pi")],
    })
}

impl Machine {
    pub fn start(server: &str, token: &str, script: Script) -> Self {
        Self::versioned(server, token, script, "0.5.0")
    }

    pub fn versioned(server: &str, token: &str, script: Script, version: &'static str) -> Self {
        let (seen, replies) = (Arc::<Mutex<Vec<Value>>>::default(), Arc::<Mutex<Vec<Value>>>::default());
        let (server, token) = (server.to_owned(), token.to_owned());
        let remarks = Arc::<Mutex<Vec<Value>>>::default();
        let (works, tidied) = (Mutex::default(), Arc::<Mutex<Vec<Value>>>::default());
        let hands = Hands {
            version,
            server,
            token,
            script,
            seen: seen.clone(),
            replies: replies.clone(),
            remarks: remarks.clone(),
            works,
            tidied: tidied.clone(),
        };
        Self { seen, replies, remarks, tidied, task: tokio::spawn(hands.work()) }
    }

    pub fn diligent(server: &str, token: &str) -> Self {
        Self::start(server, token, Arc::new(|work| vec![delivered(work, "passed", "做好了")]))
    }

    pub fn seen(&self) -> Vec<Value> {
        self.seen.lock().unwrap().clone()
    }

    pub fn tidied(&self) -> Vec<Value> {
        self.tidied.lock().unwrap().clone()
    }

    pub fn remarks(&self) -> Vec<Value> {
        self.remarks.lock().unwrap().clone()
    }

    pub fn replies(&self) -> Vec<Value> {
        self.replies.lock().unwrap().clone()
    }
}

struct Hands {
    version: &'static str,
    server: String,
    token: String,
    script: Script,
    seen: Arc<Mutex<Vec<Value>>>,
    replies: Arc<Mutex<Vec<Value>>>,
    remarks: Arc<Mutex<Vec<Value>>>,
    works: Mutex<BTreeMap<String, Value>>,
    tidied: Arc<Mutex<Vec<Value>>>,
}

impl Hands {
    async fn work(self) {
        let http = reqwest::Client::new();
        loop {
            sleep(BREATH).await;
            let request = http
                .get(format!("{}/v1/work?version={}", self.server, self.version))
                .bearer_auth(&self.token);
            let Ok(reply) = request.send().await else { continue };
            let mut parts = pin!(reply.bytes_stream());
            let mut heard = Vec::new();
            while let Some(Ok(part)) = parts.next().await {
                heard.extend_from_slice(&part);
                while let Some(end) = heard.windows(2).position(|pair| pair == b"\n\n") {
                    let rest = heard.split_off(end + 2);
                    let block = String::from_utf8(std::mem::replace(&mut heard, rest)).unwrap();
                    let field = |name: &str| block.lines().find_map(|line| line.strip_prefix(name));
                    let event = field("event: ").unwrap_or_default().to_owned();
                    let data = serde_json::from_str(field("data: ").unwrap_or("null")).unwrap_or_default();
                    match event.as_str() {
                        "work" => self.answer(&http, data).await,
                        "hello" => self.prepare(&http, &data).await,
                        "look" => self.look(&http, &data).await,
                        "reply" => self.hear(&http, data).await,
                        "remark" => self.nudge(&http, data).await,
                        "tidy" => self.tidy(&http, data).await,
                        _ => {}
                    }
                }
            }
        }
    }

    async fn prepare(&self, http: &reqwest::Client, hello: &Value) {
        for link in hello.get("repos").and_then(Value::as_array).into_iter().flatten() {
            let repo = link.get("repo").and_then(Value::as_str).unwrap();
            let url = format!("{}/v1/project?repo={repo}", self.server);
            drop(http.post(url).bearer_auth(&self.token).json(&json!({ "kind": "ready" })).send().await);
        }
    }

    async fn tidy(&self, http: &reqwest::Client, asked: Value) {
        let run = asked.get("run").and_then(Value::as_str).unwrap().to_owned();
        self.tidied.lock().unwrap().push(asked);
        let url = format!("{}/v1/runs/{run}/tidied", self.server);
        drop(http.post(url).bearer_auth(&self.token).send().await);
    }

    async fn nudge(&self, http: &reqwest::Client, remark: Value) {
        let run = remark.get("run").and_then(Value::as_str).unwrap().to_owned();
        let number = remark.get("number").and_then(Value::as_u64).unwrap();
        self.remarks.lock().unwrap().push(remark);
        let url = format!("{}/v1/runs/{run}/remarks/{number}", self.server);
        drop(http.post(url).bearer_auth(&self.token).send().await);
    }

    async fn look(&self, http: &reqwest::Client, asked: &Value) {
        let look = asked.get("look").and_then(Value::as_str).unwrap();
        let url = format!("{}/v1/looks/{look}", self.server);
        drop(http.post(url).bearer_auth(&self.token).json(&catalog()).send().await);
    }

    async fn answer(&self, http: &reqwest::Client, work: Value) {
        let run = work.get("run").and_then(Value::as_str).unwrap().to_owned();
        let fallback = if work.get("review") == Some(&json!(true)) {
            format!("review-{run}")
        } else {
            "s-main".to_owned()
        };
        let main = work.get("session").and_then(Value::as_str).unwrap_or(&fallback).to_owned();
        self.seen.lock().unwrap().push(work.clone());
        let post = |path: &str, body: &Value| {
            let url = format!("{}/v1/runs/{run}/{path}", self.server);
            http.post(url).bearer_auth(&self.token).json(body).send()
        };
        self.works.lock().unwrap().insert(run.clone(), work.clone());
        let bodies = (self.script)(&work);
        let opened = bodies.first().and_then(|body| body.get("kind")) != Some(&json!("unfit"));
        if opened && post("session", &json!({ "session": main })).await.is_err() {
            return;
        }
        self.hand_in(http, &run, bodies).await;
    }

    async fn hand_in(&self, http: &reqwest::Client, run: &str, bodies: Vec<Value>) {
        for body in bodies {
            let asks = body.get("question").is_some();
            let url = format!("{}/v1/runs/{run}/{}", self.server, if asks { "question" } else { "result" });
            let Ok(reply) = http.post(url).bearer_auth(&self.token).json(&body).send().await else { return };
            let accepted = reply.status().is_success();
            let reply = reply.json().await.unwrap_or_default();
            self.replies.lock().unwrap().push(reply);
            if accepted && !asks {
                return;
            }
        }
    }

    async fn hear(&self, http: &reqwest::Client, reply: Value) {
        let run = reply.get("run").and_then(Value::as_str).unwrap().to_owned();
        let number = reply.get("number").and_then(Value::as_u64).unwrap();
        let Some(mut work) = self.works.lock().unwrap().get(&run).cloned() else { return };
        work.as_object_mut().unwrap().insert("reply".to_owned(), reply);
        self.seen.lock().unwrap().push(work.clone());
        let bodies = (self.script)(&work);
        if bodies.is_empty() {
            return;
        }
        let url = format!("{}/v1/runs/{run}/replies/{number}", self.server);
        if http.post(url).bearer_auth(&self.token).send().await.is_ok() {
            self.hand_in(http, &run, bodies).await;
        }
    }
}
