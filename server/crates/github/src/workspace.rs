use std::collections::{BTreeMap, BTreeSet};

use a3_core::{
    Answer, Attempt, Config as Pipelines, Event, Found, Glimpse, Jot, OpenPull, OrderId, OrderKey, Person,
    Pipeline, PipelineId, Placing, Pull, PullState, Remark, RunId, Spec, Verdict, Write,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use futures_util::future::try_join_all;
use reqwest::Method;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use tracing::warn;

use crate::{
    Author, Config, GitHubError, Place, Wallet,
    api::Api,
    depot::branch,
    page,
    public::{Public, Screen},
    record::{AnswerRecord, AttemptRecord, LookRecord, OrderRead, OrderRecord, Record, RemarkRecord},
    seal::Seal,
    template,
};

const COMMITTER: (&str, &str) = ("A3-118", "a3-118@users.noreply.github.com");
const LOG_BRANCH: &str = "a3-118-log";
const ISSUE_TEMPLATE: &str = ".a3-118/issue.md";
const PULL_TEMPLATE: &str = ".a3-118/pull.md";
pub(crate) const CONFIG: &str = ".a3-118/config.json";
const CONFIGS_KEPT: usize = 50;
const USUAL_PULL_TEMPLATE: &str = "pull_request_template.md";
const OVERLAP_MS: u64 = 5 * 60 * 1000;
const SETTLE_MS: u64 = 60 * 1000;
const PAGE: usize = 100;
const PROBE_LIMIT: usize = 1000;
const READY: &str = "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id})\
                     {pullRequest{isDraft}}}";
const DRAFT: &str = "mutation($id:ID!){convertPullRequestToDraft(input:{pullRequestId:$id})\
                     {pullRequest{isDraft}}}";

const SURVEY: &str = "query FactorySurvey($owner:String!,$name:String!){repository(owner:$owner,name:$name){\
                      pullRequests(states:OPEN,first:50,orderBy:{field:CREATED_AT,direction:DESC}){nodes{\
                      number title body files(first:60){nodes{path}}}}}}";

#[derive(Clone)]
pub(crate) struct Home {
    pub(crate) id: u64,
    pub path: String,
    pub owner: String,
    pub branch: String,
}

struct Known {
    key: OrderKey,
    spec: Spec,
    by: Person,
    pipeline: Option<PipelineId>,
    commit: Option<String>,
    closed: bool,
    opened_at: String,
    pull: Option<Pull>,
    attempts: Vec<Attempt>,
    answers: Vec<Answer>,
    remarks: Vec<Remark>,
    look: Option<Glimpse>,
    has_read_attempts: bool,
}

pub struct Workspace {
    wallet: Option<Wallet>,
    pub(crate) api: Api,
    web: String,
    repo: String,
    pub(crate) seal: Seal,
    pub(crate) screen: Screen,
    home: Option<Home>,
    known: BTreeMap<OrderId, Known>,
    read_at_ms: Option<u64>,
    configured: Option<String>,
    configs: BTreeMap<String, Result<Pipelines, String>>,
    since_ms: u64,
    others: BTreeSet<u64>,
}

#[derive(Deserialize)]
struct Repo {
    id: u64,
    full_name: String,
    default_branch: String,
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
pub(crate) struct Target {
    pub sha: String,
}

#[derive(Deserialize)]
struct Reference {
    object: Target,
}

#[derive(Deserialize)]
pub(crate) struct Commit {
    pub tree: Target,
}

#[derive(Deserialize)]
struct Seen {
    number: u64,
    title: String,
    body: String,
    files: Option<Files>,
}

#[derive(Deserialize)]
struct Files {
    nodes: Vec<Touched>,
}

#[derive(Deserialize)]
struct Touched {
    path: String,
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
    pub fn new(place: Place) -> Result<Self, GitHubError> {
        let screen = place.config.screen();
        Self::behind(place, screen)
    }

    pub fn behind(Place { repo, config }: Place, screen: Screen) -> Result<Self, GitHubError> {
        let Config { first: _, keyring, sign_key, api, web, machines: _, secrets: _, lfs_hosts: _, since_ms } =
            config;
        Ok(Self {
            web,
            api: Api::repo(api, keyring, repo.clone())?,
            wallet: None,
            repo: repo.to_string(),
            seal: Seal::new(&sign_key),
            screen,
            home: None,
            known: BTreeMap::new(),
            read_at_ms: None,
            configured: None,
            configs: BTreeMap::new(),
            since_ms,
            others: BTreeSet::new(),
        })
    }

    #[must_use]
    pub fn leaving_out(self, others: BTreeSet<u64>) -> Self {
        Self { others, ..self }
    }

    #[must_use]
    pub fn speaking_for(self, wallet: Option<Wallet>) -> Self {
        Self { wallet, ..self }
    }

    pub(crate) async fn voice(&self, person: Option<&Person>) -> Result<Api, GitHubError> {
        let Some((wallet, person)) = self.wallet.as_ref().zip(person) else { return Ok(self.api.clone()) };
        Ok(wallet.voice(person).await?.unwrap_or_else(|| self.api.clone()))
    }

    pub(crate) async fn say<T: DeserializeOwned>(
        &self,
        person: Option<&Person>,
        path: &str,
        body: &Value,
    ) -> Result<T, GitHubError> {
        match self.voice(person).await?.send(Method::POST, path, body).await {
            Err(GitHubError::Unauthorized | GitHubError::Refused { status: 403 | 404, .. })
                if self.wallet.is_some() && person.is_some() =>
            {
                if let Some((wallet, person)) = self.wallet.as_ref().zip(person) {
                    warn!(%person, "GitHub 不让以他的名义写，改用工厂的名义");
                    wallet.forget(person).await;
                }
                self.api.send(Method::POST, path, body).await
            }
            told => told,
        }
    }

    pub fn url(&self) -> String {
        format!("{}/{}", self.web, self.repo)
    }

    pub fn screen(&self) -> Screen {
        self.screen.clone()
    }

    pub async fn read(&mut self, now_ms: u64) -> Result<Vec<Found>, GitHubError> {
        let changed = self.catch_up(now_ms).await?;
        self.read_attempts().await?;
        let mut found = Vec::new();
        for id in changed {
            found.extend(self.found(id).await?);
        }
        self.read_at_ms = Some(now_ms);
        Ok(found)
    }

    pub async fn configure(&mut self) -> Result<Option<Event>, GitHubError> {
        let home = self.home().await?;
        let tip = self.tip(&home, &home.branch).await?;
        if self.configured.is_some() && self.configured == tip {
            return Ok(None);
        }
        let config = match &tip {
            Some(commit) => self.config_at(commit).await?,
            None => Ok(Pipelines::plain()),
        };
        self.configured.clone_from(&tip);
        Ok(Some(Event::Configured { config, commit: tip }))
    }

    pub(crate) async fn config_at(&mut self, commit: &str) -> Result<Result<Pipelines, String>, GitHubError> {
        if let Some(known) = self.configs.get(commit) {
            return Ok(known.clone());
        }
        let home = self.home().await?;
        let at = |path: &str| format!("{}/contents/{path}?ref={commit}", home.path);
        let config = match self.api.text(&at(CONFIG)).await? {
            None => Ok(Pipelines::plain()),
            Some(text) => match Pipelines::skills(&text) {
                Err(problem) => Err(problem.to_string()),
                Ok(names) => {
                    let reading = names.into_iter().map(async |name| {
                        let found = self.skill_at(&home, &name, commit).await?;
                        Ok::<_, GitHubError>(found.map(|found| (name, found.words().to_owned())))
                    });
                    let skills: BTreeMap<_, _> = try_join_all(reading).await?.into_iter().flatten().collect();
                    Pipelines::parse(&text, &skills).map_err(|problem| problem.to_string())
                }
            },
        };
        if self.configs.len() >= CONFIGS_KEPT {
            self.configs.pop_first();
        }
        self.configs.insert(commit.to_owned(), config.clone());
        Ok(config)
    }

    pub(crate) fn open_pulls(&self) -> Vec<(OrderId, u64)> {
        let pulls = self.known.iter().filter_map(|(id, known)| Some((*id, known.pull?)));
        let open = pulls.filter(|(_, pull)| matches!(pull.state, PullState::Draft | PullState::Ready));
        open.map(|(id, pull)| (id, pull.number)).collect()
    }

    async fn confirm_pull(&mut self, id: OrderId) -> Result<(), GitHubError> {
        let doubtful = self.known.get(&id).filter(|known| known.closed).and_then(|known| known.pull);
        let open = |pull: &Pull| matches!(pull.state, PullState::Draft | PullState::Ready);
        let Some(Pull { number, .. }) = doubtful.filter(open) else { return Ok(()) };
        let path = format!("{}/pulls/{number}", self.home().await?.path);
        if let Some(now) = self.api.get::<PullEntry>(&path).await?
            && let Some(known) = self.known.get_mut(&id)
        {
            let state = pull_state(&now.state, now.merged_at.is_some(), now.draft);
            known.pull = Some(Pull { number, state });
        }
        Ok(())
    }

    async fn found(&mut self, id: OrderId) -> Result<Option<Found>, GitHubError> {
        self.confirm_pull(id).await?;
        let Some(known) = self.known.get(&id) else { return Ok(None) };
        let (pipeline, commit) = (known.pipeline.clone(), known.commit.clone());
        let pipeline = match (pipeline, commit) {
            (None, _) | (_, None) => Ok(Pipeline::plain()),
            (Some(pipeline), Some(commit)) => self.config_at(&commit).await?.and_then(|config| {
                config.find(&pipeline).cloned().ok_or_else(|| format!("开工时的配置里没有流水线 {pipeline}"))
            }),
        };
        let Some(known) = self.known.get(&id) else { return Ok(None) };
        Ok(Some(Found {
            id,
            key: known.key.clone(),
            spec: known.spec.clone(),
            by: known.by.clone(),
            pipeline,
            commit: known.commit.clone(),
            closed: known.closed,
            pull: known.pull,
            attempts: known.attempts.clone(),
            answers: known.answers.clone(),
            remarks: known.remarks.clone(),
            look: known.look.clone(),
            at_ms: page::read_moment(&known.opened_at).unwrap_or_default(),
        }))
    }

    pub async fn write(&mut self, write: &Write, now_ms: u64) -> Result<Event, GitHubError> {
        Ok(match write {
            Write::Issue(placing) => {
                Event::Opened { key: placing.key.clone(), order: self.open_issue(placing, now_ms).await? }
            }
            Write::Pull { order, title } => {
                let Pull { number, state } = self.open_pull(*order, title).await?;
                match state {
                    PullState::Draft | PullState::Ready => {
                        let template = self.pull_template().await?;
                        Event::PullOpened { order: *order, pull: number, template }
                    }
                    PullState::Merged | PullState::Closed => {
                        Event::Found { orders: self.found(*order).await?.into_iter().collect() }
                    }
                }
            }
            Write::Attempt { order, pull, attempt, step, back, title, description } => {
                if title.is_some() || description.is_some() {
                    self.describe(*order, *pull, title.as_deref(), description.as_deref()).await?;
                }
                if attempt.verdict == Verdict::Rejected
                    && (attempt.by.is_some() || attempt.back.as_ref() == Some(&attempt.step))
                {
                    self.turn(*order, *pull, PullState::Ready, DRAFT, PullState::Draft).await?;
                }
                self.comment(*order, attempt, page::attempt(attempt, step, back.as_deref())).await?;
                self.log(*order, attempt).await?;
                Event::Recorded { order: *order, run: attempt.run.clone() }
            }
            Write::Answer { order, answer, step } => {
                self.note(*order, answer, step).await?;
                Event::Noted { order: *order, number: answer.number }
            }
            Write::Remark { order, remark } => {
                self.jot(*order, remark).await?;
                Event::Remarked { order: *order, number: remark.number }
            }
            Write::Look { order, jot } => {
                self.glance(*order, jot).await?;
                Event::Jotted { order: *order, number: jot.number }
            }
            Write::Ready { order, pull } => {
                self.turn(*order, *pull, PullState::Draft, READY, PullState::Ready).await?;
                Event::Readied { order: *order }
            }
            Write::Cancel { order, pull } => {
                self.cancel(*order, *pull).await?;
                Event::Cancelled { order: *order }
            }
            Write::Merge { order, pull, commit, by } => {
                self.merge(*order, *pull, commit.as_deref(), by).await?;
                Event::Merged { order: *order }
            }
        })
    }

    async fn cancel(&mut self, id: OrderId, pull: Option<u64>) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let opened = self.known.get(&id).and_then(|known| known.pull).map(|pull| pull.number);
        if let Some(pull) = pull.or(opened) {
            let path = format!("{}/pulls/{pull}", home.path);
            self.api.send::<Value>(Method::PATCH, &path, &json!({ "state": "closed" })).await?;
        }
        let path = format!("{}/issues/{}", home.path, id.0);
        let body = json!({ "state": "closed", "state_reason": "not_planned" });
        self.api.send::<Value>(Method::PATCH, &path, &body).await?;
        if let Some(known) = self.known.get_mut(&id) {
            known.closed = true;
        }
        Ok(())
    }

    pub(crate) async fn home(&mut self) -> Result<Home, GitHubError> {
        if let Some(home) = &self.home {
            return Ok(home.clone());
        }
        let missing = || GitHubError::Refused {
            status: 404,
            message: "没有这个仓库，或者密钥看不到它".into(),
        };
        let repo: Repo = self.api.get(&format!("/repos/{}", self.repo)).await?.ok_or_else(missing)?;
        let owner = repo.full_name.split('/').next().unwrap_or_default().to_owned();
        let home = Home {
            id: repo.id,
            path: format!("/repos/{}", repo.full_name),
            owner,
            branch: repo.default_branch,
        };
        self.home = Some(home.clone());
        Ok(home)
    }

    async fn catch_up(&mut self, now_ms: u64) -> Result<BTreeSet<OrderId>, GitHubError> {
        let home = self.home().await?;
        let since = self.read_at_ms.map(|at_ms| page::moment(at_ms.saturating_sub(OVERLAP_MS)));
        let since = since.map(|since| format!("&since={since}")).unwrap_or_default();
        let Home { path, .. } = &home;
        let sorted = "state=all&sort=created&direction=asc&per_page=100";
        let mut entries: Vec<Entry> = self.api.list(&format!("{path}/issues?{sorted}{since}")).await?;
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
        let mut found: Vec<_> = listed.into_iter().filter(|entry| entry.number > start).collect();
        let pulls = self.known.values().filter_map(|known| known.pull).map(|pull| pull.number);
        let ours = self.known.keys().map(|OrderId(number)| *number).chain(pulls);
        let seen: BTreeSet<_> = found.iter().map(|entry| entry.number).chain(ours).collect();
        let missing = (start + 1..).filter(|number| !seen.contains(number));
        for number in missing.take(PROBE_LIMIT) {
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
        let earlier = || page::read_moment(&entry.created_at).is_some_and(|at_ms| at_ms < self.since_ms);
        if self.others.contains(&entry.number) || earlier() {
            return None;
        }
        if let Some(known) = self.known.get_mut(&id) {
            known.closed = closed;
            return Some(id);
        }
        let OrderRead { key, spec, by, pipeline, commit, look } =
            self.seal.open(repo, entry.body.as_deref()?).into_iter().find_map(|record| {
                if let Record::Order(order) = record { order.read().ok() } else { None }
            })?;
        if self.numbered(&key).is_some() {
            return None;
        }
        let opened_at = entry.created_at;
        let known = Known {
            key,
            spec,
            by,
            pipeline,
            commit,
            closed,
            opened_at,
            pull: None,
            attempts: Vec::new(),
            answers: Vec::new(),
            remarks: Vec::new(),
            look,
            has_read_attempts: false,
        };
        self.known.insert(id, known);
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

    async fn read_attempts(&mut self) -> Result<(), GitHubError> {
        let unread = self.known.iter().filter(|(_, known)| !known.has_read_attempts);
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
            let body = body.unwrap_or_default();
            let found = attempts(&self.seal, home.id, id, &body);
            let answered = answers(&self.seal, home.id, id, &body);
            let remarked = remarks(&self.seal, home.id, id, &body);
            let looked = looks(&self.seal, home.id, id, &body);
            let Some(known) = self.known.get_mut(&id).filter(|known| !known.has_read_attempts) else {
                continue;
            };
            for attempt in found {
                if known.attempts.iter().all(|earlier| earlier.run != attempt.run) {
                    known.attempts.push(attempt);
                }
            }
            for answer in answered {
                if known.answers.iter().all(|earlier| earlier.number != answer.number) {
                    known.answers.push(answer);
                }
            }
            for remark in remarked {
                if known.remarks.iter().all(|earlier| earlier.number != remark.number) {
                    known.remarks.push(remark);
                }
            }
            for look in looked {
                known.recall(look);
            }
        }
        for known in self.known.values_mut() {
            known.has_read_attempts = true;
        }
        Ok(())
    }

    fn numbered(&self, key: &OrderKey) -> Option<OrderId> {
        self.known.iter().find(|(_, known)| known.key == *key).map(|(id, _)| *id)
    }

    async fn open_issue(&mut self, placing: &Placing, now_ms: u64) -> Result<OrderId, GitHubError> {
        let Placing { key, spec, by, pipeline, commit, .. } = placing;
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
        let filled = format!("{}\n\n{}", filled.trim_end(), page::placed(placing));
        let record = Record::Order(OrderRecord::new(placing));
        let body = self.screen.pass(filled)?.sealed(&self.seal.close(home.id, &record));
        let body = json!({ "title": title.as_str(), "body": body.as_str() });
        let made: Entry = self.say(Some(by), &format!("{}/issues", home.path), &body).await?;
        let id = OrderId(made.number);
        let known = Known {
            key: key.clone(),
            spec: spec.clone(),
            by: by.clone(),
            pipeline: Some(pipeline.id.clone()),
            commit: commit.clone(),
            closed: false,
            opened_at: made.created_at,
            pull: None,
            attempts: Vec::new(),
            answers: Vec::new(),
            remarks: Vec::new(),
            look: placing.look.map(|picks| Glimpse { picks, ..Glimpse::default() }),
            has_read_attempts: true,
        };
        self.known.insert(id, known);
        Ok(id)
    }

    async fn open_pull(&mut self, id: OrderId, title: &str) -> Result<Pull, GitHubError> {
        let home = self.home().await?;
        let OrderId(number) = id;
        let branch = branch(id);
        let Home { path, owner, branch: base, .. } = &home;
        let search = format!("{path}/pulls?head={owner}:{branch}&state=all&per_page=100");
        let existing: Vec<PullEntry> = self.api.list(&search).await?;
        let pull = if let Some(existing) = existing.first() {
            existing.pull()
        } else {
            let title = self.screen.pass(title)?;
            let by = self.known.get(&id).map(|known| known.by.clone());
            self.open_branch(&home, &branch, number, by.as_ref()).await?;
            let seal = self.seal.close(home.id, &Record::Pull { order: number });
            let body = self.screen.pass(page::unfinished(id))?.sealed(&seal);
            let body = json!({
                "title": title.as_str(),
                "body": body.as_str(),
                "head": branch,
                "base": base,
                "draft": true,
            });
            let made: PullEntry = self.say(by.as_ref(), &format!("{path}/pulls"), &body).await?;
            made.pull()
        };
        if let Some(known) = self.known.get_mut(&id) {
            known.pull = Some(pull);
        }
        Ok(pull)
    }

    async fn open_branch(
        &self,
        home: &Home,
        branch: &str,
        number: u64,
        by: Option<&Person>,
    ) -> Result<(), GitHubError> {
        if self.tip(home, branch).await?.is_some() {
            return Ok(());
        }
        let gone = GitHubError::Refused { status: 404, message: "主线上还没有提交".into() };
        let base = self.tip(home, &home.branch).await?.ok_or(gone)?;
        let commit: Option<Commit> = self.api.get(&format!("{}/git/commits/{base}", home.path)).await?;
        let tree = commit.ok_or(GitHubError::Unreadable("找不到主线的提交"))?.tree.sha;
        let message = format!("开始做 {number} 号订单");
        self.start_branch(home, branch, (&message, by), &tree, &[base]).await
    }

    async fn start_branch(
        &self,
        home: &Home,
        branch: &str,
        (message, by): (&str, Option<&Person>),
        tree: &str,
        parents: &[String],
    ) -> Result<(), GitHubError> {
        let mut body = json!({ "message": message, "tree": tree, "parents": parents });
        if let Some((wallet, person)) = self.wallet.as_ref().zip(by)
            && let Some(Author { name, email }) = wallet.author(person).await
            && let Some(body) = body.as_object_mut()
        {
            body.insert("author".to_owned(), json!({ "name": name, "email": email }));
            body.insert("committer".to_owned(), json!({ "name": COMMITTER.0, "email": COMMITTER.1 }));
        }
        let commit: Target = self.say(by, &format!("{}/git/commits", home.path), &body).await?;
        let body = json!({ "ref": format!("refs/heads/{branch}"), "sha": commit.sha });
        let made = self.api.send::<Value>(Method::POST, &format!("{}/git/refs", home.path), &body).await;
        match made {
            Err(problem) if problem.is_already_there() && self.tip(home, branch).await?.is_some() => Ok(()),
            made => made.map(|_| ()),
        }
    }

    pub(crate) async fn tip(&self, home: &Home, branch: &str) -> Result<Option<String>, GitHubError> {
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

    async fn describe(
        &mut self,
        id: OrderId,
        pull: u64,
        title: Option<&str>,
        description: Option<&str>,
    ) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let OrderId(order) = id;
        let mut change = Map::new();
        if let Some(title) = title {
            change.insert("title".to_owned(), self.screen.pass(title.trim())?.as_str().into());
        }
        if let Some(description) = description {
            let seal = self.seal.close(home.id, &Record::Pull { order });
            let body = self.screen.pass(page::finished(id, description))?.sealed(&seal);
            change.insert("body".to_owned(), body.as_str().into());
        }
        let path = format!("{}/pulls/{pull}", home.path);
        self.api.send::<Value>(Method::PATCH, &path, &Value::Object(change)).await.map(|_| ())
    }

    async fn comment(&mut self, id: OrderId, attempt: &Attempt, text: String) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let path = format!("{}/issues/{}/comments", home.path, id.0);
        let comments: Vec<Comment> = self.api.list(&format!("{path}?per_page=100")).await?;
        let written = |run: &RunId| {
            let bodies = comments.iter().filter_map(|comment| comment.body.as_deref());
            bodies.flat_map(|body| attempts(&self.seal, home.id, id, body)).any(|attempt| attempt.run == *run)
        };
        if written(&attempt.run) {
            return Ok(());
        }
        let seal = self.seal.close(home.id, &Record::Step(AttemptRecord::new(id, attempt)));
        let body: Public = self.screen.pass(text)?.sealed(&seal);
        let body = json!({ "body": body.as_str() });
        self.say::<Value>(attempt.by.as_ref(), &path, &body).await?;
        if let Some(known) = self.known.get_mut(&id) {
            known.attempts.push(attempt.clone());
        }
        Ok(())
    }

    async fn note(&mut self, id: OrderId, answer: &Answer, step: &str) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let path = format!("{}/issues/{}/comments", home.path, id.0);
        let comments: Vec<Comment> = self.api.list(&format!("{path}?per_page=100")).await?;
        let bodies = comments.iter().filter_map(|comment| comment.body.as_deref());
        let mut written = bodies.flat_map(|body| answers(&self.seal, home.id, id, body));
        if written.any(|earlier| earlier.number == answer.number) {
            return Ok(());
        }
        let seal = self.seal.close(home.id, &Record::Answer(AnswerRecord::new(id, answer)));
        let body = self.screen.pass(page::answer(answer, step))?.sealed(&seal);
        self.say::<Value>(Some(&answer.by), &path, &json!({ "body": body.as_str() })).await?;
        if let Some(known) = self.known.get_mut(&id) {
            known.answers.push(answer.clone());
        }
        Ok(())
    }

    async fn jot(&mut self, id: OrderId, remark: &Remark) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let path = format!("{}/issues/{}/comments", home.path, id.0);
        let comments: Vec<Comment> = self.api.list(&format!("{path}?per_page=100")).await?;
        let bodies = comments.iter().filter_map(|comment| comment.body.as_deref());
        let mut written = bodies.flat_map(|body| remarks(&self.seal, home.id, id, body));
        if written.any(|earlier| earlier.number == remark.number) {
            return Ok(());
        }
        let seal = self.seal.close(home.id, &Record::Remark(RemarkRecord::new(id, remark)));
        let body = self.screen.pass(page::remark(remark))?.sealed(&seal);
        self.say::<Value>(Some(&remark.by), &path, &json!({ "body": body.as_str() })).await?;
        if let Some(known) = self.known.get_mut(&id) {
            known.remarks.push(remark.clone());
        }
        Ok(())
    }

    async fn glance(&mut self, id: OrderId, jot: &Jot) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let path = format!("{}/issues/{}/comments", home.path, id.0);
        let comments: Vec<Comment> = self.api.list(&format!("{path}?per_page=100")).await?;
        let bodies = comments.iter().filter_map(|comment| comment.body.as_deref());
        let mut written = bodies.flat_map(|body| looks(&self.seal, home.id, id, body));
        if written.any(|earlier| earlier.number >= jot.number) {
            return Ok(());
        }
        let record = LookRecord::new(id, jot);
        let seal = self.seal.close(home.id, &Record::Look(record.clone()));
        let body = self.screen.pass(jot.text.clone())?.sealed(&seal);
        self.say::<Value>(None, &path, &json!({ "body": body.as_str() })).await?;
        if let Some(known) = self.known.get_mut(&id) {
            known.recall(record);
        }
        Ok(())
    }

    pub async fn survey(&mut self) -> Result<Vec<OpenPull>, GitHubError> {
        let home = self.home().await?;
        let name = home.path.rsplit('/').next().ok_or(GitHubError::Conflict)?;
        let mut reply = self.api.mutate(SURVEY, json!({ "owner": home.owner, "name": name })).await?;
        let pulls = reply.pointer_mut("/data/repository/pullRequests/nodes").map(Value::take);
        let pulls: Vec<Seen> = serde_json::from_value(pulls.unwrap_or_default())
            .map_err(|_| GitHubError::Unreadable("没合并的 PR 看不懂"))?;
        Ok(pulls.into_iter().map(Seen::read).collect())
    }

    async fn log(&mut self, OrderId(order): OrderId, attempt: &Attempt) -> Result<(), GitHubError> {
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
        if lines.contains(&format!("\"{}\"", attempt.run)) {
            return Ok(());
        }
        lines.push_str(&page::log_line(attempt));
        let lines = self.screen.pass(lines)?;
        let mut body = json!({
            "message": format!("记录 {order} 号订单的 {}", attempt.run),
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
        self.start_branch(home, LOG_BRANCH, ("开始记录", None), &tree.sha, &[]).await
    }

    async fn turn(
        &mut self,
        id: OrderId,
        pull: u64,
        from: PullState,
        mutation: &str,
        to: PullState,
    ) -> Result<(), GitHubError> {
        let home = self.home().await?;
        let gone = GitHubError::Refused { status: 404, message: format!("找不到 PR #{pull}") };
        let entry: PullEntry = self.api.get(&format!("{}/pulls/{pull}", home.path)).await?.ok_or(gone)?;
        let mut now = entry.pull();
        if now.state == from {
            self.api.mutate(mutation, json!({ "id": entry.node_id })).await?;
            now.state = to;
        }
        if let Some(known) = self.known.get_mut(&id) {
            known.pull = Some(now);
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

fn attempts(seal: &Seal, repo: u64, OrderId(id): OrderId, body: &str) -> Vec<Attempt> {
    let records = seal.open(repo, body).into_iter();
    let ours = records.filter_map(|record| {
        if let Record::Step(attempt) = record {
            Some(attempt).filter(|attempt| attempt.order == id)
        } else {
            None
        }
    });
    ours.filter_map(|attempt| attempt.read().ok()).collect()
}

fn answers(seal: &Seal, repo: u64, OrderId(id): OrderId, body: &str) -> Vec<Answer> {
    let records = seal.open(repo, body).into_iter();
    let ours = records.filter_map(|record| {
        if let Record::Answer(answer) = record {
            Some(answer).filter(|answer| answer.order == id)
        } else {
            None
        }
    });
    ours.filter_map(|answer| answer.read().ok()).collect()
}

impl Known {
    fn recall(&mut self, LookRecord { number, go, after, pipeline, commit, .. }: LookRecord) {
        let look = self.look.get_or_insert_default();
        if number > look.jots {
            (look.jots, look.go, look.after) = (number, go, after.map(OrderId));
            (self.pipeline, self.commit) = (Some(pipeline), commit);
        }
    }
}

impl Seen {
    fn read(self) -> OpenPull {
        let Self { number, title, body, files } = self;
        let files = files.into_iter().flat_map(|files| files.nodes).map(|file| file.path).collect();
        OpenPull { number, title, body, files }
    }
}

fn looks(seal: &Seal, repo: u64, OrderId(id): OrderId, body: &str) -> Vec<LookRecord> {
    let records = seal.open(repo, body).into_iter();
    let ours = records.filter_map(|record| {
        if let Record::Look(look) = record { Some(look).filter(|look| look.order == id) } else { None }
    });
    ours.collect()
}

fn remarks(seal: &Seal, repo: u64, OrderId(id): OrderId, body: &str) -> Vec<Remark> {
    let records = seal.open(repo, body).into_iter();
    let ours = records.filter_map(|record| {
        if let Record::Remark(remark) = record {
            Some(remark).filter(|remark| remark.order == id)
        } else {
            None
        }
    });
    ours.filter_map(|remark| remark.read().ok()).collect()
}
