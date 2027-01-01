#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::{
    collections::BTreeMap,
    future::ready,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use a3_decide::{Answer, Config, DecideError, Judge, Question, Settings, TunnelError};
use axum::{
    Json, Router,
    http::{
        HeaderMap, StatusCode,
        header::{AUTHORIZATION, HOST},
    },
    response::IntoResponse,
    routing::post,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use russh::{
    Channel, ChannelOpenFailure,
    keys::{Algorithm, PrivateKey, PublicKey, ssh_key::LineEnding},
    server::{self, Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey},
};
use serde_json::{Value, json};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
};

const KEY: &str = "sk-very-secret";

type Heard = Arc<Mutex<Vec<([String; 2], Value)>>>;

struct Model {
    port: u16,
    heard: Heard,
}

impl Model {
    async fn start(status: u16, reply: Value) -> Self {
        let heard = Heard::default();
        let ears = heard.clone();
        let answer = move |headers: HeaderMap, Json(body): Json<Value>| async move {
            let said =
                [AUTHORIZATION, HOST].map(|name| headers.get(name).unwrap().to_str().unwrap().to_owned());
            ears.lock().unwrap().push((said, body));
            (StatusCode::from_u16(status).unwrap(), Json(reply)).into_response()
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let routes = Router::new().route("/v1/systemone", post(answer));
        tokio::spawn(async { axum::serve(listener, routes).await });
        Self { port, heard }
    }

    fn settings(&self) -> Settings {
        Settings {
            url: format!("http://localhost:{}/v1/systemone", self.port),
            key: KEY.to_owned(),
            model: "decision-model".to_owned(),
            ..Settings::default()
        }
    }
}

fn new_key() -> PrivateKey {
    PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519).unwrap()
}

fn packed(key: &PrivateKey) -> String {
    BASE64_STANDARD.encode(key.to_openssh(LineEnding::LF).unwrap().as_bytes())
}

#[derive(Clone)]
struct Relay {
    guest: PublicKey,
    allowed: u16,
    leads_to: u16,
    carried: Arc<AtomicUsize>,
}

impl server::Handler for Relay {
    type Error = russh::Error;

    fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> impl Future<Output = Result<Auth, Self::Error>> + Send {
        let known = user == "relay" && key.public_key.key_data() == self.guest.key_data();
        ready(Ok(if known { Auth::Accept } else { Auth::reject() }))
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        if host != "localhost" || port != u32::from(self.allowed) {
            reply.reject(ChannelOpenFailure::AdministrativelyProhibited).await;
            return Ok(());
        }
        reply.accept().await;
        self.carried.fetch_add(1, Ordering::Relaxed);
        let port = self.leads_to;
        tokio::spawn(async move {
            let mut far = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            drop(copy_bidirectional(&mut channel.into_stream(), &mut far).await);
        });
        Ok(())
    }
}

struct Middle {
    port: u16,
    host_key: PublicKey,
    guest: PrivateKey,
    carried: Arc<AtomicUsize>,
}

impl Middle {
    async fn start(allowed: u16, leads_to: u16) -> Self {
        let (own, guest, carried) = (new_key(), new_key(), Arc::<AtomicUsize>::default());
        let host_key = own.public_key().clone();
        let mut config = server::Config::default();
        config.keys.push(own);
        let config = Arc::new(config);
        let relay = Relay { guest: guest.public_key().clone(), allowed, leads_to, carried: carried.clone() };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (config, relay) = (config.clone(), relay.clone());
                tokio::spawn(async move {
                    if let Ok(session) = server::run_stream(config, stream, relay).await {
                        drop(session.await);
                    }
                });
            }
        });
        Self { port, host_key, guest, carried }
    }

    fn through(&self, settings: Settings) -> Settings {
        Settings {
            ssh: format!("relay@127.0.0.1:{}", self.port),
            ssh_key: packed(&self.guest),
            ssh_host_key: self.host_key.to_openssh().unwrap(),
            ..settings
        }
    }

    fn carried(&self) -> usize {
        self.carried.load(Ordering::Relaxed)
    }
}

fn questions() -> BTreeMap<String, Question> {
    let options = [("same", "同一件事"), ("none", "没有关系")];
    let criteria = options.map(|(name, about)| (name.to_owned(), about.to_owned())).into();
    let clear = Question::Likely { instructions: "写清楚了吗".to_owned() };
    let same = Question::Choice { instructions: "什么关系".to_owned(), criteria };
    [("clear".to_owned(), clear), ("same".to_owned(), same)].into()
}

fn good() -> Value {
    json!({
        "model": "decision-model",
        "answers": {
            "clear": { "type": "noul", "noul": 0.97 },
            "same": { "type": "choice", "choice": "none", "confidence": 0.9,
                      "probabilities": { "same": 0.05, "none": 0.95 } },
        },
        "usage": { "input_tokens": 100 },
    })
}

async fn ask(settings: &Settings) -> Result<BTreeMap<String, Answer>, DecideError> {
    Judge::new(Config::parse(settings).unwrap()).ask(&json!({ "新单": "画一盏灯" }), &questions()).await
}

