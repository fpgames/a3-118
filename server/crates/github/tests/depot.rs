#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, id},
    sync::atomic::{AtomicU32, Ordering},
};

use a3_core::{Code, OrderId};
use a3_github::{Author, CodeError, Config, Depot, Settings, Workspace};

static COUNT: AtomicU32 = AtomicU32::new(0);

struct Yard {
    root: PathBuf,
    depot: Depot,
}

impl Drop for Yard {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.root));
    }
}

fn home(root: &str) -> String {
    ["", root, "someone", ""].join("/")
}

fn git(folder: &Path, args: &[&str]) -> String {
    let who =
        ["-c", "user.name=someone", "-c", "user.email=someone@example.com", "-c", "core.autocrlf=false"];
    let raw = ["-c", "filter.lfs.process=", "-c", "filter.lfs.clean=", "-c", "filter.lfs.required=false"];
    let done = Command::new("git").current_dir(folder).args(who).args(raw).args(args).output().unwrap();
    let said = String::from_utf8_lossy(&done.stdout).trim().to_owned();
    assert!(done.status.success(), "git {args:?}：{}", String::from_utf8_lossy(&done.stderr));
    said
}

impl Yard {
    fn new() -> Self {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let root = env::temp_dir().join(format!("a3-118-yard-{}-{count}", id()));
        fs::create_dir_all(root.join("remote")).unwrap();
        git(&root.join("remote"), &["init", "-q", "--bare", "-b", "main"]);
        let remote = root.join("remote").to_str().unwrap().to_owned();
        git(&root, &["clone", "-q", &remote, "desk"]);
        let settings = Settings {
            repo: "someone/game".to_owned(),
            token: "code-token-123456".to_owned(),
            app_id: String::new(),
            app_key: String::new(),
            sign_key: "k".repeat(40),
            api: "http://127.0.0.1:1".to_owned(),
            web: "http://127.0.0.1:1".to_owned(),
            machines: vec!["mac-7".to_owned()],
            secrets: vec!["admin-token-123456".to_owned()],
            lfs_hosts: Vec::new(),
        };
        let screen = Workspace::new(Config::parse(settings).unwrap()).unwrap().screen();
        let yard = Self { depot: Depot::local(remote, screen, root.join("depot")), root };
        yard.write("README.md", &format!("# 旧的\n{}以前就有\n", home("Users")));
        yard.commit("开头");
        yard.git(&["push", "-q", "origin", "HEAD:main"]);
        yard.git(&["checkout", "-q", "-b", "work"]);
        yard.git(&["commit", "-q", "--allow-empty", "-m", "开始做 12 号订单"]);
        yard.git(&["push", "-q", "origin", "HEAD:refs/heads/a3-118/12"]);
        yard
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.root.join("desk"), args)
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.root.join("desk").join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A", "-f"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn bundle(&self, range: &[&str]) -> Vec<u8> {
        let file = self.root.join("code.bundle");
        self.git(&[&["bundle", "create", "-q", file.to_str().unwrap()], range].concat());
        fs::read(file).unwrap()
    }

    async fn push(&self) -> Result<Code, CodeError> {
        self.depot.push(OrderId(12), None, &self.bundle(&["HEAD", "--not", "--remotes=origin"]), None).await
    }

    async fn refused(&self) -> String {
        let before = self.there("a3-118/12");
        let Err(CodeError::Refused(reason)) = self.push().await else { panic!("应该不收") };
        assert_eq!(self.there("a3-118/12"), before, "不收的时候什么都不能推");
        reason
    }

    fn there(&self, branch: &str) -> String {
        git(&self.root.join("remote"), &["rev-parse", &format!("refs/heads/{branch}")])
    }

    fn start_over(&self) {
        self.git(&["reset", "-q", "--hard", "origin/a3-118/12"]);
        self.git(&["clean", "-qfdx"]);
    }
}

