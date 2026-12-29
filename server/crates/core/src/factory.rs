use std::collections::{BTreeMap, BTreeSet};

use crate::{
    ANSWER_LIMIT, DESCRIPTION_LIMIT, FILES_PER_RUN, File, FileKind, FileName, Found, MachineId, ORDER_LIMIT,
    Offer, Order, OrderId, OrderKey, RUN_LIMIT, RunId, SessionId, Spec, Stage, Step, StepId, TEXT_LIMIT,
    Verdict, Write, description, order::brief, orders::Orders,
};

const ONLY_STEP: &str = "work";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Answered { session: SessionId, answer: String },
    Failed { session: Option<SessionId>, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Waiting,
    Sent,
    Finished { at_ms: u64, outcome: Outcome },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub id: RunId,
    pub machine: MachineId,
    pub order: Option<OrderId>,
    pub text: String,
    pub session: Option<SessionId>,
    pub expects: BTreeSet<FileKind>,
    pub files: Vec<File>,
    pub asked_at_ms: u64,
    pub state: RunState,
}

impl Run {
    pub fn latest(&self) -> impl Iterator<Item = &File> {
        let newest: BTreeMap<&FileName, u32> =
            self.files.iter().map(|file| (&file.offer.name, file.number)).collect();
        self.files.iter().filter(move |file| newest.get(&file.offer.name) == Some(&file.number))
    }

    pub fn missing(&self) -> Vec<FileKind> {
        let handed_in: BTreeSet<_> =
            self.latest().filter(|file| file.stored).map(|file| file.offer.name.kind()).collect();
        self.expects.difference(&handed_in).copied().collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub run: RunId,
    pub session: Option<SessionId>,
    pub text: String,
    pub expects: BTreeSet<FileKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub machine: MachineId,
    pub text: String,
    pub continues: Option<RunId>,
    pub expects: BTreeSet<FileKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Connected { machine: MachineId },
    Disconnected { machine: MachineId },
    Asked { run: RunId, ask: Ask, at_ms: u64 },
    Offered { run: RunId, machine: MachineId, offers: Vec<Offer> },
    Stored { run: RunId, machine: MachineId, numbers: Vec<u32> },
    Finished { run: RunId, machine: MachineId, outcome: Outcome, at_ms: u64 },
    Placed { key: OrderKey, spec: Spec },
    Opened { key: OrderKey, order: OrderId },
    PullOpened { order: OrderId, pull: u64, template: String },
    Started { order: OrderId, run: RunId, at_ms: u64 },
    Recorded { order: OrderId, run: RunId },
    Readied { order: OrderId },
    WriteFailed { write: Write, reason: String },
    Found { orders: Vec<Found> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Send { machine: MachineId, work: Work },
    Start { order: OrderId },
    Write(Write),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receipt {
    Applied,
    AlreadyDone,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("没有这台机器：{0}")]
    UnknownMachine(MachineId),
    #[error("没有这个执行编号：{0}")]
    UnknownRun(RunId),
    #[error("执行编号重复：{0}")]
    RepeatedRun(RunId),
    #[error("{0} 不是派给这台机器的")]
    NotYours(RunId),
    #[error("{0} 还没有可以接着聊的会话")]
    NothingToContinue(RunId),
    #[error("{0} 的会话在另一台机器上")]
    SessionElsewhere(RunId),
    #[error("要说的话不能为空，也不能超过 {TEXT_LIMIT} 字节")]
    BadText,
    #[error("回答超过 {ANSWER_LIMIT} 字节")]
    AnswerTooLong,
    #[error("记录已满，最多 {RUN_LIMIT} 条")]
    Full,
    #[error("{0} 已经做完了，不能再交文件")]
    AlreadyFinished(RunId),
    #[error("一次报了两个同名的文件：{0}")]
    RepeatedFile(FileName),
    #[error("{0} 是空的，或者超过 5 GB")]
    BadSize(FileName),
    #[error("文件太多，一次执行最多 {FILES_PER_RUN} 个")]
    TooManyFiles,
    #[error("没有编号是 {0} 的文件")]
    UnknownFile(u32),
    #[error("还没交齐，缺：{}", list(.0))]
    MissingFiles(Vec<FileKind>),
    #[error(
        "最后一条回复里要有一份 PR 说明，写在 <pull> 和 </pull> 之间，不能是空的，最多 {DESCRIPTION_LIMIT} 字节"
    )]
    NoDescription,
    #[error("没有这张订单：{0}")]
    UnknownOrder(OrderId),
    #[error("{0} 已经用在另一张内容不同的订单上")]
    RepeatedOrder(OrderKey),
    #[error("订单已满，最多 {ORDER_LIMIT} 张")]
    TooManyOrders,
}

