use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::{Result, nodes};
use crate::{GitHubError, Workspace, page::read_moment, workspace::Home};

fn invalid(reason: &'static str) -> GitHubError {
    GitHubError::Unreadable(reason)
}

struct Rules {
    required: BTreeMap<String, Option<u64>>,
    approvals: u64,
}

impl Rules {
    fn read(pr: &Value, rules: &[Value]) -> Result<Self> {
        let protection = &pr["baseRef"]["branchProtectionRule"];
        let mut approvals = protection["requiredApprovingReviewCount"].as_u64().unwrap_or_default();
        if protection["requiresApprovingReviews"] == true {
            approvals = approvals.max(1);
        }
        let mut required = BTreeMap::new();
        if let Some(names) = protection["requiredStatusCheckContexts"].as_array() {
            for name in names {
                required.insert(name.as_str().ok_or(invalid("缺少必需检查名称"))?.to_owned(), None);
            }
        }
        for rule in rules {
            let params = &rule["parameters"];
            match rule["type"].as_str() {
                Some("pull_request") => {
                    approvals = approvals.max(
                        params["required_approving_review_count"].as_u64().ok_or(invalid("缺少审批要求"))?,
                    );
                }
                Some("required_status_checks") => {
                    for check in
                        params["required_status_checks"].as_array().ok_or(invalid("缺少必需检查清单"))?
                    {
                        let name = check["context"].as_str().ok_or(invalid("缺少必需检查名称"))?;
                        let app = check["integration_id"].as_u64();
                        let known = required.entry(name.to_owned()).or_default();
                        if app.is_some() && known.is_some() && app != *known {
                            return Err(invalid("同名检查有不同的来源要求"));
                        }
                        *known = app.or(*known);
                    }
                }
                Some("workflows" | "merge_queue") => {
                    return Err(invalid("请通过仓库的必需工作流或合并队列处理"));
                }
                None => return Err(invalid("缺少主线规则")),
                Some(_) => {}
            }
        }
        Ok(Self { required, approvals })
    }
}

fn threshold(pr: &Value) -> Result<u64> {
    let events = pr["timelineItems"]["nodes"].as_array().ok_or(invalid("取不到转正时间"))?;
    let at = if let Some(event) = events.last() {
        if event["__typename"] != "ReadyForReviewEvent" {
            return Err(invalid("等待转正记录"));
        }
        &event["createdAt"]
    } else {
        &pr["createdAt"]
    };
    let when = |at: &Value| at.as_str().and_then(read_moment).ok_or(invalid("缺少 PR 时间"));
    let ready = when(at)?;
    if pr["lastEditedAt"].is_null() { Ok(ready) } else { Ok(ready.max(when(&pr["lastEditedAt"])?)) }
}

fn runs(pr: &Value, rules: &mut Rules) -> Result<BTreeSet<u64>> {
    let after = threshold(pr)?;
    if rules.required.is_empty()
        && pr.pointer("/commits/nodes/0/commit/statusCheckRollup") == Some(&Value::Null)
    {
        return Err(invalid("未识别到必需 CI，请核对主线保护规则"));
    }
    let contexts =
        pr.pointer("/commits/nodes/0/commit/statusCheckRollup/contexts").ok_or(invalid("等待正式必需 CI"))?;
    let checks = nodes(contexts)?;
    for check in checks {
        if check["isRequired"] == true {
            let name = check["name"].as_str().ok_or(invalid("无法核实必需状态的正式触发来源，请人工核对"))?;
            rules.required.entry(name.to_owned()).or_default();
        }
    }
    if rules.required.is_empty() {
        return Err(invalid("未识别到必需 CI，请核对主线保护规则"));
    }
    let mut ids = BTreeSet::new();
    for (name, app) in &rules.required {
        let mut found = checks.iter().filter(|check| {
            check["name"] == *name
                && check["isRequired"] == true
                && app.is_none_or(|id| check["checkSuite"]["app"]["databaseId"] == id)
        });
        let check = found.next().ok_or(invalid("等待必需检查及指定来源"))?;
        if found.next().is_some() {
            return Err(invalid("同名检查有多份结果，请人工核对"));
        }
        let run = &check["checkSuite"]["workflowRun"];
        if run["event"] != "pull_request"
            || run["createdAt"].as_str().and_then(read_moment).is_none_or(|at| at < after)
        {
            return Err(invalid("等待本次正式 PR 触发的检查"));
        }
        if check["status"] != "COMPLETED" {
            return Err(invalid("正式必需 CI 运行中"));
        }
        if check["conclusion"] != "SUCCESS" {
            return Err(invalid("正式必需 CI 未成功，请查看检查结果"));
        }
        ids.insert(run["databaseId"].as_u64().ok_or(invalid("缺少 CI 执行编号"))?);
    }
    Ok(ids)
}

