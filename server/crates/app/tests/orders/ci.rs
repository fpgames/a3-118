use a3_protocol::{
    CiState::{self, Failed, Passed, Running},
    CiView,
};

use super::*;

fn states(ci: &CiView) -> Vec<(&str, CiState)> {
    ci.runs.iter().map(|run| (run.name.as_str(), run.state)).collect()
}

impl Server {
    async fn shows(&self, number: u64, runs: &[(&str, CiState)]) -> CiView {
        let same = |order: &OrderView| order.ci.as_ref().is_some_and(|ci| states(ci) == runs);
        self.until(number, "看到检查", same).await.ci.unwrap()
    }
}

#[tokio::test]
async fn the_checks_of_a_pull_follow_github() {
    let github = workshop().await;
    let server = Server::start(&github).await;
    let _machine = server.machine();
    let (one, two) = (server.place("one").await, server.place("one").await);
    let pull = server.ready(one).await.pull.unwrap();
    server.ready(two).await;
    assert_eq!(server.client().order(one).await.unwrap().ci, None, "没有检查就不显示");

    github.check(pull, &[("test", "RUNNING"), ("lint", "SUCCESS")]);
    server.shows(one, &[("test", Running), ("lint", Passed)]).await;
    github.check(pull, &[("test", "FAILURE"), ("lint", "SUCCESS")]);
    let ci = server.shows(one, &[("test", Failed), ("lint", Passed)]).await;
    assert!(ci.problem.is_none() && ci.runs.iter().all(|run| run.url.is_some()));
    assert_eq!(server.client().order(two).await.unwrap().ci, None, "别的订单不受影响");

    github.hide_checks(true);
    let blind = |order: &OrderView| order.ci.as_ref().is_some_and(|ci| ci.problem.is_some());
    let ci = server.until(one, "说看不到", blind).await.ci.unwrap();
    assert!(ci.runs.is_empty() && ci.problem.unwrap().contains("没有看检查的权限"));
    github.hide_checks(false);
    github.check(pull, &[("test", "SUCCESS")]);
    server.shows(one, &[("test", Passed)]).await;

    github.merge(pull);
    let over = server.until(one, "合并", |order| order.state == OrderState::Merged).await;
    assert_eq!(over.ci, None);
}

#[tokio::test]
async fn running_checks_are_watched_without_waiting_for_the_next_look() {
    let github = workshop().await;
    let server = Opening { refresh: Duration::from_hours(1), ..Opening::new(&github) }.open().await;
    let _machine = server.machine();
    let number = server.place("one").await;
    github.check(number + 1, &[("test", "RUNNING")]);
    assert_eq!(server.ready(number).await.pull, Some(number + 1));
    server.shows(number, &[("test", Running)]).await;
    github.check(number + 1, &[("test", "SUCCESS")]);
    server.shows(number, &[("test", Passed)]).await;
}