#[derive(Debug)]
pub struct Factory {
    machines: BTreeSet<MachineId>,
    online: BTreeSet<MachineId>,
    runs: BTreeMap<RunId, Run>,
    sequence: Vec<RunId>,
    orders: Orders,
}

impl Factory {
    pub fn new(machines: impl IntoIterator<Item = MachineId>) -> Self {
        Self {
            machines: machines.into_iter().collect(),
            online: BTreeSet::new(),
            runs: BTreeMap::new(),
            sequence: Vec::new(),
            orders: Orders::default(),
        }
    }

    pub fn run(&self, id: &RunId) -> Option<&Run> {
        self.runs.get(id)
    }

    pub fn runs(&self) -> impl Iterator<Item = &Run> {
        self.sequence.iter().filter_map(|id| self.runs.get(id))
    }

    pub fn order(&self, id: OrderId) -> Option<&Order> {
        self.orders.get(id)
    }

    pub fn orders(&self) -> impl Iterator<Item = &Order> {
        self.orders.all()
    }

    pub fn file(&self, run: &RunId, number: u32) -> Option<&File> {
        let current = self.runs.get(run).into_iter().flat_map(|run| &run.files);
        let recorded = self.orders().flat_map(|order| &order.steps).filter(|step| step.run == *run);
        let mut files = current.chain(recorded.flat_map(|step| &step.files));
        files.find(|file| file.number == number && file.stored)
    }

    pub fn machines(&self) -> impl Iterator<Item = (&MachineId, bool)> {
        self.machines.iter().map(|machine| (machine, self.online.contains(machine)))
    }

    pub fn apply(&mut self, event: Event) -> Result<(Receipt, Vec<Action>), Refusal> {
        match event {
            Event::Connected { machine } => self.connect(machine),
            Event::Disconnected { machine } => {
                self.online.remove(&machine);
                Ok((Receipt::Applied, Vec::new()))
            }
            Event::Asked { run, ask, at_ms } => self.ask(run, None, ask, at_ms),
            Event::Offered { run, machine, offers } => self.offer(&run, &machine, offers),
            Event::Stored { run, machine, numbers } => self.store(&run, &machine, &numbers),
            Event::Finished { run, machine, outcome, at_ms } => self.finish(&run, &machine, outcome, at_ms),
            Event::Placed { key, spec } => self.orders.place(key, spec),
            Event::Opened { key, order } => Ok(self.orders.opened(key, order)),
            Event::PullOpened { order, pull, template } => self.orders.pull_opened(order, pull, template),
            Event::Started { order, run, at_ms } => self.start(order, run, at_ms),
            Event::Recorded { order, run } => self.orders.recorded(order, &run),
            Event::Readied { order } => self.orders.readied(order),
            Event::WriteFailed { write, reason } => self.orders.write_failed(&write, reason),
            Event::Found { orders } => Ok(self.orders.found(orders)),
        }
    }

