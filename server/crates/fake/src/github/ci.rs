use serde_json::Map;

use super::{GitHub, Json, Reply, Shared, StatusCode, Value, json, refuse};

const NAME: &str = "FactoryCi";

impl GitHub {
    pub fn check(&self, pull: u64, runs: &[(&'static str, &'static str)]) {
        self.shared.repo().ci.insert(pull, runs.to_vec());
    }

    pub fn hide_checks(&self, hidden: bool) {
        self.shared.repo().no_ci = hidden;
    }
}

pub(super) fn asks(body: &[u8]) -> bool {
    String::from_utf8_lossy(body).contains(NAME)
}

fn run((id, (name, said)): (usize, &(&str, &str))) -> Value {
    let (status, conclusion) =
        if *said == "RUNNING" { ("IN_PROGRESS", Value::Null) } else { ("COMPLETED", json!(said)) };
    json!({ "__typename": "CheckRun", "databaseId": id, "name": name, "status": status,
            "conclusion": conclusion, "detailsUrl": format!("https://example.com/runs/{id}"),
            "checkSuite": { "workflowRun": { "workflow": { "name": "check" } } } })
}

pub(super) fn seen(shared: &Shared, query: &str) -> Reply {
    let repo = shared.repo();
    if repo.down {
        return Err(refuse(StatusCode::BAD_GATEWAY, "Server Error"));
    }
    let pulls: Map<_, _> = query
        .split("pullRequest(number:")
        .skip(1)
        .map(|ask| {
            let pull = ask.split(')').next().and_then(|number| number.parse().ok()).unwrap_or_default();
            let rollup = repo.ci.get(&pull).filter(|_| !repo.no_ci).map(|runs| {
                let nodes: Vec<_> = runs.iter().enumerate().map(run).collect();
                json!({ "contexts": { "totalCount": nodes.len(), "nodes": nodes } })
            });
            let commit = json!({ "statusCheckRollup": rollup });
            (format!("p{pull}"), json!({ "commits": { "nodes": [{ "commit": commit }] } }))
        })
        .collect();
    let refused = json!([{ "type": "FORBIDDEN", "message": "Resource not accessible by integration" }]);
    let errors = if repo.no_ci { refused } else { json!([]) };
    Ok(Json(json!({ "data": { "repository": pulls }, "errors": errors })))
}
