#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::collections::{BTreeMap, BTreeSet};

use a3_core::{
    Draft, Engine, Entry, Fast, Machine, MachineId, Model, News, NewsKind, Order, OrderId, OrderKey, Person,
    Pipeline, PipelineId, Placing, RepoId, Run, RunId, RunKind, RunState, Site, Spec, Stage, StepId,
};
use a3_fake::Database;
use a3_store::{Batch, Part, Store, StoreError};
use serde_json::json;
use sqlx::{Connection, PgConnection, migrate::Migrator};

fn game() -> RepoId {
    RepoId::parse("someone/game").unwrap()
}

fn tool() -> RepoId {
    RepoId::parse("someone/tool").unwrap()
}

fn placing() -> Placing {
    let text = |text: &str| text.to_owned();
    let draft = Draft { title: text("灯"), want: text("一盏"), skip: text("无"), done: text("亮") };
    let by = Person::parse("someone").unwrap();
    let key = OrderKey::parse("order-000000000001").unwrap();
    Placing {
        sessions: Box::default(),
        review: None,
        look: None,
        key,
        spec: Spec::parse(draft).unwrap(),
        by,
        pipeline: Pipeline::plain(),
        commit: None,
    }
}

fn order(stage: Stage) -> Order {
    let Placing { key, spec, by, pipeline, commit, .. } = placing();
    Order {
        sessions: Box::default(),
        review: None,
        look: None,
        id: OrderId(12),
        key,
        spec,
        by,
        pipeline,
        commit,
        pull: Some(13),
        attempts: vec![],
        stage,
        paused: false,
        main: None,
        unfit: BTreeSet::new(),
        template: String::new(),
        title: None,
        description: None,
        described: false,
        forgiven: 0,
        commands: vec![],
        questions: 0,
        answers: vec![],
        remarks: vec![],
        placed_at_ms: 1,
        merging: None,
        ci: a3_core::Ci::default(),
    }
}

fn run(number: u64, state: RunState) -> Run {
    Run {
        permission: None,
        kind: RunKind::Work,
        id: RunId::parse(&format!("run-{number:012}")).unwrap(),
        machine: MachineId::parse("mac-7").unwrap(),
        order: Some(OrderId(12)),
        team: false,
        text: "做".to_owned(),
        session: None,
        expects: BTreeSet::new(),
        files: vec![],
        asked_at_ms: number,
        state,
        model: None,
        code: None,
        tidied: false,
    }
}

#[test]
fn saved_runs_keep_their_role_across_upgrades_and_cleanup() {
    let mut work = run(1, RunState::Waiting);
    let mut old = serde_json::to_value(&work).unwrap();
    let fields = old.as_object_mut().unwrap();
    fields.remove("review");
    fields.remove("tidied");
    assert_eq!(serde_json::from_value::<Run>(old.clone()).unwrap(), work);
    old["prepares"] = true.into();
    assert_eq!(serde_json::from_value::<Run>(old.clone()).unwrap().kind, RunKind::Prepare);
    old["review"] = true.into();
    assert!(serde_json::from_value::<Run>(old).is_err());
    work.kind = RunKind::Review;
    work.tidied = true;
    let stored = serde_json::to_value(&work).unwrap();
    assert_eq!(stored["review"], true);
    assert_eq!(stored["prepares"], false);
    assert_eq!(serde_json::from_value::<Run>(stored).unwrap(), work);
}

fn entry(seq: u64) -> Entry {
    Entry {
        seq,
        repo: game(),
        news: News {
            order: OrderId(12),
            at_ms: seq,
            kind: NewsKind::Stopped { reason: format!("第 {seq} 条") },
        },
    }
}

