#![expect(clippy::unwrap_used, clippy::print_stdout, reason = "只在本机演示用，出错就该立刻停下")]

use std::{
    collections::BTreeMap,
    env, fs,
    future::pending,
    path::{Path, PathBuf},
    pin::pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use a3_app::{Client, Setup, Supply, Tools, World, new_command_key, new_order_key, serve};
use a3_decide::{Config as DecideConfig, Judge, Settings as DecideSettings};
use a3_fake::{Database, GitHub, LOGIN, Oracle, REPO, catalog, sure};
use a3_files::{Config as FilesConfig, Settings as FilesSettings, Storage};
use a3_gateway::{Access, Secret};
use a3_github::{Config, Door, LoginSettings, Settings};
use a3_protocol::{
    Command, CommandOrder, Hello, Look, OrderState, OrderView, PlaceOrder, Reply, Tickets, Work,
};
use a3_store::Store;
use aws_lc_rs::{
    encoding::AsDer,
    rsa::{KeyPair, KeySize},
};
use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path as At, State},
    http::{HeaderMap, StatusCode, header::CONTENT_TYPE},
    routing::put,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::{net::TcpListener, time::sleep};

const ADDRESS: &str = "127.0.0.1:8119";
const URL: &str = "http://127.0.0.1:8119";
const MOMENT: Duration = Duration::from_millis(300);
const LONG_S: u64 = 3600;
const MD5: &str = "d41d8cd98f00b204e9800998ecf8427e";

const TOOL_PIPELINES: &str = r#"{"prepare":"tools","pipelines":{
    "dev":{"name":"开发","when":"要改代码","steps":[
        {"id":"write","name":"写代码"},{"id":"accept","name":"你验收","human":true,"back":"write"}]}}}"#;

type Shelf = Arc<Mutex<BTreeMap<String, (String, Bytes)>>>;

