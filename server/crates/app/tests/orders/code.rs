use std::{
    fs,
    path::{Path, PathBuf},
    process::Command as Quick,
};

use reqwest::Method;

use super::*;

pub(crate) struct Desk {
    root: PathBuf,
}

impl Drop for Desk {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.root));
    }
}

fn git(folder: &Path, args: &[&str]) -> String {
    let who =
        ["-c", "user.name=someone", "-c", "user.email=someone@example.com", "-c", "core.autocrlf=false"];
    let raw = ["-c", "filter.lfs.process=", "-c", "filter.lfs.clean=", "-c", "filter.lfs.required=false"];
    let done = Quick::new("git").current_dir(folder).args(who).args(raw).args(args).output().unwrap();
    assert!(done.status.success(), "git {args:?}：{}", String::from_utf8_lossy(&done.stderr));
    String::from_utf8_lossy(&done.stdout).trim().to_owned()
}

async fn clone(root: &Path, url: String, branch: String) {
    let root = root.to_owned();
    let cloned = move || git(&root, &["clone", "-q", "-b", &branch, &url, "desk"]);
    tokio::task::spawn_blocking(cloned).await.unwrap();
}

impl Desk {
    pub(crate) async fn clone(&self, url: String, branch: String) {
        clone(&self.root, url, branch).await;
    }

    pub(crate) fn new(github: &GitHub) -> Self {
        let root = env::temp_dir().join(format!("a3-118-desk-{}", new_order_key()));
        fs::create_dir_all(root.join("remote")).unwrap();
        git(&root.join("remote"), &["init", "-q", "--bare", "-b", "main"]);
        git(&root, &["clone", "-q", "remote", "first"]);
        let first = root.join("first");
        fs::write(first.join("README.md"), "# 游戏\n").unwrap();
        git(&first, &["add", "-A"]);
        git(&first, &["commit", "-q", "-m", "开头"]);
        git(&first, &["push", "-q", "origin", "HEAD:main"]);
        github.keep_code(root.join("remote"));
        Self { root }
    }

    pub(crate) fn commit(&self, name: &str, text: &str) {
        let desk = self.root.join("desk");
        fs::write(desk.join(name), text).unwrap();
        git(&desk, &["add", "-A"]);
        git(&desk, &["commit", "-q", "-m", "改一下"]);
    }

    pub(crate) fn sneak(&self, branch: &str) {
        self.commit("夹带.txt", "没经过工厂\n");
        git(&self.root.join("desk"), &["push", "-q", "../remote", &format!("HEAD:{branch}")]);
    }

    pub(crate) fn put_back(&self, branch: &str) {
        self.undo();
        git(&self.root.join("desk"), &["push", "-q", "-f", "../remote", &format!("HEAD:{branch}")]);
    }

    fn undo(&self) {
        git(&self.root.join("desk"), &["reset", "-q", "--hard", "HEAD~1"]);
    }

    pub(crate) fn bundle(&self) -> Vec<u8> {
        let desk = self.root.join("desk");
        git(&desk, &["bundle", "create", "-q", "../code.bundle", "HEAD", "--not", "--remotes"]);
        fs::read(self.root.join("code.bundle")).unwrap()
    }

    fn there(&self, branch: &str) -> String {
        git(&self.root.join("remote"), &["log", "--format=%s", branch])
    }
}

impl Server {
    pub(crate) async fn hand_code(
        &self,
        token: &str,
        run: &str,
        session: &str,
        bundle: &[u8],
    ) -> (StatusCode, Value) {
        let edge = "edge-of-the-parts";
        let part = |about: &str| format!("--{edge}\r\ncontent-disposition: form-data; {about}\r\n\r\n");
        let mut body = format!("{}{session}\r\n", part("name=\"session\"")).into_bytes();
        body.extend(part("name=\"code\"; filename=\"code.bundle\"").into_bytes());
        body.extend(bundle);
        body.extend(format!("\r\n--{edge}--\r\n").into_bytes());
        let request = browser().post(format!("{}/v1/runs/{run}/code", self.url)).bearer_auth(token);
        let request = request.header("content-type", format!("multipart/form-data; boundary={edge}"));
        let reply = request.body(body).send().await.unwrap();
        (reply.status(), reply.json().await.unwrap_or_default())
    }
}

