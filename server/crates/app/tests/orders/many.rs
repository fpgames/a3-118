use a3_fake::TOOL;
use reqwest::Method;

use super::*;

impl Server {
    async fn admin(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.call_as(&format!("Bearer {}", admin_token()), "", method, path, body).await
    }

    async fn sees(&self, cookie: &str, path: &str) -> (StatusCode, Value) {
        self.call_as("", cookie, Method::GET, path, Value::Null).await
    }

    async fn adds_the_tool(&self, github: &GitHub) {
        github.tool().put_pipelines(PIPELINES, &["do", "review"]);
        let body = json!({ "repo": TOOL, "machines": [{ "machine": "mac-7" }] });
        let (status, reply) = self.admin(Method::POST, "/v1/projects", body).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        let known = async {
            while self.on(TOOL).shop().await.is_ok_and(|shop| shop.pipelines.is_empty()) {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, known).await.expect("应该很快读到新项目的流水线");
    }

    async fn reaches(&self, repo: &str, number: u64, wanted: fn(&OrderState) -> bool) -> OrderView {
        let client = self.on(repo);
        let reached = async {
            loop {
                match client.order(number).await {
                    Ok(order) if wanted(&order.state) => return order,
                    _ => sleep(Duration::from_millis(5)).await,
                }
            }
        };
        timeout(SOON, reached).await.unwrap_or_else(|_| panic!("{repo} 的 {number} 没走到"))
    }

    async fn finishes(&self, repo: &str, number: u64) -> OrderView {
        self.reaches(repo, number, |state| *state == OrderState::Ready).await
    }
}

fn at(repo: &str, rest: &str) -> String {
    format!("/v1/projects/{repo}/{rest}")
}

#[tokio::test]
async fn one_machine_works_for_two_projects_and_their_numbers_never_mix() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let machine = server.machine();
    server.adds_the_tool(&github).await;
    let (game, tool) = (server.on(REPO), server.on(TOOL));
    let first = game.place(&lamp(&key(), "one")).await.unwrap().number;
    let second =
        tool.place(&PlaceOrder { title: "做一把尺".to_owned(), ..lamp(&key(), "review") }).await.unwrap();
    assert_eq!((first, second.number), (1, 1));
    let (first, second) = (server.finishes(REPO, 1).await, server.finishes(TOOL, 1).await);
    let (_, projects) = server.admin(Method::GET, "/v1/projects", Value::Null).await;
    let online: Vec<_> = projects.as_array().unwrap().iter().map(|one| one["online"].clone()).collect();
    assert_eq!(online, [json!(1), json!(1)], "一台机器给两个项目用，两边都数得到");
    assert_eq!((first.title.as_str(), first.attempts.len()), ("做一盏灯", 1));
    assert_eq!((second.title.as_str(), second.attempts.len()), ("做一把尺", 2));
    assert_eq!(text(&only(github.issues()), "title"), "做一盏灯");
    assert_eq!(text(&only(github.tool().issues()), "title"), "做一把尺");
    assert_eq!(only(github.tool().pulls()).get("draft"), Some(&json!(false)));
    let repos: Vec<_> = machine.seen().iter().map(|work| text(work, "repo")).collect();
    assert_eq!(repos.iter().filter(|repo| *repo == TOOL).count(), 2);
    assert_eq!(repos.iter().filter(|repo| *repo == REPO).count(), 1);
    assert_eq!((game.events(1).await.unwrap().len(), tool.events(1).await.unwrap().len()), (6, 9));
    drop((server, machine));

    let writes = (github.writes().len(), github.tool().writes().len());
    let server = Server::with(&github, &database).await;
    assert_eq!(server.finishes(TOOL, 1).await.attempts, second.attempts);
    assert_eq!(server.finishes(REPO, 1).await.attempts, first.attempts);
    let (_, projects) = server.admin(Method::GET, "/v1/projects", Value::Null).await;
    let names: Vec<_> = projects.as_array().unwrap().iter().map(|one| text(one, "repo")).collect();
    assert_eq!(names, [REPO, TOOL]);
    sleep(Duration::from_millis(100)).await;
    assert_eq!((github.writes().len(), github.tool().writes().len()), writes);
}

