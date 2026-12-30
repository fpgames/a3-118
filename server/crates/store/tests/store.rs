#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::collections::BTreeSet;

use a3_core::{
    Draft, Engine, Entry, Fast, Machine, MachineId, Model, News, NewsKind, Order, OrderId, OrderKey, Person,
    Pipeline, PipelineId, Placing, Run, RunId, RunState, Spec, Stage, StepId,
};
use a3_fake::Database;
use a3_store::{Batch, Store, StoreError};

fn placing() -> Placing {
    let text = |text: &str| text.to_owned();
    let draft = Draft { title: text("灯"), want: text("一盏"), skip: text("无"), done: text("亮") };
    let by = Person::parse("someone").unwrap();
    let key = OrderKey::parse("order-000000000001").unwrap();
    Placing { key, spec: Spec::parse(draft).unwrap(), by, pipeline: Pipeline::plain(), commit: None }
}

fn order(stage: Stage) -> Order {
    let Placing { key, spec, by, pipeline, commit } = placing();
    Order {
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
        placed_at_ms: 1,
    }
}

fn run(number: u64, state: RunState) -> Run {
    Run {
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
    }
}

fn entry(seq: u64) -> Entry {
    Entry {
        seq,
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
    let first = Batch {
        orders: vec![&waiting],
        placing: vec![(&key, Some(&placing))],
        runs: vec![&open],
        entries: &entries,
        ..Batch::default()
    };
    store.save(&first).await.unwrap();
    assert_eq!(store.load().await.unwrap().kept.placing, std::slice::from_ref(&placing));
    let again = [entry(2), entry(3)];
    let second = Batch {
        orders: vec![&ready],
        placing: vec![(&key, None)],
        runs: vec![&next, &done],
        entries: &again,
        ..Batch::default()
    };
    store.save(&second).await.unwrap();
    drop(store);

    let mut store = Store::open(&database.url).await.unwrap();
    let saved = store.load().await.unwrap();
    assert_eq!((saved.kept.orders, saved.kept.placing.len(), saved.last_seq), (vec![ready], 0, 3));
    assert_eq!(saved.kept.runs, [done, next]);
    let all = [entry(1), entry(2), entry(3)];
    assert_eq!(store.entries(OrderId(12)).await.unwrap(), all);
    assert_eq!(store.recent(2).await.unwrap(), all[1..]);
    assert_eq!(store.entries(OrderId(1)).await.unwrap(), []);
}

#[tokio::test]
async fn the_database_refuses_two_open_runs_of_one_order_and_keeps_nothing_of_it() {
    let database = Database::new().await;
    let mut store = Store::open(&database.url).await.unwrap();
    let (one, two, order) = (run(1, RunState::Sent), run(2, RunState::Sent), order(Stage::Opening));
    let batch = Batch { orders: vec![&order], runs: vec![&one, &two], ..Batch::default() };
    let refused = store.save(&batch).await.unwrap_err().to_string();
    assert!(refused.contains("one_open_run_per_order"), "{refused}");
    assert_eq!(store.load().await.unwrap().kept.orders, []);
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
    store.adopt(&[(mac.clone(), "old".to_owned())]).await.unwrap();
    let mut tuned = Machine::new(mac.clone());
    tuned.tuning.slots = 1;
    let added = Machine::new(win.clone());
    let machines = vec![(&mac, Some(&tuned)), (&win, Some(&added))];
    store.save(&Batch { machines, ..Batch::default() }).await.unwrap();
    let saved = store.load().await.unwrap();
    assert_eq!((saved.kept.machines, saved.keys.len()), (vec![tuned.clone()], 1), "没有接入码的不算加好");
    store.give_key(&win, "new").await.unwrap();
    store.adopt(&[(mac.clone(), "other".to_owned())]).await.unwrap();
    let saved = store.load().await.unwrap();
    assert_eq!(saved.kept.machines, [tuned, added]);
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
        store.save(&Batch { models, ..Batch::default() }).await.unwrap();
        let expected: Vec<_> = chosen.into_iter().map(|model| (step.clone(), model)).collect();
        assert_eq!(store.load().await.unwrap().kept.models, expected);
    }
}

#[tokio::test]
async fn a_wrong_address_is_explained_without_showing_it() {
    let refused = Store::open("mysql://me:secret@db/x").await.unwrap_err();
    assert!(matches!(refused, StoreError::Address));
    assert!(!refused.to_string().contains("secret"));
}
