use reqwest::Method;

use super::*;

const LUNA: &str = r#"{"engine":"codex","provider":"coast","model":"coast-3","effort":"low","fast":"off",
    "device":"share:1","name":"Coast 3","source":"Coast · 小林分享"}"#;

impl Server {
    pub(super) async fn call(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.call_as(&format!("Bearer {}", admin_token()), "", method, path, body).await
    }

    pub(super) async fn call_as(
        &self,
        bearer: &str,
        cookie: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let request = browser().request(method, format!("{}{path}", self.url)).header("cookie", cookie);
        let request = if bearer.is_empty() { request } else { request.header("authorization", bearer) };
        let request = if body.is_null() { request } else { request.json(&body) };
        let reply = request.send().await.unwrap();
        (reply.status(), reply.json().await.unwrap_or_default())
    }

    pub(super) async fn done(&self, method: Method, path: &str, body: Value) -> Value {
        let (status, reply) = self.call(method, path, body).await;
        assert!(status.is_success(), "{path} 回了 {status}：{reply}");
        reply
    }

    async fn refused(&self, method: Method, path: &str, body: Value) -> (String, String) {
        let (status, reply) = self.call(method, path, body).await;
        assert!(status.is_client_error() || status.is_server_error(), "{path} 不该成功：{reply}");
        (text(&reply, "code"), text(&reply, "message"))
    }

    async fn join(&self, name: &str) -> String {
        text(&self.done(Method::POST, "/v1/machines", json!({ "machine": name })).await, "code")
    }

    async fn tune(&self, name: &str, tuning: Value) {
        self.done(Method::PUT, &format!("/v1/machines/{name}"), tuning).await;
    }

    pub(crate) async fn station(&self, name: &str) -> Value {
        let all = self.done(Method::GET, "/v1/machines", Value::Null).await;
        let all = all.as_array().cloned().unwrap();
        all.into_iter().find(|machine| text(machine, "machine") == name).unwrap_or_default()
    }

    async fn online(&self, name: &str, wanted: bool) {
        let settled = async {
            while self.station(name).await.get("online") != Some(&json!(wanted)) {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, settled).await.unwrap_or_else(|_| panic!("{name} 在不在线没有变"));
    }

    async fn waiting(&self, number: u64, wanted: &str) {
        let wait = |order: &OrderView| matches!(&order.state, OrderState::Queued { wait } if json!(wait) == json!(wanted));
        self.until(number, wanted, wait).await;
    }

    async fn choose(&self, pipeline: &str, step: &str, model: &str) {
        let model: Value = serde_json::from_str(model).unwrap();
        let body = json!({ "pipeline": pipeline, "step": step, "model": model });
        self.done(Method::PUT, "/v1/workshop/models", body).await;
    }

    async fn bench(&self) -> Value {
        self.done(Method::GET, "/v1/workshop", Value::Null).await
    }

    async fn drawn(&self, id: &str) -> Value {
        let bench = self.bench().await;
        let all = bench.get("pipelines").and_then(Value::as_array).cloned().unwrap();
        all.into_iter().find(|pipeline| text(pipeline, "id") == id).unwrap_or_default()
    }

    async fn proposal(&self) -> Option<u64> {
        self.bench().await.pointer("/proposal/number").and_then(Value::as_u64)
    }
}

fn hold() -> impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static {
    |_| Vec::new()
}

#[tokio::test]
async fn only_admin_announces_an_upgrade_to_connected_and_reconnecting_machines() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let path = "/v1/admin/plugin-update";
    let machine = format!("Bearer {}", machine_token());
    assert_eq!(
        server.call_as(&machine, "", Method::PUT, path, json!("0.16.0")).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(server.call(Method::PUT, path, json!("1.0.0-x")).await.0, StatusCode::BAD_REQUEST);
    for first in [true, false] {
        let mut connection = browser()
            .get(format!("{}/v1/work?version=0.15.0", server.url))
            .bearer_auth(machine_token())
            .send()
            .await
            .unwrap();
        let mut received = String::new();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while !received.contains("hello") {
                received.push_str(&String::from_utf8_lossy(&connection.chunk().await.unwrap().unwrap()));
            }
            if first {
                assert!(server.client().announce_plugin("0.16.0").await.unwrap());
            }
            while !received.contains("0.16.0") {
                received.push_str(&String::from_utf8_lossy(&connection.chunk().await.unwrap().unwrap()));
            }
        })
        .await
        .unwrap();
        assert!(received.contains("plugin_update") && received.contains("\"required\":false"));
    }
}

fn two_steps(id: &str, name: &str) -> Value {
    json!({ "id": id, "name": name, "when": "", "max_back": 3, "steps": [
        { "id": "write", "name": "写", "human": false, "team": false, "skill": "write" },
        { "id": "look", "name": "看", "human": false, "team": true, "skill": "do", "back": "write" },
    ]})
}

