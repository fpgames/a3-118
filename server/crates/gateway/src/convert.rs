use a3_core::{
    Advice, AdviceKind, Answer, App, Ask, Asked, Attempt, Check, Checked, Choice, Ci, CiRun, CiState, Code,
    Command, CommandKind, Config, Delivery, Draft, Engine, Entry, Fast, File, FileKind, FileName, Fit,
    FitState, Given, Look, MachineId, Md5, Model, NameError, NewsKind, Offer, OrderId, Outcome, Pipeline,
    PipelineId, Project, Prompt, PromptKind, Proposal, Question, Receipt, Remark, Renewal, Reply, RepoId,
    Run, RunId, RunState, SessionId, Skill, Stage, Step, StepId, StepKind, Tuning, Verdict, Wait,
};
use a3_protocol as wire;

use crate::{
    Author, Bench, HandedIn, InputLink, Lent, Link, Offered, Offers, Parcel, Shopfront, Shown, Station,
    Summary, Ticket,
};

pub(crate) fn work(Parcel { repo, author, work }: Parcel) -> wire::Work {
    wire::Work {
        permission: work.permission.map(permission),
        review: work.review.then_some(true),
        look: work.look.map(|OrderId(order)| order),
        run: work.run.to_string(),
        session: work.session.map(|id| id.to_string()),
        text: work.text,
        sheet: work.sheet,
        expects: work.expects.into_iter().map(kind).collect(),
        delivers: work.delivers,
        team: work.team,
        model: work.model.map(model),
        branch: match work.order {
            Some(_) if work.review => Some("HEAD".to_owned()),
            Some(OrderId(order)) => Some(format!("a3-118/{order}")),
            None => repo.as_ref().map(|_| "HEAD".to_owned()),
        },
        repo: repo.map(|repo| repo.to_string()),
        author: author.map(|Author { name, email }| wire::Author { name, email }),
    }
}

fn permission(mode: a3_core::Permission) -> wire::Permission {
    match mode {
        a3_core::Permission::Ask => wire::Permission::Ask,
        a3_core::Permission::Auto => wire::Permission::Auto,
        a3_core::Permission::BypassPermissions => wire::Permission::BypassPermissions,
    }
}

fn profile(profile: a3_core::Profile) -> wire::Profile {
    wire::Profile { permission: permission(profile.permission), model: profile.model.map(model) }
}

pub(crate) fn session(profile: wire::Profile) -> a3_core::Profile {
    let permission = match profile.permission {
        wire::Permission::Ask => a3_core::Permission::Ask,
        wire::Permission::Auto => a3_core::Permission::Auto,
        wire::Permission::BypassPermissions => a3_core::Permission::BypassPermissions,
    };
    a3_core::Profile { permission, model: profile.model.map(picked) }
}

pub(crate) fn model(model: Model) -> wire::Model {
    let Model { engine, provider, model, effort, fast, device, group, name, source } = model;
    let engine = match engine {
        Engine::ClaudeCode => wire::Engine::ClaudeCode,
        Engine::Codex => wire::Engine::Codex,
        Engine::Pi => wire::Engine::Pi,
        Engine::Acp => wire::Engine::Acp,
    };
    let fast = match fast {
        Fast::Off => wire::Fast::Off,
        Fast::On => wire::Fast::On,
        Fast::Ultra => wire::Fast::Ultra,
    };
    wire::Model { engine, provider, model, effort, fast, device, group, name, source }
}

pub(crate) fn picked(model: wire::Model) -> Model {
    let wire::Model { engine, provider, model, effort, fast, device, group, name, source } = model;
    let engine = match engine {
        wire::Engine::ClaudeCode => Engine::ClaudeCode,
        wire::Engine::Codex => Engine::Codex,
        wire::Engine::Pi => Engine::Pi,
        wire::Engine::Acp => Engine::Acp,
    };
    let fast = match fast {
        wire::Fast::Off => Fast::Off,
        wire::Fast::On => Fast::On,
        wire::Fast::Ultra => Fast::Ultra,
    };
    Model { engine, provider, model, effort, fast, device, group, name, source }
}

