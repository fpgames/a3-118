use std::{convert::Infallible, future::ready, path::PathBuf, sync::Arc, time::Duration};

use a3_core::{
    ANSWER_LIMIT, CommandKey, Edit, MachineId, OrderId, OrderKey, Person, PipelineId, Receipt, RepoId, RunId,
    SessionId, Spec, StepId,
};
use a3_protocol as wire;
use axum::{
    Extension, Json, Router,
    body::{Body as Bytes, Bytes as Whole},
    extract::{DefaultBodyLimit, FromRequestParts, Multipart, Path, Query, State, rejection::JsonRejection},
    http::{
        HeaderMap, HeaderName, HeaderValue, Method, StatusCode,
        header::{
            CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, LOCATION, REFERRER_POLICY, SET_COOKIE,
            X_CONTENT_TYPE_OPTIONS,
        },
        request::Parts,
    },
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{delete, get, post, put},
};
use futures_util::{Stream, StreamExt, stream};
use serde::Deserialize;
use subtle::ConstantTimeEq;
use tokio::{
    sync::{oneshot, watch},
    time::{Instant, sleep_until, timeout},
};
use tokio_stream::wrappers::BroadcastStream;
use tower::{Layer, util::MapRequestLayer};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

use crate::{
    Access, Arrange, Call, Checkout, Directory, Following, Local, Request, Requests, Standing, Surroundings,
    Told, Trouble,
    code::{CodeCall, CodeSource, Package, READ},
    convert,
    faces::{Faces, face},
    house,
    knocks::{Knock, Knocks, Unheard},
    login::{Passes, forget},
    reply::Problem,
};

const BODY_LIMIT: usize = 2 * 1024 * 1024;
const CODE_LIMIT: usize = 52 * 1024 * 1024;
const HEARTBEAT: Duration = Duration::from_secs(15);
const QUIET: Duration = Duration::from_mins(2);
const LOOK_LIMIT: Duration = Duration::from_secs(25);
const VERSION_LIMIT: usize = 32;
const HOST: &str = "cli";
const PROJECTS: &str = "/v1/projects/";
const POLICY: &str =
    "style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; default-src 'self'";
const LAST_SEEN: HeaderName = HeaderName::from_static("last-event-id");

#[derive(Clone)]
pub(crate) struct Gate {
    upgrade: watch::Sender<Option<(String, Instant)>>,
    minimum: Option<String>,
    access: Arc<Access>,
    requests: Requests,
    passes: Passes,
    now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    random: Arc<dyn Fn() -> String + Send + Sync>,
    code: Option<CodeSource>,
    knocks: Knocks,
    pub faces: Option<Faces>,
}

pub(crate) struct Admin;

struct Machine(MachineId);

pub(crate) struct Visitor {
    person: Person,
    host: bool,
}

struct Member {
    person: Person,
    admin: bool,
    owner: bool,
    repo: RepoId,
}

struct Manager {
    person: Person,
    repo: RepoId,
}

pub(crate) struct Owner(pub Person);

#[derive(Clone)]
struct Chosen(RepoId);

pub(crate) type Body<T> = Result<Json<T>, JsonRejection>;

pub fn router(access: Access, requests: Requests, surroundings: Surroundings) -> Router {
    let Surroundings { now_ms, random, web, files, code, round, faces } = surroundings;
    let passes = Passes::new(access.admin(), round);
    let api = Router::new()
        .route("/healthz", get(async || "ok"))
        .route("/login", get(way_in))
        .route("/login/callback", get(come_in))
        .route("/logout", post(go_out))
        .route("/v1/me", get(me))
        .route("/v1/choices", get(choices))
        .route("/v1/choices/{owner}/{name}", get(preview))
        .route("/v1/projects", get(projects).post(add))
        .route("/v1/projects/{owner}/{name}", delete(shut))
        .route("/v1/projects/{owner}/{name}/machines", put(give))
        .route("/v1/shop", get(shop))
        .route("/v1/events", get(events))
        .route("/v1/topology", get(topology))
        .route("/v1/probes/{token}", post(probed))
        .route("/v1/work", get(listen))
        .route("/v1/knock", post(knock))
        .route("/v1/faces/{login}", get(face))
        .route("/v1/knocks", get(knocks).post(listen_again))
        .route("/v1/knocks/{number}", post(admit).delete(turn_away))
        .route("/v1/runs/{run}/session", post(attach))
        .route("/v1/runs/{run}/prompt", post(prompted))
        .route("/v1/runs/{run}/question", post(questioned))
        .route("/v1/runs/{run}/replies/{number}", post(heard))
        .route("/v1/runs/{run}/remarks/{number}", post(nudged))
        .route("/v1/runs/{run}/tidied", post(tidied))
        .route("/v1/runs/{run}/code", post(push).layer(DefaultBodyLimit::max(CODE_LIMIT)))
        .route("/v1/runs/{run}/inputs", post(inputs))
        .route("/v1/runs/{run}/result", post(finish))
        .route("/v1/runs/{run}/files", post(offer))
        .route("/v1/runs/{run}/files/stored", post(check))
        .route("/v1/runs/{run}/files/{number}", get(link))
        .route("/v1/runs/{run}/files/{number}/open", get(open_file))
        .route("/v1/runs/{run}", get(show))
        .route("/v1/orders", get(orders).post(place))
        .route("/v1/orders/{order}", get(order))
        .route("/v1/orders/{order}/events", get(entries))
        .route("/v1/orders/{order}/commands", post(command))
        .route("/v1/machines", get(machines).post(join))
        .route("/v1/machines/{machine}", put(tune).delete(leave))
        .route("/v1/machines/{machine}/code", post(rekey))
        .route("/v1/machines/{machine}/models", get(look))
        .route("/v1/machines/{machine}/check", post(recheck))
        .route("/v1/looks/{look}", post(looked))
        .route("/v1/project", post(prepared))
        .route("/git/{key}/{repo}/info/refs", get(branches))
        .route("/git/{key}/{repo}/git-upload-pack", post(objects))
        .route("/git/{key}/{repo}/info/lfs/objects/batch", post(lend))
        .route("/git/{key}/{repo}/info/lfs/{run}/{session}/objects/batch", post(borrow))
        .route("/v1/workshop", get(workshop))
        .route("/v1/workshop/models", put(choose))
        .route("/v1/workshop/review", put(review))
        .route("/v1/workshop/sessions", put(sessions))
        .route("/v1/workshop/machines/{machine}/models", get(project_models))
        .route("/v1/workshop/pipelines", post(save))
        .route("/v1/workshop/pipelines/{pipeline}", delete(remove))
        .route("/v1/workshop/proposals/{number}", post(accept).delete(withdraw))
        .route("/v1/workshop/skills", get(skills))
        .route("/v1/workshop/skills/{name}", get(skill))
        .route("/v1/admin/say", post(say))
        .route("/v1/admin/plugin-update", put(announce))
        .merge(house::routes())
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(Gate {
            upgrade: watch::channel(None).0,
            minimum: minimum_plugin(include_str!("../../../../deploy/compatibility.json")),
            access: Arc::new(access),
            requests,
            passes,
            now_ms,
            random,
            code,
            knocks: Knocks::default(),
            faces,
        });
    let api = Router::new().fallback_service(MapRequestLayer::new(narrow).layer(behind(api, web)));
    dressed(api, &policy(files.as_deref(), None))
}

