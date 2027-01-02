use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Check, MachineId, PipelineId, RunId};

const PART_LIMIT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    ClaudeCode,
    Codex,
    Pi,
    Acp,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fast {
    #[default]
    Off,
    On,
    Ultra,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub engine: Engine,
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub fast: Fast,
    pub device: Option<String>,
    pub group: Option<String>,
    pub name: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tuning {
    #[serde(default)]
    pub full_access: bool,
    #[serde(default)]
    pub foreman: bool,
    pub enabled: bool,
    pub slots: Option<usize>,
    pub pipelines: Option<BTreeSet<PipelineId>>,
    pub model: Option<Model>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub id: MachineId,
    pub tuning: Tuning,
    pub seen_at_ms: Option<u64>,
    #[serde(default)]
    pub version: Option<String>,
}

impl Engine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Pi => "pi",
            Self::Acp => "acp",
        }
    }
}

impl Fast {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "false",
            Self::On => "true",
            Self::Ultra => "ultrafast",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    NoMachine,
    NeedsPermission,
    NeedsPlugin,
    NotTaken,
    Paused,
    Away,
    Unready,
    Renewing,
    Busy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Project {
    Preparing,
    Ready,
    Broken { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FitState {
    Checking { run: RunId, since_ms: u64 },
    Fit { at_ms: u64 },
    Lacking { at_ms: u64, note: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fit {
    pub skill: String,
    pub state: FitState,
    pub checks: Vec<Check>,
}

impl Model {
    pub fn is_sound(&self) -> bool {
        let required = [&self.provider, &self.model, &self.name];
        let optional = [Some(&self.effort), Some(&self.source), self.device.as_ref(), self.group.as_ref()];
        let fits = |text: &String| text.len() <= PART_LIMIT && !text.contains(char::is_control);
        required.iter().all(|text| !text.is_empty() && fits(text)) && optional.into_iter().flatten().all(fits)
    }
}

impl Default for Tuning {
    fn default() -> Self {
        Self { full_access: false, foreman: false, enabled: true, slots: None, pipelines: None, model: None }
    }
}

impl Tuning {
    pub fn has_room(&self, taken: usize) -> bool {
        self.slots.is_none_or(|slots| taken < slots)
    }

    pub fn is_sound(&self) -> bool {
        self.slots != Some(0)
            && self.pipelines.as_ref().is_none_or(|only| !only.is_empty())
            && self.model.as_ref().is_none_or(Model::is_sound)
    }
}

impl Machine {
    pub fn new(id: MachineId) -> Self {
        Self { id, tuning: Tuning::default(), seen_at_ms: None, version: None }
    }

    pub fn takes(&self, pipeline: &PipelineId) -> bool {
        self.tuning.pipelines.as_ref().is_none_or(|only| only.contains(pipeline))
    }

    pub(crate) fn supports_review(&self) -> bool {
        self.plugin_at_least((0, 13, 0))
    }

    pub(crate) fn hears_remarks(&self) -> bool {
        self.plugin_at_least((0, 16, 0))
    }

    fn plugin_at_least(&self, minimum: (u32, u32, u32)) -> bool {
        self.version.as_deref().and_then(plugin_version).is_some_and(|v| v >= minimum)
    }
}

pub fn plugin_version(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.');
    let mut read = || {
        let part = parts.next()?;
        if part.starts_with('+') || part.len() > 1 && part.starts_with('0') {
            return None;
        }
        part.parse::<u32>().ok()
    };
    let version = (read()?, read()?, read()?);
    parts.next().is_none().then_some(version)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    Ask,
    Auto,
    BypassPermissions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub model: Option<Model>,
    pub permission: Permission,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sessions {
    pub revision: u64,
    pub development: Profile,
    pub review: Profile,
    pub by: Option<crate::Person>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self {
            revision: 0,
            development: Profile { model: None, permission: Permission::Auto },
            review: Profile { model: None, permission: Permission::Ask },
            by: None,
        }
    }
}

impl Profile {
    pub fn override_for(&self, review: bool) -> Option<Permission> {
        let usual = if review { Permission::Ask } else { Permission::Auto };
        (self.permission != usual).then_some(self.permission)
    }
}

impl Machine {
    pub fn allows(&self, permission: Option<Permission>) -> bool {
        let Some(mode) = permission else { return true };
        if mode == Permission::BypassPermissions && !self.tuning.full_access {
            return false;
        }
        self.plugin_at_least((0, 14, 0))
    }
}
