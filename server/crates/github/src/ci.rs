use std::collections::BTreeMap;

use a3_core::{Ci, CiRun, CiState, OrderId};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{GitHubError, Workspace};

const CHECKS: &str = include_str!("ci.graphql");
const AT_ONCE: usize = 50;
const NO_ENTRY: &str = "not accessible by integration";

#[derive(Deserialize)]
struct List<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
struct Pull {
    commits: List<Tip>,
}

#[derive(Deserialize)]
struct Tip {
    commit: Commit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    contexts: Contexts,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contexts {
    total_count: usize,
    nodes: Vec<Context>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename", rename_all_fields = "camelCase")]
enum Context {
    CheckRun {
        database_id: u64,
        name: String,
        status: String,
        conclusion: Option<String>,
        details_url: Option<String>,
        check_suite: Option<Suite>,
    },
    StatusContext {
        context: String,
        state: String,
        target_url: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Suite {
    workflow_run: Option<WorkflowRun>,
}

#[derive(Deserialize)]
struct WorkflowRun {
    workflow: Workflow,
}

#[derive(Deserialize)]
struct Workflow {
    name: String,
}

fn state(said: &str) -> CiState {
    match said {
        "SUCCESS" => CiState::Passed,
        "PENDING" | "EXPECTED" => CiState::Running,
        "NEUTRAL" | "SKIPPED" => CiState::Skipped,
        _ => CiState::Failed,
    }
}

fn safe(url: Option<String>) -> Option<String> {
    url.filter(|url| url.starts_with("https://"))
}

fn latest(contexts: Vec<Context>) -> Vec<CiRun> {
    let mut latest: BTreeMap<(Option<String>, String), (u64, CiRun)> = BTreeMap::new();
    for context in contexts {
        let (workflow, at, run) = match context {
            Context::CheckRun { database_id, name, status, conclusion, details_url, check_suite } => {
                let workflow = check_suite.and_then(|suite| suite.workflow_run).map(|run| run.workflow.name);
                let done = conclusion.filter(|_| status == "COMPLETED");
                let state = done.as_deref().map_or(CiState::Running, state);
                (workflow, database_id, CiRun { state, name, url: safe(details_url) })
            }
            Context::StatusContext { context, state: said, target_url } => {
                (None, 0, CiRun { state: state(&said), name: context, url: safe(target_url) })
            }
        };
        let known = latest.entry((workflow, run.name.clone())).or_insert_with(|| (at, run.clone()));
        if known.0 < at {
            *known = (at, run);
        }
    }
    let mut runs: Vec<_> = latest.into_values().map(|(_, run)| run).collect();
    runs.sort();
    runs
}

fn read(pull: Value) -> Result<Ci, GitHubError> {
    let pull: Pull = serde_json::from_value(pull).map_err(|_| GitHubError::Unreadable("检查的字段对不上"))?;
    let tip = pull.commits.nodes.into_iter().next().and_then(|tip| tip.commit.status_check_rollup);
    let Some(Rollup { contexts }) = tip else { return Ok(Ci::default()) };
    let problem = (contexts.total_count > contexts.nodes.len())
        .then(|| "检查太多，这里没列全，到 GitHub 上看".to_owned());
    Ok(Ci { runs: latest(contexts.nodes), problem })
}

impl Workspace {
    pub async fn ci(&mut self) -> Result<BTreeMap<OrderId, Ci>, GitHubError> {
        let open = self.open_pulls();
        let mut seen = BTreeMap::new();
        if open.is_empty() {
            return Ok(seen);
        }
        let home = self.home().await?;
        let name = home.path.rsplit('/').next().ok_or(GitHubError::Conflict)?;
        for some in open.chunks(AT_ONCE) {
            let asks: String = some
                .iter()
                .map(|(_, pull)| format!("p{pull}:pullRequest(number:{pull}){{...Checks}}"))
                .collect();
            let query = format!(
                "query FactoryCi($owner:String!,$name:String!){{repository(owner:$owner,name:$name){{{asks}}}}}\n{CHECKS}"
            );
            match self.api.mutate(&query, json!({ "owner": home.owner, "name": name })).await {
                Ok(mut reply) => {
                    for (order, pull) in some {
                        let pull = reply.pointer_mut(&format!("/data/repository/p{pull}")).map(Value::take);
                        seen.insert(*order, read(pull.unwrap_or_default())?);
                    }
                }
                Err(GitHubError::Refused { message, .. }) => {
                    let problem = if message.contains(NO_ENTRY) {
                        "工厂的 GitHub App 没有看检查的权限".to_owned()
                    } else {
                        format!("GitHub 不给看检查。{message}")
                    };
                    let blind = Ci { runs: Vec::new(), problem: Some(problem) };
                    seen.extend(some.iter().map(|(order, _)| (*order, blind.clone())));
                }
                Err(problem) => return Err(problem),
            }
        }
        Ok(seen)
    }
}

#[cfg(test)]
mod tests {
    use a3_core::CiState::{Failed, Passed, Running, Skipped};
    use serde_json::{Value, json};

    use super::read;

    fn run(id: u64, workflow: &str, name: &str, status: &str, conclusion: Option<&str>) -> Value {
        let suite = json!({ "workflowRun": { "workflow": { "name": workflow } } });
        let url = format!("https://example.com/{id}");
        json!({ "__typename": "CheckRun", "databaseId": id, "name": name, "status": status,
                "conclusion": conclusion, "detailsUrl": url, "checkSuite": suite })
    }

    fn pull(total: usize, contexts: &[Value]) -> Value {
        let rollup = json!({ "contexts": { "totalCount": total, "nodes": contexts } });
        json!({ "commits": { "nodes": [{ "commit": { "statusCheckRollup": rollup } }] } })
    }

    #[test]
    fn the_latest_run_of_each_check_counts() {
        let old = run(1, "test", "check", "COMPLETED", Some("CANCELLED"));
        let new = run(5, "test", "check", "QUEUED", None);
        let other = run(3, "lint", "check", "COMPLETED", Some("SUCCESS"));
        for contexts in [[old.clone(), new.clone(), other.clone()], [new, other, old]] {
            let ci = read(pull(3, &contexts)).unwrap();
            let seen: Vec<_> = ci.runs.iter().map(|run| (run.state, run.url.as_deref().unwrap())).collect();
            assert_eq!(seen, [(Running, "https://example.com/5"), (Passed, "https://example.com/3")]);
            assert!(ci.is_running() && ci.problem.is_none());
        }
    }

    #[test]
    fn every_ending_has_a_state_and_the_worst_comes_first() {
        let endings = [
            ("SUCCESS", Passed),
            ("SKIPPED", Skipped),
            ("NEUTRAL", Skipped),
            ("FAILURE", Failed),
            ("TIMED_OUT", Failed),
            ("CANCELLED", Failed),
            ("ACTION_REQUIRED", Failed),
        ];
        for (said, state) in endings {
            let ci = read(pull(1, &[run(1, "test", "check", "COMPLETED", Some(said))])).unwrap();
            assert_eq!(ci.runs.iter().map(|run| run.state).collect::<Vec<_>>(), [state], "{said}");
        }
        let status = |name: &str, state: &str, url: &str| json!({ "__typename": "StatusContext", "context": name, "state": state, "targetUrl": url });
        let contexts = [
            status("a", "SUCCESS", "https://example.com/a"),
            status("b", "PENDING", "javascript:alert(1)"),
            status("c", "ERROR", "https://example.com/c"),
        ];
        let runs = read(pull(3, &contexts)).unwrap().runs;
        let seen: Vec<_> = runs.iter().map(|run| (run.name.as_str(), run.state, run.url.is_some())).collect();
        assert_eq!(seen, [("c", Failed, true), ("b", Running, false), ("a", Passed, true)]);
    }

    #[test]
    fn no_checks_and_too_many_checks_are_told_apart() {
        let none = json!({ "commits": { "nodes": [{ "commit": { "statusCheckRollup": null } }] } });
        let none = read(none).unwrap();
        assert!(none.runs.is_empty() && none.problem.is_none());
        let many = read(pull(101, &[run(1, "test", "check", "COMPLETED", Some("SUCCESS"))])).unwrap();
        assert!(many.problem.is_some());
        assert!(read(Value::Null).is_err());
    }
}
