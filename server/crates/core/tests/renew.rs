#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use a3_core::{
    Action, App, Ask, Config, Delivery, Draft, Event, Kept, MachineId, Move, OrderId, OrderKey, Outcome,
    Person, PipelineId, Project, Prompt, PromptKind, Renewal, Renews, RepoId, RunId, SessionId, Site, Spec,
    Stage, Verdict, Wait, Works, Write,
};
use proptest::prelude::*;

const MINUTE: u64 = 60_000;
const OLD: &str = "0.19.0";
const NEW: &str = "0.20.0";
const PIPELINES: &str = r#"{"pipelines":{"one":{"steps":[{"id":"do"}]}}}"#;

fn machine(name: &str) -> MachineId {
    MachineId::parse(name).unwrap()
}

fn game() -> RepoId {
    RepoId::parse("someone/game").unwrap()
}

struct Yard {
    works: Works,
    now_ms: u64,
    runs: usize,
    orders: u64,
    renewing: BTreeSet<MachineId>,
    renewed: Vec<MachineId>,
    sent: Vec<MachineId>,
}

impl Yard {
    fn new(names: &[&str]) -> Self {
        let machines: Vec<_> = names.iter().map(|name| machine(name)).collect();
        let mut works = Works::new(machines.clone());
        let given = machines.iter().map(|machine| (machine.clone(), None)).collect();
        let site = Site {
            repo: game(),
            given,
            fits: BTreeMap::new(),
            sessions: Box::default(),
            review: a3_core::ReviewPolicy::default(),
        };
        works.open(site, Kept::default(), 0).unwrap();
        works.renew_to((0, 20, 0), 0);
        let (renewing, renewed, sent) = (BTreeSet::new(), vec![], vec![]);
        let mut yard = Self { works, now_ms: 1, runs: 0, orders: 0, renewing, renewed, sent };
        let config = Config::parse(PIPELINES, &BTreeMap::new()).unwrap();
        yard.does(Event::Configured { config: Ok(config), commit: None });
        for machine in &machines {
            yard.arrives(machine, OLD);
        }
        yard
    }

    fn does(&mut self, event: Event) {
        let (_, moves) = self.works.apply(Some(&game()), event, self.now_ms).unwrap();
        self.carry_out(moves);
    }

    fn carry_out(&mut self, moves: Vec<Move>) {
        let mut waiting = VecDeque::from(moves);
        while let Some(Move { action, .. }) = waiting.pop_front() {
            let next = match action {
                Action::Start { order } => {
                    self.runs += 1;
                    let run = RunId::parse(&format!("run-{:012}", self.runs)).unwrap();
                    Event::Started { order, run }
                }
                Action::Send { machine, work } => {
                    assert!(!self.renewing.contains(&machine), "{machine} 在更新，不该收到活");
                    self.sent.push(machine.clone());
                    let session = SessionId::parse(&format!("s-{}", work.run)).unwrap();
                    Event::Attached { run: work.run, machine, session: work.session.unwrap_or(session) }
                }
                Action::Renew { machine } => {
                    assert!(self.renewing.is_empty(), "一次只能更新一台");
                    assert_eq!(self.load(&machine), 0, "{machine} 手上还有活");
                    self.renewing.insert(machine.clone());
                    self.renewed.push(machine);
                    continue;
                }
                Action::Write(Write::Attempt { order, attempt, .. }) => {
                    Event::Recorded { order, run: attempt.run }
                }
                Action::Write(_)
                | Action::Reply { .. }
                | Action::Nudge { .. }
                | Action::Tidy { .. }
                | Action::Prepare { .. }
                | Action::Drop { .. } => continue,
            };
            waiting.extend(self.works.apply(Some(&game()), next, self.now_ms).unwrap().1);
        }
    }

    fn arrives(&mut self, machine: &MachineId, version: &str) {
        self.arrives_as(machine, version, Renews::Itself);
    }

    fn arrives_as(&mut self, machine: &MachineId, version: &str, way: Renews) {
        self.renewing.remove(machine);
        self.works.renews(machine, Some(way));
        self.does(Event::Connected { machine: machine.clone(), version: Some(version.to_owned()) });
        self.does(Event::Prepared { machine: machine.clone(), project: Project::Ready });
    }

