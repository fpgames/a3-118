use std::collections::{BTreeMap, BTreeSet};

use a3_core::{Event, Found, OrderId, OrderKey, Pull, PullState, RunId, Spec, Step, Write};
use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Config, GitHubError,
    api::Api,
    page,
    public::{Public, Screen},
    record::{OrderRecord, Record, StepRecord},
    seal::Seal,
    template,
};

const LOG_BRANCH: &str = "a3-118-log";
const ISSUE_TEMPLATE: &str = ".a3-118/issue.md";
const PULL_TEMPLATE: &str = ".a3-118/pull.md";
const USUAL_PULL_TEMPLATE: &str = "pull_request_template.md";
const OVERLAP_MS: u64 = 5 * 60 * 1000;
const SETTLE_MS: u64 = 60 * 1000;
const PAGE: usize = 100;
const PROBE_LIMIT: u64 = 1000;
const READY: &str = "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id})\
                     {pullRequest{isDraft}}}";

#[derive(Clone)]
struct Home {
    id: u64,
    path: String,
    owner: String,
    branch: String,
    login: String,
}

struct Known {
    key: OrderKey,
    spec: Spec,
    closed: bool,
    opened_at: String,
    pull: Option<Pull>,
    steps: Vec<Step>,
    has_read_steps: bool,
}

pub struct Workspace {
    api: Api,
    repo: String,
    seal: Seal,
    screen: Screen,
    home: Option<Home>,
    known: BTreeMap<OrderId, Known>,
    read_at_ms: Option<u64>,
}

#[derive(Deserialize)]
struct Repo {
    id: u64,
    full_name: String,
    default_branch: String,
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Deserialize)]
struct Merge {
    merged_at: Option<String>,
}

#[derive(Deserialize)]
struct Entry {
    number: u64,
    state: String,
    body: Option<String>,
    created_at: String,
    #[serde(default)]
    draft: Option<bool>,
    #[serde(default)]
    pull_request: Option<Merge>,
}

#[derive(Deserialize)]
struct PullEntry {
    number: u64,
    state: String,
    node_id: String,
    merged_at: Option<String>,
    #[serde(default)]
    draft: bool,
}

#[derive(Deserialize)]
struct Comment {
    issue_url: String,
    body: Option<String>,
}

#[derive(Deserialize)]
struct Target {
    sha: String,
}

#[derive(Deserialize)]
struct Reference {
    object: Target,
}

#[derive(Deserialize)]
struct Commit {
    tree: Target,
}

#[derive(Deserialize)]
struct Item {
    name: String,
    path: String,
}

#[derive(Deserialize)]
struct Content {
    sha: String,
    content: String,
}

impl PullEntry {
    fn pull(&self) -> Pull {
        let state = pull_state(&self.state, self.merged_at.is_some(), self.draft);
        Pull { number: self.number, state }
    }
}

impl Workspace {
    pub fn new(config: Config) -> Result<Self, GitHubError> {
        let Config { repo, token, sign_key, api, machines, secrets } = config;
        Ok(Self {
            api: Api::new(api, token)?,
            repo,
            seal: Seal::new(&sign_key),
            screen: Screen::new(&machines, secrets),
            home: None,
            known: BTreeMap::new(),
            read_at_ms: None,
        })
    }

    pub fn screen(&self) -> Screen {
        self.screen.clone()
    }

    pub async fn read(&mut self, now_ms: u64) -> Result<Vec<Found>, GitHubError> {
        let changed = self.catch_up(now_ms).await?;
        self.read_steps().await?;
        self.read_at_ms = Some(now_ms);
        Ok(changed.into_iter().filter_map(|id| self.found(id)).collect())
    }

    fn found(&self, id: OrderId) -> Option<Found> {
        let known = self.known.get(&id)?;
        Some(Found {
            id,
            key: known.key.clone(),
            spec: known.spec.clone(),
            closed: known.closed,
            pull: known.pull,
            steps: known.steps.clone(),
        })
    }

