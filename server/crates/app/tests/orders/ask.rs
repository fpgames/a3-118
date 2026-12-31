use reqwest::Method;

use super::*;

const LIGHT: &str = "要暖光还是冷光";

fn asking() -> Value {
    let choices = json!([{ "label": "暖光", "about": "像傍晚" }, { "label": "冷光" }]);
    json!({ "question": LIGHT, "choices": choices })
}

fn asks_first(work: &Value) -> Vec<Value> {
    match work.get("reply") {
        None => vec![asking()],
        Some(reply) => vec![delivered(work, "passed", &format!("照{}做的", text(reply, "text")))],
    }
}

fn asked(order: &OrderView) -> bool {
    matches!(&order.state, OrderState::Working { asked: Some(_), .. })
}

fn answer(number: u32, note: &str) -> Value {
    let command = json!({ "kind": "answer", "number": number, "note": note });
    json!({ "key": new_command_key().to_string(), "command": command })
}

fn replied(machine: &Machine) -> usize {
    machine.seen().iter().filter(|work| work.get("reply").is_some()).count()
}

#[tokio::test]
async fn a_question_is_answered_by_someone_who_does_not_own_the_machine() {
    let (github, database) = (workshop().await, Database::new().await);
    for (person, role) in [("writer", "write"), ("friend", "write"), ("reader", "read")] {
        github.allow(person, role);
    }
    let server = app::with_app(&github, &database).await;
    let machine = server.acting(asks_first);
    let (_, writer) = server.enter(&github, "writer").await;
    let (_, friend) = server.enter(&github, "friend").await;
    let (_, reader) = server.enter(&github, "reader").await;
    let number = server.places(&writer, "one").await;
    let order = server.until(number, "有问题要答", asked).await;
    let OrderState::Working { asked: Some(question), .. } = order.state else { panic!() };
    assert_eq!((question.number, &*question.question, question.choices.len()), (1, LIGHT, 2));
    assert!(order.can.contains(&CommandKind::Answer));
    assert_eq!(server.station("mac-7").await.pointer("/doing/0/prompted"), Some(&Value::Bool(true)));
    let (_, projects) = server.call_as("", &writer, Method::GET, "/v1/projects", Value::Null).await;
    assert_eq!(projects.pointer("/0/waiting/0/step"), Some(&json!("会话想问你")));
    assert_eq!(projects.pointer("/0/asking"), Some(&json!(1)));

    let path = format!("/v1/orders/{number}/commands");
    let (status, _) = server.call_as("", &reader, Method::POST, &path, answer(1, "冷光")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "只能看代码的人进不来");
    for (wrong, expected) in
        [(answer(1, " "), StatusCode::BAD_REQUEST), (answer(2, "冷光"), StatusCode::CONFLICT)]
    {
        assert_eq!(server.call_as("", &writer, Method::POST, &path, wrong).await.0, expected);
    }
    server.as_someone(&friend, Method::POST, &path, answer(1, "暖光。灯罩要白的")).await;
    let (status, _) = server.call_as("", &writer, Method::POST, &path, answer(1, "冷光")).await;
    assert_eq!(status, StatusCode::CONFLICT, "别人已经答了");
    let done = server.ready(number).await;
    assert_eq!(done.attempts[0].note, "照暖光。灯罩要白的做的");
    assert_eq!(done.answers.len(), 1);
    assert_eq!((&*done.answers[0].by, &*done.answers[0].text), ("friend", "暖光。灯罩要白的"));
    assert_eq!(replied(&machine), 1);
    let comments = github.comments(number);
    let expected = format!(
        "**做「do」时问：**\n\n{LIGHT}\n\n- 暖光：像傍晚\n- 冷光\n\n**friend 答：**\n\n暖光。灯罩要白的"
    );
    assert!(comments[0].starts_with(&expected), "{}", comments[0]);
    assert_eq!(github.commenters(number), ["friend", a3_fake::BOT], "谁答的就显示谁");
    drop((server, machine));

    let done_writing = github.writes().len();
    let server = Opening { app_key: &app::KEY, ..Opening::new(&github) }.open().await;
    let again = server.ready(number).await;
    assert_eq!(again.answers, done.answers, "数据库没了也读得回来");
    sleep(Duration::from_millis(100)).await;
    assert_eq!(github.writes().len(), done_writing);
}

