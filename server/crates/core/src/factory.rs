use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    ANSWER_LIMIT, CHECK_LIMIT, CHECKS_LIMIT, Code, Command, CommandKey, Config, DESCRIPTION_LIMIT, Delivery,
    FILES_PER_RUN, File, FileKind, FileName, Fit, FitState, Found, Glance, Machine, MachineId, MainSession,
    Model, NOTE_LIMIT, News, ORDER_LIMIT, Offer, OpenPull, Order, OrderId, OrderKey, PULL_TITLE_LIMIT,
    Person, Pipeline, PipelineId, Placing, Project, Prompt, Question, RUN_LIMIT, RepoId, RunId, SessionId,
    Skill, Spec, Stage, StepId, StepKind, TEXT_LIMIT, Tuning, Verdict, Wait, Write, order::sheet,
    orders::Orders, renew::Load,
};

const AWAY_LIMIT_MS: u64 = 10 * 60 * 1000;
const AWAY: &str = "那台电脑离线超过 10 分钟";
const STEP_LIMIT_MS: u64 = 3 * 60 * 60 * 1000;
const LOOKS: Option<crate::Permission> = Some(crate::Permission::Auto);
const LOOK_LIMIT_MS: u64 = 10 * 60 * 1000;
const LOOKED_TOO_LONG: &str = "工头看了十分钟还没看完。去那台电脑的会话里看看是不是在等人点";
const TOO_LONG: &str = "做了 3 小时还没有交结论";
const ABANDONED: &str = "这个节点不用做了";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Answered { session: SessionId, answer: String },
    Delivered(Delivery),
    Failed { session: Option<SessionId>, reason: String },
    Unfit { reason: String },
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
    #[serde(default)]
    pub permission: Option<crate::Permission>,
    #[serde(flatten)]
    pub kind: RunKind,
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
    #[serde(default)]
    pub model: Option<Model>,
    #[serde(default)]
    pub code: Option<Code>,
    #[serde(default)]
    pub tidied: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RunFlags", into = "RunFlags")]
pub enum RunKind {
    Work,
    Prepare,
    Review,
    Look,
}

impl RunKind {
    pub fn reports(self) -> bool {
        matches!(self, Self::Review | Self::Look)
    }
}

#[derive(Serialize, Deserialize)]
struct RunFlags {
    #[serde(default)]
    prepares: bool,
    #[serde(default)]
    review: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    look: bool,
}

impl TryFrom<RunFlags> for RunKind {
    type Error = &'static str;

    fn try_from(flags: RunFlags) -> Result<Self, Self::Error> {
        match (flags.prepares, flags.review, flags.look) {
            (false, false, false) => Ok(Self::Work),
            (true, false, false) => Ok(Self::Prepare),
            (false, true, false) => Ok(Self::Review),
            (false, false, true) => Ok(Self::Look),
            _ => Err("一次执行只能是一种活"),
        }
    }
}

impl From<RunKind> for RunFlags {
    fn from(kind: RunKind) -> Self {
        Self {
            prepares: kind == RunKind::Prepare,
            review: kind == RunKind::Review,
            look: kind == RunKind::Look,
        }
    }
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
        let stored = self.latest().filter(|file| file.stored).map(|file| file.offer.name.kind());
        let handed_in: BTreeSet<_> = stored.chain(self.code.as_ref().map(|_| FileKind::Code)).collect();
        self.expects.difference(&handed_in).copied().collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub permission: Option<crate::Permission>,
    pub review: bool,
    pub look: Option<OrderId>,
    pub run: RunId,
    pub session: Option<SessionId>,
    pub text: String,
    pub sheet: Option<String>,
    pub expects: BTreeSet<FileKind>,
    pub delivers: bool,
    pub team: bool,
    pub model: Option<Model>,
    pub order: Option<OrderId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub run: RunId,
    pub number: u32,
    pub by: Person,
    pub text: String,
}

pub type StepKey = (PipelineId, StepId);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub machine: MachineId,
    pub text: String,
    pub continues: Option<RunId>,
    pub expects: BTreeSet<FileKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Connected { machine: MachineId, version: Option<String> },
    Disconnected { machine: MachineId },
    Ticked,
    Asked { run: RunId, ask: Ask },
    Attached { run: RunId, machine: MachineId, session: SessionId },
    Prompted { run: RunId, machine: MachineId, prompt: Option<Prompt> },
    Questioned { run: RunId, machine: MachineId, question: Question },
    Heard { run: RunId, machine: MachineId, number: u32 },
    Nudged { run: RunId, machine: MachineId, number: u32 },
    Saw { run: RunId, machine: MachineId },
    Tidied { run: RunId, machine: MachineId },
    Offered { run: RunId, machine: MachineId, offers: Vec<Offer> },
    Stored { run: RunId, machine: MachineId, numbers: Vec<u32> },
    Pushed { run: RunId, machine: MachineId, code: Code },
    Finished { run: RunId, machine: MachineId, outcome: Outcome },
    Configured { config: Result<Config, String>, commit: Option<String> },
    Placed { key: OrderKey, spec: Spec, by: Person, pipeline: Option<PipelineId> },
    Opened { key: OrderKey, order: OrderId },
    PullOpened { order: OrderId, pull: u64, template: String },
    Started { order: OrderId, run: RunId },
    Recorded { order: OrderId, run: RunId },
    Noted { order: OrderId, number: u32 },
    Remarked { order: OrderId, number: u32 },
    Readied { order: OrderId },
    Cancelled { order: OrderId },
    Merged { order: OrderId },
    Checked { seen: BTreeMap<OrderId, crate::Ci> },
    Commanded { order: OrderId, key: CommandKey, by: Person, command: Command, run: RunId },
    WriteFailed { write: Write, reason: String },
    Found { orders: Vec<Found> },
    Surveyed { order: OrderId, pulls: Result<Vec<OpenPull>, String> },
    Jotted { order: OrderId, number: u32 },
    Prepared { machine: MachineId, project: Project },
    Preparing { machine: MachineId, run: RunId },
    Rechecked { machine: MachineId },
    Joined { machine: MachineId },
    Tuned { machine: MachineId, tuning: Tuning },
    Left { machine: MachineId },
    Observed { order: OrderId, generation: u64, observation: Box<crate::Observation> },
    SessionsChanged { sessions: Box<crate::Sessions> },
    ReviewChanged { policy: crate::ReviewPolicy },
    Chosen { step: StepKey, model: Option<Model> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Send { machine: MachineId, work: Work },
    Drop { machine: MachineId, run: RunId },
    Reply { machine: MachineId, reply: Reply },
    Nudge { machine: MachineId, remark: Reply },
    Tidy { machine: MachineId, run: RunId, session: SessionId },
    Start { order: OrderId },
    Prepare { machine: MachineId },
    Renew { machine: MachineId },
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
    pub machines: BTreeSet<MachineId>,
    pub models: BTreeSet<StepKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("评审必须来自本次新开的独立会话")]
    NotIndependent,
    #[error("正式 PR 评审设置已变，请刷新后再改")]
    ReviewChanged,
    #[error("会话设置已变，请刷新后再改")]
    SessionsChanged,
    #[error("启用评审要选 Skill，关闭评审时不能授权合并")]
    BadReview,
    #[error("这一步没有写要交代码，不用推")]
    NoCodeHere,
    #[error("没有这台机器：{0}")]
    UnknownMachine(MachineId),
    #[error("工厂里没有这个项目：{0}")]
    UnknownRepo(RepoId),
    #[error("{0} 已经在工厂里了")]
    RepeatedRepo(RepoId),
    #[error("{0} 还有 {1} 张订单没做完，先做完或者撤销再移除")]
    StillOpen(RepoId, usize),
    #[error("这件事要写明是哪个项目")]
    WhichRepo,
    #[error("已经有一台叫 {0} 的机器了")]
    RepeatedMachine(MachineId),
    #[error("机器名 {0} 太常见，正常的内容也会被拦下。改成带数字或连字符的，比如 {0}-7")]
    PlainMachine(MachineId),
    #[error("{0} 手上还有 {1} 张在做，先暂停接活，等它做完再移除")]
    StillWorking(MachineId, usize),
    #[error("机器的设置不对：要限就至少让它做 1 张，至少接一条流水线")]
    BadTuning,
    #[error("模型没选对，重新选一次")]
    BadModel,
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
    #[error("现在没有工头，自己选一条流水线")]
    NoForeman,
    #[error("要说什么不能空着")]
    NothingSaid,
    #[error(
        "先别交。下单以后又说了这些：\n\n{0}\n\n照着做完再交，和原来的要求冲突时以这些为准。都做到了就直接再交一次"
    )]
    Unheard(String),
    #[error("说明不能空着，最多 {NOTE_LIMIT} 字节")]
    BadNote,
    #[error("检查结果最多 {CHECKS_LIMIT} 项，每项最多 {CHECK_LIMIT} 字节，要写清查了什么")]
    BadChecks,
    #[error("还没有 PR 说明，在 pull 里写一份，最多 {DESCRIPTION_LIMIT} 字节")]
    NoDescription,
    #[error("PR 说明里没有单独一行「Closes {0}」。加在模板允许的地方，把项目自己的检查再跑一遍，再交")]
    Unlinked(OrderId),
    #[error("PR 标题只写一行，最多 {PULL_TITLE_LIMIT} 个字")]
    BadTitle,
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
    #[error("选一个，或者自己写一句")]
    NoAnswer,
    #[error("问题不能空着，最多 {NOTE_LIMIT} 字节。选项最多 6 个，每个写一句话，不能重复")]
    BadQuestion,
    #[error("这件活没有下单的人可以问。缺什么写进结论里交")]
    NobodyToAsk,
    #[error("上一个问题还没答。现在结束这一轮，答案来了会发给你，照着做完再问下一个")]
    StillAsking,
    #[error("问下单人的事还没听到答案，不能交。现在结束这一轮，答案来了会发给你，照着做完再交")]
    Unanswered,
}

