use super::{GitHub, Json, MAIN, Reply, Shared, State, Value, index, json, missing};

const BASE: &str = "1111111111111111111111111111111111111111";
const AT: &str = "2025-01-01T00:00:00Z";

#[derive(Default)]
pub(super) struct Trial {
    pull: u64,
    head: String,
    ci: String,
}

impl Trial {
    pub(super) fn details(&self, pr: &mut Value) {
        if pr["number"] == self.pull {
            pr["head"] = json!({"sha":self.head});
            pr["base"] = json!({"sha":BASE,"ref":MAIN});
            pr["mergeable_state"] = json!("clean");
            pr["merged"] = json!(!pr["merged_at"].is_null());
        }
    }

    pub(super) fn matches(&self, body: &Value) -> bool {
        self.pull == 0 || body["sha"] == self.head
    }
}

impl GitHub {
    pub fn formal(&self, pull: u64, head: &str, ci: &str) {
        let mut repo = self.shared.repo();
        let files = repo.branches.get(MAIN).cloned().unwrap_or_default();
        repo.snapshots.insert(BASE.to_owned(), files);
        repo.review = Trial { pull, head: head.to_owned(), ci: ci.to_owned() };
    }
}

fn connection(items: Value) -> Value {
    let mut page = json!({"pageInfo":{"hasNextPage":false}});
    page.as_object_mut().unwrap().insert("nodes".into(), items);
    page
}

pub(super) fn snapshot(shared: &Shared, body: &Value) -> Reply {
    let repo = shared.repo();
    let args = &body["variables"];
    let pull = args["pr"].as_u64().ok_or_else(missing)?;
    let order = args["issue"].as_u64().ok_or_else(missing)?;
    let entry = repo.entries.get(index(pull)).ok_or_else(missing)?;
    let issue = repo.entries.get(index(order)).ok_or_else(missing)?;
    let branch = entry.pull.as_ref().ok_or_else(missing)?;
    let id = shared.name.bytes().map(u64::from).sum::<u64>();
    let comments = |number| {
        connection(json!(
            repo.comments
                .iter()
                .filter(|c| c.issue == number)
                .map(|c| json!({"author":{"login":c.author},"body":c.body}))
                .collect::<Vec<_>>()
        ))
    };
    let empty = connection(json!([]));
    let trial = &repo.review;
    let check = json!({"name":"test","status":if trial.ci=="waiting"{"IN_PROGRESS"}else{"COMPLETED"},"conclusion":trial.ci,
        "isRequired":true,"checkSuite":{"app":{"databaseId":42},"workflowRun":{"event":"pull_request","createdAt":AT,"runAttempt":1,"databaseId":9}}});
    let commit = json!({"oid":trial.head,"statusCheckRollup":{"contexts":connection(json!([check]))}});
    let pr = json!({"number":pull,"state":if entry.closed {"CLOSED"}else{"OPEN"},"isDraft":branch.draft,
        "title":entry.title,"body":entry.body,"createdAt":AT,"lastEditedAt":null,"isCrossRepository":false,
        "baseRefName":MAIN,"baseRefOid":BASE,"headRefName":branch.head,"headRefOid":trial.head,
        "mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","reviewDecision":null,
        "baseRef":{"branchProtectionRule":null},
        "timelineItems":{"nodes":[{"__typename":"ReadyForReviewEvent","createdAt":AT}]},
        "comments":comments(pull),"reviews":empty,"reviewThreads":empty,"commits":{"nodes":[{"commit":commit}]}
    });
    Ok(Json(
        json!({"data":{"repository":{"databaseId":id,"nameWithOwner":shared.name,"defaultBranchRef":{"name":MAIN,"target":{"oid":BASE}},
        "squashMergeAllowed":true,"issue":{"state":if issue.closed{"CLOSED"}else{"OPEN"},"title":issue.title,"body":issue.body,"comments":comments(order)},"pullRequest":pr}}}),
    ))
}

pub(super) async fn rules() -> Json<Value> {
    Json(
        json!([{"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"test","integration_id":42}]}}]),
    )
}

pub(super) async fn compare() -> Json<Value> {
    Json(json!({"status":"ahead","behind_by":0,"merge_base_commit":{"sha":BASE}}))
}

pub(super) async fn run(State(shared): State<Shared>) -> Json<Value> {
    let repo = shared.repo();
    let trial = &repo.review;
    let run = json!({"id":9,"workflow_id":5,"run_number":10,"event":"pull_request","head_sha":trial.head,"status":"completed","conclusion":"success","run_attempt":1,
        "pull_requests":[{"number":trial.pull,"head":{"sha":trial.head},"base":{"sha":BASE}}]});
    Json(json!({"total_count":1,"workflow_runs":[run]}))
}