#[tokio::test]
async fn a_machine_is_added_tuned_paused_and_removed_without_touching_the_server() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    server.done(Method::DELETE, "/v1/machines/mac-7", Value::Null).await;
    let code = server.join("win-1").await;
    assert!(code.starts_with("a3m_") && code.len() > 40);
    let twice = server.refused(Method::POST, "/v1/machines", json!({ "machine": "win-1" })).await;
    assert_eq!(twice.0, "repeated_machine");
    let plain = server.refused(Method::POST, "/v1/machines", json!({ "machine": "laptop" })).await;
    assert!(plain.1.contains("laptop-7"), "{}", plain.1);

    let win = Machine::start(&server.url, &code, Arc::new(hold()));
    server.online("win-1", true).await;
    assert_eq!(text(&server.station("win-1").await, "version"), "0.5.0");
    server.tune("win-1", json!({ "enabled": true, "slots": 1 })).await;
    let (first, second) = (server.place("one").await, server.place("one").await);
    server.until(first, "开工", |order| matches!(order.state, OrderState::Working { .. })).await;
    server.waiting(second, "busy").await;
    let station = server.station("win-1").await;
    assert_eq!(station.pointer("/doing/0/order"), Some(&json!(first)));
    assert_eq!(station.pointer("/doing/1"), None);
    let busy = server.refused(Method::DELETE, "/v1/machines/win-1", Value::Null).await;
    assert_eq!(busy.0, "busy");

    server.tune("win-1", json!({ "enabled": false, "slots": 5 })).await;
    server.waiting(second, "paused").await;
    server.tune("win-1", json!({ "enabled": true, "slots": 5, "pipelines": ["review"] })).await;
    server.waiting(second, "not_taken").await;
    drop(win);
    server.online("win-1", false).await;
    server.tune("win-1", json!({ "enabled": true })).await;
    assert_eq!(server.station("win-1").await.pointer("/tuning/slots"), None, "不写就是不限");
    server.tune("win-1", json!({ "enabled": true, "slots": 50 })).await;
    server.waiting(second, "away").await;
    for bad in
        [json!({ "enabled": true, "slots": 0 }), json!({ "enabled": true, "slots": 1, "pipelines": [] })]
    {
        assert_eq!(server.refused(Method::PUT, "/v1/machines/win-1", bad).await.0, "bad_request");
    }
    drop(server);

    let server = Server::with(&github, &database).await;
    assert_eq!(server.station("win-1").await.pointer("/tuning/slots"), Some(&json!(50)));
    let win = Machine::diligent(&server.url, &code);
    server.ready(first).await;
    server.ready(second).await;
    let fresh = text(&server.done(Method::POST, "/v1/machines/win-1/code", Value::Null).await, "code");
    server.online("win-1", false).await;
    let again = Machine::diligent(&server.url, &fresh);
    server.online("win-1", true).await;
    drop((win, again));
    server.done(Method::DELETE, "/v1/machines/win-1", Value::Null).await;
    assert_eq!(server.station("win-1").await, Value::Null);
    let knock = |code: String| {
        let request = browser().get(format!("{}/v1/work", server.url));
        async move { request.bearer_auth(code).send().await.unwrap().status() }
    };
    assert_eq!((knock(code).await, knock(fresh).await), (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED));
    assert!(server.place("one").await > second);
}

#[tokio::test]
async fn a_machine_removed_for_good_does_not_come_back_with_the_settings_of_the_server() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    assert_eq!(text(&server.station("mac-7").await, "machine"), "mac-7");
    server.done(Method::DELETE, "/v1/machines/mac-7", Value::Null).await;
    let number = server.place("one").await;
    server.waiting(number, "no_machine").await;
    drop(server);
    let server = Server::with(&github, &database).await;
    assert_eq!(server.station("mac-7").await, Value::Null);
}

#[tokio::test]
async fn a_card_in_the_session_reaches_the_board_and_survives_a_restart() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let _machine = server.acting(|_| Vec::new());
    let number = server.place("one").await;
    let working = |order: &OrderView| matches!(order.state, OrderState::Working { .. });
    let order = server.until(number, "在做", working).await;
    let OrderState::Working { run, prompt: None, .. } = order.state else { panic!("{:?}", order.state) };

    let path = format!("/v1/runs/{run}/prompt");
    let machine = format!("Bearer {}", machine_token());
    let card = json!({ "prompt": { "what": "approval", "session": "s-main", "app": "cindycn" } });
    let (status, _) = server.call_as("", "", Method::POST, &path, card.clone()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let odd = json!({ "prompt": { "what": "approval", "session": "s main/..", "app": "cindy" } });
    assert_eq!(server.call_as(&machine, "", Method::POST, &path, odd).await.0, StatusCode::BAD_REQUEST);
    for receipt in ["applied", "already_done"] {
        let (_, reply) = server.call_as(&machine, "", Method::POST, &path, card.clone()).await;
        assert_eq!(text(&reply, "receipt"), receipt);
    }
    let held = |order: &OrderView| matches!(&order.state, OrderState::Working { prompt: Some(prompt), .. } if prompt.session == "s-main");
    server.until(number, "等人点", held).await;
    let doing = server.station("mac-7").await.pointer("/doing/0/prompted").cloned();
    assert_eq!(doing, Some(Value::Bool(true)));

    drop(server);
    let server = Server::with(&github, &database).await;
    server.until(number, "重启后还在等人点", held).await;
    let (_, reply) = server.call_as(&machine, "", Method::POST, &path, json!({})).await;
    assert_eq!(text(&reply, "receipt"), "applied");
    server.until(number, "有人点了", |order| working(order) && !held(order)).await;
    assert!(github.comments(number).is_empty(), "等人点不写到 GitHub");
}

