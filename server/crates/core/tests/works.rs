#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::collections::{BTreeMap, VecDeque};

use a3_core::{
    Action, Ask, Check, Checked, Config, Delivery, Draft, Event, Factory, FitState, Given, Kept, MachineId,
    Move, Order, OrderId, OrderKey, Outcome, Person, PipelineId, Project, Receipt, Refusal, RepoId, RunId,
    SessionId, Site, Spec, Stage, Tuning, Verdict, Wait, Works, Write,
};
use proptest::prelude::*;

const PIPELINES: &str =
    r#"{"pipelines":{"one":{"steps":[{"id":"do"}]},"two":{"steps":[{"id":"do"},{"id":"check"}]}}}"#;

fn mac() -> MachineId {
    MachineId::parse("mac-7").unwrap()
}

fn win() -> MachineId {
    MachineId::parse("win-1").unwrap()
}

fn game() -> RepoId {
    RepoId::parse("someone/game").unwrap()
}

fn tool() -> RepoId {
    RepoId::parse("someone/tool").unwrap()
}

fn key(number: usize) -> OrderKey {
    OrderKey::parse(&format!("order-{number:012}")).unwrap()
}

fn run(number: usize) -> RunId {
    RunId::parse(&format!("run-{number:012}")).unwrap()
}

fn all(machines: &[MachineId]) -> Given {
    machines.iter().map(|machine| (machine.clone(), None)).collect()
}

fn configured() -> Event {
    let config = Config::parse(PIPELINES, &BTreeMap::new()).unwrap();
    Event::Configured { config: Ok(config), commit: None }
}

