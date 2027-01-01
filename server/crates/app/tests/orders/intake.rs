use a3_decide::{Config as DecideConfig, Judge, Settings as DecideSettings};
use a3_fake::{Oracle, sure};
use a3_protocol::{AdviceView, ConcernView};
use reqwest::Method;

use super::*;

fn judge(oracle: &Oracle) -> Option<Judge> {
    let (url, text) = (oracle.url.clone(), ToOwned::to_owned);
    let settings =
        DecideSettings { url, key: text("sk-1"), model: text("decision-model"), ..DecideSettings::default() };
    Some(Judge::new(DecideConfig::parse(&settings).unwrap()))
}

async fn checking(github: &GitHub, oracle: &Oracle) -> Server {
    Opening { judge: judge(oracle), ..Opening::new(github) }.open().await
}

impl Server {
    async fn check(&self, order: &PlaceOrder) -> (StatusCode, Value) {
        let (pass, body) = (format!("Bearer {}", admin_token()), serde_json::to_value(order).unwrap());
        self.call_as(&pass, "", Method::POST, "/v1/orders/check", body).await
    }

    async fn advice(&self, order: &PlaceOrder) -> AdviceView {
        let (status, reply) = self.check(order).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        serde_json::from_value(reply).unwrap()
    }
}

#[tokio::test]
async fn a_new_order_is_compared_with_the_ones_before_it_and_nothing_is_placed() {
    let (github, oracle) = (workshop().await, Oracle::start(|body| (200, sure(body, &[]))).await);
    let server = checking(&github, &oracle).await;
    let _machine = server.machine();
    let new = PlaceOrder { title: "画一盏台灯".to_owned(), ..lamp(&key(), "one") };
    assert_eq!(server.advice(&new).await.concerns, [], "第一张单没有可比的");
    assert!(oracle.heard()[0].pointer("/questions/same").is_none(), "没有可比的就不问");

    let (done, open) = (server.place("one").await, server.place("one").await);
    github.merge(server.ready(done).await.pull.unwrap());
    server.until(done, "合并", |order| order.state == OrderState::Merged).await;
    server.ready(open).await;
    let gone = server.place("one").await;
    server.command(gone, Command::Cancel).await;
    server.until(gone, "撤销", |order| order.state == OrderState::Cancelled).await;
    let placed = server.client().orders().await.unwrap().len();
    assert_eq!(server.advice(&new).await, AdviceView { concerns: Vec::new(), problem: None });

    let asked = oracle.heard().pop().unwrap();
    let options = |name: &str| {
        let options = asked.pointer(&format!("/questions/{name}/criteria")).unwrap().as_object().unwrap();
        options.keys().cloned().collect::<Vec<_>>()
    };
    let (done_name, open_name) = (done.to_string(), open.to_string());
    let mut both = vec![done_name.clone(), open_name.clone(), "none".to_owned()];
    both.sort();
    assert_eq!(options("same"), both, "撤销的不比");
    assert_eq!(options("touch"), [open_name.clone(), "none".to_owned()], "做完的不会撞车");
    assert_eq!(asked.pointer("/state/新单/标题").unwrap(), "画一盏台灯");

    let says = |wanted: Vec<(&'static str, String, f64)>| {
        oracle.now(move |body| {
            let wanted: Vec<_> =
                wanted.iter().map(|(name, said, sure)| (*name, said.as_str(), *sure)).collect();
            (200, sure(body, &wanted))
        });
    };
    let title = || "做一盏灯".to_owned();
    says(vec![("same", done_name, 0.9), ("touch", open_name.clone(), 0.7), ("clear", String::new(), 0.1)]);
    let same = ConcernView::Same { order: done, title: title(), sure: 90 };
    let touch = ConcernView::Touch { order: open, title: title(), sure: 70 };
    assert_eq!(server.advice(&new).await.concerns, [same, touch, ConcernView::Unclear]);
    says(vec![("same", open_name.clone(), 0.9), ("touch", open_name.clone(), 0.99)]);
    let same = ConcernView::Same { order: open, title: title(), sure: 90 };
    assert_eq!(server.advice(&new).await.concerns, [same], "说过是同一件事，就不再说撞车");
    says(vec![("same", open_name.clone(), 0.79), ("touch", open_name, 0.59), ("clear", String::new(), 0.31)]);
    assert_eq!(server.advice(&new).await.concerns, [], "拿不准就不说");
    assert_eq!(server.client().orders().await.unwrap().len(), placed, "只是问问，没有下单");
}

#[tokio::test]
async fn a_better_pipeline_is_suggested_only_when_it_is_another_one() {
    let (github, oracle) = (GitHub::start().await, Oracle::start(|body| (200, sure(body, &[]))).await);
    let pipelines = r#"{"pipelines":{
        "dev":{"name":"开发","when":"做法已经定了","steps":[{"id":"do","skill":"do"}]},
        "design":{"name":"先定方案","when":"还没想好怎么做","steps":[{"id":"do","skill":"do"}]}}}"#;
    github.put_pipelines(pipelines, &["do"]);
    let server = checking(&github, &oracle).await;
    oracle.now(|body| (200, sure(body, &[("pipeline", "design", 0.95)])));
    let other = ConcernView::Pipeline { pipeline: "design".to_owned(), name: "先定方案".to_owned() };
    assert_eq!(server.advice(&lamp(&key(), "dev")).await.concerns, [other]);
    assert_eq!(server.advice(&lamp(&key(), "design")).await.concerns, []);
}

#[tokio::test]
async fn without_an_answer_the_reason_is_told_and_secrets_never_leave() {
    let (github, oracle) = (workshop().await, Oracle::start(|_| (451, json!({}))).await);
    let server = checking(&github, &oracle).await;
    let advice = server.advice(&lamp(&key(), "one")).await;
    assert!(advice.concerns.is_empty() && advice.problem.unwrap().contains("地区"));
    assert!(server.place("one").await > 0, "查不成也能下单");
    let heard = oracle.heard().len();
    let leaking = PlaceOrder { want: format!("用 {TOKEN} 登录"), ..lamp(&key(), "one") };
    let (status, reply) = server.check(&leaking).await;
    assert_eq!(status, StatusCode::CONFLICT, "{reply}");
    assert_eq!(oracle.heard().len(), heard, "不发给模型");

    let plain = Server::start(&github).await;
    assert_eq!(plain.advice(&lamp(&key(), "one")).await, AdviceView { concerns: Vec::new(), problem: None });
    let (status, _) = plain.call_as("", "", Method::POST, "/v1/orders/check", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