pub(crate) fn behind(api: Router, web: Option<PathBuf>) -> Router {
    match web {
        None => api,
        Some(web) => {
            let index = ServeFile::new(web.join("index.html"));
            api.fallback_service(ServeDir::new(web).fallback(index))
        }
    }
}

pub(crate) fn dressed(site: Router, policy: &HeaderValue) -> Router {
    let fixed = |name, value| SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value));
    let fresh = HeaderValue::from_static("no-cache");
    site.layer(SetResponseHeaderLayer::overriding(CONTENT_SECURITY_POLICY, policy.clone()))
        .layer(SetResponseHeaderLayer::if_not_present(CACHE_CONTROL, fresh))
        .layer(fixed(X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(fixed(REFERRER_POLICY, "no-referrer"))
}

fn narrow(mut request: axum::extract::Request) -> axum::extract::Request {
    let path =
        request.uri().path().strip_prefix(PROJECTS).map(|rest| rest.splitn(3, '/').collect::<Vec<_>>());
    let Some([owner, name, rest]) = path.as_deref() else { return request };
    let Ok(repo) = RepoId::parse(&format!("{owner}/{name}")) else { return request };
    if rest.is_empty() || (*rest == "machines" && request.method() == Method::PUT) {
        return request;
    }
    let query = request.uri().query().map(|query| format!("?{query}")).unwrap_or_default();
    let Ok(place) = format!("/v1/{rest}{query}").parse() else { return request };
    *request.uri_mut() = place;
    request.extensions_mut().insert(Chosen(repo));
    request
}

pub(crate) fn policy(files: Option<&str>, github: Option<&str>) -> HeaderValue {
    let (files, github) = (files.unwrap_or_default(), github.unwrap_or_default());
    let text =
        format!("{POLICY}; form-action 'self' {github}; img-src 'self' {files}; media-src 'self' {files}");
    HeaderValue::from_str(&text).expect("两个地址都检查过，没有特别的字符")
}

impl FromRequestParts<Gate> for Admin {
    type Rejection = Problem;

    fn from_request_parts(parts: &mut Parts, gate: &Gate) -> impl Future<Output = Result<Self, Problem>> {
        ready(gate.access.is_admin(&parts.headers).then_some(Self).ok_or(Problem::Unauthorized))
    }
}

impl FromRequestParts<Gate> for Machine {
    type Rejection = Problem;

    fn from_request_parts(parts: &mut Parts, gate: &Gate) -> impl Future<Output = Result<Self, Problem>> {
        ready(gate.access.machine(&parts.headers).map(Self).ok_or(Problem::Unauthorized))
    }
}

impl FromRequestParts<Gate> for Visitor {
    type Rejection = Problem;

    fn from_request_parts(parts: &mut Parts, gate: &Gate) -> impl Future<Output = Result<Self, Problem>> {
        ready(gate.visitor(&parts.headers).ok_or(Problem::Unauthorized))
    }
}

impl FromRequestParts<Gate> for Member {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, gate: &Gate) -> Result<Self, Problem> {
        let visitor = Visitor::from_request_parts(parts, gate).await?;
        let Directory { repos, .. } = gate.directory().await?;
        let repo = match (parts.extensions.get::<Chosen>(), repos.as_slice()) {
            (Some(Chosen(chosen)), _) => {
                repos.iter().find(|repo| repo.is_same(chosen)).ok_or(Problem::NotAllowed)?.clone()
            }
            (None, []) => return Err(Trouble::NoWorkspace.into()),
            (None, [only]) => only.clone(),
            (None, _) => return Err(a3_core::Refusal::WhichRepo.into()),
        };
        let owner = gate.is_owner(&visitor).await?;
        Ok(Member { owner, ..gate.member(visitor, repo).await? })
    }
}

impl FromRequestParts<Gate> for Manager {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, gate: &Gate) -> Result<Self, Problem> {
        let Member { person, admin, repo, .. } = Member::from_request_parts(parts, gate).await?;
        if admin { Ok(Self { person, repo }) } else { Err(Problem::AdminOnly) }
    }
}

impl FromRequestParts<Gate> for Owner {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, gate: &Gate) -> Result<Self, Problem> {
        let visitor = Visitor::from_request_parts(parts, gate).await?;
        if gate.is_owner(&visitor).await? { Ok(Self(visitor.person)) } else { Err(Problem::OwnerOnly) }
    }
}

impl Gate {
    pub(crate) async fn owner(&self, headers: &HeaderMap) -> Result<bool, Problem> {
        match self.visitor(headers) {
            Some(visitor) => self.is_owner(&visitor).await,
            None => Ok(false),
        }
    }

    fn visitor(&self, headers: &HeaderMap) -> Option<Visitor> {
        if self.access.is_admin(headers) {
            let person = Person::parse(HOST).expect("写在代码里的名字合规");
            return Some(Visitor { person, host: true });
        }
        let known = self.passes.person(headers, (self.now_ms)()).filter(|_| !Access::has_bearer(headers));
        known.map(|person| Visitor { person, host: false })
    }

    async fn known(&self, owner: &str, name: &str) -> Result<RepoId, Problem> {
        let wanted = RepoId::parse(&format!("{owner}/{name}"))?;
        let known = self.directory().await?.repos.into_iter().find(|repo| repo.is_same(&wanted));
        Ok(known.ok_or(a3_core::Refusal::UnknownRepo(wanted))?)
    }

    async fn directory(&self) -> Result<Directory, Problem> {
        self.ask(|reply| Request::Directory { reply }).await
    }

    async fn is_owner(&self, visitor: &Visitor) -> Result<bool, Problem> {
        if visitor.host {
            return Ok(true);
        }
        if self.access.has_owners() {
            return Ok(self.access.is_owner(&visitor.person));
        }
        let Some(home) = self.directory().await?.home else { return Ok(false) };
        Ok(self.standing(&visitor.person, &home, (self.now_ms)()).await? == Standing::Admin)
    }

