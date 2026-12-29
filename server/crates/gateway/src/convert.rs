use a3_core::{
    Ask, Draft, File, FileKind, FileName, MachineId, Md5, NameError, Offer, Order, OrderId, Outcome, Receipt,
    Run, RunId, RunState, SessionId, Stage, Step, Verdict, Work,
};
use a3_protocol as wire;

use crate::{HandedIn, Link, Ticket};

pub(crate) fn work(work: Work) -> wire::Work {
    wire::Work {
        run: work.run.to_string(),
        session: work.session.map(|id| id.to_string()),
        text: work.text,
        expects: work.expects.into_iter().map(kind).collect(),
    }
}

pub(crate) fn ask(say: wire::Say) -> Result<Ask, NameError> {
    let wire::Say { machine, text, continues, expects } = say;
    Ok(Ask {
        machine: MachineId::parse(&machine)?,
        text,
        continues: continues.as_deref().map(RunId::parse).transpose()?,
        expects: expects.into_iter().map(wanted).collect(),
    })
}

pub(crate) fn draft(placed: wire::PlaceOrder) -> Draft {
    let wire::PlaceOrder { key: _, title, want, skip, done, expects } = placed;
    Draft { title, want, skip, done, expects: expects.into_iter().map(wanted).collect() }
}

pub(crate) fn order(order: Order) -> wire::OrderView {
    let Order { id: OrderId(number), key, spec, pull, steps, stage } = order;
    wire::OrderView {
        number,
        key: key.to_string(),
        title: spec.title().to_owned(),
        want: spec.want().to_owned(),
        skip: spec.skip().to_owned(),
        done: spec.done().to_owned(),
        expects: spec.expects().iter().copied().map(kind).collect(),
        pull,
        steps: steps.iter().map(step).collect(),
        state: match stage {
            Stage::Opening => wire::OrderState::Opening,
            Stage::Queued { .. } => wire::OrderState::Queued,
            Stage::Working { run } => wire::OrderState::Working { run: run.to_string() },
            Stage::Recording { run } => wire::OrderState::Recording { run: run.to_string() },
            Stage::Finishing => wire::OrderState::Finishing,
            Stage::Ready => wire::OrderState::Ready,
            Stage::Merged => wire::OrderState::Merged,
            Stage::Cancelled => wire::OrderState::Cancelled,
            Stage::Stopped { reason } => wire::OrderState::Stopped { reason },
        },
    }
}

fn step(step: &Step) -> wire::StepView {
    wire::StepView {
        step: step.id.to_string(),
        run: step.run.to_string(),
        verdict: match step.verdict {
            Verdict::Passed => wire::Verdict::Passed,
            Verdict::Failed => wire::Verdict::Failed,
        },
        at_ms: step.at_ms,
        files: step.files.iter().map(file).collect(),
    }
}

pub(crate) fn offer(offer: &wire::Offer) -> Result<Offer, NameError> {
    Ok(Offer { name: FileName::parse(&offer.name)?, bytes: offer.bytes, md5: Md5::parse(&offer.md5)? })
}

pub(crate) fn tickets(tickets: Vec<Ticket>) -> wire::Tickets {
    let files = tickets.into_iter().map(|ticket| wire::Ticket {
        number: ticket.number,
        name: ticket.name.to_string(),
        upload: ticket.upload.map(|upload| wire::Upload {
            url: upload.url,
            headers: upload
                .headers
                .into_iter()
                .map(|(name, value)| wire::Header { name: name.to_owned(), value })
                .collect(),
        }),
    });
    wire::Tickets { files: files.collect() }
}

pub(crate) fn handed_in(handed_in: HandedIn) -> wire::HandedIn {
    wire::HandedIn {
        absent: handed_in.absent.iter().map(ToString::to_string).collect(),
        missing: handed_in.missing.into_iter().map(kind).collect(),
    }
}

pub(crate) fn link(link: Link) -> wire::FileLink {
    wire::FileLink { url: link.url, expires_at_ms: link.expires_at_ms }
}

fn file(file: &File) -> wire::FileView {
    wire::FileView {
        number: file.number,
        kind: kind(file.offer.name.kind()),
        name: file.offer.name.to_string(),
        bytes: file.offer.bytes,
        md5: file.offer.md5.to_string(),
        stored: file.stored,
    }
}

fn kind(kind: FileKind) -> wire::FileKind {
    match kind {
        FileKind::Image => wire::FileKind::Image,
        FileKind::Video => wire::FileKind::Video,
        FileKind::Model => wire::FileKind::Model,
        FileKind::Document => wire::FileKind::Document,
        FileKind::Other => wire::FileKind::Other,
    }
}

fn wanted(kind: wire::FileKind) -> FileKind {
    match kind {
        wire::FileKind::Image => FileKind::Image,
        wire::FileKind::Video => FileKind::Video,
        wire::FileKind::Model => FileKind::Model,
        wire::FileKind::Document => FileKind::Document,
        wire::FileKind::Other => FileKind::Other,
    }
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
        expects: run.expects.into_iter().map(kind).collect(),
        files: run.files.iter().map(file).collect(),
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
