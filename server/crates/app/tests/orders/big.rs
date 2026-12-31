use a3_fake::BOT;
use reqwest::Method;

use super::{app::with_app, code::Desk, *};

const PATTERNS: &str = "*.png filter=lfs diff=lfs merge=lfs -text\n";

fn oid(letter: &str) -> String {
    letter.repeat(64)
}

fn pointer(letter: &str) -> String {
    format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 6\n", oid(letter))
}

pub(crate) struct Job<'a> {
    server: &'a Server,
    pub(crate) desk: Desk,
    path: String,
    run: String,
    number: u64,
}

impl<'a> Job<'a> {
    pub(crate) async fn start(server: &'a Server, github: &GitHub, cookie: Option<&str>) -> Self {
        let desk = Desk::new(github);
        let path = control::code_path(server).await;
        let number = match cookie {
            Some(cookie) => server.places(cookie, "write").await,
            None => server.place("write").await,
        };
        let working = |order: &OrderView| matches!(order.state, OrderState::Working { .. });
        let OrderState::Working { run, .. } = server.until(number, "在做", working).await.state else {
            panic!("没有在做")
        };
        let (machine, told) = (format!("Bearer {}", machine_token()), json!({ "session": "s-main" }));
        server.call_as(&machine, "", Method::POST, &format!("/v1/runs/{run}/session"), told).await;
        desk.clone(format!("{}{path}", server.url), format!("a3-118/{number}")).await;
        desk.commit(".gitattributes", PATTERNS);
        Self { server, desk, path, run, number }
    }

    pub(crate) async fn finish(&self) -> u64 {
        let pull = format!("## 做了什么\n\n一盏灯\n\nCloses #{}", self.number);
        let passed = json!({ "kind": "delivered", "session": "s-main", "verdict": "passed", "note": "好了", "pull": pull });
        let machine = format!("Bearer {}", machine_token());
        let path = format!("/v1/runs/{}/result", self.run);
        let (status, reply) = self.server.call_as(&machine, "", Method::POST, &path, passed).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        self.number
    }

    pub(crate) async fn hand_in(&self) -> (StatusCode, Value) {
        self.server.hand_code(&machine_token(), &self.run, "s-main", &self.desk.bundle()).await
    }

    async fn ask(&self, place: &str, way: &str, oid: &str) -> (StatusCode, Value) {
        let url = format!("{}{}/info/lfs{place}/objects/batch", self.server.url, self.path);
        let body = json!({ "operation": way, "objects": [{ "oid": oid, "size": 6 }] });
        let request = browser().post(url).header("content-type", "application/vnd.git-lfs+json");
        let reply = request.body(body.to_string()).send().await.unwrap();
        (reply.status(), reply.json().await.unwrap_or_default())
    }

    fn upload(&self) -> String {
        format!("/{}/s-main", self.run)
    }
}

fn link(reply: &Value, way: &str) -> String {
    let found = reply.pointer(&format!("/objects/0/actions/{way}/href")).and_then(Value::as_str);
    found.unwrap_or_else(|| panic!("{reply}")).to_owned()
}

