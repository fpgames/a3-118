use super::*;
use reqwest::Method;

const FIRST: &str = "2222222222222222222222222222222222222222";
const NEXT: &str = "3333333333333333333333333333333333333333";

impl Server {
    pub(super) async fn authorize(&self, revision: u64, auto: bool) {
        let policy = json!({"revision":revision,"skill":"review","enabled":true,"auto_merge":auto});
        self.done(Method::PUT, "/v1/workshop/review", policy).await;
    }

    pub(super) fn reviewing(&self, script: impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static) -> Machine {
        Machine::versioned(&self.url, &machine_token(), Arc::new(script), "0.13.0")
    }

    async fn published(&self, id: u64) -> OrderView {
        self.until(id, "报告已发", |o| o.review.as_ref().is_some_and(|r| r.report.is_some())).await
    }
}

pub(super) fn report(work: &Value, finding: &str) -> Value {
    let text = text(work, "text");
    let object = text.lines().find(|line| line.starts_with("对象：")).unwrap();
    let blocker = if finding == "评审通过" {
        "无"
    } else {
        "src/lamp.rs:4 灯不亮，影响照明，请接通电源"
    };
    let answer = format!(
        "结论：{finding}\n{object}\n验收：核对了实测和需求\n阻断项：{blocker}\n下一步：请补充点亮后的截图"
    );
    json!({"kind":"answered","answer":answer,"session":format!("review-{}",text_run(work))})
}

fn text_run(work: &Value) -> String {
    text(work, "run")
}

fn reviewer(server: &Server, finding: &'static str) -> Machine {
    server.reviewing(move |work| {
        if work["review"] == true {
            vec![report(work, finding)]
        } else {
            vec![delivered(work, "passed", "开灯实测")]
        }
    })
}

fn reviews(machine: &Machine) -> Vec<Value> {
    machine.seen().into_iter().filter(|w| w["review"] == true).collect()
}

#[tokio::test]
async fn formal_review_runs_during_ci_recovers_after_restart_and_merges_once() {
    let (github, db) = (workshop().await, Database::new().await);
    github.formal(2, FIRST, "waiting");
    let server = Server::with(&github, &db).await;
    server.authorize(0, true).await;
    let machine = reviewer(&server, "评审通过");
    let order = server.place("one").await;
    let view = server.published(order).await;
    assert!(view.review.unwrap().ci.contains("运行中"));
    let task = only(reviews(&machine));
    assert!(task.get("session").is_none() && task.get("author").is_none());
    assert_eq!(task["branch"], "HEAD");
    assert_eq!(task["delivers"], false);
    for original in ["一盏台灯", "看得出是灯", "开灯实测", "照 review 做", "不要打印远端地址", FIRST]
    {
        assert!(text(&task, "text").contains(original), "{original}");
    }
    assert_eq!(github.comments(2).len(), 1);
    assert!(github.comments(2)[0].contains("不代表 GitHub 批准"));
    assert_eq!(github.pulls()[0]["state"], "open");
    drop(machine);
    drop(server);
    github.formal(2, FIRST, "SUCCESS");
    let server = Server::with(&github, &db).await;
    server.until(order, "合并", |o| o.state == OrderState::Merged).await;
    assert_eq!(github.comments(2).len(), 1);
    assert_eq!(github.writes().iter().filter(|w| w.ends_with("/merge")).count(), 1);
}

