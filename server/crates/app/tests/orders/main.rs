#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

mod app;
mod ask;
mod bare;
mod big;
mod ci;
mod code;
mod control;
mod foreman;
mod formal;
mod house;
mod many;
mod merge;
mod ready;
mod say;

use std::{
    collections::BTreeSet,
    env,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use a3_app::{Client, Pace, Setup, Supply, Tools, World, new_command_key, new_order_key, serve};
use a3_fake::{Database, Fault, GitHub, LOGIN, Machine, REPO, Script, TOKEN, delivered};
use a3_gateway::{Access, Secret};
use a3_github::{Config, Door, LoginSettings, Settings};
use a3_protocol::{Command, CommandKind, CommandOrder, NewsView, OrderState, OrderView, PlaceOrder};
use a3_store::Store;
use futures_util::StreamExt;
use reqwest::{StatusCode, header::LOCATION, header::SET_COOKIE, redirect::Policy};
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    sync::mpsc,
    task::JoinHandle,
    time::{sleep, timeout},
};

const SOON: Duration = Duration::from_secs(20);
const LOG: &str = "a3-118-log";
const PIPELINES: &str = r#"{"pipelines":{
    "review":{"name":"做完有人查","steps":[
        {"id":"do","name":"做","skill":"do"},
        {"id":"check","name":"检查","skill":"review","team":true,"back":"do"}]},
    "one":{"steps":[{"id":"do"}]},
    "write":{"steps":[{"id":"do","name":"写代码","output":["code"]}]},
    "poster":{"steps":[{"id":"sketch"},{"id":"pick","name":"你挑一张","human":true,"back":"sketch"},{"id":"paint"}]}}}"#;

fn machine_token() -> String {
    "m".repeat(40)
}

fn admin_token() -> String {
    "a".repeat(40)
}

fn sign_key() -> String {
    "k".repeat(40)
}

struct Server {
    url: String,
    task: JoinHandle<std::io::Result<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Opening<'a> {
    github: &'a GitHub,
    database: Option<&'a Database>,
    token: &'a str,
    sign_key: String,
    repo: &'a str,
    owner: &'a str,
    app_key: &'a str,
    later_ms: Arc<AtomicU64>,
    lfs_hosts: Vec<String>,
    refresh: Duration,
}

impl<'a> Opening<'a> {
    fn new(github: &'a GitHub) -> Self {
        Self {
            github,
            database: None,
            token: TOKEN,
            sign_key: sign_key(),
            repo: REPO,
            owner: "",
            app_key: "",
            later_ms: Arc::default(),
            lfs_hosts: Vec::new(),
            refresh: Duration::from_millis(50),
        }
    }

    async fn open(self) -> Server {
        let machines =
            if self.repo.is_empty() { String::new() } else { format!("mac-7={}", machine_token()) };
        let access = Access::parse(&admin_token(), &machines).unwrap();
        let access = access.owned_by(self.owner).unwrap();
        let settings = Settings {
            repo: self.repo.to_owned(),
            token: self.token.to_owned(),
            app_id: if self.app_key.is_empty() { String::new() } else { "app-id".to_owned() },
            app_key: self.app_key.to_owned(),
            sign_key: self.sign_key,
            api: self.github.url.clone(),
            web: self.github.url.clone(),
            machines: access.machines().map(ToString::to_string).collect(),
            secrets: access.secrets().map(ToOwned::to_owned).collect(),
            lfs_hosts: self.lfs_hosts,
            since_ms: 0,
        };
        let config = Config::parse(settings).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let login =
            LoginSettings { address: url.clone(), id: "app-id".to_owned(), secret: "app-secret".to_owned() };
        let (keeping, people) = mpsc::unbounded_channel();
        let door = Some(Door::new(&config, login, keeping).unwrap());
        let code = env::temp_dir().join(format!("a3-118-code-{}", new_order_key()));
        let supply = Some(Supply::new(config, code));
        let store = match self.database {
            Some(database) => Some(Store::open(&database.url).await.unwrap()),
            None => None,
        };
        let quick = Duration::from_millis(5);
        let pace = Pace {
            refresh: self.refresh,
            checking: Duration::from_millis(20),
            first_wait: quick,
            longest_wait: quick,
            tick: Duration::from_secs(1),
        };
        let real = World::real();
        let (now_ms, later_ms) = (real.now_ms.clone(), self.later_ms);
        let now_ms = Arc::new(move || now_ms() + later_ms.load(Ordering::Relaxed));
        let world = World { pace, now_ms, ..real };
        let tools = Tools { storage: None, supply, door, people: Some(people), store, house: None };
        let setup = Setup { access, world, tools, web: None };
        let server = Server { url, task: tokio::spawn(serve(listener, setup, std::future::pending())) };
        if self.token == TOKEN {
            server.know_the_pipelines().await;
        }
        server
    }
}