#[tokio::test]
async fn what_is_saved_comes_back_after_reopening() {
    let database = Database::new().await;
    let mut store = Store::open(&database.url).await.unwrap();
    let (waiting, ready) = (order(Stage::Opening), order(Stage::Ready));
    let (open, done) =
        (run(1, RunState::Sent), run(1, RunState::Failed { at_ms: 9, reason: "断了".to_owned() }));
    let (next, placing, entries) = (run(2, RunState::Sent), placing(), [entry(1), entry(2)]);
    let key = placing.key.clone();
    let repo = game();
    let first = Batch {
        parts: vec![Part {
            repo: Some(&repo),
            orders: vec![&waiting],
            placing: vec![(&key, Some(&placing))],
            runs: vec![&open],
            ..Part::default()
        }],
        entries: &entries,
        ..Batch::default()
    };
    store.save(&first).await.unwrap();
    assert_eq!(store.of(&repo).await.unwrap().placing, std::slice::from_ref(&placing));
    let again = [entry(2), entry(3)];
    let second = Batch {
        parts: vec![Part {
            repo: Some(&repo),
            orders: vec![&ready],
            placing: vec![(&key, None)],
            runs: vec![&next, &done],
            ..Part::default()
        }],
        entries: &again,
        ..Batch::default()
    };
    store.save(&second).await.unwrap();
    drop(store);

    let mut store = Store::open(&database.url).await.unwrap();
    let saved = store.load().await.unwrap();
    let kept = store.of(&repo).await.unwrap();
    assert_eq!((kept.orders, kept.placing.len(), saved.last_seq), (vec![ready], 0, 3));
    assert_eq!(kept.runs, [done, next]);
    let all = [entry(1), entry(2), entry(3)];
    assert_eq!(store.entries(&repo, OrderId(12)).await.unwrap(), all);
    assert_eq!(store.recent(2).await.unwrap(), all[1..]);
    assert_eq!(store.entries(&repo, OrderId(1)).await.unwrap(), []);
}

#[tokio::test]
async fn the_database_refuses_two_open_runs_of_one_order_and_keeps_nothing_of_it() {
    let database = Database::new().await;
    let mut store = Store::open(&database.url).await.unwrap();
    let (one, two, order) = (run(1, RunState::Sent), run(2, RunState::Sent), order(Stage::Opening));
    let repo = game();
    let part = Part { repo: Some(&repo), orders: vec![&order], runs: vec![&one, &two], ..Part::default() };
    let batch = Batch { parts: vec![part], ..Batch::default() };
    let refused = store.save(&batch).await.unwrap_err().to_string();
    assert!(refused.contains("one_open_run_per_order"), "{refused}");
    assert_eq!(store.of(&repo).await.unwrap().orders, []);
}

fn model(name: &str) -> Model {
    let text = |text: &str| text.to_owned();
    Model {
        engine: Engine::Pi,
        provider: text("team"),
        model: text(name),
        effort: String::new(),
        fast: Fast::Off,
        device: None,
        group: None,
        name: text(name),
        source: text("团队共用"),
    }
}

#[tokio::test]
async fn machines_keep_their_settings_and_a_removed_one_stays_removed() {
    let database = Database::new().await;
    let mut store = Store::open(&database.url).await.unwrap();
    let id = |name: &str| MachineId::parse(name).unwrap();
    let (mac, win) = (id("mac-7"), id("win-1"));
    assert_eq!(store.adopt(&[(mac.clone(), "old".to_owned())]).await.unwrap(), std::slice::from_ref(&mac));
    let mut tuned = Machine::new(mac.clone());
    tuned.tuning.slots = Some(1);
    let added = Machine::new(win.clone());
    let machines = vec![(&mac, Some(&tuned)), (&win, Some(&added))];
    store.save(&Batch { machines, ..Batch::default() }).await.unwrap();
    let saved = store.load().await.unwrap();
    assert_eq!((saved.yard.machines, saved.keys.len()), (vec![tuned.clone()], 1), "没有接入码的不算加好");
    store.give_key(&win, "new").await.unwrap();
    assert_eq!(store.adopt(&[(mac.clone(), "other".to_owned())]).await.unwrap(), []);
    let saved = store.load().await.unwrap();
    assert_eq!(saved.yard.machines, [tuned, added]);
    let keys: Vec<_> = saved.keys.values().map(String::as_str).collect();
    assert_eq!(keys, ["old", "new"]);

    store.save(&Batch { machines: vec![(&mac, None)], ..Batch::default() }).await.unwrap();
    store.adopt(&[(mac, "old".to_owned())]).await.unwrap();
    let left: Vec<_> = store.load().await.unwrap().keys.into_keys().collect();
    assert_eq!(left, [win], "移除过的机器不会因为重启又回来");
}

