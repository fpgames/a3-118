use std::{
    collections::BTreeMap,
    future::pending,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use axum::{
    Extension, Form, Json, Router,
    body::{Body, Bytes, to_bytes},
    extract::{Path, Query, Request, State},
    http::{HeaderMap, Method, StatusCode, header::AUTHORIZATION},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, patch, post, put},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::{net::TcpListener, sync::Notify};

use crate::{bigs::Bigs, code};
mod ci;
mod review;
mod survey;

pub const REPO: &str = "someone/game";
pub const TOOL: &str = "someone/tool";
pub const TOKEN: &str = "fake-github-token";
pub const LOGIN: &str = "someone";
pub const BOT: &str = "a3-118[bot]";
const FACE: &[u8] = include_bytes!("../../../../icon.png");
const MAIN: &str = "main";
const LAG: Duration = Duration::from_millis(400);
const LONG_AGO: &str = "2020-01-01T00:00:00Z";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    LostRequest,
    LostReply,
    Limited,
    HangBefore,
    HangAfter,
}

#[derive(Clone)]
struct Entry {
    title: String,
    body: String,
    author: String,
    closed: bool,
    at: String,
    updated: String,
    made: Instant,
    pull: Option<Branching>,
}

#[derive(Clone)]
struct Branching {
    head: String,
    draft: bool,
    merged: bool,
}

#[derive(Clone)]
struct Comment {
    author: String,
    issue: u64,
    body: String,
    at: String,
    made: Instant,
}

type Files = BTreeMap<String, String>;

#[derive(Default)]
struct Repo {
    touched: BTreeMap<u64, Vec<String>>,
    node: &'static str,
    entries: Vec<Entry>,
    comments: Vec<Comment>,
    branches: BTreeMap<String, Files>,
    snapshots: BTreeMap<String, Files>,
    people: BTreeMap<String, String>,
    trees: Vec<Files>,
    commits: Vec<(usize, usize)>,
    emails: Vec<String>,
    faults: BTreeMap<usize, Fault>,
    writes: Vec<String>,
    page: usize,
    down: bool,
    only_way: Option<&'static str>,
    no_merging: Option<&'static str>,
    ci: BTreeMap<u64, Vec<(&'static str, &'static str)>>,
    no_ci: bool,
    merges: Vec<String>,
    code: Option<PathBuf>,
    review: review::Trial,
    lose_comment: Option<u64>,
    bigs: Bigs,
}

#[derive(Default)]
struct App {
    on: bool,
    lasts_s: u64,
    made: usize,
    absent: Vec<&'static str>,
    lent: BTreeMap<String, &'static str>,
    people: BTreeMap<String, String>,
    stale: Vec<String>,
    renewals: BTreeMap<String, String>,
    pem: String,
    lacks: Option<&'static str>,
    callback: Option<String>,
}

impl App {
    fn grant(&mut self, person: &str) -> Value {
        self.made += 1;
        let (access, refresh) = (format!("ghu_{}", self.made), format!("ghr_{}", self.made));
        self.people.insert(access.clone(), person.to_owned());
        if self.lasts_s == 0 {
            self.stale.push(access.clone());
        }
        self.renewals.insert(refresh.clone(), person.to_owned());
        json!({ "access_token": access, "expires_in": self.lasts_s, "refresh_token": refresh })
    }
}

#[derive(Clone)]
struct Writer(String);

#[derive(Clone, Default)]
struct Shared {
    app: Arc<Mutex<App>>,
    name: &'static str,
    repo: Arc<Mutex<Repo>>,
    beside: Option<Arc<Self>>,
    hung: Arc<Notify>,
    url: String,
}

pub struct GitHub {
    pub url: String,
    shared: Shared,
}

type Reply = Result<Json<Value>, Response>;

impl Shared {
    fn knows(&self, path: &str, headers: &HeaderMap) -> Option<Writer> {
        let given = headers.get(AUTHORIZATION).and_then(|value| value.to_str().ok()).unwrap_or_default();
        let token = if path.starts_with(&format!("/{}.git/", self.name)) {
            let pass = BASE64_STANDARD.decode(given.strip_prefix("Basic ")?).ok()?;
            String::from_utf8(pass).ok()?.strip_prefix("x-access-token:")?.to_owned()
        } else if path.starts_with("/login/") {
            return Some(Writer(String::new()));
        } else {
            given.strip_prefix("Bearer ")?.to_owned()
        };
        let app = self.app.lock().unwrap();
        if path == "/user" || path.starts_with("/user/") {
            let person = app.people.get(&token).map(String::as_str).or_else(|| token.strip_prefix("pass-"));
            return Some(Writer(person?.to_owned()));
        }
        if path == "/app" || path.starts_with("/app/") || path.ends_with("/installation") {
            return (app.on && token.starts_with("ey")).then(|| Writer(BOT.to_owned()));
        }
        if !app.on {
            return (token == TOKEN).then(|| Writer(LOGIN.to_owned()));
        }
        if let Some(repo) = app.lent.get(&token) {
            return (*repo == self.name || path == "/graphql").then(|| Writer(BOT.to_owned()));
        }
        let person = app.people.get(&token).filter(|_| !app.stale.contains(&token))?.clone();
        self.repo().people.contains_key(&person).then_some(Writer(person))
    }

