use a3_core::{
    Ask, Attempt, Check, Checked, Command, CommandKind, Config, Delivery, Draft, Entry, File, FileKind,
    FileName, MachineId, Md5, NameError, NewsKind, Offer, Order, OrderId, Outcome, Pipeline, Receipt, Run,
    RunId, RunState, SessionId, Stage, StepId, StepKind, Verdict, Work,
};
use a3_protocol as wire;

use crate::{HandedIn, InputLink, Link, Shopfront, Ticket};

pub(crate) fn work(work: Work) -> wire::Work {
    wire::Work {
        run: work.run.to_string(),
        session: work.session.map(|id| id.to_string()),
        text: work.text,
        expects: work.expects.into_iter().map(kind).collect(),
        delivers: work.delivers,
        team: work.team,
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
    let wire::PlaceOrder { key: _, pipeline: _, title, want, skip, done } = placed;
    Draft { title, want, skip, done }
}

pub(crate) fn command(command: wire::Command) -> Result<Command, NameError> {
    Ok(match command {
        wire::Command::Approve { note } => Command::Approve { note },
        wire::Command::Back { to, note } => Command::Back { to: StepId::parse(&to)?, note },
        wire::Command::Retry { note } => Command::Retry { note },
        wire::Command::Pause => Command::Pause,
        wire::Command::Resume => Command::Resume,
        wire::Command::Cancel => Command::Cancel,
    })
}

fn command_kind(kind: CommandKind) -> wire::CommandKind {
    match kind {
        CommandKind::Approve => wire::CommandKind::Approve,
        CommandKind::Back => wire::CommandKind::Back,
        CommandKind::Retry => wire::CommandKind::Retry,
        CommandKind::Pause => wire::CommandKind::Pause,
        CommandKind::Resume => wire::CommandKind::Resume,
        CommandKind::Cancel => wire::CommandKind::Cancel,
    }
}

pub(crate) fn shop(Shopfront { repo_url, config }: Shopfront) -> wire::Shop {
    let (pipelines, problem) = match config {
        None => (Vec::new(), Some("还没读到工作仓库的流水线配置".to_owned())),
        Some(Err(problem)) => (Vec::new(), Some(problem)),
        Some(Ok(Config { pipelines })) => (pipelines, None),
    };
    wire::Shop { repo_url, pipelines: pipelines.into_iter().map(pipeline).collect(), problem }
}

fn pipeline(Pipeline { id, name, when, max_back, steps }: Pipeline) -> wire::PipelineView {
    let steps = steps.into_iter().map(|step| {
        let (human, team, skill, output) = match step.kind {
            StepKind::Human => (true, false, None, Vec::new()),
            StepKind::Session { skill, team, output } => {
                (false, team, skill.map(|skill| skill.name), output.into_iter().map(kind).collect())
            }
        };
        let back = step.back.map(|back| back.to_string());
        wire::StepView { id: step.id.to_string(), name: step.name, human, team, skill, output, back }
    });
    wire::PipelineView { id: id.to_string(), name, when, max_back, steps: steps.collect() }
}

pub(crate) fn order(order: Order) -> wire::OrderView {
    let (step, can) = (order.standing_at().map(ToString::to_string), order.can());
    let OrderId(number) = order.id;
    wire::OrderView {
        number,
        key: order.key.to_string(),
        title: order.spec.title().to_owned(),
        want: order.spec.want().to_owned(),
        skip: order.spec.skip().to_owned(),
        done: order.spec.done().to_owned(),
        by: order.by.to_string(),
        pipeline: pipeline(order.pipeline),
        pull: order.pull,
        step,
        state: state(order.stage),
        paused: order.paused,
        can: can.into_iter().map(command_kind).collect(),
        attempts: order.attempts.into_iter().map(attempt).collect(),
        placed_at_ms: order.placed_at_ms,
    }
}

fn state(stage: Stage) -> wire::OrderState {
    match stage {
        Stage::Opening => wire::OrderState::Opening,
        Stage::Queued { .. } => wire::OrderState::Queued,
        Stage::Working { run, since_ms, .. } => wire::OrderState::Working { run: run.to_string(), since_ms },
        Stage::Asking { .. } => wire::OrderState::Asking,
        Stage::Recording => wire::OrderState::Recording,
        Stage::Finishing => wire::OrderState::Finishing,
        Stage::Ready => wire::OrderState::Ready,
        Stage::Cancelling => wire::OrderState::Cancelling,
        Stage::Merged => wire::OrderState::Merged,
        Stage::Cancelled => wire::OrderState::Cancelled,
        Stage::Stopped { reason, .. } => wire::OrderState::Stopped { reason },
    }
}

fn attempt(attempt: Attempt) -> wire::AttemptView {
    let checks = attempt.checks.into_iter().map(|Check { what, verdict, note }| wire::Check {
        what,
        verdict: match verdict {
            Checked::Passed => wire::Checked::Passed,
            Checked::Failed => wire::Checked::Failed,
            Checked::Untested => wire::Checked::Untested,
        },
        note,
    });
    wire::AttemptView {
        step: attempt.step.to_string(),
        number: attempt.number,
        run: attempt.run.to_string(),
        verdict: verdict(attempt.verdict),
        back: attempt.back.map(|back| back.to_string()),
        by: attempt.by.map(|by| by.to_string()),
        note: attempt.note,
        checks: checks.collect(),
        files: attempt.files.iter().map(file).collect(),
        at_ms: attempt.at_ms,
    }
}

fn verdict(verdict: Verdict) -> wire::Verdict {
    match verdict {
        Verdict::Passed => wire::Verdict::Passed,
        Verdict::Rejected => wire::Verdict::Rejected,
        Verdict::Blocked => wire::Verdict::Blocked,
    }
}

pub(crate) fn event(Entry { seq, news }: Entry) -> wire::EventView {
    let text = |id: StepId| id.to_string();
    let kind = match news.kind {
        NewsKind::Placed { by } => wire::NewsView::Placed { by: by.to_string() },
        NewsKind::PullOpened { pull } => wire::NewsView::PullOpened { pull },
        NewsKind::Queued { step } => wire::NewsView::Queued { step: text(step) },
        NewsKind::Started { step, number } => wire::NewsView::Started { step: text(step), number },
        NewsKind::Delivered { step, number, verdict: how, note, files } => {
            wire::NewsView::Delivered { step: text(step), number, verdict: verdict(how), note, files }
        }
        NewsKind::Returned { from, to } => wire::NewsView::Returned { from: text(from), to: text(to) },
        NewsKind::Asking { step } => wire::NewsView::Asking { step: text(step) },
        NewsKind::Stopped { reason } => wire::NewsView::Stopped { reason },
        NewsKind::Commanded { by, command, step, note } => {
            let command = command_kind(command);
            wire::NewsView::Commanded { by: by.to_string(), command, step: step.map(text), note }
        }
        NewsKind::Finished => wire::NewsView::Finished,
        NewsKind::Merged => wire::NewsView::Merged,
        NewsKind::Cancelled => wire::NewsView::Cancelled,
    };
    let OrderId(order) = news.order;
    wire::EventView { seq, order, at_ms: news.at_ms, news: kind }
}

pub(crate) fn inputs(inputs: Vec<InputLink>) -> wire::Inputs {
    let files = inputs.into_iter().map(|InputLink { file, url, .. }| wire::Input {
        name: file.offer.name.to_string(),
        bytes: file.offer.bytes,
        md5: file.offer.md5.to_string(),
        url,
    });
    wire::Inputs { files: files.collect() }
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
        wire::RunResult::Delivered { session, verdict, note, checks, pull } => {
            let verdict = match verdict {
                wire::Verdict::Passed => Verdict::Passed,
                wire::Verdict::Rejected => Verdict::Rejected,
                wire::Verdict::Blocked => Verdict::Blocked,
            };
            let checks = checks.into_iter().map(|wire::Check { what, verdict, note }| Check {
                what,
                verdict: match verdict {
                    wire::Checked::Passed => Checked::Passed,
                    wire::Checked::Failed => Checked::Failed,
                    wire::Checked::Untested => Checked::Untested,
                },
                note,
            });
            let (session, checks) = (SessionId::parse(&session)?, checks.collect());
            Outcome::Delivered(Delivery { session, verdict, note, checks, description: pull })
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
            RunState::Answered { at_ms, answer } => {
                wire::RunState::Finished { at_ms, result: wire::RunEnd::Answered { answer } }
            }
            RunState::Delivered { at_ms, .. } => {
                wire::RunState::Finished { at_ms, result: wire::RunEnd::Delivered }
            }
            RunState::Failed { at_ms, reason } => {
                wire::RunState::Finished { at_ms, result: wire::RunEnd::Failed { reason } }
            }
        },
    }
}

pub(crate) fn machine((machine, online): (MachineId, bool)) -> wire::MachineView {
    wire::MachineView { machine: machine.to_string(), online }
}