    fn connect(&mut self, machine: MachineId) -> Result<(Receipt, Vec<Action>), Refusal> {
        if !self.machines.contains(&machine) {
            return Err(Refusal::UnknownMachine(machine));
        }
        let mut actions = Vec::new();
        for id in &self.sequence {
            let Some(run) = self.runs.get_mut(id) else { continue };
            if run.machine == machine && !matches!(run.state, RunState::Finished { .. }) {
                run.state = RunState::Sent;
                actions.push(Action::Send { machine: machine.clone(), work: work(run) });
            }
        }
        self.online.insert(machine);
        actions.extend(self.orders.queued().map(|order| Action::Start { order }));
        Ok((Receipt::Applied, actions))
    }

    fn start(&mut self, id: OrderId, run: RunId, at_ms: u64) -> Result<(Receipt, Vec<Action>), Refusal> {
        let order = self.orders.get(id).ok_or(Refusal::UnknownOrder(id))?;
        let Stage::Queued { template } = &order.stage else { return Ok((Receipt::AlreadyDone, Vec::new())) };
        let Some(machine) = self.idlest() else { return Ok((Receipt::Applied, Vec::new())) };
        let (text, expects) = (brief(id, &order.spec, template), order.spec.expects().clone());
        let ask = Ask { machine, text, continues: None, expects };
        let done = self.ask(run.clone(), Some(id), ask, at_ms)?;
        self.orders.working(id, run)?;
        Ok(done)
    }

    fn idlest(&self) -> Option<MachineId> {
        let busy = |machine: &MachineId| {
            let unfinished = |run: &&Run| !matches!(run.state, RunState::Finished { .. });
            self.runs.values().filter(|run| run.machine == *machine).filter(unfinished).count()
        };
        self.online.iter().min_by_key(|machine| busy(machine)).cloned()
    }

    fn ask(
        &mut self,
        id: RunId,
        order: Option<OrderId>,
        ask: Ask,
        at_ms: u64,
    ) -> Result<(Receipt, Vec<Action>), Refusal> {
        let Ask { machine, text, continues, expects } = ask;
        if text.trim().is_empty() || text.len() > TEXT_LIMIT {
            return Err(Refusal::BadText);
        }
        if !self.machines.contains(&machine) {
            return Err(Refusal::UnknownMachine(machine));
        }
        if self.runs.contains_key(&id) {
            return Err(Refusal::RepeatedRun(id));
        }
        if self.runs.len() >= RUN_LIMIT {
            return Err(Refusal::Full);
        }
        let session = continues.map(|earlier| self.session_of(earlier, &machine)).transpose()?;
        let online = self.online.contains(&machine);
        let state = if online { RunState::Sent } else { RunState::Waiting };
        let run = Run {
            id: id.clone(),
            machine: machine.clone(),
            order,
            text,
            session,
            expects,
            files: Vec::new(),
            asked_at_ms: at_ms,
            state,
        };
        let actions = if online { vec![Action::Send { machine, work: work(&run) }] } else { Vec::new() };
        self.runs.insert(id.clone(), run);
        self.sequence.push(id);
        Ok((Receipt::Applied, actions))
    }

    fn session_of(&self, earlier: RunId, machine: &MachineId) -> Result<SessionId, Refusal> {
        let Some(run) = self.runs.get(&earlier) else { return Err(Refusal::UnknownRun(earlier)) };
        if &run.machine != machine {
            return Err(Refusal::SessionElsewhere(earlier));
        }
        let session = match &run.state {
            RunState::Finished { outcome: Outcome::Answered { session, .. }, .. } => Some(session.clone()),
            RunState::Finished { outcome: Outcome::Failed { session, .. }, .. } => session.clone(),
            RunState::Waiting | RunState::Sent => None,
        };
        session.ok_or(Refusal::NothingToContinue(earlier))
    }

    fn open_run(&mut self, id: &RunId, machine: &MachineId) -> Result<&mut Run, Refusal> {
        let Some(run) = self.runs.get_mut(id) else { return Err(Refusal::UnknownRun(id.clone())) };
        if &run.machine != machine {
            return Err(Refusal::NotYours(id.clone()));
        }
        match run.state {
            RunState::Waiting | RunState::Sent => Ok(run),
            RunState::Finished { .. } => Err(Refusal::AlreadyFinished(id.clone())),
        }
    }

