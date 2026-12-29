use std::collections::{BTreeMap, BTreeSet};

use crate::{ANSWER_LIMIT, MachineId, RUN_LIMIT, RunId, SessionId, TEXT_LIMIT};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Answered { session: SessionId, answer: String },
    Failed { session: Option<SessionId>, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Waiting,
    Sent,
    Finished { at_ms: u64, outcome: Outcome },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub id: RunId,
    pub machine: MachineId,
    pub text: String,
    pub session: Option<SessionId>,
    pub asked_at_ms: u64,
    pub state: RunState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub run: RunId,
    pub session: Option<SessionId>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Connected { machine: MachineId },
    Disconnected { machine: MachineId },
    Asked { run: RunId, machine: MachineId, text: String, continues: Option<RunId>, at_ms: u64 },
    Finished { run: RunId, machine: MachineId, outcome: Outcome, at_ms: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Send { machine: MachineId, work: Work },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receipt {
    Applied,
    AlreadyDone,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("没有这台机器：{0}")]
    UnknownMachine(MachineId),
    #[error("没有这个执行编号：{0}")]
    UnknownRun(RunId),
    #[error("执行编号重复：{0}")]
    RepeatedRun(RunId),
    #[error("{0} 不是派给这台机器的")]
    NotYours(RunId),
    #[error("{0} 还没有可以接着聊的会话")]
    NothingToContinue(RunId),
    #[error("{0} 的会话在另一台机器上")]
    SessionElsewhere(RunId),
    #[error("要说的话不能为空，也不能超过 {TEXT_LIMIT} 字节")]
    BadText,
    #[error("回答超过 {ANSWER_LIMIT} 字节")]
    AnswerTooLong,
    #[error("记录已满，最多 {RUN_LIMIT} 条")]
    Full,
}

#[derive(Debug)]
pub struct Factory {
    machines: BTreeSet<MachineId>,
    online: BTreeSet<MachineId>,
    runs: BTreeMap<RunId, Run>,
    order: Vec<RunId>,
}

impl Factory {
    pub fn new(machines: impl IntoIterator<Item = MachineId>) -> Self {
        Self {
            machines: machines.into_iter().collect(),
            online: BTreeSet::new(),
            runs: BTreeMap::new(),
            order: Vec::new(),
        }
    }

    pub fn run(&self, id: &RunId) -> Option<&Run> {
        self.runs.get(id)
    }

    pub fn runs(&self) -> impl Iterator<Item = &Run> {
        self.order.iter().filter_map(|id| self.runs.get(id))
    }

    pub fn machines(&self) -> impl Iterator<Item = (&MachineId, bool)> {
        self.machines.iter().map(|machine| (machine, self.online.contains(machine)))
    }

    pub fn apply(&mut self, event: Event) -> Result<(Receipt, Vec<Action>), Refusal> {
        match event {
            Event::Connected { machine } => self.connect(machine),
            Event::Disconnected { machine } => {
                self.online.remove(&machine);
                Ok((Receipt::Applied, Vec::new()))
            }
            Event::Asked { run, machine, text, continues, at_ms } => {
                self.ask(run, machine, text, continues, at_ms)
            }
            Event::Finished { run, machine, outcome, at_ms } => self.finish(&run, &machine, outcome, at_ms),
        }
    }

    fn connect(&mut self, machine: MachineId) -> Result<(Receipt, Vec<Action>), Refusal> {
        if !self.machines.contains(&machine) {
            return Err(Refusal::UnknownMachine(machine));
        }
        let mut actions = Vec::new();
        for id in &self.order {
            let Some(run) = self.runs.get_mut(id) else { continue };
            if run.machine == machine && !matches!(run.state, RunState::Finished { .. }) {
                run.state = RunState::Sent;
                actions.push(Action::Send { machine: machine.clone(), work: work(run) });
            }
        }
        self.online.insert(machine);
        Ok((Receipt::Applied, actions))
    }

    fn ask(
        &mut self,
        id: RunId,
        machine: MachineId,
        text: String,
        continues: Option<RunId>,
        at_ms: u64,
    ) -> Result<(Receipt, Vec<Action>), Refusal> {
        if text.trim().is_empty() || text.len() > TEXT_LIMIT {
            return Err(Refusal::BadText);
        }
        if !self.machines.contains(&machine) {
            return Err(Refusal::UnknownMachine(machine));
        }
        if self.runs.contains_key(&id) {
            return Err(Refusal::RepeatedRun(id));
        }
        if self.runs.len() >= RUN_LIMIT {
            return Err(Refusal::Full);
        }
        let session = continues.map(|earlier| self.session_of(earlier, &machine)).transpose()?;
        let online = self.online.contains(&machine);
        let state = if online { RunState::Sent } else { RunState::Waiting };
        let run = Run { id: id.clone(), machine: machine.clone(), text, session, asked_at_ms: at_ms, state };
        let actions = if online { vec![Action::Send { machine, work: work(&run) }] } else { Vec::new() };
        self.runs.insert(id.clone(), run);
        self.order.push(id);
        Ok((Receipt::Applied, actions))
    }

    fn session_of(&self, earlier: RunId, machine: &MachineId) -> Result<SessionId, Refusal> {
        let Some(run) = self.runs.get(&earlier) else { return Err(Refusal::UnknownRun(earlier)) };
        if &run.machine != machine {
            return Err(Refusal::SessionElsewhere(earlier));
        }
        let session = match &run.state {
            RunState::Finished { outcome: Outcome::Answered { session, .. }, .. } => Some(session.clone()),
            RunState::Finished { outcome: Outcome::Failed { session, .. }, .. } => session.clone(),
            RunState::Waiting | RunState::Sent => None,
        };
        session.ok_or(Refusal::NothingToContinue(earlier))
    }

    fn finish(
        &mut self,
        id: &RunId,
        machine: &MachineId,
        outcome: Outcome,
        at_ms: u64,
    ) -> Result<(Receipt, Vec<Action>), Refusal> {
        let Some(run) = self.runs.get_mut(id) else { return Err(Refusal::UnknownRun(id.clone())) };
        if &run.machine != machine {
            return Err(Refusal::NotYours(id.clone()));
        }
        if matches!(run.state, RunState::Finished { .. }) {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        let length = match &outcome {
            Outcome::Answered { answer, .. } => answer.len(),
            Outcome::Failed { reason, .. } => reason.len(),
        };
        if length > ANSWER_LIMIT {
            return Err(Refusal::AnswerTooLong);
        }
        run.state = RunState::Finished { at_ms, outcome };
        Ok((Receipt::Applied, Vec::new()))
    }
}

fn work(run: &Run) -> Work {
    Work { run: run.id.clone(), session: run.session.clone(), text: run.text.clone() }
}
