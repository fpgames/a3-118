use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiState {
    Failed,
    Running,
    Passed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CiRun {
    pub state: CiState,
    pub name: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ci {
    pub runs: Vec<CiRun>,
    pub problem: Option<String>,
}

impl Ci {
    pub fn is_running(&self) -> bool {
        self.runs.iter().any(|run| run.state == CiState::Running)
    }
}
