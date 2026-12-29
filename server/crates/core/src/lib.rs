mod factory;
mod file;
mod name;
mod order;
mod orders;

pub use factory::{Action, Ask, Event, Factory, Outcome, Receipt, Refusal, Run, RunState, Work};
pub use file::{File, FileKind, FileName, Md5, Offer};
pub use name::{MachineId, NameError, OrderKey, RunId, SessionId, StepId};
pub use order::{
    Draft, Found, Order, OrderId, Pull, PullState, Spec, SpecError, Stage, Step, Verdict, Write, description,
};

pub const TEXT_LIMIT: usize = 30_000;
pub const ANSWER_LIMIT: usize = 100_000;
pub const RUN_LIMIT: usize = 10_000;
pub const ORDER_LIMIT: usize = 10_000;
pub const SPEC_LIMIT: usize = 12_000;
pub const TEMPLATE_LIMIT: usize = 12_000;
pub const DESCRIPTION_LIMIT: usize = 50_000;
pub const FILE_LIMIT_BYTES: u64 = 5 * 1024 * 1024 * 1024;
pub const FILES_PER_RUN: usize = 200;