pub(crate) fn tuning(tuning: wire::Tuning) -> Result<Tuning, NameError> {
    let wire::Tuning { enabled, slots, pipelines, model, full_access, foreman } = tuning;
    let only = pipelines.map(|only| only.iter().map(|id| PipelineId::parse(id)).collect::<Result<_, _>>());
    Ok(Tuning {
        full_access: full_access.unwrap_or(false),
        foreman: foreman.unwrap_or(false),
        enabled,
        slots,
        pipelines: only.transpose()?,
        model: model.map(picked),
    })
}

pub(crate) fn drawn(view: wire::PipelineView) -> Result<Pipeline, NameError> {
    let wire::PipelineView { id, name, when, max_back, steps } = view;
    let steps = steps.into_iter().map(|step| {
        let wire::StepView { id, name, human, team, skill, output, back } = step;
        let kind = if human {
            StepKind::Human
        } else {
            let skill = skill.map(|name| Skill { name, text: String::new() });
            StepKind::Session { skill, team, output: output.into_iter().map(wanted).collect() }
        };
        let back = back.as_deref().map(StepId::parse).transpose()?;
        Ok(Step { id: StepId::parse(&id)?, name, back, kind })
    });
    let steps = steps.collect::<Result<_, NameError>>()?;
    Ok(Pipeline { id: PipelineId::parse(&id)?, name, when, max_back, steps })
}

pub(crate) fn skill(skill: wire::SkillText) -> Skill {
    Skill { name: skill.name, text: skill.text }
}

pub(crate) fn proposal(proposal: Proposal) -> wire::Proposal {
    let Proposal { number, url, title, at_ms } = proposal;
    wire::Proposal { number, url, title, at_ms }
}

pub(crate) fn bench(bench: Bench) -> wire::Workshop {
    let Bench { sessions, review, commit, config, chosen, running, proposal: waiting } = bench;
    let mut skills: Vec<wire::SkillText> = Vec::new();
    for pipeline in config.iter().flatten().flat_map(|config| &config.pipelines) {
        for step in &pipeline.steps {
            if let StepKind::Session { skill: Some(Skill { name, text }), .. } = &step.kind
                && skills.iter().all(|known| known.name != *name)
            {
                skills.push(wire::SkillText { name: name.clone(), text: text.clone() });
            }
        }
    }
    let wire::Shop { pipelines, problem, .. } =
        shop(Shopfront { repo_url: String::new(), config, foreman: false });
    let chosen = chosen.into_iter().map(|((pipeline, step), chosen)| wire::Chosen {
        pipeline: pipeline.to_string(),
        step: step.to_string(),
        model: Some(model(chosen)),
    });
    let running = running
        .into_iter()
        .map(|(pipeline, orders)| wire::Running { pipeline: pipeline.to_string(), orders });
    wire::Workshop {
        sessions: Some(wire::Sessions {
            revision: sessions.revision,
            development: profile(sessions.development),
            review: profile(sessions.review),
            by: sessions.by.map(|who| who.to_string()),
        }),
        review: Some(wire::ReviewPolicy {
            revision: review.revision,
            enabled: review.enabled,
            auto_merge: review.auto_merge,
            skill: review.skill.map(|name| name.to_string()),
            by: review.by.map(|person| person.to_string()),
        }),
        commit,
        problem,
        pipelines,
        skills,
        chosen: chosen.collect(),
        running: running.collect(),
        proposal: waiting.map(proposal),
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
        wire::Command::Answer { number, note } => Command::Answer { number, note },
        wire::Command::Say { note, now } => Command::Say { note, now },
        wire::Command::Start { pipeline } => {
            Command::Start { pipeline: pipeline.as_deref().map(PipelineId::parse).transpose()? }
        }
        wire::Command::Hand { to, now } => Command::Hand { to: OrderId(to), now },
        wire::Command::Pause => Command::Pause,
        wire::Command::Resume => Command::Resume,
        wire::Command::Cancel => Command::Cancel,
        wire::Command::Merge => Command::Merge,
    })
}

