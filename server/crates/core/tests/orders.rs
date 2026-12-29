#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::collections::BTreeMap;

use a3_core::{
    Action, Draft, Event, Factory, FileKind, FileName, Found, MachineId, Md5, Offer, Order, OrderId,
    OrderKey, Outcome, Pull, PullState, Receipt, Refusal, RunId, SessionId, Spec, Stage, Step, Verdict,
    Write,
};
use proptest::prelude::*;

const ANSWER: &str = "做好了\n<pull>\n## 做了什么\n一盏灯\n</pull>";

fn mac() -> MachineId {
    MachineId::parse("mac-7").expect("测试里的机器名都合规")
}

fn run(number: usize) -> RunId {
    RunId::parse(&format!("run-{number:012}")).expect("测试里的执行编号都合规")
}

fn key(number: usize) -> OrderKey {
    OrderKey::parse(&format!("order-{number:012}")).expect("测试里的下单编号都合规")
}

fn spec(title: &str, expects: &[FileKind]) -> Spec {
    let text = |text: &str| text.to_owned();
    let expects = expects.iter().copied().collect();
    let (want, skip, done) = (text("一盏灯"), text("开关"), text("会亮"));
    Spec::parse(Draft { title: text(title), want, skip, done, expects }).expect("测试里的订单都写全了")
}

fn finished(number: usize, answer: &str) -> Event {
    let session = SessionId::parse("s-1").expect("测试里的会话编号都合规");
    let outcome = Outcome::Answered { session, answer: answer.to_owned() };
    Event::Finished { run: run(number), machine: mac(), outcome, at_ms: 5 }
}

fn given_up(number: usize) -> Event {
    let outcome = Outcome::Failed { session: None, reason: "做不了".to_owned() };
    Event::Finished { run: run(number), machine: mac(), outcome, at_ms: 5 }
}

struct Shop {
    factory: Factory,
}

impl Shop {
    fn new() -> Self {
        Self { factory: Factory::new([mac()]) }
    }

    fn online() -> Self {
        let mut shop = Self::new();
        shop.does(Event::Connected { machine: mac() });
        shop
    }

    fn does(&mut self, event: Event) -> Vec<Action> {
        let (receipt, actions) = self.factory.apply(event).expect("这件事应该被接受");
        assert_eq!(receipt, Receipt::Applied);
        actions
    }

    fn ignores(&mut self, event: Event) {
        let before = self.order().clone();
        assert_eq!(self.factory.apply(event), Ok((Receipt::AlreadyDone, Vec::new())));
        assert_eq!(*self.order(), before);
    }

    fn order(&self) -> &Order {
        self.factory.order(OrderId(12)).expect("应该有这张订单")
    }

    fn opened(expects: &[FileKind]) -> Self {
        let mut shop = Self::online();
        shop.does(Event::Placed { key: key(1), spec: spec("灯", expects) });
        shop.does(Event::Opened { key: key(1), order: OrderId(12) });
        shop
    }

    fn working(expects: &[FileKind]) -> Self {
        let mut shop = Self::opened(expects);
        shop.does(pull_opened());
        shop.does(started(1));
        shop
    }
}

fn pull_opened() -> Event {
    Event::PullOpened { order: OrderId(12), pull: 13, template: "## 做了什么".to_owned() }
}

fn started(number: usize) -> Event {
    Event::Started { order: OrderId(12), run: run(number), at_ms: 4 }
}

fn recorded(number: usize) -> Event {
    Event::Recorded { order: OrderId(12), run: run(number) }
}

