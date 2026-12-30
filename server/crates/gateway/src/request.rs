use a3_core::{
    Ask, Command, CommandKey, Config, Entry, FileKind, FileName, MachineId, Offer, Order, OrderId, OrderKey,
    Outcome, Person, PipelineId, Receipt, Refusal, Run, RunId, SessionId, Spec, Work,
};
use tokio::sync::{broadcast, mpsc, oneshot};

#[derive(Debug)]
pub enum Call {
    Do(Work),
    Drop(RunId),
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
    #[error("Server 没有配登录")]
    NoLogin,
    #[error("数据库出错了，稍后再试")]
    Store,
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

#[derive(Debug)]
pub struct Following {
    pub backlog: Option<Vec<Entry>>,
    pub coming: broadcast::Receiver<Entry>,
}

#[derive(Debug)]
pub enum Request {
    Attach {
        run: RunId,
        machine: MachineId,
        session: SessionId,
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
        reply: oneshot::Sender<Result<Order, Trouble>>,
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
        reply: oneshot::Sender<Result<Order, Trouble>>,
    },
    Orders {
        reply: oneshot::Sender<Vec<Order>>,
    },
    Order {
        order: OrderId,
        reply: oneshot::Sender<Option<Order>>,
    },
    Machines {
        reply: oneshot::Sender<Vec<(MachineId, bool)>>,
    },
}

pub type Requests = mpsc::Sender<Request>;
