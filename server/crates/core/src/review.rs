use serde::{Deserialize, Serialize};

use crate::{Person, StepId};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReviewPolicy {
    pub revision: u64,
    pub skill: Option<StepId>,
    pub enabled: bool,
    pub auto_merge: bool,
    pub by: Option<Person>,
}
