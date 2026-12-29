use a3_core::{
    Ask, FileKind, FileName, MachineId, Offer, Order, OrderId, OrderKey, Outcome, Receipt, Refusal, Run,
    RunId, Spec, Work,
};
use tokio::sync::{mpsc, oneshot};

#[derive(Debug)]
pub struct Listening {
    pub backlog: Vec<Work>,
    pub coming: mpsc::Receiver<Work>,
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

#[derive(Debug)]
pub enum Request {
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
