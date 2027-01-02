use a3_app::{Book, Premises, Site, digits_at, occupy};
use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::Method;

use super::*;

struct Home<'a> {
    github: &'a GitHub,
    database: &'a Database,
    written: Option<Book>,
    machines: String,
    later_ms: Arc<AtomicU64>,
}

impl<'a> Home<'a> {
    fn new(github: &'a GitHub, database: &'a Database) -> Self {
        Self { github, database, written: None, machines: String::new(), later_ms: Arc::default() }
    }

    async fn open(&self) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let later_ms = self.later_ms.clone();
        let world = move || {
            let (real, later_ms) = (World::real(), later_ms.clone());
            let (now_ms, quick) = (real.now_ms.clone(), Duration::from_millis(5));
            let pace = Pace {
                refresh: Duration::from_millis(50),
                checking: Duration::from_millis(20),
                first_wait: quick,
                longest_wait: quick,
                tick: Duration::from_secs(1),
            };
            World { pace, now_ms: Arc::new(move || now_ms() + later_ms.load(Ordering::Relaxed)), ..real }
        };
        let address = url.clone();
        let premises = Premises {
            store: Store::open(&self.database.url).await.unwrap(),
            admin: admin_token(),
            site: Site { api: self.github.url.clone(), web: self.github.url.clone(), sign_key: sign_key() },
            code_dir: Some(env::temp_dir().join(format!("a3-118-code-{}", new_order_key()))),
            web: None,
            written: self.written.clone().map(|book| Book { address, ..book }),
            machines: self.machines.clone(),
            world: Box::new(world),
        };
        let live = occupy(listener, premises, std::future::pending());
        let task = tokio::spawn(async { live.await.map_err(std::io::Error::other) });
        let server = Server { url, task };
        server.answering().await;
        server
    }

    fn digits(&self, secret: &str) -> String {
        let now_ms = (World::real().now_ms)() + self.later_ms.load(Ordering::Relaxed);
        digits_at(secret, now_ms).unwrap()
    }

    fn half_a_minute_passes(&self) {
        self.later_ms.fetch_add(30_000, Ordering::Relaxed);
    }
}

