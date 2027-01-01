use reqwest::Method;

use super::*;

const BLUE: &str = "灯罩要蓝的";

fn say(note: &str, now: bool) -> Value {
    let command = json!({ "kind": "say", "note": note, "now": now });
    json!({ "key": new_command_key().to_string(), "command": command })
}

fn working(order: &OrderView) -> bool {
    matches!(&order.state, OrderState::Working { .. })
}

impl Server {
    async fn says(&self, number: u64, note: &str, now: bool) -> (StatusCode, Value) {
        let (pass, path) = (format!("Bearer {}", admin_token()), format!("/v1/orders/{number}/commands"));
        self.call_as(&pass, "", Method::POST, &path, say(note, now)).await
    }

    async fn hands_in(&self, number: u64, run: &str) -> (StatusCode, Value) {
        let pass = format!("Bearer {}", machine_token());
        let body = delivered(&json!({ "text": number.to_string() }), "passed", "做好了");
        self.call_as(&pass, "", Method::POST, &format!("/v1/runs/{run}/result"), body).await
    }
}

fn run_of(order: &OrderView) -> String {
    let OrderState::Working { run, .. } = &order.state else { panic!("没有在做：{order:?}") };
    run.clone()
}

#[tokio::test]
async fn a_word_said_halfway_reaches_the_session_the_issue_and_the_next_step() {
    let (github, database) = (workshop().await, Database::new().await);
    for person in ["writer", "friend"] {
        github.allow(person, "write");
    }
    let server = app::with_app(&github, &database).await;
    let machine = Machine::versioned(&server.url, &machine_token(), Arc::new(|_| vec![]), "0.16.0");
    let (_, writer) = server.enter(&github, "writer").await;
    let (_, friend) = server.enter(&github, "friend").await;
    let number = server.places(&writer, "review").await;
    let order = server.until(number, "能插话", |order| order.hearing).await;
    assert!(order.can.contains(&CommandKind::Say));
    let path = format!("/v1/orders/{number}/commands");
    server.as_someone(&friend, Method::POST, &path, say(BLUE, true)).await;
    let run = run_of(&order);
    let told = || machine.remarks().iter().any(|remark| text(remark, "text") == BLUE);
    timeout(SOON, async {
        while !told() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("马上送到");

    let (status, refused) = server.hands_in(number, &run).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(text(&refused, "message").contains(&format!("friend 说：{BLUE}")), "{refused}");
    let seen = server.client().order(number).await.unwrap().remarks;
    assert!(seen.len() == 1 && seen[0].seen && seen[0].by == "friend", "{seen:?}");
    assert_eq!(server.hands_in(number, &run).await.0, StatusCode::OK, "看过了就收");

    let wrote = |said: &String| said.starts_with("**friend 又说：**") && said.contains(BLUE);
    let noted = async {
        while !github.comments(number).iter().any(wrote) {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, noted).await.expect("写进 Issue");
    server.until(number, "轮到检查", |order| order.step.as_deref() == Some("check") && working(order)).await;
    let brief = text(machine.seen().last().unwrap(), "text");
    assert!(brief.contains("## 中途补充") && brief.contains(BLUE), "{brief}");
}

#[tokio::test]
async fn nothing_said_is_lost_when_the_server_restarts_or_the_database_is_gone() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let machine = Machine::start(&server.url, &machine_token(), Arc::new(|_| vec![]));
    let number = server.place("one").await;
    let order = server.until(number, "在做", working).await;
    assert!(!order.hearing, "旧插件不能插话");
    assert_eq!(server.says(number, BLUE, true).await.0, StatusCode::OK, "那就排队");
    let noted = async {
        while !github.comments(number).iter().any(|said| said.contains(BLUE)) {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, noted).await.expect("写进 Issue");
    drop((server, machine));

    let server = Server::with(&github, &database).await;
    let run = run_of(&server.until(number, "在做", working).await);
    let (status, refused) = server.hands_in(number, &run).await;
    assert_eq!((status, text(&refused, "message").contains(BLUE)), (StatusCode::CONFLICT, true), "{refused}");
    drop(server);

    let server = Server::start(&github).await;
    let machine = server.machine();
    let done = server.ready(number).await;
    assert_eq!(done.remarks.iter().map(|remark| &*remark.text).collect::<Vec<_>>(), [BLUE]);
    assert!(text(&machine.seen()[0], "text").contains(BLUE), "从 GitHub 读回来，重做时带上");
}

#[tokio::test]
async fn empty_late_and_secret_words_are_refused() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let machine = Machine::start(&server.url, &machine_token(), Arc::new(|_| vec![]));
    let number = server.place("one").await;
    server.until(number, "在做", working).await;
    assert_eq!(server.says(number, "  ", false).await.0, StatusCode::BAD_REQUEST);
    let (status, reply) = server.says(number, &format!("用 {TOKEN} 登录"), false).await;
    assert_eq!(status, StatusCode::CONFLICT, "{reply}");
    drop(machine);
    let _machine = server.machine();
    server.ready(number).await;
    assert_eq!(server.says(number, BLUE, false).await.0, StatusCode::CONFLICT, "做完了就用退回");
    assert!(server.client().order(number).await.unwrap().remarks.is_empty());
}