    async fn member(&self, visitor: Visitor, repo: RepoId) -> Result<Member, Problem> {
        let Visitor { person, host } = visitor;
        if host {
            return Ok(Member { person, admin: true, owner: false, repo });
        }
        match self.standing(&person, &repo, (self.now_ms)()).await? {
            Standing::Outsider => Err(Problem::NotAllowed),
            Standing::Writer => Ok(Member { person, admin: false, owner: false, repo }),
            Standing::Admin => Ok(Member { person, admin: true, owner: false, repo }),
        }
    }

    async fn may_see(&self, visitor: Visitor, run: &RunId) -> Result<(), Problem> {
        match self.ask(|reply| Request::Whose { run: run.clone(), reply }).await? {
            Some(repo) => self.member(visitor, repo).await.map(drop),
            None if visitor.host => Ok(()),
            None => Err(a3_core::Refusal::UnknownRun(run.clone()).into()),
        }
    }

    async fn rooms(&self, visitor: &Visitor) -> Result<Vec<(RepoId, bool)>, Problem> {
        let mut rooms = Vec::new();
        for repo in self.directory().await?.repos {
            let standing = if visitor.host {
                Standing::Admin
            } else {
                self.standing(&visitor.person, &repo, (self.now_ms)()).await?
            };
            if standing != Standing::Outsider {
                rooms.push((repo, standing == Standing::Admin));
            }
        }
        Ok(rooms)
    }

    async fn standing(&self, person: &Person, repo: &RepoId, now_ms: u64) -> Result<Standing, Problem> {
        match self.passes.role(person, repo, now_ms) {
            Some(role) => Ok(role),
            None => self.learn(person, repo, now_ms).await,
        }
    }

    async fn still_lets_in(&self, visitor: Option<&Person>, repo: &RepoId) -> bool {
        let Some(person) = visitor else { return true };
        let standing = self.standing(person, repo, (self.now_ms)()).await;
        standing.is_ok_and(|standing| standing != Standing::Outsider)
    }

    async fn learn(&self, person: &Person, repo: &RepoId, now_ms: u64) -> Result<Standing, Problem> {
        let (asked, of) = (person.clone(), repo.clone());
        let role = self.ask(|reply| Request::Standing { repo: of, person: asked, reply }).await??;
        self.passes.learn(person, repo, role, now_ms);
        Ok(role)
    }

    async fn at<T>(
        &self,
        repo: RepoId,
        local: impl FnOnce(oneshot::Sender<T>) -> Local,
    ) -> Result<T, Problem> {
        self.ask(|reply| Request::At { repo, local: local(reply) }).await
    }

    pub(crate) async fn ask<T>(
        &self,
        request: impl FnOnce(oneshot::Sender<T>) -> Request,
    ) -> Result<T, Problem> {
        let (reply, answer) = oneshot::channel();
        let request = request(reply);
        if matches!(request, Request::Pushed { .. }) {
            self.requests.send(request).await.map_err(|_| Problem::Stopping)?;
        } else {
            self.requests.try_send(request).map_err(|error| match error {
                tokio::sync::mpsc::error::TrySendError::Full(_) => Problem::Busy,
                tokio::sync::mpsc::error::TrySendError::Closed(_) => Problem::Stopping,
            })?;
        }
        answer.await.map_err(|_| Problem::Stopping)
    }
}

#[derive(Deserialize)]
struct Caller {
    version: Option<String>,
    renews: Option<u8>,
}

fn minimum_plugin(policy: &str) -> Option<String> {
    let settings: serde_json::Value = serde_json::from_str(policy).expect("兼容声明必须是 JSON");
    let value = settings.get("minimumPlugin").expect("必须声明最低插件版本");
    if value.is_null() {
        return None;
    }
    let version = value.as_str().expect("最低插件版本必须是字符串");
    assert!(a3_core::plugin_version(version).is_some(), "最低插件版本必须是三段数字");
    Some(version.to_owned())
}

async fn announce(_: Admin, State(gate): State<Gate>, body: Body<String>) -> Result<Json<bool>, Problem> {
    let Json(minimum) = body?;
    if a3_core::plugin_version(&minimum).is_none() {
        return Err(Problem::InvalidVersion);
    }
    gate.upgrade.send_replace(Some((minimum, Instant::now() + Duration::from_mins(35))));
    Ok(Json(true))
}

fn upgrade_event(minimum: String, required: bool) -> Event {
    Event::default()
        .event(wire::event::PLUGIN_UPDATE)
        .json_data(wire::PluginUpdate { minimum, required })
        .expect("升级提示能写成 JSON")
}

fn notices(
    mut rx: watch::Receiver<Option<(String, Instant)>>,
    version: Option<(u32, u32, u32)>,
) -> impl Stream<Item = Event> {
    rx.mark_changed();
    stream::unfold((rx, None), move |(mut rx, mut shown): (_, Option<(String, Instant)>)| async move {
        loop {
            if let Some((_, expiry)) = &shown {
                tokio::select! {
                    changed = rx.changed() => changed.ok()?,
                    () = sleep_until(*expiry) => return Some((upgrade_event(String::new(), false), (rx, None))),
                }
            } else {
                rx.changed().await.ok()?;
            }
            let pending = rx
                .borrow_and_update()
                .clone()
                .filter(|(v, end)| *end > Instant::now() && version < a3_core::plugin_version(v));
            let changed = shown.as_ref().map(|v| &v.0) != pending.as_ref().map(|v| &v.0);
            shown = pending;
            if changed {
                let minimum = shown.as_ref().map(|v| v.0.clone()).unwrap_or_default();
                return Some((upgrade_event(minimum, false), (rx, shown)));
            }
        }
    })
}

