use a3_core::{Ask, FileKind, FileName, MachineId, Offer, Outcome, Receipt, Refusal, Run, RunId, Work};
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
        reply: oneshot::Sender<Result<Receipt, Refusal>>,
    },
    Listen {
        machine: MachineId,
        reply: oneshot::Sender<Result<Listening, Refusal>>,
    },
    Show {
        run: RunId,
        reply: oneshot::Sender<Option<Run>>,
    },
    Machines {
        reply: oneshot::Sender<Vec<(MachineId, bool)>>,
    },
}

pub type Requests = mpsc::Sender<Request>;