#[tokio::test]
async fn only_an_admin_of_the_repository_can_change_the_factory() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let _machine = server.machine();
    server.online("mac-7", true).await;
    github.allow("writer", "write");
    github.allow("boss", "admin");
    let (_, writer) = server.enter(&github, "writer").await;
    let (_, boss) = server.enter(&github, "boss").await;
    let model: Value = serde_json::from_str(LUNA).unwrap();
    let knock = async |letter: &str| {
        let bearer = format!("Bearer a3k_{}", letter.repeat(64));
        let (_, reply) = server.call_as(&bearer, "", Method::POST, "/v1/knock", json!({})).await;
        format!("/v1/knocks/{}", text(&reply, "number"))
    };
    let (wanted, unwanted) = (knock("a").await, knock("b").await);
    let changes = [
        (Method::POST, "/v1/machines", json!({ "machine": "win-1" })),
        (Method::GET, "/v1/knocks", Value::Null),
        (Method::POST, &*wanted, json!({ "machine": "win-1" })),
        (Method::DELETE, &*unwanted, Value::Null),
        (Method::PUT, "/v1/machines/mac-7", json!({ "enabled": true, "slots": 2 })),
        (Method::GET, "/v1/machines/mac-7/models", Value::Null),
        (Method::PUT, "/v1/workshop/models", json!({ "pipeline": "one", "step": "do", "model": model })),
        (
            Method::POST,
            "/v1/workshop/pipelines",
            json!({ "pipeline": two_steps("new", "新的"),
            "skills": [{ "name": "write", "text": "写清楚" }] }),
        ),
        (Method::GET, "/v1/workshop/skills", Value::Null),
        (Method::GET, "/v1/workshop/skills/do", Value::Null),
        (Method::DELETE, "/v1/machines/win-1", Value::Null),
    ];
    for (method, path, body) in &changes {
        let (status, reply) = server.call_as("", "", method.clone(), path, body.clone()).await;
        assert_eq!(
            (status, text(&reply, "code").as_str()),
            (StatusCode::UNAUTHORIZED, "unauthorized"),
            "{path}"
        );
        let (status, reply) = server.call_as("", &writer, method.clone(), path, body.clone()).await;
        assert_eq!((status, text(&reply, "code").as_str()), (StatusCode::FORBIDDEN, "admin_only"), "{path}");
        let machine = format!("Bearer {}", machine_token());
        let (status, _) = server.call_as(&machine, "", method.clone(), path, body.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    assert!(github.pulls().is_empty());
    for path in ["/v1/machines", "/v1/workshop"] {
        assert_eq!(server.call_as("", &writer, Method::GET, path, Value::Null).await.0, StatusCode::OK);
    }
    for (method, path, body) in changes {
        let (status, reply) = server.call_as("", &boss, method, path, body).await;
        assert!(status.is_success(), "{path} 回了 {status}：{reply}");
    }
    assert!(text(&only(github.pulls()), "body").contains("@boss"));
}

#[tokio::test]
async fn the_models_of_a_machine_are_asked_for_when_someone_wants_to_see_them() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let path = "/v1/machines/mac-7/models";
    let away = server.refused(Method::GET, path, Value::Null).await;
    assert_eq!((away.0.as_str(), away.1.contains("mac-7 不在线")), ("no_answer", true));
    let _machine = server.machine();
    server.online("mac-7", true).await;
    let (one, two) = tokio::join!(
        server.done(Method::GET, path, Value::Null),
        server.done(Method::GET, path, Value::Null),
    );
    assert_eq!(one, two);
    let places = one.get("places").and_then(Value::as_array).unwrap();
    assert_eq!(places.len(), 5);
    assert_eq!(one.pointer("/places/4/device"), Some(&json!("share:1")));
    let forged = format!("/v1/looks/{}", new_order_key());
    let machine = format!("Bearer {}", machine_token());
    let (_, reply) = server.call_as(&machine, "", Method::POST, &forged, one.clone()).await;
    assert_eq!(text(&reply, "receipt"), "already_done");
}

#[tokio::test]
async fn a_model_name_that_cannot_be_public_is_left_out() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let _machine = server.acting(|work| {
        let mut body = delivered(work, "passed", "做好了");
        body.as_object_mut().unwrap().insert("used".to_owned(), "mac-7 自己的模型".into());
        vec![body]
    });
    let number = server.place("one").await;
    let done = server.ready(number).await;
    assert_eq!(done.attempts[0].used, None);
    assert!(github.comments(number).iter().all(|said| !said.contains("自己的模型")));
}

