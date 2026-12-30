use std::{convert::Infallible, future::ready, sync::Arc, time::Duration};

use a3_core::{
    ANSWER_LIMIT, CommandKey, Edit, MachineId, OrderId, OrderKey, Person, PipelineId, Receipt, RunId,
    SessionId, Spec, StepId,
};
use a3_protocol as wire;
use axum::{
    Json, Router,
    body::Body as Bytes,
    extract::{DefaultBodyLimit, FromRequestParts, Multipart, Path, Query, State, rejection::JsonRejection},
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode,
        header::{
            CACHE_CONTROL, CONTENT_SECURITY_POLICY, LOCATION, REFERRER_POLICY, SET_COOKIE,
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
use tokio::{sync::oneshot, time::timeout};
use tokio_stream::wrappers::{BroadcastStream, ReceiverStream};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

use crate::{
    Access, Arrange, Call, Following, Listening, Request, Requests, Standing, Surroundings, Told, Trouble,
    code::{CodeCall, CodeSource, READ},
    convert,
    knocks::{Knock, Knocks, Unheard},
    login::{Passes, forget},
    reply::Problem,
};

const BODY_LIMIT: usize = 2 * 1024 * 1024;
const CODE_LIMIT: usize = 52 * 1024 * 1024;
const HEARTBEAT: Duration = Duration::from_secs(15);
const LOOK_LIMIT: Duration = Duration::from_secs(25);
const VERSION_LIMIT: usize = 32;
const HOST: &str = "cli";
const POLICY: &str = "style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; default-src 'self'";
const LAST_SEEN: HeaderName = HeaderName::from_static("last-event-id");

#[derive(Clone)]
struct Gate {
    access: Arc<Access>,
    requests: Requests,
    passes: Passes,
    now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    random: Arc<dyn Fn() -> String + Send + Sync>,
    code: Option<CodeSource>,
    knocks: Knocks,
}

struct Admin;

struct Machine(MachineId);

struct Member {
    person: Person,
    admin: bool,
}

struct Owner(Person);

type Body<T> = Result<Json<T>, JsonRejection>;

pub fn router(access: Access, requests: Requests, surroundings: Surroundings) -> Router {
    let Surroundings { now_ms, random, web, files, code } = surroundings;
    let passes = Passes::new(access.admin());
    let api = Router::new()
        .route("/healthz", get(async || "ok"))
        .route("/login", get(way_in))
        .route("/login/callback", get(come_in))
        .route("/logout", post(go_out))
        .route("/v1/me", get(me))
        .route("/v1/shop", get(shop))
        .route("/v1/events", get(events))
        .route("/v1/work", get(listen))
        .route("/v1/knock", post(knock))
        .route("/v1/knocks", get(knocks))
        .route("/v1/knocks/{number}", post(admit).delete(turn_away))
        .route("/v1/runs/{run}/session", post(attach))
        .route("/v1/runs/{run}/prompt", post(prompted))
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
        .route("/v1/looks/{look}", post(looked))
        .route("/v1/project", post(prepared))
        .route("/git/{key}/{repo}/info/refs", get(branches))
        .route("/git/{key}/{repo}/git-upload-pack", post(objects))
        .route("/v1/workshop", get(workshop))
        .route("/v1/workshop/models", put(choose))
        .route("/v1/workshop/pipelines", post(save))
        .route("/v1/workshop/pipelines/{pipeline}", delete(remove))
        .route("/v1/workshop/proposals/{number}", post(accept).delete(withdraw))
        .route("/v1/workshop/skills", get(skills))
        .route("/v1/workshop/skills/{name}", get(skill))
        .route("/v1/admin/say", post(say))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(Gate {
            access: Arc::new(access),
            requests,
            passes,
            now_ms,
            random,
            code,
            knocks: Knocks::default(),
        });
    let site = match web {
        None => api,
        Some(web) => {
            let index = ServeFile::new(web.join("index.html"));
            api.fallback_service(ServeDir::new(web).fallback(index))
        }
    };
    let fixed = |name, value| SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value));
    let policy = policy(files.as_deref());
    let fresh = HeaderValue::from_static("no-cache");
    site.layer(SetResponseHeaderLayer::overriding(CONTENT_SECURITY_POLICY, policy))
        .layer(SetResponseHeaderLayer::if_not_present(CACHE_CONTROL, fresh))
        .layer(fixed(X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(fixed(REFERRER_POLICY, "no-referrer"))
}

fn policy(files: Option<&str>) -> HeaderValue {
    let files = files.unwrap_or_default();
    let text = format!("{POLICY}; img-src 'self' {files}; media-src 'self' {files}");
    HeaderValue::from_str(&text).expect("存储的地址检查过，只有字母数字和点")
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

impl FromRequestParts<Gate> for Member {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, gate: &Gate) -> Result<Self, Problem> {
        if gate.access.is_admin(&parts.headers) {
            return Ok(Self {
                person: Person::parse(HOST).expect("写在代码里的名字合规"), admin: true
            });
        }
        let now_ms = (gate.now_ms)();
        let known =
            gate.passes.person(&parts.headers, now_ms).filter(|_| !Access::has_bearer(&parts.headers));
        let person = known.ok_or(Problem::Unauthorized)?;
        match gate.standing(&person, now_ms).await? {
            Standing::Outsider => Err(Problem::NotAllowed),
            Standing::Writer => Ok(Self { person, admin: false }),
            Standing::Admin => Ok(Self { person, admin: true }),
        }
    }
}

impl FromRequestParts<Gate> for Owner {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, gate: &Gate) -> Result<Self, Problem> {
        let Member { person, admin } = Member::from_request_parts(parts, gate).await?;
        if admin { Ok(Self(person)) } else { Err(Problem::AdminOnly) }
    }
}

impl Gate {
    async fn standing(&self, person: &Person, now_ms: u64) -> Result<Standing, Problem> {
        match self.passes.role(person, now_ms) {
            Some(role) => Ok(role),
            None => self.learn(person, now_ms).await,
        }
    }

    async fn still_lets_in(&self, visitor: Option<&Person>) -> bool {
        let Some(person) = visitor else { return true };
        let standing = self.standing(person, (self.now_ms)()).await;
        standing.is_ok_and(|standing| standing != Standing::Outsider)
    }

    async fn learn(&self, person: &Person, now_ms: u64) -> Result<Standing, Problem> {
        let role = self.ask(|reply| Request::Standing { person: person.clone(), reply }).await??;
        self.passes.learn(person, role, now_ms);
        Ok(role)
    }

    async fn ask<T>(&self, request: impl FnOnce(oneshot::Sender<T>) -> Request) -> Result<T, Problem> {
        let (reply, answer) = oneshot::channel();
        self.requests.send(request(reply)).await.map_err(|_| Problem::Stopping)?;
        answer.await.map_err(|_| Problem::Stopping)
    }
}

#[derive(Deserialize)]
struct Caller {
    version: Option<String>,
}

async fn listen(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    Query(Caller { version }): Query<Caller>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, Problem> {
    let name = machine.to_string();
    let plain = |text: &String| {
        text.len() <= VERSION_LIMIT && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'.')
    };
    let version = version.filter(plain);
    let key = gate.access.keys().key(&machine).map(|key| gate.passes.git_key(&key));
    let code = gate.code.as_ref().zip(key);
    let repo = code.map(|(code, key)| wire::RepoLink { name: code.name.clone(), path: code.path(&key) });
    let Listening { backlog, coming } =
        gate.ask(|reply| Request::Listen { machine, version, reply }).await??;
    let hello = wire::Hello {
        protocol: wire::PROTOCOL,
        machine: name,
        answer_limit_bytes: ANSWER_LIMIT,
        open: backlog.iter().map(|work| work.run.to_string()).collect(),
        repo,
    };
    let hello = Event::default().event(wire::event::HELLO).json_data(hello);
    let calls = stream::iter(backlog.into_iter().map(|work| Call::Do(Box::new(work))))
        .chain(ReceiverStream::new(coming));
    let calls = calls.map(|call| match call {
        Call::Do(work) => {
            let work = convert::work(*work);
            Event::default().event(wire::event::WORK).id(work.run.clone()).json_data(work)
        }
        Call::Drop(run) => {
            let dropped = wire::Dropped { run: run.to_string() };
            Event::default().event(wire::event::DROPPED).json_data(dropped)
        }
        Call::Look(look) => Event::default().event(wire::event::LOOK).json_data(wire::Look { look }),
    });
    let events = stream::iter([hello]).chain(calls).map(|event| Ok(event.expect("这些类型都能写成 JSON")));
    Ok(Sse::new(events).keep_alive(KeepAlive::new().interval(HEARTBEAT)))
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
    _: Member,
    State(gate): State<Gate>,
    Path((run, number)): Path<(String, u32)>,
) -> Result<Json<wire::FileLink>, Problem> {
    let run = RunId::parse(&run)?;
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
struct Callback {
    code: Option<String>,
    state: Option<String>,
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
    if gate.learn(&person, now_ms).await? == Standing::Outsider {
        return Ok(send_to("/?login=denied", None));
    }
    Ok(send_to("/", Some(gate.passes.issue(&person, now_ms))))
}

async fn go_out() -> Response {
    ([(SET_COOKIE, forget())], StatusCode::NO_CONTENT).into_response()
}

fn send_to(place: &str, cookie: Option<HeaderValue>) -> Response {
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

async fn me(member: Member) -> Json<wire::Me> {
    Json(wire::Me { login: member.person.to_string(), admin: member.admin })
}

async fn shop(_: Member, State(gate): State<Gate>) -> Result<Json<wire::Shop>, Problem> {
    Ok(Json(convert::shop(gate.ask(|reply| Request::Shop { reply }).await?)))
}

async fn events(
    Member { person, .. }: Member,
    State(gate): State<Gate>,
    headers: HeaderMap,
    Query(After { after }): Query<After>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, Problem> {
    let seen = headers.get(LAST_SEEN).and_then(|seen| seen.to_str().ok()).and_then(|seen| seen.parse().ok());
    let after = seen.or(after);
    let Following { backlog, coming } = gate.ask(|reply| Request::Follow { after, reply }).await?;
    let again = || Event::default().event(wire::event::RESET).data("{}");
    let reset = backlog.is_none().then(again);
    let visitor = (!gate.access.is_admin(&headers)).then_some(person);
    let coming = BroadcastStream::new(coming)
        .take_while(move |entry| {
            let (complete, gate, visitor) = (entry.is_ok(), gate.clone(), visitor.clone());
            async move { complete && gate.still_lets_in(visitor.as_ref()).await }
        })
        .filter_map(|entry| ready(entry.ok()));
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
    let order = {
        let (run, machine) = (run.clone(), machine.clone());
        gate.ask(|reply| Request::MayPush { run, machine, session, reply }).await??
    };
    let pushed = (code.take)(order, bundle).await?;
    let told = pushed.clone();
    gate.ask(|reply| Request::Pushed { run, machine, code: told, reply }).await??;
    Ok(Json(convert::pushed(pushed, &code.page)))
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
    _: Member,
    State(gate): State<Gate>,
    Path((run, number)): Path<(String, u32)>,
) -> Result<Response, Problem> {
    let run = RunId::parse(&run)?;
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
    let (key, pipeline) = (OrderKey::parse(&placed.key)?, PipelineId::parse(&placed.pipeline)?);
    let (spec, by) = (Spec::parse(convert::draft(placed))?, member.person);
    let order = gate.ask(|reply| Request::Place { key, spec, by, pipeline, reply }).await??;
    Ok(Json(convert::order(order)))
}

async fn orders(_: Member, State(gate): State<Gate>) -> Result<Json<Vec<wire::OrderView>>, Problem> {
    let orders = gate.ask(|reply| Request::Orders { reply }).await?;
    Ok(Json(orders.into_iter().map(convert::order).collect()))
}

async fn order(
    _: Member,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
) -> Result<Json<wire::OrderView>, Problem> {
    let id = OrderId(number);
    let order = gate.ask(|reply| Request::Order { order: id, reply }).await?;
    Ok(Json(convert::order(order.ok_or(a3_core::Refusal::UnknownOrder(id))?)))
}

async fn entries(
    _: Member,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
) -> Result<Json<Vec<wire::EventView>>, Problem> {
    let entries = gate.ask(|reply| Request::Entries { order: OrderId(number), reply }).await??;
    Ok(Json(entries.into_iter().map(convert::event).collect()))
}

async fn command(
    member: Member,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
    body: Body<wire::CommandOrder>,
) -> Result<Json<wire::OrderView>, Problem> {
    let Json(wire::CommandOrder { key, command }) = body?;
    let (order, key, by) = (OrderId(number), CommandKey::parse(&key)?, member.person);
    let command = convert::command(command)?;
    let order = gate.ask(|reply| Request::Command { order, key, by, command, reply }).await??;
    Ok(Json(convert::order(order)))
}

async fn machines(_: Member, State(gate): State<Gate>) -> Result<Json<Vec<wire::MachineView>>, Problem> {
    let machines = gate.ask(|reply| Request::Machines { reply }).await?;
    Ok(Json(machines.into_iter().map(convert::machine).collect()))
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

async fn knock(State(gate): State<Gate>, headers: HeaderMap) -> Result<Json<wire::Knocked>, Problem> {
    let key = gate.access.stranger(&headers).ok_or(Problem::Unauthorized)?;
    let number = gate.knocks.hear(&key, (gate.now_ms)()).map_err(|unheard| match unheard {
        Unheard::TurnedAway => Problem::Unauthorized,
        Unheard::Crowded => Problem::Crowded,
    })?;
    Ok(Json(wire::Knocked { number }))
}

async fn knocks(_: Owner, State(gate): State<Gate>) -> Json<Vec<wire::KnockView>> {
    let waiting = gate.knocks.waiting((gate.now_ms)()).into_iter();
    Json(waiting.map(|Knock { number, since_ms }| wire::KnockView { number, since_ms }).collect())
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
    State(gate): State<Gate>,
    Path(machine): Path<String>,
    body: Body<wire::Tuning>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let machine = MachineId::parse(&machine)?;
    let tuning = convert::tuning(body?.0)?;
    let receipt = gate.ask(|reply| Request::Arrange(Arrange::Tune { machine, tuning, reply })).await??;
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

async fn workshop(_: Member, State(gate): State<Gate>) -> Result<Json<wire::Workshop>, Problem> {
    Ok(Json(convert::bench(gate.ask(|reply| Request::Bench { reply }).await?)))
}

async fn choose(
    _: Owner,
    State(gate): State<Gate>,
    body: Body<wire::Chosen>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let Json(wire::Chosen { pipeline, step, model }) = body?;
    let step = (PipelineId::parse(&pipeline)?, StepId::parse(&step)?);
    let model = model.map(convert::picked);
    let receipt = gate.ask(|reply| Request::Arrange(Arrange::Choose { step, model, reply })).await??;
    Ok(Json(convert::receipt(receipt)))
}

async fn save(
    Owner(by): Owner,
    State(gate): State<Gate>,
    body: Body<wire::SavePipeline>,
) -> Result<Json<wire::Proposal>, Problem> {
    let Json(wire::SavePipeline { commit: seen, pipeline, skills }) = body?;
    let skills = skills.into_iter().map(convert::skill).collect();
    let edit = Edit::Save { pipeline: convert::drawn(pipeline)?, skills };
    let proposal = gate.ask(|reply| Request::Edit { edit, seen, by, reply }).await??;
    Ok(Json(convert::proposal(proposal)))
}

async fn remove(
    Owner(by): Owner,
    State(gate): State<Gate>,
    Path(pipeline): Path<String>,
) -> Result<Json<wire::Proposal>, Problem> {
    let edit = Edit::Remove { pipeline: PipelineId::parse(&pipeline)? };
    let proposal = gate.ask(|reply| Request::Edit { edit, seen: None, by, reply }).await??;
    Ok(Json(convert::proposal(proposal)))
}

async fn accept(
    _: Owner,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
) -> Result<Json<wire::ResultReply>, Problem> {
    gate.ask(|reply| Request::Accept { number, reply }).await??;
    Ok(Json(convert::receipt(Receipt::Applied)))
}

async fn withdraw(
    _: Owner,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
) -> Result<Json<wire::ResultReply>, Problem> {
    gate.ask(|reply| Request::Withdraw { number, reply }).await??;
    Ok(Json(convert::receipt(Receipt::Applied)))
}

async fn skills(_: Owner, State(gate): State<Gate>) -> Result<Json<Vec<String>>, Problem> {
    Ok(Json(gate.ask(|reply| Request::Skills { reply }).await??))
}

async fn skill(
    _: Owner,
    State(gate): State<Gate>,
    Path(name): Path<String>,
) -> Result<Json<wire::SkillText>, Problem> {
    let id = StepId::parse(&name)?;
    let text = gate.ask(|reply| Request::Skill { name: id, reply }).await??;
    Ok(Json(wire::SkillText { name, text: text.ok_or(Problem::NoSkill)? }))
}

async fn prepared(
    Machine(machine): Machine,
    State(gate): State<Gate>,
    body: Body<wire::ProjectState>,
) -> Result<Json<wire::ResultReply>, Problem> {
    let project = convert::prepared(body?.0);
    let receipt = gate.ask(|reply| Request::Arrange(Arrange::Prepared { machine, project, reply })).await??;
    Ok(Json(convert::receipt(receipt)))
}

#[derive(Deserialize)]
struct Service {
    service: Option<String>,
}

impl Gate {
    fn code_for(&self, key: &str) -> Result<&CodeSource, Problem> {
        let mine = |known: &String| bool::from(self.passes.git_key(known).as_bytes().ct_eq(key.as_bytes()));
        let known = self.access.keys().all().iter().any(mine);
        self.code.as_ref().filter(|_| known).ok_or(Problem::Unauthorized)
    }
}

async fn branches(
    State(gate): State<Gate>,
    Path((key, _)): Path<(String, String)>,
    Query(Service { service }): Query<Service>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    let code = gate.code_for(&key)?;
    if service.as_deref() != Some(READ) {
        return Err(Problem::ReadOnly);
    }
    Ok((code.fetch)(CodeCall::new(&headers, None)).await?)
}

async fn objects(
    State(gate): State<Gate>,
    Path((key, _)): Path<(String, String)>,
    headers: HeaderMap,
    wanted: Bytes,
) -> Result<Response, Problem> {
    let code = gate.code_for(&key)?;
    Ok((code.fetch)(CodeCall::new(&headers, Some(wanted))).await?)
}