struct Act {
    seconds: u64,
    verdict: &'static str,
    note: &'static str,
    checks: Value,
    files: Vec<(&'static str, usize)>,
}

const ORDERS: [(&str, &str, &str); 11] = [
    ("review", "登录页加一个显示密码的按钮", "密码框右边加一只眼睛，点一下能看见自己输的密码。"),
    ("review", "存档能导出成文件", "设置里加一个「导出存档」，存成一个文件，换台电脑能导回来。"),
    ("review", "把商店的加载时间降到一秒内", "现在点开商店要等三秒，查清楚慢在哪，改到一秒内。"),
    ("poster", "春日祭活动海报", "竖版海报，主角在樱花树下，留出放标题的位置。"),
    ("poster", "新角色的登场图", "横版，人物占画面三分之二，背景是深海基地。"),
    ("quick", "更新玩家常见问题", "补上「怎么找回账号」和「怎么换绑手机」两条。"),
    ("quick", "修正三处错别字", "公告里有三处错别字，见附的截图。"),
    ("model", "信号灯模型", "深海基地门口的信号灯，三种颜色，能亮能灭。"),
    ("review", "战斗结算页显示本局最高连击", "在结算页评分下面加一行「最高连击」。"),
    ("quick", "修好排行榜的并列名次", "两个人分数一样时，名次也一样"),
    ("quick", "修好登录页的错别字", "「帐号」改成「账号」"),
];

fn act(title: &str, step: &str, number: usize) -> Act {
    let plain =
        |seconds, note| Act { seconds, verdict: "passed", note, checks: json!([]), files: Vec::new() };
    let check =
        |what: &str, verdict: &str, note: &str| json!({ "what": what, "verdict": verdict, "note": note });
    match (title.chars().next().unwrap(), step, number) {
        ('登', "do", 1) => Act {
            checks: json!([
                check("点眼睛能看见密码，再点一下藏起来", "passed", ""),
                check("手机上按钮够不够大", "untested", "手上没有真机"),
            ]),
            files: vec![("改动说明.md", 0)],
            ..plain(3, "密码框右边加了一只眼睛，默认藏着。读屏软件会念「显示密码」。")
        },
        ('登', "review", 1) => Act {
            verdict: "rejected",
            checks: json!([
                check("能看见，也能藏起来", "passed", ""),
                check("提交失败后重新输入", "failed", "密码还是明文，应该自动藏回去"),
            ]),
            ..plain(3, "提交失败以后，密码还停在明文。旁边有人就看见了，应该自动藏回去。")
        },
        ('登', "do", _) => Act {
            checks: json!([
                check("提交失败后自动藏回去", "passed", ""),
                check("原来的登录流程没有变", "passed", "把 12 条老用例又跑了一遍"),
            ]),
            files: vec![("改动说明.md", 0)],
            ..plain(4, "提交失败或离开页面，都会自动藏回去。补了两条用例。")
        },
        ('登', "review", _) => Act {
            checks: json!([
                check("上次说的问题改好了", "passed", ""),
                check("手机宽度下没有错位", "passed", "")
            ]),
            ..plain(3, "上次说的问题改好了，没有发现新的问题。")
        },
        ('存', ..) => Act {
            verdict: "blocked",
            ..plain(4, "存档里有一段加密内容，仓库里找不到说明用的是哪种加密。需要有人告诉我密钥从哪里取。")
        },
        ('春', "sketch", _) => Act {
            files: vec![("一.jpg", 0), ("二.jpg", 1), ("三.jpg", 2)],
            ..plain(4, "三个方向。一是夜樱，偏安静。二是白天，人多热闹。三是只留背影，最空。我推荐一。")
        },
        ('春', "paint", _) => Act {
            files: vec![("海报.jpg", 0)],
            ..plain(8, "照选中的方向画完了，标题的位置留在左上。")
        },
        ('信', "shape", _) => Act {
            files: vec![("信号灯.glb", 0), ("渲染图.jpg", 3)],
            ..plain(5, "信号灯做好了，三盏灯可以分别点亮。4200 个面。")
        },
        ('信', "inspect", number @ 1..=2) => Act {
            verdict: "rejected",
            ..plain(
                3,
                if number == 1 {
                    "灯罩和灯柱之间有一道缝。"
                } else {
                    "缝补上了，但红灯亮的时候绿灯也跟着亮。"
                },
            )
        },
        ('把' | '新' | '战', ..) => plain(LONG_S, ""),
        ('更', ..) => Act {
            files: vec![("常见问题.md", 0)], ..plain(5, "补了两条，和现在的设置页一致。")
        },
        ('修', ..) => Act { files: vec![("改动说明.md", 0)], ..plain(4, "三处都改了。") },
        _ => plain(4, "做好了。"),
    }
}

struct Machine {
    http: reqwest::Client,
    checked: AtomicBool,
    token: String,
    images: Vec<Bytes>,
}

impl Machine {
    async fn work(self: Arc<Self>) {
        loop {
            sleep(MOMENT).await;
            let request = self.http.get(format!("{URL}/v1/work?version=0.5.0")).bearer_auth(&self.token);
            let Ok(reply) = request.send().await else { continue };
            let mut parts = pin!(reply.bytes_stream());
            let mut heard = String::new();
            while let Some(Ok(part)) = parts.next().await {
                heard.push_str(str::from_utf8(&part).unwrap());
                while let Some((block, rest)) = heard.split_once("\n\n") {
                    let field = |name: &str| block.lines().find_map(|line| line.strip_prefix(name));
                    let data = field("data: ").unwrap_or("null");
                    match field("event: ") {
                        Some("work") => {
                            tokio::spawn(self.clone().answer(serde_json::from_str(data).unwrap()));
                        }
                        Some("hello") => {
                            let hello: Hello = serde_json::from_str(data).unwrap();
                            for repo in hello.repos.into_iter().flatten().filter_map(|link| link.repo) {
                                let request = self.http.post(format!("{URL}/v1/project?repo={repo}"));
                                let ready = json!({ "kind": "ready" });
                                request.bearer_auth(&self.token).json(&ready).send().await.unwrap();
                            }
                        }
                        Some("reply") => {
                            tokio::spawn(self.clone().hear(serde_json::from_str(data).unwrap()));
                        }
                        Some("probe") => {
                            let token: String = serde_json::from_str(data).unwrap();
                            let request = self.http.post(format!("{URL}/v1/probes/{token}"));
                            request.bearer_auth(&self.token).send().await.unwrap();
                        }
                        Some("look") => {
                            let look: Look = serde_json::from_str(data).unwrap();
                            let request = self.http.post(format!("{URL}/v1/looks/{}", look.look));
                            request.bearer_auth(&self.token).json(&catalog()).send().await.unwrap();
                        }
                        _ => {}
                    }
                    heard = rest.to_owned();
                }
            }
        }
    }