    fn leaves(&mut self, machine: &MachineId) {
        self.does(Event::Disconnected { machine: machine.clone() });
    }

    fn passes(&mut self, minutes: u64) {
        self.now_ms += minutes * MINUTE;
        self.does(Event::Ticked);
    }

    fn orders(&mut self) -> OrderId {
        self.orders += 1;
        let order = OrderId(self.orders);
        let text = |text: &str| text.to_owned();
        let draft = Draft { title: text("灯"), want: text("亮"), skip: text("无"), done: text("会亮") };
        let key = OrderKey::parse(&format!("order-{:012}", self.orders)).unwrap();
        let (by, pipeline) = (Person::parse("someone").unwrap(), PipelineId::parse("one").unwrap());
        let spec = Spec::parse(draft).unwrap();
        self.does(Event::Placed { key: key.clone(), spec, by, pipeline: Some(pipeline) });
        self.does(Event::Opened { key, order });
        self.does(Event::PullOpened { order, pull: 1000 + self.orders, template: String::new() });
        order
    }

    fn run_of(&self, order: OrderId) -> Option<(RunId, MachineId)> {
        let Stage::Working { run, .. } = &self.works.at(&game()).unwrap().order(order)?.stage else {
            return None;
        };
        Some((run.clone(), self.works.run(run)?.machine.clone()))
    }

    fn finishes(&mut self, order: OrderId) {
        let (run, machine) = self.run_of(order).unwrap();
        let delivery = Delivery {
            session: self.works.run(&run).unwrap().session.clone().unwrap(),
            verdict: Verdict::Passed,
            note: "好了".to_owned(),
            checks: vec![],
            title: None,
            description: Some(format!("Closes #{}", order.0)),
            used: None,
        };
        self.does(Event::Finished { run, machine, outcome: Outcome::Delivered(delivery) });
    }

    fn prompted(&mut self, order: OrderId, waits: bool) {
        let (run, machine) = self.run_of(order).unwrap();
        let session = SessionId::parse("s-prompt").unwrap();
        let prompt = Prompt { what: PromptKind::Approval, session, app: App::Cindy };
        self.does(Event::Prompted { run, machine, prompt: waits.then_some(prompt) });
    }

    fn wait(&self, order: OrderId) -> Option<Wait> {
        let factory = self.works.at(&game()).unwrap();
        factory.wait(factory.order(order).unwrap())
    }

    fn load(&self, machine: &MachineId) -> usize {
        self.works.doing(machine).len()
    }

    fn renewal(&self, machine: &MachineId) -> Option<Renewal> {
        self.works.renewal(machine, self.now_ms)
    }
}

#[test]
fn an_idle_machine_steps_aside_and_gets_no_work_until_it_is_back() {
    let mac = machine("mac-7");
    let mut yard = Yard::new(&["mac-7"]);
    yard.passes(19);
    assert!(yard.renewed.is_empty(), "新版多半还没发布");
    yard.passes(1);
    assert_eq!((yard.renewed.len(), yard.renewal(&mac)), (1, Some(Renewal::Going)));
    let order = yard.orders();
    assert_eq!((yard.run_of(order), yard.wait(order)), (None, Some(Wait::Renewing)), "叫它走了还没断开");
    yard.leaves(&mac);
    yard.passes(1);
    assert_eq!((yard.run_of(order), yard.wait(order)), (None, Some(Wait::Renewing)), "断开以后");
    yard.arrives(&mac, NEW);
    assert_eq!(yard.run_of(order).unwrap().1, mac, "用新版连回来，马上接着派");
    yard.finishes(order);
    yard.passes(24 * 60);
    assert_eq!((yard.renewed.len(), yard.renewal(&mac)), (1, None), "已经是新版，不再叫");
}