const PREPARE_LIMIT_MS: u64 = 60 * 60 * 1000;
const PREPARE_TOO_LONG: &str = "一个小时还没查完。去那台电脑的会话里看看卡在哪，再查一次";
const PREPARE: &str = "这台电脑要开始给这个项目干活。照下面装好、查齐，这次不用改代码。";
const PREPARED: &str = "---\n\n- 只装上面写到的。要管理员权限、要登录、要花钱的不装，写进缺什么。\n\
- 仓库里的文件不改，也不提交。\n\
- 查完调用 deliver。都齐了 verdict 写 passed，缺东西写 rejected。\n\
- checks 里每样工具一条，写清现在是什么版本，缺的写要什么、怎么装。note 用一两句话说缺什么，写给要去装的人看。";

type Change = Result<(Receipt, Vec<Action>), Refusal>;

#[derive(Debug)]
pub struct Factory {
    pub(crate) sessions: Box<crate::Sessions>,
    pub(crate) review: crate::ReviewPolicy,
    machines: BTreeMap<MachineId, Machine>,
    models: BTreeMap<StepKey, Model>,
    projects: Option<BTreeMap<MachineId, Project>>,
    prepare: Option<Skill>,
    fits: BTreeMap<MachineId, Fit>,
    refitted: bool,
    online: BTreeSet<MachineId>,
    reserved: Option<MachineId>,
    tidying: BTreeSet<(MachineId, SessionId)>,
    away_since: BTreeMap<MachineId, u64>,
    elsewhere: BTreeMap<MachineId, usize>,
    config: Option<Result<Config, String>>,
    commit: Option<String>,
    runs: BTreeMap<RunId, Run>,
    sequence: Vec<RunId>,
    orders: Orders,
    touched: BTreeSet<RunId>,
    retuned: BTreeSet<MachineId>,
    rechosen: BTreeSet<StepKey>,
}

#[derive(Debug, Default)]
pub struct Kept {
    pub orders: Vec<Order>,
    pub placing: Vec<Placing>,
    pub runs: Vec<Run>,
    pub machines: Vec<Machine>,
    pub models: Vec<(StepKey, Model)>,
}

impl Factory {
    pub fn new(machines: impl IntoIterator<Item = MachineId>) -> Self {
        Self {
            machines: machines.into_iter().map(|id| (id.clone(), Machine::new(id))).collect(),
            sessions: Box::default(),
            review: crate::ReviewPolicy::default(),
            models: BTreeMap::new(),
            projects: None,
            prepare: None,
            fits: BTreeMap::new(),
            refitted: false,
            online: BTreeSet::new(),
            reserved: None,
            tidying: BTreeSet::new(),
            away_since: BTreeMap::new(),
            elsewhere: BTreeMap::new(),
            config: None,
            commit: None,
            runs: BTreeMap::new(),
            sequence: Vec::new(),
            orders: Orders::default(),
            touched: BTreeSet::new(),
            retuned: BTreeSet::new(),
            rechosen: BTreeSet::new(),
        }
    }

    pub fn needs_the_project(&mut self) {
        self.projects = Some(BTreeMap::new());
    }

    pub fn project(&self, machine: &MachineId) -> Option<&Project> {
        self.projects.as_ref()?.get(machine)
    }

    fn is_ready(&self, machine: &MachineId) -> bool {
        let there = self.projects.is_none() || self.project(machine) == Some(&Project::Ready);
        there && self.is_fit(machine)
    }

    fn is_fit(&self, machine: &MachineId) -> bool {
        let Some(prepare) = &self.prepare else { return true };
        let known = self.fits.get(machine).filter(|fit| fit.skill == prepare.text);
        known.is_some_and(|fit| matches!(fit.state, FitState::Fit { .. }))
    }

    pub fn fit(&self, machine: &MachineId) -> Option<&Fit> {
        let prepare = self.prepare.as_ref()?;
        self.fits.get(machine).filter(|fit| fit.skill == prepare.text)
    }

    pub(crate) fn fits(&self) -> &BTreeMap<MachineId, Fit> {
        &self.fits
    }

    pub(crate) fn recall_fits(&mut self, fits: BTreeMap<MachineId, Fit>) {
        self.fits = fits;
    }

    pub(crate) fn take_refitted(&mut self) -> bool {
        std::mem::take(&mut self.refitted)
    }

    pub(crate) fn unprepared(&self) -> Vec<MachineId> {
        let Some(prepare) = &self.prepare else { return Vec::new() };
        let there = |id: &MachineId| self.project(id) == Some(&Project::Ready) && self.is_at_hand(id);
        let known = |id: &MachineId| self.fits.get(id).is_some_and(|fit| fit.skill == prepare.text);
        let machines = self.machines.values().filter(|machine| machine.tuning.enabled);
        machines.map(|machine| &machine.id).filter(|id| there(id) && !known(id)).cloned().collect()
    }