#[tokio::test]
async fn formal_multiline_evidence_posts_verbatim_once_without_merge_authority() {
    let github = workshop().await;
    github.formal(2, FIRST, "waiting");
    let server = Server::start(&github).await;
    server.authorize(0, false).await;
    let machine = server.reviewing(|work| {
        if work["review"] != true {
            return vec![delivered(work, "passed", "开灯实测")];
        }
        let mut result = report(work, "评审通过");
        let object = text(&result, "answer").lines().nth(1).unwrap().to_owned();
        result["answer"] = json!(format!(
            "结论：评审通过\n{object}\n阻断项：无\n验收：\n1. 灯能点亮\n2. 实测图与要求一致\n下一步：等检查通过"
        ));
        vec![result]
    });
    let id = server.place("one").await;
    let review = server.published(id).await.review.unwrap();
    assert!(review.status.contains("未授权"));
    let report = review.report.unwrap();
    assert!(report.contains("验收：\n1. 灯能点亮\n2. 实测图与要求一致"));
    github.formal(2, FIRST, "SUCCESS");
    server.until(id, "重新核对 CI", |o| o.review.as_ref().is_some_and(|r| r.ci.contains("全部成功"))).await;
    assert_eq!(reviews(&machine).len(), 1);
    let comments = github.comments(2);
    assert_eq!(comments.len(), 1);
    assert!(comments[0].contains(&report));
    assert!(comments[0].contains("不代表 GitHub 批准"));
    assert_eq!(github.pulls()[0]["state"], "open");
    assert!(!github.writes().iter().any(|w| w.ends_with("/merge")));
}

#[tokio::test]
async fn formal_empty_evidence_explains_why_review_stopped_without_posting() {
    let github = workshop().await;
    github.formal(2, FIRST, "SUCCESS");
    let server = Server::start(&github).await;
    server.authorize(0, true).await;
    let _machine = server.reviewing(|work| {
        if work["review"] != true {
            return vec![delivered(work, "passed", "开灯实测")];
        }
        let mut result = report(work, "评审通过");
        result["answer"] = json!(text(&result, "answer").replace("核对了实测和需求", "\n "));
        vec![result]
    });
    let id = server.place("one").await;
    let view = server.until(id, "拒收空验收栏", |o| o.can.contains(&CommandKind::Retry)).await;
    let review = view.review.unwrap();
    assert!(review.status.contains("验收依据"));
    assert!(review.next.contains("重新评审"));
    assert!(review.report.is_none());
    assert!(github.comments(2).is_empty());
    assert!(github.writes().iter().all(|w| !w.ends_with("/merge")));
}

#[tokio::test]
async fn formal_verify_then_new_evidence_and_new_head_need_fresh_reports_without_permission() {
    let github = workshop().await;
    github.formal(2, FIRST, "SUCCESS");
    let server = Server::start(&github).await;
    server.authorize(0, false).await;
    let machine = server.reviewing(|w| {
        if w["review"] != true {
            return vec![delivered(w, "passed", "实测")];
        }
        if text(w, "text").contains("截图已补") {
            return vec![report(w, "评审通过")];
        }
        let mut pending = report(w, "待核实");
        pending["answer"] = json!(text(&pending, "answer").replace("下一步：", "下一步：\n"));
        vec![pending]
    });
    let id = server.place("one").await;
    let view = server.published(id).await;
    assert!(view.can.contains(&CommandKind::Retry));
    assert_eq!(view.review.unwrap().next, "请补充点亮后的截图");
    assert!(github.comments(2)[0].contains("请补充"));
    github.add_comment(2, "截图已补");
    server.until(id, "复审通过", |o| o.review.as_ref().is_some_and(|r| r.status.contains("未授权"))).await;
    github.formal(2, NEXT, "SUCCESS");
    server
        .until(id, "新提案已审", |o| {
            o.review.as_ref().is_some_and(|r| r.report.as_ref().is_some_and(|t| t.contains(NEXT)))
        })
        .await;
    assert_eq!(reviews(&machine).len(), 3);
    assert!(text(&reviews(&machine)[1], "text").contains("前次结论：结论：待核实"));
    assert_eq!(github.comments(2).len(), 4);
    assert_eq!(github.pulls()[0]["state"], "open");
    assert!(!github.writes().iter().any(|w| w.ends_with("/merge")));
}