#[tokio::test]
async fn the_model_of_a_step_is_kept_changed_and_forgotten() {
    let database = Database::new().await;
    let mut store = Store::open(&database.url).await.unwrap();
    let step = (PipelineId::parse("dev").unwrap(), StepId::parse("check").unwrap());
    for chosen in [Some(model("one")), Some(model("two")), None] {
        let models = vec![(&step, chosen.as_ref())];
        let repo = game();
        let parts = vec![Part { repo: Some(&repo), models, ..Part::default() }];
        store.save(&Batch { parts, ..Batch::default() }).await.unwrap();
        let expected: Vec<_> = chosen.into_iter().map(|model| (step.clone(), model)).collect();
        assert_eq!(store.of(&repo).await.unwrap().models, expected);
        assert_eq!(store.of(&tool()).await.unwrap().models, []);
    }
}

#[tokio::test]
async fn projects_keep_the_same_numbers_apart() {
    let database = Database::new().await;
    let mut store = Store::open(&database.url).await.unwrap();
    let (game, tool) = (game(), tool());
    let (first, mut second) = (order(Stage::Ready), order(Stage::Opening));
    second.key = OrderKey::parse("order-000000000002").unwrap();
    let (one, two) = (run(1, RunState::Sent), run(2, RunState::Sent));
    let part = |repo, order, run| Part { repo, orders: vec![order], runs: vec![run], ..Part::default() };
    let parts = vec![part(Some(&game), &first, &one), part(Some(&tool), &second, &two)];
    let sites = [&game, &tool].map(|repo| {
        (
            repo.clone(),
            Some(Site {
                repo: repo.clone(),
                given: BTreeMap::new(),
                fits: BTreeMap::new(),
                sessions: Box::default(),
                review: a3_core::ReviewPolicy::default(),
            }),
        )
    });
    let entries = [entry(1), Entry { repo: tool.clone(), ..entry(2) }];
    store.save(&Batch { parts, sites: &sites, entries: &entries, ..Batch::default() }).await.unwrap();
    let saved = store.load().await.unwrap();
    let back: Vec<_> =
        saved.sites.iter().map(|(site, kept)| (&site.repo, &kept.orders[0], &kept.runs[0])).collect();
    assert_eq!(back, [(&game, &first, &one), (&tool, &second, &two)]);
    assert_eq!(saved.yard.runs, []);
    assert_eq!(store.entries(&tool, OrderId(12)).await.unwrap(), entries[1..]);

    store.save(&Batch { sites: &[(tool.clone(), None)], ..Batch::default() }).await.unwrap();
    store.settle(&tool).await.unwrap();
    let left: Vec<_> = store.load().await.unwrap().sites.into_iter().map(|(site, _)| site.repo).collect();
    assert_eq!(left, [game], "移除过的项目不会因为重启又回来");
    assert_eq!(store.of(&tool).await.unwrap().orders, [second], "再加进来时，以前的订单还在");
}

#[tokio::test]
async fn what_an_older_server_saved_belongs_to_the_project_it_had() {
    let database = Database::new().await;
    let mut store = Store::open(&database.url).await.unwrap();
    let mac = MachineId::parse("mac-7").unwrap();
    store.adopt(&[(mac.clone(), "key".to_owned())]).await.unwrap();
    let mut machine = Machine::new(mac.clone());
    machine.tuning.pipelines = Some([PipelineId::parse("dev").unwrap()].into());
    let step = (PipelineId::parse("dev").unwrap(), StepId::parse("check").unwrap());
    let (order, placing, chosen) = (order(Stage::Opening), placing(), model("one"));
    let (ordered, asked) = (run(1, RunState::Sent), Run { order: None, ..run(2, RunState::Sent) });
    let old = Part {
        repo: None,
        orders: vec![&order],
        placing: vec![(&placing.key, Some(&placing))],
        runs: vec![&ordered, &asked],
        models: vec![(&step, Some(&chosen))],
    };
    let machines = vec![(&mac, Some(&machine))];
    store.save(&Batch { parts: vec![old], machines, ..Batch::default() }).await.unwrap();

    for _ in 0..2 {
        store.settle(&game()).await.unwrap();
        let saved = store.load().await.unwrap();
        assert_eq!(saved.yard.runs, std::slice::from_ref(&asked), "直接说的一句话不属于哪个项目");
        let (site, kept) = &saved.sites[0];
        assert_eq!((&site.repo, saved.sites.len()), (&game(), 1));
        assert_eq!(site.given, BTreeMap::from([(mac.clone(), machine.tuning.pipelines.clone())]));
        assert_eq!((&kept.orders[0], &kept.placing[0], &kept.runs[0]), (&order, &placing, &ordered));
        assert_eq!(kept.models, [(step.clone(), chosen.clone())]);
    }
}

