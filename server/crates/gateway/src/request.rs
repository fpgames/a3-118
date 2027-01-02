use std::collections::BTreeSet;

use a3_core::{
    Ask, Code, Command, CommandKey, Config, Edit, Entry, FileKind, FileName, Fit, Given, Machine, MachineId,
    Model, Offer, Order, OrderId, OrderKey, Outcome, Person, PipelineId, Project, Prompt, Proposal, Question,
    Receipt, Refusal, Renewal, Renews, Reply, RepoId, Run, RunId, SessionId, Spec, StepId, StepKey, Tuning,
    Wait, Work,
};
use a3_protocol::{self as wire, Catalog};
use futures_util::{Stream, StreamExt, stream};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_stream::wrappers::ReceiverStream;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub email: String,
}

#[derive(Debug)]
pub struct Parcel {
    pub repo: Option<RepoId>,
    pub author: Option<Author>,
    pub work: Work,
}

#[derive(Debug)]
pub enum Call {
    Do(Box<Parcel>),
    Drop(RunId),
    Reply(Reply),
    Nudge(Reply),
    Tidy { run: RunId, session: SessionId },
    Look(String),
    Probe(String),
    Renew,
}

#[derive(Debug)]
pub struct Listening {
    pub repos: Vec<Checkout>,
    backlog: Vec<Parcel>,
    replies: Vec<Reply>,
    nudges: Vec<Reply>,
    tidies: Vec<(RunId, SessionId)>,
    coming: mpsc::Receiver<Call>,
    expired: oneshot::Receiver<()>,
}

impl Listening {
    pub fn new(
        repos: Vec<Checkout>,
        backlog: Vec<Parcel>,
        (replies, nudges): (Vec<Reply>, Vec<Reply>),
        tidies: Vec<(RunId, SessionId)>,
        coming: mpsc::Receiver<Call>,
        expired: oneshot::Receiver<()>,
    ) -> Self {
        Self { repos, backlog, replies, nudges, tidies, coming, expired }
    }

    pub fn open(&self) -> impl Iterator<Item = &RunId> {
        self.backlog.iter().map(|parcel| &parcel.work.run)
    }