    fn new(name: &'static str, node: &'static str, url: &str, beside: Option<Arc<Self>>) -> Self {
        let main = BTreeMap::from([(MAIN.to_owned(), Files::new())]);
        let repo = Repo { node, branches: main, page: 100, ..Repo::default() };
        Self {
            name,
            repo: Arc::new(Mutex::new(repo)),
            beside,
            hung: Arc::default(),
            url: url.to_owned(),
            app: Arc::default(),
        }
    }

    fn routes(&self) -> Router {
        let (api, code) = (
            |rest: &str| format!("/repos/{}{rest}", self.name),
            |rest: &str| format!("/{}.git{rest}", self.name),
        );
        Router::new()
            .route(&code("/info/refs"), get(code_branches))
            .route(&code("/git-upload-pack"), post(code_fetched))
            .route(&code("/git-receive-pack"), post(code_pushed))
            .route(&code("/info/lfs/objects/batch"), post(big_files))
            .route(&code("/own/objects/batch"), post(big_files))
            .route(&api("/collaborators/{person}/permission"), get(permission))
            .route(&api("/installation"), get(installation))
            .route(&api(""), get(about))
            .route(&api("").replace("someone", "SomeOne"), get(about))
            .route(&api("/issues"), get(issues).post(open_issue))
            .route(&api("/issues/comments"), get(all_comments))
            .route(&api("/issues/{number}"), get(pull).patch(edit))
            .route(&api("/issues/{number}/comments"), get(comments).post(comment))
            .route(&api("/rules/branches/{*branch}"), get(review::rules))
            .route(&api("/compare/{range}"), get(review::compare))
            .route(&api("/actions/runs"), get(review::run))
            .route(&api("/pulls"), get(pulls).post(open_pull))
            .route(&api("/pulls/{number}"), get(pull).patch(edit))
            .route(&api("/git/ref/heads/{*branch}"), get(branch))
            .route(&api("/git/refs"), post(open_branch))
            .route(&api("/git/refs/heads/{*branch}"), patch(move_branch).delete(drop_branch))
            .route(&api("/pulls/{number}/merge"), put(merge_pull))
            .route(&api("/git/commits/{sha}"), get(commit))
            .route(&api("/git/commits"), post(add_commit))
            .route(&api("/git/trees"), post(add_tree))
            .route(&api("/contents"), get(root))
            .route(&api("/contents/{*path}"), get(content).put(save))
            .layer(middleware::from_fn_with_state(self.clone(), guard))
            .with_state(self.clone())
    }

    fn repo(&self) -> MutexGuard<'_, Repo> {
        self.repo.lock().unwrap()
    }
}

