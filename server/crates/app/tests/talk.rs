#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::{
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use a3_app::{Client, Pace, Setup, Tools, World, serve};
use a3_gateway::{Access, Secret};
use a3_protocol::{ErrorCode, Failure, Receipt, Renewal, ResultReply, RunEnd, RunState, Say, Work};
use futures_util::{Stream, StreamExt};
use reqwest::{Response, StatusCode};
use serde_json::{Value, from_str, json};
use tokio::{
    net::TcpListener,
    sync::oneshot,
    task::JoinHandle,
    time::{sleep, timeout},
};

const SOON: Duration = Duration::from_secs(5);

fn admin() -> String {
    "a".repeat(40)
}

fn mac() -> String {
    "m".repeat(40)
}

fn win() -> String {
    "w".repeat(40)
}

struct Server {
    url: String,
    stop: oneshot::Sender<()>,
    task: JoinHandle<std::io::Result<()>>,
}

impl Server {
    async fn start() -> Self {
        Self::in_a(World::real()).await
    }

    async fn in_a(world: World) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let access = Access::parse(&admin(), &format!("mac={},win={}", mac(), win())).unwrap();
        let (stop, stopped) = oneshot::channel();
        let tools = Tools { storage: None, supply: None, door: None, people: None, store: None, house: None };
        let setup = Setup { access, world, tools, web: None };
        let task = tokio::spawn(serve(listener, setup, async {
            stopped.await.unwrap();
        }));
        Self { url, stop, task }
    }

    fn client(&self) -> Client {
        Client::new(&self.url, Secret::parse(&admin()).unwrap()).unwrap()
    }

    async fn say(&self, machine: &str, text: &str, continues: Option<&str>) -> String {
        let say = Say {
            machine: machine.to_owned(),
            text: text.to_owned(),
            continues: continues.map(ToOwned::to_owned),
            expects: Vec::new(),
        };
        self.client().say(&say).await.unwrap()
    }

    async fn finish(&self, token: &str, run: &str, body: &Value) -> Response {
        reqwest::Client::new()
            .post(format!("{}/v1/runs/{run}/result", self.url))
            .bearer_auth(token)
            .json(body)
            .send()
            .await
            .unwrap()
    }

    async fn online(&self, machine: &str) -> bool {
        self.client().machines().await.unwrap().iter().any(|view| view.machine == machine && view.online)
    }
}

struct Line {
    bytes: Pin<Box<dyn Stream<Item = Vec<u8>> + Send>>,
    text: String,
}

impl Line {
    async fn open(server: &Server, token: &str) -> Self {
        Self::open_as(server, token, "").await
    }

    async fn open_as(server: &Server, token: &str, about: &str) -> Self {
        let response = reqwest::Client::new()
            .get(format!("{}/v1/work{about}", server.url))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.bytes_stream().filter_map(async |part| part.ok().map(|part| part.to_vec()));
        let mut line = Self { bytes: Box::pin(bytes), text: String::new() };
        let (event, hello) = line.next().await.unwrap();
        assert_eq!(event, "hello");
        assert_eq!(hello.get("protocol"), Some(&json!(a3_protocol::PROTOCOL)));
        assert_eq!(hello.get("answer_limit_bytes"), Some(&json!(100_000)));
        line
    }

    async fn next(&mut self) -> Option<(String, Value)> {
        loop {
            if let Some(end) = self.text.find("\n\n") {
                let block = self.text.drain(..end + 2).collect::<String>();
                let field = |name: &str| {
                    block.lines().find_map(|line| line.strip_prefix(name)).map(|text| text.trim().to_owned())
                };
                let found = field("event:").zip(field("data:"));
                if let Some((event, data)) = found {
                    return Some((event, from_str(&data).unwrap()));
                }
                continue;
            }
            let part = timeout(SOON, self.bytes.next()).await.expect("等太久了")?;
            self.text.push_str(&String::from_utf8(part).unwrap());
        }
    }

    async fn work(&mut self) -> Work {
        let (event, data) = self.next().await.unwrap();
        assert_eq!(event, "work");
        serde_json::from_value(data).unwrap()
    }
}

fn answered(session: &str, answer: &str) -> Value {
    json!({ "kind": "answered", "session": session, "answer": answer })
}