impl Server {
    async fn start(github: &GitHub) -> Self {
        Opening::new(github).open().await
    }

    async fn with(github: &GitHub, database: &Database) -> Self {
        Opening { database: Some(database), ..Opening::new(github) }.open().await
    }

    async fn know_the_pipelines(&self) {
        let known = async {
            while self
                .client()
                .shop()
                .await
                .is_ok_and(|shop| shop.problem.is_some_and(|text| text.contains("还没读到")))
            {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, known).await.expect("应该很快读到流水线");
    }

    fn client(&self) -> Client {
        Client::new(&self.url, Secret::parse(&admin_token()).unwrap()).unwrap()
    }

    fn on(&self, repo: &str) -> Client {
        self.client().on(Some(repo.to_owned()))
    }

    fn machine(&self) -> Machine {
        Machine::diligent(&self.url, &machine_token())
    }

    fn acting(&self, script: impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static) -> Machine {
        let script: Script = Arc::new(script);
        Machine::start(&self.url, &machine_token(), script)
    }

    async fn place(&self, pipeline: &str) -> u64 {
        self.client().place(&lamp(&key(), pipeline)).await.unwrap().number
    }

    async fn command(&self, number: u64, command: Command) -> OrderView {
        let key = new_command_key().to_string();
        self.client().command(number, &CommandOrder { key, command }).await.unwrap()
    }

    async fn until(&self, number: u64, what: &str, wanted: impl Fn(&OrderView) -> bool) -> OrderView {
        let client = self.client();
        let reached = async {
            loop {
                if let Ok(order) = client.order(number).await
                    && wanted(&order)
                {
                    return order;
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        let Ok(order) = timeout(SOON, reached).await else {
            panic!(
                "没等到：{what}，现在是 {:?}",
                client.order(number).await.map(|order| (order.state, order.review))
            )
        };
        order
    }

    async fn ready(&self, number: u64) -> OrderView {
        self.until(number, "PR 转正", |order| order.state == OrderState::Ready).await
    }

    async fn enter(&self, github: &GitHub, person: &str) -> (String, String) {
        let http = browser();
        let get = async |path: &str, cookie: &str| {
            let reply =
                http.get(format!("{}{path}", self.url)).header("cookie", cookie).send().await.unwrap();
            let header = |name| {
                let value = reply.headers().get(name).map(|value| value.to_str().unwrap().to_owned());
                value.unwrap_or_default()
            };
            (header(LOCATION), header(SET_COOKIE).split(';').next().unwrap().to_owned())
        };
        let (way, remembered) = get("/login", "").await;
        assert!(
            way.starts_with(&format!("{}/login/oauth/authorize?client_id=app-id", github.url))
                && !way.contains("scope")
        );
        let state = way.rsplit_once("state=").unwrap().1;
        let back = format!("/login/callback?code=code-{person}&state={state}");
        assert_eq!(get(&back, "").await.0, "/?login=again");
        get(&back, &remembered).await
    }

    async fn stopped(&self, number: u64) -> String {
        let order =
            self.until(number, "停下来", |order| matches!(order.state, OrderState::Stopped { .. })).await;
        let OrderState::Stopped { reason } = order.state else { panic!() };
        reason
    }
}

fn browser() -> reqwest::Client {
    reqwest::Client::builder().redirect(Policy::none()).build().unwrap()
}

async fn workshop() -> GitHub {
    let github = GitHub::start().await;
    github.put_pipelines(PIPELINES, &["do", "review"]);
    github
}

fn lamp(key: &str, pipeline: &str) -> PlaceOrder {
    let text = |text: &str| text.to_owned();
    PlaceOrder {
        key: text(key),
        pipeline: Some(text(pipeline)),
        title: text("做一盏灯"),
        want: text("一盏台灯"),
        skip: text("不做开关"),
        done: text("看得出是灯"),
    }
}

fn key() -> String {
    new_order_key().to_string()
}

fn text(entry: &Value, name: &str) -> String {
    entry.get(name).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn only(entries: Vec<Value>) -> Value {
    let [entry] = <[Value; 1]>::try_from(entries).expect("应该正好有一个");
    entry
}

fn attempt_of(work: &Value) -> bool {
    text(work, "text").contains("这个节点，第 1 次")
}

fn check_finished(github: &GitHub, number: u64, attempts: usize) {
    let issue = only(github.issues());
    assert_eq!(issue.get("number"), Some(&json!(number)));
    let pull = only(github.pulls());
    assert_eq!(pull.get("draft"), Some(&json!(false)));
    let body = text(&pull, "body");
    assert!(body.contains("一盏灯") && body.contains(&format!("Closes #{number}")), "{body}");
    let comments = github.comments(number);
    assert_eq!(comments.len(), attempts, "{comments:?}");
    let log = github.file(LOG, &format!("orders/{number}.jsonl")).unwrap();
    assert_eq!(log.lines().count(), attempts, "{log}");
    assert_eq!(github.branches(), [LOG.to_owned(), format!("a3-118/{number}"), "main".to_owned()]);
}

#[tokio::test]
async fn an_order_goes_back_once_and_everything_is_read_back_with_or_without_the_database() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let machine = server.acting(|work| {
        let (first, team) = (attempt_of(work), work.get("team") == Some(&json!(true)));
        let verdict = if first && team { "rejected" } else { "passed" };
        let mut body = delivered(work, verdict, if first && team { "灯杆歪了" } else { "做好了" });
        if !team {
            let (title, pull) = if first {
                ("[功能] 一盏灯", "## 做了什么\n\n歪的灯\n\nCloses #1\n\n## 记录\n\n一")
            } else {
                ("[功能] 一盏直的灯", "## 做了什么\n\n一盏灯\n\nCloses #1\n\n## 记录\n\n一 二")
            };
            body.as_object_mut()
                .unwrap()
                .extend([("title".to_owned(), title.into()), ("pull".to_owned(), pull.into())]);
        }
        vec![body]
    });
    let number = server.place("review").await;
    let done = server.ready(number).await;
    check_finished(&github, number, 4);
    let pull = only(github.pulls());
    assert_eq!(text(&pull, "title"), "[功能] 一盏直的灯");
    let body = text(&pull, "body");
    let (body, _) = body.split_once("\n\n<!--").unwrap();
    assert!(body.ends_with("## 记录\n\n一 二") && !body.contains("歪的灯"), "{body}");
    let steps: Vec<_> = done.attempts.iter().map(|attempt| (attempt.step.as_str(), attempt.number)).collect();
    assert_eq!(steps, [("do", 1), ("check", 1), ("do", 2), ("check", 2)]);
    let issue = text(&only(github.issues()), "body");
    for part in ["一盏台灯", "不做开关", "看得出是灯", "由 cli 下单，走「做完有人查」这条流水线"]
    {
        assert!(issue.contains(part), "{part}");
    }
    let comments = github.comments(number);
    assert!(
        comments[1].contains("**「检查」第 1 次：没通过，退回「做」**") && comments[1].contains("灯杆歪了")
    );
    let seen = machine.seen();
    assert!(text(&seen[0], "text").contains("照 do 做") && !text(&seen[0], "text").contains("name: do"));
    assert!(text(&seen[2], "text").contains("「检查」第 1 次，没通过：灯杆歪了"));
    assert_eq!(seen[2].get("session"), Some(&json!("s-main")));
    drop((server, machine));

    let writes = github.writes().len();
    for database in [Some(&database), None] {
        let server = Opening { database, ..Opening::new(&github) }.open().await;
        let again = server.ready(number).await;
        assert_eq!(again.attempts, done.attempts);
        assert_eq!((again.pipeline, again.by), (done.pipeline.clone(), done.by.clone()));
        sleep(Duration::from_millis(100)).await;
        assert_eq!(github.writes().len(), writes);
    }
    let server = Server::with(&github, &database).await;
    github.merge(number + 1);
    server.until(number, "合并", |order| order.state == OrderState::Merged).await;
    assert_eq!(text(&only(github.issues()), "state"), "closed");
}

#[tokio::test]
async fn stopping_the_server_around_any_write_loses_and_repeats_nothing() {
    let all = {
        let github = workshop().await;
        let server = Server::start(&github).await;
        let _machine = server.machine();
        server.ready(server.place("review").await).await;
        github.writes()
    };
    assert!(all.len() >= 12, "{all:?}");
    for keeping in [true, false] {
        for (count, write) in (1..).zip(&all) {
            for fault in [Fault::HangBefore, Fault::HangAfter] {
                let (github, database, key) = (workshop().await, Database::new().await, key());
                github.fail(count, fault);
                let server = Server::with(&github, &database).await;
                let machine = server.machine();
                let (client, order) = (server.client(), lamp(&key, "review"));
                let placing = tokio::spawn(async move { client.place(&order).await });
                timeout(SOON, github.hung()).await.unwrap_or_else(|_| panic!("没走到第 {count} 次：{write}"));
                let mut runs: BTreeSet<_> = machine.seen().iter().map(|work| text(work, "run")).collect();
                drop((server, machine));
                placing.abort();

                let kept = keeping.then_some(&database);
                let server = Opening { database: kept, ..Opening::new(&github) }.open().await;
                let machine = server.machine();
                let number = server.client().place(&lamp(&key, "review")).await.unwrap().number;
                server.ready(number).await;
                check_finished(&github, number, 2);
                runs.extend(machine.seen().iter().map(|work| text(work, "run")));
                if keeping {
                    assert_eq!(runs.len(), 2, "数据库在，就不该重做：{write} {fault:?}");
                }
            }
        }
    }
}

#[tokio::test]
async fn a_shaky_github_is_retried_without_doing_anything_twice() {
    for fault in [Fault::LostRequest, Fault::LostReply, Fault::Limited] {
        let github = workshop().await;
        for write in (1..80).step_by(2) {
            github.fail(write, fault);
        }
        let server = Server::start(&github).await;
        let machine = server.machine();
        let number = server.place("review").await;
        server.ready(number).await;
        check_finished(&github, number, 2);
        assert_eq!(machine.seen().len(), 2);
    }
}

#[tokio::test]
async fn work_waits_while_github_is_away() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let number = server.place("one").await;
    server.until(number, "等机器", |order| matches!(order.state, OrderState::Queued { .. })).await;
    github.set_down(true);
    let _machine = server.machine();
    server.until(number, "等着记结果", |order| order.state == OrderState::Recording).await;
    sleep(Duration::from_millis(50)).await;
    assert!(github.comments(number).is_empty());
    github.set_down(false);
    server.ready(number).await;
    check_finished(&github, number, 1);
}

#[tokio::test]
async fn placing_again_with_the_same_key_gives_the_same_order() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let (client, order) = (server.client(), lamp(&key(), "one"));
    let (first, second) = tokio::join!(client.place(&order), client.place(&order));
    assert_eq!(first.unwrap().number, second.unwrap().number);
    let other = PlaceOrder { title: "做一把椅子".to_owned(), ..order };
    assert!(client.place(&other).await.unwrap_err().to_string().contains("内容不同"));
    assert_eq!(github.issues().len(), 1);
}

#[tokio::test]
async fn only_what_the_server_signed_counts() {
    let github = workshop().await;
    let stranger = Opening { sign_key: "x".repeat(40), ..Opening::new(&github) }.open().await;
    let forged = stranger.place("one").await;
    let _machine = stranger.machine();
    stranger.ready(forged).await;
    let fake_result = github.comments(forged).remove(0);
    drop(stranger);

    let server = Server::start(&github).await;
    let real = server.place("one").await;
    server.until(real, "等机器", |order| matches!(order.state, OrderState::Queued { .. })).await;
    github.add_comment(
        real,
        &fake_result.replace(&format!("\"order\":{forged}"), &format!("\"order\":{real}")),
    );
    let issue = github.issues().into_iter().find(|issue| issue.get("number") == Some(&json!(real))).unwrap();
    github.add_issue("抄来的", &text(&issue, "body"), LOGIN);
    drop(server);

    let server = Server::start(&github).await;
    let order = server.until(real, "等机器", |order| matches!(order.state, OrderState::Queued { .. })).await;
    assert_eq!(order.attempts, []);
    let known: Vec<_> = server.client().orders().await.unwrap().iter().map(|order| order.number).collect();
    assert_eq!(known, [real]);

    let _machine = server.machine();
    server.ready(real).await;
    let mine = github.comments(real).pop().unwrap();
    let other = server.place("one").await;
    server.ready(other).await;
    github.add_comment(other, &mine);
    drop(server);
    let server = Server::start(&github).await;
    assert_eq!(server.ready(other).await.attempts.len(), 1);
}

#[tokio::test]
async fn the_templates_of_the_project_come_first() {
    let github = workshop().await;
    github.put_file(".github/PULL_REQUEST_TEMPLATE.md", "## 项目原有的\n");
    let server = Server::start(&github).await;
    let machine = server.machine();
    let asked = |count: usize| text(machine.seen().get(count).unwrap(), "text");
    let place = async || {
        let number = server.place("one").await;
        server.ready(number).await;
        let issues = github.issues();
        let issue = issues.iter().find(|issue| issue.get("number") == Some(&json!(number))).unwrap();
        text(issue, "body")
    };
    let issue = place().await;
    assert!(issue.starts_with("## 要做什么") && asked(0).contains("## 项目原有的"));

    github.put_file(".a3-118/pull.md", "## 给工厂的\n");
    github.put_file(".a3-118/issue.md", "验收：{{怎么算做好}}\n目标：{{要做什么}}\n别做：{{不做什么}}\n");
    let issue = place().await;
    assert!(issue.starts_with("验收：看得出是灯\n目标：一盏台灯\n别做：不做开关"), "{issue}");
    assert!(asked(1).contains("## 给工厂的") && !asked(1).contains("## 项目原有的"));

    github.put_file(".a3-118/issue.md", "{{要做什么}}");
    let refused = server.client().place(&lamp(&key(), "one")).await.unwrap_err().to_string();
    assert!(refused.contains(".a3-118/issue.md") && refused.contains("{{怎么算做好}}"), "{refused}");
    assert_eq!(github.issues().len(), 2);
}

#[tokio::test]
async fn a_wrong_configuration_is_pointed_at_and_only_stops_new_orders() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let number = server.place("review").await;
    github.put_pipelines(&PIPELINES.replace(r#""back":"do""#, r#""back":"cod""#), &[]);
    let known = async {
        while server.client().shop().await.unwrap().problem.is_none() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, known).await.expect("应该看到配置写错了");
    let refused = server.client().place(&lamp(&key(), "one")).await.unwrap_err().to_string();
    assert!(refused.contains("流水线 review 的第 2 个节点：back 写的是 cod，前面没有这个节点"), "{refused}");
    let _machine = server.machine();
    assert_eq!(server.ready(number).await.pipeline.steps.len(), 2);
    github.put_pipelines(PIPELINES, &[]);
    let fixed = async {
        while server.client().place(&lamp(&key(), "one")).await.is_err() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, fixed).await.expect("改好以后应该又能下单");
}

#[tokio::test]
async fn private_things_never_reach_github() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let folder = ["D:", "work", "lamp"].join("\\");
    let wants = [format!("放在 {folder}"), "给 mac-7 做".to_owned(), format!("口令是 {}", machine_token())];
    for want in wants {
        let refused = server.client().place(&PlaceOrder { want, ..lamp(&key(), "one") }).await.unwrap_err();
        assert!(refused.to_string().contains("GitHub 上的内容里有"), "{refused}");
    }
    assert_eq!(github.writes(), Vec::<String>::new());

    let leak = format!("在 {folder}");
    let machine = server.acting(move |work| {
        let good = delivered(work, "passed", "做好了");
        let with = |name: &str, value: Value| {
            let mut body = good.clone();
            body.as_object_mut().unwrap().insert(name.to_owned(), value);
            body
        };
        vec![
            with("note", json!(leak)),
            with("pull", json!(leak)),
            with("title", json!(leak)),
            with("checks", json!([{ "what": leak, "verdict": "passed" }])),
            with("pull", Value::Null),
            json!({ "kind": "answered", "session": "s-main", "answer": "好了" }),
            with("session", json!("s-worker")),
            good,
        ]
    });
    let number = server.place("one").await;
    server.ready(number).await;
    let codes: Vec<_> = machine.replies().iter().map(|reply| text(reply, "code")).collect();
    assert_eq!(
        codes,
        ["not_public", "not_public", "not_public", "not_public", "not_ready", "not_ready", "not_ready", ""]
    );
    check_finished(&github, number, 1);
    let bodies = github.pulls().into_iter().chain(github.issues()).map(|entry| text(&entry, "body"));
    let written = bodies.chain(github.comments(number)).collect::<String>();
    for private in [&folder, "mac-7", &machine_token(), TOKEN, &sign_key(), "s-main"] {
        assert!(!written.contains(private), "{private}");
    }
}

#[tokio::test]
async fn a_person_can_retry_send_back_approve_pause_and_cancel() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let machine = server.acting(|work| {
        let asked = text(work, "text");
        let first = attempt_of(work) && asked.contains("「paint」");
        let (verdict, about) = if first { ("blocked", "没有颜料") } else { ("passed", "好了") };
        let mut body = delivered(work, verdict, about);
        if asked.contains("再亮一点") {
            let fields = body.as_object_mut().unwrap();
            fields.remove("pull");
            fields.insert("title".to_owned(), "[功能] 更亮的灯".into());
        }
        vec![body]
    });
    let number = server.place("poster").await;
    server.until(number, "等人", |order| order.state == OrderState::Asking).await;
    let note = |note: &str| note.to_owned();
    let back = CommandOrder {
        key: new_command_key().to_string(),
        command: Command::Back { to: note("sketch"), note: note("都太冷了") },
    };
    for _ in 0..2 {
        server.client().command(number, &back).await.unwrap();
    }
    let asked = server
        .until(number, "再次等人", |order| order.state == OrderState::Asking && order.attempts.len() == 3)
        .await;
    assert_eq!(asked.can, [CommandKind::Approve, CommandKind::Back, CommandKind::Cancel]);
    server.command(number, Command::Approve { note: note("要第二张") }).await;
    assert_eq!(server.stopped(number).await, "「paint」做不了。没有颜料");
    let late = CommandOrder {
        key: new_command_key().to_string(),
        command: Command::Approve { note: String::new() },
    };
    let refused = server.client().command(number, &late).await.unwrap_err().to_string();
    assert!(refused.contains("现在不能这样做"), "{refused}");
    server.command(number, Command::Retry { note: note("颜料买好了") }).await;
    server.ready(number).await;
    assert!(text(machine.seen().last().unwrap(), "text").contains("下单人补充：颜料买好了"));
    let comments = github.comments(number).concat();
    assert!(
        comments.contains("**cli 看了「你挑一张」：没通过，退回「sketch」**")
            && comments.contains("要第二张")
    );

    server.command(number, Command::Back { to: note("paint"), note: note("再亮一点") }).await;
    server
        .until(number, "又做了一遍", |order| {
            order.state == OrderState::Ready && order.attempts.len() == 8
        })
        .await;
    let pull = only(github.pulls());
    assert_eq!(text(&pull, "title"), "[功能] 更亮的灯");
    assert!(text(&pull, "body").contains("一盏灯"), "只改标题，说明还在");
    let events = server.client().events(number).await.unwrap();
    let commands = events.iter().filter(|event| matches!(event.news, NewsView::Commanded { .. }));
    assert_eq!(commands.count(), 4);
    let in_order = events.windows(2).all(|pair| pair[0].seq < pair[1].seq);
    assert!(in_order && matches!(events.first().unwrap().news, NewsView::Placed { .. }));

    let other = server.place("poster").await;
    server.until(other, "等人", |order| order.state == OrderState::Asking).await;
    server.command(other, Command::Cancel).await;
    server.until(other, "撤销", |order| order.state == OrderState::Cancelled).await;
    let closed =
        github.issues().into_iter().chain(github.pulls()).filter(|entry| text(entry, "state") == "closed");
    assert_eq!(closed.count(), 2);
}

#[tokio::test]
async fn whoever_listens_hears_every_change_and_catches_up_after_a_break() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let listen = async |after: Option<&str>, until: &str| {
        let request =
            reqwest::Client::new().get(format!("{}/v1/events", server.url)).bearer_auth(admin_token());
        let request = if let Some(after) = after { request.header("last-event-id", after) } else { request };
        let mut parts = Box::pin(request.send().await.unwrap().bytes_stream());
        let mut heard = String::new();
        timeout(SOON, async {
            while !heard.contains(until) {
                heard.push_str(str::from_utf8(&parts.next().await.unwrap().unwrap()).unwrap());
            }
        })
        .await
        .unwrap_or_else(|_| panic!("没听到 {until}：{heard}"));
        heard
    };
    let _machine = server.machine();
    let (heard, number) = tokio::join!(listen(None, r#""kind":"finished""#), async {
        sleep(Duration::from_millis(50)).await;
        server.place("review").await
    });
    server.ready(number).await;
    let ids: Vec<_> = heard.lines().filter_map(|line| line.strip_prefix("id: ")).collect();
    assert_eq!(ids, (1..=ids.len()).map(|id| id.to_string()).collect::<Vec<_>>());
    let missed = listen(Some("3"), r#""kind":"finished""#).await;
    assert_eq!(missed.lines().filter(|line| line.starts_with("id: ")).count(), ids.len() - 3);
    assert!(listen(Some("9999"), "event: reset").await.contains("event: reset"));
}

#[tokio::test]
async fn only_people_who_can_write_to_the_repository_get_in() {
    let github = workshop().await;
    for (person, permission) in [("writer-1", "write"), ("boss", "admin"), ("reader", "read")] {
        github.allow(person, permission);
    }
    let server = Server::start(&github).await;
    let http = browser();
    let get = async |path: &str, cookie: &str| {
        http.get(format!("{}{path}", server.url)).header("cookie", cookie).send().await.unwrap()
    };
    let enter = async |person: &str| server.enter(&github, person).await;
    assert_eq!(enter("reader").await, ("/?login=denied".to_owned(), String::new()));
    assert_eq!(enter("nobody").await.0, "/?login=denied");
    let (to, writer) = enter("writer-1").await;
    assert_eq!(to, "/");
    let me: Value = get("/v1/me", &writer).await.json().await.unwrap();
    assert_eq!(me, json!({ "login": "writer-1", "admin": false, "owner": false, "known": true }));
    let boss: Value = get("/v1/me", &enter("boss").await.1).await.json().await.unwrap();
    assert_eq!(boss.get("admin"), Some(&json!(true)));

    let body = serde_json::to_value(lamp(&key(), "one")).unwrap();
    let url = format!("{}/v1/orders", server.url);
    let placed = http.post(&url).header("cookie", &writer).json(&body).send().await.unwrap();
    assert_eq!(placed.json::<OrderView>().await.unwrap().by, "writer-1");
    let form = http.post(&url).header("cookie", &writer).body(body.to_string()).send().await.unwrap();
    assert_eq!(form.status(), StatusCode::BAD_REQUEST);
    for path in [
        "/v1/me",
        "/v1/shop",
        "/v1/orders",
        "/v1/orders/1",
        "/v1/orders/1/events",
        "/v1/events",
        "/v1/machines",
    ] {
        assert_eq!(get(path, "").await.status(), StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(
            get(path, &writer.replace("writer-1", "boss")).await.status(),
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
    }
    let say =
        http.post(format!("{}/v1/admin/say", server.url)).header("cookie", &writer).json(&json!({})).send();
    assert_eq!(say.await.unwrap().status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn losing_the_permission_closes_every_door_within_five_minutes() {
    let github = workshop().await;
    github.allow("writer-1", "write");
    let later_ms = Arc::<AtomicU64>::default();
    let server = Opening { later_ms: later_ms.clone(), ..Opening::new(&github) }.open().await;
    let (_, pass) = server.enter(&github, "writer-1").await;
    let http = browser();
    let get = async |path: &str| {
        http.get(format!("{}{path}", server.url)).header("cookie", &pass).send().await.unwrap()
    };
    let mut news = Box::pin(get("/v1/events").await.bytes_stream());
    let mut heard = String::new();
    let number = server.place("one").await;
    timeout(SOON, async {
        while !heard.contains(r#""kind":"queued""#) {
            heard.push_str(str::from_utf8(&news.next().await.unwrap().unwrap()).unwrap());
        }
    })
    .await
    .expect("能写入的时候听得到");

    github.allow("writer-1", "read");
    later_ms.store(5 * 60 * 1000, Ordering::Relaxed);
    let other = server.place("one").await;
    let mut after = String::new();
    timeout(SOON, async {
        while let Some(part) = news.next().await {
            after.push_str(str::from_utf8(&part.unwrap()).unwrap());
        }
    })
    .await
    .expect("收回权限以后，听着的也要断开");
    assert!(!after.contains(&format!(r#""order":{other}"#)), "{after}");
    for path in ["/v1/me", "/v1/orders", &format!("/v1/orders/{number}"), "/v1/events"] {
        assert_eq!(get(path).await.status(), StatusCode::FORBIDDEN, "{path}");
    }
    let order = CommandOrder { key: new_command_key().to_string(), command: Command::Cancel };
    let cancel = http.post(format!("{}/v1/orders/{number}/commands", server.url));
    let refused = cancel.header("cookie", &pass).json(&order).send().await.unwrap();
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn long_lists_are_read_to_the_end() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let machine = server.machine();
    for _ in 0..3 {
        github.add_issue("别人的", "和工厂没关系", "someone-else");
        let number = server.place("one").await;
        server.ready(number).await;
        github.add_comment(number, "看着不错");
    }
    drop((server, machine));
    github.set_page(1);
    github.settle();
    let server = Server::start(&github).await;
    let read = async {
        while server.client().orders().await.unwrap().len() < 3 {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, read).await.expect("应该读回三张订单");
    let orders = server.client().orders().await.unwrap();
    assert!(orders.iter().all(|order| order.attempts.len() == 1 && order.state == OrderState::Ready));
}

#[tokio::test]
async fn a_bad_token_leaves_orders_out_with_a_reason() {
    let github = workshop().await;
    let server = Opening { token: "wrong-token", ..Opening::new(&github) }.open().await;
    let refused = server.client().place(&lamp(&key(), "one")).await.unwrap_err().to_string();
    assert!(refused.contains("还没读到") && !refused.contains("wrong-token"), "{refused}");
    assert_eq!(server.client().orders().await.unwrap(), []);
}

#[tokio::test]
async fn cancelling_while_the_pull_request_is_being_opened_leaves_nothing_behind() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    for _ in 0..5 {
        let number = server.place("one").await;
        server.command(number, Command::Cancel).await;
        server.until(number, "撤了", |order| order.state == OrderState::Cancelled).await;
    }
    let left: Vec<_> = github.pulls().into_iter().filter(|pull| text(pull, "state") == "open").collect();
    assert!(!github.pulls().is_empty() && left.is_empty(), "草稿 PR 没关：{left:?}");
}