impl GitHub {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = Arc::<Mutex<App>>::default();
        let tool = Shared { app: app.clone(), ..Shared::new(TOOL, "tool", &url, None) };
        let shared = Shared { app, ..Shared::new(REPO, "node", &url, Some(Arc::new(tool.clone()))) };
        let common = Router::new()
            .route("/user", get(user))
            .route("/login/oauth/authorize", get(authorize))
            .route("/login/oauth/access_token", post(pass))
            .route("/graphql", post(ready))
            .route("/app/installations/{id}/access_tokens", post(lend))
            .route("/app", get(about_app))
            .route("/user/installations", get(async || Json(json!({ "installations": [{ "id": 5 }] }))))
            .route("/user/installations/{id}/repositories", get(shelf))
            .layer(middleware::from_fn_with_state(shared.clone(), guard))
            .with_state(shared.clone());
        let making = Router::new()
            .route("/settings/apps/new", post(make_app))
            .route("/{face}", get(portrait))
            .route("/app-manifests/{code}/conversions", post(hand_over_app))
            .with_state(shared.clone());
        let common = common.merge(making);
        let bigs = shared.repo().bigs.routes();
        let routes = common.merge(shared.routes()).merge(tool.routes()).merge(bigs);
        tokio::spawn(async { axum::serve(listener, routes).await });
        Self { url, shared }
    }

    #[must_use]
    pub fn tool(&self) -> Self {
        let shared = self.shared.beside.as_deref().unwrap().clone();
        Self { url: self.url.clone(), shared }
    }

    pub fn use_app(&self) {
        let mut app = self.shared.app.lock().unwrap();
        (app.on, app.lasts_s) = (true, 8 * 60 * 60);
    }

    pub fn app_lacks(&self, permission: Option<&'static str>) {
        self.shared.app.lock().unwrap().lacks = permission;
    }

    pub fn app_goes_back_to(&self, address: &str) {
        self.shared.app.lock().unwrap().callback = Some(format!("{address}/login/callback"));
    }

    pub fn makes_app(&self, key: &str) {
        let pem = String::from_utf8(BASE64_STANDARD.decode(key).unwrap()).unwrap();
        self.shared.app.lock().unwrap().pem = pem;
    }

    pub fn passes_last(&self, seconds: u64) {
        self.shared.app.lock().unwrap().lasts_s = seconds;
    }

    pub fn uninstall(&self) {
        let mut app = self.shared.app.lock().unwrap();
        app.absent.push(self.shared.name);
        app.lent.clear();
    }

    pub fn take_back_all_tokens(&self) {
        self.shared.app.lock().unwrap().lent.clear();
    }

    pub fn leave(&self, person: &str) {
        let mut app = self.shared.app.lock().unwrap();
        app.people.retain(|_, known| known != person);
        app.renewals.retain(|_, known| known != person);
    }

    pub fn emails(&self) -> Vec<String> {
        self.shared.repo().emails.clone()
    }

    pub fn commenters(&self, issue: u64) -> Vec<String> {
        let repo = self.shared.repo();
        let ours = repo.comments.iter().filter(|comment| comment.issue == issue);
        ours.map(|comment| comment.author.clone()).collect()
    }

    pub fn lose_comment_reply(&self, number: u64) {
        self.shared.repo().lose_comment = Some(number);
    }

    pub fn fail(&self, write: usize, fault: Fault) {
        self.shared.repo().faults.insert(write, fault);
    }

    pub fn set_down(&self, down: bool) {
        self.shared.repo().down = down;
    }

    pub fn set_page(&self, page: usize) {
        self.shared.repo().page = page;
    }

    pub fn merge_only_by(&self, way: &'static str) {
        self.shared.repo().only_way = Some(way);
    }

    pub fn refuse_merging(&self, reason: Option<&'static str>) {
        self.shared.repo().no_merging = reason;
    }

    pub fn merges(&self) -> Vec<String> {
        self.shared.repo().merges.clone()
    }

    pub async fn hung(&self) {
        self.shared.hung.notified().await;
    }

    pub fn writes(&self) -> Vec<String> {
        self.shared.repo().writes.clone()
    }

    pub fn allow(&self, person: &str, permission: &str) {
        self.shared.repo().people.insert(person.to_owned(), permission.to_owned());
    }

    pub fn put_file(&self, path: &str, text: &str) {
        let mut repo = self.shared.repo();
        repo.branches.get_mut(MAIN).unwrap().insert(path.to_owned(), text.to_owned());
    }

    pub fn asked_for_big_files(&self) -> Vec<String> {
        self.shared.repo().bigs.asked()
    }

    pub fn keep_code(&self, folder: PathBuf) {
        self.shared.repo().code = Some(folder);
    }

    pub fn put_pipelines(&self, config: &str, skills: &[&str]) {
        for skill in skills {
            let text = format!("---\nname: {skill}\n---\n\n照 {skill} 做");
            self.put_file(&format!(".agents/skills/{skill}/SKILL.md"), &text);
        }
        self.put_file(".a3-118/config.json", config);
    }

    pub fn file(&self, branch: &str, path: &str) -> Option<String> {
        self.shared.repo().branches.get(branch)?.get(path).cloned()
    }

    pub fn branches(&self) -> Vec<String> {
        self.shared.repo().branches.keys().cloned().collect()
    }

    pub fn issues(&self) -> Vec<Value> {
        self.shared.repo().numbered().filter(|entry| entry.get("pull_request").is_none()).collect()
    }

    pub fn pulls(&self) -> Vec<Value> {
        self.shared.repo().numbered().filter(|entry| entry.get("pull_request").is_some()).collect()
    }

    pub fn comments(&self, issue: u64) -> Vec<String> {
        let repo = self.shared.repo();
        repo.comments.iter().filter(|comment| comment.issue == issue).map(|it| it.body.clone()).collect()
    }

    pub fn add_comment(&self, issue: u64, body: &str) {
        self.shared.repo().comments.push(Comment::new(LOGIN, issue, body));
    }

    pub fn settle(&self) {
        let mut repo = self.shared.repo();
        for entry in &mut repo.entries {
            LONG_AGO.clone_into(&mut entry.at);
            entry.made -= LAG;
        }
        for comment in &mut repo.comments {
            comment.made -= LAG;
        }
    }

    pub fn add_issue(&self, title: &str, body: &str, author: &str) -> u64 {
        self.shared.repo().add(title, body, author, None)
    }

    pub fn set_body(&self, number: u64, body: &str) {
        self.shared.repo().change(number, |entry| body.clone_into(&mut entry.body));
    }

    pub fn close(&self, number: u64) {
        self.shared.repo().change(number, |entry| entry.closed = true);
    }

    pub fn reopen(&self, number: u64) {
        self.shared.repo().change(number, |entry| entry.closed = false);
    }

    pub fn merge(&self, number: u64) {
        self.shared.repo().merge(number);
    }
}

impl Comment {
    fn new(author: &str, issue: u64, body: &str) -> Self {
        Self { author: author.to_owned(), issue, body: body.to_owned(), at: now(), made: Instant::now() }
    }

    fn shown(&self) -> Value {
        let url = format!("/repos/{REPO}/issues/{}", self.issue);
        json!({ "issue_url": url, "body": self.body, "created_at": self.at, "updated_at": self.at })
    }
}