    async fn post(&self, path: &str, body: &Value) -> reqwest::Response {
        let request = self.http.post(format!("{URL}/v1/runs/{path}")).bearer_auth(&self.token);
        request.json(body).send().await.unwrap()
    }

    async fn answer(self: Arc<Self>, work: Work) {
        if work.branch.as_deref() == Some("HEAD") {
            return self.check(&work.run).await;
        }
        let Work { run, session, team, model, repo, .. } = work;
        let used = model.map_or_else(|| "River 快版".to_owned(), |model| model.name);
        let main = session.unwrap_or_else(|| format!("s-{run}"));
        self.post(&format!("{run}/session"), &json!({ "session": main })).await;
        let order = self.order(&run, repo).await;
        let step = order.step.clone().unwrap();
        let number = order.attempts.iter().filter(|attempt| attempt.step == step).count() + 1;
        let Act { seconds, verdict, note, checks, files } = act(&order.title, &step, number);
        if order.title.starts_with('把') {
            let choices = json!([
                { "label": "先显示旧的", "about": "一秒内能看到东西，价格最多晚一分钟更新" },
                { "label": "只改查询", "about": "价格一直是准的，大约要一秒半" },
            ]);
            let question = "慢在每次打开都重新算一遍价格。要降到一秒内，得先显示上次算好的，后台再更新。\
                            打开的头一分钟里，价格可能是旧的，行不行？";
            let body = json!({ "question": question, "choices": choices });
            self.post(&format!("{run}/question"), &body).await;
        }
        if order.title.starts_with('战') {
            let card = json!({ "what": "approval", "session": main, "app": "cindy" });
            self.post(&format!("{run}/prompt"), &json!({ "prompt": card })).await;
        }
        sleep(Duration::from_secs(seconds)).await;
        if !files.is_empty() {
            self.hand_in(&run, &files).await;
        }
        let session = if team { format!("w-{run}") } else { main };
        let pull = (!team && verdict == "passed")
            .then(|| format!("## 做了什么\n\n演示\n\nCloses #{}", order.number));
        let body = json!({
            "kind": "delivered", "session": session, "verdict": verdict,
            "note": note, "checks": checks, "pull": pull, "used": used,
        });
        self.post(&format!("{run}/result"), &body).await;
    }

    async fn hear(self: Arc<Self>, Reply { run, number, .. }: Reply) {
        self.post(&format!("{run}/replies/{number}"), &json!({})).await;
        sleep(Duration::from_secs(6)).await;
        let body = json!({
            "kind": "delivered", "session": format!("s-{run}"), "verdict": "passed",
            "note": "照你选的改好了，打开商店现在是 0.6 秒。",
            "pull": format!("## 做了什么\n\n演示\n\nCloses #{}", self.order(&run, None).await.number),
        });
        self.post(&format!("{run}/result"), &body).await;
    }

    async fn check(&self, run: &str) {
        self.post(&format!("{run}/session"), &json!({ "session": format!("s-{run}") })).await;
        sleep(Duration::from_secs(3)).await;
        let again = self.checked.swap(true, Ordering::Relaxed);
        let tool =
            |what: &str, verdict: &str, note: &str| json!({ "what": what, "verdict": verdict, "note": note });
        let runtime = tool("Node.js", "passed", "24.22");
        let compiler = if again {
            tool("编译器", "passed", "23.1")
        } else {
            tool("编译器", "failed", "要 23.1 以上，现在没装。官网下载安装包，装完重启 Cindy")
        };
        let (verdict, note) = if again {
            ("passed", "都齐了")
        } else {
            ("rejected", "缺编译器，装好后点「再查一次」")
        };
        let body = json!({
            "kind": "delivered", "session": format!("s-{run}"), "verdict": verdict, "note": note,
            "checks": [runtime, compiler],
        });
        self.post(&format!("{run}/result"), &body).await;
    }

    async fn order(&self, wanted: &str, repo: Option<String>) -> OrderView {
        let client = Client::new(URL, Secret::parse(&"a".repeat(40)).unwrap()).unwrap().on(repo);
        loop {
            let orders = client.orders().await.unwrap();
            let ours =
                |order: &OrderView| matches!(&order.state, OrderState::Working { run, .. } if run == wanted);
            if let Some(order) = orders.into_iter().find(ours) {
                return order;
            }
            sleep(MOMENT).await;
        }
    }