#[test]
fn an_order_walks_from_the_issue_to_a_ready_pull_request() {
    let mut shop = Shop::online();
    let lamp = spec("灯", &[]);
    let actions = shop.does(Event::Placed { key: key(1), spec: lamp.clone() });
    assert_eq!(actions, [Action::Write(Write::Issue { key: key(1), spec: lamp })]);
    let actions = shop.does(Event::Opened { key: key(1), order: OrderId(12) });
    assert_eq!(actions, [Action::Write(Write::Pull { order: OrderId(12), title: "灯".to_owned() })]);
    assert_eq!(shop.does(pull_opened()), [Action::Start { order: OrderId(12) }]);
    let actions = shop.does(started(1));
    let [Action::Send { machine, work }] = actions.as_slice() else { panic!("应该派给机器") };
    assert_eq!((machine, &work.run), (&mac(), &run(1)));
    assert!(work.text.contains("会亮") && work.text.contains("## 做了什么"));

    let actions = shop.does(finished(1, ANSWER));
    let [Action::Write(Write::Step { order, pull, step, description })] = actions.as_slice() else {
        panic!("应该先记结果")
    };
    assert_eq!((*order, *pull, step.verdict), (OrderId(12), 13, Verdict::Passed));
    assert_eq!(description.as_deref(), Some("## 做了什么\n一盏灯"));
    assert_eq!(shop.order().stage, Stage::Recording { run: run(1) });
    let actions = shop.does(recorded(1));
    assert_eq!(actions, [Action::Write(Write::Ready { order: OrderId(12), pull: 13 })]);
    assert_eq!(shop.does(Event::Readied { order: OrderId(12) }), []);
    assert_eq!(shop.order().stage, Stage::Ready);
}

#[test]
fn placing_the_same_order_twice_counts_once() {
    let mut shop = Shop::online();
    let placed = |title| Event::Placed { key: key(1), spec: spec(title, &[]) };
    shop.does(placed("灯"));
    for _ in 0..2 {
        assert_eq!(shop.factory.apply(placed("灯")), Ok((Receipt::AlreadyDone, Vec::new())));
        assert_eq!(shop.factory.apply(placed("椅子")), Err(Refusal::RepeatedOrder(key(1))));
        shop.factory.apply(Event::Opened { key: key(1), order: OrderId(12) }).unwrap();
    }
    assert_eq!(shop.factory.orders().count(), 1);
}

#[test]
fn news_that_arrives_twice_or_late_changes_nothing() {
    let mut shop = Shop::working(&[]);
    shop.ignores(pull_opened());
    shop.ignores(started(2));
    shop.ignores(recorded(1));
    shop.does(finished(1, ANSWER));
    shop.ignores(finished(1, ANSWER));
    shop.ignores(recorded(2));
    shop.ignores(Event::Readied { order: OrderId(12) });
    shop.does(recorded(1));
    shop.ignores(recorded(1));
    shop.does(Event::Readied { order: OrderId(12) });
    shop.ignores(Event::Readied { order: OrderId(12) });
    assert_eq!(
        shop.factory.apply(Event::Readied { order: OrderId(9) }),
        Err(Refusal::UnknownOrder(OrderId(9)))
    );
}

#[test]
fn an_order_waits_until_a_machine_is_there() {
    let mut shop = Shop::opened(&[]);
    shop.does(Event::Disconnected { machine: mac() });
    assert_eq!(shop.does(pull_opened()), [Action::Start { order: OrderId(12) }]);
    assert_eq!(shop.does(started(1)), []);
    assert!(matches!(shop.order().stage, Stage::Queued { .. }));
    let actions = shop.does(Event::Connected { machine: mac() });
    assert_eq!(actions, [Action::Start { order: OrderId(12) }]);
    assert_eq!(shop.does(started(2)).len(), 1);
    assert_eq!(shop.order().stage, Stage::Working { run: run(2) });
}

#[test]
fn a_result_needs_its_files_and_a_description() {
    let mut shop = Shop::working(&[FileKind::Image]);
    let missing = Refusal::MissingFiles(vec![FileKind::Image]);
    assert_eq!(shop.factory.apply(finished(1, ANSWER)), Err(missing));
    let md5 = Md5::parse(&"0".repeat(32)).unwrap();
    let offers = vec![Offer { name: FileName::parse("灯.png").unwrap(), bytes: 1, md5 }];
    shop.does(Event::Offered { run: run(1), machine: mac(), offers });
    shop.does(Event::Stored { run: run(1), machine: mac(), numbers: vec![1] });
    assert_eq!(shop.factory.apply(finished(1, "做好了")), Err(Refusal::NoDescription));
    assert_eq!(shop.order().stage, Stage::Working { run: run(1) });
    shop.does(finished(1, ANSWER));
    let files: Vec<_> = shop.order().steps.iter().flat_map(|step| &step.files).collect();
    assert_eq!(files.len(), 1);
    assert!(shop.factory.file(&run(1), 1).is_some() && shop.factory.file(&run(1), 2).is_none());
}

