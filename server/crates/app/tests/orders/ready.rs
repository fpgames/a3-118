use std::sync::atomic::AtomicBool;

use reqwest::Method;

use super::*;

const NEEDS: &str = r#"{"prepare":"tools","pipelines":{"one":{"steps":[{"id":"do"}]}}}"#;

impl Server {
    async fn online_again(&self) {
        let there = async {
            while self.client().machines().await.unwrap().iter().all(|machine| !machine.online) {
                sleep(Duration::from_millis(5)).await;
            }
            sleep(Duration::from_millis(100)).await;
        };
        timeout(SOON, there).await.unwrap();
    }

    async fn lent(&self, cookie: &str) -> Value {
        let (_, machines) = self.call_as("", cookie, Method::GET, "/v1/machines", Value::Null).await;
        machines.pointer("/0/projects/0").cloned().unwrap_or_default()
    }

    async fn is(&self, cookie: &str, state: &str) -> Value {
        let seen = async {
            loop {
                let fit = self.lent(cookie).await.get("fit").cloned().unwrap_or_default();
                if text(&fit, "state") == state {
                    return fit;
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, seen).await.unwrap_or_else(|_| panic!("没走到 {state}"))
    }
}

#[tokio::test]
async fn a_machine_says_what_is_missing_and_starts_once_it_is_there() {
    let (github, database) = (GitHub::start().await, Database::new().await);
    github.put_pipelines(NEEDS, &["tools"]);
    for (person, role) in [("boss", "admin"), ("writer", "write")] {
        github.allow(person, role);
    }
    let server = Server::with(&github, &database).await;
    let installed = Arc::new(AtomicBool::new(false));
    let has = installed.clone();
    let act = move |work: &Value| {
        if !text(work, "text").contains("照 tools 做") {
            return vec![delivered(work, "passed", "做好了")];
        }
        let there = has.load(Ordering::Relaxed);
        let check =
            json!({ "what": "编译器", "verdict": if there { "passed" } else { "failed" }, "note": "要 23" });
        let (verdict, note) = if there {
            ("passed", "都齐了")
        } else {
            ("rejected", "缺编译器，装在 C:\\Users\\someone\\LLVM")
        };
        vec![
            json!({ "kind": "delivered", "session": "s-main", "verdict": verdict, "note": note, "checks": [check] }),
        ]
    };
    let machine = server.acting(act.clone());
    let (_, boss) = server.enter(&github, "boss").await;
    let (_, writer) = server.enter(&github, "writer").await;
    let lacking = server.is(&boss, "lacking").await;
    assert!(text(&lacking, "note").contains("LLVM"), "只在工厂里看，本机路径不用拦");
    assert_eq!(lacking.pointer("/checks/0/what"), Some(&json!("编译器")));
    let work = machine.seen()[0].clone();
    assert_eq!((text(&work, "branch"), text(&work, "repo")), ("HEAD".to_owned(), REPO.to_owned()));
    let number = server.place("one").await;
    let waits = |order: &OrderView| matches!(&order.state, OrderState::Queued { wait } if json!(wait) == json!("unready"));
    server.until(number, "等机器准备好", waits).await;
    drop((server, machine));

    let server = Server::with(&github, &database).await;
    let machine = server.acting(act);
    server.is(&boss, "lacking").await;
    server.online_again().await;
    assert!(machine.seen().is_empty(), "重启以后不用重新查");
    let check = "/v1/machines/mac-7/check";
    let (status, reply) = server.call_as("", &writer, Method::POST, check, Value::Null).await;
    assert_eq!((status, text(&reply, "code").as_str()), (StatusCode::FORBIDDEN, "admin_only"));
    installed.store(true, Ordering::Relaxed);
    assert_eq!(server.call_as("", &boss, Method::POST, check, Value::Null).await.0, StatusCode::OK);
    server.is(&boss, "fit").await;
    server.ready(number).await;
    assert_eq!(github.comments(number).len(), 1, "准备的经过不写进 GitHub");
}
