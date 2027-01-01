use a3_decide::{Config as DecideConfig, Judge, Settings as DecideSettings};
use a3_fake::{Oracle, sure};
use a3_protocol::{AdviceView, ConcernView};
use reqwest::Method;

use super::*;

fn judge(oracle: &Oracle) -> Judge {
    let (url, text) = (oracle.url.clone(), ToOwned::to_owned);
    let settings =
        DecideSettings { url, key: text("sk-1"), model: text("decision-model"), ..DecideSettings::default() };
    Judge::new(DecideConfig::parse(&settings).unwrap())
}

async fn checking(github: &GitHub, oracle: &Oracle) -> Server {
    Opening { judge: Some(judge(oracle)), ..Opening::new(github) }.open().await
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

fn says(oracle: &Oracle, wanted: &[(u64, &'static str, f64)]) {
    let wanted: Vec<_> = wanted.iter().map(|(order, said, sure)| (order.to_string(), *said, *sure)).collect();
    oracle.now(move |body| {
        let wanted: Vec<_> =
            wanted.iter().map(|(order, said, sure)| (order.as_str(), *said, *sure)).collect();
        (200, sure(body, &wanted))
    });
}

#[tokio::test]
async fn a_new_order_is_compared_with_every_one_before_it_and_nothing_is_placed() {
    let (github, oracle) = (workshop().await, Oracle::start(|body| (200, sure(body, &[]))).await);
    let server = checking(&github, &oracle).await;
    let _machine = server.machine();
    let new = PlaceOrder { title: "画一盏台灯".to_owned(), ..lamp(&key(), "one") };
    assert_eq!(server.advice(&new).await.concerns, [], "第一张单没有可比的");
    assert_eq!(oracle.heard().len(), 1);

    let (done, open) = (server.place("one").await, server.place("one").await);
    github.merge(server.ready(done).await.pull.unwrap());
    server.until(done, "合并", |order| order.state == OrderState::Merged).await;
    server.ready(open).await;
    let gone = server.place("one").await;
    server.command(gone, Command::Cancel).await;
    server.until(gone, "撤销", |order| order.state == OrderState::Cancelled).await;
    let placed = server.client().orders().await.unwrap().len();
    assert_eq!(server.advice(&new).await, AdviceView { concerns: Vec::new(), problem: None });

    let asked = oracle.heard().split_off(1);
    assert_eq!(asked.len(), 2, "新单自己一份，和别的单比一份");
    let compared = asked.iter().find(|one| one.pointer("/state/已有的单").is_some()).unwrap();
    let told = compared.pointer("/state/已有的单").unwrap().as_object().unwrap();
    assert_eq!(told.len(), 2, "撤销的不比");
    assert!(told.get(&done.to_string()).unwrap().as_str().unwrap().starts_with("做完了：做一盏灯"));
    assert!(told.get(&open.to_string()).unwrap().as_str().unwrap().starts_with("正在做：做一盏灯"));
    assert_eq!(compared.pointer("/state/新单/标题").unwrap(), "画一盏台灯");

    let title = || "做一盏灯".to_owned();
    let same = |order, sure| ConcernView::Same { order, title: title(), sure };
    let wait = |order, sure| ConcernView::Wait { order, title: title(), sure };
    let touch = |order, sure| ConcernView::Touch { order, title: title(), sure };
    let cases = [
        (vec![(done, "same", 0.9), (open, "same", 0.95)], vec![same(open, 95), same(done, 90)]),
        (vec![(open, "touches", 0.9), (done, "same", 0.6)], vec![same(done, 60), touch(open, 90)]),
        (vec![(open, "needs", 0.97)], vec![wait(open, 97)]),
        (vec![(open, "follows", 0.98)], vec![wait(open, 98)]),
        (vec![(done, "follows", 0.98)], vec![]),
        (vec![(done, "touches", 0.98)], vec![]),
        (vec![(open, "same", 0.49), (done, "same", 0.49)], vec![]),
        (vec![(open, "touches", 0.69)], vec![]),
    ];
    for (said, shown) in cases {
        says(&oracle, &said);
        assert_eq!(server.advice(&new).await.concerns, shown, "{said:?}");
    }
    oracle.now(|body| (200, sure(body, &[("vague", "", 0.9)])));
    assert_eq!(server.advice(&new).await.concerns, [ConcernView::Unclear]);
    oracle.now(|body| (200, sure(body, &[("vague", "", 0.79)])));
    assert_eq!(server.advice(&new).await.concerns, []);
    assert_eq!(server.client().orders().await.unwrap().len(), placed, "只是问问，没有下单");
}

#[tokio::test]
async fn many_orders_are_asked_about_a_few_at_a_time_and_the_closest_come_first() {
    let (github, oracle) = (workshop().await, Oracle::start(|body| (200, sure(body, &[]))).await);
    let server = checking(&github, &oracle).await;
    let mut orders = Vec::new();
    for _ in 0..27 {
        orders.push(server.place("one").await);
    }
    let all: Vec<_> = orders.iter().map(|order| (*order, "touches", 0.8)).collect();
    says(&oracle, &all);
    let new = lamp(&key(), "one");
    assert_eq!(server.advice(&new).await.concerns.len(), 5, "最多说五张");
    let asked = oracle.heard();
    let sizes: Vec<_> =
        asked.iter().map(|one| one.get("questions").unwrap().as_object().unwrap().len()).collect();
    assert_eq!((sizes.len(), sizes.iter().sum::<usize>()), (4, 28), "每张都问到了");
    assert!(sizes.iter().all(|size| *size <= 12), "{sizes:?}");

    let last = orders[0].to_string();
    oracle.now(move |body| {
        let here = body.pointer("/questions").and_then(|all| all.get(&last)).is_some();
        if here { (429, json!({})) } else { (200, sure(body, &[("vague", "", 0.9)])) }
    });
    let advice = server.advice(&new).await;
    assert_eq!(advice.concerns, [ConcernView::Unclear], "问到的照说");
    assert!(advice.problem.unwrap().contains("忙不过来"), "没问到的也说");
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