#[test]
fn a_busy_machine_finishes_then_renews_then_takes_the_next_order() {
    let mac = machine("mac-7");
    let mut yard = Yard::new(&["mac-7"]);
    let first = yard.orders();
    yard.passes(20);
    assert_eq!((yard.renewed.len(), yard.renewal(&mac)), (0, Some(Renewal::Next)), "手上的先做完");
    let second = yard.orders();
    assert_eq!((yard.run_of(second), yard.wait(second)), (None, Some(Wait::Renewing)), "不再接新的");
    yard.finishes(first);
    assert_eq!((yard.renewed.len(), yard.run_of(second)), (1, None), "做完先更新，不是先接下一个");
    yard.leaves(&mac);
    yard.arrives(&mac, NEW);
    assert!(yard.run_of(second).is_some());
}

#[test]
fn machines_take_turns_and_the_rest_keep_working() {
    let (mac, win) = (machine("mac-7"), machine("win-1"));
    let mut yard = Yard::new(&["mac-7", "win-1"]);
    yard.passes(20);
    assert_eq!(yard.renewed, std::slice::from_ref(&mac));
    yard.leaves(&mac);
    let order = yard.orders();
    assert_eq!(yard.run_of(order).unwrap().1, win, "另一台照常接活");
    yard.finishes(order);
    yard.passes(5);
    assert_eq!(yard.renewed, std::slice::from_ref(&mac), "前一台没回来，不叫下一台");
    yard.arrives(&mac, NEW);
    assert_eq!(yard.renewed, [mac, win]);
}

#[test]
fn a_machine_that_never_comes_back_stops_the_rest_from_renewing() {
    let (mac, win) = (machine("mac-7"), machine("win-1"));
    let mut yard = Yard::new(&["mac-7", "win-1"]);
    yard.passes(20);
    yard.leaves(&mac);
    yard.passes(24 * 60);
    assert_eq!((yard.renewed.len(), yard.renewal(&mac)), (1, Some(Renewal::Stuck)));
    let order = yard.orders();
    assert_eq!(yard.run_of(order).unwrap().1, win, "只是不再更新，活照样派");
    yard.finishes(order);
    yard.renewing.clear();
    yard.does(Event::Left { machine: mac });
    yard.passes(1);
    assert_eq!(yard.renewed.last(), Some(&win), "移除那台以后接着轮");
}

#[test]
fn coming_back_with_the_old_version_works_on_and_tries_again_later() {
    let (mac, win) = (machine("mac-7"), machine("win-1"));
    let mut yard = Yard::new(&["mac-7", "win-1"]);
    yard.passes(20);
    yard.leaves(&mac);
    yard.arrives(&mac, OLD);
    assert_eq!(yard.renewed.last(), Some(&win), "没更新成不挡别人");
    yard.leaves(&win);
    yard.arrives(&win, NEW);
    let order = yard.orders();
    assert_eq!(yard.run_of(order).unwrap().1, mac, "没更新成，照常派活");
    yard.finishes(order);
    for wait in [20, 40] {
        yard.passes(wait - 1);
        let before = yard.renewed.len();
        yard.passes(1);
        assert_eq!(yard.renewed.len(), before + 1, "隔 {wait} 分钟再试");
        yard.leaves(&mac);
        yard.arrives(&mac, OLD);
    }
    assert_eq!(yard.renewal(&mac), Some(Renewal::Failing), "三次没成，让人去看看");
    yard.arrives(&mac, NEW);
    assert_eq!(yard.renewal(&mac), None);
}

#[test]
fn a_machine_waiting_for_a_person_is_left_alone() {
    let mut yard = Yard::new(&["mac-7"]);
    let asking = yard.orders();
    yard.prompted(asking, true);
    yard.passes(60);
    let other = yard.orders();
    assert!(yard.run_of(other).is_some() && yard.renewed.is_empty(), "在等人点头，照常接别的活");
    yard.finishes(other);
    assert!(yard.renewed.is_empty());
    yard.prompted(asking, false);
    yard.finishes(asking);
    assert_eq!(yard.renewed.len(), 1, "等的事了了，才轮到它");
}

#[test]
fn a_machine_that_ignores_the_call_goes_back_to_work() {
    let mac = machine("mac-7");
    let mut yard = Yard::new(&["mac-7"]);
    yard.passes(20);
    let order = yard.orders();
    yard.passes(9);
    assert_eq!(yard.run_of(order), None);
    yard.renewing.clear();
    yard.passes(1);
    assert!(yard.run_of(order).is_some() && yard.renewal(&mac).is_none());
}

