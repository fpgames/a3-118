use std::time::Duration;

use a3_core::{OrderId, Person};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::sleep;
use tracing::warn;

use crate::{GitHubError, Workspace, api::Api};

const WAYS: [&str; 3] = ["squash", "merge", "rebase"];
const TRIES: u32 = 4;
const PAUSE: Duration = Duration::from_millis(700);
const SETTLED: [&str; 4] = ["status check", "approving review", "protected ref", "conflict"];
const REASONS: [(&str, &str); 5] = [
    ("status check", "必需的检查还没有通过，过了再点一次"),
    ("approving review", "还缺人在 GitHub 上批准"),
    ("Cannot update this protected ref", "GitHub 的规则没有放行工厂。把工厂的 App 加进那条规则的放行名单"),
    ("conflict", "和主线有冲突。退回去让它先合进最新的主线"),
    ("not mergeable", "GitHub 说现在合不了，多半是和主线有冲突，或者检查还没有通过"),
];

#[derive(Deserialize)]
struct Shown {
    state: String,
    #[serde(default)]
    merged: bool,
    #[serde(default)]
    draft: bool,
    head: Tip,
    base: Tip,
}

#[derive(Deserialize)]
struct Tip {
    #[serde(rename = "ref", default)]
    branch: String,
    sha: String,
}

impl Workspace {
    pub(crate) async fn merge(
        &mut self,
        order: OrderId,
        pull: u64,
        commit: Option<&str>,
        by: &Person,
    ) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let path = format!("{}/pulls/{pull}", home.path);
        let gone = || GitHubError::Unmergeable(format!("找不到 PR #{pull}"));
        let shown: Shown = self.api.get(&path).await?.ok_or_else(gone)?;
        if shown.merged {
            return Ok(());
        }
        if let Some(reason) = unfit(&shown, commit, &home.branch) {
            return Err(GitHubError::Unmergeable(reason.to_owned()));
        }
        merge(&self.api, &format!("{path}/merge"), Some(&shown.head.sha)).await.map_err(explained)?;
        let told = json!({ "body": format!("{by} 在工厂里点了合并。") });
        let path = format!("{}/issues/{}/comments", home.path, order.0);
        if let Err(problem) = self.api.send::<Value>(Method::POST, &path, &told).await {
            warn!(%order, "合并了，谁点的没有写进 Issue。{problem}");
        }
        Ok(())
    }
}

fn unfit(shown: &Shown, commit: Option<&str>, main: &str) -> Option<&'static str> {
    match shown {
        Shown { state, .. } if state != "open" => Some("PR 已经关了"),
        Shown { draft: true, .. } => Some("PR 又变回了草稿"),
        Shown { base, .. } if base.branch != main => Some("PR 不是合进主线的"),
        Shown { head, .. } if commit.is_some_and(|commit| commit != head.sha) => {
            Some("PR 上有不是工厂交的提交。到 GitHub 看过再合，或者退回去重新交")
        }
        _ => None,
    }
}

fn explained(problem: GitHubError) -> GitHubError {
    let GitHubError::Refused { message, .. } = &problem else {
        return match problem {
            GitHubError::Conflict => GitHubError::Unmergeable("PR 刚刚又有了新提交，看过再点一次".to_owned()),
            other => other,
        };
    };
    let known = REASONS.iter().find(|(sign, _)| message.to_lowercase().contains(&sign.to_lowercase()));
    let said = message.split_whitespace().collect::<Vec<_>>().join(" ");
    GitHubError::Unmergeable(match known {
        Some((_, reason)) => format!("{reason}。GitHub 的原话：{said}"),
        None => format!("GitHub 不让合：{said}"),
    })
}

fn is_settled(message: &str) -> bool {
    let message = message.to_lowercase();
    SETTLED.iter().any(|sign| message.contains(sign))
}

pub(crate) async fn merge(api: &Api, path: &str, sha: Option<&str>) -> Result<(), GitHubError> {
    let mut ways = WAYS.iter().peekable();
    let mut tries = 0;
    loop {
        let way = ways.peek().copied().unwrap_or(&"merge");
        let body = match sha {
            Some(sha) => json!({ "merge_method": way, "sha": sha }),
            None => json!({ "merge_method": way }),
        };
        match api.send::<Value>(Method::PUT, path, &body).await {
            Ok(_) => return Ok(()),
            Err(GitHubError::Refused { status: 405, message }) if message.contains("not allowed") => {
                ways.next();
                if ways.peek().is_none() {
                    return Err(GitHubError::Refused { status: 405, message });
                }
            }
            Err(GitHubError::Refused { status: 405, message }) if tries < TRIES && !is_settled(&message) => {
                tries += 1;
                sleep(PAUSE).await;
            }
            Err(problem) => return Err(problem),
        }
    }
}
