use a3_core::Receipt;
use a3_protocol as wire;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::{get, post, put},
};

use crate::{
    Chore, Request, convert,
    reply::Problem,
    routes::{Admin, Body, Gate, Owner},
};

pub(crate) const RESET: &str = "重置";

type Done = Result<Json<wire::ResultReply>, Problem>;

pub(crate) fn routes() -> Router<Gate> {
    Router::new()
        .route("/v1/install", get(step))
        .route("/v1/house", get(look))
        .route("/v1/house/files", put(files))
        .route("/v1/house/lfs", put(trust))
        .route("/v1/house/digits", post(bind).put(confirm))
        .route("/v1/house/reset", post(reset))
        .route("/v1/admin/reset", post(reset_here))
        .route("/v1/admin/unbind", post(unbind))
        .route("/v1/admin/rounds", get(rounds))
        .route("/v1/admin/rounds/{round}", post(back))
}

pub(crate) fn done() -> Json<wire::ResultReply> {
    Json(convert::receipt(Receipt::Applied))
}

async fn step(State(gate): State<Gate>, headers: HeaderMap) -> Result<Json<wire::InstallView>, Problem> {
    let step = if gate.owner(&headers).await? {
        gate.ask(|reply| Request::Chore(Chore::Step { reply })).await?
    } else {
        wire::InstallStep::Done
    };
    Ok(Json(wire::InstallView { step, earlier: None, app: None, person: None }))
}

async fn look(_: Owner, State(gate): State<Gate>) -> Result<Json<wire::HouseView>, Problem> {
    Ok(Json(gate.ask(|reply| Request::Chore(Chore::Look { reply })).await??))
}

async fn files(_: Owner, State(gate): State<Gate>, body: Body<wire::FilesChoice>) -> Done {
    let Json(choice) = body?;
    gate.ask(|reply| Request::Chore(Chore::Files { choice, reply })).await??;
    Ok(done())
}

async fn trust(_: Owner, State(gate): State<Gate>, body: Body<wire::LfsHosts>) -> Done {
    let Json(wire::LfsHosts { hosts }) = body?;
    gate.ask(|reply| Request::Chore(Chore::Trust { hosts, reply })).await??;
    Ok(done())
}

async fn bind(
    Owner(person): Owner,
    State(gate): State<Gate>,
    body: Body<wire::Bind>,
) -> Result<Json<wire::Binding>, Problem> {
    let Json(wire::Bind { code }) = body?;
    Ok(Json(gate.ask(|reply| Request::Chore(Chore::Bind { person, code, reply })).await??))
}

async fn confirm(_: Owner, State(gate): State<Gate>, body: Body<wire::Digits>) -> Done {
    let Json(wire::Digits { code }) = body?;
    gate.ask(|reply| Request::Chore(Chore::Confirm { code, reply })).await??;
    Ok(done())
}

async fn reset(
    _: Owner,
    State(gate): State<Gate>,
    body: Body<wire::Reset>,
) -> Result<Json<wire::InstallCode>, Problem> {
    let Json(wire::Reset { word, code }) = body?;
    if word.trim() != RESET {
        return Err(Problem::Unsure(RESET));
    }
    let code = gate.ask(|reply| Request::Chore(Chore::Reset { code: Some(code), reply })).await??;
    Ok(Json(wire::InstallCode { code }))
}

async fn reset_here(_: Admin, State(gate): State<Gate>) -> Result<Json<wire::InstallCode>, Problem> {
    let code = gate.ask(|reply| Request::Chore(Chore::Reset { code: None, reply })).await??;
    Ok(Json(wire::InstallCode { code }))
}

async fn unbind(_: Admin, State(gate): State<Gate>) -> Done {
    gate.ask(|reply| Request::Chore(Chore::Unbind { reply })).await??;
    Ok(done())
}

async fn rounds(_: Admin, State(gate): State<Gate>) -> Result<Json<Vec<wire::RoundView>>, Problem> {
    Ok(Json(gate.ask(|reply| Request::Chore(Chore::Rounds { reply })).await??))
}

async fn back(_: Admin, State(gate): State<Gate>, Path(round): Path<u64>) -> Done {
    gate.ask(|reply| Request::Chore(Chore::Return { round, reply })).await??;
    Ok(done())
}
