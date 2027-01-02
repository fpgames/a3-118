#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex},
};

use a3_app::{Client, Setup, Tools, World, serve};
use a3_files::{Config, Settings, Storage};
use a3_gateway::{Access, Secret};
use a3_protocol::{ErrorCode, Failure, FileKind, HandedIn, Say, Ticket, Tickets, Upload};
use axum::{
    Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::put,
};
use reqwest::Response;
use serde_json::{Value, json};
use tokio::net::TcpListener;

const EMPTY_MD5: &str = "d41d8cd98f00b204e9800998ecf8427e";

type Shelf = Arc<Mutex<BTreeMap<String, Bytes>>>;

async fn keep(
    State(shelf): State<Shelf>,
    Path(key): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let asked = headers.get("if-none-match").is_some_and(|value| value == "*");
    let checked = headers.get("content-md5").is_some_and(|value| value == "1B2M2Y8AsgTpgAmY7PhCfg==");
    let mut shelf = shelf.lock().unwrap();
    if !asked || !checked {
        return StatusCode::BAD_REQUEST;
    }
    if shelf.contains_key(&key) {
        return StatusCode::PRECONDITION_FAILED;
    }
    shelf.insert(key, body);
    StatusCode::OK
}

async fn give(State(shelf): State<Shelf>, Path(key): Path<String>) -> Result<Bytes, StatusCode> {
    shelf.lock().unwrap().get(&key).cloned().ok_or(StatusCode::NOT_FOUND)
}

struct Factory {
    url: String,
    storage: String,
    shelf: Shelf,
}

impl Factory {
    async fn start(with_storage: bool) -> Self {
        let shelf = Shelf::default();
        let store = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", store.local_addr().unwrap());
        let routes = Router::new().route("/{*key}", put(keep).get(give)).with_state(shelf.clone());
        tokio::spawn(async { axum::serve(store, routes).await });
        let settings = Settings {
            kind: "s3".to_owned(),
            endpoint: endpoint.clone(),
            region: "auto".to_owned(),
            bucket: "my-factory".to_owned(),
            prefix: "a3-118".to_owned(),
            key_id: "id".to_owned(),
            key_secret: "secret".to_owned(),
            link_minutes: 15,
        };
        let storage = with_storage.then(|| Storage::new(Config::parse(settings).unwrap()).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let access = Access::parse(&"a".repeat(40), &format!("mac={}", "m".repeat(40))).unwrap();
        let tools = Tools { storage, supply: None, door: None, people: None, store: None, house: None };
        let setup = Setup { access, world: World::real(), tools, web: Some(SITE.clone()) };
        tokio::spawn(serve(listener, setup, std::future::pending()));
        Self { url, storage: endpoint, shelf }
    }

    fn client(&self) -> Client {
        Client::new(&self.url, Secret::parse(&"a".repeat(40)).unwrap()).unwrap()
    }

    fn say(expects: Vec<FileKind>) -> Say {
        Say { machine: "mac".to_owned(), text: "做一盏灯".to_owned(), continues: None, expects }
    }

    async fn post(&self, path: &str, body: &Value) -> Response {
        let token = "m".repeat(40);
        let request = reqwest::Client::new().post(format!("{}/v1/runs/{path}", self.url));
        request.bearer_auth(token).json(body).send().await.unwrap()
    }

    async fn offer(&self, run: &str, files: &[(&str, u64)]) -> Vec<Ticket> {
        let files: Vec<_> = files
            .iter()
            .map(|(name, bytes)| json!({ "name": name, "bytes": bytes, "md5": EMPTY_MD5 }))
            .collect();
        let reply = self.post(&format!("{run}/files"), &json!({ "files": files })).await;
        assert_eq!(reply.status(), StatusCode::OK);
        reply.json::<Tickets>().await.unwrap().files
    }

    async fn check(&self, run: &str) -> HandedIn {
        self.post(&format!("{run}/files/stored"), &json!({})).await.json().await.unwrap()
    }

    async fn finish(&self, run: &str) -> Response {
        let body = json!({ "kind": "answered", "session": "s-1", "answer": "好了" });
        self.post(&format!("{run}/result"), &body).await
    }
}

static SITE: LazyLock<PathBuf> = LazyLock::new(|| {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("site");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("index.html"), "首页").unwrap();
    fs::write(folder.join("main.js"), "程序").unwrap();
    folder
});

async fn send(upload: &Upload, body: &'static str) -> StatusCode {
    let request = reqwest::Client::new().put(&upload.url).body(body);
    let request =
        upload.headers.iter().fold(request, |request, header| request.header(&header.name, &header.value));
    request.send().await.unwrap().status()
}

async fn code(reply: Response) -> ErrorCode {
    reply.json::<Failure>().await.unwrap().code
}