#[test]
fn a_failed_step_is_recorded_and_the_order_stops() {
    let mut shop = Shop::working(&[FileKind::Image]);
    let actions = shop.does(given_up(1));
    assert!(matches!(actions.as_slice(), [Action::Write(Write::Step { description: None, .. })]));
    assert_eq!(shop.does(recorded(1)), []);
    assert!(matches!(shop.order().stage, Stage::Stopped { .. }));
}

#[test]
fn an_order_that_cannot_be_written_stops_with_the_reason() {
    let mut shop = Shop::opened(&[]);
    let write = Write::Pull { order: OrderId(12), title: "灯".to_owned() };
    shop.does(Event::WriteFailed { write: write.clone(), reason: "没有权限".to_owned() });
    assert_eq!(shop.order().stage, Stage::Stopped { reason: "没有权限".to_owned() });
    shop.ignores(Event::WriteFailed { write, reason: "晚到的".to_owned() });

    let mut shop = Shop::online();
    let placed = Event::Placed { key: key(1), spec: spec("灯", &[]) };
    let actions = shop.does(placed.clone());
    let [Action::Write(write)] = actions.as_slice() else { panic!("应该去建 Issue") };
    shop.does(Event::WriteFailed { write: write.clone(), reason: "没有权限".to_owned() });
    assert_eq!(shop.does(placed), actions);
}

fn found(closed: bool, pull: Option<PullState>, verdicts: &[Verdict]) -> Found {
    let steps = (1..).zip(verdicts).map(|(number, verdict)| Step {
        id: a3_core::StepId::parse("work").unwrap(),
        run: run(number),
        verdict: *verdict,
        files: Vec::new(),
        at_ms: 5,
    });
    Found {
        id: OrderId(12),
        key: key(1),
        spec: spec("灯", &[]),
        closed,
        pull: pull.map(|state| Pull { number: 13, state }),
        steps: steps.collect(),
    }
}

#[test]
fn what_is_on_github_decides_where_to_go_on() {
    use PullState::{Closed, Draft, Merged, Ready};
    use Verdict::{Failed, Passed};
    let opening = (Stage::Opening, 1);
    let recording = (Stage::Recording { run: run(1) }, 1);
    let cases = [
        (found(false, None, &[]), opening.clone()),
        (found(false, Some(Draft), &[]), opening.clone()),
        (found(false, Some(Ready), &[]), opening.clone()),
        (found(false, None, &[Passed]), opening),
        (found(false, Some(Draft), &[Passed]), recording.clone()),
        (found(false, Some(Draft), &[Failed]), recording.clone()),
        (found(false, Some(Ready), &[Failed]), recording),
        (found(false, Some(Ready), &[Passed]), (Stage::Ready, 0)),
        (found(true, Some(Merged), &[Passed]), (Stage::Merged, 0)),
        (found(false, Some(Merged), &[Passed]), (Stage::Merged, 0)),
        (found(true, Some(Draft), &[]), (Stage::Cancelled, 0)),
        (found(false, Some(Closed), &[Passed]), (Stage::Cancelled, 0)),
        (found(true, None, &[]), (Stage::Cancelled, 0)),
    ];
    for (found, (stage, writes)) in cases {
        let mut shop = Shop::online();
        let actions = shop.does(Event::Found { orders: vec![found.clone()] });
        assert_eq!((&shop.order().stage, actions.len()), (&stage, writes), "{found:?}");
        assert_eq!(shop.does(Event::Found { orders: vec![found.clone()] }).len(), 0, "{found:?}");
    }
}

