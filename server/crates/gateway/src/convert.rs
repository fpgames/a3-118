use a3_core::{MachineId, NameError, Outcome, Receipt, Run, RunState, SessionId, Work};
use a3_protocol as wire;

pub(crate) fn work(work: Work) -> wire::Work {
    wire::Work { run: work.run.to_string(), session: work.session.map(|id| id.to_string()), text: work.text }
}

pub(crate) fn outcome(result: wire::RunResult) -> Result<Outcome, NameError> {
    Ok(match result {
        wire::RunResult::Answered { session, answer } => {
            Outcome::Answered { session: SessionId::parse(&session)?, answer }
        }
        wire::RunResult::Failed { session, reason } => {
            Outcome::Failed { session: session.as_deref().map(SessionId::parse).transpose()?, reason }
        }
    })
}

pub(crate) fn receipt(receipt: Receipt) -> wire::ResultReply {
    let receipt = match receipt {
        Receipt::Applied => wire::Receipt::Applied,
        Receipt::AlreadyDone => wire::Receipt::AlreadyDone,
    };
    wire::ResultReply { receipt }
}

pub(crate) fn run(run: Run) -> wire::RunView {
    wire::RunView {
        run: run.id.to_string(),
        machine: run.machine.to_string(),
        text: run.text,
        session: run.session.map(|id| id.to_string()),
        asked_at_ms: run.asked_at_ms,
        state: match run.state {
            RunState::Waiting => wire::RunState::Waiting,
            RunState::Sent => wire::RunState::Sent,
            RunState::Finished { at_ms, outcome } => {
                wire::RunState::Finished { at_ms, result: result(outcome) }
            }
        },
    }
}

pub(crate) fn machine((machine, online): (MachineId, bool)) -> wire::MachineView {
    wire::MachineView { machine: machine.to_string(), online }
}

fn result(outcome: Outcome) -> wire::RunResult {
    match outcome {
        Outcome::Answered { session, answer } => {
            wire::RunResult::Answered { session: session.to_string(), answer }
        }
        Outcome::Failed { session, reason } => {
            wire::RunResult::Failed { session: session.map(|id| id.to_string()), reason }
        }
    }
}
