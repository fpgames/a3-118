use a3_core::{
    ANSWER_LIMIT, Action, Event, Factory, MachineId, Outcome, Receipt, Refusal, RunId, RunState, SessionId,
    TEXT_LIMIT,
};
use proptest::prelude::*;

fn machine(name: &str) -> MachineId {
    MachineId::parse(name).expect("测试里的机器名都合规")
}

fn run(number: usize) -> RunId {
    RunId::parse(&format!("run-{number:012}")).expect("测试里的执行编号都合规")
}

fn session(name: &str) -> SessionId {
    SessionId::parse(name).expect("测试里的会话编号都合规")
}

fn factory() -> Factory {
    Factory::new([machine("mac"), machine("win")])
}

fn asked(number: usize, on: &str, continues: Option<usize>) -> Event {
    Event::Asked {
        run: run(number),
        machine: machine(on),
        text: format!("第 {number} 句"),
        continues: continues.map(run),
        at_ms: 1,
    }
}

fn answered(number: usize, on: &str, in_session: &str) -> Event {
    Event::Finished {
        run: run(number),
        machine: machine(on),
        outcome: Outcome::Answered { session: session(in_session), answer: "好".to_owned() },
        at_ms: 2,
    }
}

fn sent(actions: &[Action]) -> Vec<(String, String, Option<String>)> {
    actions
        .iter()
        .map(|Action::Send { machine, work }| {
            let session = work.session.as_ref().map(|session| session.as_str().to_owned());
            (machine.as_str().to_owned(), work.run.as_str().to_owned(), session)
        })
        .collect()
}

#[test]
fn an_online_machine_gets_work_at_once() {
    let mut factory = factory();
    factory.apply(Event::Connected { machine: machine("mac") }).unwrap();
    let (_, actions) = factory.apply(asked(1, "mac", None)).unwrap();
    assert_eq!(sent(&actions), [("mac".to_owned(), run(1).to_string(), None)]);
}

#[test]
fn an_offline_machine_gets_everything_when_it_connects() {
    let mut factory = factory();
    assert!(factory.apply(asked(1, "mac", None)).unwrap().1.is_empty());
    assert!(factory.apply(asked(2, "win", None)).unwrap().1.is_empty());
    assert!(factory.apply(asked(3, "mac", None)).unwrap().1.is_empty());
    let (_, actions) = factory.apply(Event::Connected { machine: machine("mac") }).unwrap();
    let runs: Vec<_> = sent(&actions).into_iter().map(|(_, run, _)| run).collect();
    assert_eq!(runs, [run(1).to_string(), run(3).to_string()]);
}

#[test]
fn reconnecting_sends_only_unfinished_work_again() {
    let mut factory = factory();
    factory.apply(Event::Connected { machine: machine("mac") }).unwrap();
    factory.apply(asked(1, "mac", None)).unwrap();
    factory.apply(asked(2, "mac", None)).unwrap();
    factory.apply(answered(1, "mac", "s1")).unwrap();
    factory.apply(Event::Disconnected { machine: machine("mac") }).unwrap();
    let (_, actions) = factory.apply(Event::Connected { machine: machine("mac") }).unwrap();
    assert_eq!(sent(&actions), [("mac".to_owned(), run(2).to_string(), None)]);
}

#[test]
fn continuing_uses_the_earlier_session() {
    let mut factory = factory();
    factory.apply(Event::Connected { machine: machine("mac") }).unwrap();
    factory.apply(asked(1, "mac", None)).unwrap();
    assert_eq!(factory.apply(asked(2, "mac", Some(1))), Err(Refusal::NothingToContinue(run(1))));
    factory.apply(answered(1, "mac", "s1")).unwrap();
    let (_, actions) = factory.apply(asked(2, "mac", Some(1))).unwrap();
    assert_eq!(sent(&actions), [("mac".to_owned(), run(2).to_string(), Some("s1".to_owned()))]);
    assert_eq!(factory.apply(asked(3, "win", Some(1))), Err(Refusal::SessionElsewhere(run(1))));
    assert_eq!(factory.apply(asked(3, "mac", Some(9))), Err(Refusal::UnknownRun(run(9))));
}