    pub async fn write(&mut self, write: &Write, now_ms: u64) -> Result<Event, GitHubError> {
        Ok(match write {
            Write::Issue { key, spec } => {
                Event::Opened { key: key.clone(), order: self.open_issue(key, spec, now_ms).await? }
            }
            Write::Pull { order, title } => {
                let Pull { number, state } = self.open_pull(*order, title).await?;
                match state {
                    PullState::Draft | PullState::Ready => {
                        let template = self.pull_template().await?;
                        Event::PullOpened { order: *order, pull: number, template }
                    }
                    PullState::Merged | PullState::Closed => {
                        Event::Found { orders: self.found(*order).into_iter().collect() }
                    }
                }
            }
            Write::Step { order, pull, step, description } => {
                if let Some(description) = description {
                    self.describe(*order, *pull, description).await?;
                }
                self.comment(*order, step).await?;
                self.log(*order, step).await?;
                Event::Recorded { order: *order, run: step.run.clone() }
            }
            Write::Ready { order, pull } => {
                self.ready(*order, *pull).await?;
                Event::Readied { order: *order }
            }
        })
    }

    async fn home(&mut self) -> Result<Home, GitHubError> {
        if let Some(home) = &self.home {
            return Ok(home.clone());
        }
        let missing = || GitHubError::Refused {
            status: 404,
            message: "没有这个仓库，或者密钥看不到它".into(),
        };
        let repo: Repo = self.api.get(&format!("/repos/{}", self.repo)).await?.ok_or_else(missing)?;
        let user: User = self.api.get("/user").await?.ok_or(GitHubError::Unauthorized)?;
        let owner = repo.full_name.split('/').next().unwrap_or_default().to_owned();
        let home = Home {
            id: repo.id,
            path: format!("/repos/{}", repo.full_name),
            owner,
            branch: repo.default_branch,
            login: user.login,
        };
        self.home = Some(home.clone());
        Ok(home)
    }

    async fn catch_up(&mut self, now_ms: u64) -> Result<BTreeSet<OrderId>, GitHubError> {
        let home = self.home().await?;
        let since = self.read_at_ms.map(|at_ms| page::moment(at_ms.saturating_sub(OVERLAP_MS)));
        let since = since.map(|since| format!("&since={since}")).unwrap_or_default();
        let Home { path, login, .. } = &home;
        let sorted = "state=all&sort=created&direction=asc&per_page=100";
        let mut entries: Vec<Entry> =
            self.api.list(&format!("{path}/issues?creator={login}&{sorted}{since}")).await?;
        entries.extend(self.newest(&home, now_ms).await?);
        let (pulls, issues): (Vec<_>, Vec<_>) =
            entries.into_iter().partition(|entry| entry.pull_request.is_some());
        let issues: Vec<_> = issues.into_iter().filter_map(|entry| self.see_issue(home.id, entry)).collect();
        let pulls: Vec<_> = pulls.into_iter().filter_map(|entry| self.see_pull(home.id, entry)).collect();
        Ok(issues.into_iter().chain(pulls).collect())
    }

    async fn newest(&self, home: &Home, now_ms: u64) -> Result<Vec<Entry>, GitHubError> {
        let path = format!("{}/issues", home.path);
        let sorted = format!("state=all&sort=created&direction=desc&per_page={PAGE}");
        let listed: Vec<Entry> = self.api.get(&format!("{path}?{sorted}")).await?.unwrap_or_default();
        let settled_at = page::moment(now_ms.saturating_sub(SETTLE_MS));
        let settled = listed.iter().find(|entry| entry.created_at <= settled_at).map(|entry| entry.number);
        let oldest = listed.last().filter(|_| listed.len() >= PAGE).map(|entry| entry.number);
        let start = settled.or(oldest).unwrap_or_default();
        let last_listed = listed.first().map_or(start, |entry| entry.number);
        let mut found = Vec::new();
        for number in (start + 1..).take_while(|number| *number <= start + PROBE_LIMIT) {
            match self.api.get::<Entry>(&format!("{path}/{number}")).await {
                Ok(Some(entry)) if entry.number == number => found.push(entry),
                Ok(None) if number > last_listed => break,
                Ok(_) | Err(GitHubError::Refused { status: 410, .. }) => {}
                Err(problem) => return Err(problem),
            }
        }
        Ok(found)
    }

