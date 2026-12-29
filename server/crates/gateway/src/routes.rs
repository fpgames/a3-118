use std::{convert::Infallible, future::ready, sync::Arc, time::Duration};

use a3_core::{ANSWER_LIMIT, MachineId, OrderId, OrderKey, RunId, Spec};
use a3_protocol as wire;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Path, State, rejection::JsonRejection},
    http::request::Parts,
    response::{
        Sse,
        sse::{Event, KeepAlive},
    },
    routing::{get, post},
};
use futures_util::{Stream, StreamExt, stream};
use tokio::sync::oneshot;
use tokio_stream::wrappers::ReceiverStream;

use crate::{Access, Listening, Request, Requests, convert, reply::Problem};

const BODY_LIMIT: usize = 2 * 1024 * 1024;
const HEARTBEAT: Duration = Duration::from_secs(15);

#[derive(Clone)]
struct Gate {
    access: Arc<Access>,
    requests: Requests,
}

struct Admin;

struct Machine(MachineId);

type Body<T> = Result<Json<T>, JsonRejection>;

pub fn router(access: Access, requests: Requests) -> Router {
    Router::new()
        .route("/healthz", get(async || "ok"))
        .route("/v1/work", get(listen))
        .route("/v1/runs/{run}/result", post(finish))
        .route("/v1/runs/{run}/files", post(offer))
        .route("/v1/runs/{run}/files/stored", post(check))
        .route("/v1/runs/{run}/files/{number}", get(link))
        .route("/v1/runs/{run}", get(show))
        .route("/v1/orders", get(orders).post(place))
        .route("/v1/orders/{order}", get(order))
        .route("/v1/machines", get(machines))
        .route("/v1/admin/say", post(say))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(Gate { access: Arc::new(access), requests })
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

impl Gate {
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
    let hello = wire::Hello {
        protocol: wire::PROTOCOL,
        machine: machine.to_string(),
        answer_limit_bytes: ANSWER_LIMIT,
    };
    let Listening { backlog, coming } = gate.ask(|reply| Request::Listen { machine, reply }).await??;
    let hello = Event::default().event(wire::event::HELLO).json_data(hello);
    let work = stream::iter(backlog).chain(ReceiverStream::new(coming)).map(|work| {
        let work = convert::work(work);
        Event::default().event(wire::event::WORK).id(work.run.clone()).json_data(work)
    });
    let events = stream::iter([hello]).chain(work).map(|event| Ok(event.expect("这些类型都能写成 JSON")));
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
    _: Admin,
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

async fn place(
    _: Admin,
    State(gate): State<Gate>,
    body: Body<wire::PlaceOrder>,
) -> Result<Json<wire::OrderView>, Problem> {
    let Json(placed) = body?;
    let key = OrderKey::parse(&placed.key)?;
    let spec = Spec::parse(convert::draft(placed))?;
    let order = gate.ask(|reply| Request::Place { key, spec, reply }).await??;
    Ok(Json(convert::order(order)))
}

async fn orders(_: Admin, State(gate): State<Gate>) -> Result<Json<Vec<wire::OrderView>>, Problem> {
    let orders = gate.ask(|reply| Request::Orders { reply }).await?;
    Ok(Json(orders.into_iter().map(convert::order).collect()))
}

async fn order(
    _: Admin,
    State(gate): State<Gate>,
    Path(number): Path<u64>,
) -> Result<Json<wire::OrderView>, Problem> {
    let id = OrderId(number);
    let order = gate.ask(|reply| Request::Order { order: id, reply }).await?;
    Ok(Json(convert::order(order.ok_or(a3_core::Refusal::UnknownOrder(id))?)))
}

async fn machines(_: Admin, State(gate): State<Gate>) -> Result<Json<Vec<wire::MachineView>>, Problem> {
    let machines = gate.ask(|reply| Request::Machines { reply }).await?;
    Ok(Json(machines.into_iter().map(convert::machine).collect()))
}