#[test]
fn a_plain_question_waits_for_the_machine_to_come_back() {
    let mac = machine("mac-7");
    let mut yard = Yard::new(&["mac-7"]);
    yard.passes(20);
    let run = RunId::parse("run-000000000900").unwrap();
    let ask = Ask { machine: mac.clone(), text: "在吗".to_owned(), continues: None, expects: [].into() };
    yard.does(Event::Asked { run, ask });
    assert!(yard.sent.is_empty());
    yard.leaves(&mac);
    yard.arrives(&mac, NEW);
    assert_eq!(yard.sent, [mac]);
}

#[test]
fn machines_that_cannot_renew_themselves_are_never_called() {
    let mac = machine("mac-7");
    let mut yard = Yard::new(&["mac-7"]);
    yard.works.renews(&mac, None);
    yard.passes(24 * 60);
    assert!(yard.renewed.is_empty() && yard.renewal(&mac).is_none());
}

#[test]
fn a_machine_whose_new_version_needs_a_person_says_so_and_keeps_working() {
    let (mac, win) = (machine("mac-7"), machine("win-1"));
    let mut yard = Yard::new(&["mac-7", "win-1"]);
    yard.passes(20);
    yard.leaves(&mac);
    yard.arrives_as(&mac, OLD, Renews::Asks);
    assert_eq!((yard.renewal(&mac), yard.renewed.last()), (Some(Renewal::Asks), Some(&win)));
    yard.leaves(&win);
    let order = yard.orders();
    assert_eq!(yard.run_of(order).unwrap().1, mac, "等人确认的时候照常接活");
    yard.finishes(order);
    yard.arrives(&win, NEW);
    yard.passes(24 * 60);
    assert_eq!(yard.renewed.len(), 2, "人没确认，再叫也没用");
    yard.leaves(&mac);
    yard.arrives(&mac, NEW);
    assert_eq!(yard.renewal(&mac), None);
}

#[derive(Debug, Clone)]
enum Happening {
    Order,
    Finish(usize),
    Prompt(usize, bool),
    Pass(u64),
    Leave(usize),
    Back(usize, bool),
}

fn happening() -> impl Strategy<Value = Happening> {
    prop_oneof![
        3 => Just(Happening::Order),
        3 => (0..8usize).prop_map(Happening::Finish),
        1 => (0..8usize, any::<bool>()).prop_map(|(which, waits)| Happening::Prompt(which, waits)),
        3 => (1..50u64).prop_map(Happening::Pass),
        2 => (0..3usize).prop_map(Happening::Leave),
        4 => (0..3usize, any::<bool>()).prop_map(|(which, new)| Happening::Back(which, new)),
    ]
}

proptest! {
    #[test]
    fn whatever_happens_nothing_is_sent_to_a_machine_that_is_renewing(
        story in prop::collection::vec(happening(), 1..60)
    ) {
        let names = ["mac-7", "win-1", "mini-2"];
        let mut yard = Yard::new(&names);
        let mut online = BTreeSet::from([0, 1, 2]);
        for one in story {
            let doing: Vec<_> =
                (1..=yard.orders).map(OrderId).filter(|order| yard.run_of(*order).is_some()).collect();
            match one {
                Happening::Order => drop(yard.orders()),
                Happening::Finish(which) if !doing.is_empty() => yard.finishes(doing[which % doing.len()]),
                Happening::Prompt(which, waits) if !doing.is_empty() => {
                    yard.prompted(doing[which % doing.len()], waits);
                }
                Happening::Finish(_) | Happening::Prompt(..) => {}
                Happening::Pass(minutes) => {
                    let ignored = yard.renewing.iter().any(|id| names.iter().zip(0..).any(|(name, at)| {
                        *id == machine(name) && online.contains(&at)
                    }));
                    if !ignored {
                        yard.passes(minutes);
                    }
                }
                Happening::Leave(which) => {
                    online.remove(&which);
                    yard.leaves(&machine(names[which]));
                }
                Happening::Back(which, new) => {
                    online.insert(which);
                    yard.arrives(&machine(names[which]), if new { NEW } else { OLD });
                }
            }
        }
    }
}