    fn see_issue(&mut self, repo: u64, entry: Entry) -> Option<OrderId> {
        let (id, closed) = (OrderId(entry.number), entry.state == "closed");
        if let Some(known) = self.known.get_mut(&id) {
            known.closed = closed;
            return Some(id);
        }
        let (key, spec) =
            self.seal.open(repo, entry.body.as_deref()?).into_iter().find_map(|record| {
                if let Record::Order(order) = record { order.read().ok() } else { None }
            })?;
        if self.numbered(&key).is_some() {
            return None;
        }
        let opened_at = entry.created_at;
        let (pull, steps, has_read_steps) = (None, Vec::new(), false);
        self.known.insert(id, Known { key, spec, closed, opened_at, pull, steps, has_read_steps });
        Some(id)
    }

    fn see_pull(&mut self, repo: u64, entry: Entry) -> Option<OrderId> {
        let merged = entry.pull_request.is_some_and(|merge| merge.merged_at.is_some());
        let state = pull_state(&entry.state, merged, entry.draft.unwrap_or_default());
        let pull = Pull { number: entry.number, state };
        let holds = |known: &Known| known.pull.is_some_and(|known| known.number == entry.number);
        let held = self.known.iter().find(|(_, known)| holds(known)).map(|(id, _)| *id);
        let id = held.or_else(|| {
            let records = self.seal.open(repo, entry.body.as_deref()?).into_iter();
            records
                .filter_map(
                    |record| if let Record::Pull { order } = record { Some(OrderId(order)) } else { None },
                )
                .find(|id| self.known.get(id).is_some_and(|known| known.pull.is_none()))
        })?;
        self.known.get_mut(&id)?.pull = Some(pull);
        Some(id)
    }

    async fn read_steps(&mut self) -> Result<(), GitHubError> {
        let unread = self.known.iter().filter(|(_, known)| !known.has_read_steps);
        let (closed, open): (Vec<_>, Vec<_>) = unread.partition(|(_, known)| known.closed);
        let since = closed.iter().map(|(_, known)| known.opened_at.clone()).min();
        let open: Vec<_> = open.into_iter().map(|(id, _)| *id).collect();
        let home = self.home().await?;
        let mut comments = Vec::new();
        if let Some(since) = since {
            let sorted = "sort=created&direction=asc&per_page=100";
            let path = format!("{}/issues/comments?{sorted}&since={since}", home.path);
            comments.extend(self.api.list::<Comment>(&path).await?);
        }
        for OrderId(number) in open {
            let path = format!("{}/issues/{number}/comments?per_page=100", home.path);
            comments.extend(self.api.list::<Comment>(&path).await?);
        }
        for Comment { issue_url, body } in comments {
            let number = issue_url.rsplit('/').next().and_then(|number| number.parse().ok());
            let Some(id) = number.map(OrderId) else { continue };
            let steps = steps(&self.seal, home.id, id, body.as_deref().unwrap_or_default());
            let Some(known) = self.known.get_mut(&id).filter(|known| !known.has_read_steps) else { continue };
            for step in steps {
                if known.steps.iter().all(|earlier| earlier.run != step.run) {
                    known.steps.push(step);
                }
            }
        }
        for known in self.known.values_mut() {
            known.has_read_steps = true;
        }
        Ok(())
    }

    fn numbered(&self, key: &OrderKey) -> Option<OrderId> {
        self.known.iter().find(|(_, known)| known.key == *key).map(|(id, _)| *id)
    }

    async fn open_issue(&mut self, key: &OrderKey, spec: &Spec, now_ms: u64) -> Result<OrderId, GitHubError> {
        self.catch_up(now_ms).await?;
        if let Some(id) = self.numbered(key) {
            return Ok(id);
        }
        let home = self.home().await?;
        let title = self.screen.pass(spec.title())?;
        let filled = match self.template_at(&home, ISSUE_TEMPLATE).await? {
            Some(own) => template::fill(ISSUE_TEMPLATE, &own, spec)?,
            None => template::fill("自带模板", template::ISSUE, spec)?,
        };
        let record = Record::Order(OrderRecord::new(key, spec));
        let body = self.screen.pass(filled)?.sealed(&self.seal.close(home.id, &record));
        let body = json!({ "title": title.as_str(), "body": body.as_str() });
        let made: Entry = self.api.send(Method::POST, &format!("{}/issues", home.path), &body).await?;
        let id = OrderId(made.number);
        let known = Known {
            key: key.clone(),
            spec: spec.clone(),
            closed: false,
            opened_at: made.created_at,
            pull: None,
            steps: Vec::new(),
            has_read_steps: true,
        };
        self.known.insert(id, known);
        Ok(id)
    }

