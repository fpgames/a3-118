use super::{Branching, GitHub, Json, LOGIN, Reply, Shared, StatusCode, json, refuse};

const NAME: &str = "FactorySurvey";

impl GitHub {
    pub fn propose(&self, title: &str, body: &str, files: &[&str]) -> u64 {
        let pull = Branching { head: "someone/else".to_owned(), draft: false, merged: false };
        let mut repo = self.shared.repo();
        let number = repo.add(title, body, LOGIN, Some(pull));
        repo.touched.insert(number, files.iter().map(|file| (*file).to_owned()).collect());
        number
    }
}

pub(super) fn asks(body: &[u8]) -> bool {
    String::from_utf8_lossy(body).contains(NAME)
}

pub(super) fn seen(shared: &Shared) -> Reply {
    let repo = shared.repo();
    if repo.down {
        return Err(refuse(StatusCode::BAD_GATEWAY, "Server Error"));
    }
    let pulls = (1..)
        .zip(&repo.entries)
        .filter(|(_, entry)| entry.pull.as_ref().is_some_and(|pull| !pull.merged) && !entry.closed);
    let pulls = pulls.map(|(number, entry)| {
        let files = repo.touched.get(&number).into_iter().flatten().map(|path| json!({ "path": path }));
        let files = files.collect::<Vec<_>>();
        json!({ "number": number, "title": entry.title, "body": entry.body, "files": { "nodes": files } })
    });
    let pulls = pulls.collect::<Vec<_>>();
    Ok(Json(json!({ "data": { "repository": { "pullRequests": { "nodes": pulls } } } })))
}
