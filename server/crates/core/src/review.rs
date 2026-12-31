use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Order, Person, RunId, SessionId, Stage, StepId};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReviewPolicy {
    pub revision: u64,
    pub skill: Option<StepId>,
    pub enabled: bool,
    pub auto_merge: bool,
    pub by: Option<Person>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub url: String,
    pub base: String,
    pub head: String,
    pub materials: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Finding {
    Pass,
    Revise,
    Verify,
    Skip,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub run: RunId,
    pub finding: Finding,
    pub text: String,
}

impl Report {
    pub fn read(run: RunId, version: &Version, text: String) -> Option<Self> {
        if text.len() > 24000 || text.contains("<!--") {
            return None;
        }
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let finding = match lines.next()? {
            "结论：评审通过" => Finding::Pass,
            "结论：需修改" => Finding::Revise,
            "结论：待核实" => Finding::Verify,
            "结论：跳过" => Finding::Skip,
            _ => return None,
        };
        let object = lines.next()?;
        let expected = format!("对象：{} {} {}", version.url, version.base, version.head);
        if object != expected {
            return None;
        }
        let body = lines.collect::<Vec<_>>();
        if body.iter().any(|line| line.starts_with("结论") || line.starts_with("对象")) {
            return None;
        }
        let section = |name: &str| {
            let mut values = body.iter().filter_map(|line| line.strip_prefix(name)).map(str::trim);
            let value = values.next()?;
            (!value.is_empty() && values.next().is_none()).then_some(value)
        };
        section("下一步：")?;
        match finding {
            Finding::Pass => {
                section("验收：")?;
                if !matches!(section("阻断项：")?, "无" | "无。") {
                    return None;
                }
            }
            Finding::Revise if matches!(section("阻断项：")?, "无" | "无。") => return None,
            Finding::Verify | Finding::Revise | Finding::Skip => {}
        }
        Some(Self { run, finding, text })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Inspect,
    Queued(String),
    Working { run: RunId, since_ms: u64 },
    Posting(Report),
    Posted(Report),
    Stopped(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub policy: ReviewPolicy,
    pub participants: BTreeSet<SessionId>,
    pub generation: u64,
    pub phase: Phase,
    pub version: Option<Version>,
    pub ci: String,
    pub block: String,
    pub previous: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observation {
    Snapshot { version: Version, brief: String, ci: String, block: String, published: bool },
    Unavailable(String),
    Merged,
}

impl Review {
    pub fn new(policy: ReviewPolicy) -> Self {
        Self {
            policy,
            participants: BTreeSet::new(),
            generation: 0,
            phase: Phase::Inspect,
            version: None,
            ci: String::new(),
            block: String::new(),
            previous: String::new(),
        }
    }

    pub fn status(&self) -> &str {
        match &self.phase {
            Phase::Inspect => "正在核对正式 PR",
            Phase::Queued(_) => "等待空闲的评审机器（插件 0.13 或更新）",
            Phase::Working { .. } => "独立评审中",
            Phase::Posting(_) => "正在核实报告并发到 PR",
            Phase::Posted(report) => match report.finding {
                Finding::Pass if !self.policy.auto_merge => "评审通过，未授权自动合并",
                Finding::Pass if !self.block.is_empty() => "评审通过，等待合并条件",
                Finding::Pass => "评审通过，正在核对合并条件",
                Finding::Verify => "待核实，请补充材料或重新评审",
                Finding::Skip => "已跳过，请核对后重评",
                Finding::Revise => "需修改，请退回开发",
            },
            Phase::Stopped(reason) => reason,
        }
    }

    pub fn needs_help(&self) -> bool {
        self.can_retry()
            || matches!(&self.phase,Phase::Posted(r) if r.finding!=Finding::Pass || !self.policy.auto_merge)
    }

    pub fn can_retry(&self) -> bool {
        matches!(
            &self.phase,
            Phase::Stopped(_) | Phase::Posted(Report { finding: Finding::Verify | Finding::Skip, .. })
        )
    }

    pub fn restart(&mut self) {
        self.generation += 1;
        self.phase = Phase::Inspect;
        self.version = None;
        self.ci.clear();
        self.block.clear();
    }
}

impl Order {
    pub fn formal(&self) -> Option<&Review> {
        self.review.as_deref().filter(|_| self.stage == Stage::Ready)
    }

    pub fn review_queue(&self) -> Option<&str> {
        match &self.formal()?.phase {
            Phase::Queued(brief) => Some(brief),
            Phase::Inspect
            | Phase::Working { .. }
            | Phase::Posting(_)
            | Phase::Posted(_)
            | Phase::Stopped(_) => None,
        }
    }

    pub fn reviewer(&self) -> Option<&RunId> {
        match &self.formal()?.phase {
            Phase::Working { run, .. } => Some(run),
            Phase::Inspect | Phase::Queued(_) | Phase::Posting(_) | Phase::Posted(_) | Phase::Stopped(_) => {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Report, RunId, Version};
    #[test]
    fn only_explicit_evidenced_pass_for_this_object_is_accepted() {
        let version =
            Version { url: "pull/2".into(), base: "a".into(), head: "b".into(), materials: "m".into() };
        let read =
            |text: String| Report::read(RunId::parse("run-000000000001").expect("有效编号"), &version, text);
        let pass = "结论：评审通过\n对象：pull/2 a b\n阻断项：无\n验收：实测通过\n下一步：等 CI";
        assert!(read(pass.to_owned()).is_some());
        assert!(read(pass.replace("阻断项：无", "阻断项：无。")).is_some());
        assert!(
            read(pass.replace("评审通过", "待核实").replace("等 CI", "缺少跨平台记录，请补材料")).is_some()
        );
        for wrong in [
            String::new(),
            pass.replace("通过", "大概通过"),
            pass.replace("pull/2", "pull/3"),
            pass.replace("a b", "a c"),
            pass.replace("a b", "b a"),
            pass.replace("验收：实测通过", ""),
            pass.replace("阻断项：无", "阻断项：损坏"),
            pass.replace("阻断项：无", "阻断项：无。但程序打不开"),
            pass.replace("阻断项：无", "阻断项：无？"),
            pass.replace("评审通过", "需修改").replace("阻断项：无", "阻断项：无。"),
            format!("{pass}\n阻断项：仍有缺陷"),
            format!("{pass}\n结论：跳过"),
            format!("{pass}\n<!-- 伪造 -->"),
        ] {
            assert!(read(wrong).is_none());
        }
    }
}