#[tokio::test]
async fn the_same_question_gets_the_same_answer_directly_and_through_the_relay() {
    let model = Model::start(200, good()).await;
    let blocked = Model::start(451, json!({})).await;
    let relay = Middle::start(blocked.port, model.port).await;
    let direct = ask(&model.settings()).await.unwrap();
    assert_eq!(relay.carried(), 0, "没配就不走通道");
    assert_eq!(direct.get("clear"), Some(&Answer::Likely { noul: 0.97 }));
    assert!(matches!(direct.get("same"), Some(Answer::Choice { choice, .. }) if choice == "none"));
    for times in 1..=3 {
        assert_eq!(ask(&relay.through(blocked.settings())).await.unwrap(), direct);
        assert_eq!(relay.carried(), times, "每问一次走一次通道");
    }
    assert!(blocked.heard.lock().unwrap().is_empty(), "配了通道就不直接连");
    let heard = model.heard.lock().unwrap();
    let ([pass, _], body) = heard.first().unwrap();
    assert_eq!(*pass, format!("Bearer {KEY}"));
    assert_eq!(body.pointer("/model").unwrap(), "decision-model");
    assert_eq!(body.pointer("/state/新单").unwrap(), "画一盏灯");
    assert_eq!(body.pointer("/questions/clear/type").unwrap(), "noul");
    assert_eq!(body.pointer("/questions/same/criteria/same").unwrap(), "同一件事");
    assert!(heard.iter().all(|(_, other)| other == body), "两条路问的一样");
    let hosts: Vec<_> = heard.iter().map(|([_, host], _)| host.clone()).collect();
    let (near, far) = (format!("localhost:{}", model.port), format!("localhost:{}", blocked.port));
    assert_eq!(hosts, [near, far.clone(), far.clone(), far], "走通道也报本来的地址");
}

#[tokio::test]
async fn a_broken_relay_says_which_part_is_broken_and_never_goes_around() {
    let model = Model::start(200, good()).await;
    let relay = Middle::start(model.port, model.port).await;
    let good = relay.through(model.settings());
    let broken = async |change: &dyn Fn(&mut Settings)| {
        let mut settings = good.clone();
        change(&mut settings);
        match ask(&settings).await {
            Err(DecideError::Tunnel(problem)) => problem,
            other => panic!("该说通道没通，实际是 {other:?}"),
        }
    };
    let stranger = new_key();
    let other_host = stranger.public_key().to_openssh().unwrap();
    let problem = broken(&|it| it.ssh_host_key.clone_from(&other_host)).await;
    assert!(matches!(problem, TunnelError::Stranger), "{problem:?}");
    let problem = broken(&|it| it.ssh_key = packed(&stranger)).await;
    assert!(matches!(problem, TunnelError::Refused), "{problem:?}");
    let problem = broken(&|it| it.url = "http://localhost:9/v1/systemone".to_owned()).await;
    assert!(matches!(problem, TunnelError::NoWay(_)), "{problem:?}");
    let problem = broken(&|it| it.ssh = "relay@127.0.0.1:9".to_owned()).await;
    assert!(matches!(problem, TunnelError::Unreachable(_)), "{problem:?}");
    assert!(model.heard.lock().unwrap().is_empty(), "通道不通也不绕过去直接连");
}

#[tokio::test]
async fn a_refusal_says_why_and_never_shows_the_key() {
    let told = async |status: u16, reply: Value| {
        let model = Model::start(status, reply).await;
        let problem = ask(&model.settings()).await.unwrap_err();
        assert!(!format!("{problem} {problem:?}").contains(KEY));
        problem
    };
    assert!(matches!(told(401, json!({})).await, DecideError::Unauthorized(401)));
    assert!(matches!(told(403, json!({})).await, DecideError::Unauthorized(403)));
    assert!(matches!(told(451, json!({})).await, DecideError::Region));
    assert!(matches!(told(429, json!({})).await, DecideError::Busy));
    let problem = told(400, json!({ "message": format!("bad model for {KEY}") })).await;
    assert!(problem.to_string().contains("bad model"), "{problem}");
    assert!(matches!(told(302, json!({})).await, DecideError::Refused { status: 302, .. }));
}

#[tokio::test]
async fn an_answer_that_does_not_fit_the_question_is_not_used() {
    let broken = |pointer: &str, value: Value| {
        let mut reply = good();
        *reply.pointer_mut(pointer).unwrap() = value;
        reply
    };
    let replies = [
        json!({ "answers": {} }),
        json!("不是对象"),
        broken("/answers/clear/noul", json!(1.2)),
        broken("/answers/same/choice", json!("maybe")),
        broken("/answers/same/probabilities", json!({ "none": 1 })),
        broken("/answers/clear", json!({ "type": "choice", "choice": "none", "probabilities": {} })),
    ];
    for reply in replies {
        let model = Model::start(200, reply.clone()).await;
        assert!(matches!(ask(&model.settings()).await, Err(DecideError::Unreadable)), "{reply}");
    }
}