    fn offer(
        &mut self,
        id: &RunId,
        machine: &MachineId,
        offers: Vec<Offer>,
    ) -> Result<(Receipt, Vec<Action>), Refusal> {
        let run = self.open_run(id, machine)?;
        let mut names = BTreeSet::new();
        for offer in &offers {
            if !offer.is_sized() {
                return Err(Refusal::BadSize(offer.name.clone()));
            }
            if !names.insert(&offer.name) {
                return Err(Refusal::RepeatedFile(offer.name.clone()));
            }
        }
        let fresh: Vec<_> =
            offers.into_iter().filter(|offer| !run.latest().any(|file| &file.offer == offer)).collect();
        if run.files.len() + fresh.len() > FILES_PER_RUN {
            return Err(Refusal::TooManyFiles);
        }
        for (number, offer) in (1..).skip(run.files.len()).zip(fresh) {
            run.files.push(File { number, offer, stored: false });
        }
        Ok((Receipt::Applied, Vec::new()))
    }

    fn store(
        &mut self,
        id: &RunId,
        machine: &MachineId,
        numbers: &[u32],
    ) -> Result<(Receipt, Vec<Action>), Refusal> {
        let run = self.open_run(id, machine)?;
        if let Some(unknown) =
            numbers.iter().find(|number| !run.files.iter().any(|file| file.number == **number))
        {
            return Err(Refusal::UnknownFile(*unknown));
        }
        for file in run.files.iter_mut().filter(|file| numbers.contains(&file.number)) {
            file.stored = true;
        }
        Ok((Receipt::Applied, Vec::new()))
    }

    fn finish(
        &mut self,
        id: &RunId,
        machine: &MachineId,
        outcome: Outcome,
        at_ms: u64,
    ) -> Result<(Receipt, Vec<Action>), Refusal> {
        let Some(run) = self.runs.get_mut(id) else { return Err(Refusal::UnknownRun(id.clone())) };
        if &run.machine != machine {
            return Err(Refusal::NotYours(id.clone()));
        }
        if matches!(run.state, RunState::Finished { .. }) {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        let length = match &outcome {
            Outcome::Answered { answer, .. } => answer.len(),
            Outcome::Failed { reason, .. } => reason.len(),
        };
        if length > ANSWER_LIMIT {
            return Err(Refusal::AnswerTooLong);
        }
        let (verdict, text) = match &outcome {
            Outcome::Answered { answer, .. } => {
                let missing = run.missing();
                if !missing.is_empty() {
                    return Err(Refusal::MissingFiles(missing));
                }
                let text = description(answer);
                if run.order.is_some() && text.is_none() {
                    return Err(Refusal::NoDescription);
                }
                (Verdict::Passed, text.map(ToOwned::to_owned))
            }
            Outcome::Failed { .. } => (Verdict::Failed, None),
        };
        run.state = RunState::Finished { at_ms, outcome };
        let Some(order) = run.order else { return Ok((Receipt::Applied, Vec::new())) };
        let step = Step {
            id: StepId::parse(ONLY_STEP).expect("写在代码里的步骤名合规"),
            run: run.id.clone(),
            verdict,
            files: run.latest().filter(|file| file.stored).cloned().collect(),
            at_ms,
        };
        Ok((Receipt::Applied, self.orders.finished(order, step, text)))
    }
}

fn work(run: &Run) -> Work {
    Work {
        run: run.id.clone(),
        session: run.session.clone(),
        text: run.text.clone(),
        expects: run.expects.clone(),
    }
}

fn list(kinds: &[FileKind]) -> String {
    kinds.iter().map(ToString::to_string).collect::<Vec<_>>().join("、")
}