#[tokio::test]
async fn files_go_straight_to_the_storage_and_can_be_fetched_again() {
    let factory = Factory::start(true).await;
    let wanted = vec![FileKind::Image, FileKind::Model];
    let run = factory.client().say(&Factory::say(wanted.clone())).await.unwrap();
    let tickets = factory.offer(&run, &[("正面.png", 5), ("灯.glb", 5)]).await;
    let uploads: Vec<_> = tickets.iter().map(|ticket| ticket.upload.clone().unwrap()).collect();
    let [image, model] = uploads.as_slice() else { panic!("应该有两个上传链接") };

    let nothing = factory.check(&run).await;
    assert_eq!((nothing.absent, nothing.missing), (vec!["正面.png".to_owned(), "灯.glb".to_owned()], wanted));

    assert_eq!(send(image, "image").await, StatusCode::OK);
    let half = factory.check(&run).await;
    assert_eq!((half.absent, half.missing), (vec!["灯.glb".to_owned()], vec![FileKind::Model]));
    let refused = factory.finish(&run).await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    let failure = refused.json::<Failure>().await.unwrap();
    assert_eq!(failure.code, ErrorCode::MissingFiles);
    assert!(failure.message.contains("模型"), "{}", failure.message);

    let again = factory.offer(&run, &[("正面.png", 5), ("灯.glb", 5)]).await;
    let waiting: Vec<_> = again.iter().map(|ticket| (ticket.number, ticket.upload.is_some())).collect();
    assert_eq!(waiting, [(1, false), (2, true)]);
    assert_eq!(send(model, "model").await, StatusCode::OK);
    assert_eq!(send(model, "other").await, StatusCode::PRECONDITION_FAILED);
    assert_eq!(factory.check(&run).await, HandedIn { absent: vec![], missing: vec![] });
    assert_eq!(factory.finish(&run).await.status(), StatusCode::OK);

    let names: Vec<_> = factory.shelf.lock().unwrap().keys().cloned().collect();
    assert_eq!(names, [format!("my-factory/a3-118/{run}/1.png"), format!("my-factory/a3-118/{run}/2.glb")]);
    let link = factory.client().link(&run, 2).await.unwrap();
    assert_eq!(reqwest::get(link.url).await.unwrap().text().await.unwrap(), "model");
}

#[tokio::test]
async fn the_site_is_always_fresh_and_only_shows_pictures_from_the_storage() {
    let factory = Factory::start(true).await;
    for (path, content) in [("/", "首页"), ("/main.js", "程序"), ("/o/7", "首页")] {
        let reply = reqwest::get(format!("{}{path}", factory.url)).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK, "{path}");
        let header = |name: &str| reply.headers().get(name).unwrap().to_str().unwrap().to_owned();
        assert_eq!(header("cache-control"), "no-cache");
        let policy = header("content-security-policy");
        assert!(policy.contains("default-src 'self'"), "{policy}");
        assert!(policy.contains(&format!("img-src 'self' {}", factory.storage)), "{policy}");
        assert_eq!(reply.text().await.unwrap(), content);
    }
    let unknown = reqwest::get(format!("{}/v1/orders", factory.url)).await.unwrap();
    assert_eq!(unknown.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_file_of_the_wrong_size_does_not_count() {
    let factory = Factory::start(true).await;
    let run = factory.client().say(&Factory::say(vec![FileKind::Image])).await.unwrap();
    let tickets = factory.offer(&run, &[("a.png", 500)]).await;
    let upload = tickets.first().unwrap().upload.clone().unwrap();
    assert_eq!(send(&upload, "short").await, StatusCode::OK);
    assert_eq!(factory.check(&run).await.absent, ["a.png"]);
    assert!(factory.client().link(&run, 1).await.is_err());
}

#[tokio::test]
async fn bad_files_and_strangers_are_refused() {
    let factory = Factory::start(true).await;
    let run = factory.client().say(&Factory::say(vec![])).await.unwrap();
    let offer = |name: &str, md5: &str| json!({ "files": [{ "name": name, "bytes": 1, "md5": md5 }] });
    let path = format!("{run}/files");
    assert_eq!(code(factory.post(&path, &offer("../a.png", EMPTY_MD5)).await).await, ErrorCode::BadRequest);
    assert_eq!(code(factory.post(&path, &offer("a.png", "x")).await).await, ErrorCode::BadRequest);
    let http = reqwest::Client::new();
    for path in [format!("{run}/files/1"), format!("{run}/files"), format!("{run}/files/stored")] {
        let url = format!("{}/v1/runs/{path}", factory.url);
        let bare = if path.ends_with('1') { http.get(url) } else { http.post(url) };
        assert_eq!(bare.send().await.unwrap().status(), StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[tokio::test]
async fn work_that_needs_files_is_refused_without_a_storage() {
    let factory = Factory::start(false).await;
    let refused = factory.client().say(&Factory::say(vec![FileKind::Image])).await.unwrap_err();
    assert!(refused.to_string().contains("没有配产物存储"), "{refused}");
    assert!(factory.client().say(&Factory::say(vec![])).await.is_ok());
}

#[tokio::test]
async fn a_new_storage_is_tried_by_really_writing_to_it() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let taken = async |State(shelf): State<Shelf>, Path(key): Path<String>, body: Bytes| match key.as_str() {
        "my-factory/a3-118/tried" => {
            shelf.lock().unwrap().insert(key, body);
            StatusCode::OK
        }
        key if key.starts_with("locked") => StatusCode::FORBIDDEN,
        _ => StatusCode::NOT_FOUND,
    };
    let routes = Router::new().route("/{*key}", put(taken).get(give)).with_state(Shelf::default());
    tokio::spawn(async { axum::serve(listener, routes).await });
    for (bucket, wanted) in
        [("my-factory", Ok(())), ("no-such", Err("回了 404")), ("locked", Err("回了 403"))]
    {
        let settings = Settings {
            kind: "s3".to_owned(),
            endpoint: endpoint.clone(),
            region: "auto".to_owned(),
            bucket: bucket.to_owned(),
            prefix: "a3-118".to_owned(),
            key_id: "id".to_owned(),
            key_secret: "secret".to_owned(),
            link_minutes: 15,
        };
        let storage = Storage::new(Config::parse(settings).unwrap()).unwrap();
        let tried = storage.try_out(1_700_000_000_000).await.map_err(|problem| problem.to_string());
        match wanted {
            Ok(()) => assert_eq!(tried, Ok(())),
            Err(why) => assert!(tried.unwrap_err().contains(why), "{bucket}"),
        }
    }
}
