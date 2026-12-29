mod factory;
mod file;
mod name;

pub use factory::{Action, Ask, Event, Factory, Outcome, Receipt, Refusal, Run, RunState, Work};
pub use file::{File, FileKind, FileName, Md5, Offer};
pub use name::{MachineId, NameError, RunId, SessionId};

pub const TEXT_LIMIT: usize = 30_000;
pub const ANSWER_LIMIT: usize = 100_000;
pub const RUN_LIMIT: usize = 10_000;
pub const FILE_LIMIT_BYTES: u64 = 5 * 1024 * 1024 * 1024;
pub const FILES_PER_RUN: usize = 200;