fn preparing(skill: &str) -> Event {
    let text = PIPELINES.replacen('{', r#"{"prepare":"tools","#, 1);
    let skills = BTreeMap::from([("tools".to_owned(), skill.to_owned())]);
    Event::Configured { config: Ok(Config::parse(&text, &skills).unwrap()), commit: None }
}

fn placed(number: usize, pipeline: &str) -> Event {
    let text = |text: &str| text.to_owned();
    let draft = Draft { title: text("灯"), want: text("亮"), skip: text("无"), done: text("会亮") };
    let (by, pipeline) = (Person::parse("someone").unwrap(), PipelineId::parse(pipeline).unwrap());
    Event::Placed { key: key(number), spec: Spec::parse(draft).unwrap(), by, pipeline: Some(pipeline) }
}

struct Yard {
    works: Works,
    runs: usize,
    keys: usize,
    started: Vec<(RepoId, u64, MachineId)>,
    dropped: Vec<RunId>,
    now_ms: u64,
}

impl Yard {
    fn new(slots: usize) -> Self {
        let mut works = Works::new([mac(), win()]);
        for repo in [game(), tool()] {
            works
                .open(
                    Site {
                        repo,
                        given: all(&[mac()]),
                        fits: BTreeMap::new(),
                        sessions: Box::default(),
                        review: a3_core::ReviewPolicy::default(),
                    },
                    Kept::default(),
                    0,
                )
                .unwrap();
        }
        let mut site = Self { works, runs: 0, keys: 0, started: vec![], dropped: vec![], now_ms: 1 };
        let tuning = Tuning { slots: Some(slots), ..Tuning::default() };
        site.does(None, Event::Tuned { machine: mac(), tuning });
        for repo in [game(), tool()] {
            site.does(Some(&repo), configured());
        }
        site.arrives(&mac());
        site
    }

    fn arrives(&mut self, machine: &MachineId) {
        self.does(None, Event::Connected { machine: machine.clone(), version: None });
        let theirs: Vec<_> = self.works.given_to(machine).cloned().collect();
        for repo in theirs {
            self.does(Some(&repo), Event::Prepared { machine: machine.clone(), project: Project::Ready });
        }
    }

    fn tries(&mut self, repo: Option<&RepoId>, event: Event) -> Result<Receipt, Refusal> {
        let (receipt, moves) = self.works.apply(repo, event, self.now_ms)?;
        self.carry_out(moves);
        Ok(receipt)
    }

    fn carry_out(&mut self, moves: Vec<Move>) {
        let mut waiting = VecDeque::from(moves);
        while let Some(Move { repo, action }) = waiting.pop_front() {
            match action {
                Action::Start { order } => {
                    self.runs += 1;
                    let started = Event::Started { order, run: run(self.runs) };
                    waiting.extend(self.works.apply(repo.as_ref(), started, 1).unwrap().1);
                }
                Action::Send { machine, work } => {
                    let order = self.works.run(&work.run).unwrap().order;
                    if let (Some(repo), Some(OrderId(number))) = (repo, order) {
                        self.started.push((repo, number, machine.clone()));
                    }
                    let session = SessionId::parse(&format!("s-{}", work.run)).unwrap();
                    let session = work.session.unwrap_or(session);
                    let attached = Event::Attached { run: work.run, machine, session };
                    waiting.extend(self.works.apply(None, attached, 1).unwrap().1);
                }
                Action::Write(Write::Attempt { order, attempt, .. }) => {
                    let recorded = Event::Recorded { order, run: attempt.run };
                    waiting.extend(self.works.apply(repo.as_ref(), recorded, 1).unwrap().1);
                }
                Action::Prepare { machine } => {
                    self.runs += 1;
                    let run = run(self.runs);
                    let preparing = Event::Preparing { machine, run };
                    waiting.extend(self.works.apply(repo.as_ref(), preparing, self.now_ms).unwrap().1);
                }
                Action::Drop { run, .. } => self.dropped.push(run),
                Action::Write(_)
                | Action::Reply { .. }
                | Action::Nudge { .. }
                | Action::Tidy { .. }
                | Action::Renew { .. } => {}
            }
        }
    }

    fn does(&mut self, repo: Option<&RepoId>, event: Event) {
        self.tries(repo, event).unwrap();
    }

    fn orders(&mut self, repo: &RepoId, number: u64, pipeline: &str) {
        self.keys += 1;
        let key = key(self.keys);
        self.does(Some(repo), placed(self.keys, pipeline));
        self.does(Some(repo), Event::Opened { key, order: OrderId(number) });
        let pull = Event::PullOpened { order: OrderId(number), pull: number + 1, template: String::new() };
        self.does(Some(repo), pull);
    }

    fn order(&self, repo: &RepoId, number: u64) -> &Order {
        self.works.at(repo).unwrap().order(OrderId(number)).unwrap()
    }

    fn finishes(&mut self, repo: &RepoId, number: u64) {
        let Stage::Working { run, .. } = &self.order(repo, number).stage else {
            panic!("{number} 没在做")
        };
        let found = self.works.run(run).unwrap();
        let delivery = Delivery {
            session: found.session.clone().unwrap(),
            verdict: Verdict::Passed,
            note: "好了".to_owned(),
            checks: vec![],
            title: None,
            description: Some(format!("Closes #{number}")),
            used: None,
        };
        let (run, machine) = (run.clone(), found.machine.clone());
        self.does(None, Event::Finished { run, machine, outcome: Outcome::Delivered(delivery) });
    }

    fn checking(&self, repo: &RepoId, machine: &MachineId) -> Option<RunId> {
        match &self.works.at(repo).unwrap().fit(machine)?.state {
            FitState::Checking { run, .. } => Some(run.clone()),
            FitState::Fit { .. } | FitState::Lacking { .. } => None,
        }
    }

    fn checked(&mut self, repo: &RepoId, machine: &MachineId, verdict: Verdict, note: &str) {
        let run = self.checking(repo, machine).unwrap();
        let session = self.works.run(&run).unwrap().session.clone().unwrap();
        let checks =
            vec![Check { what: "编译器".to_owned(), verdict: Checked::Passed, note: "23".to_owned() }];
        let note = note.to_owned();
        let delivery =
            Delivery { session, verdict, note, checks, title: None, description: None, used: None };
        let (machine, outcome) = (machine.clone(), Outcome::Delivered(delivery));
        self.does(None, Event::Finished { run, machine, outcome });
    }

    fn is_working(&self, repo: &RepoId, number: u64) -> bool {
        matches!(self.order(repo, number).stage, Stage::Working { .. })
    }

    fn wait(&self, repo: &RepoId, number: u64) -> Option<Wait> {
        self.works.at(repo).unwrap().wait(self.order(repo, number))
    }

    fn load(&self, machine: &MachineId) -> usize {
        self.works.doing(machine).len()
    }
}

#[test]
fn the_same_number_in_two_projects_is_two_orders() {
    let mut site = Yard::new(3);
    site.orders(&game(), 12, "two");
    site.orders(&tool(), 12, "one");
    site.finishes(&tool(), 12);
    assert!(site.is_working(&game(), 12) && !site.is_working(&tool(), 12));
    assert!(site.order(&game(), 12).attempts.is_empty());
    assert_eq!(site.order(&tool(), 12).attempts.len(), 1);
    let run = site.order(&tool(), 12).attempts[0].run.clone();
    assert_eq!(site.works.home_of(&run), Some(&tool()));
}

#[test]
fn a_machine_never_does_more_than_its_share_across_projects() {
    let mut site = Yard::new(2);
    site.orders(&game(), 1, "one");
    site.orders(&game(), 2, "one");
    site.orders(&tool(), 1, "one");
    assert_eq!((site.load(&mac()), site.wait(&tool(), 1)), (2, Some(Wait::Busy)));
    site.finishes(&game(), 1);
    assert!(site.is_working(&tool(), 1), "空出来的位子，另一个项目马上接上");
    assert_eq!(site.load(&mac()), 2);
}

#[test]
fn a_busy_project_does_not_keep_the_others_waiting() {
    let mut site = Yard::new(2);
    for number in 1..=4 {
        site.orders(&game(), number, "one");
    }
    site.orders(&tool(), 9, "one");
    site.finishes(&game(), 1);
    assert!(site.is_working(&tool(), 9), "手上少的项目先上");
    assert!(site.is_working(&game(), 2) && !site.is_working(&game(), 3));
}

#[test]
fn only_machines_given_to_a_project_work_for_it() {
    let mut site = Yard::new(1);
    site.arrives(&win());
    site.orders(&game(), 1, "one");
    site.orders(&game(), 2, "one");
    assert_eq!(site.load(&win()), 0);
    let moves = site.works.give(&game(), all(&[mac(), win()]), 1).unwrap();
    site.carry_out(moves);
    assert_eq!(site.wait(&game(), 2), Some(Wait::Busy), "刚给它，代码还没拉好");
    site.does(Some(&game()), Event::Prepared { machine: win(), project: Project::Ready });
    assert!(site.is_working(&game(), 2));
    let refused = site.works.give(&game(), all(&[mac()]), 1);
    assert_eq!(refused, Err(Refusal::StillWorking(win(), 1)));
    site.finishes(&game(), 2);
    site.works.give(&game(), all(&[mac()]), 1).unwrap();
    assert_eq!(site.works.given_to(&win()).count(), 0);
    assert_eq!(site.works.given_to(&mac()).count(), 2);
    site.works.give(&game(), all(&[mac(), win()]), 1).unwrap();
    site.does(Some(&game()), Event::Prepared { machine: win(), project: Project::Ready });
    site.orders(&game(), 3, "one");
    site.finishes(&game(), 1);
    assert_eq!((site.load(&mac()), site.load(&win())), (0, 1));
    let refused = site.works.give(&game(), Given::new(), 1);
    assert!(matches!(refused, Err(Refusal::StillWorking(..))));
    assert_eq!(site.works.site(&game()).unwrap().given, all(&[mac(), win()]), "有一台收不回，就都不动");
    assert_eq!(site.works.at(&game()).unwrap().machines().count(), 2);
    let nobody = MachineId::parse("no-1").unwrap();
    assert_eq!(
        site.works.give(&game(), all(std::slice::from_ref(&nobody)), 1),
        Err(Refusal::UnknownMachine(nobody))
    );
}

#[test]
fn each_project_says_which_pipelines_a_machine_takes() {
    let mut site = Yard::new(5);
    let only = Some([PipelineId::parse("two").unwrap()].into());
    site.works.give(&game(), [(mac(), only)].into(), 1).unwrap();
    site.orders(&game(), 1, "one");
    site.orders(&tool(), 1, "one");
    assert_eq!((site.wait(&game(), 1), site.is_working(&tool(), 1)), (Some(Wait::NotTaken), true));
    site.does(None, Event::Tuned { machine: mac(), tuning: Tuning { slots: Some(4), ..Tuning::default() } });
    assert_eq!(site.wait(&game(), 1), Some(Wait::NotTaken), "改同时做几张，不会冲掉这个项目的选择");
}

#[test]
fn a_machine_leaves_only_when_no_project_needs_it() {
    let mut site = Yard::new(3);
    site.orders(&tool(), 1, "one");
    let left = Event::Left { machine: mac() };
    assert_eq!(site.tries(None, left.clone()), Err(Refusal::StillWorking(mac(), 1)));
    site.finishes(&tool(), 1);
    site.does(None, left);
    assert!(site.works.machine(&mac()).is_none());
    let resited = site.works.take_resited();
    assert!(resited.iter().all(|(_, kept)| kept.as_ref().is_some_and(|kept| kept.given.is_empty())));
    site.orders(&game(), 5, "one");
    assert_eq!(site.wait(&game(), 5), Some(Wait::NoMachine));
}

#[test]
fn a_project_joins_once_and_leaves_when_nothing_is_open() {
    let mut site = Yard::new(3);
    let again = Site {
        repo: RepoId::parse("Someone/Game").unwrap(),
        given: Given::new(),
        fits: BTreeMap::new(),
        sessions: Box::default(),
        review: a3_core::ReviewPolicy::default(),
    };
    assert_eq!(site.works.open(again, Kept::default(), 1), Err(Refusal::RepeatedRepo(game())));
    site.orders(&game(), 1, "one");
    assert_eq!(site.works.shut(&game()), Err(Refusal::StillOpen(game(), 1)));
    site.finishes(&game(), 1);
    assert_eq!(site.works.shut(&game()), Err(Refusal::StillOpen(game(), 1)), "PR 还没转正");
    site.does(Some(&game()), Event::Readied { order: OrderId(1) });
    assert_eq!(
        site.works.shut(&RepoId::parse("a/b").unwrap()).unwrap_err().to_string(),
        "工厂里没有这个项目：a/b"
    );
    site.works.shut(&game()).unwrap();
    assert_eq!(site.works.repos().collect::<Vec<_>>(), [&tool()]);
    assert_eq!(site.tries(Some(&game()), configured()), Err(Refusal::UnknownRepo(game())));
    assert_eq!(site.tries(None, configured()), Err(Refusal::WhichRepo));
}

#[test]
fn a_project_added_while_a_machine_is_connected_can_use_it() {
    let mut works = Works::new([mac()]);
    works.apply(None, Event::Connected { machine: mac(), version: None }, 1).unwrap();
    works
        .open(
            Site {
                repo: game(),
                given: all(&[mac(), win()]),
                fits: BTreeMap::new(),
                sessions: Box::default(),
                review: a3_core::ReviewPolicy::default(),
            },
            Kept::default(),
            1,
        )
        .unwrap();
    assert_eq!(works.site(&game()).unwrap().given, all(&[mac()]), "已经移除的机器不算");
    let mut site = Yard { works, runs: 0, keys: 0, started: vec![], dropped: vec![], now_ms: 1 };
    site.does(Some(&game()), configured());
    site.does(Some(&game()), Event::Prepared { machine: mac(), project: Project::Ready });
    site.orders(&game(), 1, "one");
    assert!(site.is_working(&game(), 1));
}

#[test]
fn a_plain_question_belongs_to_no_project() {
    let mut site = Yard::new(1);
    site.orders(&game(), 1, "one");
    let ask = Ask { machine: mac(), text: "在吗".to_owned(), continues: None, expects: [].into() };
    site.does(None, Event::Asked { run: run(900), ask });
    assert_eq!(site.works.home_of(&run(900)), None);
    assert!(site.works.run(&run(900)).is_some());
    let session = SessionId::parse("s").unwrap();
    let unknown = Event::Attached { run: run(901), machine: mac(), session };
    assert_eq!(site.tries(None, unknown), Err(Refusal::UnknownRun(run(901))));
}

#[test]
fn everything_kept_comes_back_in_its_own_project() {
    let mut site = Yard::new(3);
    site.orders(&game(), 1, "two");
    site.orders(&tool(), 1, "one");
    let kept = |factory: &Factory| Kept {
        orders: factory.orders().cloned().collect(),
        runs: factory.runs().cloned().collect(),
        ..Kept::default()
    };
    let mut works = Works::new([]);
    works.restore(
        Kept {
            machines: site.works.machines().map(|(machine, _)| machine.clone()).collect(),
            ..Kept::default()
        },
        5,
    );
    for repo in [game(), tool()] {
        works.open(site.works.site(&repo).unwrap(), kept(site.works.at(&repo).unwrap()), 5).unwrap();
    }
    assert_eq!(works.doing(&mac()), site.works.doing(&mac()));
    let (_, moves) = works.apply(None, Event::Connected { machine: mac(), version: None }, 6).unwrap();
    let sent = moves.iter().filter(|one| matches!(one.action, Action::Send { .. })).count();
    assert_eq!(sent, 2, "重新连上，两个项目手上的活都接着做");
}

#[test]
fn a_machine_gets_no_work_until_it_has_what_the_project_needs() {
    let mut site = Yard::new(3);
    site.does(Some(&game()), preparing("要编译器"));
    site.orders(&game(), 1, "one");
    site.orders(&tool(), 1, "one");
    assert_eq!(site.wait(&game(), 1), Some(Wait::Unready));
    assert!(site.is_working(&tool(), 1), "别的项目没写要准备什么，不用等");
    let run = site.checking(&game(), &mac()).unwrap();
    let work = site.works.run(&run).unwrap();
    assert!(work.text.contains("要编译器") && work.order.is_none());
    let answered = Outcome::Answered { session: SessionId::parse("s").unwrap(), answer: "好了".to_owned() };
    let refused = site.tries(None, Event::Finished { run: run.clone(), machine: mac(), outcome: answered });
    assert_eq!(refused, Err(Refusal::NotDelivered));

    site.checked(&game(), &mac(), Verdict::Rejected, "缺编译器");
    let fit = site.works.at(&game()).unwrap().fit(&mac()).unwrap().clone();
    assert!(matches!(&fit.state, FitState::Lacking { note, .. } if note == "缺编译器"));
    assert_eq!((fit.checks.len(), site.wait(&game(), 1)), (1, Some(Wait::Unready)));
    site.does(Some(&game()), Event::Rechecked { machine: mac() });
    assert_ne!(site.checking(&game(), &mac()), Some(run), "再查一次是新的一次");
    let again = Event::Rechecked { machine: mac() };
    assert_eq!(site.tries(Some(&game()), again), Ok(Receipt::AlreadyDone));
    site.checked(&game(), &mac(), Verdict::Passed, "都齐了");
    assert!(site.is_working(&game(), 1));

    site.does(None, Event::Disconnected { machine: mac() });
    let runs = site.runs;
    site.arrives(&mac());
    assert_eq!(site.runs, runs, "查过的不用每次连上都再查");
    for number in 2..=4 {
        site.orders(&game(), number, "one");
    }
    assert_eq!(site.wait(&game(), 4), Some(Wait::Busy));
    let (_, moves) = site.works.apply(Some(&game()), preparing("还要链接器"), 1).unwrap();
    assert_eq!(site.wait(&game(), 4), Some(Wait::Unready), "要的东西变了，马上就不算准备好");
    site.carry_out(moves);
    assert!(site.checking(&game(), &mac()).is_some(), "自己重新查");
}

#[test]
fn a_check_that_never_ends_is_given_up_and_does_not_hold_the_machine() {
    let mut site = Yard::new(1);
    site.does(Some(&game()), preparing("要编译器"));
    let run = site.checking(&game(), &mac()).unwrap();
    site.orders(&tool(), 1, "one");
    assert!(site.is_working(&tool(), 1), "准备不占做活的位子");
    site.now_ms += 60 * 60 * 1000;
    site.does(None, Event::Ticked);
    assert_eq!((site.checking(&game(), &mac()), site.dropped.clone()), (None, vec![run.clone()]));
    let kept = site.works.site(&game()).unwrap();
    assert!(matches!(kept.fits.get(&mac()).unwrap().state, FitState::Lacking { .. }));
    site.does(Some(&game()), Event::Rechecked { machine: mac() });
    site.works.give(&game(), Given::new(), 1).unwrap();
    assert!(site.works.site(&game()).unwrap().fits.is_empty(), "收回机器时，正在查的不用等");
}

#[test]
fn a_machine_takes_everything_unless_someone_sets_a_limit() {
    let mut site = Yard::new(1);
    for number in 1..=120 {
        site.orders(&if number % 2 == 0 { game() } else { tool() }, number, "one");
    }
    assert_eq!((site.load(&mac()), site.wait(&game(), 120)), (1, Some(Wait::Busy)), "设了 1 张就只做 1 张");
    site.does(None, Event::Tuned { machine: mac(), tuning: Tuning::default() });
    assert_eq!((site.load(&mac()), site.wait(&game(), 120)), (120, None), "取消以后排着的马上开工");
    for slots in [Some(0), Some(1), Some(5000), None] {
        assert_eq!(Tuning { slots, ..Tuning::default() }.is_sound(), slots != Some(0));
    }
}

#[test]
fn machines_without_a_limit_share_the_work() {
    let mut site = Yard::new(1);
    site.does(None, Event::Tuned { machine: mac(), tuning: Tuning::default() });
    let moves = site.works.give(&game(), all(&[mac(), win()]), 1).unwrap();
    site.carry_out(moves);
    site.arrives(&win());
    for number in 1..=20 {
        site.orders(&game(), number, "one");
    }
    assert_eq!((site.load(&mac()), site.load(&win())), (10, 10));
}

proptest! {
    #[test]
    fn whatever_happens_no_machine_is_overloaded_or_borrowed(
        steps in prop::collection::vec((0..7usize, any::<bool>(), 0..6usize), 1..60),
        slots in 1..4usize,
    ) {
        let mut site = Yard::new(slots);
        site.arrives(&win());
        let mut number = 0;
        for (what, first, which) in steps {
            let repo = if first { game() } else { tool() };
            let machine = if which % 2 == 0 { mac() } else { win() };
            match what {
                0..=2 => { number += 1; site.orders(&repo, number, if which < 3 { "one" } else { "two" }); }
                3 => {
                    let going = (1..=number).filter(|&number| {
                        let order = site.works.at(&repo).unwrap().order(OrderId(number));
                        order.is_some_and(|order| matches!(order.stage, Stage::Working { .. }))
                    });
                    if let Some(number) = going.max() { site.finishes(&repo, number); }
                }
                4 => site.does(None, Event::Disconnected { machine }),
                5 => site.arrives(&machine),
                _ => {
                    let given = if which < 3 { all(&[mac(), win()]) } else { all(&[win()]) };
                    if let Ok(moves) = site.works.give(&repo, given, 1) { site.carry_out(moves); }
                }
            }
            for (machine, _) in site.works.machines() {
                prop_assert!(site.load(&machine.id) <= slots || machine.id == win());
            }
            for repo in [game(), tool()] {
                let given = site.works.site(&repo).unwrap().given;
                for machine in [mac(), win()] {
                    let theirs = site.works.doing(&machine).iter().any(|(known, _)| *known == repo);
                    prop_assert!(!theirs || given.contains_key(&machine));
                }
            }
        }
    }
}
