use serde::{Deserialize, Serialize};

use crate::{AdviceKind, CommandKind, OrderId, Person, PromptKind, RepoId, StepId, Verdict};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    pub order: OrderId,
    pub at_ms: u64,
    #[serde(flatten)]
    pub kind: NewsKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NewsKind {
    Placed { by: Person },
    PullOpened { pull: u64 },
    Queued { step: StepId },
    Started { step: StepId, number: u32 },
    Delivered { step: StepId, number: u32, verdict: Verdict, note: String, files: usize },
    Returned { from: StepId, to: StepId },
    Asking { step: StepId },
    Prompted { step: StepId, what: PromptKind },
    Answered { step: StepId },
    Questioned { step: StepId, text: String },
    Pushed { step: StepId, commits: u32, files: u32 },
    Stopped { reason: String },
    Commanded { by: Person, command: CommandKind, step: Option<StepId>, note: String },
    Review { status: String },
    Looked { advice: AdviceKind, about: Option<u64>, reason: String },
    Released { on: OrderId },
    Finished,
    Unmerged { reason: String },
    Merged,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub seq: u64,
    pub repo: RepoId,
    pub news: News,
}