#[test]
fn a_step_that_was_recorded_is_not_done_again_when_the_pull_request_is_lost() {
    let mut shop = Shop::online();
    shop.does(Event::Found { orders: vec![found(false, None, &[Verdict::Passed])] });
    let actions = shop.does(pull_opened());
    assert!(matches!(actions.as_slice(), [Action::Write(Write::Step { description: None, .. })]));
}

#[test]
fn closing_or_merging_on_github_counts_and_reopening_goes_on() {
    let mut shop = Shop::working(&[]);
    shop.does(Event::Found { orders: vec![found(true, Some(PullState::Draft), &[])] });
    assert_eq!(shop.order().stage, Stage::Cancelled);
    assert_eq!(shop.does(finished(1, ANSWER)), []);
    assert_eq!(shop.order().stage, Stage::Cancelled);
    let actions = shop.does(Event::Found { orders: vec![found(false, Some(PullState::Draft), &[])] });
    assert!(matches!(actions.as_slice(), [Action::Write(Write::Pull { .. })]));
    shop.does(pull_opened());
    shop.does(started(3));
    shop.does(Event::Found { orders: vec![found(true, Some(PullState::Merged), &[])] });
    assert_eq!(shop.order().stage, Stage::Merged);
}

#[test]
fn a_late_result_from_before_the_order_was_reopened_does_not_count() {
    let mut shop = Shop::working(&[]);
    shop.does(Event::Found { orders: vec![found(true, Some(PullState::Draft), &[])] });
    shop.does(Event::Found { orders: vec![found(false, Some(PullState::Draft), &[])] });
    shop.does(pull_opened());
    shop.does(started(2));
    assert_eq!(shop.does(finished(1, ANSWER)), []);
    assert_eq!(shop.order().stage, Stage::Working { run: run(2) });
    assert_eq!(shop.does(finished(2, ANSWER)).len(), 1);
}

#[derive(Debug, Clone, Copy)]
enum Turn {
    Write,
    Crash,
    CrashAfterWriting,
    Work { fails: bool },
    Leave,
    Look,
}

#[derive(Default)]
struct Repo {
    orders: BTreeMap<u64, Found>,
    logged: Vec<RunId>,
}

impl Repo {
    fn write(&mut self, write: &Write) -> Event {
        match write.clone() {
            Write::Issue { key, spec } => {
                let known = self.orders.iter().find(|(_, found)| found.key == key).map(|(number, _)| *number);
                let number = known.unwrap_or_else(|| {
                    let number = u64::try_from(self.orders.len()).unwrap() * 2 + 1;
                    let id = OrderId(number);
                    let (key, steps) = (key.clone(), Vec::new());
                    self.orders.insert(number, Found { id, key, spec, closed: false, pull: None, steps });
                    number
                });
                Event::Opened { key, order: OrderId(number) }
            }
            Write::Pull { order, .. } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                let number = order.0 + 1;
                let pull = found.pull.get_or_insert(Pull { number, state: PullState::Draft });
                Event::PullOpened { order, pull: pull.number, template: String::new() }
            }
            Write::Step { order, pull, step, .. } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                assert_eq!(found.pull.map(|pull| pull.number), Some(pull));
                if !found.steps.contains(&step) {
                    assert!(found.steps.is_empty(), "记过结果的一步不该再做一遍");
                    found.steps.push(step.clone());
                    self.logged.push(step.run.clone());
                }
                Event::Recorded { order, run: step.run }
            }
            Write::Ready { order, .. } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                assert_eq!(found.steps.last().map(|step| step.verdict), Some(Verdict::Passed));
                found.pull.as_mut().unwrap().state = PullState::Ready;
                Event::Readied { order }
            }
        }
    }
}

struct Trial {
    shop: Shop,
    repo: Repo,
    waiting: Vec<Write>,
    runs: Vec<RunId>,
    count: usize,
}

