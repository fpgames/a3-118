use std::sync::LazyLock;

use a3_fake::{BOT, TOOL};
use aws_lc_rs::{
    encoding::AsDer,
    rsa::{KeyPair, KeySize},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::Method;

use super::*;

pub(crate) static KEY: LazyLock<String> = LazyLock::new(|| {
    let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
    let der = BASE64_STANDARD.encode(pair.as_der().unwrap().as_ref());
    BASE64_STANDARD.encode(format!("-----开头-----\n{der}\n-----结尾-----\n"))
});

pub(crate) async fn with_app(github: &GitHub, database: &Database) -> Server {
    github.use_app();
    Opening { database: Some(database), app_key: &KEY, ..Opening::new(github) }.open().await
}

impl Server {
    pub(crate) async fn as_someone(&self, cookie: &str, method: Method, path: &str, body: Value) -> Value {
        let (status, reply) = self.call_as("", cookie, method, path, body).await;
        assert!(status.is_success(), "{path} {status} {reply}");
        reply
    }

    pub(crate) async fn places(&self, cookie: &str, pipeline: &str) -> u64 {
        let body = serde_json::to_value(lamp(&key(), pipeline)).unwrap();
        let placed = self.as_someone(cookie, Method::POST, "/v1/orders", body).await;
        placed.get("number").and_then(Value::as_u64).unwrap()
    }
}

fn author(entries: &[Value], number: u64) -> String {
    let entry = entries.iter().find(|entry| entry.get("number") == Some(&json!(number))).unwrap();
    text(entry.get("user").unwrap(), "login")
}

#[tokio::test]
async fn an_order_is_shown_as_whoever_placed_it_and_judged_it() {
    let (github, database) = (workshop().await, Database::new().await);
    for (person, role) in [("writer", "write"), ("boss", "admin")] {
        github.allow(person, role);
    }
    let server = with_app(&github, &database).await;
    let machine = server.machine();
    let (_, writer) = server.enter(&github, "writer").await;
    let (_, boss) = server.enter(&github, "boss").await;
    let number = server.places(&writer, "poster").await;
    server.until(number, "等人看", |order| matches!(order.state, OrderState::Asking)).await;
    assert_eq!(author(&github.issues(), number), "writer");
    assert_eq!(author(&github.pulls(), number + 1), "writer");
    let noreply = "6+writer@users.noreply.github.com".to_owned();
    assert!(github.emails().contains(&noreply), "真邮箱不写进提交");
    let seen = machine.seen();
    let work_author = json!({ "name": "writer", "email": "6+writer@users.noreply.github.com" });
    assert_eq!(seen[0].get("author"), Some(&work_author));
    drop((server, machine));

    let server = with_app(&github, &database).await;
    let _machine = server.machine();
    let approve =
        json!({ "key": new_command_key().to_string(), "command": { "kind": "approve", "note": "就这张" } });
    server.as_someone(&boss, Method::POST, &format!("/v1/orders/{number}/commands"), approve).await;
    server.ready(number).await;
    assert_eq!(github.commenters(number), [BOT, "boss", BOT], "谁判断的就显示谁，重启以后也一样");

    let other = server.place("one").await;
    server.ready(other).await;
    assert_eq!(author(&github.issues(), other), BOT, "命令行下的单没有登录的人，用工厂的名义");
}

#[tokio::test]
async fn a_login_is_renewed_and_without_it_the_factory_speaks() {
    let (github, database) = (workshop().await, Database::new().await);
    github.allow("writer", "write");
    let server = with_app(&github, &database).await;
    let _machine = server.machine();
    github.passes_last(0);
    let (_, writer) = server.enter(&github, "writer").await;
    github.passes_last(8 * 60 * 60);
    for _ in 0..2 {
        let number = server.places(&writer, "one").await;
        server.ready(number).await;
        assert_eq!(author(&github.issues(), number), "writer", "过期了就自己续上");
    }
    github.passes_last(0);
    let (_, writer) = server.enter(&github, "writer").await;
    github.leave("writer");
    let number = server.places(&writer, "one").await;
    server.ready(number).await;
    assert_eq!(author(&github.issues(), number), BOT);
    assert!(text(github.issues().last().unwrap(), "body").contains("由 writer 下单"), "还看得出是谁");
}

#[tokio::test]
async fn the_factory_borrows_a_new_key_when_the_old_one_stops_working() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = with_app(&github, &database).await;
    let _machine = server.machine();
    let first = server.place("one").await;
    server.ready(first).await;
    github.take_back_all_tokens();
    let second = server.place("one").await;
    server.ready(second).await;
}

