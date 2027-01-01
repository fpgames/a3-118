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
    let mut pulls = json!({});
    for ask in query.split("pullRequest(number:").skip(1) {
        let pull: u64 = ask.split(')').next().and_then(|number| number.parse().ok()).unwrap_or_default();
        let rollup = repo.ci.get(&pull).filter(|_| !repo.no_ci).map(|runs| {
            let nodes: Vec<_> = runs.iter().enumerate().map(run).collect();
            json!({ "contexts": { "totalCount": nodes.len(), "nodes": nodes } })
        });
        pulls[format!("p{pull}")] =
            json!({ "commits": { "nodes": [{ "commit": { "statusCheckRollup": rollup } }] } });
    }
    let mut reply = json!({ "data": { "repository": pulls } });
    if repo.no_ci {
        reply["errors"] =
            json!([{ "type": "FORBIDDEN", "message": "Resource not accessible by integration" }]);
    }
    Ok(Json(reply))
}