#[tokio::test]
async fn the_chosen_model_goes_with_the_work_and_is_never_swapped() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    server.choose("review", "check", LUNA).await;
    let usual = LUNA.replace("Coast 3", "平时用的").replace("coast-3", "coast-2");
    let usual: Value = serde_json::from_str(&usual).unwrap();
    server.tune("mac-7", json!({ "enabled": true, "slots": 3, "model": usual })).await;
    let gone = Arc::new(AtomicU64::new(1));
    let counting = gone.clone();
    let machine = server.acting(move |work| {
        let used = work.pointer("/model/name").and_then(Value::as_str).unwrap_or_default();
        if used == "Coast 3" && counting.load(Ordering::Relaxed) > 0 {
            return vec![json!({ "kind": "unfit", "reason": "看不到「Coast · 小林分享」" })];
        }
        let mut body = delivered(work, "passed", "做好了");
        body.as_object_mut().unwrap().insert("used".to_owned(), used.into());
        vec![body]
    });
    let number = server.place("review").await;
    let reason = server.stopped(number).await;
    for part in ["没有机器能用「Coast 3」", "mac-7 上看不到「Coast · 小林分享」"] {
        assert!(reason.contains(part), "{reason}");
    }
    assert_eq!(github.comments(number).len(), 1, "没做成的那次什么都没做，不记进 GitHub");
    gone.store(0, Ordering::Relaxed);
    server.command(number, Command::Retry { note: "再看一次".to_owned() }).await;
    let done = server.ready(number).await;
    let used: Vec<_> = done.attempts.iter().map(|attempt| attempt.used.clone().unwrap()).collect();
    assert_eq!(used, ["平时用的", "Coast 3"]);
    assert!(github.comments(number)[1].contains("模型 Coast 3"));
    let seen = machine.seen();
    assert_eq!(seen.len(), 3);
    let task = text(&seen[2], "text");
    for part in [
        "- agent：codex",
        "- provider_id：coast",
        "- model：coast-3",
        "- agent_device_id：share:1",
        "- effort：low",
        "- fast：false",
        "下单人补充：再看一次",
    ] {
        assert!(task.contains(part), "{part} 不在 {task}");
    }
    assert!(!text(&seen[0], "text").contains("provider_id"));
    drop((server, machine));
    for database in [Some(&database), None] {
        let server = Opening { database, ..Opening::new(&github) }.open().await;
        assert_eq!(server.ready(number).await.attempts, done.attempts);
    }
}

#[tokio::test]
async fn work_moves_to_another_machine_when_the_first_one_lacks_the_model() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    server.choose("one", "do", LUNA).await;
    let poor = server.acting(|_| vec![json!({ "kind": "unfit", "reason": "没有这个来源" })]);
    server.online("mac-7", true).await;
    let number = server.place("one").await;
    assert!(server.stopped(number).await.contains("没有机器能用"));
    let code = server.join("win-1").await;
    server.command(number, Command::Retry { note: "图在群里".to_owned() }).await;
    server.waiting(number, "away").await;
    let rich = Machine::diligent(&server.url, &code);
    server.ready(number).await;
    assert_eq!((poor.seen().len(), rich.seen().len()), (2, 1));
    assert!(text(&rich.seen()[0], "text").contains("下单人补充：图在群里"), "换机器时不能丢了下单人的话");
}

#[tokio::test]
async fn a_pipeline_drawn_on_the_page_runs_after_one_press_and_can_be_deleted_while_running() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    github.merge_only_by("rebase");
    let commit = text(&server.bench().await, "commit");
    let save =
        |pipeline: Value, skills: Value| json!({ "commit": commit, "pipeline": pipeline, "skills": skills });
    let pipelines = "/v1/workshop/pipelines";
    let skills = json!([{ "name": "write", "text": "写三句，短一点" }]);

    let mut unnamed = two_steps("words", "写文案");
    unnamed["steps"][1]["name"] = json!("");
    let mut lost = two_steps("words", "写文案");
    lost["steps"][1]["back"] = json!("nowhere");
    let cases = [
        (save(unnamed, skills.clone()), "第 2 个节点：name 要写成一段不空的文字"),
        (save(lost, skills.clone()), "第 2 个节点：back 写的是 nowhere，前面没有这个节点"),
        (save(two_steps("words", "写文案"), json!([])), "找不到 Skill write"),
        (save(two_steps("words", "写文案"), json!([{ "name": "write", "text": " " }])), "Skill write 是空的"),
        (
            save(two_steps("words", "写文案"), json!([{ "name": "../x", "text": "x" }])),
            "Skill 的名字 ../x 不对",
        ),
        (save(two_steps("words", "写文案"), json!([{ "name": "write", "text": "放到 mac-7" }])), "机器名"),
    ];
    for (body, problem) in cases {
        let (_, message) = server.refused(Method::POST, pipelines, body).await;
        assert!(message.contains(problem), "{problem} → {message}");
    }
    assert!(github.pulls().is_empty() && github.branches().len() == 1);

    let made = server.done(Method::POST, pipelines, save(two_steps("words", "写文案"), skills.clone())).await;
    let number = made.get("number").and_then(Value::as_u64).unwrap();
    assert!(text(&made, "url").ends_with(&format!("/pull/{number}")));
    assert_eq!(server.proposal().await, Some(number));
    assert_eq!(server.drawn("words").await, Value::Null, "没生效之前不能用");
    let again = server.refused(Method::DELETE, &format!("{pipelines}/one"), Value::Null).await;
    assert_eq!(again.0, "proposal_waiting");
    server.done(Method::POST, &format!("/v1/workshop/proposals/{number}"), Value::Null).await;
    assert_eq!(server.drawn("words").await["steps"][1]["back"], "write");
    assert_eq!((server.proposal().await, github.branches()), (None, vec!["main".to_owned()]));
    let written = github.file("main", ".a3-118/skills/write/SKILL.md").unwrap();
    assert_eq!(github.file("main", ".agents/skills/write/SKILL.md"), None);
    assert!(
        written.starts_with("---\nname: write\ndescription: ") && written.ends_with("\n\n写三句，短一点\n")
    );

    let machine = server.acting(hold());
    let order = server.place("words").await;
    server.until(order, "开工", |order| matches!(order.state, OrderState::Working { .. })).await;
    assert_eq!(server.bench().await.pointer("/running/0/orders"), Some(&json!(1)));
    let made = server.done(Method::DELETE, &format!("{pipelines}/words"), Value::Null).await;
    assert_eq!(text(&made, "title"), "删掉流水线：写文案");
    let number = made.get("number").and_then(Value::as_u64).unwrap();
    server.done(Method::POST, &format!("/v1/workshop/proposals/{number}"), Value::Null).await;
    assert!(server.client().place(&lamp(&key(), "words")).await.is_err());
    drop((machine, server));
    let server = Server::with(&github, &database).await;
    let machine = server.machine();
    let done = server.ready(order).await;
    assert_eq!((done.pipeline.name.as_str(), done.attempts.len()), ("写文案", 2));
    assert!(text(&machine.seen()[0], "text").contains("写三句，短一点"));
}