impl Repo {
    fn listed(&self) -> impl Iterator<Item = Value> {
        let settled = self.entries.iter().map(|entry| entry.made.elapsed() >= LAG);
        settled.zip(self.numbered()).filter(|(settled, _)| *settled).map(|(_, shown)| shown)
    }

    fn add(&mut self, title: &str, body: &str, author: &str, pull: Option<Branching>) -> u64 {
        let at = now();
        self.entries.push(Entry {
            title: title.to_owned(),
            body: body.to_owned(),
            author: author.to_owned(),
            closed: false,
            updated: at.clone(),
            at,
            made: Instant::now(),
            pull,
        });
        self.entries.len().try_into().unwrap()
    }

    fn merge(&mut self, number: u64) {
        let mut head = String::new();
        self.change(number, |entry| {
            entry.closed = true;
            let pull = entry.pull.as_mut().unwrap();
            assert!(!pull.draft, "草稿不能合并");
            pull.merged = true;
            head.clone_from(&pull.head);
        });
        let files = self.branches.get(&head).cloned().unwrap_or_default();
        self.branches.get_mut(MAIN).unwrap().extend(files);
        let body = self.entries.get(index(number)).unwrap().body.clone();
        let closed = body.lines().find_map(|line| line.strip_prefix("Closes #")?.trim().parse().ok());
        if let Some(issue) = closed {
            self.change(issue, |entry| entry.closed = true);
        }
    }

    fn committed(&self, body: &Value) -> Option<Files> {
        let commit: usize = text(body, "sha").strip_prefix("commit-")?.parse().ok()?;
        self.trees.get(self.commits.get(commit)?.0).cloned()
    }

    fn change(&mut self, number: u64, change: impl FnOnce(&mut Entry)) {
        let entry = self.entries.get_mut(index(number)).unwrap();
        change(entry);
        entry.updated = now();
    }

    fn numbered(&self) -> impl Iterator<Item = Value> {
        (1_u64..).zip(&self.entries).map(|(number, entry)| {
            let mut shown = json!({
                "number": number,
                "node_id": format!("{}-{number}", self.node),
                "title": entry.title,
                "body": entry.body,
                "user": { "login": entry.author },
                "state": if entry.closed { "closed" } else { "open" },
                "created_at": entry.at,
                "updated_at": entry.updated,
            });
            if let (Some(pull), Some(fields)) = (&entry.pull, shown.as_object_mut()) {
                let merged = pull.merged.then(|| entry.updated.clone());
                fields.insert("draft".into(), pull.draft.into());
                fields.insert("merged_at".into(), merged.clone().into());
                fields.insert("pull_request".into(), json!({ "merged_at": merged }));
                fields.insert("head".into(), pull.head.clone().into());
            }
            shown
        })
    }

    fn sha(&mut self, branch: &str) -> Option<String> {
        let files = self.branches.get(branch)?;
        let same = self.snapshots.iter().find(|(_, known)| *known == files);
        let sha = same.map_or_else(|| format!("tip-{}", self.snapshots.len()), |(sha, _)| sha.clone());
        self.snapshots.insert(sha.clone(), files.clone());
        Some(sha)
    }
}

fn index(number: u64) -> usize {
    usize::try_from(number).unwrap() - 1
}

fn now() -> String {
    OffsetDateTime::now_utc().replace_nanosecond(0).unwrap().format(&Rfc3339).unwrap()
}

fn text<'a>(body: &'a Value, name: &str) -> &'a str {
    body.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn refuse(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}

fn missing() -> Response {
    refuse(StatusCode::NOT_FOUND, "Not Found")
}

async fn guard(State(shared): State<Shared>, request: Request<Body>, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    let Some(writer) = shared.knows(&path, request.headers()) else {
        return refuse(StatusCode::UNAUTHORIZED, "Bad credentials");
    };
    let mut request = request;
    request.extensions_mut().insert(writer);
    let about_people = ["/user", "/login/", "/app"].iter().any(|start| path.starts_with(start));
    if about_people {
        return next.run(request).await;
    }
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap();
    let only_looks = path == "/graphql" && (ci::asks(&body) || survey::asks(&body));
    let request = Request::from_parts(parts, Body::from(body));
    let lost = || refuse(StatusCode::BAD_GATEWAY, "Server Error");
    let fault = {
        let mut repo = shared.repo();
        if repo.down && request.uri().path() != "/graphql" {
            return lost();
        }
        if request.method() == Method::GET || only_looks {
            None
        } else {
            let write = format!("{} {}", request.method(), request.uri().path());
            repo.writes.push(write.replace(&format!("/repos/{}", shared.name), ""));
            let count = repo.writes.len();
            repo.faults.remove(&count)
        }
    };
    match fault {
        None => next.run(request).await,
        Some(Fault::LostRequest) => lost(),
        Some(Fault::LostReply) => {
            drop(next.run(request).await);
            lost()
        }
        Some(Fault::Limited) => {
            let reply = refuse(StatusCode::FORBIDDEN, "You have exceeded a secondary rate limit");
            ([("retry-after", "0")], reply).into_response()
        }
        Some(Fault::HangBefore) => {
            shared.hung.notify_one();
            pending().await
        }
        Some(Fault::HangAfter) => {
            drop(next.run(request).await);
            shared.hung.notify_one();
            pending().await
        }
    }
}