fn command_kind(kind: CommandKind) -> wire::CommandKind {
    match kind {
        CommandKind::Approve => wire::CommandKind::Approve,
        CommandKind::Back => wire::CommandKind::Back,
        CommandKind::Retry => wire::CommandKind::Retry,
        CommandKind::Answer => wire::CommandKind::Answer,
        CommandKind::Say => wire::CommandKind::Say,
        CommandKind::Start => wire::CommandKind::Start,
        CommandKind::Hand => wire::CommandKind::Hand,
        CommandKind::Pause => wire::CommandKind::Pause,
        CommandKind::Resume => wire::CommandKind::Resume,
        CommandKind::Cancel => wire::CommandKind::Cancel,
        CommandKind::Merge => wire::CommandKind::Merge,
    }
}

pub(crate) fn shop(Shopfront { repo_url, config, foreman }: Shopfront) -> wire::Shop {
    let (pipelines, problem) = match config {
        None => (Vec::new(), Some("还没读到工作仓库的流水线配置".to_owned())),
        Some(Err(problem)) => (Vec::new(), Some(problem)),
        Some(Ok(Config { pipelines, .. })) => (pipelines, None),
    };
    wire::Shop { repo_url, foreman, pipelines: pipelines.into_iter().map(pipeline).collect(), problem }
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

fn review_view(review: &a3_core::Review) -> wire::ReviewView {
    use a3_core::{Finding, Phase};
    let report = if let Phase::Posted(report) = &review.phase { Some(report) } else { None };
    let needs_help = review.needs_help();
    let next = if matches!(review.phase, Phase::Stopped(_)) {
        "请核对评审会话和材料，解决问题后点「重新评审」".to_owned()
    } else if let Some(r) = report
        && r.finding != Finding::Pass
    {
        r.next_step().unwrap_or_else(|| "请核对报告".to_owned())
    } else if review.block.is_empty() && report.is_some() && !review.policy.auto_merge {
        "请到 GitHub 核对报告，决定是否合并".to_owned()
    } else {
        review.block.clone()
    };
    wire::ReviewView {
        status: review.status().to_owned(),
        ci: review.ci.clone(),
        next,
        report: report.map(|r| r.text.clone()),
        needs_help,
        auto_merge: review.policy.auto_merge,
        base: review.version.as_ref().map(|v| v.base.clone()),
        head: review.version.as_ref().map(|v| v.head.clone()),
    }
}

pub(crate) fn order(Shown { order, wait, hearing, machine }: Shown, owner: bool) -> wire::OrderView {
    let (step, can) = (order.standing_at().map(ToString::to_string), order.can());
    let (OrderId(number), gazed) = (order.id, order.gazed_since());
    let over = matches!(order.stage, Stage::Merged | Stage::Cancelling | Stage::Cancelled);
    wire::OrderView {
        review: order.formal().map(|r| {
            let mut view = review_view(r);
            if order.review_queue().is_some()
                && let Some(permission) = order.sessions.review.override_for(true)
            {
                let status = if permission == a3_core::Permission::BypassPermissions {
                    "等待获准完全访问的评审机器（插件 0.14 或更新）"
                } else {
                    "等待支持会话权限的评审机器（插件 0.14 或更新）"
                };
                status.clone_into(&mut view.status);
                "请工厂主人核对机器授权、插件版本和接单状态".clone_into(&mut view.next);
            }
            view
        }),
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
        look: order.look.map(|one| look(*one)),
        state: state(order.stage, wait, machine.as_ref(), gazed),
        paused: order.paused,
        can: can.into_iter().filter(|kind| owner || *kind != CommandKind::Merge).map(command_kind).collect(),
        attempts: order.attempts.into_iter().map(attempt).collect(),
        answers: order.answers.into_iter().map(answer).collect(),
        remarks: order.remarks.into_iter().map(remark).collect(),
        hearing,
        placed_at_ms: order.placed_at_ms,
        ci: if over { None } else { ci(order.ci) },
        merging: order
            .merging
            .map(|merging| wire::MergingView { by: merging.by.to_string(), problem: merging.problem }),
    }
}

fn ci(Ci { runs, problem }: Ci) -> Option<wire::CiView> {
    let run = |CiRun { name, state, url }| {
        let state = match state {
            CiState::Failed => wire::CiState::Failed,
            CiState::Running => wire::CiState::Running,
            CiState::Passed => wire::CiState::Passed,
            CiState::Skipped => wire::CiState::Skipped,
        };
        wire::CiRunView { name, state, url }
    };
    let runs: Vec<_> = runs.into_iter().map(run).collect();
    (!runs.is_empty() || problem.is_some()).then_some(wire::CiView { runs, problem })
}

fn waiting(wait: Wait) -> wire::Wait {
    match wait {
        Wait::NoMachine => wire::Wait::NoMachine,
        Wait::NeedsPermission => wire::Wait::NeedsPermission,
        Wait::NeedsPlugin => wire::Wait::NeedsPlugin,
        Wait::NotTaken => wire::Wait::NotTaken,
        Wait::Paused => wire::Wait::Paused,
        Wait::Away => wire::Wait::Away,
        Wait::Unready => wire::Wait::Unready,
        Wait::Renewing => wire::Wait::Renewing,
        Wait::Busy => wire::Wait::Busy,
    }
}

fn look(look: Look) -> wire::LookView {
    let Look { picks, after, advice, .. } = look;
    let advice = advice.map(|Advice { kind, about, ours, pipeline, reason }| wire::AdviceView {
        kind: advice_kind(kind),
        about,
        ours,
        pipeline: pipeline.map(|pipeline| pipeline.to_string()),
        reason,
    });
    wire::LookView { picks, after: after.map(|OrderId(after)| after), advice }
}

fn advice_kind(kind: AdviceKind) -> wire::AdviceKind {
    match kind {
        AdviceKind::Go => wire::AdviceKind::Go,
        AdviceKind::Belongs => wire::AdviceKind::Belongs,
        AdviceKind::Same => wire::AdviceKind::Same,
        AdviceKind::Wait => wire::AdviceKind::Wait,
        AdviceKind::Clash => wire::AdviceKind::Clash,
        AdviceKind::Unclear => wire::AdviceKind::Unclear,
        AdviceKind::Failed => wire::AdviceKind::Failed,
    }
}

fn state(
    stage: Stage,
    wait: Option<Wait>,
    machine: Option<&MachineId>,
    gazed: Option<u64>,
) -> wire::OrderState {
    match stage {
        Stage::Looking => wire::OrderState::Looking { since_ms: gazed, wait: wait.map(waiting) },
        Stage::Advised => wire::OrderState::Advised,
        Stage::Waiting { on: OrderId(on) } => wire::OrderState::Waiting { on },
        Stage::Opening => wire::OrderState::Opening,
        Stage::Queued { .. } => wire::OrderState::Queued { wait: wait.map(waiting) },
        Stage::Working { run, since_ms, held, asked, .. } => {
            let machine = machine.map(ToString::to_string).unwrap_or_default();
            wire::OrderState::Working {
                run: run.to_string(),
                machine,
                since_ms,
                prompt: held.map(|held| shown_prompt(held.prompt)),
                asked: asked.map(|Asked { number, question, since_ms }| {
                    let wire::Question { question, choices } = shown_question(question);
                    wire::Asked { number, question, choices, since_ms }
                }),
            }
        }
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

fn checked(Check { what, verdict, note }: Check) -> wire::Check {
    let verdict = match verdict {
        Checked::Passed => wire::Checked::Passed,
        Checked::Failed => wire::Checked::Failed,
        Checked::Untested => wire::Checked::Untested,
    };
    wire::Check { what, verdict, note }
}

fn attempt(attempt: Attempt) -> wire::AttemptView {
    let checks = attempt.checks.into_iter().map(checked);
    wire::AttemptView {
        step: attempt.step.to_string(),
        number: attempt.number,
        run: attempt.run.to_string(),
        verdict: verdict(attempt.verdict),
        back: attempt.back.map(|back| back.to_string()),
        by: attempt.by.map(|by| by.to_string()),
        code: attempt.code.map(code),
        note: attempt.note,
        checks: checks.collect(),
        files: attempt.files.iter().map(file).collect(),
        at_ms: attempt.at_ms,
        used: attempt.used,
    }
}

fn remark(remark: Remark) -> wire::RemarkView {
    let Remark { number, by, text, at_ms, seen, .. } = remark;
    wire::RemarkView { number, by: by.to_string(), text, at_ms, seen }
}

fn answer(answer: Answer) -> wire::AnswerView {
    let Answer { number, step, question, by, text, at_ms, .. } = answer;
    let wire::Question { question, .. } = shown_question(question);
    wire::AnswerView { number, step: step.to_string(), question, by: by.to_string(), text, at_ms }
}

fn shown_question(Question { text, choices }: Question) -> wire::Question {
    let choices = choices.into_iter().map(|Choice { label, about }| wire::Pick { label, about });
    wire::Question { question: text, choices: choices.collect() }
}

pub(crate) fn question(wire::Question { question, choices }: wire::Question) -> Question {
    let choices = choices.into_iter().map(|wire::Pick { label, about }| Choice { label, about });
    Question { text: question, choices: choices.collect() }
}

pub(crate) fn reply(Reply { run, number, by, text }: Reply) -> wire::Reply {
    wire::Reply { run: run.to_string(), number, by: by.to_string(), text }
}

fn verdict(verdict: Verdict) -> wire::Verdict {
    match verdict {
        Verdict::Passed => wire::Verdict::Passed,
        Verdict::Rejected => wire::Verdict::Rejected,
        Verdict::Blocked => wire::Verdict::Blocked,
    }
}

pub(crate) fn event(Entry { seq, news, .. }: Entry) -> wire::EventView {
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
        NewsKind::Prompted { step, what } => {
            wire::NewsView::Prompted { step: text(step), what: prompt_kind(what) }
        }
        NewsKind::Pushed { step, commits, files } => {
            wire::NewsView::Pushed { step: text(step), commits, files }
        }
        NewsKind::Questioned { step, text: question } => {
            wire::NewsView::Questioned { step: text(step), question }
        }
        NewsKind::Answered { step } => wire::NewsView::Answered { step: text(step) },
        NewsKind::Stopped { reason } => wire::NewsView::Stopped { reason },
        NewsKind::Commanded { by, command, step, note } => {
            let command = command_kind(command);
            wire::NewsView::Commanded { by: by.to_string(), command, step: step.map(text), note }
        }
        NewsKind::Review { status } => wire::NewsView::Review { status },
        NewsKind::Looked { advice, about, reason } => {
            wire::NewsView::Looked { advice: advice_kind(advice), about, reason }
        }
        NewsKind::Released { on: OrderId(on) } => wire::NewsView::Released { on },
        NewsKind::Finished => wire::NewsView::Finished,
        NewsKind::Unmerged { reason } => wire::NewsView::Unmerged { reason },
        NewsKind::Merged => wire::NewsView::Merged,
        NewsKind::Cancelled => wire::NewsView::Cancelled,
    };
    let OrderId(order) = news.order;
    wire::EventView { seq, order, at_ms: news.at_ms, news: kind }
}

pub(crate) fn pushed(code: Code, page: &str) -> wire::Pushed {
    let Code { commit, commits, files, added, removed } = code;
    let page = Some(format!("{page}/blob/{commit}"));
    wire::Pushed { commit, commits, files, added, removed, page }
}

pub(crate) fn code(code: Code) -> wire::Code {
    let Code { commit, commits, files, added, removed } = code;
    wire::Code { commit, commits, files, added, removed }
}

fn prompt_kind(what: PromptKind) -> wire::PromptKind {
    match what {
        PromptKind::Approval => wire::PromptKind::Approval,
        PromptKind::Question => wire::PromptKind::Question,
        PromptKind::Plan => wire::PromptKind::Plan,
        PromptKind::Other => wire::PromptKind::Other,
    }
}

fn shown_prompt(Prompt { what, session, app }: Prompt) -> wire::Prompt {
    let app = match app {
        App::Cindy => wire::App::Cindy,
        App::Cindycn => wire::App::Cindycn,
    };
    wire::Prompt { what: prompt_kind(what), session: session.to_string(), app }
}

pub(crate) fn prompt(prompt: &wire::Prompt) -> Result<Prompt, NameError> {
    let what = match prompt.what {
        wire::PromptKind::Approval => PromptKind::Approval,
        wire::PromptKind::Question => PromptKind::Question,
        wire::PromptKind::Plan => PromptKind::Plan,
        wire::PromptKind::Other => PromptKind::Other,
    };
    let app = match prompt.app {
        wire::App::Cindy => App::Cindy,
        wire::App::Cindycn => App::Cindycn,
    };
    Ok(Prompt { what, session: SessionId::parse(&prompt.session)?, app })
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
        FileKind::Code => wire::FileKind::Code,
        FileKind::Other => wire::FileKind::Other,
    }
}

fn wanted(kind: wire::FileKind) -> FileKind {
    match kind {
        wire::FileKind::Image => FileKind::Image,
        wire::FileKind::Video => FileKind::Video,
        wire::FileKind::Model => FileKind::Model,
        wire::FileKind::Document => FileKind::Document,
        wire::FileKind::Code => FileKind::Code,
        wire::FileKind::Other => FileKind::Other,
    }
}

pub(crate) fn outcome(result: wire::RunResult) -> Result<Outcome, NameError> {
    Ok(match result {
        wire::RunResult::Answered { session, answer } => {
            Outcome::Answered { session: SessionId::parse(&session)?, answer }
        }
        wire::RunResult::Unfit { reason } => Outcome::Unfit { reason },
        wire::RunResult::Delivered { session, verdict, note, checks, title, pull, used } => {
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
            Outcome::Delivered(Delivery { session, verdict, note, checks, title, description: pull, used })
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

pub(crate) fn prepared(state: wire::ProjectState) -> Project {
    match state {
        wire::ProjectState::Preparing => Project::Preparing,
        wire::ProjectState::Ready => Project::Ready,
        wire::ProjectState::Broken { reason } => Project::Broken { reason },
    }
}

fn project(project: Project) -> wire::ProjectState {
    match project {
        Project::Preparing => wire::ProjectState::Preparing,
        Project::Ready => wire::ProjectState::Ready,
        Project::Broken { reason } => wire::ProjectState::Broken { reason },
    }
}

pub(crate) fn given(machines: Vec<wire::GiveMachine>) -> Result<Given, NameError> {
    let given = machines.into_iter().map(|wire::GiveMachine { machine, pipelines }| {
        let only =
            pipelines.map(|only| only.iter().map(|id| PipelineId::parse(id)).collect::<Result<_, _>>());
        Ok((MachineId::parse(&machine)?, only.transpose()?))
    });
    given.collect()
}

pub(crate) fn project_view(found: Summary, admin: bool) -> wire::ProjectView {
    let Summary { repo, shop: front, working, asking, waiting, doing, machines, online } = found;
    let listed = |orders: Vec<(OrderId, String, String)>| {
        let orders = orders.into_iter();
        orders.map(|(OrderId(order), title, step)| wire::Waiting { order, title, step }).collect()
    };
    let wire::Shop { repo_url, pipelines, problem, .. } = shop(front);
    wire::ProjectView {
        repo: repo.to_string(),
        repo_url,
        admin,
        working,
        asking,
        waiting: listed(waiting),
        doing: listed(doing),
        machines: machines.iter().map(ToString::to_string).collect(),
        online,
        pipelines: pipelines.into_iter().map(|pipeline| pipeline.name).collect(),
        problem,
    }
}

fn fit(Fit { skill: _, state, checks }: Fit) -> wire::FitView {
    let (state, note, at_ms) = match state {
        FitState::Checking { since_ms, .. } => (wire::FitKind::Checking, None, since_ms),
        FitState::Fit { at_ms } => (wire::FitKind::Fit, None, at_ms),
        FitState::Lacking { at_ms, note } => (wire::FitKind::Lacking, Some(note), at_ms),
    };
    wire::FitView { state, note, at_ms, checks: checks.into_iter().map(checked).collect() }
}

pub(crate) fn preview(front: Shopfront, ready_made: bool) -> wire::Preview {
    let wire::Shop { pipelines, problem, .. } = shop(front);
    wire::Preview { pipelines, ready_made, problem }
}

pub(crate) fn choices(offers: Offers, added: &[RepoId]) -> wire::Choices {
    let Offers { known, repos, more_url } = offers;
    let projects = repos.into_iter().map(|Offered { repo, private }| wire::Choice {
        added: added.iter().any(|known| known.is_same(&repo)),
        repo: repo.to_string(),
        private,
    });
    let again = "退出再登录一次，才看得到你能加的项目".to_owned();
    wire::Choices { projects: projects.collect(), more_url, problem: (!known).then_some(again) }
}

fn lent(Lent { repo, project: state, pipelines, fit: known }: Lent) -> wire::Lent {
    let pipelines = pipelines.map(|only| only.iter().map(ToString::to_string).collect());
    let (repo, project, fit) = (repo.to_string(), state.map(project), known.map(fit));
    wire::Lent { repo, fit, project, pipelines }
}

fn renewing(renewal: Renewal) -> wire::Renewal {
    match renewal {
        Renewal::Next => wire::Renewal::Next,
        Renewal::Going => wire::Renewal::Going,
        Renewal::Stuck => wire::Renewal::Stuck,
        Renewal::Asks => wire::Renewal::Asks,
        Renewal::Failing => wire::Renewal::Failing,
    }
}

pub(crate) fn machine(
    Station { machine, online, network, renewal, lent: theirs, doing }: Station,
) -> wire::MachineView {
    let Tuning { enabled, slots, model: usual, full_access, foreman, .. } = machine.tuning;
    let projects: Vec<_> = theirs.into_iter().map(lent).collect();
    let (state, pipelines) = match projects.as_slice() {
        [only] => (only.project.clone(), only.pipelines.clone()),
        _ => (None, None),
    };
    let doing = doing.into_iter().map(|doing| {
        let repo = Some(doing.repo.to_string());
        let (OrderId(order), title, step) = (doing.order, doing.title, doing.step);
        wire::Doing { order, title, step, since_ms: doing.since_ms, prompted: doing.prompted, repo }
    });
    wire::MachineView {
        renewal: renewal.map(renewing),
        network,
        machine: machine.id.to_string(),
        online,
        version: machine.version,
        seen_at_ms: machine.seen_at_ms,
        project: state,
        tuning: wire::Tuning {
            full_access: Some(full_access),
            foreman: Some(foreman),
            enabled,
            slots,
            pipelines,
            model: usual.map(model),
        },
        doing: doing.collect(),
        projects,
    }
}