#[tokio::test]
async fn an_answer_reaches_the_session_whatever_restarts_in_between() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let machine = server.acting(asks_first);
    let number = server.place("one").await;
    server.until(number, "有问题要答", asked).await;
    drop((server, machine));

    let server = Server::with(&github, &database).await;
    server.until(number, "重启后问题还在", asked).await;
    server.command(number, Command::Answer { number: 1, note: "暖光".to_owned() }).await;
    let deaf = server.acting(|_| Vec::new());
    let told = async {
        while replied(&deaf) == 0 {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, told).await.expect("机器一连上就该收到答案");
    drop((server, deaf));

    let server = Server::with(&github, &database).await;
    let machine =
        server.acting(|work| if work.get("reply").is_some() { asks_first(work) } else { Vec::new() });
    let done = server.ready(number).await;
    assert_eq!(done.attempts[0].note, "照暖光做的");
    assert_eq!((replied(&machine), github.comments(number).len()), (1, 2));
}

#[tokio::test]
async fn nothing_is_handed_in_before_the_answer_and_no_secret_is_asked_about() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let machine = server.acting(|work| {
        let leak = json!({ "question": "mac-7 上没有灯泡，换一台吗" });
        let odd = json!({ "question": LIGHT, "choices": [{ "label": "一样" }, { "label": "一样" }] });
        if work.get("reply").is_some() {
            return asks_first(work);
        }
        vec![
            leak,
            odd,
            asking(),
            asking(),
            json!({ "question": "多高" }),
            delivered(work, "passed", "我猜暖光"),
        ]
    });
    let number = server.place("one").await;
    server.until(number, "有问题要答", asked).await;
    let refused = async {
        while machine.replies().len() < 6 {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, refused).await.expect("都该有回音");
    let replies: Vec<_> =
        machine.replies().iter().map(|reply| text(reply, "code") + &text(reply, "receipt")).collect();
    assert_eq!(replies, ["not_public", "bad_request", "applied", "already_done", "not_ready", "not_ready"]);
    assert!(text(&machine.replies()[5], "message").contains("答案来了会发给你"));
    server.command(number, Command::Answer { number: 1, note: "暖光".to_owned() }).await;
    let done = server.ready(number).await;
    assert_eq!(done.attempts.len(), 1);
    assert_eq!(done.attempts[0].note, "照暖光做的");
}

#[tokio::test]
async fn an_answer_is_written_once_even_if_the_server_stops_right_after() {
    for fault in [Fault::HangBefore, Fault::HangAfter] {
        let (github, database) = (workshop().await, Database::new().await);
        let server = Server::with(&github, &database).await;
        let machine = server.acting(asks_first);
        let number = server.place("one").await;
        server.until(number, "有问题要答", asked).await;
        github.fail(github.writes().len() + 1, fault);
        server.command(number, Command::Answer { number: 1, note: "暖光".to_owned() }).await;
        timeout(SOON, github.hung()).await.expect("应该正在写答案");
        drop((server, machine));

        let server = Server::with(&github, &database).await;
        let _machine = server.acting(|work| vec![delivered(work, "passed", "照暖光做的")]);
        let done = server.ready(number).await;
        assert_eq!(done.answers.len(), 1);
        let comments = github.comments(number);
        assert_eq!(comments.len(), 2, "{fault:?} {comments:?}");
        assert_eq!(comments.iter().filter(|text| text.contains("cli 答：")).count(), 1);
    }
}
