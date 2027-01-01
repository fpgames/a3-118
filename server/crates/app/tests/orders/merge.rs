use a3_fake::BOT;
use a3_protocol::EventView;
use reqwest::Method;

use super::{app::KEY, big::Job, formal::report, *};

const MERGE: Command = Command::Merge;

async fn owned(github: &GitHub, database: &Database) -> Server {
    for person in ["boss", "chief"] {
        github.allow(person, "admin");
    }
    github.use_app();
    let opening = Opening { database: Some(database), app_key: &KEY, owner: "boss", ..Opening::new(github) };
    opening.open().await
}

impl Server {
    async fn merge_as(&self, cookie: &str, number: u64) -> (StatusCode, Value) {
        let order = json!({ "key": new_command_key().to_string(), "command": { "kind": "merge" } });
        self.call_as("", cookie, Method::POST, &format!("/v1/orders/{number}/commands"), order).await
    }

    async fn merged(&self, number: u64) -> OrderView {
        self.until(number, "合并", |order| order.state == OrderState::Merged).await
    }

    async fn unmerged(&self, number: u64) -> String {
        let told =
            |order: &OrderView| order.merging.as_ref().is_some_and(|merging| merging.problem.is_some());
        let order = self.until(number, "说明没合上", told).await;
        assert!(order.state == OrderState::Ready && order.can.contains(&CommandKind::Merge), "{order:?}");
        order.merging.unwrap().problem.unwrap()
    }
}

#[tokio::test]
async fn only_the_owner_of_the_factory_can_merge_and_the_factory_does_it() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = owned(&github, &database).await;
    let _machine = server.machine();
    let (_, boss) = server.enter(&github, "boss").await;
    let (_, chief) = server.enter(&github, "chief").await;
    let number = server.places(&chief, "one").await;
    server.ready(number).await;

    let can = async |cookie: &str| {
        let path = format!("/v1/orders/{number}");
        let shown = server.as_someone(cookie, Method::GET, &path, Value::Null).await;
        shown.get("can").unwrap().to_string()
    };
    assert!(can(&boss).await.contains("merge") && !can(&chief).await.contains("merge"), "不是主人的看不到");
    let (status, reply) = server.merge_as(&chief, number).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "项目的管理员也不行：{reply}");
    assert_eq!(github.merges(), Vec::<String>::new());

    let (status, reply) = server.merge_as(&boss, number).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let order = server.merged(number).await;
    assert_eq!(github.merges(), [format!("{BOT} #{} squash", order.pull.unwrap())]);
    assert!(github.comments(number).iter().any(|said| said.contains("boss 在工厂里点了合并")));
    let news = server.client().events(number).await.unwrap();
    let said = |event: &&EventView| matches!(&event.news, NewsView::Commanded { by, command: CommandKind::Merge, .. } if by == "boss");
    assert_eq!(news.iter().filter(said).count(), 1);
    assert_eq!(news.iter().filter(|event| event.news == NewsView::Merged).count(), 1);
    let (status, _) = server.merge_as(&boss, number).await;
    assert_eq!(status, StatusCode::CONFLICT, "合过了");
}

#[tokio::test]
async fn what_github_will_not_merge_stays_and_can_be_tried_again() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let _machine = server.machine();
    let number = server.place("one").await;
    server.ready(number).await;
    let cases = [
        ("Required status check \"PR description\" is expected.", "必需的检查还没有通过"),
        ("Cannot update this protected ref.", "没有放行工厂"),
        ("Pull Request is not mergeable", "和主线有冲突"),
        ("At least 1 approving review is required", "还缺人"),
        ("Something new", "Something new"),
    ];
    for (reason, shown) in cases {
        github.refuse_merging(Some(reason));
        server.command(number, MERGE).await;
        let problem = server.unmerged(number).await;
        assert!(problem.contains(shown) && problem.contains(reason), "{problem}");
    }
    assert_eq!(github.merges(), Vec::<String>::new());
    github.refuse_merging(None);
    server.command(number, MERGE).await;
    assert_eq!(server.merged(number).await.merging.unwrap().problem, None);
    assert_eq!(github.merges().len(), 1);
}

#[tokio::test]
async fn a_merge_happens_once_whatever_breaks_in_between() {
    for fault in [Fault::LostRequest, Fault::LostReply, Fault::HangBefore, Fault::HangAfter] {
        let hangs = matches!(fault, Fault::HangBefore | Fault::HangAfter);
        let (github, database) = (workshop().await, Database::new().await);
        let server = Server::with(&github, &database).await;
        let machine = server.machine();
        let number = server.place("one").await;
        server.ready(number).await;
        github.fail(github.writes().len() + 1, fault);
        server.command(number, MERGE).await;
        if hangs {
            timeout(SOON, github.hung()).await.expect("该停在合并那一下");
            drop((server, machine));
            let order = Server::with(&github, &database).await.merged(number).await;
            assert_eq!(order.merging.unwrap().problem, None);
        } else {
            assert_eq!(server.merged(number).await.merging.unwrap().problem, None);
        }
        assert_eq!(github.merges().len(), 1, "只合一次");
    }
}

#[tokio::test]
async fn commits_the_factory_did_not_hand_in_are_never_merged() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let _machine = server.acting(|_| Vec::new());
    let job = Job::start(&server, &github, None).await;
    let (status, reply) = job.hand_in().await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let number = job.finish().await;
    server.ready(number).await;

    job.desk.sneak(&format!("a3-118/{number}"));
    server.command(number, MERGE).await;
    assert!(server.unmerged(number).await.contains("不是工厂交的提交"));
    assert_eq!(github.merges(), Vec::<String>::new());

    job.desk.put_back(&format!("a3-118/{number}"));
    server.command(number, MERGE).await;
    server.merged(number).await;
}

#[tokio::test]
async fn a_reviewed_order_is_merged_by_hand_only_after_it_passed() {
    let (github, database) = (workshop().await, Database::new().await);
    github.formal(2, &"2".repeat(40), "SUCCESS");
    let server = Server::with(&github, &database).await;
    server.authorize(0, false).await;
    let old = server.machine();
    let number = server.place("one").await;
    let order = server.until(number, "等评审", |order| order.review.is_some()).await;
    assert!(!order.can.contains(&CommandKind::Merge), "还没评也不能合：{order:?}");
    drop(old);
    let finding = Arc::new(std::sync::Mutex::new("待核实"));
    let said = finding.clone();
    let _machine = server.reviewing(move |work| {
        if work["review"] == true {
            vec![report(work, *said.lock().unwrap())]
        } else {
            vec![delivered(work, "passed", "开灯实测")]
        }
    });
    let has = |report: &'static str| {
        move |order: &OrderView| order.review.as_ref().is_some_and(|review| review.status.contains(report))
    };
    let order = server.until(number, "待核实", has("待核实")).await;
    assert!(!order.can.contains(&CommandKind::Merge), "没通过不能合");
    let key = new_command_key().to_string();
    assert!(server.client().command(number, &CommandOrder { key, command: MERGE }).await.is_err());

    *finding.lock().unwrap() = "评审通过";
    server.command(number, Command::Retry { note: String::new() }).await;
    let order = server.until(number, "评审通过", has("评审通过")).await;
    assert!(order.can.contains(&CommandKind::Merge));
    assert_eq!(github.merges(), Vec::<String>::new(), "没授权就不自己合");
    server.command(number, MERGE).await;
    server.merged(number).await;
    assert_eq!(github.merges().len(), 1);
}