#[tokio::test]
async fn an_edit_keeps_what_it_did_not_touch_and_gives_way_to_others() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let commit = text(&server.bench().await, "commit");
    let mut review = server.drawn("review").await;
    let save =
        |pipeline: &Value, skills: Value| json!({ "commit": commit, "pipeline": pipeline, "skills": skills });
    let pipelines = "/v1/workshop/pipelines";
    review["name"] = json!("查两遍");
    let skills = json!([{ "name": "review", "text": "看两遍" }, { "name": "do", "text": "照 do 做" }]);
    let made = server.done(Method::POST, pipelines, save(&review, skills)).await;
    let number = made.get("number").and_then(Value::as_u64).unwrap();
    let body = text(&only(github.pulls()), "body");
    assert!(body.contains("步骤：做 → 检查") && body.contains("改了 Skill：review\n"), "{body}");
    let branch = "a3-118-config";
    let skill = github.file(branch, ".agents/skills/review/SKILL.md").unwrap();
    assert_eq!(skill, "---\nname: review\n---\n\n看两遍\n");
    let config = github.file(branch, ".a3-118/config.json").unwrap();
    assert!(config.contains("查两遍") && config.contains("你挑一张"), "{config}");

    server.done(Method::DELETE, &format!("/v1/workshop/proposals/{number}"), Value::Null).await;
    assert_eq!((server.proposal().await, github.branches().len()), (None, 1));
    let gone = server.refused(Method::POST, &format!("/v1/workshop/proposals/{number}"), Value::Null).await;
    assert_eq!(gone.0, "stale");
    assert_eq!(text(&server.drawn("review").await, "name"), "做完有人查");

    github.put_file("README.md", "和流水线没关系");
    server.done(Method::POST, pipelines, save(&review, json!([]))).await;
    let number = server.proposal().await.unwrap();
    server.done(Method::DELETE, &format!("/v1/workshop/proposals/{number}"), Value::Null).await;
    github.put_pipelines(&PIPELINES.replace("你挑一张", "你挑两张"), &[]);
    let stale = server.refused(Method::POST, pipelines, save(&review, json!([]))).await;
    assert_eq!((stale.0.as_str(), stale.1.contains("别人改过流水线")), ("stale", true));

    let names = server.done(Method::GET, "/v1/workshop/skills", Value::Null).await;
    assert_eq!(names, json!(["do", "review"]));
    let skill = server.done(Method::GET, "/v1/workshop/skills/review", Value::Null).await;
    assert_eq!(text(&skill, "text"), "照 review 做");
    assert_eq!(
        server.call(Method::GET, "/v1/workshop/skills/nothing", Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn whoever_looks_at_the_page_hears_that_the_factory_changed() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let bearer = format!("Bearer {}", admin_token());
    let request = browser().get(format!("{}/v1/events", server.url)).header("authorization", bearer);
    let mut parts = request.send().await.unwrap().bytes_stream();
    let mut hears = async |what: &str| {
        let heard = async {
            let mut heard = String::new();
            while !heard.contains("event: reset") {
                heard.push_str(str::from_utf8(&parts.next().await.unwrap().unwrap()).unwrap());
            }
        };
        timeout(SOON, heard).await.unwrap_or_else(|_| panic!("没有告诉界面：{what}"));
    };
    let machine = server.machine();
    hears("机器上线").await;
    server.tune("mac-7", json!({ "enabled": false, "slots": 1 })).await;
    hears("改了设置").await;
    server.choose("one", "do", LUNA).await;
    hears("换了模型").await;
    github.put_pipelines(&PIPELINES.replace("你挑一张", "你挑两张"), &[]);
    hears("流水线变了").await;
    drop(machine);
    hears("机器下线").await;
}

struct Line {
    parts: std::pin::Pin<Box<dyn futures_util::Stream<Item = Vec<u8>> + Send>>,
}

impl Line {
    async fn open(server: &Server, code: &str) -> (Self, String) {
        let reply = browser().get(format!("{}/v1/work", server.url)).bearer_auth(code).send().await.unwrap();
        let parts = reply.bytes_stream().filter_map(async |part| part.ok().map(|part| part.to_vec()));
        let mut line = Self { parts: Box::pin(parts) };
        let mut heard = String::new();
        while !heard.contains("\n\n") {
            heard.push_str(str::from_utf8(&line.parts.next().await.unwrap()).unwrap());
        }
        let hello = heard.lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
        let hello: Value = serde_json::from_str(hello).unwrap();
        assert_eq!(hello.pointer("/repo/name"), Some(&json!("game")));
        (line, hello.pointer("/repo/path").and_then(Value::as_str).unwrap().to_owned())
    }
}

pub(super) async fn code_path(server: &Server) -> String {
    Line::open(server, &machine_token()).await.1
}

#[tokio::test]
async fn a_machine_gets_no_work_until_the_project_is_there() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let number = server.place("one").await;
    server.waiting(number, "away").await;
    let (line, _) = Line::open(&server, &machine_token()).await;
    server.waiting(number, "unready").await;
    let say = async |state: Value| {
        let machine = format!("Bearer {}", machine_token());
        let (status, _) = server.call_as(&machine, "", Method::POST, "/v1/project", state).await;
        assert_eq!(status, StatusCode::OK);
    };
    say(json!({ "kind": "broken", "reason": "硬盘满了" })).await;
    let station = server.station("mac-7").await;
    assert_eq!(station.get("project"), Some(&json!({ "kind": "broken", "reason": "硬盘满了" })));
    server.waiting(number, "unready").await;
    say(json!({ "kind": "ready" })).await;
    server.until(number, "开工", |order| matches!(order.state, OrderState::Working { .. })).await;
    let second = server.place("one").await;
    server.until(second, "开工", |order| matches!(order.state, OrderState::Working { .. })).await;
    drop(line);
    server.online("mac-7", false).await;
    let (_line, _) = Line::open(&server, &machine_token()).await;
    let third = server.place("one").await;
    server.waiting(third, "unready").await;
}