type Asked = Query<BTreeMap<String, String>>;

fn paged(shared: &Shared, path: &str, asked: &BTreeMap<String, String>, all: Vec<Value>) -> Response {
    let size = shared.repo().page;
    let page: usize = asked.get("page").map_or(1, |page| page.parse().unwrap());
    let more = all.len() > page * size;
    let shown: Vec<_> = all.into_iter().skip((page - 1) * size).take(size).collect();
    let mut headers = HeaderMap::new();
    if more {
        let kept = asked.iter().filter(|(name, _)| *name != "page");
        let query = kept.map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("&");
        let (url, name) = (&shared.url, shared.name);
        let next = format!("<{url}/repos/{name}{path}?{query}&page={}>; rel=\"next\"", page + 1);
        headers.insert("link", next.parse().unwrap());
    }
    (headers, Json(shown)).into_response()
}

async fn about(State(shared): State<Shared>) -> Json<Value> {
    let (id, may) = (shared.name.bytes().map(u64::from).sum::<u64>(), json!({ "push": true }));
    Json(json!({ "id": id, "full_name": shared.name, "default_branch": MAIN, "permissions": may }))
}

async fn issues(State(shared): State<Shared>, Query(asked): Asked) -> Response {
    let since = asked.get("since").cloned().unwrap_or_default();
    let creator = asked.get("creator").cloned();
    let mine = |entry: &Value| {
        let author = entry.pointer("/user/login").and_then(Value::as_str);
        creator.as_deref().is_none_or(|creator| author == Some(creator))
            && text(entry, "updated_at") >= &*since
    };
    let mut found: Vec<_> = shared.repo().listed().filter(mine).collect();
    if asked.get("direction").is_some_and(|direction| direction == "desc") {
        found.reverse();
    }
    paged(&shared, "/issues", &asked, found)
}

async fn open_issue(
    State(shared): State<Shared>,
    Extension(Writer(by)): Extension<Writer>,
    Json(body): Json<Value>,
) -> Reply {
    let number = shared.repo().add(text(&body, "title"), text(&body, "body"), &by, None);
    let made = shared.repo().numbered().nth(index(number)).unwrap();
    Ok(Json(made))
}

async fn all_comments(State(shared): State<Shared>, Query(asked): Asked) -> Response {
    let since = asked.get("since").cloned().unwrap_or_default();
    let listed = |comment: &&Comment| comment.at >= since && comment.made.elapsed() >= LAG;
    let found = shared.repo().comments.iter().filter(listed).map(Comment::shown).collect();
    paged(&shared, "/issues/comments", &asked, found)
}

async fn comments(State(shared): State<Shared>, Path(number): Path<u64>, Query(asked): Asked) -> Response {
    let ours = |comment: &&Comment| comment.issue == number;
    let found = shared.repo().comments.iter().filter(ours).map(Comment::shown).collect();
    paged(&shared, &format!("/issues/{number}/comments"), &asked, found)
}

async fn comment(
    State(shared): State<Shared>,
    Extension(Writer(by)): Extension<Writer>,
    Path(number): Path<u64>,
    Json(body): Json<Value>,
) -> Reply {
    let made = Comment::new(&by, number, text(&body, "body"));
    let reply = made.shown();
    let mut repo = shared.repo();
    repo.comments.push(made);
    if repo.lose_comment == Some(number) {
        repo.lose_comment = None;
        return Err(refuse(StatusCode::BAD_GATEWAY, "lost comment reply"));
    }
    Ok(Json(reply))
}

async fn pulls(State(shared): State<Shared>, Query(asked): Asked) -> Response {
    let head = asked.get("head").and_then(|head| head.split_once(':')).map(|(_, head)| head.to_owned());
    let all = asked.get("state").is_some_and(|state| state == "all");
    let matching = |entry: &Value| {
        entry.get("pull_request").is_some()
            && head.as_deref().is_none_or(|head| text(entry, "head") == head)
            && (all || text(entry, "state") == "open")
    };
    let found = shared.repo().numbered().filter(matching).collect();
    paged(&shared, "/pulls", &asked, found)
}

async fn open_pull(
    State(shared): State<Shared>,
    Extension(Writer(by)): Extension<Writer>,
    Json(body): Json<Value>,
) -> Reply {
    let mut repo = shared.repo();
    let head = text(&body, "head").to_owned();
    let taken = repo
        .entries
        .iter()
        .any(|entry| !entry.closed && entry.pull.as_ref().is_some_and(|pull| pull.head == head));
    if taken || !repo.branches.contains_key(&head) {
        return Err(refuse(StatusCode::UNPROCESSABLE_ENTITY, "Validation Failed"));
    }
    let draft = body.get("draft").and_then(Value::as_bool).unwrap_or_default();
    let pull = Branching { head, draft, merged: false };
    let number = repo.add(text(&body, "title"), text(&body, "body"), &by, Some(pull));
    let made = repo.numbered().nth(index(number)).unwrap();
    Ok(Json(made))
}