#[tokio::test]
async fn a_question_goes_out_and_the_answer_comes_back() {
    let server = Server::start().await;
    let mut line = Line::open(&server, &mac()).await;
    let first = server.say("mac", "你好", None).await;
    assert_eq!(
        line.work().await,
        Work {
            run: first.clone(),
            session: None,
            text: "你好".to_owned(),
            sheet: None,
            expects: Vec::new(),
            delivers: false,
            team: false,
            model: None,
            branch: None,
            repo: None,
            author: None,
            permission: None,
            review: None,
            look: None,
        }
    );
    let reply = server.finish(&mac(), &first, &answered("s-1", "在")).await;
    assert_eq!(reply.json::<ResultReply>().await.unwrap().receipt, Receipt::Applied);
    let view = server.client().wait(&first, SOON).await.unwrap();
    let RunState::Finished { result, .. } = view.state else { panic!("应该已经有回答") };
    assert_eq!(result, RunEnd::Answered { answer: "在".to_owned() });

    let second = server.say("mac", "我上一句说了什么", Some(&first)).await;
    let work = line.work().await;
    assert_eq!((work.run, work.session.as_deref()), (second, Some("s-1")));
}

#[tokio::test]
async fn work_waits_for_the_machine_and_is_sent_again_after_a_break() {
    let server = Server::start().await;
    let run = server.say("mac", "你好", None).await;
    assert_eq!(server.client().show(&run).await.unwrap().state, RunState::Waiting);
    let mut line = Line::open(&server, &mac()).await;
    assert_eq!(line.work().await.run, run);
    assert!(server.online("mac").await);
    drop(line);
    timeout(SOON, async {
        while server.online("mac").await {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("断开后应该显示不在线");
    let mut line = Line::open(&server, &mac()).await;
    assert_eq!(line.work().await.run, run);
    for expected in [Receipt::Applied, Receipt::AlreadyDone] {
        let reply = server.finish(&mac(), &run, &answered("s-1", "在")).await;
        assert_eq!(reply.json::<ResultReply>().await.unwrap().receipt, expected);
    }
    drop(line);
    let mut line = Line::open(&server, &mac()).await;
    let next = server.say("mac", "下一句", None).await;
    assert_eq!(line.work().await.run, next);
}

#[tokio::test]
async fn a_new_connection_takes_over_the_old_one() {
    let server = Server::start().await;
    let mut old = Line::open(&server, &mac()).await;
    let mut new = Line::open(&server, &mac()).await;
    assert_eq!(old.next().await, None);
    assert!(server.online("mac").await);
    let run = server.say("mac", "你好", None).await;
    assert_eq!(new.work().await.run, run);
}

#[tokio::test]
async fn nothing_works_without_the_right_token() {
    let server = Server::start().await;
    let run = server.say("mac", "你好", None).await;
    let http = reqwest::Client::new();
    let wrong = "x".repeat(40);
    let machine_only = ["/v1/work".to_owned()];
    let admin_only = [format!("/v1/runs/{run}"), "/v1/machines".to_owned()];
    for (paths, tokens) in [(&machine_only[..], [admin(), wrong.clone()]), (&admin_only[..], [mac(), wrong])]
    {
        for path in paths {
            let bare = http.get(format!("{}{path}", server.url)).send().await.unwrap();
            assert_eq!(bare.status(), StatusCode::UNAUTHORIZED, "{path}");
            for token in &tokens {
                let reply =
                    http.get(format!("{}{path}", server.url)).bearer_auth(token).send().await.unwrap();
                assert_eq!(reply.status(), StatusCode::UNAUTHORIZED, "{path}");
                assert_eq!(reply.json::<Failure>().await.unwrap().code, ErrorCode::Unauthorized);
            }
        }
    }
    let say = json!({ "machine": "mac", "text": "你好" });
    let reply =
        http.post(format!("{}/v1/admin/say", server.url)).bearer_auth(mac()).json(&say).send().await.unwrap();
    assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
    let reply = server.finish(&win(), &run, &answered("s-1", "在")).await;
    assert_eq!(reply.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn bad_results_are_refused_with_a_reason() {
    let server = Server::start().await;
    let run = server.say("mac", "你好", None).await;
    let cases = [
        (run.as_str(), json!({ "kind": "made_up" }), StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
        (run.as_str(), answered("not a session", "在"), StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
        ("nonsense", answered("s-1", "在"), StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
        ("run-000000000000", answered("s-1", "在"), StatusCode::NOT_FOUND, ErrorCode::UnknownRun),
        (
            run.as_str(),
            answered("s-1", &"x".repeat(100_001)),
            StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::TooLong,
        ),
    ];
    for (run, body, status, code) in cases {
        let reply = server.finish(&mac(), run, &body).await;
        assert_eq!(reply.status(), status);
        assert_eq!(reply.json::<Failure>().await.unwrap().code, code);
    }
    assert_eq!(server.client().show(&run).await.unwrap().state, RunState::Waiting);
}

#[tokio::test]
async fn stopping_ends_open_connections() {
    let server = Server::start().await;
    let mut line = Line::open(&server, &mac()).await;
    server.stop.send(()).unwrap();
    assert_eq!(line.next().await, None);
    timeout(SOON, server.task).await.expect("应该很快停下").unwrap().unwrap();
}

#[tokio::test]
async fn only_the_owner_probes_and_only_the_right_machine_can_answer() {
    let server = Server::start().await;
    let mut line = Line::open(&server, &mac()).await;
    let http = reqwest::Client::new();
    let url = format!("{}/v1/topology", server.url);
    let topology = || async {
        let rows =
            http.get(&url).bearer_auth(admin()).send().await.unwrap().json::<Vec<Value>>().await.unwrap();
        rows.into_iter().find(|row| row["machine"] == "mac").unwrap()
    };
    assert!(http.get(&url).bearer_auth(mac()).send().await.unwrap().status().is_client_error());
    assert!(server.client().machines().await.unwrap().iter().all(|row| row.network.is_none()));
    assert_eq!(topology().await["network"], json!({"reconnects": 0}));
    let (event, token) = line.next().await.unwrap();
    assert_eq!(event, "probe");
    let reply = format!("{}/v1/probes/{}", server.url, token.as_str().unwrap());
    assert!(http.post(&reply).bearer_auth(admin()).send().await.unwrap().status().is_client_error());
    for machine in [win(), mac()] {
        let response = http.post(&reply).bearer_auth(&machine).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(topology().await["network"]["round_trip_ms"].is_number(), machine == mac());
    }
    let mut replacement = Line::open(&server, &mac()).await;
    let after = topology().await;
    assert_eq!(after["network"]["reconnects"], 1);
    assert!(after["network"]["disconnected_at_ms"].is_number());
    assert!(after["network"].get("round_trip_ms").is_none());
    assert_eq!(replacement.next().await.unwrap().0, "probe");
    let run = server.say("mac", "你好", None).await;
    assert_eq!(replacement.work().await.run, run);
}

#[tokio::test]
async fn a_machine_steps_aside_to_renew_and_gets_its_work_once_it_is_back() {
    let clock = Arc::new(AtomicU64::new(1));
    let now_ms = clock.clone();
    let real = World::real();
    let server = Server::in_a(World {
        now_ms: Arc::new(move || now_ms.load(Ordering::Relaxed)),
        pace: Pace { tick: Duration::from_millis(20), ..real.pace },
        plugin: Some((9, 0, 0)),
        ..real
    })
    .await;
    let mut stuck = Line::open_as(&server, &win(), "?version=8.0.0").await;
    let mut line = Line::open_as(&server, &mac(), "?version=8.0.0&renews=itself").await;
    clock.fetch_add(20 * 60_000, Ordering::Relaxed);
    assert_eq!(line.next().await.unwrap(), ("renew".to_owned(), json!({})));
    let view = async |name: &str| {
        let machines = server.client().machines().await.unwrap();
        machines.into_iter().find(|view| view.machine == name).unwrap()
    };
    let renewal = async |name: &str| view(name).await.renewal;
    assert_eq!(renewal("mac").await, Some(Renewal::Going));
    let asked = server.say("mac", "在吗", None).await;
    let other = server.say("win", "在吗", None).await;
    assert_eq!(stuck.work().await.run, other, "不会自动更新的机器没被叫走，照常干活");
    drop(line);
    timeout(SOON, async {
        while view("mac").await.online {
            sleep(Duration::from_millis(20)).await;
        }
        clock.fetch_add(10 * 60_000, Ordering::Relaxed);
        while renewal("mac").await != Some(Renewal::Stuck) {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let mut back = Line::open_as(&server, &mac(), "?version=9.0.0&renews=itself").await;
    assert_eq!(back.work().await.run, asked);
    assert_eq!(renewal("mac").await, None);
}