async fn listen(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Query(Caller { version, renews }): Query<Caller>,
) -> Result<Response, Problem> {
    let name = machine.to_string();
    let plain = |text: &String| {
        text.len() <= VERSION_LIMIT && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'.')
    };
    let version = version.filter(plain);
    let current = version.as_deref().and_then(a3_core::plugin_version);
    if let Some(minimum) = &gate.minimum
        && current < a3_core::plugin_version(minimum)
    {
        let event = upgrade_event(minimum.clone(), true);
        return Ok(Sse::new(stream::iter([Ok::<_, Infallible>(event)])).into_response());
    }
    let updates = notices(gate.upgrade.subscribe(), current);
    let key = gate.access.keys().key(&machine).map(|key| gate.passes.git_key(&key));
    let can_renew = renews == Some(1);
    let listening = gate.ask(|reply| Request::Listen { machine, version, can_renew, reply }).await??;
    let link = |key: &String, Checkout { repo, name }: &Checkout| {
        let path = format!("/git/{key}/{name}.git");
        wire::RepoLink { name: name.clone(), path, repo: Some(repo.to_string()) }
    };
    let repos =
        key.map(|key| listening.repos.iter().map(|checkout| link(&key, checkout)).collect::<Vec<_>>());
    let repos = repos.filter(|_| gate.code.is_some());
    let hello = wire::Hello {
        protocol: wire::PROTOCOL,
        machine: name,
        answer_limit_bytes: ANSWER_LIMIT,
        open: listening.open().map(ToString::to_string).collect(),
        repo: repos.as_ref().and_then(|repos| repos.first().cloned()),
        repos,
    };
    let hello = Event::default().event(wire::event::HELLO).json_data(hello);
    let calls = listening.calls().map(|call| match call {
        Call::Do(parcel) => {
            let work = convert::work(*parcel);
            Event::default().event(wire::event::WORK).id(work.run.clone()).json_data(work)
        }
        Call::Drop(run) => {
            let dropped = wire::Dropped { run: run.to_string() };
            Event::default().event(wire::event::DROPPED).json_data(dropped)
        }
        Call::Reply(reply) => Event::default().event(wire::event::REPLY).json_data(convert::reply(reply)),
        Call::Nudge(reply) => Event::default().event(wire::event::REMARK).json_data(convert::reply(reply)),
        Call::Probe(token) => Event::default().event(wire::event::PROBE).json_data(token),
        Call::Tidy { run, session } => {
            let tidy = wire::Tidy { run: run.to_string(), session: session.to_string() };
            Event::default().event(wire::event::TIDY).json_data(tidy)
        }
        Call::Renew => {
            let quiet_ms = QUIET.as_millis().try_into().expect("两分钟放得下");
            Event::default().event(wire::event::RENEW).json_data(wire::Renew { quiet_ms })
        }
        Call::Look(look) => Event::default().event(wire::event::LOOK).json_data(wire::Look { look }),
    });
    let work = calls.map(|event| Some(event.expect("这些类型都能写成 JSON"))).chain(stream::iter([None]));
    let rest =
        stream::select(work, updates.map(Some)).take_while(|item| ready(item.is_some())).filter_map(ready);
    let events = stream::iter([hello.expect("握手信息能写成 JSON")]).chain(rest).map(Ok::<_, Infallible>);
    Ok(Sse::new(events).keep_alive(KeepAlive::new().interval(HEARTBEAT)).into_response())
}