    pub fn restore(&mut self, kept: Kept, now_ms: u64) -> Vec<Action> {
        let Kept { orders, placing, runs, machines, models } = kept;
        self.sequence = runs.iter().map(|run| run.id.clone()).collect();
        self.runs = runs.into_iter().map(|run| (run.id.clone(), run)).collect();
        let known: BTreeSet<_> = machines.iter().map(|machine| machine.id.clone()).collect();
        self.retuned = self.machines.keys().filter(|id| !known.contains(*id)).cloned().collect();
        self.machines.extend(machines.into_iter().map(|machine| (machine.id.clone(), machine)));
        self.models = models.into_iter().collect();
        self.away_since = self.machines.keys().map(|machine| (machine.clone(), now_ms)).collect();
        self.orders.restore(orders, placing)
    }

    pub fn run(&self, id: &RunId) -> Option<&Run> {
        self.runs.get(id)
    }

    pub(crate) fn knows(&self, id: &RunId) -> bool {
        self.runs.contains_key(id)
            || self.orders().any(|order| order.attempts.iter().any(|attempt| attempt.run == *id))
    }

    pub(crate) fn on(&self, machine: &MachineId) -> impl Iterator<Item = OrderId> {
        let theirs = self.runs().filter(move |run| run.machine == *machine && run.state.is_open());
        theirs.filter_map(|run| run.order)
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

    pub fn unfinished(&self) -> usize {
        let alone = self.runs.values().filter(|run| run.order.is_none() && run.state.is_open());
        self.orders.unfinished() + alone.count()
    }

    pub fn placing(&self, key: &OrderKey) -> Option<&Placing> {
        self.orders.placing(key)
    }

    pub fn config(&self) -> Option<&Result<Config, String>> {
        self.config.as_ref()
    }

    pub fn commit(&self) -> Option<&str> {
        self.commit.as_deref()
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

    pub fn machines(&self) -> impl Iterator<Item = (&Machine, bool)> {
        self.machines.values().map(|machine| (machine, self.online.contains(&machine.id)))
    }

    pub fn machine(&self, id: &MachineId) -> Option<&Machine> {
        self.machines.get(id)
    }

    pub fn sessions(&self) -> &crate::Sessions {
        &self.sessions
    }

    pub fn review_policy(&self) -> &crate::ReviewPolicy {
        &self.review
    }

    pub fn models(&self) -> &BTreeMap<StepKey, Model> {
        &self.models
    }

    pub fn take_changes(&mut self) -> Changes {
        let touched = self.orders.take_touched();
        let runs = std::mem::take(&mut self.touched);
        let machines = std::mem::take(&mut self.retuned);
        let models = std::mem::take(&mut self.rechosen);
        Changes {
            orders: touched.orders,
            placing: touched.placing,
            runs,
            news: touched.news,
            machines,
            models,
        }
    }

    pub fn apply(&mut self, event: Event, now_ms: u64) -> Change {
        let (receipt, mut actions) = self.advance(event, now_ms)?;
        actions.extend(self.unprepared().into_iter().map(|machine| Action::Prepare { machine }));
        actions.extend(self.ready().into_iter().map(|order| Action::Start { order }));
        Ok((receipt, actions))
    }

    pub(crate) fn advance(&mut self, event: Event, now_ms: u64) -> Change {
        let (receipt, mut actions) = self.change(event, now_ms)?;
        actions.extend(self.orders.release(self.foreman().is_some(), now_ms));
        actions.extend(self.abandon(now_ms));
        actions.extend(self.tidy());
        Ok((receipt, actions))
    }

    pub(crate) fn ready(&self) -> Vec<OrderId> {
        self.orders.queued().into_iter().filter(|id| self.machine_for(*id).is_some()).collect()
    }

    pub(crate) fn loads(&self) -> BTreeMap<MachineId, usize> {
        let mut loads = BTreeMap::new();
        for run in self.runs.values().filter(|run| run.order.is_some() && run.state.is_open()) {
            *loads.entry(run.machine.clone()).or_default() += 1;
        }
        loads
    }

    pub(crate) fn share(&mut self, elsewhere: BTreeMap<MachineId, usize>) {
        self.elsewhere = elsewhere;
    }

    pub(crate) fn reserve(&mut self, machine: Option<&MachineId>) {
        self.reserved = machine.cloned();
    }

    fn is_reserved(&self, machine: &MachineId) -> bool {
        self.reserved.as_ref() == Some(machine)
    }

    fn is_at_hand(&self, machine: &MachineId) -> bool {
        self.online.contains(machine) && !self.is_reserved(machine)
    }

    pub(crate) fn load(&self, machine: &MachineId) -> Load {
        let open = self.runs.values().filter(|run| run.machine == *machine && run.state.is_open()).count();
        let mine = |run: &RunId| self.runs.get(run).is_some_and(|run| run.machine == *machine);
        let waits_for_people = self.orders().any(|order| {
            let Stage::Working { run, held, asked, .. } = &order.stage else { return false };
            (held.is_some() || asked.is_some()) && mine(run)
        });
        Load { open, waits_for_people }
    }

    pub(crate) fn busy(&self, machine: &MachineId) -> usize {
        let theirs = self.runs.values().filter(|run| run.machine == *machine && run.kind != RunKind::Prepare);
        theirs.filter(|run| run.state.is_open()).count()
    }

    fn change_sessions(&mut self, mut sessions: crate::Sessions) -> Change {
        if sessions.revision != self.sessions.revision {
            return Err(Refusal::SessionsChanged);
        }
        if sessions.by.is_none()
            || [&sessions.development, &sessions.review]
                .iter()
                .any(|profile| profile.model.as_ref().is_some_and(|model| !model.is_sound()))
        {
            return Err(Refusal::BadModel);
        }
        sessions.revision += 1;
        *self.sessions = sessions;
        self.refitted = true;
        Ok(done())
    }

    fn change(&mut self, event: Event, now_ms: u64) -> Change {
        match event {
            Event::Connected { machine, version } => self.connect(machine, version),
            Event::Disconnected { machine } => {
                self.online.remove(&machine);
                self.tidying.retain(|(known, _)| *known != machine);
                if let Some(projects) = &mut self.projects {
                    projects.remove(&machine);
                }
                if let Some(known) = self.machines.get_mut(&machine) {
                    known.seen_at_ms = Some(now_ms);
                    self.retuned.insert(machine.clone());
                    self.away_since.insert(machine, now_ms);
                }
                Ok(done())
            }
            Event::Ticked => {
                self.tick(now_ms);
                Ok(done())
            }
            Event::Asked { run, ask } => self.ask(run, ask, now_ms),
            Event::Attached { run, machine, session } => self.attach(&run, &machine, session),
            Event::Prompted { run, machine, prompt } => {
                self.about(&run, &machine, |orders, order, run| orders.prompted(order, run, prompt, now_ms))
            }
            Event::Questioned { run, machine, question } => self.question(&run, &machine, question, now_ms),
            Event::Heard { run, machine, number } => {
                self.about(&run, &machine, |orders, order, run| orders.heard(order, run, number))
            }
            Event::Nudged { run, machine, number } => {
                self.about(&run, &machine, |orders, order, run| orders.nudged(order, run, number))
            }
            Event::Saw { run, machine } => self.about(&run, &machine, Orders::saw),
            Event::Tidied { run, machine } => self.tidied(&run, &machine),
            Event::Offered { run, machine, offers } => self.offer(&run, &machine, offers),
            Event::Stored { run, machine, numbers } => self.store(&run, &machine, &numbers),
            Event::Pushed { run, machine, code } => self.pushed(&run, &machine, code, now_ms),
            Event::Finished { run, machine, outcome } => self.finish(&run, &machine, outcome, now_ms),
            Event::Configured { config, commit } => {
                if let Ok(config) = &config {
                    self.prepare.clone_from(&config.prepare);
                }
                (self.config, self.commit) = (Some(config), commit);
                Ok(done())
            }
            Event::Placed { key, spec, by, pipeline } => self.place(key, spec, by, pipeline.as_ref()),
            Event::Opened { key, order } => Ok(self.orders.opened(&key, order, now_ms)),
            Event::PullOpened { order, pull, template } => {
                self.orders.pull_opened(order, pull, template, now_ms)
            }
            Event::Started { order, run } => self.start(order, run, now_ms),
            Event::Recorded { order, run } => self.orders.recorded(order, &run, now_ms),
            Event::Noted { order, number } => {
                self.orders.noted(order, number);
                Ok(done())
            }
            Event::Remarked { order, number } => {
                self.orders.wrote_down(order, number);
                Ok(done())
            }
            Event::Readied { order } => self.orders.readied(order, now_ms),
            Event::Merged { order } => self.orders.merged(order, now_ms),
            Event::Checked { seen } => Ok(self.orders.checked(seen)),
            Event::Cancelled { order } => self.orders.cancelled(order, now_ms),
            Event::Commanded { order, key, by, command, run } => {
                self.command(order, key, &by, &command, &run, now_ms)
            }
            Event::WriteFailed { write, reason } => self.orders.write_failed(&write, reason, now_ms),
            Event::Found { orders } => Ok(self.orders.found(orders, now_ms)),
            Event::Surveyed { order, pulls } => Ok(self.orders.surveyed(order, pulls, now_ms)),
            Event::Jotted { order, number } => {
                self.orders.jotted(order, number);
                Ok(done())
            }
            Event::Prepared { machine, project } => {
                if !self.machines.contains_key(&machine) {
                    return Err(Refusal::UnknownMachine(machine));
                }
                if let Some(projects) = &mut self.projects {
                    projects.insert(machine.clone(), project);
                    self.retuned.insert(machine);
                }
                Ok(done())
            }
            Event::Preparing { machine, run } => self.start_preparing(machine, run, now_ms),
            Event::Rechecked { machine } => self.recheck(machine),
            Event::Joined { machine } => self.join(machine, now_ms),
            Event::Tuned { machine, tuning } => self.tune(machine, tuning),
            Event::Left { machine } => self.leave(machine),
            Event::Observed { order, generation, observation } => {
                self.orders.observed(order, generation, *observation, now_ms)
            }
            Event::SessionsChanged { sessions } => self.change_sessions(*sessions),
            Event::ReviewChanged { policy } => self.change_review(policy, now_ms),
            Event::Chosen { step, model } => self.choose(step, model),
        }
    }

    fn about(
        &mut self,
        run: &RunId,
        machine: &MachineId,
        tell: impl FnOnce(&mut Orders, OrderId, &RunId) -> Receipt,
    ) -> Change {
        let order = self.mine(run, machine)?.order;
        let told = order.map(|order| tell(&mut self.orders, order, run));
        Ok((told.unwrap_or(Receipt::AlreadyDone), Vec::new()))
    }

    fn command(
        &mut self,
        order: OrderId,
        key: CommandKey,
        by: &Person,
        command: &Command,
        run: &RunId,
        now_ms: u64,
    ) -> Change {
        if let Command::Hand { to, now } = *command {
            return self.hand_over(order, key, by, (to, now), run, now_ms);
        }
        let route = self.route(command)?;
        let answers = matches!(command, Command::Answer { .. });
        let now = matches!(command, Command::Say { now: true, .. });
        let hearing = self.hearing(order).filter(|_| now).map(|run| run.id.clone());
        let starts = matches!(command, Command::Start { .. });
        let (receipt, mut actions) = self.orders.command(order, key, by, command, run, now_ms)?;
        if starts && receipt == Receipt::Applied {
            actions.extend(self.orders.started_anyway(order, by, route));
        }
        if let Some(run) = hearing.filter(|_| receipt == Receipt::Applied) {
            self.orders.urge(order, &run);
            actions.extend(self.runs.get(&run).into_iter().flat_map(|run| self.nudges(run)));
        }
        if answers && receipt == Receipt::Applied {
            let theirs = self.runs.values().filter(|run| run.order == Some(order));
            actions.extend(theirs.flat_map(|run| self.replies(run)));
        }
        Ok((receipt, actions))
    }

    fn route(&self, command: &Command) -> Result<Option<(Pipeline, Option<String>)>, Refusal> {
        let Command::Start { pipeline: Some(id) } = command else { return Ok(None) };
        let config = self.config.as_ref().and_then(|config| config.as_ref().ok()).ok_or(Refusal::NoConfig)?;
        let found = config.find(id).ok_or_else(|| Refusal::UnknownPipeline(id.clone()))?;
        Ok(Some((found.clone(), self.commit.clone())))
    }

    fn hand_over(
        &mut self,
        order: OrderId,
        key: CommandKey,
        by: &Person,
        (to, now): (OrderId, bool),
        run: &RunId,
        now_ms: u64,
    ) -> Change {
        let fresh = self.orders.get(order).ok_or(Refusal::UnknownOrder(order))?;
        let told =
            (!fresh.commands.contains(&key)).then(|| self.orders.handing(order, to, now)).transpose()?;
        let command = Command::Hand { to, now };
        let (receipt, mut actions) = self.orders.command(order, key.clone(), by, &command, run, now_ms)?;
        if let Some(told) = told.filter(|_| receipt == Receipt::Applied) {
            actions.extend(self.command(to, key, by, &told, run, now_ms)?.1);
        }
        Ok((receipt, actions))
    }

    fn change_review(&mut self, mut policy: crate::ReviewPolicy, now_ms: u64) -> Change {
        if policy.revision != self.review.revision {
            return Err(Refusal::ReviewChanged);
        }
        if policy.by.is_none()
            || (policy.enabled && policy.skill.is_none())
            || (!policy.enabled && policy.auto_merge)
        {
            return Err(Refusal::BadReview);
        }
        policy.revision += 1;
        self.orders.revoke_merges(now_ms);
        self.review = policy;
        self.refitted = true;
        Ok(done())
    }

    fn question(&mut self, id: &RunId, machine: &MachineId, question: Question, now_ms: u64) -> Change {
        let order = self.open_run(id, machine)?.order.ok_or(Refusal::NobodyToAsk)?;
        if !question.is_sound() {
            return Err(Refusal::BadQuestion);
        }
        Ok((self.orders.questioned(order, id, question, now_ms)?, Vec::new()))
    }

    fn recheck(&mut self, machine: MachineId) -> Change {
        if !self.machines.contains_key(&machine) {
            return Err(Refusal::UnknownMachine(machine));
        }
        if self.fit(&machine).is_none_or(|fit| matches!(fit.state, FitState::Checking { .. })) {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        self.fits.remove(&machine);
        self.refitted = true;
        Ok(done())
    }

    fn start_preparing(&mut self, machine: MachineId, run: RunId, now_ms: u64) -> Change {
        let (Some(prepare), true) = (&self.prepare, self.unprepared().contains(&machine)) else {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        };
        let skill = prepare.text.clone();
        let started = Run {
            id: run.clone(),
            machine: machine.clone(),
            order: None,
            team: false,
            text: format!("{PREPARE}\n\n{skill}\n\n{PREPARED}"),
            session: None,
            expects: BTreeSet::new(),
            files: Vec::new(),
            asked_at_ms: now_ms,
            state: RunState::Sent,
            model: self.machines.get(&machine).and_then(|machine| machine.tuning.model.clone()),
            code: None,
            permission: None,
            kind: RunKind::Prepare,
            tidied: false,
        };
        let send = Action::Send { machine: machine.clone(), work: work(&started) };
        self.add(started)?;
        let state = FitState::Checking { run, since_ms: now_ms };
        self.fits.insert(machine, Fit { skill, state, checks: Vec::new() });
        self.refitted = true;
        Ok((Receipt::Applied, vec![send]))
    }

    fn prepared(&mut self, run: &RunId, machine: &MachineId, delivery: Delivery, now_ms: u64) {
        let Some(fit) = self.fits.get_mut(machine) else { return };
        if !matches!(&fit.state, FitState::Checking { run: current, .. } if current == run) {
            return;
        }
        fit.state = if delivery.verdict == Verdict::Passed {
            FitState::Fit { at_ms: now_ms }
        } else {
            FitState::Lacking { at_ms: now_ms, note: delivery.note }
        };
        fit.checks = delivery.checks;
        self.refitted = true;
    }

    fn join(&mut self, machine: MachineId, now_ms: u64) -> Change {
        if self.machines.contains_key(&machine) {
            return Err(Refusal::RepeatedMachine(machine));
        }
        if machine.as_str().bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return Err(Refusal::PlainMachine(machine));
        }
        self.retuned.insert(machine.clone());
        self.away_since.insert(machine.clone(), now_ms);
        self.machines.insert(machine.clone(), Machine::new(machine));
        Ok(done())
    }

    fn tune(&mut self, machine: MachineId, tuning: Tuning) -> Change {
        if !tuning.is_sound() {
            return Err(Refusal::BadTuning);
        }
        let Some(known) = self.machines.get_mut(&machine) else {
            return Err(Refusal::UnknownMachine(machine));
        };
        let alone = tuning.foreman;
        known.tuning = tuning;
        self.retuned.insert(machine.clone());
        let others =
            self.machines.values_mut().filter(|other| alone && other.tuning.foreman && other.id != machine);
        for other in others {
            other.tuning.foreman = false;
            self.retuned.insert(other.id.clone());
        }
        Ok(done())
    }

    fn leave(&mut self, machine: MachineId) -> Change {
        if !self.machines.contains_key(&machine) {
            return Err(Refusal::UnknownMachine(machine));
        }
        let busy = self.busy(&machine);
        if busy > 0 {
            return Err(Refusal::StillWorking(machine, busy));
        }
        self.machines.remove(&machine);
        self.online.remove(&machine);
        self.away_since.remove(&machine);
        self.orders.lost_machine(&machine);
        self.refitted |= self.fits.remove(&machine).is_some();
        self.retuned.insert(machine);
        Ok(done())
    }

    fn choose(&mut self, step: StepKey, model: Option<Model>) -> Change {
        if model.as_ref().is_some_and(|model| !model.is_sound()) {
            return Err(Refusal::BadModel);
        }
        if self.models.get(&step) == model.as_ref() {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        self.rechosen.insert(step.clone());
        match model {
            Some(model) => self.models.insert(step, model),
            None => self.models.remove(&step),
        };
        Ok(done())
    }

    fn model_for(
        &self,
        machine: &MachineId,
        pipeline: &PipelineId,
        step: &StepId,
        profile: &crate::Profile,
    ) -> Option<Model> {
        let chosen = self.models.get(&(pipeline.clone(), step.clone()));
        let usual = || self.machines.get(machine).and_then(|machine| machine.tuning.model.as_ref());
        chosen.or(profile.model.as_ref()).or_else(usual).cloned()
    }

    fn connect(&mut self, machine: MachineId, version: Option<String>) -> Change {
        let Some(known) = self.machines.get_mut(&machine) else {
            return Err(Refusal::UnknownMachine(machine));
        };
        if known.version != version {
            known.version = version;
            self.retuned.insert(machine.clone());
        }
        let mut actions = Vec::new();
        for id in &self.sequence {
            let Some(run) = self.runs.get_mut(id) else { continue };
            if run.machine == machine && run.state.is_open() {
                if !known.allows(run.permission) || run.kind.reports() && !known.supports_review() {
                    continue;
                }
                if run.state == RunState::Waiting {
                    run.state = RunState::Sent;
                    self.touched.insert(id.clone());
                }
                actions.push(Action::Send { machine: machine.clone(), work: work(run) });
            }
        }
        let theirs = self.runs().filter(|run| run.machine == machine);
        actions.extend(theirs.flat_map(|run| self.replies(run).into_iter().chain(self.nudges(run))));
        self.away_since.remove(&machine);
        self.online.insert(machine);
        Ok((Receipt::Applied, actions))
    }

    pub fn hearing(&self, id: OrderId) -> Option<&Run> {
        let Stage::Working { run, asked: None, .. } = &self.orders.get(id)?.stage else { return None };
        let run = self.runs.get(run).filter(|run| !run.team && run.session.is_some())?;
        let able = self.machines.get(&run.machine).is_some_and(Machine::hears_remarks);
        (able && self.online.contains(&run.machine)).then_some(run)
    }

    fn nudges(&self, run: &Run) -> Vec<Action> {
        let order = run.order.filter(|_| run.state.is_open()).and_then(|id| self.orders.get(id));
        let remarks = order.into_iter().flat_map(|order| &order.remarks);
        let urgent = remarks.filter(|remark| !remark.seen && remark.urgent.as_ref() == Some(&run.id));
        let nudges = urgent.map(|remark| Action::Nudge {
            machine: run.machine.clone(),
            remark: Reply {
                run: run.id.clone(),
                number: remark.number,
                by: remark.by.clone(),
                text: remark.text.clone(),
            },
        });
        nudges.collect()
    }

    fn replies(&self, run: &Run) -> Vec<Action> {
        let order = run.order.filter(|_| run.state.is_open()).and_then(|id| self.orders.get(id));
        let answers = order.into_iter().flat_map(|order| &order.answers);
        let unheard = answers.filter(|answer| answer.run == run.id && !answer.heard);
        let replies = unheard.map(|answer| Action::Reply {
            machine: run.machine.clone(),
            reply: Reply {
                run: run.id.clone(),
                number: answer.number,
                by: answer.by.clone(),
                text: answer.text.clone(),
            },
        });
        replies.collect()
    }

    fn is_over(&self, run: &Run) -> bool {
        let Some(id) = run.order else {
            let mut later = self.runs().skip_while(|known| known.id != run.id);
            return run.kind == RunKind::Prepare
                && later.any(|known| {
                    let checked = matches!(known.state, RunState::Delivered { .. });
                    known.kind == RunKind::Prepare && known.machine == run.machine && checked
                });
        };
        let stage = self.orders.get(id).map(|order| &order.stage);
        matches!(stage, Some(Stage::Merged | Stage::Cancelled))
    }

    fn tidy(&mut self) -> Vec<Action> {
        let left: Vec<_> = self
            .runs()
            .filter(|run| !run.tidied && !run.state.is_open() && self.online.contains(&run.machine))
            .filter_map(|run| Some((run, run.session.clone()?)))
            .filter(|(run, session)| !self.tidying.contains(&(run.machine.clone(), session.clone())))
            .filter(|(run, _)| self.is_over(run))
            .map(|(run, session)| (run.machine.clone(), run.id.clone(), session))
            .collect();
        let fresh = left
            .into_iter()
            .filter(|(machine, _, session)| self.tidying.insert((machine.clone(), session.clone())));
        fresh.map(|(machine, run, session)| Action::Tidy { machine, run, session }).collect()
    }

    fn tidied(&mut self, id: &RunId, machine: &MachineId) -> Change {
        let session = self.mine(id, machine)?.session.clone();
        let theirs = |run: &&mut Run| run.machine == *machine && run.session == session && !run.tidied;
        let mut receipt = Receipt::AlreadyDone;
        for run in self.runs.values_mut().filter(theirs) {
            run.tidied = true;
            self.touched.insert(run.id.clone());
            receipt = Receipt::Applied;
        }
        Ok((receipt, Vec::new()))
    }

    fn is_waiting_for_an_answer(&self, order: OrderId) -> bool {
        let stage = self.orders.get(order).map(|order| &order.stage);
        matches!(stage, Some(Stage::Working { asked: Some(_), .. }))
    }

    fn tick(&mut self, now_ms: u64) {
        for fit in self.fits.values_mut() {
            if let FitState::Checking { since_ms, .. } = fit.state
                && now_ms.saturating_sub(since_ms) >= PREPARE_LIMIT_MS
            {
                fit.state = FitState::Lacking { at_ms: now_ms, note: PREPARE_TOO_LONG.to_owned() };
                self.refitted = true;
            }
        }
        let away = |machine: &MachineId| {
            self.away_since.get(machine).is_some_and(|since| now_ms.saturating_sub(*since) >= AWAY_LIMIT_MS)
        };
        let stuck: Vec<_> = self
            .runs
            .values()
            .filter(|run| run.state.is_open() && away(&run.machine))
            .filter_map(|run| run.order)
            .filter(|order| !self.is_waiting_for_an_answer(*order))
            .collect();
        for order in stuck {
            self.orders.overdue(order, AWAY, now_ms);
        }
        let late: Vec<_> = self
            .orders()
            .filter_map(|order| {
                let crate::Phase::Working { since_ms, .. } = order.formal()?.phase else { return None };
                (now_ms.saturating_sub(since_ms) >= STEP_LIMIT_MS).then_some(order.id)
            })
            .collect();
        let staring = |order: &&Order| {
            order.gazed_since().is_some_and(|since_ms| now_ms.saturating_sub(since_ms) >= LOOK_LIMIT_MS)
        };
        let staring: Vec<_> = self.orders().filter(staring).map(|order| order.id).collect();
        for id in staring {
            self.orders.overdue(id, LOOKED_TOO_LONG, now_ms);
        }
        for id in late {
            self.orders.overdue(id, TOO_LONG, now_ms);
        }
        let too_long: Vec<_> = self
            .orders()
            .filter(|order| matches!(order.stage, Stage::Working { since_ms, held: None, asked: None, .. } if now_ms.saturating_sub(since_ms) >= STEP_LIMIT_MS))
            .map(|order| order.id)
            .collect();
        for order in too_long {
            self.orders.overdue(order, TOO_LONG, now_ms);
        }
    }

    fn abandon(&mut self, now_ms: u64) -> Vec<Action> {
        let mut dropped = Vec::new();
        for run in self.runs.values_mut().filter(|run| run.state.is_open()) {
            let still = if run.kind == RunKind::Prepare {
                let fit = self.fits.get(&run.machine);
                fit.is_some_and(
                    |fit| matches!(&fit.state, FitState::Checking { run: current, .. } if *current == run.id),
                )
            } else {
                let Some(order) = run.order.and_then(|id| self.orders.get(id)) else { continue };
                order.reviewer() == Some(&run.id)
                    || order.looker() == Some(&run.id)
                    || matches!(&order.stage, Stage::Working { run: current, .. } if *current == run.id)
            };
            if !still {
                run.state = RunState::Failed { at_ms: now_ms, reason: ABANDONED.to_owned() };
                self.touched.insert(run.id.clone());
                dropped.push(Action::Drop { machine: run.machine.clone(), run: run.id.clone() });
            }
        }
        dropped
    }

    pub fn foreman(&self) -> Option<&Machine> {
        self.machines.values().find(|machine| machine.tuning.foreman)
    }

    fn foreman_at_hand(&self) -> Option<&Machine> {
        let there = |machine: &&Machine| {
            let project = self.projects.is_none() || self.project(&machine.id) == Some(&Project::Ready);
            project && self.is_at_hand(&machine.id) && machine.allows(LOOKS)
        };
        self.foreman().filter(there)
    }

    pub fn survey(&self) -> Option<OrderId> {
        let next = self.orders.looking()?;
        let waits = next.look.as_ref().is_some_and(|look| look.glance == Glance::Survey);
        self.foreman_at_hand().filter(|_| waits).map(|_| next.id)
    }

    fn machine_for(&self, id: OrderId) -> Option<MachineId> {
        let order = self.orders.get(id)?;
        if order.is_up_for_a_look() {
            return self.foreman_at_hand().map(|machine| machine.id.clone());
        }
        let taken = |machine: &MachineId| {
            let theirs = self.runs.values().filter(|run| run.machine == *machine && run.order.is_some());
            let here = theirs.filter(|run| run.state.is_open()).count();
            here + self.elsewhere.get(machine).copied().unwrap_or_default()
        };
        let free = self.machines.values().filter(|machine| {
            let ready = (order.main.is_some() && order.review_queue().is_none()) || machine.tuning.enabled;
            ready
                && suits(machine, order)
                && self.is_at_hand(&machine.id)
                && self.is_ready(&machine.id)
                && machine.tuning.has_room(taken(&machine.id))
        });
        free.map(|machine| &machine.id).min_by_key(|machine| taken(machine)).cloned()
    }

    pub fn wait(&self, order: &Order) -> Option<Wait> {
        if order.stage == Stage::Looking && order.looker().is_none() {
            let foreman = self.foreman()?;
            return Some(match self.foreman_at_hand() {
                Some(_) => Wait::Busy,
                None if self.is_reserved(&foreman.id) => Wait::Renewing,
                None if !self.online.contains(&foreman.id) => Wait::Away,
                None if !foreman.allows(LOOKS) => Wait::NeedsPlugin,
                None => Wait::Unready,
            });
        }
        if order.paused || !matches!(order.stage, Stage::Queued { .. }) {
            return None;
        }
        if self.machines.is_empty() {
            return Some(Wait::NoMachine);
        }
        let mut suitable: Vec<_> =
            self.machines.values().filter(|machine| takes_development(machine, order)).collect();
        if suitable.is_empty() {
            return Some(Wait::NotTaken);
        }
        let permission = order.sessions.development.override_for(false);
        if permission == Some(crate::Permission::BypassPermissions)
            && !suitable.iter().any(|machine| machine.tuning.full_access)
        {
            return Some(Wait::NeedsPermission);
        }
        suitable.retain(|machine| machine.allows(permission));
        if suitable.is_empty() {
            return Some(Wait::NeedsPlugin);
        }
        suitable.retain(|machine| order.main.is_some() || machine.tuning.enabled);
        if suitable.is_empty() {
            return Some(Wait::Paused);
        }
        if suitable.iter().all(|machine| self.is_reserved(&machine.id)) {
            return Some(Wait::Renewing);
        }
        suitable.retain(|machine| self.online.contains(&machine.id));
        if suitable.is_empty() {
            return Some(Wait::Away);
        }
        let ready = suitable.iter().any(|machine| self.is_ready(&machine.id));
        Some(if ready { Wait::Busy } else { Wait::Unready })
    }

    fn unfit(&mut self, id: &RunId, machine: &MachineId, reason: &str, now_ms: u64) -> Change {
        let run = self.mine(id, machine)?;
        let name = run.model.as_ref().map_or("默认的模型", |model| &model.name).to_owned();
        let order = run.order;
        run.state = RunState::Failed { at_ms: now_ms, reason: reason.to_owned() };
        self.touched.insert(id.clone());
        let Some(order) = order else { return Ok(done()) };
        self.orders.unfit(order, id, machine);
        let known = self.orders.get(order);
        let another = known.is_some_and(|order| self.machines.values().any(|machine| suits(machine, order)));
        if !another {
            let reason = format!("没有机器能用「{name}」。{machine} 上{reason}。换一个模型，或者过会儿重试");
            self.orders.stuck(order, reason, now_ms);
        }
        Ok(done())
    }

    fn place(&mut self, key: OrderKey, spec: Spec, by: Person, pipeline: Option<&PipelineId>) -> Change {
        if let Some(settled) = self.orders.again(&key, &spec, pipeline) {
            return settled;
        }
        let config = match &self.config {
            None => return Err(Refusal::NoConfig),
            Some(Err(problem)) => return Err(Refusal::BadConfig(problem.clone())),
            Some(Ok(config)) => config,
        };
        let look = self.foreman().map(|_| pipeline.is_none());
        let found = match pipeline {
            Some(id) => config.find(id).ok_or_else(|| Refusal::UnknownPipeline(id.clone()))?,
            None => config.pipelines.first().filter(|_| look.is_some()).ok_or(Refusal::NoForeman)?,
        };
        let (pipeline, commit) = (found.clone(), self.commit.clone());
        self.orders.place(Placing {
            sessions: self.sessions.clone(),
            key,
            spec,
            by,
            pipeline,
            commit,
            review: self.review.enabled.then(|| self.review.clone()),
            look,
        })
    }

    fn start(&mut self, id: OrderId, run: RunId, now_ms: u64) -> Change {
        if self.runs.contains_key(&run) {
            return Err(Refusal::RepeatedRun(run));
        }
        let order = self.orders.get(id).ok_or(Refusal::UnknownOrder(id))?;
        if order.is_up_for_a_look() {
            return self.start_looking(id, run, now_ms);
        }
        if let Some(brief) = order.review_queue() {
            let Some(machine) = self.machine_for(id) else { return Ok((Receipt::AlreadyDone, Vec::new())) };
            let started = Run {
                id: run.clone(),
                machine: machine.clone(),
                order: Some(id),
                team: false,
                text: brief.to_owned(),
                session: None,
                expects: BTreeSet::new(),
                files: Vec::new(),
                asked_at_ms: now_ms,
                state: RunState::Sent,
                model: order
                    .sessions
                    .review
                    .model
                    .clone()
                    .or_else(|| self.machine(&machine).and_then(|m| m.tuning.model.clone())),
                code: None,
                permission: order.sessions.review.override_for(true),
                kind: RunKind::Review,
                tidied: false,
            };
            let send = Action::Send { machine, work: work(&started) };
            self.add(started)?;
            self.orders.review_step(id, crate::Phase::Working { run, since_ms: now_ms }, now_ms);
            return Ok((Receipt::Applied, vec![send]));
        }
        let (main, pipeline) = (order.main.clone(), order.pipeline.id.clone());
        let Stage::Queued { step, .. } = &order.stage else { return Ok((Receipt::AlreadyDone, Vec::new())) };
        let Some(machine) = self.machine_for(id) else { return Ok((Receipt::AlreadyDone, Vec::new())) };
        let model = self.model_for(&machine, &pipeline, step, &order.sessions.development);
        let Some((step, text)) = self.orders.brief(id, model.as_ref()) else {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        };
        let StepKind::Session { team, output, .. } = &step.kind else {
            unreachable!("{id} 排到了给人看的节点，读配置和退回时都该拦下");
        };
        let (team, expects) = (*team, output.clone());
        let started = Run {
            id: run.clone(),
            machine: machine.clone(),
            order: Some(id),
            team,
            text,
            permission: order.sessions.development.override_for(false),
            session: main.map(|main| main.session),
            expects,
            files: Vec::new(),
            asked_at_ms: now_ms,
            state: RunState::Sent,
            model,
            code: None,
            kind: RunKind::Work,
            tidied: false,
        };
        let send = Action::Send { machine, work: work(&started) };
        self.add(started)?;
        self.orders.working(id, run, now_ms);
        Ok((Receipt::Applied, vec![send]))
    }

    fn start_looking(&mut self, id: OrderId, run: RunId, now_ms: u64) -> Change {
        let machine =
            self.foreman_at_hand().map(|machine| (machine.id.clone(), machine.tuning.model.clone()));
        let (Some((machine, model)), Some(Ok(config))) = (machine, &self.config) else {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        };
        let Some(text) = self.orders.look_over(id, config) else {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        };
        let started = Run {
            id: run.clone(),
            machine: machine.clone(),
            order: Some(id),
            team: false,
            text,
            session: None,
            expects: BTreeSet::new(),
            files: Vec::new(),
            asked_at_ms: now_ms,
            state: RunState::Sent,
            model,
            code: None,
            permission: LOOKS,
            kind: RunKind::Look,
            tidied: false,
        };
        let send = Action::Send { machine, work: work(&started) };
        self.add(started)?;
        self.orders.gazing(id, run, now_ms);
        Ok((Receipt::Applied, vec![send]))
    }

    fn finish_looking(&mut self, id: &RunId, machine: &MachineId, outcome: Outcome, now_ms: u64) -> Change {
        let run = self.mine(id, machine)?;
        let order = run.order.expect("看的是一张订单");
        let (state, said) = match outcome {
            Outcome::Answered { session, answer } => {
                if run.session.as_ref() != Some(&session) {
                    return Err(Refusal::NotIndependent);
                }
                (RunState::Delivered { at_ms: now_ms, by: session }, Ok(answer))
            }
            Outcome::Failed { reason, .. } | Outcome::Unfit { reason } => {
                let reason = clip(&reason, NOTE_LIMIT);
                (RunState::Failed { at_ms: now_ms, reason: reason.clone() }, Err(reason))
            }
            Outcome::Delivered(_) => return Err(Refusal::NothingToDeliver),
        };
        run.state = state;
        self.touched.insert(id.clone());
        let config = self.config.as_ref().and_then(|config| config.as_ref().ok());
        Ok((Receipt::Applied, self.orders.looked(order, id, said, (config, self.commit.as_ref()), now_ms)))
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
        if !self.machines.contains_key(&machine) {
            return Err(Refusal::UnknownMachine(machine));
        }
        if self.runs.contains_key(&id) {
            return Err(Refusal::RepeatedRun(id));
        }
        let session = continues.map(|earlier| self.session_of(earlier, &machine)).transpose()?;
        let online = self.is_at_hand(&machine);
        let state = if online { RunState::Sent } else { RunState::Waiting };
        let run = Run {
            permission: None,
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
            model: None,
            code: None,
            kind: RunKind::Work,
            tidied: false,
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
        if run.kind == RunKind::Look {
            let taken = run.session.is_some();
            if taken || self.runs.values().any(|other| other.session.as_ref() == Some(&session)) {
                return Err(Refusal::NotIndependent);
            }
            self.mine(id, machine)?.session = Some(session);
            self.touched.insert(id.clone());
            return Ok(done());
        }
        if run.kind == RunKind::Review {
            let order = run.order.expect("评审有订单");
            if run.session.is_some()
                || self
                    .orders
                    .get(order)
                    .and_then(|order| order.formal())
                    .is_none_or(|review| review.participants.contains(&session))
                || self.runs.values().any(|other| {
                    other.id != *id
                        && (other.session.as_ref() == Some(&session)
                            || matches!(&other.state,RunState::Delivered{by,..} if *by==session))
                })
            {
                return Err(Refusal::NotIndependent);
            }
            self.mine(id, machine)?.session = Some(session);
            self.touched.insert(id.clone());
            return Ok(done());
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
        if run.kind.reports() {
            return Err(Refusal::NothingToDeliver);
        }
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

    pub fn may_push(&self, id: &RunId, machine: &MachineId, by: &SessionId) -> Result<OrderId, Refusal> {
        let run = self.runs.get(id).ok_or_else(|| Refusal::UnknownRun(id.clone()))?;
        if run.machine != *machine {
            return Err(Refusal::NotYours(id.clone()));
        }
        let order = run.order.ok_or(Refusal::NothingToDeliver)?;
        if !run.state.is_open() {
            return Err(Refusal::AlreadyFinished(id.clone()));
        }
        if !run.expects.contains(&FileKind::Code) {
            return Err(Refusal::NoCodeHere);
        }
        if run.session.as_ref() == Some(by) { Ok(order) } else { Err(Refusal::OnlyByMain) }
    }

    fn pushed(&mut self, id: &RunId, machine: &MachineId, code: Code, now_ms: u64) -> Change {
        let run = self.open_run(id, machine)?;
        if run.kind.reports() {
            return Err(Refusal::NoCodeHere);
        }
        if run.code.as_ref() == Some(&code) {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        let (commits, files) = (code.commits, code.files);
        run.code = Some(code);
        let order = run.order;
        self.touched.insert(id.clone());
        if let Some(order) = order {
            self.orders.pushed(order, id, commits, files, now_ms);
        }
        Ok(done())
    }

    fn finish_review(&mut self, id: &RunId, machine: &MachineId, outcome: Outcome, now_ms: u64) -> Change {
        let run = self.mine(id, machine)?;

        let order = run.order.expect("评审有订单");
        let attached = run.session.clone();
        let Some(current) = self.orders.get(order).filter(|o| o.reviewer() == Some(id)) else {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        };
        let (state, phase) = match outcome {
            Outcome::Answered { session, answer } => {
                if attached.as_ref() != Some(&session) {
                    return Err(Refusal::NotIndependent);
                }
                let version = current.formal().and_then(|r| r.version.as_ref()).expect("评审已取版本");
                let phase = crate::Report::read(id.clone(), version, answer).map_or_else(
                    |error| crate::Phase::Stopped(format!("{error}，请重评")),
                    crate::Phase::Posting,
                );
                (RunState::Delivered { at_ms: now_ms, by: session }, phase)
            }
            Outcome::Failed { reason, .. } | Outcome::Unfit { reason } => {
                let reason = clip(&reason, NOTE_LIMIT);
                let phase = crate::Phase::Stopped(format!("评审机器故障，请重试。{reason}"));
                (RunState::Failed { at_ms: now_ms, reason }, phase)
            }
            Outcome::Delivered(_) => return Err(Refusal::NothingToDeliver),
        };
        self.mine(id, machine)?.state = state;
        self.touched.insert(id.clone());
        self.orders.review_step(order, phase, now_ms);
        Ok(done())
    }

    fn finish(&mut self, id: &RunId, machine: &MachineId, outcome: Outcome, now_ms: u64) -> Change {
        let run = self.mine(id, machine)?;
        if !run.state.is_open() {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        if run.kind == RunKind::Review {
            return self.finish_review(id, machine, outcome, now_ms);
        }
        if run.kind == RunKind::Look {
            return self.finish_looking(id, machine, outcome, now_ms);
        }
        if let Outcome::Unfit { reason } = outcome {
            let reason = clip(&reason, NOTE_LIMIT);
            if run.kind == RunKind::Prepare {
                let failed = Outcome::Failed { session: None, reason };
                return self.finish(id, machine, failed, now_ms);
            }
            return self.unfit(id, machine, &reason, now_ms);
        }
        let prepares = run.kind == RunKind::Prepare;
        let (order, missing, code) = (run.order, run.missing(), run.code.clone());
        let stored: Vec<_> = run.latest().filter(|file| file.stored).cloned().collect();
        let (state, session, delivery) = match outcome {
            Outcome::Answered { .. } if order.is_some() || prepares => return Err(Refusal::NotDelivered),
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
                let (checks, title, description) = (Vec::new(), None, None);
                let by = session.clone().unwrap_or_else(|| SessionId::parse("none").expect("合规"));
                let blocked = Delivery {
                    session: by,
                    verdict: Verdict::Blocked,
                    note,
                    checks,
                    title,
                    description,
                    used: None,
                };
                (RunState::Failed { at_ms: now_ms, reason }, session, Some(blocked))
            }
            Outcome::Unfit { .. } => unreachable!("上面已经处理了"),
            Outcome::Delivered(delivery) => {
                if order.is_none() && !prepares {
                    return Err(Refusal::NothingToDeliver);
                }
                if delivery.verdict == Verdict::Passed && !missing.is_empty() {
                    return Err(Refusal::MissingFiles(missing));
                }
                check(&delivery)?;
                if let Some(order) = order {
                    self.orders.check(order, id, &delivery)?;
                }
                (RunState::Delivered { at_ms: now_ms, by: delivery.session.clone() }, None, Some(delivery))
            }
        };
        let lost = matches!(state, RunState::Failed { .. }) && session.is_none();
        let run = self.mine(id, machine)?;
        run.state = state;
        run.session = session.or_else(|| run.session.take().filter(|_| !lost));
        self.touched.insert(id.clone());
        let Some(delivery) = delivery else { return Ok(done()) };
        let Some(order) = order else {
            if prepares {
                self.prepared(id, machine, delivery, now_ms);
            }
            return Ok(done());
        };
        if lost {
            self.orders.lost_session(order);
        }
        Ok((Receipt::Applied, self.orders.delivered(order, id, delivery, (stored, code), now_ms)))
    }
}

fn suits(machine: &Machine, order: &Order) -> bool {
    if order.review_queue().is_some() {
        return machine.takes(&order.pipeline.id)
            && machine.supports_review()
            && machine.allows(order.sessions.review.override_for(true));
    }
    takes_development(machine, order) && machine.allows(order.sessions.development.override_for(false))
}

fn takes_development(machine: &Machine, order: &Order) -> bool {
    let fits = match &order.main {
        Some(main) => main.machine == machine.id,
        None => machine.takes(&order.pipeline.id),
    };
    fits && !order.unfit.contains(&machine.id)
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
    let odd = |title: &String| {
        title.trim().is_empty()
            || title.contains(char::is_control)
            || title.chars().count() > PULL_TITLE_LIMIT
    };
    if delivery.title.as_ref().is_some_and(odd) {
        return Err(Refusal::BadTitle);
    }
    let too_long = |text: &String| text.trim().is_empty() || text.len() > DESCRIPTION_LIMIT;
    if delivery.description.as_ref().is_some_and(too_long) { Err(Refusal::NoDescription) } else { Ok(()) }
}

pub(crate) fn clip(text: &str, limit: usize) -> String {
    let end = (0..=limit.min(text.len())).rev().find(|end| text.is_char_boundary(*end)).unwrap_or_default();
    text.get(..end).unwrap_or_default().to_owned()
}

fn work(run: &Run) -> Work {
    Work {
        permission: run.permission,
        run: run.id.clone(),
        session: run.session.clone(),
        text: run.text.clone(),
        sheet: run.team.then(|| sheet(&run.text)).flatten().map(ToOwned::to_owned),
        expects: run.expects.clone(),
        review: run.kind.reports(),
        look: run.order.filter(|_| run.kind == RunKind::Look),
        delivers: !run.kind.reports() && (run.order.is_some() || run.kind == RunKind::Prepare),
        team: run.team,
        model: run.model.clone(),
        order: run.order,
    }
}

fn list(kinds: &[FileKind]) -> String {
    kinds.iter().map(ToString::to_string).collect::<Vec<_>>().join("、")
}