#[test]
fn a_result_counts_once_and_only_from_its_own_machine() {
    let mut factory = factory();
    factory.apply(asked(1, "mac", None)).unwrap();
    assert_eq!(factory.apply(answered(1, "win", "s1")), Err(Refusal::NotYours(run(1))));
    assert_eq!(factory.apply(answered(2, "mac", "s1")), Err(Refusal::UnknownRun(run(2))));
    assert_eq!(factory.apply(answered(1, "mac", "s1")).unwrap().0, Receipt::Applied);
    assert_eq!(factory.apply(answered(1, "mac", "s2")).unwrap().0, Receipt::AlreadyDone);
    let RunState::Finished { outcome: Outcome::Answered { session: kept, .. }, .. } =
        &factory.run(&run(1)).unwrap().state
    else {
        panic!("应该已经有回答");
    };
    assert_eq!(kept.as_str(), "s1");
}

#[test]
fn bad_requests_change_nothing() {
    let mut factory = factory();
    let ask = |text: String, on: &str| Event::Asked {
        run: run(1),
        machine: machine(on),
        text,
        continues: None,
        at_ms: 1,
    };
    assert_eq!(factory.apply(ask("  ".to_owned(), "mac")), Err(Refusal::BadText));
    assert_eq!(factory.apply(ask("x".repeat(TEXT_LIMIT + 1), "mac")), Err(Refusal::BadText));
    assert_eq!(factory.apply(ask("好".to_owned(), "nas")), Err(Refusal::UnknownMachine(machine("nas"))));
    assert_eq!(
        factory.apply(Event::Connected { machine: machine("nas") }),
        Err(Refusal::UnknownMachine(machine("nas")))
    );
    assert_eq!(factory.runs().count(), 0);
    factory.apply(ask("好".to_owned(), "mac")).unwrap();
    assert_eq!(factory.apply(ask("好".to_owned(), "mac")), Err(Refusal::RepeatedRun(run(1))));
    let long = Outcome::Failed { session: None, reason: "x".repeat(ANSWER_LIMIT + 1) };
    let finished = Event::Finished { run: run(1), machine: machine("mac"), outcome: long, at_ms: 2 };
    assert_eq!(factory.apply(finished), Err(Refusal::AnswerTooLong));
    assert_eq!(factory.run(&run(1)).unwrap().state, RunState::Waiting);
}

fn any_event() -> impl Strategy<Value = Event> {
    let name = prop_oneof![Just("mac"), Just("win")];
    prop_oneof![
        name.clone().prop_map(|on| Event::Connected { machine: machine(on) }),
        name.clone().prop_map(|on| Event::Disconnected { machine: machine(on) }),
        (0..12_usize, name.clone(), proptest::option::of(0..12_usize))
            .prop_map(|(number, on, continues)| asked(number, on, continues)),
        (0..12_usize, name, 0..4_usize).prop_map(|(number, on, chosen)| answered(
            number,
            on,
            &format!("s{chosen}")
        )),
    ]
}

proptest! {
    #[test]
    fn promises_hold_for_any_order_of_events(events in proptest::collection::vec(any_event(), 0..80)) {
        let mut factory = factory();
        for event in events {
            let before: Vec<_> = factory.runs().cloned().collect();
            let online: Vec<_> = factory.machines().filter(|(_, on)| *on).map(|(name, _)| name.clone()).collect();
            let connecting = match &event {
                Event::Connected { machine } => Some(machine.clone()),
                Event::Disconnected { .. } | Event::Asked { .. } | Event::Finished { .. } => None,
            };
            let result = factory.apply(event);
            for old in &before {
                let new = factory.run(&old.id).unwrap();
                prop_assert_eq!(&new.machine, &old.machine);
                prop_assert_eq!(&new.session, &old.session);
                if matches!(old.state, RunState::Finished { .. }) {
                    prop_assert_eq!(new, old);
                }
            }
            let Ok((_, actions)) = result else {
                prop_assert_eq!(factory.runs().cloned().collect::<Vec<_>>(), before);
                continue;
            };
            for Action::Send { machine, work } in &actions {
                let owner = factory.run(&work.run).unwrap();
                prop_assert_eq!(&owner.machine, machine);
                let finished = matches!(owner.state, RunState::Finished { .. });
                prop_assert!(!finished);
                prop_assert!(online.contains(machine) || connecting.as_ref() == Some(machine));
            }
            if let Some(machine) = connecting {
                let unfinished = factory
                    .runs()
                    .filter(|run| run.machine == machine && !matches!(run.state, RunState::Finished { .. }))
                    .count();
                prop_assert_eq!(actions.len(), unfinished);
            }
        }
    }
}
