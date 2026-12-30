use a3_core::{
    Ask, Code, Command, CommandKey, Config, Edit, Entry, FileKind, FileName, Machine, MachineId, Model,
    Offer, Order, OrderId, OrderKey, Outcome, Person, PipelineId, Project, Prompt, Proposal, Receipt,
    Refusal, Run, RunId, SessionId, Spec, StepId, StepKey, Tuning, Wait, Work,
};
use a3_protocol::Catalog;
use tokio::sync::{broadcast, mpsc, oneshot};

#[derive(Debug)]
pub enum Call {
    Do(Box<Work>),
    Drop(RunId),
    Look(String),
}

#[derive(Debug)]
pub struct Listening {
    pub backlog: Vec<Work>,
    pub coming: mpsc::Receiver<Call>,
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
}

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

#[derive(Debug)]
pub struct Shopfront {
    pub repo_url: String,
    pub config: Option<Result<Config, String>>,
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
    pub machine: Option<MachineId>,
}

#[derive(Debug)]
pub struct Doing {
    pub order: OrderId,
    pub title: String,
    pub step: String,
    pub since_ms: u64,
    pub prompted: bool,
}

#[derive(Debug)]
pub struct Station {
    pub machine: Machine,
    pub online: bool,
    pub project: Option<Project>,
    pub doing: Vec<Doing>,
}

#[derive(Debug)]
pub struct Bench {
    pub commit: Option<String>,
    pub config: Option<Result<Config, String>>,
    pub chosen: Vec<(StepKey, Model)>,
    pub running: Vec<(PipelineId, usize)>,
    pub proposal: Option<Proposal>,
}

#[derive(Debug)]
pub enum Arrange {
    Join { machine: MachineId, reply: oneshot::Sender<Result<String, Trouble>> },
    Rekey { machine: MachineId, reply: oneshot::Sender<Result<String, Trouble>> },
    Admit { machine: MachineId, key: String, reply: oneshot::Sender<Result<Receipt, Trouble>> },
    Tune { machine: MachineId, tuning: Tuning, reply: oneshot::Sender<Result<Receipt, Refusal>> },
    Leave { machine: MachineId, reply: oneshot::Sender<Result<Receipt, Refusal>> },
    Choose { step: StepKey, model: Option<Model>, reply: oneshot::Sender<Result<Receipt, Refusal>> },
    Look { machine: MachineId, reply: oneshot::Sender<Result<Catalog, Trouble>> },
    Prepared { machine: MachineId, project: Project, reply: oneshot::Sender<Result<Receipt, Refusal>> },
    Looked { machine: MachineId, look: String, catalog: Catalog, reply: oneshot::Sender<Receipt> },
}

#[derive(Debug)]
pub enum Request {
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
    MayPush {
        run: RunId,
        machine: MachineId,
        session: SessionId,
        reply: oneshot::Sender<Result<OrderId, Refusal>>,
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
    WayIn {
        state: String,
        reply: oneshot::Sender<Result<String, Trouble>>,
    },
    Who {
        code: String,
        reply: oneshot::Sender<Result<Person, Trouble>>,
    },
    Standing {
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
        reply: oneshot::Sender<Result<Listening, Refusal>>,
    },
    Show {
        run: RunId,
        reply: oneshot::Sender<Option<Run>>,
    },
    Place {
        key: OrderKey,
        spec: Spec,
        by: Person,
        pipeline: PipelineId,
        reply: oneshot::Sender<Result<Shown, Trouble>>,
    },
    Orders {
        reply: oneshot::Sender<Vec<Shown>>,
    },
    Order {
        order: OrderId,
        reply: oneshot::Sender<Option<Shown>>,
    },
    Machines {
        reply: oneshot::Sender<Vec<Station>>,
    },
    Arrange(Arrange),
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
}

pub type Requests = mpsc::Sender<Request>;