#[tokio::test]
async fn an_order_moves_on_when_its_machine_is_removed() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let first = server.machine();
    let number = server.place("poster").await;
    server.until(number, "等人看", |order| order.state == OrderState::Asking).await;
    drop(first);
    server.online("mac-7", false).await;
    let code = server.join("win-1").await;
    let second = Machine::diligent(&server.url, &code);
    server.online("win-1", true).await;
    server.command(number, Command::Approve { note: String::new() }).await;
    server.waiting(number, "away").await;
    server.done(Method::DELETE, "/v1/machines/mac-7", Value::Null).await;
    server.ready(number).await;
    let seen = second.seen();
    assert_eq!((seen.len(), seen[0].get("session")), (1, None), "换了机器就开新会话");
}

#[tokio::test]
async fn machines_fetch_the_code_through_the_factory_and_only_read() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let (line, path) = Line::open(&server, &machine_token()).await;
    assert!(path.starts_with("/git/a3g_") && path.ends_with("/game.git"), "{path}");
    let git = async |path: &str, body: Option<&'static str>| {
        let url = format!("{}{path}", server.url);
        let request = match body {
            None => browser().get(url),
            Some(body) => browser().post(url).header("content-encoding", "gzip").body(body),
        };
        let reply = request.header("git-protocol", "version=2").send().await.unwrap();
        let kind = reply.headers().get("content-type").map(|kind| kind.to_str().unwrap().to_owned());
        (reply.status(), kind.unwrap_or_default(), reply.text().await.unwrap())
    };
    let (status, kind, text) = git(&format!("{path}/info/refs?service=git-upload-pack"), None).await;
    assert_eq!((status, kind.as_str()), (StatusCode::OK, "application/x-git-upload-pack-advertisement"));
    assert_eq!(text, "git-upload-pack 的分支，协议 version=2，压缩 无");
    let (status, kind, text) = git(&format!("{path}/git-upload-pack"), Some("main")).await;
    assert_eq!((status, kind.as_str()), (StatusCode::OK, "application/x-git-upload-pack-result"));
    assert_eq!(text, "要的是 main，协议 version=2，压缩 gzip");
    let pushing = git(&format!("{path}/info/refs?service=git-receive-pack"), None).await;
    assert_eq!(pushing.0, StatusCode::FORBIDDEN);
    assert_ne!(git(&format!("{path}/git-receive-pack"), Some("x")).await.0, StatusCode::OK);
    let forged = path.replace("a3g_", "a3g_0");
    assert_eq!(
        git(&format!("{forged}/info/refs?service=git-upload-pack"), None).await.0,
        StatusCode::UNAUTHORIZED
    );

    let old = format!("{path}/info/refs?service=git-upload-pack");
    let fresh = text_of(&server.done(Method::POST, "/v1/machines/mac-7/code", Value::Null).await);
    assert_eq!(git(&old, None).await.0, StatusCode::UNAUTHORIZED, "换了接入码，原来的地址就不能用了");
    drop(line);
    let (_line, path) = Line::open(&server, &fresh).await;
    assert_eq!(git(&format!("{path}/info/refs?service=git-upload-pack"), None).await.0, StatusCode::OK);
}

fn text_of(joined: &Value) -> String {
    text(joined, "code")
}

#[tokio::test]
async fn a_skill_kept_for_the_factory_comes_before_the_shared_one() {
    let github = workshop().await;
    github.put_file(".a3-118/skills/do/SKILL.md", "---\nname: do\n---\n\n照工厂的做");
    github.put_file(".a3-118/skills/only-here/SKILL.md", "只有工厂用");
    let server = Server::start(&github).await;
    let listed = server.done(Method::GET, "/v1/workshop/skills", Value::Null).await;
    let names: Vec<_> = listed.as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(names.iter().filter(|name| **name == "do").count(), 1, "{names:?}");
    assert!(names.contains(&"only-here") && names.contains(&"review"), "{names:?}");
    let shown = server.done(Method::GET, "/v1/workshop/skills/do", Value::Null).await;
    assert_eq!(text(&shown, "text"), "照工厂的做");

    let machine = server.machine();
    let order = server.place("review").await;
    server.ready(order).await;
    assert!(text(&machine.seen()[0], "text").contains("照工厂的做"));

    let commit = text(&server.bench().await, "commit");
    let skills = json!([{ "name": "do", "text": "照工厂新的做" }]);
    let edit = json!({ "commit": commit, "pipeline": server.drawn("review").await, "skills": skills });
    server.done(Method::POST, "/v1/workshop/pipelines", edit).await;
    let own = github.file("a3-118-config", ".a3-118/skills/do/SKILL.md").unwrap();
    assert_eq!(own, "---\nname: do\n---\n\n照工厂新的做\n");
    assert!(github.file("a3-118-config", ".agents/skills/do/SKILL.md").unwrap().contains("照 do 做"));
}

