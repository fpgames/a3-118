#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::collections::BTreeSet;

use a3_core::{
    Draft, Entry, MachineId, News, NewsKind, Order, OrderId, OrderKey, Person, Pipeline, Placing, Run, RunId,
    RunState, Spec, Stage,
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
        template: String::new(),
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
    };
    store.save(&first).await.unwrap();
    assert_eq!(store.load().await.unwrap().placing, std::slice::from_ref(&placing));
    let again = [entry(2), entry(3)];
    let second = Batch {
        orders: vec![&ready],
        placing: vec![(&key, None)],
        runs: vec![&next, &done],
        entries: &again,
    };
    store.save(&second).await.unwrap();
    drop(store);

    let mut store = Store::open(&database.url).await.unwrap();
    let saved = store.load().await.unwrap();
    assert_eq!((saved.orders, saved.placing.len(), saved.last_seq), (vec![ready], 0, 3));
    assert_eq!(saved.runs, [done, next]);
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
    assert_eq!(store.load().await.unwrap().orders, []);
}

#[tokio::test]
async fn a_wrong_address_is_explained_without_showing_it() {
    let refused = Store::open("mysql://me:secret@db/x").await.unwrap_err();
    assert!(matches!(refused, StoreError::Address));
    assert!(!refused.to_string().contains("secret"));
}