#[tokio::test]
async fn code_written_on_a_machine_ends_up_on_the_branch_of_its_order() {
    let (github, database) = (workshop().await, Database::new().await);
    let desk = Desk::new(&github);
    let server = Server::with(&github, &database).await;
    let path = control::code_path(&server).await;
    let machine = server.acting(|_| Vec::new());
    let number = server.place("write").await;
    let working = |order: &OrderView| matches!(order.state, OrderState::Working { .. });
    let order = server.until(number, "在做", working).await;
    let OrderState::Working { run, .. } = order.state else { panic!("{:?}", order.state) };
    let work = machine.seen().pop().unwrap();
    assert_eq!(work.get("expects"), Some(&json!(["code"])));
    let bearer = format!("Bearer {}", machine_token());
    let post = async |path: String, body: Value| server.call_as(&bearer, "", Method::POST, &path, body).await;
    post(format!("/v1/runs/{run}/session"), json!({ "session": "s-main" })).await;

    let branch = format!("a3-118/{number}");
    clone(&desk.root, format!("{}{path}", server.url), branch.clone()).await;
    let passed = json!({ "kind": "delivered", "session": "s-main", "verdict": "passed", "note": "好了",
        "pull": format!("## 做了什么\n\n一盏灯\n\nCloses #{number}") });
    let (status, reply) = post(format!("/v1/runs/{run}/result"), passed.clone()).await;
    assert_eq!((status, text(&reply, "code").as_str()), (StatusCode::CONFLICT, "missing_files"));
    assert!(text(&reply, "message").contains("代码"), "{reply}");

    desk.commit("灯.rs", &format!("let key = \"ghp_{}\";\n", "a".repeat(30)));
    let (status, reply) = server.hand_code(&machine_token(), &run, "s-main", &desk.bundle()).await;
    assert_eq!((status, text(&reply, "code").as_str()), (StatusCode::CONFLICT, "bad_code"));
    assert!(text(&reply, "message").contains("灯.rs 第 1 行有密钥"), "{reply}");
    assert_eq!(desk.there(&branch), "开头", "有密钥的提交不能出去");
    desk.undo();

    desk.commit("灯.rs", "fn lamp() {}\n");
    let bundle = desk.bundle();
    let (status, _) = server.hand_code(&admin_token(), &run, "s-main", &bundle).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = server.hand_code(&machine_token(), &run, "s-worker", &bundle).await;
    assert_eq!(status, StatusCode::CONFLICT, "协同会话不能推");
    for _ in 0..2 {
        let (status, reply) = server.hand_code(&machine_token(), &run, "s-main", &bundle).await;
        assert_eq!((status, reply.get("commits")), (StatusCode::OK, Some(&json!(1))), "{reply}");
        let page = format!("{}/someone/game/blob/{}", github.url, text(&reply, "commit"));
        assert_eq!(text(&reply, "page"), page);
    }
    assert_eq!((desk.there(&branch).as_str(), desk.there("main").as_str()), ("改一下\n开头", "开头"));

    post(format!("/v1/runs/{run}/result"), passed).await;
    let order = server.ready(number).await;
    let code = order.attempts[0].code.clone().unwrap();
    assert_eq!((code.commits, code.files, code.added), (1, 1, 1));
    assert!(github.comments(number)[0].contains("代码推到了"), "{:?}", github.comments(number));
    let news = server.client().events(number).await.unwrap();
    let pushes = news.iter().filter(|event| matches!(event.news, NewsView::Pushed { commits: 1, .. }));
    assert_eq!(pushes.count(), 1, "同一个包推两次，只记一次");
    let (status, _) = server.hand_code(&machine_token(), &run, "s-main", &bundle).await;
    assert_eq!(status, StatusCode::CONFLICT, "交完结论就不能再推");
}