impl Trial {
    fn hear(&mut self, event: Event) {
        let Ok((_, actions)) = self.shop.factory.apply(event) else { return };
        for action in actions {
            match action {
                Action::Write(write) => self.waiting.push(write),
                Action::Send { work, .. } => self.runs.push(work.run),
                Action::Start { order } => {
                    self.count += 1;
                    self.hear(Event::Started { order, run: run(self.count), at_ms: 4 });
                }
            }
        }
        for order in self.shop.factory.orders() {
            let about = |write: &&Write| match write {
                Write::Issue { .. } => false,
                Write::Pull { order: on, .. }
                | Write::Step { order: on, .. }
                | Write::Ready { order: on, .. } => *on == order.id,
            };
            assert!(self.waiting.iter().filter(about).count() <= 1, "一张订单同时只该有一件要写的");
        }
    }

    fn restart(&mut self) {
        self.shop = Shop::new();
        self.waiting.clear();
        self.runs.clear();
        self.look();
        self.hear(Event::Connected { machine: mac() });
    }

    fn look(&mut self) {
        let orders = self.repo.orders.values().cloned().collect();
        self.hear(Event::Found { orders });
    }

    fn turn(&mut self, turn: Turn) {
        match turn {
            Turn::Write => {
                if !self.waiting.is_empty() {
                    let write = self.waiting.remove(0);
                    let event = self.repo.write(&write);
                    self.hear(event);
                }
            }
            Turn::Crash => self.restart(),
            Turn::CrashAfterWriting => {
                if let Some(write) = self.waiting.first() {
                    self.repo.write(write);
                }
                self.restart();
            }
            Turn::Work { fails } => {
                if !self.runs.is_empty() {
                    let run = self.runs.remove(0);
                    let session = SessionId::parse("s-1").unwrap();
                    let outcome = if fails {
                        Outcome::Failed { session: None, reason: "做不了".to_owned() }
                    } else {
                        Outcome::Answered { session, answer: ANSWER.to_owned() }
                    };
                    self.hear(Event::Finished { run, machine: mac(), outcome, at_ms: 5 });
                }
            }
            Turn::Leave => {
                self.hear(Event::Disconnected { machine: mac() });
                self.runs.clear();
                self.hear(Event::Connected { machine: mac() });
            }
            Turn::Look => self.look(),
        }
    }
}

fn any_turn() -> impl Strategy<Value = Turn> {
    prop_oneof![
        6 => Just(Turn::Write),
        1 => Just(Turn::Crash),
        2 => Just(Turn::CrashAfterWriting),
        3 => Just(Turn::Work { fails: false }),
        1 => Just(Turn::Work { fails: true }),
        1 => Just(Turn::Leave),
        1 => Just(Turn::Look),
    ]
}

proptest! {
    #[test]
    fn nothing_is_lost_or_done_twice_wherever_the_server_stops(
        turns in proptest::collection::vec(any_turn(), 0..60),
        orders in 1..4_usize,
    ) {
        let (repo, waiting, runs) = (Repo::default(), Vec::new(), Vec::new());
        let mut trial = Trial { shop: Shop::online(), repo, waiting, runs, count: 0 };
        let place = |trial: &mut Trial| {
            for number in 0..orders {
                trial.hear(Event::Placed { key: key(number), spec: spec(&format!("订单 {number}"), &[]) });
            }
        };
        place(&mut trial);
        for turn in turns {
            trial.turn(turn);
        }
        place(&mut trial);
        for _ in 0..orders * 20 {
            trial.turn(Turn::Write);
            trial.turn(Turn::Work { fails: false });
        }
        prop_assert_eq!(trial.repo.orders.len(), orders);
        prop_assert_eq!(trial.repo.logged.len(), orders);
        for (number, found) in &trial.repo.orders {
            prop_assert_eq!(found.steps.len(), 1);
            let order = trial.shop.factory.order(OrderId(*number)).unwrap().clone();
            let passed = found.steps.first().map(|step| step.verdict) == Some(Verdict::Passed);
            prop_assert_eq!(passed, found.pull.map(|pull| pull.state) == Some(PullState::Ready));
            prop_assert_eq!(passed, order.stage == Stage::Ready);
        }
        let before: Vec<_> = trial.shop.factory.orders().cloned().collect();
        trial.restart();
        for _ in 0..orders * 2 {
            trial.turn(Turn::Write);
        }
        prop_assert_eq!(trial.shop.factory.orders().cloned().collect::<Vec<_>>(), before);
    }
}