async fn pull(State(shared): State<Shared>, Path(number): Path<u64>) -> Reply {
    let repo = shared.repo();
    let mut reply = repo.numbered().nth(index(number)).ok_or_else(missing)?;
    let head = text(&reply, "head").to_owned();
    if !head.is_empty() {
        let tip = repo.code.as_ref().map(|folder| code::tip(folder, &head));
        let merged = reply.get("merged_at").is_some_and(|at| !at.is_null());
        let sides = [
            ("merged", merged.into()),
            ("head", json!({ "ref": head, "sha": tip.unwrap_or_else(|| "tip".to_owned()) })),
            ("base", json!({ "ref": MAIN, "sha": "tip-of-main" })),
        ];
        let sides = sides.into_iter().map(|(name, side)| (name.to_owned(), side));
        reply.as_object_mut().unwrap().extend(sides);
    }
    repo.review.details(&mut reply);
    Ok(Json(reply))
}

async fn edit(State(shared): State<Shared>, Path(number): Path<u64>, Json(body): Json<Value>) -> Reply {
    let mut repo = shared.repo();
    repo.change(number, |entry| {
        if body.get("title").is_some() {
            text(&body, "title").clone_into(&mut entry.title);
        }
        if body.get("body").is_some() {
            text(&body, "body").clone_into(&mut entry.body);
        }
        if text(&body, "state") == "closed" {
            entry.closed = true;
        }
    });
    repo.numbered().nth(index(number)).map(Json).ok_or_else(missing)
}

async fn user(Extension(Writer(person)): Extension<Writer>) -> Json<Value> {
    Json(json!({ "login": person, "id": person.len() }))
}

async fn shelf(State(shared): State<Shared>, Extension(Writer(person)): Extension<Writer>) -> Json<Value> {
    let absent = shared.app.lock().unwrap().absent.clone();
    let both = [Some(&shared), shared.beside.as_deref()].into_iter().flatten();
    let listed = both.filter(|repo| !absent.contains(&repo.name)).filter_map(|repo| {
        let role = repo.repo().people.get(&person).cloned()?;
        let may = json!({ "admin": role == "admin" });
        Some(json!({ "full_name": repo.name, "private": true, "permissions": may }))
    });
    Json(json!({ "repositories": listed.collect::<Vec<_>>() }))
}

async fn installation(State(shared): State<Shared>) -> Reply {
    let absent = shared.app.lock().unwrap().absent.contains(&shared.name);
    if absent { Err(missing()) } else { Ok(Json(json!({ "id": 5 }))) }
}

async fn lend(State(shared): State<Shared>, Json(body): Json<Value>) -> Reply {
    let wanted = body.pointer("/repositories/0").and_then(Value::as_str).ok_or_else(missing)?;
    let repo = [REPO, TOOL].into_iter().find(|name| name.ends_with(&format!("/{wanted}")));
    let repo = repo.ok_or_else(missing)?;
    let mut app = shared.app.lock().unwrap();
    app.made += 1;
    let token = format!("ghs_{}", app.made);
    app.lent.insert(token.clone(), repo);
    Ok(Json(json!({ "token": token })))
}

async fn authorize(Query(query): Query<BTreeMap<String, String>>) -> Redirect {
    let part = |name: &str| query.get(name).cloned().unwrap_or_default();
    Redirect::to(&format!("{}?code=code-{LOGIN}&state={}", part("redirect_uri"), part("state")))
}

async fn portrait(Path(face): Path<String>) -> Response {
    match face.strip_suffix(".png") {
        Some("nobody") | None => refuse(StatusCode::NOT_FOUND, "Not Found"),
        Some(_) => ([("content-type", "image/png")], FACE).into_response(),
    }
}

async fn make_app(
    Query(query): Query<BTreeMap<String, String>>,
    Form(form): Form<BTreeMap<String, String>>,
) -> Redirect {
    let manifest: Value = serde_json::from_str(form.get("manifest").unwrap()).unwrap();
    let state = query.get("state").cloned().unwrap_or_default();
    Redirect::to(&format!("{}?code=made-1&state={state}", text(&manifest, "redirect_url")))
}

async fn hand_over_app(State(shared): State<Shared>, Path(code): Path<String>) -> Reply {
    let pem = shared.app.lock().unwrap().pem.clone();
    if code != "made-1" || pem.is_empty() {
        return Err(missing());
    }
    let made = json!({ "id": 7, "client_id": "app-id", "client_secret": "app-secret", "pem": pem });
    Ok(Json(made))
}

async fn about_app(State(shared): State<Shared>) -> Json<Value> {
    let lacks = shared.app.lock().unwrap().lacks;
    let all = [
        ("contents", "write"),
        ("issues", "write"),
        ("pull_requests", "write"),
        ("checks", "read"),
        ("statuses", "read"),
        ("actions", "read"),
    ];
    let given: BTreeMap<_, _> = all.into_iter().filter(|(name, _)| Some(*name) != lacks).collect();
    Json(json!({ "html_url": "https://github.com/apps/a3-118", "permissions": given }))
}

