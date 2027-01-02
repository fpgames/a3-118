use std::process::Command as Program;

use reqwest::Method;

use super::*;

async fn bare(github: &GitHub, database: &Database) -> Server {
    github.use_app();
    let opening = Opening::new(github);
    Opening { database: Some(database), app_key: &app::KEY, repo: "", owner: "boss", ..opening }.open().await
}

#[tokio::test]
async fn an_empty_factory_is_set_up_by_its_owner_alone() {
    let (github, database) = (workshop().await, Database::new().await);
    for person in ["boss", "writer"] {
        github.allow(person, "admin");
    }
    let server = bare(&github, &database).await;
    let (_, boss) = server.enter(&github, "boss").await;
    for path in ["/v1/projects", "/v1/machines"] {
        assert_eq!(server.as_someone(&boss, Method::GET, path, Value::Null).await, json!([]), "{path}");
    }
    let (_, early) = server.enter(&github, "writer").await;
    let (status, _) = server.call_as("", &early, Method::GET, "/v1/me", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "还没有项目，只有主人进得来");
    let choices = server.as_someone(&boss, Method::GET, "/v1/choices", Value::Null).await;
    assert!(choices.to_string().contains(REPO), "{choices}");

    let code = format!("a3k_{}", "a".repeat(64));
    let knocked = server.call_as(&format!("Bearer {code}"), "", Method::POST, "/v1/knock", json!({})).await;
    let door = format!("/v1/knocks/{}", text(&knocked.1, "number"));
    let add = json!({ "repo": REPO, "machines": [{ "machine": "win-1" }] });
    for (path, body) in [(door.as_str(), json!({ "machine": "win-1" })), ("/v1/projects", add)] {
        server.as_someone(&boss, Method::POST, path, body).await;
    }
    let (_, writer) = server.enter(&github, "writer").await;
    for (who, owner) in [(&boss, true), (&writer, false)] {
        let me = server.as_someone(who, Method::GET, "/v1/me", Value::Null).await;
        assert_eq!(me.get("owner"), Some(&json!(owner)), "项目的管理员不算工厂的主人");
    }
    server.know_the_pipelines().await;
    let machine = Machine::diligent(&server.url, &code);
    let number = server.places(&boss, "one").await;
    server.ready(number).await;
    drop((server, machine));

    let server = bare(&github, &database).await;
    assert_eq!(server.ready(number).await.number, number, "重启以后还在");
}

#[test]
fn a_factory_nobody_could_set_up_does_not_start() {
    let (long, database) = ("k".repeat(40), "postgres://nobody@127.0.0.1:1/none");
    for (key, database, missing) in
        [("", database, "A3_GITHUB_SIGN_KEY"), ("short", database, ""), (&long, "", "A3_DATABASE_URL")]
    {
        let started = Program::new(env!("CARGO_BIN_EXE_a3-118"))
            .args(["serve", "--admin-token", &long, "--github-token", "token", "--github-sign-key", key])
            .args(["--listen", "127.0.0.1:0", "--machines", "", "--database-url", database])
            .env_remove("A3_GITHUB_REPO")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&started.stderr).into_owned();
        assert!(!started.status.success() && said.contains(missing), "{said}");
    }
}