#[tokio::test]
async fn commits_reach_only_the_branch_of_the_order() {
    let yard = Yard::new();
    let main = yard.there("main");
    yard.write("src/灯.rs", "fn lamp() {}\nfn off() {}\n");
    yard.commit("加一盏灯");
    yard.write("README.md", &format!("# 新的\n{}以前就有\n", home("Users")));
    yard.commit("改说明");
    let code = yard.push().await.unwrap();
    let head = yard.git(&["rev-parse", "HEAD"]);
    assert_eq!(code, Code { commit: head.clone(), commits: 2, files: 2, added: 3, removed: 1 });
    assert_eq!((yard.there("a3-118/12"), yard.there("main")), (head, main));

    yard.write("src/灯.rs", "fn lamp() {}\n");
    yard.commit("不要开关");
    let bundle = yard.bundle(&["HEAD", "--not", "origin/main"]);
    let code = yard.depot.push(OrderId(12), None, &bundle, None).await.unwrap();
    assert_eq!((code.commits, code.files, code.added, code.removed), (3, 2, 2, 1));
    let again = yard.depot.push(OrderId(12), None, &bundle, None).await.unwrap();
    assert_eq!(again, code, "同一个包再推一次，结果一样");
}

#[tokio::test]
async fn work_that_others_pushed_is_never_overwritten() {
    let yard = Yard::new();
    let start = yard.git(&["rev-parse", "HEAD"]);
    yard.write("a.txt", "一\n");
    yard.commit("先来的");
    yard.push().await.unwrap();
    yard.git(&["reset", "-q", "--hard", &start]);
    yard.write("b.txt", "二\n");
    yard.commit("后来的");
    assert!(yard.refused().await.contains("会盖掉它们"));

    yard.git(&["fetch", "-q", "origin"]);
    yard.git(&["merge", "-q", "--no-edit", "origin/a3-118/12"]);
    let code = yard.push().await.unwrap();
    assert_eq!((code.commits, code.files), (2, 2));
}

#[tokio::test]
async fn what_came_with_the_main_branch_is_not_blamed_on_the_order() {
    let yard = Yard::new();
    yard.write("a.txt", "一\n");
    yard.commit("这张单的");
    yard.git(&["checkout", "-q", "-b", "other", "origin/main"]);
    yard.write(".github/workflows/check.yml", &format!("on: push\n# {}x\n", home("home")));
    yard.commit("别人在主线上改的");
    yard.git(&["push", "-q", "origin", "HEAD:main"]);
    yard.git(&["checkout", "-q", "work"]);
    yard.git(&["merge", "-q", "--no-edit", "other"]);
    let code = yard.push().await.unwrap();
    assert_eq!((code.commits, code.files), (1, 1));
}

#[tokio::test]
async fn a_folder_the_project_already_has_can_be_changed() {
    let yard = Yard::new();
    yard.git(&["checkout", "-q", "-b", "other", "origin/main"]);
    yard.write("in/words.txt", "一\n");
    yard.commit("项目自己的 in 文件夹");
    yard.git(&["push", "-q", "origin", "HEAD:main"]);
    yard.git(&["checkout", "-q", "work"]);
    yard.git(&["merge", "-q", "--no-edit", "other"]);
    yard.write("in/words.txt", "二\n");
    yard.commit("改项目自己的");
    assert_eq!(yard.push().await.unwrap().files, 1);
}

#[tokio::test]
async fn what_is_slipped_into_a_merge_is_seen() {
    let yard = Yard::new();
    yard.git(&["checkout", "-q", "-b", "other", "origin/main"]);
    yard.write("b.txt", "主线\n");
    yard.commit("别人在主线上改的");
    yard.git(&["push", "-q", "origin", "HEAD:main"]);
    yard.git(&["checkout", "-q", "work"]);
    yard.git(&["merge", "-q", "--no-commit", "--no-ff", "other"]);
    yard.write("c.txt", &format!("{}a.txt\n", home("Users")));
    yard.commit("合进来");
    assert!(yard.refused().await.contains("c.txt 第 1 行有本机路径"));
}

#[tokio::test]
async fn nothing_is_left_behind_after_a_push() {
    let yard = Yard::new();
    yard.write("a.txt", "一\n");
    yard.commit("一");
    yard.push().await.unwrap();
    let depot = yard.root.join("depot");
    assert_eq!(git(&depot, &["for-each-ref", "--format=%(refname)"]), "refs/a3-118/main");
    let left: Vec<_> = fs::read_dir(&depot).unwrap().map(|entry| entry.unwrap().path()).collect();
    assert!(!left.iter().any(|path| path.extension().is_some_and(|end| end == "bundle")), "{left:?}");
}