#[tokio::test]
async fn a_new_machine_shows_a_number_and_gets_in_once_an_admin_agrees() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let made = |letter: &str| format!("a3k_{}", letter.repeat(64));
    let knock = async |code: &str| {
        let bearer = format!("Bearer {code}");
        let (status, reply) = server.call_as(&bearer, "", Method::POST, "/v1/knock", json!({})).await;
        (status, text(&reply, "number"))
    };
    let waiting = async || server.done(Method::GET, "/v1/knocks", Value::Null).await;
    let admit = |number: &str| format!("/v1/knocks/{number}");
    let named = |name: &str| json!({ "machine": name });

    let (odd, brief) = (format!("a3k_{}", "z".repeat(64)), format!("a3k_{}", "a".repeat(63)));
    for bad in ["short", &machine_token(), &admin_token(), &odd, &brief] {
        assert_eq!(knock(bad).await.0, StatusCode::UNAUTHORIZED, "{bad}");
    }
    assert_eq!(waiting().await, json!([]));
    let (status, number) = knock(&made("a")).await;
    assert_eq!((status, knock(&made("a")).await.1), (StatusCode::OK, number.clone()));
    assert_eq!(waiting().await.pointer("/0/number"), Some(&json!(number)));
    assert!(!waiting().await.to_string().contains("a3k_"));
    assert_eq!(waiting().await.pointer("/0/name"), None, "旧插件不说名字");
    let named_knock = browser().post(format!("{}/v1/knock", server.url)).bearer_auth(made("a"));
    let named_knock = named_knock.json(&json!({ "name": "Desk-3F" })).send().await.unwrap();
    assert_eq!(named_knock.status(), StatusCode::OK);
    assert_eq!(waiting().await.pointer("/0/name"), Some(&json!("Desk-3F")));

    let wrong = server.refused(Method::POST, &admit("2222-2222"), named("win-1")).await;
    assert_eq!(wrong.0, "unknown_machine");
    assert_eq!(server.refused(Method::POST, &admit(&number), named("laptop")).await.0, "bad_request");
    assert_eq!(knock(&made("a")).await.0, StatusCode::OK, "名字没起对，还接着等");
    server.done(Method::POST, &admit(&number), named("win-1")).await;
    assert_eq!((waiting().await, knock(&made("a")).await.0), (json!([]), StatusCode::UNAUTHORIZED));
    let machine = Machine::diligent(&server.url, &made("a"));
    server.online("win-1", true).await;

    server.tune("win-1", json!({"enabled":true, "full_access":true, "slots":2})).await;
    assert_eq!(server.station("win-1").await["tuning"]["full_access"], true);
    let other = knock(&made("b")).await.1;
    assert_eq!(server.refused(Method::POST, &admit(&other), named("win-1")).await.0, "repeated_machine");
    drop(machine);
    server.online("win-1", false).await;
    server.done(Method::POST, &admit(&other), named("win-1")).await;
    let replaced = server.station("win-1").await;
    assert_eq!(replaced["tuning"]["full_access"], false);
    assert_eq!(replaced["tuning"]["slots"], 2);
    let _again = Machine::diligent(&server.url, &made("b"));
    server.online("win-1", true).await;
    assert_eq!(knock(&made("a")).await.0, StatusCode::OK, "被换下来的那把钥匙不再算数，要重新等同意");

    let third = knock(&made("c")).await.1;
    server.done(Method::DELETE, &admit(&third), Value::Null).await;
    assert_eq!(knock(&made("c")).await.0, StatusCode::UNAUTHORIZED);
    assert!(!waiting().await.to_string().contains(&third));
    let again = server.done(Method::POST, "/v1/knocks", Value::Null).await;
    assert!(again.to_string().contains(&third), "点一下刷新就回来：{again}");
    assert_eq!(knock(&made("c")).await.0, StatusCode::OK);
    server.done(Method::DELETE, "/v1/machines/win-1", Value::Null).await;
    assert_eq!(knock(&made("b")).await.0, StatusCode::UNAUTHORIZED, "移除的机器不会自己冒出来");
}

