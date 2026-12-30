use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    ANSWER_LIMIT, CHECK_LIMIT, CHECKS_LIMIT, Command, CommandKey, Config, DESCRIPTION_LIMIT, Delivery,
    FILES_PER_RUN, File, FileKind, FileName, Found, MachineId, MainSession, NOTE_LIMIT, News, ORDER_LIMIT,
    Offer, Order, OrderId, OrderKey, Person, PipelineId, Placing, RUN_LIMIT, RunId, SLOTS, SessionId, Spec,
    Stage, StepId, StepKind, TEXT_LIMIT, Verdict, Write, orders::Orders,
};

const AWAY_LIMIT_MS: u64 = 10 * 60 * 1000;
const AWAY: &str = "那台电脑离线超过 10 分钟";
const STEP_LIMIT_MS: u64 = 3 * 60 * 60 * 1000;
const TOO_LONG: &str = "做了 3 小时还没有交结论";
const ABANDONED: &str = "这个节点不用做了";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Answered { session: SessionId, answer: String },
    Delivered(Delivery),
    Failed { session: Option<SessionId>, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunState {
    Waiting,
    Sent,
    Answered { at_ms: u64, answer: String },
    Delivered { at_ms: u64, by: SessionId },
    Failed { at_ms: u64, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: RunId,
    pub machine: MachineId,
    pub order: Option<OrderId>,
    pub team: bool,
    pub text: String,
    pub session: Option<SessionId>,
    pub expects: BTreeSet<FileKind>,
    pub files: Vec<File>,
    pub asked_at_ms: u64,
    pub state: RunState,
}

impl RunState {
    pub fn is_open(&self) -> bool {
        match self {
            Self::Waiting | Self::Sent => true,
            Self::Answered { .. } | Self::Delivered { .. } | Self::Failed { .. } => false,
        }
    }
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
    pub delivers: bool,
    pub team: bool,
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
    Ticked,
    Asked { run: RunId, ask: Ask },
    Attached { run: RunId, machine: MachineId, session: SessionId },
    Offered { run: RunId, machine: MachineId, offers: Vec<Offer> },
    Stored { run: RunId, machine: MachineId, numbers: Vec<u32> },
    Finished { run: RunId, machine: MachineId, outcome: Outcome },
    Configured { config: Result<Config, String>, commit: Option<String> },
    Placed { key: OrderKey, spec: Spec, by: Person, pipeline: PipelineId },
    Opened { key: OrderKey, order: OrderId },
    PullOpened { order: OrderId, pull: u64, template: String },
    Started { order: OrderId, run: RunId },
    Recorded { order: OrderId, run: RunId },
    Readied { order: OrderId },
    Cancelled { order: OrderId },
    Commanded { order: OrderId, key: CommandKey, by: Person, command: Command, run: RunId },
    WriteFailed { write: Write, reason: String },
    Found { orders: Vec<Found> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Send { machine: MachineId, work: Work },
    Drop { machine: MachineId, run: RunId },
    Start { order: OrderId },
    Write(Write),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receipt {
    Applied,
    AlreadyDone,
}

#[derive(Debug, Default)]
pub struct Changes {
    pub orders: BTreeSet<OrderId>,
    pub placing: BTreeSet<OrderKey>,
    pub runs: BTreeSet<RunId>,
    pub news: Vec<News>,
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
    #[error("手上没做完的已经有 {RUN_LIMIT} 件")]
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
    #[error("这个节点要调用 deliver 交结论，光回答不算")]
    NotDelivered,
    #[error("这句话不用交结论，直接回答就行")]
    NothingToDeliver,
    #[error("说明不能空着，最多 {NOTE_LIMIT} 字节")]
    BadNote,
    #[error("检查结果最多 {CHECKS_LIMIT} 项，每项最多 {CHECK_LIMIT} 字节，要写清查了什么")]
    BadChecks,
    #[error("还没有 PR 说明，在 pull 里写一份，最多 {DESCRIPTION_LIMIT} 字节")]
    NoDescription,
    #[error("这个节点要由协同会话来交，主会话不能替它交")]
    NotByMain,
    #[error("这个节点由主会话来交，协同会话把结果给主会话就行")]
    OnlyByMain,
    #[error("没有这张订单：{0}")]
    UnknownOrder(OrderId),
    #[error("{0} 已经用在另一张内容不同的订单上")]
    RepeatedOrder(OrderKey),
    #[error("订单已满，最多 {ORDER_LIMIT} 张")]
    TooManyOrders,
    #[error("还没读到工作仓库的流水线配置，过一会儿再试")]
    NoConfig,
    #[error("工作仓库的 .a3-118/config.json 写错了，改好之前不收新订单。{0}")]
    BadConfig(String),
    #[error("没有这条流水线：{0}")]
    UnknownPipeline(PipelineId),
    #[error("{0} 已经变了，现在不能这样做，刷新一下再看")]
    NotNow(OrderId),
    #[error("不能退回到 {0}")]
    NoSuchStep(StepId),
    #[error("退回要写原因")]
    NoReason,
}

type Change = Result<(Receipt, Vec<Action>), Refusal>;

#[derive(Debug)]
pub struct Factory {
    machines: BTreeSet<MachineId>,
    online: BTreeSet<MachineId>,
    away_since: BTreeMap<MachineId, u64>,
    config: Option<Result<Config, String>>,
    commit: Option<String>,
    runs: BTreeMap<RunId, Run>,
    sequence: Vec<RunId>,
    orders: Orders,
    touched: BTreeSet<RunId>,
}

impl Factory {
    pub fn new(machines: impl IntoIterator<Item = MachineId>) -> Self {
        Self {
            machines: machines.into_iter().collect(),
            online: BTreeSet::new(),
            away_since: BTreeMap::new(),
            config: None,
            commit: None,
            runs: BTreeMap::new(),
            sequence: Vec::new(),
            orders: Orders::default(),
            touched: BTreeSet::new(),
        }
    }

    pub fn restore(
        &mut self,
        orders: Vec<Order>,
        placing: Vec<Placing>,
        runs: Vec<Run>,
        now_ms: u64,
    ) -> Vec<Action> {
        self.sequence = runs.iter().map(|run| run.id.clone()).collect();
        self.runs = runs.into_iter().map(|run| (run.id.clone(), run)).collect();
        self.away_since = self.machines.iter().map(|machine| (machine.clone(), now_ms)).collect();
        self.orders.restore(orders, placing)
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

    pub fn placing(&self, key: &OrderKey) -> Option<&Placing> {
        self.orders.placing(key)
    }

    pub fn config(&self) -> Option<&Result<Config, String>> {
        self.config.as_ref()
    }

    pub fn file(&self, run: &RunId, number: u32) -> Option<&File> {
        let current = self.runs.get(run).into_iter().flat_map(|run| &run.files);
        let recorded = self.orders().flat_map(|order| &order.attempts).filter(|attempt| attempt.run == *run);
        let mut files = current.chain(recorded.flat_map(|attempt| &attempt.files));
        files.find(|file| file.number == number && file.stored)
    }

    pub fn inputs(&self, run: &RunId, machine: &MachineId) -> Result<Vec<(RunId, File)>, Refusal> {
        let found = self.runs.get(run).ok_or_else(|| Refusal::UnknownRun(run.clone()))?;
        if found.machine != *machine {
            return Err(Refusal::NotYours(run.clone()));
        }
        let Some(order) = found.order.and_then(|id| self.orders.get(id)) else { return Ok(Vec::new()) };
        let mut newest: BTreeMap<&StepId, (&RunId, &Vec<File>)> = BTreeMap::new();
        for attempt in order.attempts.iter().filter(|attempt| !attempt.files.is_empty()) {
            newest.insert(&attempt.step, (&attempt.run, &attempt.files));
        }
        let files = newest
            .into_values()
            .flat_map(|(run, files)| files.iter().map(|file| (run.clone(), file.clone())));
        Ok(files.collect())
    }

    pub fn machines(&self) -> impl Iterator<Item = (&MachineId, bool)> {
        self.machines.iter().map(|machine| (machine, self.online.contains(machine)))
    }

    pub fn take_changes(&mut self) -> Changes {
        let touched = self.orders.take_touched();
        let runs = std::mem::take(&mut self.touched);
        Changes { orders: touched.orders, placing: touched.placing, runs, news: touched.news }
    }

    pub fn apply(&mut self, event: Event, now_ms: u64) -> Change {
        let (receipt, mut actions) = self.change(event, now_ms)?;
        actions.extend(self.abandon(now_ms));
        let ready = self.orders.queued().into_iter().filter(|id| self.machine_for(*id).is_some());
        actions.extend(ready.map(|order| Action::Start { order }));
        Ok((receipt, actions))
    }

    fn change(&mut self, event: Event, now_ms: u64) -> Change {
        match event {
            Event::Connected { machine } => self.connect(machine),
            Event::Disconnected { machine } => {
                self.online.remove(&machine);
                self.away_since.insert(machine, now_ms);
                Ok(done())
            }
            Event::Ticked => {
                self.tick(now_ms);
                Ok(done())
            }
            Event::Asked { run, ask } => self.ask(run, ask, now_ms),
            Event::Attached { run, machine, session } => self.attach(&run, &machine, session),
            Event::Offered { run, machine, offers } => self.offer(&run, &machine, offers),
            Event::Stored { run, machine, numbers } => self.store(&run, &machine, &numbers),
            Event::Finished { run, machine, outcome } => self.finish(&run, &machine, outcome, now_ms),
            Event::Configured { config, commit } => {
                (self.config, self.commit) = (Some(config), commit);
                Ok(done())
            }
            Event::Placed { key, spec, by, pipeline } => self.place(key, spec, by, &pipeline),
            Event::Opened { key, order } => Ok(self.orders.opened(&key, order, now_ms)),
            Event::PullOpened { order, pull, template } => {
                self.orders.pull_opened(order, pull, template, now_ms)
            }
            Event::Started { order, run } => self.start(order, run, now_ms),
            Event::Recorded { order, run } => self.orders.recorded(order, &run, now_ms),
            Event::Readied { order } => self.orders.readied(order, now_ms),
            Event::Cancelled { order } => self.orders.cancelled(order, now_ms),
            Event::Commanded { order, key, by, command, run } => {
                self.orders.command(order, key, &by, command, &run, now_ms)
            }
            Event::WriteFailed { write, reason } => self.orders.write_failed(&write, reason, now_ms),
            Event::Found { orders } => Ok(self.orders.found(orders, now_ms)),
        }
    }

    fn connect(&mut self, machine: MachineId) -> Change {
        if !self.machines.contains(&machine) {
            return Err(Refusal::UnknownMachine(machine));
        }
        let mut actions = Vec::new();
        for id in &self.sequence {
            let Some(run) = self.runs.get_mut(id) else { continue };
            if run.machine == machine && run.state.is_open() {
                if run.state == RunState::Waiting {
                    run.state = RunState::Sent;
                    self.touched.insert(id.clone());
                }
                actions.push(Action::Send { machine: machine.clone(), work: work(run) });
            }
        }
        self.away_since.remove(&machine);
        self.online.insert(machine);
        Ok((Receipt::Applied, actions))
    }

    fn tick(&mut self, now_ms: u64) {
        let away = |machine: &MachineId| {
            self.away_since.get(machine).is_some_and(|since| now_ms.saturating_sub(*since) >= AWAY_LIMIT_MS)
        };
        let stuck: Vec<_> = self
            .runs
            .values()
            .filter(|run| run.state.is_open() && away(&run.machine))
            .filter_map(|run| run.order)
            .collect();
        for order in stuck {
            self.orders.overdue(order, AWAY, now_ms);
        }
        let too_long: Vec<_> = self
            .orders()
            .filter(|order| matches!(order.stage, Stage::Working { since_ms, .. } if now_ms.saturating_sub(since_ms) >= STEP_LIMIT_MS))
            .map(|order| order.id)
            .collect();
        for order in too_long {
            self.orders.overdue(order, TOO_LONG, now_ms);
        }
    }

    fn abandon(&mut self, now_ms: u64) -> Vec<Action> {
        let mut dropped = Vec::new();
        for run in self.runs.values_mut().filter(|run| run.state.is_open()) {
            let Some(order) = run.order.and_then(|id| self.orders.get(id)) else { continue };
            let still = matches!(&order.stage, Stage::Working { run: current, .. } if *current == run.id);
            if !still {
                run.state = RunState::Failed { at_ms: now_ms, reason: ABANDONED.to_owned() };
                self.touched.insert(run.id.clone());
                dropped.push(Action::Drop { machine: run.machine.clone(), run: run.id.clone() });
            }
        }
        dropped
    }

    fn machine_for(&self, id: OrderId) -> Option<MachineId> {
        let order = self.orders.get(id)?;
        let taken = |machine: &MachineId| {
            let theirs = self.runs.values().filter(|run| run.machine == *machine && run.order.is_some());
            theirs.filter(|run| run.state.is_open()).count()
        };
        let free = self.online.iter().filter(|machine| {
            order.main.as_ref().is_none_or(|main| main.machine == **machine) && taken(machine) < SLOTS
        });
        free.min_by_key(|machine| taken(machine)).cloned()
    }

    fn place(&mut self, key: OrderKey, spec: Spec, by: Person, pipeline: &PipelineId) -> Change {
        if let Some(settled) = self.orders.again(&key, &spec, pipeline) {
            return settled;
        }
        let config = match &self.config {
            None => return Err(Refusal::NoConfig),
            Some(Err(problem)) => return Err(Refusal::BadConfig(problem.clone())),
            Some(Ok(config)) => config,
        };
        let found = config.find(pipeline).ok_or_else(|| Refusal::UnknownPipeline(pipeline.clone()))?;
        let (pipeline, commit) = (found.clone(), self.commit.clone());
        self.orders.place(Placing { key, spec, by, pipeline, commit })
    }

    fn start(&mut self, id: OrderId, run: RunId, now_ms: u64) -> Change {
        if self.runs.contains_key(&run) {
            return Err(Refusal::RepeatedRun(run));
        }
        let main = self.orders.get(id).ok_or(Refusal::UnknownOrder(id))?.main.clone();
        let Some((step, text)) = self.orders.brief(id) else { return Ok((Receipt::AlreadyDone, Vec::new())) };
        let StepKind::Session { team, output, .. } = &step.kind else {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        };
        let (team, expects) = (*team, output.clone());
        let Some(machine) = self.machine_for(id) else { return Ok((Receipt::AlreadyDone, Vec::new())) };
        let started = Run {
            id: run.clone(),
            machine: machine.clone(),
            order: Some(id),
            team,
            text,
            session: main.map(|main| main.session),
            expects,
            files: Vec::new(),
            asked_at_ms: now_ms,
            state: RunState::Sent,
        };
        let send = Action::Send { machine, work: work(&started) };
        self.add(started)?;
        self.orders.working(id, run, now_ms);
        Ok((Receipt::Applied, vec![send]))
    }

    fn add(&mut self, run: Run) -> Result<(), Refusal> {
        if self.runs.len() >= RUN_LIMIT {
            let finished =
                self.sequence.iter().position(|id| self.runs.get(id).is_none_or(|run| !run.state.is_open()));
            let oldest = self.sequence.remove(finished.ok_or(Refusal::Full)?);
            self.runs.remove(&oldest);
        }
        self.touched.insert(run.id.clone());
        self.sequence.push(run.id.clone());
        self.runs.insert(run.id.clone(), run);
        Ok(())
    }

    fn ask(&mut self, id: RunId, ask: Ask, now_ms: u64) -> Change {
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
        let session = continues.map(|earlier| self.session_of(earlier, &machine)).transpose()?;
        let online = self.online.contains(&machine);
        let state = if online { RunState::Sent } else { RunState::Waiting };
        let run = Run {
            id,
            machine: machine.clone(),
            order: None,
            team: false,
            text,
            session,
            expects,
            files: Vec::new(),
            asked_at_ms: now_ms,
            state,
        };
        let actions = if online { vec![Action::Send { machine, work: work(&run) }] } else { Vec::new() };
        self.add(run)?;
        Ok((Receipt::Applied, actions))
    }

    fn session_of(&self, earlier: RunId, machine: &MachineId) -> Result<SessionId, Refusal> {
        let Some(run) = self.runs.get(&earlier) else { return Err(Refusal::UnknownRun(earlier)) };
        if &run.machine != machine {
            return Err(Refusal::SessionElsewhere(earlier));
        }
        let session = run.session.clone().filter(|_| !run.state.is_open());
        session.ok_or(Refusal::NothingToContinue(earlier))
    }

    fn mine(&mut self, id: &RunId, machine: &MachineId) -> Result<&mut Run, Refusal> {
        let Some(run) = self.runs.get_mut(id) else { return Err(Refusal::UnknownRun(id.clone())) };
        if &run.machine == machine { Ok(run) } else { Err(Refusal::NotYours(id.clone())) }
    }

    fn open_run(&mut self, id: &RunId, machine: &MachineId) -> Result<&mut Run, Refusal> {
        let run = self.mine(id, machine)?;
        if run.state.is_open() { Ok(run) } else { Err(Refusal::AlreadyFinished(id.clone())) }
    }

    fn attach(&mut self, id: &RunId, machine: &MachineId, session: SessionId) -> Change {
        let run = self.mine(id, machine)?;
        if !run.state.is_open() || run.session.as_ref() == Some(&session) {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        run.session = Some(session.clone());
        let order = run.order;
        self.touched.insert(id.clone());
        if let Some(order) = order {
            self.orders.attached(order, MainSession { machine: machine.clone(), session });
        }
        Ok(done())
    }

    fn offer(&mut self, id: &RunId, machine: &MachineId, offers: Vec<Offer>) -> Change {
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
        self.touched.insert(id.clone());
        Ok(done())
    }

    fn store(&mut self, id: &RunId, machine: &MachineId, numbers: &[u32]) -> Change {
        let run = self.open_run(id, machine)?;
        if let Some(unknown) =
            numbers.iter().find(|number| !run.files.iter().any(|file| file.number == **number))
        {
            return Err(Refusal::UnknownFile(*unknown));
        }
        for file in run.files.iter_mut().filter(|file| numbers.contains(&file.number)) {
            file.stored = true;
        }
        self.touched.insert(id.clone());
        Ok(done())
    }

    fn finish(&mut self, id: &RunId, machine: &MachineId, outcome: Outcome, now_ms: u64) -> Change {
        let run = self.mine(id, machine)?;
        if !run.state.is_open() {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        let (order, missing) = (run.order, run.missing());
        let stored: Vec<_> = run.latest().filter(|file| file.stored).cloned().collect();
        let (state, session, delivery) = match outcome {
            Outcome::Answered { .. } if order.is_some() => return Err(Refusal::NotDelivered),
            Outcome::Answered { answer, .. } if answer.len() > ANSWER_LIMIT => {
                return Err(Refusal::AnswerTooLong);
            }
            Outcome::Answered { .. } if !missing.is_empty() => return Err(Refusal::MissingFiles(missing)),
            Outcome::Answered { session, answer } => {
                (RunState::Answered { at_ms: now_ms, answer }, Some(session), None)
            }
            Outcome::Failed { reason, .. } if reason.len() > ANSWER_LIMIT => {
                return Err(Refusal::AnswerTooLong);
            }
            Outcome::Failed { session, reason } => {
                let note = clip(&reason, NOTE_LIMIT);
                let (checks, description) = (Vec::new(), None);
                let by = session.clone().unwrap_or_else(|| SessionId::parse("none").expect("合规"));
                let blocked = Delivery { session: by, verdict: Verdict::Blocked, note, checks, description };
                (RunState::Failed { at_ms: now_ms, reason }, session, Some(blocked))
            }
            Outcome::Delivered(delivery) => {
                let Some(order) = order else { return Err(Refusal::NothingToDeliver) };
                if delivery.verdict == Verdict::Passed && !missing.is_empty() {
                    return Err(Refusal::MissingFiles(missing));
                }
                check(&delivery)?;
                self.orders.check(order, id, &delivery)?;
                (RunState::Delivered { at_ms: now_ms, by: delivery.session.clone() }, None, Some(delivery))
            }
        };
        let lost = matches!(state, RunState::Failed { .. }) && session.is_none();
        let run = self.mine(id, machine)?;
        run.state = state;
        run.session = session.or_else(|| run.session.take().filter(|_| !lost));
        self.touched.insert(id.clone());
        let (Some(order), Some(delivery)) = (order, delivery) else { return Ok(done()) };
        if lost {
            self.orders.lost_session(order);
        }
        Ok((Receipt::Applied, self.orders.delivered(order, id, delivery, stored, now_ms)))
    }
}

fn done() -> (Receipt, Vec<Action>) {
    (Receipt::Applied, Vec::new())
}

fn check(delivery: &Delivery) -> Result<(), Refusal> {
    if delivery.note.trim().is_empty() || delivery.note.len() > NOTE_LIMIT {
        return Err(Refusal::BadNote);
    }
    let fits = |check: &crate::Check| {
        !check.what.trim().is_empty() && check.what.len() + check.note.len() <= CHECK_LIMIT
    };
    if delivery.checks.len() > CHECKS_LIMIT || !delivery.checks.iter().all(fits) {
        return Err(Refusal::BadChecks);
    }
    let too_long = |text: &String| text.trim().is_empty() || text.len() > DESCRIPTION_LIMIT;
    if delivery.description.as_ref().is_some_and(too_long) { Err(Refusal::NoDescription) } else { Ok(()) }
}

fn clip(text: &str, limit: usize) -> String {
    let end = (0..=limit.min(text.len())).rev().find(|end| text.is_char_boundary(*end)).unwrap_or_default();
    text.get(..end).unwrap_or_default().to_owned()
}

fn work(run: &Run) -> Work {
    Work {
        run: run.id.clone(),
        session: run.session.clone(),
        text: run.text.clone(),
        expects: run.expects.clone(),
        delivers: run.order.is_some(),
        team: run.team,
    }
}

fn list(kinds: &[FileKind]) -> String {
    kinds.iter().map(ToString::to_string).collect::<Vec<_>>().join("、")
}
