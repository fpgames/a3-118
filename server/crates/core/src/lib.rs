mod factory;
mod name;

pub use factory::{Action, Event, Factory, Outcome, Receipt, Refusal, Run, RunState, Work};
pub use name::{MachineId, NameError, RunId, SessionId};

pub const TEXT_LIMIT: usize = 30_000;
pub const ANSWER_LIMIT: usize = 100_000;
pub const RUN_LIMIT: usize = 10_000;