async fn pass(State(shared): State<Shared>, Json(body): Json<Value>) -> Response {
    if text(&body, "client_id") != "app-id" {
        return refuse(StatusCode::NOT_FOUND, "Not Found");
    }
    let back = body.get("redirect_uri").and_then(Value::as_str);
    let known = shared.app.lock().unwrap().callback.clone();
    if text(&body, "client_secret") != "app-secret" {
        return Json(json!({ "error": "incorrect_client_credentials" })).into_response();
    }
    if back.zip(known).is_some_and(|(back, known)| back != known) {
        return Json(json!({ "error": "redirect_uri_mismatch" })).into_response();
    }
    let mut app = shared.app.lock().unwrap();
    let refused = json!({ "error": "bad_verification_code" });
    if text(&body, "grant_type") == "refresh_token" {
        let person = app.renewals.remove(text(&body, "refresh_token"));
        return Json(person.map_or(refused, |person| app.grant(&person))).into_response();
    }
    let person = text(&body, "code").strip_prefix("code-").map(ToOwned::to_owned);
    Json(match person {
        Some(person) if app.on => app.grant(&person),
        Some(person) => json!({ "access_token": format!("pass-{person}") }),
        None => refused,
    })
    .into_response()
}

async fn permission(State(shared): State<Shared>, Path(person): Path<String>) -> Json<Value> {
    let permission = shared.repo().people.get(&person).cloned().unwrap_or_else(|| "none".to_owned());
    Json(json!({ "permission": permission }))
}

async fn ready(State(shared): State<Shared>, Json(body): Json<Value>) -> Reply {
    if text(&body, "query").contains("FactoryReview") {
        return review::snapshot(&shared, &body);
    }
    if survey::asks(text(&body, "query").as_bytes()) {
        return survey::seen(&shared);
    }
    if ci::asks(text(&body, "query").as_bytes()) {
        return ci::seen(&shared, text(&body, "query"));
    }
    let id = body.pointer("/variables/id").and_then(Value::as_str).unwrap_or_default();
    let (node, number) = id.split_once('-').ok_or_else(missing)?;
    let shared = if node == "tool" { shared.beside.as_deref().ok_or_else(missing)? } else { &shared };
    if shared.repo().down {
        return Err(refuse(StatusCode::BAD_GATEWAY, "Server Error"));
    }
    let number = number.parse().map_err(|_| missing())?;
    let draft = text(&body, "query").contains("convertPullRequestToDraft");
    shared.repo().change(number, |entry| entry.pull.as_mut().unwrap().draft = draft);
    Ok(Json(json!({ "data": { "changed": { "pullRequest": { "isDraft": draft } } } })))
}

async fn branch(State(shared): State<Shared>, Path(branch): Path<String>) -> Reply {
    let sha = shared.repo().sha(&branch).ok_or_else(missing)?;
    Ok(Json(json!({ "object": { "sha": sha } })))
}

async fn commit(State(shared): State<Shared>, Path(sha): Path<String>) -> Reply {
    let mut repo = shared.repo();
    let files = repo.snapshots.get(&sha).cloned().ok_or_else(missing)?;
    repo.trees.push(files);
    Ok(Json(json!({ "tree": { "sha": format!("tree-{}", repo.trees.len() - 1) } })))
}

async fn add_tree(State(shared): State<Shared>, Json(body): Json<Value>) -> Json<Value> {
    let mut repo = shared.repo();
    let items = body.get("tree").and_then(Value::as_array).into_iter().flatten();
    let files: Vec<_> =
        items.map(|item| (text(item, "path").to_owned(), text(item, "content").to_owned())).collect();
    let base = text(&body, "base_tree").strip_prefix("tree-").and_then(|tree| tree.parse::<usize>().ok());
    let mut tree = base.and_then(|base| repo.trees.get(base).cloned()).unwrap_or_default();
    tree.extend(files);
    repo.trees.push(tree);
    Json(json!({ "sha": format!("tree-{}", repo.trees.len() - 1) }))
}

async fn add_commit(State(shared): State<Shared>, Json(body): Json<Value>) -> Reply {
    let mut repo = shared.repo();
    let tree = text(&body, "tree").strip_prefix("tree-").and_then(|tree| tree.parse().ok());
    let parents = body.get("parents").and_then(Value::as_array).map_or(0, Vec::len);
    repo.commits.push((tree.ok_or_else(missing)?, parents));
    let email = body.pointer("/author/email").and_then(Value::as_str).unwrap_or("real@example.com");
    repo.emails.push(email.to_owned());
    Ok(Json(json!({ "sha": format!("commit-{}", repo.commits.len() - 1) })))
}

