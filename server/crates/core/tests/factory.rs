use std::collections::BTreeSet;

use a3_core::{
    ANSWER_LIMIT, Action, Ask, Event, FILE_LIMIT_BYTES, FILES_PER_RUN, Factory, FileKind, FileName,
    MachineId, Md5, Offer, Outcome, Receipt, Refusal, RunId, RunState, SessionId, TEXT_LIMIT,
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

fn apply(factory: &mut Factory, event: Event) -> Result<(Receipt, Vec<Action>), Refusal> {
    factory.apply(event, 1)
}

fn factory() -> Factory {
    Factory::new([machine("mac"), machine("win")])
}

fn asked(number: usize, on: &str, continues: Option<usize>) -> Event {
    expecting(number, on, continues, &[])
}

fn expecting(number: usize, on: &str, continues: Option<usize>, expects: &[FileKind]) -> Event {
    let ask = Ask {
        machine: machine(on),
        text: format!("第 {number} 句"),
        continues: continues.map(run),
        expects: expects.iter().copied().collect(),
    };
    Event::Asked { run: run(number), ask }
}

fn file(name: &str, version: u8) -> Offer {
    let md5 = Md5::parse(&format!("{version:032x}")).expect("测试里的校验值都合规");
    Offer { name: FileName::parse(name).expect("测试里的文件名都合规"), bytes: 10, md5 }
}

fn offered(number: usize, on: &str, offers: Vec<Offer>) -> Event {
    Event::Offered { run: run(number), machine: machine(on), offers }
}

fn stored(number: usize, on: &str, numbers: &[u32]) -> Event {
    Event::Stored { run: run(number), machine: machine(on), numbers: numbers.to_vec() }
}

fn answered(number: usize, on: &str, in_session: &str) -> Event {
    Event::Finished {
        run: run(number),
        machine: machine(on),
        outcome: Outcome::Answered { session: session(in_session), answer: "好".to_owned() },
    }
}

fn sent(actions: &[Action]) -> Vec<(String, String, Option<String>)> {
    actions
        .iter()
        .map(|action| {
            let Action::Send { machine, work } = action else { panic!("只该派活，却要 {action:?}") };
            let session = work.session.as_ref().map(|session| session.as_str().to_owned());
            (machine.as_str().to_owned(), work.run.as_str().to_owned(), session)
        })
        .collect()
}

#[test]
fn an_online_machine_gets_work_at_once() {
    let mut factory = factory();
    apply(&mut factory, Event::Connected { machine: machine("mac"), version: None }).unwrap();
    let (_, actions) = apply(&mut factory, asked(1, "mac", None)).unwrap();
    assert_eq!(sent(&actions), [("mac".to_owned(), run(1).to_string(), None)]);
}

#[test]
fn an_offline_machine_gets_everything_when_it_connects() {
    let mut factory = factory();
    assert!(apply(&mut factory, asked(1, "mac", None)).unwrap().1.is_empty());
    assert!(apply(&mut factory, asked(2, "win", None)).unwrap().1.is_empty());
    assert!(apply(&mut factory, asked(3, "mac", None)).unwrap().1.is_empty());
    let (_, actions) =
        apply(&mut factory, Event::Connected { machine: machine("mac"), version: None }).unwrap();
    let runs: Vec<_> = sent(&actions).into_iter().map(|(_, run, _)| run).collect();
    assert_eq!(runs, [run(1).to_string(), run(3).to_string()]);
}

#[test]
fn reconnecting_sends_only_unfinished_work_again() {
    let mut factory = factory();
    apply(&mut factory, Event::Connected { machine: machine("mac"), version: None }).unwrap();
    apply(&mut factory, asked(1, "mac", None)).unwrap();
    apply(&mut factory, asked(2, "mac", None)).unwrap();
    apply(&mut factory, answered(1, "mac", "s1")).unwrap();
    apply(&mut factory, Event::Disconnected { machine: machine("mac") }).unwrap();
    let (_, actions) =
        apply(&mut factory, Event::Connected { machine: machine("mac"), version: None }).unwrap();
    assert_eq!(sent(&actions), [("mac".to_owned(), run(2).to_string(), None)]);
}

#[test]
fn continuing_uses_the_earlier_session() {
    let mut factory = factory();
    apply(&mut factory, Event::Connected { machine: machine("mac"), version: None }).unwrap();
    apply(&mut factory, asked(1, "mac", None)).unwrap();
    assert_eq!(apply(&mut factory, asked(2, "mac", Some(1))), Err(Refusal::NothingToContinue(run(1))));
    apply(&mut factory, answered(1, "mac", "s1")).unwrap();
    let (_, actions) = apply(&mut factory, asked(2, "mac", Some(1))).unwrap();
    assert_eq!(sent(&actions), [("mac".to_owned(), run(2).to_string(), Some("s1".to_owned()))]);
    assert_eq!(apply(&mut factory, asked(3, "win", Some(1))), Err(Refusal::SessionElsewhere(run(1))));
    assert_eq!(apply(&mut factory, asked(3, "mac", Some(9))), Err(Refusal::UnknownRun(run(9))));
}

#[test]
fn a_result_counts_once_and_only_from_its_own_machine() {
    let mut factory = factory();
    apply(&mut factory, asked(1, "mac", None)).unwrap();
    assert_eq!(apply(&mut factory, answered(1, "win", "s1")), Err(Refusal::NotYours(run(1))));
    assert_eq!(apply(&mut factory, answered(2, "mac", "s1")), Err(Refusal::UnknownRun(run(2))));
    assert_eq!(apply(&mut factory, answered(1, "mac", "s1")).unwrap().0, Receipt::Applied);
    assert_eq!(apply(&mut factory, answered(1, "mac", "s2")).unwrap().0, Receipt::AlreadyDone);
    assert_eq!(factory.run(&run(1)).unwrap().session, Some(session("s1")));
}

#[test]
fn bad_requests_change_nothing() {
    let mut factory = factory();
    let ask = |text: String, on: &str| Event::Asked {
        run: run(1),
        ask: Ask { machine: machine(on), text, continues: None, expects: BTreeSet::new() },
    };
    assert_eq!(apply(&mut factory, ask("  ".to_owned(), "mac")), Err(Refusal::BadText));
    assert_eq!(apply(&mut factory, ask("x".repeat(TEXT_LIMIT + 1), "mac")), Err(Refusal::BadText));
    assert_eq!(
        apply(&mut factory, ask("好".to_owned(), "nas")),
        Err(Refusal::UnknownMachine(machine("nas")))
    );
    assert_eq!(
        apply(&mut factory, Event::Connected { machine: machine("nas"), version: None }),
        Err(Refusal::UnknownMachine(machine("nas")))
    );
    assert_eq!(factory.runs().count(), 0);
    apply(&mut factory, ask("好".to_owned(), "mac")).unwrap();
    assert_eq!(apply(&mut factory, ask("好".to_owned(), "mac")), Err(Refusal::RepeatedRun(run(1))));
    let long = Outcome::Failed { session: None, reason: "x".repeat(ANSWER_LIMIT + 1) };
    let finished = Event::Finished { run: run(1), machine: machine("mac"), outcome: long };
    assert_eq!(apply(&mut factory, finished), Err(Refusal::AnswerTooLong));
    assert_eq!(factory.run(&run(1)).unwrap().state, RunState::Waiting);
}

#[test]
fn work_is_done_only_when_everything_is_handed_in() {
    let mut factory = factory();
    let wanted = [FileKind::Image, FileKind::Model];
    apply(&mut factory, expecting(1, "mac", None, &wanted)).unwrap();
    let missing = |kinds: &[FileKind]| Err(Refusal::MissingFiles(kinds.to_vec()));
    assert_eq!(apply(&mut factory, answered(1, "mac", "s1")), missing(&wanted));
    apply(&mut factory, offered(1, "mac", vec![file("a.png", 1), file("b.glb", 1)])).unwrap();
    assert_eq!(apply(&mut factory, answered(1, "mac", "s1")), missing(&wanted));
    apply(&mut factory, stored(1, "mac", &[1])).unwrap();
    assert_eq!(apply(&mut factory, answered(1, "mac", "s1")), missing(&[FileKind::Model]));
    apply(&mut factory, stored(1, "mac", &[2])).unwrap();
    assert_eq!(apply(&mut factory, answered(1, "mac", "s1")).unwrap().0, Receipt::Applied);
}

#[test]
fn giving_up_is_allowed_without_files() {
    let mut factory = factory();
    apply(&mut factory, expecting(1, "mac", None, &[FileKind::Image])).unwrap();
    let outcome = Outcome::Failed { session: None, reason: "做不了".to_owned() };
    let failed = Event::Finished { run: run(1), machine: machine("mac"), outcome };
    assert_eq!(apply(&mut factory, failed).unwrap().0, Receipt::Applied);
}

#[test]
fn the_same_file_is_kept_once_and_a_changed_one_is_a_new_version() {
    let mut factory = factory();
    apply(&mut factory, expecting(1, "mac", None, &[FileKind::Image])).unwrap();
    for _ in 0..3 {
        apply(&mut factory, offered(1, "mac", vec![file("a.png", 1)])).unwrap();
    }
    apply(&mut factory, stored(1, "mac", &[1])).unwrap();
    apply(&mut factory, offered(1, "mac", vec![file("a.png", 2)])).unwrap();
    let numbers = |factory: &Factory| -> Vec<(u32, bool)> {
        factory.run(&run(1)).unwrap().files.iter().map(|file| (file.number, file.stored)).collect()
    };
    assert_eq!(numbers(&factory), [(1, true), (2, false)]);
    let latest: Vec<_> = factory.run(&run(1)).unwrap().latest().map(|file| file.number).collect();
    assert_eq!(latest, [2]);
    let missing = Err(Refusal::MissingFiles(vec![FileKind::Image]));
    assert_eq!(apply(&mut factory, answered(1, "mac", "s1")), missing);
}

#[test]
fn files_are_refused_with_a_reason_and_change_nothing() {
    let mut factory = factory();
    apply(&mut factory, asked(1, "mac", None)).unwrap();
    let sized = |bytes| Offer { bytes, ..file("a.png", 1) };
    let name = file("a.png", 1).name;
    let many = (0..=FILES_PER_RUN).map(|number| file(&format!("{number}.png"), 1)).collect();
    let cases = [
        (offered(1, "win", vec![file("a.png", 1)]), Refusal::NotYours(run(1))),
        (offered(2, "mac", vec![file("a.png", 1)]), Refusal::UnknownRun(run(2))),
        (offered(1, "mac", vec![sized(0)]), Refusal::BadSize(name.clone())),
        (offered(1, "mac", vec![sized(FILE_LIMIT_BYTES + 1)]), Refusal::BadSize(name.clone())),
        (offered(1, "mac", vec![file("a.png", 1), file("a.png", 2)]), Refusal::RepeatedFile(name)),
        (offered(1, "mac", many), Refusal::TooManyFiles),
        (stored(1, "mac", &[1]), Refusal::UnknownFile(1)),
    ];
    for (event, refusal) in cases {
        assert_eq!(apply(&mut factory, event), Err(refusal));
    }
    assert_eq!(factory.run(&run(1)).unwrap().files, []);
    apply(&mut factory, answered(1, "mac", "s1")).unwrap();
    let late = apply(&mut factory, offered(1, "mac", vec![file("a.png", 1)]));
    assert_eq!(late, Err(Refusal::AlreadyFinished(run(1))));
}

fn any_event() -> impl Strategy<Value = Event> {
    let name = prop_oneof![Just("mac"), Just("win")];
    prop_oneof![
        name.clone().prop_map(|on| Event::Connected { machine: machine(on), version: None }),
        name.clone().prop_map(|on| Event::Disconnected { machine: machine(on) }),
        (0..12_usize, name.clone(), proptest::option::of(0..12_usize))
            .prop_map(|(number, on, continues)| asked(number, on, continues)),
        (0..12_usize, name.clone()).prop_map(|(number, on)| expecting(
            number,
            on,
            None,
            &[FileKind::Image, FileKind::Video]
        )),
        (0..12_usize, name.clone(), prop_oneof![Just("a.png"), Just("b.mp4")], 0..3_u8)
            .prop_map(|(number, on, name, version)| offered(number, on, vec![file(name, version)])),
        (0..12_usize, name.clone(), proptest::collection::vec(1..5_u32, 1..3))
            .prop_map(|(number, on, numbers)| stored(number, on, &numbers)),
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
            let online: Vec<_> = factory.machines().filter(|(_, on)| *on).map(|(machine, _)| machine.id.clone()).collect();
            let connecting =
                if let Event::Connected { machine, version: None } = &event { Some(machine.clone()) } else { None };
            let result = apply(&mut factory, event);
            for old in &before {
                let new = factory.run(&old.id).unwrap();
                prop_assert_eq!(&new.machine, &old.machine);
                if !old.state.is_open() {
                    prop_assert_eq!(new, old);
                }
                for (kept, file) in new.files.iter().zip(&old.files) {
                    prop_assert_eq!((kept.number, &kept.offer), (file.number, &file.offer));
                    prop_assert!(kept.stored || !file.stored);
                }
                prop_assert!(new.files.len() >= old.files.len());
                if matches!(new.state, RunState::Answered { .. }) {
                    prop_assert_eq!(new.missing(), []);
                }
            }
            let Ok((_, actions)) = result else {
                prop_assert_eq!(factory.runs().cloned().collect::<Vec<_>>(), before);
                continue;
            };
            for action in &actions {
                let Action::Send { machine, work } = action else { panic!("只该派活，却要 {action:?}") };
                let owner = factory.run(&work.run).unwrap();
                prop_assert_eq!(&owner.machine, machine);
                prop_assert!(owner.state.is_open());
                prop_assert!(online.contains(machine) || connecting.as_ref() == Some(machine));
            }
            if let Some(machine) = connecting {
                let unfinished = factory
                    .runs()
                    .filter(|run| run.machine == machine && run.state.is_open())
                    .count();
                prop_assert_eq!(actions.len(), unfinished);
            }
        }
    }
}