#[tokio::test]
async fn someone_with_one_project_sees_nothing_of_the_other() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let machine = server.machine();
    server.adds_the_tool(&github).await;
    github.allow("writer", "write");
    github.tool().allow("boss", "admin");
    server.on(TOOL).place(&lamp(&key(), "one")).await.unwrap();
    let run = server.finishes(TOOL, 1).await.attempts[0].run.clone();
    let (_, writer) = server.enter(&github, "writer").await;
    let (_, boss) = server.enter(&github, "boss").await;

    for (person, theirs, other) in [(&writer, REPO, TOOL), (&boss, TOOL, REPO)] {
        let (status, projects) = server.sees(person, "/v1/projects").await;
        assert_eq!(
            (status, text(&only(projects.as_array().unwrap().clone()), "repo")),
            (StatusCode::OK, theirs.to_owned())
        );
        for rest in ["me", "shop", "orders", "orders/1", "orders/1/events", "events", "workshop", "machines"]
        {
            let (status, reply) = server.sees(person, &at(other, rest)).await;
            assert_eq!(
                (status, text(&reply, "code").as_str()),
                (StatusCode::FORBIDDEN, "not_allowed"),
                "{rest}"
            );
        }
        assert_eq!(server.sees(person, &at(theirs, "orders")).await.0, StatusCode::OK);
        let (_, machines) = server.sees(person, "/v1/machines").await;
        let seen = machines.to_string();
        assert!(seen.contains(theirs) && !seen.contains(other), "{seen}");
        let order = json!({ "key": new_command_key().to_string(), "command": { "kind": "cancel" } });
        let ordered = server.call_as("", person, Method::POST, &at(other, "orders/1/commands"), order).await;
        assert_eq!(ordered.0, StatusCode::FORBIDDEN);
    }
    assert_eq!(
        server.sees(&writer, "/v1/projects/no/such/orders").await.1,
        server.sees(&writer, &at(TOOL, "orders")).await.1
    );
    for path in [
        format!("/v1/runs/{run}/files/1"),
        format!("/v1/runs/{run}/files/1/open"),
        at(REPO, &format!("runs/{run}/files/1")),
    ] {
        assert_eq!(server.sees(&writer, &path).await.0, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(text(&server.sees(&boss, &path).await.1, "code"), "no_storage", "{path}");
    }
    assert_eq!(text(&server.sees(&writer, "/v1/orders").await.1, "code"), "which_project");
    drop(machine);
}

#[tokio::test]
async fn the_news_of_a_project_stay_in_it() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let _machine = server.machine();
    server.adds_the_tool(&github).await;
    github.allow("writer", "write");
    let (_, writer) = server.enter(&github, "writer").await;
    server
        .on(TOOL)
        .place(&PlaceOrder { title: "别人看不到".to_owned(), ..lamp(&key(), "one") })
        .await
        .unwrap();
    server.finishes(TOOL, 1).await;
    let url = format!("{}{}", server.url, at(REPO, "events?after=0"));
    let reply = browser().get(url).header("cookie", &writer).send().await.unwrap();
    server.on(TOOL).place(&lamp(&key(), "one")).await.unwrap();
    server.on(REPO).place(&lamp(&key(), "one")).await.unwrap();
    server.finishes(REPO, 1).await;
    let mut heard = String::new();
    let mut parts = std::pin::pin!(reply.bytes_stream());
    let listening = async {
        while !heard.contains("\"finished\"") {
            heard.push_str(str::from_utf8(&parts.next().await.unwrap().unwrap()).unwrap());
        }
    };
    timeout(SOON, listening).await.unwrap();
    let news: Vec<Value> = heard
        .lines()
        .filter_map(|line| serde_json::from_str(line.strip_prefix("data: ")?).ok())
        .filter(|data: &Value| data.get("news").is_some())
        .collect();
    assert_eq!(news.len(), server.on(REPO).events(1).await.unwrap().len(), "{news:?}");
}