    async fn open_pull(&mut self, id: OrderId, title: &str) -> Result<Pull, GitHubError> {
        let home = self.home().await?;
        let OrderId(number) = id;
        let branch = format!("a3-118/{number}");
        let Home { path, owner, branch: base, .. } = &home;
        let search = format!("{path}/pulls?head={owner}:{branch}&state=all&per_page=100");
        let existing: Vec<PullEntry> = self.api.list(&search).await?;
        let pull = if let Some(existing) = existing.first() {
            existing.pull()
        } else {
            let title = self.screen.pass(title)?;
            self.open_branch(&home, &branch, number).await?;
            let seal = self.seal.close(home.id, &Record::Pull { order: number });
            let body = self.screen.pass(page::unfinished(id))?.sealed(&seal);
            let body = json!({
                "title": title.as_str(),
                "body": body.as_str(),
                "head": branch,
                "base": base,
                "draft": true,
            });
            let made: PullEntry = self.api.send(Method::POST, &format!("{path}/pulls"), &body).await?;
            made.pull()
        };
        if let Some(known) = self.known.get_mut(&id) {
            known.pull = Some(pull);
        }
        Ok(pull)
    }

    async fn open_branch(&self, home: &Home, branch: &str, number: u64) -> Result<(), GitHubError> {
        if self.tip(home, branch).await?.is_some() {
            return Ok(());
        }
        let gone = GitHubError::Refused { status: 404, message: "主线上还没有提交".into() };
        let base = self.tip(home, &home.branch).await?.ok_or(gone)?;
        let commit: Option<Commit> = self.api.get(&format!("{}/git/commits/{base}", home.path)).await?;
        let tree = commit.ok_or(GitHubError::Unreadable("找不到主线的提交"))?.tree.sha;
        let message = format!("开始做 {number} 号订单");
        self.start_branch(home, branch, &message, &tree, &[base]).await
    }

    async fn start_branch(
        &self,
        home: &Home,
        branch: &str,
        message: &str,
        tree: &str,
        parents: &[String],
    ) -> Result<(), GitHubError> {
        let body = json!({ "message": message, "tree": tree, "parents": parents });
        let commit: Target =
            self.api.send(Method::POST, &format!("{}/git/commits", home.path), &body).await?;
        let body = json!({ "ref": format!("refs/heads/{branch}"), "sha": commit.sha });
        let made = self.api.send::<Value>(Method::POST, &format!("{}/git/refs", home.path), &body).await;
        match made {
            Err(problem) if problem.is_already_there() && self.tip(home, branch).await?.is_some() => Ok(()),
            made => made.map(|_| ()),
        }
    }

    async fn tip(&self, home: &Home, branch: &str) -> Result<Option<String>, GitHubError> {
        let found: Option<Reference> = self.api.get(&format!("{}/git/ref/heads/{branch}", home.path)).await?;
        Ok(found.map(|found| found.object.sha))
    }

    async fn template_at(&self, home: &Home, path: &str) -> Result<Option<String>, GitHubError> {
        let found = self.api.text(&format!("{}/contents/{path}?ref={}", home.path, home.branch)).await?;
        Ok(found.map(|text| template::sized(path, text)).transpose()?)
    }

    async fn pull_template(&mut self) -> Result<String, GitHubError> {
        let home = self.home().await?;
        if let Some(own) = self.template_at(&home, PULL_TEMPLATE).await? {
            return Ok(own);
        }
        for folder in ["/.github", "", "/docs"] {
            let path = format!("{}/contents{folder}?ref={}", home.path, home.branch);
            let items: Vec<Item> = self.api.get(&path).await?.unwrap_or_default();
            let usual = items.into_iter().find(|item| item.name.eq_ignore_ascii_case(USUAL_PULL_TEMPLATE));
            let Some(usual) = usual else { continue };
            if let Some(text) = self.template_at(&home, &usual.path).await? {
                return Ok(text);
            }
        }
        Ok(template::PULL.to_owned())
    }

