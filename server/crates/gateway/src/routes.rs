use std::{convert::Infallible, future::ready, sync::Arc, time::Duration};

use a3_core::{
    ANSWER_LIMIT, CommandKey, Entry, MachineId, OrderId, OrderKey, Person, PipelineId, RunId, SessionId, Spec,
};
use a3_protocol as wire;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State, rejection::JsonRejection},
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
    routing::{get, post},
};
use futures_util::{Stream, StreamExt, stream};
use serde::Deserialize;
use tokio::sync::oneshot;
use tokio_stream::wrappers::{BroadcastStream, ReceiverStream};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

use crate::{
    Access, Call, Following, Listening, Request, Requests, Standing, Surroundings, convert,
    login::{Passes, forget},
    reply::Problem,
};

const BODY_LIMIT: usize = 2 * 1024 * 1024;
const HEARTBEAT: Duration = Duration::from_secs(15);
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
}

struct Admin;

struct Machine(MachineId);

struct Member {
    person: Person,
    admin: bool,
}

type Body<T> = Result<Json<T>, JsonRejection>;

pub fn router(access: Access, requests: Requests, surroundings: Surroundings) -> Router {
    let Surroundings { now_ms, random, web, files } = surroundings;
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
        .route("/v1/runs/{run}/session", post(attach))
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
        .route("/v1/machines", get(machines))
        .route("/v1/admin/say", post(say))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(Gate { access: Arc::new(access), requests, passes, now_ms, random });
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

async fn listen(
    Machine(machine): Machine,
    State(gate): State<Gate>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, Problem> {
    let name = machine.to_string();
    let Listening { backlog, coming } = gate.ask(|reply| Request::Listen { machine, reply }).await??;
    let hello = wire::Hello {
        protocol: wire::PROTOCOL,
        machine: name,
        answer_limit_bytes: ANSWER_LIMIT,
        open: backlog.iter().map(|work| work.run.to_string()).collect(),
    };
    let hello = Event::default().event(wire::event::HELLO).json_data(hello);
    let calls = stream::iter(backlog.into_iter().map(Call::Do)).chain(ReceiverStream::new(coming));
    let calls = calls.map(|call| match call {
        Call::Do(work) => {
            let work = convert::work(work);
            Event::default().event(wire::event::WORK).id(work.run.clone()).json_data(work)
        }
        Call::Drop(run) => {
            let dropped = wire::Dropped { run: run.to_string() };
            Event::default().event(wire::event::DROPPED).json_data(dropped)
        }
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
    let reset = backlog.is_none().then(|| Event::default().event(wire::event::RESET).data("{}"));
    let visitor = (!gate.access.is_admin(&headers)).then_some(person);
    let coming = BroadcastStream::new(coming)
        .take_while(move |entry| {
            let (complete, gate, visitor) = (entry.is_ok(), gate.clone(), visitor.clone());
            async move { complete && gate.still_lets_in(visitor.as_ref()).await }
        })
        .filter_map(|entry| ready(entry.ok()));
    let news = stream::iter(backlog.unwrap_or_default()).chain(coming).map(|entry: Entry| {
        let seq = entry.seq.to_string();
        let event = Event::default().event(wire::event::NEWS).id(seq);
        event.json_data(convert::event(entry)).expect("这些类型都能写成 JSON")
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