impl Server {
    async fn answering(&self) {
        let known = async {
            while browser().get(format!("{}/v1/install", self.url)).send().await.is_err() {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, known).await.expect("应该很快就能打开");
    }

    async fn step(&self, cookie: &str) -> String {
        text(&self.as_someone(cookie, Method::GET, "/v1/install", Value::Null).await, "step")
    }

    async fn at_step(&self, cookie: &str, wanted: &str) {
        let reached = async {
            while self.step(cookie).await != wanted {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, reached).await.unwrap_or_else(|_| panic!("没走到 {wanted}"));
    }

    async fn visit(&self, path: &str, cookie: &str) -> (String, String) {
        let reply =
            browser().get(format!("{}{path}", self.url)).header("cookie", cookie).send().await.unwrap();
        let cookie = cookies(&reply);
        let place = reply.headers().get(LOCATION).map(|place| place.to_str().unwrap().to_owned());
        (place.unwrap_or_default(), cookie)
    }

    async fn says_no(&self, cookie: &str, path: &str, body: Value) -> (StatusCode, String) {
        let (status, reply) = self.call_as("", cookie, Method::POST, path, body).await;
        assert!(!status.is_success(), "{path} 不该成功：{reply}");
        (status, text(&reply, "message"))
    }

    async fn enter_code(&self, code: &str) -> String {
        let request = browser().post(format!("{}/v1/install/code", self.url));
        let reply = request.json(&json!({ "code": code })).send().await.unwrap();
        assert!(reply.status().is_success(), "{code}");
        cookies(&reply)
    }

    async fn become_owner(&self, entered: &str, person: &str) -> String {
        let (way, remembered) = self.visit("/login", entered).await;
        let state = way.rsplit_once("state=").unwrap().1;
        let back = format!("/login/callback?code=code-{person}&state={state}");
        assert_eq!(self.visit(&back, &remembered).await.0, "/?login=again", "没输过安装码的不算");
        let (place, pass) = self.visit(&back, &format!("{entered}; {remembered}")).await;
        assert_eq!(place, "/");
        let cookie = format!("{entered}; {pass}");
        let seen = self.as_someone(&cookie, Method::GET, "/v1/install", Value::Null).await;
        assert_eq!((text(&seen, "step"), text(&seen, "person")), ("login".to_owned(), person.to_owned()));
        for (stranger, why) in [(entered, "没登录"), (pass.as_str(), "没输过安装码")] {
            let seen = self.as_someone(stranger, Method::GET, "/v1/install", Value::Null).await;
            assert_eq!(seen.get("person"), None, "{why}的不显示");
            self.says_no(stranger, "/v1/install/owner", json!({})).await;
        }
        self.as_someone(&cookie, Method::POST, "/v1/install/owner", json!({})).await;
        self.at_step(&pass, "digits").await;
        pass
    }

    async fn bind(&self, home: &Home<'_>, boss: &str) -> String {
        let bound = self.as_someone(boss, Method::POST, "/v1/house/digits", json!({})).await;
        let secret = text(&bound, "secret");
        assert!(text(&bound, "link").contains(&format!("secret={secret}")));
        let wrong = json!({ "code": "12345" });
        let (status, _) = self.call_as("", boss, Method::PUT, "/v1/house/digits", wrong).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let right = json!({ "code": home.digits(&secret) });
        self.as_someone(boss, Method::PUT, "/v1/house/digits", right).await;
        assert_eq!(self.step(boss).await, "files");
        self.as_someone(boss, Method::PUT, "/v1/house/files", json!({ "kind": "later" })).await;
        assert_eq!(self.step(boss).await, "done");
        secret
    }

    async fn orders_of(&self, boss: &str) -> usize {
        let path = format!("/v1/projects/{REPO}/orders");
        self.as_someone(boss, Method::GET, &path, Value::Null).await.as_array().unwrap().len()
    }

    async fn furnish(&self, boss: &str, code: &str) {
        let bearer = format!("Bearer {code}");
        let knocked = self.call_as(&bearer, "", Method::POST, "/v1/knock", json!({})).await;
        let door = format!("/v1/knocks/{}", text(&knocked.1, "number"));
        let add = json!({ "repo": REPO, "machines": [{ "machine": "win-1" }] });
        for (path, body) in [(door.as_str(), json!({ "machine": "win-1" })), ("/v1/projects", add)] {
            self.as_someone(boss, Method::POST, path, body).await;
        }
        self.know_the_pipelines().await;
    }
}

fn cookies(reply: &reqwest::Response) -> String {
    let all = reply.headers().get_all(SET_COOKIE).iter();
    all.map(|one| one.to_str().unwrap().split(';').next().unwrap()).collect::<Vec<_>>().join("; ")
}

async fn street() -> (GitHub, Database) {
    let (github, database) = (workshop().await, Database::new().await);
    github.use_app();
    github.makes_app(&app::KEY);
    github.allow("boss", "admin");
    (github, database)
}

#[tokio::test]
async fn a_factory_is_installed_from_its_first_page_started_over_and_gone_back_to() {
    let (github, database) = street().await;
    let home = Home::new(&github, &database);
    let server = home.open().await;
    let host = server.client();
    assert_eq!(server.step("").await, "code");
    for path in ["/v1/me", "/v1/work", "/v1/projects"] {
        let (status, _) = server.call_as("", "", Method::GET, path, Value::Null).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
    }
    assert!(host.machines().await.unwrap().is_empty() && host.announce_plugin("0.17.0").await.unwrap());
    let code = host.reset().await.unwrap();
    for (path, body) in
        [("/v1/install/code", json!({ "code": "AAAA-AAAA" })), ("/v1/install/reuse", json!({}))]
    {
        assert_eq!(server.says_no("", path, body).await.0, StatusCode::CONFLICT, "{path}");
    }
    let entered = server.enter_code(&code.to_lowercase().replace('-', " ")).await;
    assert_eq!(server.step(&entered).await, "app");
    assert!(server.says_no(&entered, "/v1/install/reuse", json!({})).await.1.contains("以前没有配过"));
    for bad in [json!({ "address": "ftp://x" }), json!({ "address": server.url, "owner": "a/b" })] {
        assert_eq!(server.says_no(&entered, "/v1/install/app", bad).await.0, StatusCode::BAD_REQUEST);
    }
    let asked = browser().post(format!("{}/v1/install/app", server.url)).header("cookie", &entered);
    let asked = asked.json(&json!({ "address": server.url })).send().await.unwrap();
    let remembered = cookies(&asked);
    let draft: Value = asked.json().await.unwrap();
    let manifest = text(&draft, "manifest");
    let manifest = manifest.bytes().fold(String::new(), |all, byte| format!("{all}%{byte:02X}"));
    let page = browser().post(text(&draft, "url")).body(format!("manifest={manifest}"));
    let page = page.header("content-type", "application/x-www-form-urlencoded");
    let back = page.send().await.unwrap().headers().get(LOCATION).unwrap().to_str().unwrap().to_owned();
    let back = back.strip_prefix(&server.url).unwrap();
    assert_eq!(server.visit(back, &entered).await.0, "/?install=again", "不是从这台浏览器出去的");
    assert_eq!(server.visit(back, &format!("{entered}; {remembered}")).await.0, "/");
    assert_eq!(server.step(&entered).await, "login");

    let boss = server.become_owner(&entered, "boss").await;
    let secret = server.bind(&home, &boss).await;
    assert_eq!(server.step("").await, "done", "没登录的人只看到登录页");
    let code = format!("a3k_{}", "a".repeat(64));
    server.furnish(&boss, &code).await;
    let machine = Machine::diligent(&server.url, &code);
    let number = server.places(&boss, "one").await;
    server.ready(number).await;

    let again = |code: String| json!({ "word": "重置", "code": code });
    let unsure = json!({ "word": "", "code": home.digits(&secret) });
    assert_eq!(server.says_no(&boss, "/v1/house/reset", unsure).await.0, StatusCode::BAD_REQUEST);
    let busy = server.says_no(&boss, "/v1/house/reset", again(home.digits(&secret))).await;
    assert!(busy.1.contains("还有 1 件事没做完"), "{busy:?}");
    server.command(number, Command::Cancel).await;
    server.until(number, "撤销", |order| order.state == OrderState::Cancelled).await;
    let used = server.says_no(&boss, "/v1/house/reset", again(home.digits(&secret))).await;
    assert!(used.1.contains("用过了"), "{used:?}");
    home.half_a_minute_passes();
    let fresh = server.as_someone(&boss, Method::POST, "/v1/house/reset", again(home.digits(&secret))).await;
    server.at_step(&boss, "code").await;
    drop(machine);

    let entered = server.enter_code(&text(&fresh, "code")).await;
    let seen = server.as_someone(&entered, Method::GET, "/v1/install", Value::Null).await;
    assert_eq!((text(&seen, "step"), text(&seen, "earlier")), ("app".to_owned(), "a3-118".to_owned()));
    server.as_someone(&entered, Method::POST, "/v1/install/reuse", json!({})).await;
    let other = server.become_owner(&entered, "boss").await;
    let (status, _) = server.call_as("", &boss, Method::GET, "/v1/me", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "重置前的登录不算数");
    server.bind(&home, &other).await;
    for path in ["/v1/projects", "/v1/machines"] {
        assert_eq!(server.as_someone(&other, Method::GET, path, Value::Null).await, json!([]), "{path}");
    }
    server.furnish(&other, &code).await;
    sleep(Duration::from_millis(300)).await;
    assert_eq!(server.orders_of(&other).await, 0, "以前的订单不读回来");
    let machine = Machine::diligent(&server.url, &code);
    let second = server.places(&other, "one").await;
    server.ready(second).await;
    server.command(second, Command::Cancel).await;
    server.until(second, "撤销", |order| order.state == OrderState::Cancelled).await;
    drop(machine);

    let rounds = host.rounds().await.unwrap();
    let seen: Vec<_> = rounds.iter().map(|round| (round.number, round.active, round.orders)).collect();
    assert_eq!(seen, [(2, true, 1), (1, false, 1)]);
    assert!(host.back_to(7).await.is_err());
    host.back_to(1).await.unwrap();
    server.at_step("", "done").await;
    sleep(Duration::from_millis(300)).await;
    assert_eq!(server.orders_of(&boss).await, 1, "只看得到那一轮的");
    drop(server);
    let server = home.open().await;
    assert_eq!(server.orders_of(&boss).await, 1, "重启以后还在那一轮");
}

#[tokio::test]
async fn what_was_written_on_the_host_moves_in_once_and_digits_cannot_be_guessed() {
    let (github, database) = street().await;
    let written = Book {
        first: REPO.to_owned(),
        owner: "boss".to_owned(),
        app_id: "app-id".to_owned(),
        app_key: app::KEY.clone(),
        login_id: "app-id".to_owned(),
        login_secret: "app-secret".to_owned(),
        ..Book::default()
    };
    let machines = format!("mac-7={}", machine_token());
    let home = Home { written: Some(written), machines, ..Home::new(&github, &database) };
    let server = home.open().await;
    server.know_the_pipelines().await;
    assert_eq!(server.step("").await, "done", "已经配好的不用再装一遍");
    drop(server);

    let server = Home { later_ms: home.later_ms.clone(), ..Home::new(&github, &database) }.open().await;
    server.know_the_pipelines().await;
    let machine = server.machine();
    let number = server.place("one").await;
    server.ready(number).await;
    drop(machine);
    let (_, boss) = server.enter(&github, "boss").await;
    let seen = server.as_someone(&boss, Method::GET, "/v1/house", Value::Null).await;
    assert_eq!((seen.get("bound"), seen.get("unfinished")), (Some(&json!(false)), Some(&json!(1))));
    assert!(!seen.to_string().contains("app-secret"), "密钥不给界面：{seen}");
    for hosts in [json!(["https://lfs.example.com"]), json!(["x"])] {
        let body = json!({ "hosts": hosts });
        let (status, _) = server.call_as("", &boss, Method::PUT, "/v1/house/lfs", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let hosts = json!({ "hosts": ["lfs.example.com"] });
    server.as_someone(&boss, Method::PUT, "/v1/house/lfs", hosts.clone()).await;
    let seen = server.as_someone(&boss, Method::GET, "/v1/house", Value::Null).await;
    assert_eq!(seen.get("lfs_hosts"), hosts.get("hosts"));

    let secret = text(&server.as_someone(&boss, Method::POST, "/v1/house/digits", json!({})).await, "secret");
    let right = json!({ "code": home.digits(&secret) });
    server.as_someone(&boss, Method::PUT, "/v1/house/digits", right).await;
    for guess in 0..5 {
        let body = json!({ "code": format!("x{guess}") });
        assert_eq!(server.says_no(&boss, "/v1/house/digits", body).await.0, StatusCode::CONFLICT);
    }
    home.half_a_minute_passes();
    let right = json!({ "code": home.digits(&secret) });
    let (status, why) = server.says_no(&boss, "/v1/house/digits", right).await;
    assert_eq!((status, why.contains("15 分钟")), (StatusCode::TOO_MANY_REQUESTS, true), "{why}");
    server.client().unbind().await.unwrap();
    let seen = server.as_someone(&boss, Method::GET, "/v1/house", Value::Null).await;
    assert_eq!(seen.get("bound"), Some(&json!(false)), "手机丢了在主机上解开");
}

#[tokio::test]
async fn an_app_one_already_has_is_checked_before_it_is_used_and_can_be_changed() {
    let (github, database) = (workshop().await, Database::new().await);
    for person in ["boss", "guest"] {
        github.allow(person, "admin");
    }
    let home = Home::new(&github, &database);
    let server = home.open().await;
    let entered = server.enter_code(&server.client().reset().await.unwrap()).await;
    let pem = String::from_utf8(BASE64_STANDARD.decode(&*app::KEY).unwrap()).unwrap();
    let app = |id: &str, secret: &str, key: &str| json!({ "address": server.url, "client_id": id, "client_secret": secret, "key": key });
    let right = || app(" app-id ", "app-secret\n", &format!("\n{pem}"));
    let refused = async |body: Value, why: &str| {
        let (status, said) = server.says_no(&entered, "/v1/install/existing", body).await;
        assert_eq!((status, said.contains(why)), (StatusCode::BAD_REQUEST, true), "{said}");
        assert!(!said.contains("app-secret"), "{said}");
        assert_eq!(server.step(&entered).await, "app", "没通过的不存");
    };
    refused(app("app-id", "app-secret", "乱写的"), "私钥看不懂").await;
    refused(app("123456", "app-secret", &pem), "没有这个 Client ID").await;
    refused(app("app-id", "old", &pem), "client secret 不对").await;
    refused(right(), "私钥不是这个 App 的").await;
    github.use_app();
    github.app_goes_back_to("https://elsewhere.example.com");
    refused(right(), &format!("{}/login/callback", server.url)).await;
    github.app_goes_back_to(&server.url);
    for (permission, shown) in [("issues", "Issues 读写"), ("actions", "Actions 只读")] {
        github.app_lacks(Some(permission));
        refused(right(), shown).await;
    }
    github.app_lacks(None);
    assert_eq!(server.says_no("", "/v1/install/existing", right()).await.0, StatusCode::CONFLICT);
    for _ in 0..2 {
        server.as_someone(&entered, Method::POST, "/v1/install/existing", right()).await;
        let seen = server.as_someone(&entered, Method::GET, "/v1/install", Value::Null).await;
        assert_eq!((text(&seen, "step"), text(&seen, "app")), ("login".to_owned(), "a3-118".to_owned()));
    }

    let (way, _) = server.visit("/login?pick=1", &entered).await;
    assert!(way.ends_with("&prompt=select_account"), "换账号时让 GitHub 问一句：{way}");
    let (way, remembered) = server.visit("/login", &entered).await;
    let state = way.rsplit_once("state=").unwrap().1;
    let back = format!("/login/callback?code=code-guest&state={state}");
    let (_, guest) = server.visit(&back, &format!("{entered}; {remembered}")).await;
    server.as_someone(&entered, Method::POST, "/v1/install/existing", right()).await;
    let guest = format!("{entered}; {guest}");
    let late = server.says_no(&guest, "/v1/install/owner", json!({})).await;
    assert!(late.1.contains("再登录一次"), "换过 App 就要重新登录：{late:?}");
    let boss = server.become_owner(&entered, "boss").await;
    server.bind(&home, &boss).await;
    server.furnish(&boss, &format!("a3k_{}", "a".repeat(64))).await;
    drop(server);
    sleep(Duration::from_millis(200)).await;
    let mut store = Store::open(&database.url).await.unwrap();
    let kept: Vec<_> =
        store.people().await.unwrap().into_iter().map(|(person, _)| person.to_string()).collect();
    assert_eq!(kept, ["boss"], "没当主人的不留登录凭据");
}
