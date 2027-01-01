use a3_protocol::AdviceKind;
use reqwest::Method;

use super::*;

fn report(work: &Value, kind: &str, about: &str) -> Value {
    let answer = format!("结论：{kind}\n订单：{about}\n流水线：one\n接着：无\n理由：都是做灯");
    let session = format!("review-{}", text(work, "run"));
    json!({ "kind": "answered", "session": session, "answer": answer })
}

fn is_look(work: &Value) -> bool {
    work.get("review") == Some(&json!(true))
}

fn state(order: &OrderView) -> Option<AdviceKind> {
    order.look.as_ref()?.advice.as_ref().map(|advice| advice.kind)
}

async fn said(github: &GitHub, number: u64, words: &str) {
    let written = async {
        while !github.comments(number).iter().any(|said| said.contains(words)) {
            sleep(Duration::from_millis(5)).await;
        }
    };
    let found = timeout(SOON, written).await;
    assert!(found.is_ok(), "没写进 Issue：{words}，现在是 {:?}", github.comments(number));
}

impl Server {
    async fn appoint(&self, foreman: bool) {
        let pass = format!("Bearer {}", admin_token());
        let tuning = json!({ "enabled": true, "foreman": foreman });
        let (status, reply) = self.call_as(&pass, "", Method::PUT, "/v1/machines/mac-7", tuning).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
    }

    async fn leads(&self, script: impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static) -> Machine {
        let machine = Machine::versioned(&self.url, &machine_token(), Arc::new(script), "0.16.0");
        self.appoint(true).await;
        machine
    }
}

#[tokio::test]
async fn the_foreman_sees_every_open_pull_and_its_word_is_on_the_issue() {
    let github = workshop().await;
    let other = github.propose("换灯泡", "把灯泡换成黄的", &["lamp.rs", "bulb.rs"]);
    let server = Server::start(&github).await;
    let machine = server.leads(move |work| match is_look(work) {
        true if text(work, "text").contains("新订单 #2") => {
            vec![report(work, "冲突", &format!("#{other}"))]
        }
        true => vec![report(work, "开工", "无")],
        false => vec![delivered(work, "passed", "做好了")],
    });
    let machine = machine.await;
    assert!(server.client().shop().await.unwrap().foreman);
    let number = server.place("one").await;
    let held = server.until(number, "拦下来", |order| order.state == OrderState::Advised).await;
    assert_eq!((number, state(&held), held.pull), (2, Some(AdviceKind::Clash), None), "停下来就不开 PR");
    let brief = text(&machine.seen()[0], "text").to_owned();
    for part in ["#1 换灯泡", "把灯泡换成黄的", "lamp.rs、bulb.rs", "新订单 #2：做一盏灯"]
    {
        assert!(brief.contains(part), "少了 {part}：{brief}");
    }
    said(&github, number, "工头看过了：和 #1 冲突，先停下来等人定。都是做灯").await;
    let (_, projects) = server.call(Method::GET, "/v1/projects", Value::Null).await;
    assert_eq!(projects.pointer("/0/waiting/0/step"), Some(&json!("工头拦下来了")));

    server.command(number, Command::Start { pipeline: None }).await;
    let done = server.ready(number).await;
    assert!(done.look.is_some() && done.pull.is_some());
    said(&github, number, "让它直接开工").await;
}

#[tokio::test]
async fn a_repeat_is_handed_to_the_order_it_belongs_to() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let machine = server.leads(|work| match is_look(work) {
        true if text(work, "text").contains("# 新订单 #1：") => vec![report(work, "开工", "无")],
        true => vec![report(work, "转给老单", "#1")],
        false => vec![],
    });
    let _machine = machine.await;
    let first = server.place("one").await;
    server.until(first, "在做", |order| order.hearing).await;
    let second = server.place("one").await;
    let held = server.until(second, "拦下来", |order| order.state == OrderState::Advised).await;
    assert!(held.can.contains(&CommandKind::Hand));
    server.command(second, Command::Hand { to: first, now: true }).await;
    server.until(second, "撤了", |order| order.state == OrderState::Cancelled).await;
    let told = server.client().order(first).await.unwrap().remarks;
    assert!(told.len() == 1 && told[0].text.contains("一盏台灯"), "{told:?}");
    said(&github, second, "转给了 #1。").await;
}

#[tokio::test]
async fn what_was_decided_outlives_the_server_and_the_database() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let machine = server.leads(|work| match is_look(work) {
        true if text(work, "text").contains("# 新订单 #1：") => vec![report(work, "开工", "无")],
        true => vec![report(work, "等", "#1")],
        false => vec![delivered(work, "passed", "做好了")],
    });
    let machine = machine.await;
    let first =
        server.client().place(&PlaceOrder { pipeline: None, ..lamp(&key(), "") }).await.unwrap().number;
    let chosen = server.ready(first).await;
    assert_eq!(chosen.pipeline.id, "one", "没选流水线，由工头来定");
    let second = server.place("one").await;
    let waits = |order: &OrderView| order.state == OrderState::Waiting { on: first };
    server.until(second, "排队", waits).await;
    drop((server, machine));

    let server = Server::with(&github, &database).await;
    server.until(second, "还在排队", waits).await;
    github.merge(chosen.pull.unwrap());
    server.until(second, "自己开工了", |order| order.pull.is_some()).await;
    said(&github, second, "#1 合并了，开工。").await;
    drop(server);

    let server = Server::start(&github).await;
    let _machine = server.machine();
    let done = server.ready(second).await;
    assert!(done.look.is_some_and(|look| look.advice.is_none()));
}

#[tokio::test]
async fn a_look_that_was_cut_off_is_done_again_when_only_github_is_left() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let machine = server.leads(|_| vec![]).await;
    let number =
        server.client().place(&PlaceOrder { pipeline: None, ..lamp(&key(), "") }).await.unwrap().number;
    server
        .until(number, "工头在看", |order| {
            matches!(order.state, OrderState::Looking { since_ms: Some(_), .. })
        })
        .await;
    drop((server, machine));
    let server = Server::start(&github).await;
    server.until(number, "没有工头，等人选", |order| order.state == OrderState::Advised).await;
    let _machine = server.machine();
    server.command(number, Command::Start { pipeline: Some("one".to_owned()) }).await;
    server.ready(number).await;
}
