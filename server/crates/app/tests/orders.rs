#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::time::Duration;

use a3_app::{Client, Pace, World, new_order_key, serve};
use a3_fake::{Fault, GitHub, LOGIN, Machine, REPO, TOKEN};
use a3_gateway::{Access, Secret};
use a3_github::{Config, Settings, Workspace};
use a3_protocol::{OrderState, OrderView, PlaceOrder};
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    task::JoinHandle,
    time::{sleep, timeout},
};

const SOON: Duration = Duration::from_secs(20);
const ANSWER: &str = "做好了。\n<pull>\n## 做了什么\n\n一盏灯\n</pull>";
const LOG: &str = "a3-118-log";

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

impl Server {
    async fn start(github: &GitHub) -> Self {
        Self::with(github, TOKEN, &sign_key()).await
    }

    async fn with(github: &GitHub, token: &str, sign_key: &str) -> Self {
        let access = Access::parse(&admin_token(), &format!("mac-7={}", machine_token())).unwrap();
        let settings = Settings {
            repo: REPO.to_owned(),
            token: token.to_owned(),
            sign_key: sign_key.to_owned(),
            api: github.url.clone(),
            machines: access.machines().map(ToString::to_string).collect(),
            secrets: access.secrets().map(ToOwned::to_owned).collect(),
        };
        let workspace = Workspace::new(Config::parse(settings).unwrap()).unwrap();
        let quick = Duration::from_millis(5);
        let pace = Pace { refresh: Duration::from_millis(50), first_wait: quick, longest_wait: quick };
        let world = World { pace, ..World::real() };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task =
            tokio::spawn(serve(listener, access, world, None, Some(workspace), std::future::pending()));
        Self { url, task }
    }

    fn client(&self) -> Client {
        Client::new(&self.url, Secret::parse(&admin_token()).unwrap()).unwrap()
    }

    fn machine(&self, answers: &[&str]) -> Machine {
        Machine::start(&self.url, &machine_token(), answers)
    }