async fn finish(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(run): Path<String>,
    body: Body<wire::RunResult>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let run = RunId::parse(&run)?;
    let Json(result) = body?;
    let outcome = convert::outcome(result)?;
    let receipt = gate.ask(|reply| Request::Finish { run, machine, outcome, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn say(
    _: Admin,
    State(gate): State<Gate>,
    body: Body<wire::Say>,
) -> Result<Json<wire::SayReply>, Problem> {
    let Json(say) = body?;
    let ask = convert::ask(say)?;
    let run = gate.ask(|reply| Request::Ask { ask, reply }).await??;
    Ok(Json(wire::SayReply { run: run.to_string() }))
}

async fn offer(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(run): Path<String>,
    body: Body<wire::Offers>,
) -> Result<Json<wire::Tickets>, Problem> {
    let run = RunId::parse(&run)?;
    let Json(wire::Offers { files }) = body?;
    let offers = files.iter().map(convert::offer).collect::<Result<_, _>>()?;
    let tickets = gate.ask(|reply| Request::Offer { run, machine, offers, reply }).await??;
    Ok(Json(convert::tickets(tickets)))
}

async fn check(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(run): Path<String>,
) -> Result<Json<wire::HandedIn>, Problem> {
    let run = RunId::parse(&run)?;
    let handed_in = gate.ask(|reply| Request::Check { run, machine, reply }).await??;
    Ok(Json(convert::handed_in(handed_in)))
}

async fn link(
    visitor: Visitor,
    State(gate): State<Gate>,
    Path((run, number)): Path<(String, u32)>,
) -> Result<Json<wire::FileLink>, Problem> {
    let run = RunId::parse(&run)?;
    gate.may_see(visitor, &run).await?;
    let link = gate.ask(|reply| Request::Link { run, number, reply }).await??;
    Ok(Json(convert::link(link)))
}

async fn show(
    _: Admin,
    State(gate): State<Gate>,
    Path(run): Path<String>,
) -> Result<Json<wire::RunView>, Problem> {
    let id = RunId::parse(&run)?;
    let run = gate.ask(|reply| Request::Show { run: id.clone(), reply }).await?;
    Ok(Json(convert::run(run.ok_or(a3_core::Refusal::UnknownRun(id))?)))
}

#[derive(Deserialize)]
pub(crate) struct Callback {
    pub code: Option<String>,
    pub state: Option<String>,
}

#[derive(Deserialize)]
struct After {
    after: Option<u64>,
}

async fn way_in(State(gate): State<Gate>) -> Result<Response, Problem> {
    let state = (gate.random)();
    let remembered = gate.passes.remember(&state, (gate.now_ms)());
    let way = gate.ask(|reply| Request::WayIn { state, reply }).await??;
    Ok(send_to(&way, Some(remembered)))
}

async fn come_in(
    State(gate): State<Gate>,
    headers: HeaderMap,
    Query(Callback { code, state }): Query<Callback>,
) -> Result<Response, Problem> {
    let now_ms = (gate.now_ms)();
    let expected = state.is_some_and(|state| gate.passes.expects(&headers, &state, now_ms));
    let Some(code) = code.filter(|_| expected) else { return Ok(send_to("/?login=again", None)) };
    let Ok(person) = gate.ask(|reply| Request::Who { code, reply }).await? else {
        return Ok(send_to("/?login=again", None));
    };
    let visitor = Visitor { person: person.clone(), host: false };
    if !gate.is_owner(&visitor).await? && gate.rooms(&visitor).await?.is_empty() {
        return Ok(send_to("/?login=denied", None));
    }
    Ok(send_to("/", Some(gate.passes.issue(&person, now_ms))))
}

async fn go_out() -> Response {
    ([(SET_COOKIE, forget())], StatusCode::NO_CONTENT).into_response()
}

pub(crate) fn send_to(place: &str, cookie: Option<HeaderValue>) -> Response {
    let mut reply = StatusCode::FOUND.into_response();
    let headers = reply.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(place) = HeaderValue::from_str(place) {
        headers.insert(LOCATION, place);
    }
    if let Some(cookie) = cookie {
        headers.insert(SET_COOKIE, cookie);
    }
    reply
}

async fn me(
    visitor: Visitor,
    chosen: Option<Extension<Chosen>>,
    State(gate): State<Gate>,
) -> Result<Json<wire::Me>, Problem> {
    let owner = gate.is_owner(&visitor).await?;
    let mut rooms = gate.rooms(&visitor).await?;
    if let Some(Extension(Chosen(chosen))) = &chosen {
        rooms.retain(|(repo, _)| repo.is_same(chosen));
    }
    if rooms.is_empty() && (chosen.is_some() || !owner) {
        return Err(Problem::NotAllowed);
    }
    let admin = matches!(rooms.as_slice(), [(_, true)]);
    let Visitor { person, host } = visitor;
    let login = person.to_string();
    let known = host || gate.ask(|reply| Request::Known { person, reply }).await??;
    Ok(Json(wire::Me { login, admin, owner, known }))
}

async fn projects(
    visitor: Visitor,
    State(gate): State<Gate>,
) -> Result<Json<Vec<wire::ProjectView>>, Problem> {
    let rooms = gate.rooms(&visitor).await?;
    let repos = rooms.iter().map(|(repo, _)| repo.clone()).collect();
    let found = gate.ask(|reply| Request::Projects { repos, reply }).await?;
    let admin = |repo: &RepoId| rooms.iter().any(|(known, admin)| known == repo && *admin);
    Ok(Json(
        found
            .into_iter()
            .map(|one| (admin(&one.repo), one))
            .map(|(admin, one)| convert::project_view(one, admin))
            .collect(),
    ))
}

async fn choices(Owner(person): Owner, State(gate): State<Gate>) -> Result<Json<wire::Choices>, Problem> {
    let offers = gate.ask(|reply| Request::Offers { person, reply }).await??;
    Ok(Json(convert::choices(offers, &gate.directory().await?.repos)))
}

async fn preview(
    _: Owner,
    State(gate): State<Gate>,
    Path((owner, name)): Path<(String, String)>,
) -> Result<Json<wire::Preview>, Problem> {
    let repo = RepoId::parse(&format!("{owner}/{name}"))?;
    let front = gate.ask(|reply| Request::Peek { repo, reply }).await??;
    let ready_made = front.config != Some(Ok(a3_core::Config::plain()));
    Ok(Json(convert::preview(front, ready_made)))
}

async fn recheck(
    Manager { repo, .. }: Manager,
    State(gate): State<Gate>,
    Path(machine): Path<String>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let machine = MachineId::parse(&machine)?;
    Ok(Json(convert::receipt(gate.at(repo, |reply| Local::Recheck { machine, reply }).await??)))
}

async fn add(
    _: Owner,
    State(gate): State<Gate>,
    body: Body<wire::AddProject>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let Json(wire::AddProject { repo, machines }) = body?;
    let (repo, given) = (RepoId::parse(&repo)?, convert::given(machines)?);
    let wanted = repo.clone();
    let found = gate.ask(|reply| Request::Find { repo: wanted, reply }).await??;
    let repo = found.ok_or(Trouble::NoSuchRepo(repo))?;
    let receipt = gate.ask(|reply| Request::Arrange(Arrange::Add { repo, given, reply })).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn shut(
    _: Owner,
    State(gate): State<Gate>,
    Path((owner, name)): Path<(String, String)>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let repo = gate.known(&owner, &name).await?;
    let receipt = gate.ask(|reply| Request::Arrange(Arrange::Shut { repo, reply })).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn give(
    _: Owner,
    State(gate): State<Gate>,
    Path((owner, name)): Path<(String, String)>,
    body: Body<wire::GiveMachines>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let given = convert::given(body?.0.machines)?;
    let repo = gate.known(&owner, &name).await?;
    let receipt = gate.ask(|reply| Request::Arrange(Arrange::Give { repo, given, reply })).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn shop(Member { repo, .. }: Member, State(gate): State<Gate>) -> Result<Json<wire::Shop>, Problem> {
    Ok(Json(convert::shop(gate.at(repo, |reply| Local::Shop { reply }).await?)))
}

async fn events(
    Member { person, repo, .. }: Member,
    State(gate): State<Gate>,
    headers: HeaderMap,
    Query(After { after }): Query<After>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, Problem> {
    let seen = headers.get(LAST_SEEN).and_then(|seen| seen.to_str().ok()).and_then(|seen| seen.parse().ok());
    let after = seen.or(after);
    let Following { backlog, coming } = gate.at(repo.clone(), |reply| Local::Follow { after, reply }).await?;
    let theirs = repo.clone();
    let again = || Event::default().event(wire::event::RESET).data("{}");
    let reset = backlog.is_none().then(again);
    let visitor = (!gate.access.is_admin(&headers)).then_some(person);
    let coming = BroadcastStream::new(coming)
        .take_while(move |entry| {
            let (complete, gate, visitor) = (entry.is_ok(), gate.clone(), visitor.clone());
            let repo = repo.clone();
            async move { complete && gate.still_lets_in(visitor.as_ref(), &repo).await }
        })
        .filter_map(|entry| ready(entry.ok()))
        .filter(move |told| ready(!matches!(told, Told::News(entry) if entry.repo != theirs)));
    let missed = backlog.unwrap_or_default().into_iter().map(Told::News);
    let news = stream::iter(missed).chain(coming).map(move |told| match told {
        Told::Changed => again(),
        Told::News(entry) => {
            let seq = entry.seq.to_string();
            let event = Event::default().event(wire::event::NEWS).id(seq);
            event.json_data(convert::event(entry)).expect("这些类型都能写成 JSON")
        }
    });
    let hello = Event::default().comment("已连上");
    let all = stream::iter([Some(hello), reset].into_iter().flatten()).chain(news).map(Ok);
    Ok(Sse::new(all).keep_alive(KeepAlive::new().interval(HEARTBEAT)))
}

async fn attach(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(run): Path<String>,
    body: Body<wire::Attach>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let run = RunId::parse(&run)?;
    let session = SessionId::parse(&body?.0.session)?;
    let receipt = gate.ask(|reply| Request::Attach { run, machine, session, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn prompted(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(run): Path<String>,
    body: Body<wire::Prompted>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let run = RunId::parse(&run)?;
    let prompt = body?.0.prompt.as_ref().map(convert::prompt).transpose()?;
    let receipt = gate.ask(|reply| Request::Prompted { run, machine, prompt, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn questioned(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(run): Path<String>,
    body: Body<wire::Question>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let (run, question) = (RunId::parse(&run)?, convert::question(body?.0));
    let receipt = gate.ask(|reply| Request::Questioned { run, machine, question, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn heard(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path((run, number)): Path<(String, u32)>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let run = RunId::parse(&run)?;
    let receipt = gate.ask(|reply| Request::Heard { run, machine, number, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn nudged(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path((run, number)): Path<(String, u32)>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let run = RunId::parse(&run)?;
    let receipt = gate.ask(|reply| Request::Nudged { run, machine, number, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn tidied(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(run): Path<String>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let run = RunId::parse(&run)?;
    let receipt = gate.ask(|reply| Request::Tidied { run, machine, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn push(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(run): Path<String>,
    mut parts: Multipart,
) -> Result<Json<wire::Pushed>, Problem> {
    let run = RunId::parse(&run)?;
    let code = gate.code.clone().ok_or(Trouble::NoWorkspace)?;
    let (mut session, mut bundle) = (None, None);
    while let Some(part) = parts.next_field().await? {
        match part.name() {
            Some("session") => session = Some(SessionId::parse(&part.text().await?)?),
            Some("code") => bundle = Some(part.bytes().await?),
            _ => {}
        }
    }
    let (Some(session), Some(bundle)) = (session, bundle) else {
        return Err(Trouble::BadCode("没有收到代码包".to_owned()).into());
    };
    let errand = {
        let (run, machine, session) = (run.clone(), machine.clone(), session.clone());
        gate.ask(|reply| Request::MayPush { run, machine, session, reply }).await??
    };
    let page = (code.page)(&errand.repo);
    let pushed = (code.take)(Package { errand, run: run.clone(), session }, bundle).await?;
    let told = pushed.clone();
    gate.ask(|reply| Request::Pushed { run, machine, code: told, reply }).await??;
    Ok(Json(convert::pushed(pushed, &page)))
}

async fn inputs(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(run): Path<String>,
) -> Result<Json<wire::Inputs>, Problem> {
    let run = RunId::parse(&run)?;
    Ok(Json(convert::inputs(gate.ask(|reply| Request::Inputs { run, machine, reply }).await??)))
}

async fn open_file(
    visitor: Visitor,
    State(gate): State<Gate>,
    Path((run, number)): Path<(String, u32)>,
) -> Result<Response, Problem> {
    let run = RunId::parse(&run)?;
    gate.may_see(visitor, &run).await?;
    let link = gate.ask(|reply| Request::Link { run, number, reply }).await??;
    let mut reply = send_to(&link.url, None);
    reply.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
    Ok(reply)
}

async fn place(
    member: Member,
    State(gate): State<Gate>,
    body: Body<wire::PlaceOrder>,
) -> Result<Json<wire::OrderView>, Problem> {
    let Json(placed) = body?;
    let pipeline = placed.pipeline.as_deref().map(PipelineId::parse).transpose()?;
    let key = OrderKey::parse(&placed.key)?;
    let (spec, by, owner) = (Spec::parse(convert::draft(placed))?, member.person, member.owner);
    let order = gate.at(member.repo, |reply| Local::Place { key, spec, by, pipeline, reply }).await??;
    Ok(Json(convert::order(order, owner)))
}

async fn orders(
    Member { repo, owner, .. }: Member,
    State(gate): State<Gate>,
) -> Result<Json<Vec<wire::OrderView>>, Problem> {
    let orders = gate.at(repo, |reply| Local::Orders { reply }).await?;
    Ok(Json(orders.into_iter().map(|order| convert::order(order, owner)).collect()))
}

async fn order(
    Member { repo, owner, .. }: Member,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
) -> Result<Json<wire::OrderView>, Problem> {
    let id = OrderId(number);
    let order = gate.at(repo, |reply| Local::Order { order: id, reply }).await?;
    Ok(Json(convert::order(order.ok_or(a3_core::Refusal::UnknownOrder(id))?, owner)))
}

async fn entries(
    Member { repo, .. }: Member,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
) -> Result<Json<Vec<wire::EventView>>, Problem> {
    let entries = gate.at(repo, |reply| Local::Entries { order: OrderId(number), reply }).await??;
    Ok(Json(entries.into_iter().map(convert::event).collect()))
}

async fn command(
    member: Member,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
    body: Body<wire::CommandOrder>,
) -> Result<Json<wire::OrderView>, Problem> {
    let Json(wire::CommandOrder { key, command }) = body?;
    let (order, key, by, owner) = (OrderId(number), CommandKey::parse(&key)?, member.person, member.owner);
    if matches!(command, wire::Command::Merge) && !owner {
        return Err(Problem::OwnerOnly);
    }
    let command = convert::command(command)?;
    let order = gate.at(member.repo, |reply| Local::Command { order, key, by, command, reply }).await??;
    Ok(Json(convert::order(order, owner)))
}

async fn topology(_: Owner, State(gate): State<Gate>) -> Result<Json<Vec<wire::MachineView>>, Problem> {
    let stations = gate.ask(|reply| Request::Machines { measure: true, reply }).await?;
    Ok(Json(stations.into_iter().map(convert::machine).collect()))
}

async fn probed(
    Machine(machine): Machine,
    Path(token): Path<String>,
    State(gate): State<Gate>,
) -> Result<StatusCode, Problem> {
    gate.ask(|reply| Request::Probed { machine, token, reply }).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn machines(
    visitor: Visitor,
    chosen: Option<Extension<Chosen>>,
    State(gate): State<Gate>,
) -> Result<Json<Vec<wire::MachineView>>, Problem> {
    let owner = chosen.is_none() && gate.is_owner(&visitor).await?;
    let mut rooms: Vec<_> = gate.rooms(&visitor).await?.into_iter().map(|(repo, _)| repo).collect();
    if let Some(Extension(Chosen(chosen))) = &chosen {
        rooms.retain(|repo| repo.is_same(chosen));
    }
    if rooms.is_empty() && !owner {
        return Err(Problem::NotAllowed);
    }
    let mut stations = gate.ask(|reply| Request::Machines { measure: false, reply }).await?;
    if !owner {
        for station in &mut stations {
            station.lent.retain(|lent| rooms.contains(&lent.repo));
            station.doing.retain(|doing| rooms.contains(&doing.repo));
        }
        stations.retain(|station| !station.lent.is_empty());
    }
    Ok(Json(stations.into_iter().map(convert::machine).collect()))
}

async fn join(
    _: Owner,
    State(gate): State<Gate>,
    body: Body<wire::JoinMachine>,
) -> Result<Json<wire::Joined>, Problem> {
    let machine = MachineId::parse(&body?.0.machine)?;
    let code = gate.ask(|reply| Request::Arrange(Arrange::Join { machine, reply })).await??;
    Ok(Json(wire::Joined { code }))
}

async fn knock(
    State(gate): State<Gate>,
    headers: HeaderMap,
    body: Whole,
) -> Result<Json<wire::Knocked>, Problem> {
    let key = gate.access.stranger(&headers).ok_or(Problem::Unauthorized)?;
    let name = serde_json::from_slice(&body).ok().and_then(|wire::Knock { name }| name);
    let number =
        gate.knocks.hear(&key, name.as_deref(), (gate.now_ms)()).map_err(|unheard| match unheard {
            Unheard::TurnedAway => Problem::Unauthorized,
            Unheard::Crowded => Problem::Crowded,
        })?;
    Ok(Json(wire::Knocked { number }))
}

async fn knocks(_: Owner, State(gate): State<Gate>) -> Json<Vec<wire::KnockView>> {
    let waiting = gate.knocks.waiting((gate.now_ms)()).into_iter();
    Json(waiting.map(|Knock { number, name, since_ms }| wire::KnockView { number, name, since_ms }).collect())
}

async fn listen_again(owner: Owner, State(gate): State<Gate>) -> Json<Vec<wire::KnockView>> {
    gate.knocks.listen_again((gate.now_ms)());
    knocks(owner, State(gate)).await
}

async fn admit(
    _: Owner,
    State(gate): State<Gate>,
    Path(number): Path<String>,
    body: Body<wire::JoinMachine>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let machine = MachineId::parse(&body?.0.machine)?;
    let key = gate.knocks.key(&number, (gate.now_ms)()).ok_or(Problem::Gone)?;
    let known = key.clone();
    let receipt = gate.ask(|reply| Request::Arrange(Arrange::Admit { machine, key, reply })).await??;
    gate.knocks.let_in(&known, (gate.now_ms)());
    Ok(Json(convert::receipt(receipt)))
}

async fn turn_away(
    _: Owner,
    State(gate): State<Gate>,
    Path(number): Path<String>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let key = gate.knocks.key(&number, (gate.now_ms)()).ok_or(Problem::Gone)?;
    gate.knocks.turn_away(key, (gate.now_ms)());
    Ok(Json(convert::receipt(Receipt::Applied)))
}

async fn rekey(
    _: Owner,
    State(gate): State<Gate>,
    Path(machine): Path<String>,
) -> Result<Json<wire::Joined>, Problem> {
    let machine = MachineId::parse(&machine)?;
    let code = gate.ask(|reply| Request::Arrange(Arrange::Rekey { machine, reply })).await??;
    Ok(Json(wire::Joined { code }))
}

async fn tune(
    _: Owner,
    chosen: Option<Extension<Chosen>>,
    State(gate): State<Gate>,
    Path(machine): Path<String>,
    body: Body<wire::Tuning>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let machine = MachineId::parse(&machine)?;
    let tuning = convert::tuning(body?.0)?;
    let at = chosen.map(|Extension(Chosen(repo))| repo);
    let receipt = gate.ask(|reply| Request::Arrange(Arrange::Tune { machine, tuning, at, reply })).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn leave(
    _: Owner,
    State(gate): State<Gate>,
    Path(machine): Path<String>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let machine = MachineId::parse(&machine)?;
    let key = gate.access.keys().key(&machine);
    let receipt = gate.ask(|reply| Request::Arrange(Arrange::Leave { machine, reply })).await??;
    if let Some(key) = key {
        gate.knocks.turn_away(key, (gate.now_ms)());
    }
    Ok(Json(convert::receipt(receipt)))
}

async fn look(
    _: Owner,
    State(gate): State<Gate>,
    Path(machine): Path<String>,
) -> Result<Json<wire::Catalog>, Problem> {
    let machine = MachineId::parse(&machine)?;
    let looking = gate.ask(|reply| Request::Arrange(Arrange::Look { machine, reply }));
    Ok(Json(timeout(LOOK_LIMIT, looking).await.map_err(|_| Trouble::NoAnswer)???))
}

async fn looked(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Path(look): Path<String>,
    body: Body<wire::Catalog>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let Json(catalog) = body?;
    let receipt =
        gate.ask(|reply| Request::Arrange(Arrange::Looked { machine, look, catalog, reply })).await?;
    Ok(Json(convert::receipt(receipt)))
}

async fn workshop(
    Member { repo, .. }: Member,
    State(gate): State<Gate>,
) -> Result<Json<wire::Workshop>, Problem> {
    Ok(Json(convert::bench(gate.at(repo, |reply| Local::Bench { reply }).await?)))
}

async fn project_models(
    Manager { repo, .. }: Manager,
    State(gate): State<Gate>,
    Path(machine): Path<String>,
) -> Result<Json<wire::Catalog>, Problem> {
    let machine = MachineId::parse(&machine)?;
    let stations = gate.ask(|reply| Request::Machines { measure: false, reply }).await?;
    if !stations.iter().any(|station| {
        station.machine.id == machine && station.lent.iter().any(|project| project.repo == repo)
    }) {
        return Err(Problem::NotAllowed);
    }
    let looking = gate.ask(|reply| Request::Arrange(Arrange::Look { machine, reply }));
    let mut catalog = timeout(LOOK_LIMIT, looking).await.map_err(|_| Trouble::NoAnswer)???;
    catalog.favorites.clear();
    catalog.recents.clear();
    Ok(Json(catalog))
}

async fn sessions(
    Manager { person, repo }: Manager,
    State(gate): State<Gate>,
    body: Body<wire::Sessions>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let Json(wire::Sessions { revision, development, review, .. }) = body?;
    let sessions = Box::new(a3_core::Sessions {
        revision,
        development: convert::session(development),
        review: convert::session(review),
        by: Some(person),
    });
    let receipt = gate.at(repo, |reply| Local::Sessions { sessions, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn review(
    Manager { person, repo }: Manager,
    State(gate): State<Gate>,
    body: Body<wire::ReviewPolicy>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let Json(wire::ReviewPolicy { revision, skill, enabled, auto_merge, .. }) = body?;
    let skill = skill.as_deref().map(StepId::parse).transpose()?;
    if enabled {
        let name = skill.clone().ok_or(Problem::NoSkill)?;
        let found = gate.at(repo.clone(), |reply| Local::Skill { name, reply }).await??;
        if found.is_none_or(|text| text.trim().is_empty() || text.len() > a3_core::SKILL_LIMIT) {
            return Err(Problem::NoSkill);
        }
    }
    let policy = a3_core::ReviewPolicy { revision, skill, enabled, auto_merge, by: Some(person) };
    let receipt = gate.at(repo, |reply| Local::Review { policy, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn choose(
    Manager { repo, .. }: Manager,
    State(gate): State<Gate>,
    body: Body<wire::Chosen>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let Json(wire::Chosen { pipeline, step, model }) = body?;
    let step = (PipelineId::parse(&pipeline)?, StepId::parse(&step)?);
    let model = model.map(convert::picked);
    let receipt = gate.at(repo, |reply| Local::Choose { step, model, reply }).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn save(
    Manager { person: by, repo }: Manager,
    State(gate): State<Gate>,
    body: Body<wire::SavePipeline>,
) -> Result<Json<wire::Proposal>, Problem> {
    let Json(wire::SavePipeline { commit: seen, pipeline, skills }) = body?;
    let skills = skills.into_iter().map(convert::skill).collect();
    let edit = Edit::Save { pipeline: convert::drawn(pipeline)?, skills };
    let proposal = gate.at(repo, |reply| Local::Edit { edit, seen, by, reply }).await??;
    Ok(Json(convert::proposal(proposal)))
}

async fn remove(
    Manager { person: by, repo }: Manager,
    State(gate): State<Gate>,
    Path(pipeline): Path<String>,
) -> Result<Json<wire::Proposal>, Problem> {
    let edit = Edit::Remove { pipeline: PipelineId::parse(&pipeline)? };
    let proposal = gate.at(repo, |reply| Local::Edit { edit, seen: None, by, reply }).await??;
    Ok(Json(convert::proposal(proposal)))
}

async fn accept(
    Manager { repo, .. }: Manager,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
) -> Result<Json<wire::ResultReply>, Problem> {
    gate.at(repo, |reply| Local::Accept { number, reply }).await??;
    Ok(Json(convert::receipt(Receipt::Applied)))
}

async fn withdraw(
    Manager { repo, .. }: Manager,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
) -> Result<Json<wire::ResultReply>, Problem> {
    gate.at(repo, |reply| Local::Withdraw { number, reply }).await??;
    Ok(Json(convert::receipt(Receipt::Applied)))
}

async fn skills(
    Manager { repo, .. }: Manager,
    State(gate): State<Gate>,
) -> Result<Json<Vec<String>>, Problem> {
    Ok(Json(gate.at(repo, |reply| Local::Skills { reply }).await??))
}

async fn skill(
    Manager { repo, .. }: Manager,
    State(gate): State<Gate>,
    Path(name): Path<String>,
) -> Result<Json<wire::SkillText>, Problem> {
    let id = StepId::parse(&name)?;
    let text = gate.at(repo, |reply| Local::Skill { name: id, reply }).await??;
    Ok(Json(wire::SkillText { name, text: text.ok_or(Problem::NoSkill)? }))
}

#[derive(Deserialize)]
struct Where {
    repo: Option<String>,
}

async fn prepared(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Query(Where { repo }): Query<Where>,
    body: Body<wire::ProjectState>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let project = convert::prepared(body?.0);
    let repo = repo.map(|repo| RepoId::parse(&repo)).transpose()?;
    let receipt =
        gate.ask(|reply| Request::Arrange(Arrange::Prepared { machine, repo, project, reply })).await??;
    Ok(Json(convert::receipt(receipt)))
}

#[derive(Deserialize)]
struct Service {
    service: Option<String>,
}

impl Gate {
    async fn code_for(&self, key: &str, name: &str) -> Result<(&CodeSource, RepoId, MachineId), Problem> {
        let mine = |known: &String| bool::from(self.passes.git_key(known).as_bytes().ct_eq(key.as_bytes()));
        let holder = self.access.keys().all().into_iter().find(|(_, known)| mine(known));
        let (code, (machine, _)) = self.code.as_ref().zip(holder).ok_or(Problem::Unauthorized)?;
        let checkouts = self.ask(|reply| Request::Checkouts { machine: machine.clone(), reply }).await?;
        let wanted = name.strip_suffix(".git").unwrap_or(name);
        let checkout = checkouts.into_iter().find(|checkout| checkout.name == wanted);
        Ok((code, checkout.ok_or(Problem::Unauthorized)?.repo, machine))
    }
}

async fn branches(
    State(gate): State<Gate>,
    Path((key, name)): Path<(String, String)>,
    Query(Service { service }): Query<Service>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    let (code, repo, _) = gate.code_for(&key, &name).await?;
    if service.as_deref() != Some(READ) {
        return Err(Problem::ReadOnly);
    }
    Ok((code.fetch)(repo, CodeCall::new(&headers, None)).await?)
}

async fn objects(
    State(gate): State<Gate>,
    Path((key, name)): Path<(String, String)>,
    headers: HeaderMap,
    wanted: Bytes,
) -> Result<Response, Problem> {
    let (code, repo, _) = gate.code_for(&key, &name).await?;
    Ok((code.fetch)(repo, CodeCall::new(&headers, Some(wanted))).await?)
}

async fn lend(
    State(gate): State<Gate>,
    Path((key, name)): Path<(String, String)>,
    wanted: Whole,
) -> Result<Response, Problem> {
    let (code, repo, _) = gate.code_for(&key, &name).await?;
    Ok(bigs((code.lend)(repo, None, wanted).await?))
}

async fn borrow(
    State(gate): State<Gate>,
    Path((key, name, run, session)): Path<(String, String, String, String)>,
    wanted: Whole,
) -> Result<Response, Problem> {
    let (code, repo, machine) = gate.code_for(&key, &name).await?;
    let (run, session) = (RunId::parse(&run)?, SessionId::parse(&session)?);
    let errand = gate.ask(|reply| Request::MayPush { run, machine, session, reply }).await??;
    if errand.repo != repo {
        return Err(Problem::Unauthorized);
    }
    Ok(bigs((code.lend)(repo, Some(errand), wanted).await?))
}

fn bigs(lent: String) -> Response {
    ([(CONTENT_TYPE, "application/vnd.git-lfs+json")], lent).into_response()
}

#[cfg(test)]
mod tests {
    use super::{Access, Request, Surroundings, router};
    use axum::{
        body::Body,
        http::{Request as HttpRequest, StatusCode},
    };
    use std::{sync::Arc, time::Duration};
    use tokio::{
        sync::{mpsc, oneshot},
        time::timeout,
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn full_inbox_refuses_work_before_admission() {
        let key = "m".repeat(40);
        let access = Access::parse(&"a".repeat(40), &format!("worker={key}")).expect("配置");
        let (requests, mut incoming) = mpsc::channel(1);
        let (reply, _answer) = oneshot::channel();
        requests.try_send(Request::Directory { reply }).expect("填满队列");
        let surroundings = Surroundings {
            now_ms: Arc::new(|| 0),
            random: Arc::new(String::new),
            web: None,
            files: None,
            code: None,
            round: 1,
            faces: None,
        };
        let service = router(access, requests, surroundings);
        let request = HttpRequest::get("/v1/work")
            .header("Authorization", format!("Bearer {key}"))
            .body(Body::empty())
            .expect("收活");
        let response = timeout(Duration::from_secs(2), service.oneshot(request))
            .await
            .expect("不能无限排队")
            .expect("响应");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers().get("retry-after").expect("提示重试"), "1");
        assert!(matches!(incoming.try_recv(), Ok(Request::Directory { .. })));
        assert!(incoming.try_recv().is_err());
    }
}