#[tokio::test]
async fn a_machine_pulls_only_what_it_was_given() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    server.adds_the_tool(&github).await;
    let bearer = format!("Bearer {}", machine_token());
    let hello = async || {
        let request = browser().get(format!("{}/v1/work", server.url)).header("authorization", &bearer);
        let mut parts = std::pin::pin!(request.send().await.unwrap().bytes_stream());
        let first = timeout(SOON, parts.next()).await.unwrap().unwrap().unwrap();
        let line =
            str::from_utf8(&first).unwrap().lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
        serde_json::from_str::<Value>(line).unwrap()
    };
    let paths = |hello: &Value| -> Vec<String> {
        hello
            .get("repos")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|link| text(link, "path"))
            .collect()
    };
    let pulls = async |path: &str| {
        let url = format!("{}{path}/info/refs?service=git-upload-pack", server.url);
        browser().get(url).send().await.unwrap().status()
    };
    let both = hello().await;
    assert_eq!(text(both.get("repo").unwrap(), "repo"), REPO, "旧插件只认第一个");
    let [game, tool] = <[String; 2]>::try_from(paths(&both)).unwrap();
    assert_ne!(pulls(&tool).await, StatusCode::UNAUTHORIZED);
    let (status, _) = server.admin(Method::PUT, &at(TOOL, "machines"), json!({ "machines": [] })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(paths(&hello().await), std::slice::from_ref(&game));
    assert_eq!(pulls(&tool).await, StatusCode::UNAUTHORIZED);
    assert_ne!(pulls(&game).await, StatusCode::UNAUTHORIZED);
    assert_eq!(pulls(&game.replace("game.git", "other.git")).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn trouble_in_one_project_does_not_stop_the_other() {
    let (github, database) = (workshop().await, Database::new().await);
    let server = Server::with(&github, &database).await;
    let _machine = server.machine();
    server.adds_the_tool(&github).await;
    github.set_down(true);
    server.on(TOOL).place(&lamp(&key(), "one")).await.unwrap();
    server.finishes(TOOL, 1).await;
    github.set_down(false);
    github.put_file(".a3-118/config.json", "{ 写错了");
    let broken = async {
        while server.on(REPO).shop().await.unwrap().problem.is_none() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, broken).await.unwrap();
    assert!(server.on(REPO).place(&lamp(&key(), "one")).await.is_err());
    server.on(TOOL).place(&lamp(&key(), "one")).await.unwrap();
    server.finishes(TOOL, 3).await;
}

#[tokio::test]
async fn only_the_owner_adds_and_removes_projects() {
    let (github, database) = (workshop().await, Database::new().await);
    github.tool().put_pipelines(PIPELINES, &["do", "review"]);
    for person in ["boss", "keeper"] {
        github.allow(person, "admin");
        github.tool().allow(person, "admin");
    }
    let server = Opening { database: Some(&database), owner: "Keeper", ..Opening::new(&github) }.open().await;
    let (_, boss) = server.enter(&github, "boss").await;
    let (_, keeper) = server.enter(&github, "keeper").await;
    let add = json!({ "repo": "SomeOne/tool" });
    let changes = [
        (Method::POST, "/v1/projects".to_owned(), add.clone()),
        (Method::PUT, at(REPO, "machines"), json!({ "machines": [] })),
        (Method::DELETE, format!("/v1/projects/{REPO}"), Value::Null),
        (Method::GET, "/v1/knocks".to_owned(), Value::Null),
        (Method::GET, "/v1/topology".to_owned(), Value::Null),
        (Method::POST, "/v1/machines".to_owned(), json!({ "machine": "win-1" })),
    ];
    for (method, path, body) in changes {
        let (status, reply) = server.call_as("", &boss, method, &path, body).await;
        assert_eq!((status, text(&reply, "code").as_str()), (StatusCode::FORBIDDEN, "admin_only"), "{path}");
    }
    assert_eq!(server.sees(&keeper, "/v1/me").await.1.get("owner"), Some(&json!(true)));
    assert_eq!(server.sees(&keeper, "/v1/topology").await.0, StatusCode::OK);
    assert_eq!(server.sees(&boss, "/v1/me").await.1.get("owner"), Some(&json!(false)));

    let post = async |body: Value| server.call_as("", &keeper, Method::POST, "/v1/projects", body).await;
    assert_eq!(text(&post(json!({ "repo": "someone/nothing" })).await.1, "code"), "unknown_project");
    assert_eq!(
        text(&post(json!({ "repo": TOOL, "machines": [{ "machine": "no-1" }] })).await.1, "code"),
        "unknown_machine"
    );
    let (status, _) = post(add.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text(&post(add).await.1, "code"), "repeated_project");
    let (_, projects) = server.sees(&keeper, "/v1/projects").await;
    assert_eq!(text(&projects[1], "repo"), TOOL, "名字照 GitHub 上的写");
    assert_eq!(projects[1].get("machines"), Some(&json!([])), "没勾的机器不给它用");

    let placed = async {
        while server.on(TOOL).place(&lamp(&key(), "one")).await.is_err() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, placed).await.unwrap();
    let waits = server.reaches(TOOL, 1, |state| matches!(state, OrderState::Queued { .. })).await;
    let OrderState::Queued { wait } = waits.state else { panic!() };
    assert_eq!(json!(wait), json!("no_machine"));
    let shut = async || {
        server.call_as("", &keeper, Method::DELETE, &format!("/v1/projects/{TOOL}"), Value::Null).await
    };
    assert_eq!(text(&shut().await.1, "code"), "busy");
    let command = CommandOrder { key: new_command_key().to_string(), command: Command::Cancel };
    server.on(TOOL).command(1, &command).await.unwrap();
    server.reaches(TOOL, 1, |state| *state == OrderState::Cancelled).await;
    assert_eq!(shut().await.0, StatusCode::OK);
    assert_eq!(server.sees(&keeper, "/v1/projects").await.1.as_array().unwrap().len(), 1);
    assert_eq!(server.sees(&keeper, "/v1/orders").await.0, StatusCode::OK, "只剩一个，又不用写明了");
    drop(server);
    let server = Opening { database: Some(&database), ..Opening::new(&github) }.open().await;
    assert_eq!(server.client().orders().await.unwrap(), []);
}

#[tokio::test]
async fn an_old_plugin_keeps_the_project_it_had() {
    let (github, database) = (workshop().await, Database::new().await);
    let opening = Opening { database: Some(&database), repo: TOOL, ..Opening::new(&github) };
    github.tool().put_pipelines(PIPELINES, &["do", "review"]);
    let server = opening.open().await;
    let body = json!({ "repo": REPO, "machines": [{ "machine": "mac-7" }] });
    assert_eq!(server.admin(Method::POST, "/v1/projects", body).await.0, StatusCode::OK);
    let request = browser().get(format!("{}/v1/work", server.url)).bearer_auth(machine_token());
    let mut parts = std::pin::pin!(request.send().await.unwrap().bytes_stream());
    let first = timeout(SOON, parts.next()).await.unwrap().unwrap().unwrap();
    let hello = str::from_utf8(&first).unwrap().lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
    let hello: Value = serde_json::from_str(hello).unwrap();
    assert_eq!(text(hello.get("repo").unwrap(), "repo"), TOOL, "后加的排前面，旧插件也不换");
    assert_eq!(hello.get("repos").and_then(Value::as_array).unwrap().len(), 2);
}

#[tokio::test]
async fn a_connected_machine_starts_on_a_project_as_soon_as_it_is_given() {
    let (github, database) = (workshop().await, Database::new().await);
    github.tool().put_pipelines(PIPELINES, &["do", "review"]);
    let server = Server::with(&github, &database).await;
    let _machine = server.machine();
    let first = server.place("one").await;
    server.ready(first).await;
    assert_eq!(server.admin(Method::POST, "/v1/projects", json!({ "repo": TOOL })).await.0, StatusCode::OK);
    let placed = async {
        while server.on(TOOL).place(&lamp(&key(), "one")).await.is_err() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, placed).await.unwrap();
    let given = json!({ "machines": [{ "machine": "mac-7", "pipelines": ["one"] }] });
    assert_eq!(server.admin(Method::PUT, &at(TOOL, "machines"), given).await.0, StatusCode::OK);
    server.finishes(TOOL, 1).await;
    let tuned = json!({ "enabled": true, "slots": 5 });
    assert_eq!(server.admin(Method::PUT, "/v1/machines/mac-7", tuned).await.0, StatusCode::OK);
    let (_, machines) = server.admin(Method::GET, "/v1/machines", Value::Null).await;
    assert_eq!(machines.pointer("/0/tuning/slots"), Some(&json!(5)));
    assert_eq!(
        machines.pointer("/0/projects/1/pipelines"),
        Some(&json!(["one"])),
        "改整台的设置，不动每个项目的"
    );
}

#[tokio::test]
async fn a_card_shows_what_is_going_on_and_faces_come_through_the_factory() {
    let (github, database) = (workshop().await, Database::new().await);
    github.allow("writer", "write");
    let server = Server::with(&github, &database).await;
    let quiet = server.acting(|_| vec![]);
    let (_, writer) = server.enter(&github, "writer").await;
    let number = server.places(&writer, "one").await;
    server.until(number, "在做", |order| matches!(order.state, OrderState::Working { .. })).await;
    let (_, projects) = server.sees(&writer, "/v1/projects").await;
    let doing = json!([{ "order": number, "title": "做一盏灯", "step": "do" }]);
    assert_eq!((&projects[0]["doing"], &projects[0]["waiting"]), (&doing, &json!([])));
    drop(quiet);

    let face = async |cookie: &str, login: &str| {
        let url = format!("{}/v1/faces/{login}", server.url);
        let reply = browser().get(url).header("cookie", cookie).send().await.unwrap();
        let kind = reply.headers().get("content-type").map(|kind| kind.to_str().unwrap().to_owned());
        (reply.status(), kind, reply.bytes().await.unwrap().len())
    };
    let (status, kind, size) = face(&writer, "writer").await;
    assert_eq!((status, kind.as_deref(), size > 1000), (StatusCode::OK, Some("image/png"), true));
    assert_eq!(face(&writer, "nobody").await.0, StatusCode::NOT_FOUND);
    assert_eq!(face(&writer, "a%2Fb").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(face("", "writer").await.0, StatusCode::UNAUTHORIZED, "没登录的取不到");
}