async fn open_branch(State(shared): State<Shared>, Json(body): Json<Value>) -> Reply {
    let mut repo = shared.repo();
    let name = text(&body, "ref").strip_prefix("refs/heads/").ok_or_else(missing)?.to_owned();
    if repo.branches.contains_key(&name) {
        return Err(refuse(StatusCode::UNPROCESSABLE_ENTITY, "Reference already exists"));
    }
    let files = repo.committed(&body).ok_or_else(missing)?;
    if let Some(folder) = &repo.code {
        code::open_branch(folder, &name, MAIN);
    }
    repo.branches.insert(name, files);
    Ok(Json(json!({})))
}

async fn move_branch(
    State(shared): State<Shared>,
    Path(branch): Path<String>,
    Json(body): Json<Value>,
) -> Reply {
    let mut repo = shared.repo();
    let files = repo.committed(&body).ok_or_else(missing)?;
    *repo.branches.get_mut(&branch).ok_or_else(missing)? = files;
    Ok(Json(json!({})))
}

async fn drop_branch(State(shared): State<Shared>, Path(branch): Path<String>) -> Response {
    match shared.repo().branches.remove(&branch) {
        Some(_) => StatusCode::NO_CONTENT.into_response(),
        None => refuse(StatusCode::UNPROCESSABLE_ENTITY, "Reference does not exist"),
    }
}

async fn merge_pull(
    State(shared): State<Shared>,
    Path(number): Path<u64>,
    Extension(Writer(who)): Extension<Writer>,
    Json(body): Json<Value>,
) -> Reply {
    let mut repo = shared.repo();
    if let Some(reason) = repo.no_merging {
        return Err(refuse(StatusCode::METHOD_NOT_ALLOWED, reason));
    }
    if !repo.review.matches(&body) {
        return Err(refuse(StatusCode::CONFLICT, "head changed"));
    }
    let way = text(&body, "merge_method");
    if repo.only_way.is_some_and(|only| only != way) {
        let message = format!("{way} merges are not allowed on this repository.");
        return Err(refuse(StatusCode::METHOD_NOT_ALLOWED, &message));
    }
    repo.merges.push(format!("{who} #{number} {way}"));
    repo.merge(number);
    Ok(Json(json!({ "merged": true })))
}

async fn code_branches(State(shared): State<Shared>, Query(asked): Asked, headers: HeaderMap) -> Response {
    let folder = shared.repo().code.clone();
    code::branches(folder, asked.get("service").map_or("", String::as_str), &headers).await
}

async fn code_fetched(State(shared): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let folder = shared.repo().code.clone();
    code::objects(folder, "git-upload-pack", &headers, body).await
}

async fn code_pushed(State(shared): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let folder = shared.repo().code.clone();
    code::objects(folder, "git-receive-pack", &headers, body).await
}

async fn big_files(
    State(shared): State<Shared>,
    Extension(Writer(who)): Extension<Writer>,
    headers: HeaderMap,
    Json(wanted): Json<Value>,
) -> Response {
    let bigs = shared.repo().bigs.clone();
    bigs.batch(&shared.url, &who, &headers, &wanted)
}

async fn root(state: State<Shared>, asked: Asked, headers: HeaderMap) -> Response {
    content(state, Path(String::new()), asked, headers).await
}

async fn content(
    State(shared): State<Shared>,
    Path(path): Path<String>,
    Query(asked): Asked,
    headers: HeaderMap,
) -> Response {
    let repo = shared.repo();
    let at = asked.get("ref").map_or(MAIN, String::as_str);
    let Some(files) = repo.branches.get(at).or_else(|| repo.snapshots.get(at)) else { return missing() };
    if let Some(found) = files.get(&path) {
        let raw = headers.get("accept").is_some_and(|value| value.to_str().unwrap().contains("raw"));
        let packed = BASE64_STANDARD.encode(found);
        let shown = json!({ "sha": format!("blob-{}", found.len()), "content": format!("{packed}\n") });
        return if raw { found.clone().into_response() } else { Json(shown).into_response() };
    }
    let folder = if path.is_empty() { String::new() } else { format!("{path}/") };
    let inside = files.keys().filter_map(|name| {
        let rest = name.strip_prefix(&folder)?;
        let first = rest.split('/').next()?;
        let kind = if rest.contains('/') { "dir" } else { "file" };
        let shown = json!({ "name": first, "path": format!("{folder}{first}"), "type": kind });
        Some((first.to_owned(), shown))
    });
    let items: BTreeMap<_, _> = inside.collect();
    if items.is_empty() && !path.is_empty() {
        return missing();
    }
    Json(items.into_values().collect::<Vec<_>>()).into_response()
}

async fn save(State(shared): State<Shared>, Path(path): Path<String>, Json(body): Json<Value>) -> Reply {
    let mut repo = shared.repo();
    let files = repo.branches.get_mut(text(&body, "branch")).ok_or_else(missing)?;
    let current = files.get(&path).map(|found| format!("blob-{}", found.len()));
    if current.as_deref() != body.get("sha").and_then(Value::as_str) {
        return Err(refuse(StatusCode::CONFLICT, "does not match"));
    }
    let bytes = BASE64_STANDARD.decode(text(&body, "content")).unwrap();
    files.insert(path, String::from_utf8(bytes).unwrap());
    Ok(Json(json!({})))
}