    async fn until(&self, number: u64, what: &str, wanted: impl Fn(&OrderState) -> bool) -> OrderView {
        let client = self.client();
        let reached = async {
            loop {
                if let Ok(order) = client.order(number).await
                    && wanted(&order.state)
                {
                    return order;
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, reached).await.unwrap_or_else(|_| panic!("没等到：{what}"))
    }

    async fn ready(&self, number: u64) -> OrderView {
        self.until(number, "PR 转正", |state| *state == OrderState::Ready).await
    }
}

fn lamp(key: &str) -> PlaceOrder {
    PlaceOrder {
        key: key.to_owned(),
        title: "做一盏灯".to_owned(),
        want: "一盏台灯".to_owned(),
        skip: "不做开关".to_owned(),
        done: "看得出是灯".to_owned(),
        expects: vec![],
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

fn check_finished(github: &GitHub, number: u64) {
    let issue = only(github.issues());
    assert_eq!(issue.get("number"), Some(&json!(number)));
    let pull = only(github.pulls());
    assert_eq!(pull.get("draft"), Some(&json!(false)));
    let body = text(&pull, "body");
    assert!(body.contains("一盏灯") && body.contains(&format!("Closes #{number}")), "{body}");
    let comments = github.comments(number);
    assert_eq!(comments.len(), 1, "{comments:?}");
    let log = github.file(LOG, &format!("orders/{number}.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 1, "{log}");
    assert_eq!(github.branches(), [LOG.to_owned(), format!("a3-118/{number}"), "main".to_owned()]);
}

#[tokio::test]
async fn an_order_leaves_everything_on_github_and_is_read_back_after_the_data_is_gone() {
    let github = GitHub::start().await;
    let server = Server::start(&github).await;
    let machine = server.machine(&[ANSWER]);
    let placed = server.client().place(&lamp(&key())).await.unwrap();
    let done = server.ready(placed.number).await;
    check_finished(&github, placed.number);
    let issue = text(&only(github.issues()), "body");
    for part in ["一盏台灯", "不做开关", "看得出是灯"] {
        assert!(issue.contains(part), "{part}");
    }
    assert_eq!(machine.seen().len(), 1);
    drop((server, machine));

    let writes = github.writes().len();
    let server = Server::start(&github).await;
    let again = server.ready(placed.number).await;
    assert_eq!(again, done);
    assert_eq!(server.client().orders().await.unwrap(), [done]);
    assert_eq!(github.writes().len(), writes);

    github.merge(placed.number + 1);
    server.until(placed.number, "合并", |state| *state == OrderState::Merged).await;
    assert_eq!(text(&only(github.issues()), "state"), "closed");
}

#[tokio::test]
async fn stopping_the_server_around_any_write_loses_and_repeats_nothing() {
    let all = {
        let github = GitHub::start().await;
        let server = Server::start(&github).await;
        let _machine = server.machine(&[ANSWER]);
        let placed = server.client().place(&lamp(&key())).await.unwrap();
        server.ready(placed.number).await;
        github.writes()
    };
    assert!(all.len() >= 10, "{all:?}");
    for (count, write) in (1..).zip(&all) {
        for fault in [Fault::HangBefore, Fault::HangAfter] {
            let (github, key) = (GitHub::start().await, key());
            github.fail(count, fault);
            let server = Server::start(&github).await;
            let machine = server.machine(&[ANSWER]);
            let (client, order) = (server.client(), lamp(&key));
            let placing = tokio::spawn(async move { client.place(&order).await });
            timeout(SOON, github.hung()).await.unwrap_or_else(|_| panic!("没走到第 {count} 次：{write}"));
            drop((server, machine));
            placing.abort();

            let server = Server::start(&github).await;
            let _machine = server.machine(&[ANSWER]);
            let placed = server.client().place(&lamp(&key)).await.unwrap();
            server.ready(placed.number).await;
            check_finished(&github, placed.number);
        }
    }
}

#[tokio::test]
async fn a_shaky_github_is_retried_without_doing_anything_twice() {
    for fault in [Fault::LostRequest, Fault::LostReply, Fault::Limited] {
        let github = GitHub::start().await;
        for write in (1..60).step_by(2) {
            github.fail(write, fault);
        }
        let server = Server::start(&github).await;
        let machine = server.machine(&[ANSWER]);
        let placed = server.client().place(&lamp(&key())).await.unwrap();
        server.ready(placed.number).await;
        check_finished(&github, placed.number);
        assert_eq!(machine.seen().len(), 1);
    }
}

#[tokio::test]
async fn work_waits_while_github_is_away() {
    let github = GitHub::start().await;
    let server = Server::start(&github).await;
    let placed = server.client().place(&lamp(&key())).await.unwrap();
    server.until(placed.number, "等机器", |state| *state == OrderState::Queued).await;
    github.set_down(true);
    let _machine = server.machine(&[ANSWER]);
    server.until(placed.number, "等着记结果", |state| matches!(state, OrderState::Recording { .. })).await;
    sleep(Duration::from_millis(50)).await;
    assert!(github.comments(placed.number).is_empty());
    github.set_down(false);
    server.ready(placed.number).await;
    check_finished(&github, placed.number);
}

#[tokio::test]
async fn placing_again_with_the_same_key_gives_the_same_order() {
    let github = GitHub::start().await;
    let server = Server::start(&github).await;
    let (client, order) = (server.client(), lamp(&key()));
    let (first, second) = tokio::join!(client.place(&order), client.place(&order));
    assert_eq!(first.unwrap().number, second.unwrap().number);
    let other = PlaceOrder { title: "做一把椅子".to_owned(), ..order };
    assert!(client.place(&other).await.unwrap_err().to_string().contains("内容不同"));
    assert_eq!(github.issues().len(), 1);
}

#[tokio::test]
async fn only_what_the_server_signed_counts() {
    let github = GitHub::start().await;
    let stranger = Server::with(&github, TOKEN, &"x".repeat(40)).await;
    let forged = stranger.client().place(&lamp(&key())).await.unwrap().number;
    let _machine = stranger.machine(&[ANSWER]);
    stranger.ready(forged).await;
    let fake_result = github.comments(forged).remove(0);
    drop(stranger);

    let server = Server::start(&github).await;
    let placed = server.client().place(&lamp(&key())).await.unwrap();
    let real = placed.number;
    server.until(real, "等机器", |state| *state == OrderState::Queued).await;
    github.add_comment(
        real,
        &fake_result.replace(&format!("\"order\":{forged}"), &format!("\"order\":{real}")),
    );
    let issue = github.issues().into_iter().find(|issue| issue.get("number") == Some(&json!(real))).unwrap();
    github.add_issue("抄来的", &text(&issue, "body"), LOGIN);
    drop(server);

    let server = Server::start(&github).await;
    let order = server.until(real, "等机器", |state| *state == OrderState::Queued).await;
    assert_eq!(order.steps, []);
    let known: Vec<_> = server.client().orders().await.unwrap().iter().map(|order| order.number).collect();
    assert_eq!(known, [real]);

    let _machine = server.machine(&[ANSWER]);
    server.ready(real).await;
    let mine = github.comments(real).pop().unwrap();
    let other = server.client().place(&lamp(&key())).await.unwrap().number;
    server.ready(other).await;
    github.add_comment(other, &mine);
    drop(server);
    let server = Server::start(&github).await;
    assert_eq!(server.ready(other).await.steps.len(), 1);
}

#[tokio::test]
async fn the_templates_of_the_project_come_first() {
    let github = GitHub::start().await;
    github.put_file(".github/PULL_REQUEST_TEMPLATE.md", "## 项目原有的\n");
    let server = Server::start(&github).await;
    let machine = server.machine(&[ANSWER]);
    let asked = |count: usize| text(machine.seen().get(count).unwrap(), "text");
    let place = async || {
        let number = server.client().place(&lamp(&key())).await.unwrap().number;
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
    let refused = server.client().place(&lamp(&key())).await.unwrap_err().to_string();
    assert!(refused.contains(".a3-118/issue.md") && refused.contains("{{怎么算做好}}"), "{refused}");
    assert_eq!(github.issues().len(), 2);
}

#[tokio::test]
async fn private_things_never_reach_github() {
    let github = GitHub::start().await;
    let server = Server::start(&github).await;
    let folder = ["D:", "work", "lamp"].join("\\");
    let wants = [format!("放在 {folder}"), "给 mac-7 做".to_owned(), format!("口令是 {}", machine_token())];
    for want in wants {
        let refused = server.client().place(&PlaceOrder { want, ..lamp(&key()) }).await.unwrap_err();
        assert!(refused.to_string().contains("GitHub 上的内容里有"), "{refused}");
    }
    assert_eq!(github.writes(), Vec::<String>::new());

    let leaking = format!("<pull>做好了，在 {folder}</pull>");
    let machine = server.machine(&[&leaking, "忘了写说明", ANSWER]);
    let placed = server.client().place(&lamp(&key())).await.unwrap();
    server.ready(placed.number).await;
    let codes: Vec<_> = machine.replies().iter().map(|reply| text(reply, "code")).collect();
    assert_eq!(codes, ["not_public", "missing_description", ""]);
    check_finished(&github, placed.number);
    let written =
        github.pulls().iter().chain(&github.issues()).map(|entry| text(entry, "body")).collect::<String>();
    for private in [&folder, "mac-7", &machine_token(), TOKEN, &sign_key(), "s-1"] {
        assert!(!written.contains(private) && !github.comments(placed.number).concat().contains(private));
    }
}

#[tokio::test]
async fn long_lists_are_read_to_the_end() {
    let github = GitHub::start().await;
    let server = Server::start(&github).await;
    let machine = server.machine(&[ANSWER]);
    for _ in 0..3 {
        github.add_issue("别人的", "和工厂没关系", "someone-else");
        let number = server.client().place(&lamp(&key())).await.unwrap().number;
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
    assert!(orders.iter().all(|order| order.steps.len() == 1 && order.state == OrderState::Ready));
}

#[tokio::test]
async fn a_bad_token_is_told_to_whoever_places_the_order() {
    let github = GitHub::start().await;
    let server = Server::with(&github, "wrong-token", &sign_key()).await;
    let refused = server.client().place(&lamp(&key())).await.unwrap_err().to_string();
    assert!(refused.contains("密钥不对") && !refused.contains("wrong-token"), "{refused}");
    assert_eq!(server.client().orders().await.unwrap(), []);
}