#[tokio::test]
async fn each_project_is_opened_with_its_own_key() {
    let (github, database) = (workshop().await, Database::new().await);
    github.tool().put_pipelines(PIPELINES, &["do", "review"]);
    let server = with_app(&github, &database).await;
    let _machine = server.machine();
    let bearer = format!("Bearer {}", admin_token());
    let body = json!({ "repo": TOOL, "machines": [{ "machine": "mac-7" }] });
    assert_eq!(server.call_as(&bearer, "", Method::POST, "/v1/projects", body).await.0, StatusCode::OK);
    let tool = server.on(TOOL);
    let done = async {
        while tool.place(&lamp(&key(), "one")).await.is_err() {
            sleep(Duration::from_millis(5)).await;
        }
        while tool.order(1).await.unwrap().state != OrderState::Ready {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, done).await.expect("另一个项目也走得完");
    server.on(REPO).place(&lamp(&key(), "one")).await.unwrap();
}

#[tokio::test]
async fn only_projects_the_app_is_installed_on_can_be_added() {
    let (github, database) = (workshop().await, Database::new().await);
    github.tool().put_pipelines(PIPELINES, &["do", "review"]);
    github.tool().uninstall();
    let server = with_app(&github, &database).await;
    let add = async || {
        let bearer = format!("Bearer {}", admin_token());
        server.call_as(&bearer, "", Method::POST, "/v1/projects", json!({ "repo": TOOL })).await
    };
    let (status, reply) = add().await;
    assert_eq!((status, text(&reply, "code").as_str()), (StatusCode::NOT_FOUND, "unknown_project"));
    let _machine = server.machine();
    let number = server.place("one").await;
    server.ready(number).await;
}

#[tokio::test]
async fn the_owner_picks_from_the_projects_they_run_and_the_app_reaches() {
    let (github, database) = (workshop().await, Database::new().await);
    github.tool().put_pipelines(PIPELINES, &["do", "review"]);
    for person in ["boss", "helper"] {
        github.allow(person, "admin");
    }
    github.tool().allow("boss", "admin");
    github.tool().allow("helper", "write");
    github.use_app();
    let opening =
        Opening { database: Some(&database), app_key: &KEY, owner: "boss,helper", ..Opening::new(&github) };
    let server = opening.open().await;
    let (_, boss) = server.enter(&github, "boss").await;
    let (_, helper) = server.enter(&github, "helper").await;
    let choices =
        async |cookie: &str| server.as_someone(cookie, Method::GET, "/v1/choices", Value::Null).await;
    let seen = choices(&boss).await;
    let listed = json!([
        { "repo": REPO, "private": true, "added": true },
        { "repo": TOOL, "private": true, "added": false },
    ]);
    assert_eq!(seen.get("projects"), Some(&listed));
    assert_eq!(text(&seen, "more_url"), "https://github.com/apps/a3-118/installations/new");
    assert_eq!(choices(&helper).await.pointer("/projects/1"), None, "不是管理员的项目不列");

    let preview = server.as_someone(&boss, Method::GET, &format!("/v1/choices/{TOOL}"), Value::Null).await;
    assert_eq!(preview.get("ready_made"), Some(&json!(true)));
    assert_eq!(preview.get("pipelines").and_then(Value::as_array).unwrap().len(), 4);
    github.tool().put_file(".a3-118/config.json", "{ 写错了");
    let broken = server.as_someone(&boss, Method::GET, &format!("/v1/choices/{TOOL}"), Value::Null).await;
    assert!(text(&broken, "problem").contains("JSON"), "{broken}");

    let me = async |cookie: &str| server.as_someone(cookie, Method::GET, "/v1/me", Value::Null).await;
    assert_eq!(me(&boss).await.get("known"), Some(&json!(true)));
    github.passes_last(0);
    let (_, boss) = server.enter(&github, "boss").await;
    github.leave("boss");
    assert_eq!(text(&choices(&boss).await, "problem"), "退出再登录一次，才看得到你能加的项目");
    assert_eq!(me(&boss).await.get("known"), Some(&json!(false)));
}