#[tokio::test]
async fn session_choices_are_project_admin_only_and_survive_restart_without_authorizing_merges() {
    let (github, db) = (workshop().await, Database::new().await);
    github.allow("owner", "admin");
    github.allow("member", "write");
    let server = Server::with(&github, &db).await;
    let (_, owner) = server.enter(&github, "owner").await;
    let (_, member) = server.enter(&github, "member").await;
    let model: Value = serde_json::from_str(LUNA).unwrap();
    let path = "/v1/workshop/sessions";
    let initial = server.bench().await;
    assert_eq!(initial["sessions"]["development"]["permission"], "auto");
    assert_eq!(initial["sessions"]["review"]["permission"], "ask");
    let proposed = json!({"revision":0,"by":"member","development":{"permission":"ask"},
        "review":{"permission":"bypassPermissions","model":model}});
    assert_eq!(
        server.call_as("", &member, Method::PUT, path, proposed.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let mut broken = proposed.clone();
    broken["review"]["permission"] = json!("unknown");
    assert!(!server.call(Method::PUT, path, broken).await.0.is_success());
    let mut bad_model = proposed.clone();
    bad_model["review"]["model"]["provider"] = json!("");
    assert_eq!(server.call(Method::PUT, path, bad_model).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(server.call_as("", &owner, Method::PUT, path, proposed.clone()).await.0, StatusCode::OK);
    assert_eq!(server.call(Method::PUT, path, proposed.clone()).await.0, StatusCode::CONFLICT);
    drop(server);
    let server = Server::with(&github, &db).await;
    let fresh = server.bench().await;
    let mut expected = proposed;
    expected["revision"] = json!(1);
    expected["by"] = json!("owner");
    assert_eq!(fresh["sessions"], expected);
    assert_eq!(fresh["review"], initial["review"]);
    let machine = server.machine();
    server.online("mac-7", true).await;
    let models = "/v1/workshop/machines/mac-7/models";
    let (_, owner) = server.enter(&github, "owner").await;
    let (_, member) = server.enter(&github, "member").await;
    assert_eq!(server.call_as("", &member, Method::GET, models, Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        server
            .call_as("", &owner, Method::GET, "/v1/workshop/machines/unrelated/models", Value::Null)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (status, catalog) = server.call_as("", &owner, Method::GET, models, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!catalog["places"].as_array().unwrap().is_empty());
    assert!(catalog["favorites"].is_null() && catalog["recents"].is_null());
    drop(machine);
}

#[tokio::test]
async fn only_a_project_admin_can_authorize_reviews_and_only_on_the_version_seen() {
    let (github, database) = (workshop().await, Database::new().await);
    github.allow("boss", "admin");
    github.allow("writer", "write");
    let server = Server::with(&github, &database).await;
    let (_, boss) = server.enter(&github, "boss").await;
    let (_, writer) = server.enter(&github, "writer").await;
    let path = "/v1/workshop/review";
    let policy = json!({"revision":0,"skill":"review","enabled":true,"auto_merge":true,"by":"wrong"});
    let first = server.done(Method::GET, "/v1/workshop", Value::Null).await;
    assert_eq!(first["review"]["enabled"], false);
    assert_eq!(first["review"]["auto_merge"], false);
    assert_eq!(server.call_as("", &writer, Method::PUT, path, policy.clone()).await.0, StatusCode::FORBIDDEN);
    let mut invalid = policy.clone();
    invalid["enabled"] = json!(false);
    assert_eq!(server.call(Method::PUT, path, invalid).await.0, StatusCode::BAD_REQUEST);
    let mut missing = policy.clone();
    missing["skill"] = json!("absent");
    assert!(!server.call(Method::PUT, path, missing).await.0.is_success());
    assert_eq!(server.call_as("", &boss, Method::PUT, path, policy.clone()).await.0, StatusCode::OK);
    assert_eq!(server.call(Method::PUT, path, policy).await.0, StatusCode::CONFLICT);
    drop(server);
    let server = Server::with(&github, &database).await;
    let stored = server.done(Method::GET, "/v1/workshop", Value::Null).await;
    assert_eq!(
        stored["review"],
        json!({"revision":1,"skill":"review","enabled":true,"auto_merge":true,"by":"boss"})
    );
}

#[tokio::test]
async fn a_hundred_orders_at_once_all_start_and_finish() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let keys: Vec<_> = (0..100).map(|_| key()).collect();
    let mut numbers = Vec::new();
    for key in &keys {
        numbers.push(server.client().place(&lamp(key, "one")).await.unwrap().number);
    }
    let holding = server.acting(|_| Vec::new());
    for number in &numbers {
        server.until(*number, "马上开工", |order| matches!(order.state, OrderState::Working { .. })).await;
    }
    drop(holding);
    let _machine = server.machine();
    for number in &numbers {
        server.ready(*number).await;
    }
}

#[tokio::test]
async fn the_machine_tidies_up_after_the_merge_even_if_everything_restarts() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let machine = server.machine();
    let (merged, open) = (server.place("one").await, server.place("one").await);
    server.ready(merged).await;
    server.ready(open).await;
    sleep(Duration::from_millis(100)).await;
    assert!(machine.tidied().is_empty(), "还没合并就不清");
    let run = machine.seen()[0].get("run").cloned();
    drop(machine);
    github.merge(merged + 1);
    server.until(merged, "合并", |order| order.state == OrderState::Merged).await;
    drop(server);

    let server = Server::with(&github, &database).await;
    let machine = server.machine();
    let swept = async {
        while machine.tidied().is_empty() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, swept).await.expect("机器一连上就该清");
    sleep(Duration::from_millis(100)).await;
    let tidied = only(machine.tidied());
    assert_eq!((tidied.get("run"), tidied.get("session")), (run.as_ref(), Some(&json!("s-main"))));
    drop((server, machine));

    let server = Server::with(&github, &database).await;
    let machine = server.machine();
    server.online("mac-7", true).await;
    sleep(Duration::from_millis(200)).await;
    assert!(machine.tidied().is_empty(), "清过的不再清");
}