    async fn hand_in(&self, run: &str, files: &[(&str, usize)]) {
        let content = |name: &str, image: usize| match self.images.get(image % self.images.len().max(1)) {
            Some(image) if name.contains(".jpg") => image.clone(),
            _ => Bytes::from_static("# 说明\n\n演示用的文件。\n".as_bytes()),
        };
        let contents: Vec<_> = files.iter().map(|(name, image)| (*name, content(name, *image))).collect();
        let offers: Vec<_> = contents
            .iter()
            .map(|(name, content)| json!({ "name": name, "bytes": content.len(), "md5": MD5 }))
            .collect();
        let reply = self.post(&format!("{run}/files"), &json!({ "files": offers })).await;
        let Tickets { files } = reply.json().await.unwrap();
        for ticket in files {
            let content = contents.iter().find(|(name, _)| *name == ticket.name).unwrap().1.clone();
            let upload = ticket.upload.unwrap();
            let request = upload.headers.iter().fold(self.http.put(&upload.url), |request, header| {
                request.header(&header.name, &header.value)
            });
            request.body(content).send().await.unwrap();
        }
        self.post(&format!("{run}/files/stored"), &json!({})).await;
    }
}

async fn keep(
    State(shelf): State<Shelf>,
    At(key): At<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let kind = headers.get(CONTENT_TYPE).unwrap().to_str().unwrap().to_owned();
    shelf.lock().unwrap().insert(key, (kind, body));
    StatusCode::OK
}

async fn give(
    State(shelf): State<Shelf>,
    At(key): At<String>,
) -> Result<([(&'static str, String); 1], Bytes), StatusCode> {
    let (kind, body) = shelf.lock().unwrap().get(&key).cloned().ok_or(StatusCode::NOT_FOUND)?;
    Ok(([("content-type", kind)], body))
}

async fn storage() -> Storage {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let routes = Router::new()
        .route("/{*key}", put(keep).get(give))
        .layer(DefaultBodyLimit::disable())
        .with_state(Shelf::default());
    tokio::spawn(async { axum::serve(listener, routes).await });
    let settings = FilesSettings {
        kind: "s3".to_owned(),
        endpoint,
        region: "auto".to_owned(),
        bucket: "my-factory".to_owned(),
        prefix: "a3-118".to_owned(),
        key_id: "id".to_owned(),
        key_secret: "secret".to_owned(),
        link_minutes: 15,
    };
    Storage::new(FilesConfig::parse(settings).unwrap()).unwrap()
}

fn put_example(github: &GitHub, root: &Path, folder: &Path) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            put_example(github, root, &path);
        } else {
            let name = path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/");
            github.put_file(&name, &fs::read_to_string(&path).unwrap());
        }
    }
}

async fn play(client: Arc<Client>, github: GitHub) {
    while client.shop().await.is_ok_and(|shop| shop.problem.is_some()) {
        sleep(MOMENT).await;
    }
    let text = |text: &str| text.to_owned();
    let mut quick = Vec::new();
    for (pipeline, title, want) in ORDERS {
        let order = PlaceOrder {
            key: new_order_key().to_string(),
            pipeline: text(pipeline),
            title: text(title),
            want: text(want),
            skip: text("不动别的地方"),
            done: text("照上面说的做到，原来的功能没有坏"),
        };
        let OrderView { number, .. } = client.place(&order).await.unwrap();
        println!("下了 #{number} {title}");
        if title.starts_with(['更', '修']) {
            quick.push(number);
        }
    }
    let trials: [&[(&str, &str)]; 4] = [
        &[("check", "SUCCESS"), ("image", "SUCCESS")],
        &[],
        &[("check", "FAILURE"), ("image", "RUNNING"), ("docs", "SKIPPED"), ("lint", "SUCCESS")],
        &[("check", "RUNNING"), ("image", "RUNNING"), ("lint", "SUCCESS")],
    ];
    for (number, trial) in quick.iter().zip(trials) {
        while client.order(*number).await.unwrap().pull.is_none() {
            sleep(MOMENT).await;
        }
        github.check(client.order(*number).await.unwrap().pull.unwrap(), trial);
    }
    for number in &quick {
        while client.order(*number).await.unwrap().state != OrderState::Ready {
            sleep(MOMENT).await;
        }
    }
    let [_, merged, stuck, ..] = quick[..] else { panic!("要有几张修东西的单子") };
    github.merge(client.order(merged).await.unwrap().pull.unwrap());
    github.refuse_merging(Some("Required status check \"check\" is expected."));
    let merge = CommandOrder { key: new_command_key().to_string(), command: Command::Merge };
    client.command(stuck, &merge).await.unwrap();
    while client.order(stuck).await.unwrap().merging.is_none_or(|merging| merging.problem.is_none()) {
        sleep(MOMENT).await;
    }
    github.refuse_merging(None);
    pending::<()>().await;
}