#[tokio::test]
async fn a_wrong_address_is_explained_without_showing_it() {
    let refused = Store::open("mysql://me:secret@db/x").await.unwrap_err();
    assert!(matches!(refused, StoreError::Address));
    assert!(!refused.to_string().contains("secret"));
}

#[tokio::test]
async fn everything_saved_before_there_were_rounds_is_the_first_round() {
    let database = Database::new().await;
    let mut old = PgConnection::connect(&database.url).await.unwrap();
    let all = sqlx::migrate!("./migrations");
    let before: Vec<_> = all.iter().filter(|one| one.version < 5).cloned().collect();
    Migrator { migrations: before.into(), ..Migrator::DEFAULT }.run(&mut old).await.unwrap();
    let text = |value: serde_json::Value| value.to_string();
    let (order, run) = (order(Stage::Ready), run(1, RunState::Sent));
    let mac = Machine::new(MachineId::parse("mac-7").unwrap());
    let site = json!({ "repo": game(), "given": {} });
    for (order_sql, body) in [
        (
            "INSERT INTO orders (number, key, title, stage, body, repo) VALUES (12, 'k', 't', 's', $1::jsonb, 'someone/game')",
            text(json!(order)),
        ),
        (
            "INSERT INTO runs (id, order_number, machine, open, asked_at_ms, body, repo) VALUES ('run-000000000001', 12, 'mac-7', TRUE, 1, $1::jsonb, 'someone/game')",
            text(json!(run)),
        ),
        ("INSERT INTO machines (id, key_hash, body) VALUES ('mac-7', 'key', $1::jsonb)", text(json!(mac))),
        ("INSERT INTO projects (repo, body) VALUES ('someone/game', $1::jsonb)", text(site)),
        ("INSERT INTO people (name, sealed) VALUES ('boss', $1)", "sealed".to_owned()),
        (
            "INSERT INTO events (seq, order_number, at_ms, body, repo) VALUES (656, 12, 1, $1::jsonb, 'someone/game')",
            "{}".to_owned(),
        ),
    ] {
        sqlx::query(order_sql).bind(body).execute(&mut old).await.unwrap();
    }
    old.close().await.unwrap();

    let mut store = Store::open(&database.url).await.unwrap();
    assert_eq!((store.round().id, store.round().settings.clone()), (1, None));
    let first = store.load().await.unwrap();
    assert_eq!(first.sites[0].1.orders, std::slice::from_ref(&order));
    assert_eq!((first.sites[0].1.runs.len(), first.yard.machines.len()), (1, 1));
    store.keep_settings("one").await.unwrap();
    store.begin_again(5000).await.unwrap();
    assert_eq!((store.round().id, store.round().began_at_ms), (2, 5000));
    let second = store.load().await.unwrap();
    assert!(second.sites.is_empty() && second.keys.is_empty() && second.yard.machines.is_empty());
    assert_eq!(second.last_seq, 656, "事件的编号接着往下排");
    assert!(store.people().await.unwrap().is_empty() && store.recent(10).await.unwrap().is_empty());
    assert_eq!(store.elsewhere(&RepoId::parse("SomeOne/Game").unwrap()).await.unwrap(), [12].into());
    store.adopt(&[(mac.id.clone(), "key".to_owned())]).await.unwrap();
    store.settle(&game()).await.unwrap();
    let other = Run { text: "另一轮".to_owned(), ..run.clone() };
    let again = Part { repo: Some(&game()), orders: vec![&order], runs: vec![&other], ..Part::default() };
    store.save(&Batch { parts: vec![again], ..Batch::default() }).await.unwrap();
    assert!(!store.return_to(9).await.unwrap());
    assert!(store.return_to(1).await.unwrap());
    drop(store);
    let mut store = Store::open(&database.url).await.unwrap();
    assert_eq!((store.round().id, store.round().settings.as_deref()), (1, Some("one")));
    let back = store.load().await.unwrap();
    assert_eq!((back.sites.len(), back.keys.len()), (1, 1));
    assert_eq!(back.sites[0].1.runs, [run], "别的轮次改不到这一轮");
    let seen = store.rounds().await.unwrap();
    let seen: Vec<_> = seen.iter().map(|past| (past.round.id, past.active, past.orders)).collect();
    assert_eq!(seen, [(2, false, 1), (1, true, 1)]);
}