    async fn describe(&mut self, id: OrderId, pull: u64, description: &str) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let OrderId(order) = id;
        let seal = self.seal.close(home.id, &Record::Pull { order });
        let body = self.screen.pass(page::finished(id, description))?.sealed(&seal);
        let path = format!("{}/pulls/{pull}", home.path);
        self.api.send::<Value>(Method::PATCH, &path, &json!({ "body": body.as_str() })).await.map(|_| ())
    }

    async fn comment(&mut self, id: OrderId, step: &Step) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let path = format!("{}/issues/{}/comments", home.path, id.0);
        let comments: Vec<Comment> = self.api.list(&format!("{path}?per_page=100")).await?;
        let written = |run: &RunId| {
            let bodies = comments.iter().filter_map(|comment| comment.body.as_deref());
            bodies.flat_map(|body| steps(&self.seal, home.id, id, body)).any(|step| step.run == *run)
        };
        if written(&step.run) {
            return Ok(());
        }
        let seal = self.seal.close(home.id, &Record::Step(StepRecord::new(id, step)));
        let body: Public = self.screen.pass(page::step(step))?.sealed(&seal);
        self.api.send::<Value>(Method::POST, &path, &json!({ "body": body.as_str() })).await.map(|_| ())
    }

    async fn log(&mut self, OrderId(order): OrderId, step: &Step) -> Result<(), GitHubError> {
        let home = self.home().await?;
        if self.tip(&home, LOG_BRANCH).await?.is_none() {
            self.start_log(&home).await?;
        }
        let path = format!("{}/contents/orders/{order}.jsonl", home.path);
        let earlier: Option<Content> = self.api.get(&format!("{path}?ref={LOG_BRANCH}")).await?;
        let (mut lines, sha) = match earlier {
            None => (String::new(), None),
            Some(Content { sha, content }) => {
                let packed: String = content.split_whitespace().collect();
                let bytes = BASE64_STANDARD.decode(packed).map_err(|_| GitHubError::Unreadable("日志"))?;
                (String::from_utf8(bytes).map_err(|_| GitHubError::Unreadable("日志"))?, Some(sha))
            }
        };
        if lines.contains(&format!("\"{}\"", step.run)) {
            return Ok(());
        }
        lines.push_str(&page::log_line(step));
        let lines = self.screen.pass(lines)?;
        let mut body = json!({
            "message": format!("记录 {order} 号订单的 {}", step.run),
            "content": BASE64_STANDARD.encode(lines.as_str()),
            "branch": LOG_BRANCH,
        });
        if let (Some(fields), Some(sha)) = (body.as_object_mut(), sha) {
            fields.insert("sha".to_owned(), Value::String(sha));
        }
        self.api.send::<Value>(Method::PUT, &path, &body).await.map(|_| ())
    }

    async fn start_log(&self, home: &Home) -> Result<(), GitHubError> {
        let readme = "# 执行记录\n\nA3-118 写的，一张订单一个文件。\n";
        let file = json!({ "path": "README.md", "mode": "100644", "type": "blob", "content": readme });
        let path = format!("{}/git/trees", home.path);
        let tree: Target = self.api.send(Method::POST, &path, &json!({ "tree": [file] })).await?;
        self.start_branch(home, LOG_BRANCH, "开始记录", &tree.sha, &[]).await
    }

    async fn ready(&mut self, id: OrderId, pull: u64) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let gone = GitHubError::Refused { status: 404, message: format!("找不到 PR #{pull}") };
        let entry: PullEntry = self.api.get(&format!("{}/pulls/{pull}", home.path)).await?.ok_or(gone)?;
        let mut state = entry.pull();
        if state.state == PullState::Draft {
            self.api.mutate(READY, json!({ "id": entry.node_id })).await?;
            state.state = PullState::Ready;
        }
        if let Some(known) = self.known.get_mut(&id) {
            known.pull = Some(state);
        }
        Ok(())
    }
}

fn pull_state(state: &str, merged: bool, draft: bool) -> PullState {
    match (merged, state, draft) {
        (true, _, _) => PullState::Merged,
        (false, "closed", _) => PullState::Closed,
        (false, _, true) => PullState::Draft,
        (false, _, false) => PullState::Ready,
    }
}

fn steps(seal: &Seal, repo: u64, OrderId(id): OrderId, body: &str) -> Vec<Step> {
    let records = seal.open(repo, body).into_iter();
    let ours = records.filter_map(|record| {
        if let Record::Step(step) = record { Some(step).filter(|step| step.order == id) } else { None }
    });
    ours.filter_map(|step| step.read().ok()).collect()
}