#[tokio::test]
async fn far_too_many_commits_are_sent_back() {
    let yard = Yard::new();
    let base = yard.git(&["rev-parse", "HEAD"]);
    let one = |count: u32| {
        let from = if count == 1 { format!("from {base}\n") } else { String::new() };
        let who = "committer someone <someone@example.com> 1700000000 +0000";
        let file = format!("M 100644 inline a.txt\ndata 4\n{count:03}\n");
        format!("commit refs/heads/many\n{who}\ndata 1\nx\n{from}{file}\n")
    };
    let stream: String = (1..=201).map(one).collect();
    let list = yard.root.join("many");
    fs::write(&list, stream).unwrap();
    let desk = yard.root.join("desk");
    let input = fs::File::open(list).unwrap();
    let done = Command::new("git").current_dir(desk).args(["fast-import", "--quiet"]).stdin(input).status();
    assert!(done.unwrap().success());
    yard.git(&["reset", "-q", "--hard", "many"]);
    assert!(yard.refused().await.contains("最多 200 个"));
}

#[tokio::test]
async fn secrets_and_private_places_never_leave() {
    let yard = Yard::new();
    let token = format!("ghp_{}", "a".repeat(30));
    let cases = [
        (format!("let key = \"{token}\";"), "密钥"),
        ("口令 admin-token-123456".to_owned(), "密钥"),
        (format!("open(\"{}a.txt\")", home("Users")), "本机路径"),
        (["C:", "Users", "someone", "a.txt"].join("\\"), "本机路径"),
        ("在 mac-7 上试过".to_owned(), "机器名 mac-7"),
    ];
    for (line, what) in cases {
        yard.start_over();
        yard.write("src/a.rs", &format!("第一行\n第二行\n{line}\n"));
        yard.commit("改一下");
        let reason = yard.refused().await;
        assert!(reason.contains("src/a.rs 第 3 行有") && reason.contains(what), "{reason}");
        assert!(!reason.contains(&token) && !reason.contains("admin-token"), "密钥不能跟着原因说出去");

        yard.write("src/a.rs", "第一行\n");
        yard.commit("补一个提交去掉");
        assert!(yard.refused().await.contains("补一个提交也去不掉"));
    }
    yard.start_over();
    yard.write("src/a.rs", "第一行\n");
    yard.commit("在 mac-7 上写的");
    assert!(yard.refused().await.contains("提交说明或者作者名里有机器名"));
}

#[tokio::test]
async fn things_that_are_not_the_work_are_sent_back() {
    let yard = Yard::new();
    let cases = [
        (".github/workflows/check.yml", "on: push\n", "要人自己改"),
        ("out/图.md", "一\n", "放东西的文件夹"),
        (".claude/skills/do", "一\n", "放东西的文件夹"),
        ("big.png", "version https://git-lfs.github.com/spec/v1\noid sha256:00\nsize 1\n", ".gitattributes"),
    ];
    for (path, text, why) in cases {
        yard.start_over();
        yard.write(path, text);
        yard.commit("改一下");
        let reason = yard.refused().await;
        assert!(reason.contains(path) && reason.contains(why), "{reason}");
    }

    yard.start_over();
    yard.git(&["commit", "-q", "--allow-empty", "-m", "什么都没改"]);
    assert!(yard.refused().await.contains("没有改动"));
    let Err(CodeError::Refused(reason)) = yard.depot.push(OrderId(12), None, b"not a bundle", None).await
    else {
        panic!("乱写的包不该收")
    };
    assert!(reason.contains("包打不开"), "{reason}");

    yard.write("a.txt", "一\n");
    yard.commit("一");
    yard.write("a.txt", "二\n");
    yard.commit("二");
    let partial = yard.bundle(&["HEAD~1..HEAD"]);
    let Err(CodeError::Refused(reason)) = yard.depot.push(OrderId(12), None, &partial, None).await else {
        panic!("缺提交的包不该收")
    };
    assert!(reason.contains("缺前面的提交"), "{reason}");
}

#[tokio::test]
async fn an_order_without_a_branch_gets_nothing() {
    let yard = Yard::new();
    yard.write("a.txt", "一\n");
    yard.commit("一");
    let bundle = yard.bundle(&["HEAD", "--not", "--remotes=origin"]);
    assert!(matches!(yard.depot.push(OrderId(13), None, &bundle, None).await, Err(CodeError::Down(_))));
    let told = Command::new("git").current_dir(yard.root.join("remote")).args(["branch", "--list"]).output();
    assert!(!String::from_utf8_lossy(&told.unwrap().stdout).contains("a3-118/13"));
}

