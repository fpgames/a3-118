use a3_core::{MachineId, Outcome, Receipt, Refusal, Run, RunId, Work};
use tokio::sync::{mpsc, oneshot};

#[derive(Debug)]
pub struct Listening {
    pub backlog: Vec<Work>,
    pub coming: mpsc::Receiver<Work>,
}

#[derive(Debug)]
pub enum Request {
    Ask {
        machine: MachineId,
        text: String,
        continues: Option<RunId>,
        reply: oneshot::Sender<Result<RunId, Refusal>>,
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