#[tokio::test]
async fn big_files_go_straight_to_the_store_before_the_code_is_pushed() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let _machine = server.acting(|_| Vec::new());
    let job = Job::start(&server, &github, None).await;
    job.desk.commit("灯.png", &pointer("a"));
    job.desk.commit("灯.png", &pointer("b"));

    let (status, reply) = job.hand_in().await;
    assert_eq!(status, StatusCode::CONFLICT, "{reply}");
    let said = text(&reply, "message");
    let command = format!("/info/lfs/{}/s-main", job.run);
    for part in ["2 个", "灯.png", "lfs push --object-id origin", &oid("a"), &oid("b"), &command] {
        assert!(said.contains(part), "{part}：{said}");
    }

    for letter in ["a", "b"] {
        let (status, reply) = job.ask(&job.upload(), "upload", &oid(letter)).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        assert!(reply.pointer("/objects/0/actions/verify").is_none(), "核对由工厂做：{reply}");
        assert!(!reply.to_string().contains("Basic"), "不能带着授权：{reply}");
        if letter == "b" {
            let (_, reply) = job.hand_in().await;
            assert!(text(&reply, "message").contains("1 个"), "只差一个：{reply}");
        }
        browser().put(link(&reply, "upload")).body("一盏灯").send().await.unwrap();
    }
    let (status, reply) = job.hand_in().await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert!(job.ask(&job.upload(), "upload", &oid("a")).await.1.pointer("/objects/0/actions").is_none());

    let (status, reply) = job.ask("", "download", &oid("b")).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let got = browser().get(link(&reply, "download")).send().await.unwrap().text().await.unwrap();
    assert_eq!(got, "一盏灯");
    let (_, reply) = job.ask("", "download", &oid("c")).await;
    assert_eq!(reply.pointer("/objects/0/error/code"), Some(&json!(404)), "{reply}");
}

#[tokio::test]
async fn uploading_is_done_in_the_name_of_whoever_placed_the_order() {
    let (github, database) = (workshop().await, Database::new().await);
    github.allow("helper", "write");
    let server = with_app(&github, &database).await;
    let (_, helper) = server.enter(&github, "helper").await;
    let _machine = server.acting(|_| Vec::new());
    let job = Job::start(&server, &github, Some(&helper)).await;
    let (status, reply) = job.ask(&job.upload(), "upload", &oid("a")).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert!(!reply.to_string().contains("ghu_") && !reply.to_string().contains("Basic"), "{reply}");
    job.ask("", "download", &oid("a")).await;
    assert_eq!(github.asked_for_big_files(), ["helper upload".to_owned(), format!("{BOT} download")]);
}

#[tokio::test]
async fn only_the_session_doing_the_work_can_upload() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let _machine = server.acting(|_| Vec::new());
    let job = Job::start(&server, &github, None).await;
    let (status, reply) = job.ask("", "upload", &oid("a")).await;
    assert!(status == StatusCode::CONFLICT && text(&reply, "message").contains("只能拉"), "{reply}");
    assert_eq!(job.ask(&format!("/{}/s-other", job.run), "upload", &oid("a")).await.0, StatusCode::CONFLICT);
    assert_eq!(job.ask("/run-000000000000/s-main", "upload", &oid("a")).await.0, StatusCode::NOT_FOUND);
    let wrong = Job { path: job.path.replace("a3g_", "a3g_0"), desk: Desk::new(&github), ..job };
    assert_eq!(wrong.ask("", "download", &oid("a")).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(github.asked_for_big_files(), Vec::<String>::new(), "一次都没有带着授权去问");
}

#[tokio::test]
async fn a_store_of_their_own_must_be_trusted_first() {
    let (github, database) = (workshop().await, Database::new().await);
    github.put_file(".lfsconfig", &format!("[lfs]\n\turl = {}/{REPO}.git/own\n", github.url));
    let host = github.url.strip_prefix("http://").unwrap().to_owned();
    for hosts in [Vec::new(), vec!["example.com".to_owned()], vec![host.clone()]] {
        let trusted = hosts.contains(&host);
        let opening = Opening { database: Some(&database), lfs_hosts: hosts, ..Opening::new(&github) };
        let server = opening.open().await;
        let _machine = server.acting(|_| Vec::new());
        let path = control::code_path(&server).await;
        let job = Job { server: &server, desk: Desk::new(&github), path, run: String::new(), number: 0 };
        let (status, reply) = job.ask("", "download", &oid("a")).await;
        if trusted {
            assert_eq!(status, StatusCode::OK, "{reply}");
        } else {
            assert!(text(&reply, "message").contains("A3_LFS_HOSTS"), "{reply}");
            assert_eq!(github.asked_for_big_files(), Vec::<String>::new(), "没说信得过，授权不能带过去");
        }
    }
    assert_eq!(github.asked_for_big_files().len(), 1);
}