#[tokio::test]
async fn formal_revoke_while_ci_waits_never_restores_authority_for_this_order() {
    let github = workshop().await;
    github.formal(2, FIRST, "waiting");
    let server = Server::start(&github).await;
    server.authorize(0, true).await;
    let machine = reviewer(&server, "评审通过");
    let id = server.place("one").await;
    server.published(id).await;
    server.authorize(1, false).await;
    server.authorize(2, true).await;
    github.formal(2, FIRST, "SUCCESS");
    let view =
        server.until(id, "CI 成功", |o| o.review.as_ref().is_some_and(|r| r.ci.contains("全部成功"))).await;
    assert!(!view.review.unwrap().auto_merge);
    assert_eq!(reviews(&machine).len(), 1);
    assert_eq!(github.comments(2).len(), 1);
    assert_eq!(github.pulls()[0]["state"], "open");
}

#[tokio::test]
async fn formal_developer_and_old_head_cannot_post_and_skip_never_merges() {
    let github = workshop().await;
    github.formal(2, FIRST, "SUCCESS");
    let server = Server::start(&github).await;
    server.authorize(0, true).await;
    let machine = server.reviewing(|w| {
        if w["review"] == true {
            if text(w, "text").contains(NEXT) { vec![report(w, "跳过")] } else { Vec::new() }
        } else {
            vec![delivered(w, "passed", "实测")]
        }
    });
    let id = server.place("one").await;
    timeout(SOON, async {
        while reviews(&machine).is_empty() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let task = only(reviews(&machine));
    let path = format!("/v1/runs/{}/result", text_run(&task));
    let bearer = format!("Bearer {}", machine_token());
    let post = async |body| server.call_as(&bearer, "", Method::POST, &path, body).await;
    let mut wrong = report(&task, "评审通过");
    wrong["session"] = json!("s-main");
    assert!(!post(wrong).await.0.is_success());
    assert!(!post(delivered(&task, "passed", "自己放行")).await.0.is_success());
    github.formal(2, NEXT, "SUCCESS");
    post(report(&task, "评审通过")).await;
    let done = server.published(id).await;
    assert!(done.review.unwrap().status.contains("跳过"));
    assert_eq!(github.comments(2).len(), 1);
    assert!(github.comments(2)[0].contains(NEXT));
    assert_eq!(github.pulls()[0]["state"], "open");
}

#[tokio::test]
async fn formal_report_reconciles_a_lost_comment_reply_after_restart() {
    let (github, db) = (workshop().await, Database::new().await);
    github.formal(2, FIRST, "SUCCESS");
    github.lose_comment_reply(2);
    let server = Server::with(&github, &db).await;
    server.authorize(0, true).await;
    let machine = reviewer(&server, "待核实");
    let id = server.place("one").await;
    timeout(SOON, async {
        while github.comments(2).is_empty() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    drop(machine);
    drop(server);
    let server = Server::with(&github, &db).await;
    let view = server.published(id).await;
    assert!(view.review.unwrap().status.contains("待核实"));
    assert_eq!(github.comments(2).len(), 1);
    assert_eq!(github.writes().iter().filter(|w| w.ends_with("/issues/2/comments")).count(), 1);
    assert_eq!(github.pulls()[0]["state"], "open");
}

#[tokio::test]
async fn formal_report_is_never_published_with_private_details() {
    let github = workshop().await;
    github.formal(2, FIRST, "SUCCESS");
    let server = Server::start(&github).await;
    server.authorize(0, true).await;
    let _machine = server.reviewing(|w| {
        if w["review"] != true {
            return vec![delivered(w, "passed", "实测")];
        }
        let mut wrong = report(w, "评审通过");
        wrong["answer"] = json!(format!("{}\n机器 mac-7", text(&wrong, "answer")));
        vec![wrong]
    });
    let id = server.place("one").await;
    let view = server.until(id, "隐藏敏感内容", |o| o.can.contains(&CommandKind::Retry)).await;
    let review = view.review.unwrap();
    assert!(!review.status.contains("mac-7"));
    assert!(review.next.contains("重新评审"));
    assert!(github.comments(2).is_empty());
    assert_eq!(github.pulls()[0]["state"], "open");
}
