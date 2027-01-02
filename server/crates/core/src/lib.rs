mod ci;
mod factory;
mod file;
mod look;
mod machine;
mod name;
mod news;
mod order;
mod orders;
mod pipeline;
mod renew;
mod review;
mod works;
pub use ci::{Ci, CiRun, CiState};
pub use review::{Finding, Observation, Phase, Report, Review, ReviewPolicy, Version};

pub use factory::{
    Action, Ask, Changes, Event, Factory, Kept, Outcome, Receipt, Refusal, Reply, Run, RunKind, RunState,
    StepKey, Work,
};
pub use file::{File, FileKind, FileName, Md5, Offer};
pub use look::{Advice, AdviceKind, Glance, Glimpse, Jot, Look, OpenPull};
pub use machine::{
    Engine, Fast, Fit, FitState, Machine, Model, Permission, Profile, Project, Sessions, Tuning, Wait,
    plugin_version,
};
pub use name::{
    CommandKey, MachineId, NameError, OrderKey, Person, PipelineId, RepoId, RunId, SessionId, StepId,
};
pub use news::{Entry, News, NewsKind};
pub use order::{
    Answer, App, Asked, Attempt, Check, Checked, Choice, Code, Command, CommandKind, Delivery, Draft, Found,
    Held, MainSession, Merging, Order, OrderId, Placing, Prompt, PromptKind, Pull, PullState, Question,
    Remark, Spec, SpecError, Stage, Verdict, Write, closes, remarks,
};
pub use pipeline::{Config, ConfigError, Edit, Pipeline, Proposal, Skill, Step, StepKind};
pub use renew::{Renewal, Renews};
pub use works::{Given, Move, Site, Works};

pub const TEXT_LIMIT: usize = 30_000;
pub const ANSWER_LIMIT: usize = 100_000;
pub const RUN_LIMIT: usize = 10_000;
pub const ORDER_LIMIT: usize = 10_000;
pub const SPEC_LIMIT: usize = 8_000;
pub const SKILL_LIMIT: usize = 10_000;
pub const TEMPLATE_LIMIT: usize = 6_000;
pub const NOTE_LIMIT: usize = 3_000;
pub const CHECKS_LIMIT: usize = 50;
pub const CHECK_LIMIT: usize = 600;
pub const DESCRIPTION_LIMIT: usize = 50_000;
pub const PULL_TITLE_LIMIT: usize = 200;
pub const FILE_LIMIT_BYTES: u64 = 5 * 1024 * 1024 * 1024;
pub const FILES_PER_RUN: usize = 200;