    pub fn calls(self) -> impl Stream<Item = Call> {
        stream::iter(self.backlog.into_iter().map(|parcel| Call::Do(Box::new(parcel))))
            .chain(stream::iter(self.replies.into_iter().map(Call::Reply)))
            .chain(stream::iter(self.nudges.into_iter().map(Call::Nudge)))
            .chain(stream::iter(self.tidies.into_iter().map(|(run, session)| Call::Tidy { run, session })))
            .chain(ReceiverStream::new(self.coming))
            .take_until(self.expired)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub repo: RepoId,
    pub name: String,
}

#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("Server 没有配产物存储，派不了要交文件的活")]
    NoStorage,
    #[error("{0}")]
    Storage(String),
    #[error("Server 没有配工作仓库，不能下单")]
    NoWorkspace,
    #[error("{0}")]
    GitHub(String),
    #[error("{0}")]
    NotPublic(String),
    #[error("{0}")]
    BadCode(String),
    #[error("GitHub 上找不到 {0}，或者工厂没有它的写入权限")]
    NoSuchRepo(RepoId),
    #[error("Server 没有配登录")]
    NoLogin,
    #[error("数据库出错了，稍后再试")]
    Store,
    #[error("Server 没有配数据库，在界面里加的机器存不下来")]
    NoStore,
    #[error("{0} 不在线，看不到它有哪些模型")]
    Away(MachineId),
    #[error("那台电脑没有回应。看看 Cindy 是不是开着，再试一次")]
    NoAnswer,
    #[error("{0}")]
    BadPipeline(String),
    #[error("{0}")]
    ProposalWaiting(String),
    #[error("{0}")]
    Stale(String),
    #[error(transparent)]
    Hitch(#[from] Hitch),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Hitch {
    #[error("先输入安装码")]
    NotEntered,
    #[error("安装码不对。它打在 Server 的日志里，重启会换一个")]
    WrongInstallCode,
    #[error("验证码不对，看看手机上现在是哪 6 位")]
    WrongDigits,
    #[error("这个验证码用过了，等手机上换成下一个")]
    UsedDigits,
    #[error("错得太多了，{0} 分钟后再试")]
    TooMany(u64),
    #[error("还没有绑定验证码")]
    Unbound,
    #[error("还有 {0} 件事没做完，做完或者撤销了再来")]
    Unfinished(usize),
    #[error("以前没有配过，没有能接着用的")]
    NothingEarlier,
    #[error("没有第 {0} 轮")]
    NoRound(u64),
    #[error("这个工厂没有接数据库，设置写在主机上")]
    Fixed,
    #[error("{0}")]
    Setting(String),
}

#[derive(Debug)]
pub enum Chore {
    Step { reply: oneshot::Sender<wire::InstallStep> },
    Look { reply: Answer<wire::HouseView> },
    Files { choice: wire::FilesChoice, reply: Answer<()> },
    Trust { hosts: Vec<String>, reply: Answer<()> },
    Bind { person: Person, code: Option<String>, reply: Answer<wire::Binding> },
    Confirm { code: String, reply: Answer<()> },
    Unbind { reply: Answer<()> },
    Reset { code: Option<String>, reply: Answer<String> },
    Rounds { reply: Answer<Vec<wire::RoundView>> },
    Return { round: u64, reply: Answer<()> },
}

impl Chore {
    pub fn refuse(self, hitch: Hitch) {
        let why = Trouble::Hitch(hitch);
        match self {
            Self::Step { reply } => drop(reply.send(wire::InstallStep::Done)),
            Self::Look { reply } => drop(reply.send(Err(why))),
            Self::Bind { reply, .. } => drop(reply.send(Err(why))),
            Self::Reset { reply, .. } => drop(reply.send(Err(why))),
            Self::Rounds { reply } => drop(reply.send(Err(why))),
            Self::Files { reply, .. }
            | Self::Trust { reply, .. }
            | Self::Confirm { reply, .. }
            | Self::Unbind { reply }
            | Self::Return { reply, .. } => drop(reply.send(Err(why))),
        }
    }
}

#[derive(Debug)]
pub enum Fitting {
    Look { entered: bool, person: Option<Person>, reply: oneshot::Sender<wire::InstallView> },
    Enter { code: String, reply: Answer<()> },
    Reuse { reply: Answer<()> },
    Adopt { app: wire::ExistingApp, reply: Answer<()> },
    Draft { draft: wire::DraftApp, state: String, reply: Answer<wire::AppDraft> },
    Made { code: String, reply: Answer<()> },
    WayIn { state: String, pick: bool, reply: Answer<String> },
    Who { code: String, reply: Answer<Person> },
    Crown { person: Person, reply: Answer<()> },
    Chore(Chore),
}

pub type Answer<T> = oneshot::Sender<Result<T, Trouble>>;

#[derive(Debug)]
pub struct Upload {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
}

#[derive(Debug)]
pub struct Ticket {
    pub number: u32,
    pub name: FileName,
    pub upload: Option<Upload>,
}

#[derive(Debug)]
pub struct HandedIn {
    pub absent: Vec<FileName>,
    pub missing: Vec<FileKind>,
}

#[derive(Debug)]
pub struct Link {
    pub url: String,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Outsider,
    Writer,
    Admin,
}

#[derive(Debug)]
pub struct InputLink {
    pub run: RunId,
    pub file: a3_core::File,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directory {
    pub repos: Vec<RepoId>,
    pub home: Option<RepoId>,
}

#[derive(Debug)]
pub struct Summary {
    pub repo: RepoId,
    pub shop: Shopfront,
    pub working: usize,
    pub asking: usize,
    pub waiting: Vec<(OrderId, String, String)>,
    pub doing: Vec<(OrderId, String, String)>,
    pub machines: Vec<MachineId>,
    pub online: usize,
}

#[derive(Debug, Clone)]
pub struct Errand {
    pub repo: RepoId,
    pub order: OrderId,
    pub person: Person,
    pub author: Option<Author>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub repo: RepoId,
    pub private: bool,
}

#[derive(Debug)]
pub struct Offers {
    pub known: bool,
    pub repos: Vec<Offered>,
    pub more_url: Option<String>,
}

#[derive(Debug)]
pub struct Shopfront {
    pub repo_url: String,
    pub config: Option<Result<Config, String>>,
    pub foreman: bool,
}

#[derive(Debug, Clone)]
pub enum Told {
    News(Entry),
    Changed,
}

#[derive(Debug)]
pub struct Following {
    pub backlog: Option<Vec<Entry>>,
    pub coming: broadcast::Receiver<Told>,
}

#[derive(Debug)]
pub struct Shown {
    pub order: Order,
    pub wait: Option<Wait>,
    pub hearing: bool,
    pub machine: Option<MachineId>,
}

#[derive(Debug)]
pub struct Doing {
    pub repo: RepoId,
    pub order: OrderId,
    pub title: String,
    pub step: String,
    pub since_ms: u64,
    pub prompted: bool,
}

#[derive(Debug)]
pub struct Lent {
    pub repo: RepoId,
    pub fit: Option<Fit>,
    pub project: Option<Project>,
    pub pipelines: Option<BTreeSet<PipelineId>>,
}

#[derive(Debug)]
pub struct Station {
    pub network: Option<a3_protocol::NetworkView>,
    pub machine: Machine,
    pub online: bool,
    pub renewal: Option<Renewal>,
    pub lent: Vec<Lent>,
    pub doing: Vec<Doing>,
}

#[derive(Debug)]
pub struct Bench {
    pub sessions: a3_core::Sessions,
    pub review: a3_core::ReviewPolicy,
    pub commit: Option<String>,
    pub config: Option<Result<Config, String>>,
    pub chosen: Vec<(StepKey, Model)>,
    pub running: Vec<(PipelineId, usize)>,
    pub proposal: Option<Proposal>,
}

#[derive(Debug)]
pub enum Arrange {
    Join {
        machine: MachineId,
        reply: oneshot::Sender<Result<String, Trouble>>,
    },
    Rekey {
        machine: MachineId,
        reply: oneshot::Sender<Result<String, Trouble>>,
    },
    Admit {
        machine: MachineId,
        key: String,
        reply: oneshot::Sender<Result<Receipt, Trouble>>,
    },
    Tune {
        machine: MachineId,
        tuning: Tuning,
        at: Option<RepoId>,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Add {
        repo: RepoId,
        given: Given,
        reply: oneshot::Sender<Result<Receipt, Trouble>>,
    },
    Shut {
        repo: RepoId,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Give {
        repo: RepoId,
        given: Given,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Leave {
        machine: MachineId,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Look {
        machine: MachineId,
        reply: oneshot::Sender<Result<Catalog, Trouble>>,
    },
    Prepared {
        machine: MachineId,
        repo: Option<RepoId>,
        project: Project,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Looked {
        machine: MachineId,
        look: String,
        catalog: Catalog,
        reply: oneshot::Sender<Receipt>,
    },
}

#[derive(Debug)]
pub enum Local {
    Command {
        order: OrderId,
        key: CommandKey,
        by: Person,
        command: Command,
        reply: oneshot::Sender<Result<Shown, Trouble>>,
    },
    Shop {
        reply: oneshot::Sender<Shopfront>,
    },
    Follow {
        after: Option<u64>,
        reply: oneshot::Sender<Following>,
    },
    Entries {
        order: OrderId,
        reply: oneshot::Sender<Result<Vec<Entry>, Trouble>>,
    },
    Place {
        key: OrderKey,
        spec: Spec,
        by: Person,
        pipeline: Option<PipelineId>,
        reply: oneshot::Sender<Result<Shown, Trouble>>,
    },
    Orders {
        reply: oneshot::Sender<Vec<Shown>>,
    },
    Order {
        order: OrderId,
        reply: oneshot::Sender<Option<Shown>>,
    },
    Bench {
        reply: oneshot::Sender<Bench>,
    },
    Edit {
        edit: Edit,
        seen: Option<String>,
        by: Person,
        reply: oneshot::Sender<Result<Proposal, Trouble>>,
    },
    Accept {
        number: u64,
        reply: oneshot::Sender<Result<(), Trouble>>,
    },
    Withdraw {
        number: u64,
        reply: oneshot::Sender<Result<(), Trouble>>,
    },
    Skills {
        reply: oneshot::Sender<Result<Vec<String>, Trouble>>,
    },
    Skill {
        name: StepId,
        reply: oneshot::Sender<Result<Option<String>, Trouble>>,
    },
    Recheck {
        machine: MachineId,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Sessions {
        sessions: Box<a3_core::Sessions>,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Review {
        policy: a3_core::ReviewPolicy,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Choose {
        step: StepKey,
        model: Option<Model>,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
}

#[derive(Debug)]
pub enum Request {
    At {
        repo: RepoId,
        local: Local,
    },
    Directory {
        reply: oneshot::Sender<Directory>,
    },
    Projects {
        repos: Vec<RepoId>,
        reply: oneshot::Sender<Vec<Summary>>,
    },
    Whose {
        run: RunId,
        reply: oneshot::Sender<Option<RepoId>>,
    },
    Checkouts {
        machine: MachineId,
        reply: oneshot::Sender<Vec<Checkout>>,
    },
    Offers {
        person: Person,
        reply: oneshot::Sender<Result<Offers, Trouble>>,
    },
    Peek {
        repo: RepoId,
        reply: oneshot::Sender<Result<Shopfront, Trouble>>,
    },
    Known {
        person: Person,
        reply: oneshot::Sender<Result<bool, Trouble>>,
    },
    Find {
        repo: RepoId,
        reply: oneshot::Sender<Result<Option<RepoId>, Trouble>>,
    },
    Attach {
        run: RunId,
        machine: MachineId,
        session: SessionId,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Prompted {
        run: RunId,
        machine: MachineId,
        prompt: Option<Prompt>,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Questioned {
        run: RunId,
        machine: MachineId,
        question: Question,
        reply: oneshot::Sender<Result<Receipt, Trouble>>,
    },
    Heard {
        run: RunId,
        machine: MachineId,
        number: u32,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Nudged {
        run: RunId,
        machine: MachineId,
        number: u32,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Tidied {
        run: RunId,
        machine: MachineId,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    MayPush {
        run: RunId,
        machine: MachineId,
        session: SessionId,
        reply: oneshot::Sender<Result<Errand, Refusal>>,
    },
    Pushed {
        run: RunId,
        machine: MachineId,
        code: Code,
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Inputs {
        run: RunId,
        machine: MachineId,
        reply: oneshot::Sender<Result<Vec<InputLink>, Trouble>>,
    },
    WayIn {
        state: String,
        reply: oneshot::Sender<Result<String, Trouble>>,
    },
    Who {
        code: String,
        reply: oneshot::Sender<Result<Person, Trouble>>,
    },
    Standing {
        repo: RepoId,
        person: Person,
        reply: oneshot::Sender<Result<Standing, Trouble>>,
    },
    Ask {
        ask: Ask,
        reply: oneshot::Sender<Result<RunId, Trouble>>,
    },
    Offer {
        run: RunId,
        machine: MachineId,
        offers: Vec<Offer>,
        reply: oneshot::Sender<Result<Vec<Ticket>, Trouble>>,
    },
    Check {
        run: RunId,
        machine: MachineId,
        reply: oneshot::Sender<Result<HandedIn, Trouble>>,
    },
    Link {
        run: RunId,
        number: u32,
        reply: oneshot::Sender<Result<Link, Trouble>>,
    },
    Finish {
        run: RunId,
        machine: MachineId,
        outcome: Outcome,
        reply: oneshot::Sender<Result<Receipt, Trouble>>,
    },
    Listen {
        machine: MachineId,
        version: Option<String>,
        renews: Option<Renews>,
        reply: oneshot::Sender<Result<Listening, Refusal>>,
    },
    Show {
        run: RunId,
        reply: oneshot::Sender<Option<Run>>,
    },
    Probed {
        machine: MachineId,
        token: String,
        reply: oneshot::Sender<()>,
    },
    Machines {
        measure: bool,
        reply: oneshot::Sender<Vec<Station>>,
    },
    Arrange(Arrange),
    Chore(Chore),
}

pub type Requests = mpsc::Sender<Request>;
pub type Fittings = mpsc::Sender<Fitting>;