async fn judge() -> Judge {
    let oracle = Oracle::start(|body| {
        let words = body.pointer("/state/新单").unwrap().to_string();
        if words.contains("断网") {
            return (451, json!({}));
        }
        let known = body.pointer("/state/已有的单").and_then(Value::as_object).cloned().unwrap_or_default();
        let mut said = Vec::new();
        for (number, about) in &known {
            let about = about.as_str().unwrap();
            let both = |word: &str| words.contains(word) && about.contains(word);
            if both("连击") {
                said.push((number.as_str(), "same", 0.97));
            } else if both("商店") {
                said.push((number.as_str(), "touches", 0.93));
            } else if both("存档") {
                said.push((number.as_str(), "needs", 0.95));
            }
        }
        if words.contains("海报") {
            said.push(("pipeline", "poster", 0.95));
        }
        if words.contains("优化") {
            said.push(("vague", "", 0.98));
        }
        (200, sure(body, &said))
    });
    let (key, model) = ("sk-demo".to_owned(), "decision-model".to_owned());
    let settings = DecideSettings { url: oracle.await.url, key, model, ..DecideSettings::default() };
    Judge::new(DecideConfig::parse(&settings).unwrap())
}

async fn knock(http: reqwest::Client) {
    loop {
        let code = format!("a3k_{}", "7".repeat(64));
        drop(http.post(format!("{URL}/v1/knock")).bearer_auth(code).send().await);
        sleep(Duration::from_secs(3)).await;
    }
}

fn app_key() -> String {
    let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
    BASE64_STANDARD.encode(BASE64_STANDARD.encode(pair.as_der().unwrap().as_ref()))
}

#[tokio::main]
async fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let images = env::args().skip(1).map(|path| Bytes::from(fs::read(path).unwrap())).collect();
    let (admin, token) = ("a".repeat(40), "m".repeat(40));
    let github = GitHub::start().await;
    let example = root.join("pipelines/example");
    put_example(&github, &example, &example);
    github.allow(LOGIN, "admin");
    let tool = github.tool();
    tool.put_pipelines(TOOL_PIPELINES, &["tools"]);
    tool.allow(LOGIN, "admin");
    github.use_app();

    let access = Access::parse(&admin, &format!("mac-7={token},studio-2={}", "s".repeat(40))).unwrap();
    let config = Config::parse(Settings {
        repo: REPO.to_owned(),
        token: String::new(),
        app_id: "app-id".to_owned(),
        app_key: app_key(),
        sign_key: "k".repeat(40),
        api: github.url.clone(),
        web: github.url.clone(),
        machines: access.machines().map(ToString::to_string).collect(),
        secrets: access.secrets().map(ToOwned::to_owned).collect(),
        lfs_hosts: Vec::new(),
    })
    .unwrap();
    let login =
        LoginSettings { address: URL.to_owned(), id: "app-id".to_owned(), secret: "app-secret".to_owned() };
    let (keeping, people) = tokio::sync::mpsc::unbounded_channel();
    let door = Some(Door::new(&config, login, keeping).unwrap());
    let code = env::temp_dir().join("a3-118-demo-code");
    let people = Some(people);
    let supply = Some(Supply::new(config, code));
    let store = Some(Store::open(&Database::new().await.url).await.unwrap());
    let tools =
        Tools { storage: Some(storage().await), supply, door, people, store, judge: Some(judge().await) };
    let mut world = World::real();
    world.pace.refresh = Duration::from_secs(2);
    let setup = Setup { access, world, tools, web: Some(root.join("web/dist")) };

    let client = Client::new(URL, Secret::parse(&admin).unwrap()).unwrap();
    let client = Arc::new(client.on(Some(REPO.to_owned())));
    let machine =
        Arc::new(Machine { http: reqwest::Client::new(), checked: AtomicBool::new(false), token, images });
    let listener = TcpListener::bind(ADDRESS).await.unwrap();
    println!("打开 {URL}");
    let served = tokio::join!(
        serve(listener, setup, pending()),
        machine.work(),
        play(client, github),
        knock(reqwest::Client::new())
    );
    drop(served);
}