fn latest(list: &Value, pr: &Value, id: u64) -> bool {
    let Some(history) = list["workflow_runs"].as_array() else { return false };
    if list["total_count"].as_u64() != u64::try_from(history.len()).ok() {
        return false;
    }
    let Some(run) = history.iter().find(|r| r["id"] == id) else { return false };
    let Some(workflow) = run["workflow_id"].as_u64() else { return false };
    let Some(number) = run["run_number"].as_u64() else { return false };
    official(run, pr, id)
        && history
            .iter()
            .filter(|r| r["workflow_id"] == workflow)
            .all(|r| r["run_number"].as_u64().is_some_and(|n| n <= number))
}

fn official(run: &Value, pr: &Value, id: u64) -> bool {
    let belongs = run["pull_requests"].as_array().is_some_and(|pulls| {
        pulls.iter().any(|p| {
            p["number"] == pr["number"]
                && p["head"]["sha"] == pr["headRefOid"]
                && p["base"]["sha"] == pr["baseRefOid"]
        })
    });
    belongs
        && run["id"] == id
        && run["head_sha"] == pr["headRefOid"]
        && run["event"] == "pull_request"
        && run["status"] == "completed"
        && run["conclusion"] == "success"
        && run["run_attempt"].as_u64().is_some_and(|attempt| {
            pr.pointer("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
                .and_then(Value::as_array)
                .is_some_and(|checks| {
                    checks.iter().any(|check| {
                        let workflow = &check["checkSuite"]["workflowRun"];
                        workflow["databaseId"] == id && workflow["runAttempt"] == attempt
                    })
                })
        })
}

fn discussion(pr: &Value, approvals: u64) -> Result<()> {
    if nodes(&pr["reviewThreads"])?.iter().any(|thread| thread["isResolved"] != true) {
        return Err(invalid("请先处理未解决的讨论"));
    }
    if !matches!(pr["reviewDecision"].as_str(), Some("APPROVED") | None)
        || (approvals > 0 && pr["reviewDecision"] != "APPROVED")
    {
        return Err(invalid("等待项目要求的审批"));
    }
    let mut approved = BTreeSet::new();
    let mut objections = BTreeSet::new();
    for review in nodes(&pr["reviews"])? {
        let Some(by) = review["author"]["login"].as_str() else {
            if review["state"] == "CHANGES_REQUESTED" {
                return Err(invalid("仍有要求修改的评审"));
            }
            continue;
        };
        if matches!(review["state"].as_str(), Some("DISMISSED" | "CHANGES_REQUESTED" | "APPROVED")) {
            approved.remove(by);
            if review["state"] == "CHANGES_REQUESTED" {
                objections.insert(by);
            } else if review["state"] == "APPROVED" {
                objections.remove(by);
            }
            if review["state"] == "APPROVED" && review["commit"]["oid"] == pr["headRefOid"] {
                approved.insert(by);
            }
        }
    }
    if !objections.is_empty() {
        return Err(invalid("仍有要求修改的评审"));
    }
    if u64::try_from(approved.len()).unwrap_or_default() < approvals {
        return Err(invalid("当前提交的批准数还不够"));
    }
    if pr["mergeable"] != "MERGEABLE" || pr["mergeStateStatus"] != "CLEAN" {
        return Err(invalid("请核对冲突、主线同步和仓库限制"));
    }
    Ok(())
}

impl Workspace {
    async fn checks(&self, home: &Home, pr: &Value) -> Result<Rules> {
        let path = format!("{}/rules/branches/{}?per_page=100", home.path, home.branch);
        let branch: Vec<Value> = self.api.list(&path).await?;
        let mut rules = Rules::read(pr, &branch)?;
        let ids = runs(pr, &mut rules)?;
        let head = pr["headRefOid"].as_str().ok_or(GitHubError::Conflict)?;
        let path = format!("{}/actions/runs?head_sha={head}&event=pull_request&per_page=100", home.path);
        let list: Value = self.api.get(&path).await?.ok_or(invalid("看不到 CI 执行记录"))?;
        for id in ids {
            if !latest(&list, pr, id) {
                return Err(invalid("请核对最新 CI 是否对应当前正式 PR 和版本"));
            }
        }
        Ok(rules)
    }

    async fn can_merge(&self, home: &Home, pr: &Value, rules: &Rules) -> Result<()> {
        discussion(pr, rules.approvals)?;
        let base = pr["baseRefOid"].as_str().ok_or(GitHubError::Conflict)?;
        let head = pr["headRefOid"].as_str().ok_or(GitHubError::Conflict)?;
        let path = format!("{}/compare/{base}...{head}?per_page=1", home.path);
        let diff: Value = self.api.get(&path).await?.ok_or(invalid("取不到主线比较"))?;
        if diff["status"] != "ahead" || diff["behind_by"] != 0 || diff["merge_base_commit"]["sha"] != base {
            return Err(invalid("请先同步主线，更新后自动复审"));
        }
        Ok(())
    }

    pub(super) async fn gate(&self, home: &Home, pr: &Value) -> (String, String) {
        match self.checks(home, pr).await {
            Ok(rules) => {
                let block = self
                    .can_merge(home, pr, &rules)
                    .await
                    .err()
                    .map(|error| reason(&error))
                    .unwrap_or_default();
                (format!("正式必需 CI 全部成功（{} 项）", rules.required.len()), block)
            }
            Err(error) => (reason(&error), "请等待或核对正式 CI，工厂会重新检查".into()),
        }
    }
}

fn reason(error: &GitHubError) -> String {
    if let GitHubError::Unreadable(reason) = error {
        (*reason).to_owned()
    } else {
        format!("核对仓库规则或 CI 失败。{error}")
    }
}

#[cfg(test)]
mod tests {
    use super::{Rules, discussion, latest, official, reason, runs};
    use serde_json::{Value, json};

    const PATH: &str = "/commits/nodes/0/commit/statusCheckRollup/contexts/nodes/0";
    fn request() -> Value {
        let check = json!({"isRequired":true,"name":"test","status":"COMPLETED","conclusion":"SUCCESS",
            "checkSuite":{"app":{"databaseId":42},"workflowRun":{"databaseId":9,"event":"pull_request","createdAt":"2025-03-04T05:06:10Z","runAttempt":2}}});
        let contexts = json!({"pageInfo":{"hasNextPage":false},"nodes":[check]});
        let empty = json!({"pageInfo":{"hasNextPage":false},"nodes":[]});
        json!({"number":7,"baseRefOid":"base","headRefOid":"head","createdAt":"2025-03-04T05:06:00Z","lastEditedAt":null,
            "timelineItems":{"nodes":[{"__typename":"ReadyForReviewEvent","createdAt":"2025-03-04T05:06:08Z"}]},
            "commits":{"nodes":[{"commit":{"statusCheckRollup":{"contexts":contexts}}}]},
            "mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","reviewDecision":null,"reviews":empty,"reviewThreads":empty})
    }
    #[test]
    fn no_checks_and_no_required_contexts_never_look_like_a_running_job() {
        let mut pr = request();
        pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"] = Value::Null;
        let mut rules = Rules::read(&pr, &[]).expect("空规则");
        assert!(reason(&runs(&pr, &mut rules).expect_err("没有必需检查")).contains("未识别到必需 CI"));
        rules.required.insert("test".to_owned(), None);
        assert!(reason(&runs(&pr, &mut rules).expect_err("还没有结果")).contains("等待正式必需 CI"));
    }

    fn passed(pr: &Value) -> bool {
        let branch = json!({"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"test","integration_id":42}]}});
        let mut rules = Rules::read(pr, &[branch]).expect("有主线规则");
        runs(pr, &mut rules).is_ok()
    }

    #[test]
    fn draft_push_wrong_source_missing_and_non_success_never_count() {
        assert!(passed(&request()));
        for (key, bad) in [
            ("status", json!("IN_PROGRESS")),
            ("conclusion", json!("SKIPPED")),
            ("conclusion", json!("FAILURE")),
            ("conclusion", json!("NEUTRAL")),
            ("conclusion", Value::Null),
            ("name", json!("other")),
            ("isRequired", json!(false)),
            ("checkSuite/app/databaseId", json!(43)),
            ("checkSuite/workflowRun/event", json!("push")),
            ("checkSuite/workflowRun/createdAt", json!("2025-03-04T05:06:01Z")),
        ] {
            let mut pr = request();
            *pr.pointer_mut(&format!("{PATH}/{key}")).expect("检查字段") = bad;
            assert!(!passed(&pr), "{key}");
        }
        let mut edited = request();
        edited["lastEditedAt"] = json!("2025-03-04T05:06:11Z");
        assert!(!passed(&edited));
        let mut rerun = json!({"id":9,"head_sha":"head","event":"pull_request","conclusion":"success","status":"completed","run_attempt":2,
            "pull_requests":[{"number":7,"head":{"sha":"head"},"base":{"sha":"base"}}]});
        rerun["workflow_id"] = json!(5);
        rerun["run_number"] = json!(10);
        let pending = json!({"workflow_id":5,"run_number":11,"status":"queued"});
        assert!(latest(&json!({"total_count":1,"workflow_runs":[rerun]}), &request(), 9));
        assert!(!latest(&json!({"total_count":2,"workflow_runs":[pending,rerun]}), &request(), 9));
        assert!(official(&rerun, &request(), 9));
        rerun["run_attempt"] = json!(3);
        assert!(!official(&rerun, &request(), 9));
        rerun["run_attempt"] = json!(2);
        rerun["pull_requests"] = json!([]);
        assert!(!official(&rerun, &request(), 9));
    }

    #[test]
    fn approvals_must_cover_current_head_and_all_threads_must_be_resolved() {
        let mut pr = request();
        assert!(discussion(&pr, 0).is_ok());
        assert!(discussion(&pr, 1).is_err());
        pr["reviewDecision"] = json!("APPROVED");
        pr["reviews"]["nodes"] =
            json!([{"state":"APPROVED","author":{"login":"reader"},"commit":{"oid":"old"}}]);
        assert!(discussion(&pr, 1).is_err());
        pr["reviews"]["nodes"] =
            json!([{"state":"APPROVED","author":{"login":"reader"},"commit":{"oid":"head"}}]);
        assert!(discussion(&pr, 1).is_ok());
        pr["reviewThreads"]["nodes"] = json!([{"isResolved":false}]);
        assert!(discussion(&pr, 1).is_err());
        pr["reviewThreads"]["nodes"] = json!([]);
        pr["reviews"]["nodes"] = json!([{"state":"CHANGES_REQUESTED","author":{"login":"other"}}]);
        assert!(discussion(&pr, 0).is_err());
        pr["reviews"]["nodes"] = json!([]);
        pr["mergeStateStatus"] = json!("BEHIND");
        assert!(discussion(&pr, 0).is_err());
    }
}