#[tokio::test]
async fn an_author_made_up_from_the_name_of_the_computer_is_sent_back() {
    let yard = Yard::new();
    for host in ["studio.local", "studio", "studio.(none)"] {
        yard.start_over();
        yard.write("a.txt", "一\n");
        yard.git(&["add", "-A"]);
        let made_up = format!("user.email=someone@{host}");
        yard.git(&["-c", &made_up, "commit", "-q", "-m", "一"]);
        let reason = yard.refused().await;
        assert!(reason.contains("作者邮箱") && !reason.contains("studio"), "{reason}");
    }
    yard.git(&["commit", "-q", "--amend", "--no-edit", "--reset-author"]);
    assert_eq!(yard.push().await.unwrap().commits, 1);
}

#[tokio::test]
async fn writing_it_another_way_does_not_get_it_through() {
    let yard = Yard::new();
    let place = home("Users");
    let token = format!("ghp_{}", "a".repeat(30));
    let ways = [
        place.replace('/', "\\/"),
        place.replace('/', "&#47;"),
        place.replace('/', "&#x2F;"),
        place.replace('/', "%2f"),
        place.replace('/', "\\u002f"),
        place.replace('/', "&sol;"),
        token.replace('_', "&#95;"),
    ];
    for way in ways {
        yard.start_over();
        yard.write("README.md", &format!("装在 <code>{way}</code>\n"));
        yard.commit("改一下");
        let reason = yard.refused().await;
        assert!(
            reason.contains("README.md 第 1 行有") && reason.contains("不许换个写法"),
            "{way} → {reason}"
        );
    }
    yard.start_over();
    yard.write("README.md", "100%25 &amp; a\\/b &#20320; https:\\/\\/a.example.com\\/home\n");
    yard.commit("平常的写法");
    assert_eq!(yard.push().await.unwrap().files, 1);
}

#[tokio::test]
async fn names_of_files_and_authors_are_looked_at_too() {
    let yard = Yard::new();
    yard.write("notes/mac-7.md", "一\n");
    yard.commit("一");
    let reason = yard.refused().await;
    assert!(reason.contains("有个文件的名字里有机器名"), "{reason}");
    yard.start_over();
    yard.write("a.txt", "一\n");
    yard.git(&["add", "-A"]);
    yard.git(&["-c", "user.name=mac-7", "commit", "-q", "-m", "一"]);
    let reason = yard.refused().await;
    assert!(reason.contains("作者名里有机器名"), "{reason}");
}

#[tokio::test]
async fn commits_are_written_by_whoever_placed_the_order() {
    let yard = Yard::new();
    let email = "6+writer@users.noreply.github.com".to_owned();
    let writer = Author { name: "writer".to_owned(), email };
    let pushed = async || {
        let bundle = yard.bundle(&["HEAD", "--not", "--remotes=origin"]);
        yard.depot.push(OrderId(12), Some(&writer), &bundle, None).await
    };
    yard.write("灯.txt", "亮\n");
    yard.commit("加一盏灯");
    let Err(CodeError::Refused(reason)) = pushed().await else { panic!("应该不收") };
    let who = "--author=\"writer <6+writer@users.noreply.github.com>\"";
    assert!(reason.contains(who) && reason.contains("git commit --amend --no-edit"), "{reason}");
    yard.git(&[
        "commit",
        "-q",
        "--amend",
        "--no-edit",
        "--author=writer <6+writer@users.noreply.github.com>",
    ]);
    assert_eq!(pushed().await.unwrap().commits, 1);
    let last = yard.there("a3-118/12");
    assert_eq!(yard.git(&["log", "-1", "--format=%an %cn", &last]), "writer someone");
}

#[tokio::test]
async fn files_that_go_to_lfs_must_really_be_pointers() {
    let yard = Yard::new();
    let pointer = |size: &str| {
        let oid = "ab".repeat(32);
        format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {size}\n")
    };
    yard.write(".gitattributes", "*.png filter=lfs diff=lfs merge=lfs -text\n");
    yard.write("图 一.png", &pointer("7"));
    yard.commit("加一张图");
    let reason = yard.refused().await;
    assert!(reason.contains("没有放大文件的地方"), "{reason}");
    for text in ["真的图".to_owned(), "真的图".repeat(600), pointer("很大"), pointer("7") + "多一行\n"]
    {
        yard.start_over();
        yard.write(".gitattributes", "*.png filter=lfs diff=lfs merge=lfs -text\n");
        yard.write("图 一.png", &text);
        yard.commit("加一张图");
        let reason = yard.refused().await;
        assert!(reason.contains("图 一.png 该走 Git LFS") && reason.contains("git lfs install"), "{reason}");
    }
}
