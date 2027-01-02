use std::{path::PathBuf, sync::Arc};

use a3_protocol as wire;
use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, Query, State},
    http::{HeaderMap, StatusCode, header::SET_COOKIE, request::Parts},
    response::{IntoResponse, Response},
    routing::{any, get, post, put},
};
use serde::Deserialize;
use tokio::sync::oneshot;

use crate::{
    Access, Chore, Fitting, Fittings, Hitch, Trouble,
    house::done,
    login::Passes,
    reply::Problem,
    routes::{Body, Callback, behind, dressed, policy, send_to},
};

pub struct Foyer {
    pub access: Access,
    pub round: u64,
    pub github: String,
    pub web: Option<PathBuf>,
    pub now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    pub random: Arc<dyn Fn() -> String + Send + Sync>,
}

#[derive(Clone)]
struct Porch {
    access: Arc<Access>,
    passes: Passes,
    fittings: Fittings,
    now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    random: Arc<dyn Fn() -> String + Send + Sync>,
}

struct Installer;

struct Host;

type Done = Result<Json<wire::ResultReply>, Problem>;

pub fn install_router(foyer: Foyer, fittings: Fittings) -> Router {
    let Foyer { access, round, github, web, now_ms, random } = foyer;
    let passes = Passes::new(access.admin(), round);
    let closed = async || Problem::NotInstalled;
    let api = Router::new()
        .route("/healthz", get(async || "ok"))
        .route("/login", get(way_in))
        .route("/login/callback", get(come_in))
        .route("/install/app", get(made))
        .route("/v1/install", get(look))
        .route("/v1/install/code", post(enter))
        .route("/v1/install/reuse", post(reuse))
        .route("/v1/install/existing", post(adopt))
        .route("/v1/install/app", post(draft))
        .route("/v1/install/owner", post(crown))
        .route("/v1/admin/reset", post(reset))
        .route("/v1/admin/rounds", get(rounds))
        .route("/v1/admin/rounds/{round}", post(back))
        .route("/v1/admin/plugin-update", put(async |_: Host| Json(true)))
        .route("/v1/machines", get(async |_: Host| Json(Vec::<wire::MachineView>::new())))
        .route("/v1/{*rest}", any(closed))
        .route("/git/{*rest}", any(closed))
        .with_state(Porch { access: Arc::new(access), passes, fittings, now_ms, random });
    dressed(behind(api, web), &policy(None, Some(&github)))
}

impl FromRequestParts<Porch> for Installer {
    type Rejection = Problem;

    fn from_request_parts(parts: &mut Parts, porch: &Porch) -> impl Future<Output = Result<Self, Problem>> {
        let entered = porch.passes.may_install(&parts.headers, (porch.now_ms)());
        std::future::ready(entered.then_some(Self).ok_or(Trouble::from(Hitch::NotEntered).into()))
    }
}

impl FromRequestParts<Porch> for Host {
    type Rejection = Problem;

    fn from_request_parts(parts: &mut Parts, porch: &Porch) -> impl Future<Output = Result<Self, Problem>> {
        let host = porch.access.is_admin(&parts.headers);
        std::future::ready(host.then_some(Self).ok_or(Problem::Unauthorized))
    }
}

impl Porch {
    async fn ask<T>(&self, fitting: impl FnOnce(oneshot::Sender<T>) -> Fitting) -> Result<T, Problem> {
        let (reply, answer) = oneshot::channel();
        self.fittings.send(fitting(reply)).await.map_err(|_| Problem::Stopping)?;
        answer.await.map_err(|_| Problem::Stopping)
    }

    fn expected(&self, headers: &HeaderMap, Callback { code, state }: Callback) -> Option<String> {
        let now_ms = (self.now_ms)();
        let right = state.is_some_and(|state| self.passes.expects(headers, &state, now_ms));
        code.filter(|_| right && self.passes.may_install(headers, now_ms))
    }
}

async fn look(State(porch): State<Porch>, headers: HeaderMap) -> Result<Json<wire::InstallView>, Problem> {
    let now_ms = (porch.now_ms)();
    let entered = porch.passes.may_install(&headers, now_ms);
    let person = porch.passes.person(&headers, now_ms);
    Ok(Json(porch.ask(|reply| Fitting::Look { entered, person, reply }).await?))
}

async fn enter(State(porch): State<Porch>, body: Body<wire::InstallCode>) -> Result<Response, Problem> {
    let Json(wire::InstallCode { code }) = body?;
    porch.ask(|reply| Fitting::Enter { code, reply }).await??;
    Ok(([(SET_COOKIE, porch.passes.let_install((porch.now_ms)()))], done()).into_response())
}

async fn reuse(_: Installer, State(porch): State<Porch>) -> Done {
    porch.ask(|reply| Fitting::Reuse { reply }).await??;
    Ok(done())
}

async fn adopt(_: Installer, State(porch): State<Porch>, body: Body<wire::ExistingApp>) -> Done {
    let Json(app) = body?;
    porch.ask(|reply| Fitting::Adopt { app, reply }).await??;
    Ok(done())
}

async fn crown(_: Installer, State(porch): State<Porch>, headers: HeaderMap) -> Done {
    let person = porch.passes.person(&headers, (porch.now_ms)()).ok_or(Problem::Unauthorized)?;
    porch.ask(|reply| Fitting::Crown { person, reply }).await??;
    Ok(done())
}

#[derive(Deserialize)]
struct Way {
    pick: Option<String>,
}

async fn draft(
    _: Installer,
    State(porch): State<Porch>,
    body: Body<wire::DraftApp>,
) -> Result<Response, Problem> {
    let Json(draft) = body?;
    let state = (porch.random)();
    let remembered = porch.passes.remember(&state, (porch.now_ms)());
    let draft = porch.ask(|reply| Fitting::Draft { draft, state, reply }).await??;
    Ok((StatusCode::OK, [(SET_COOKIE, remembered)], Json(draft)).into_response())
}

async fn made(
    State(porch): State<Porch>,
    headers: HeaderMap,
    Query(back): Query<Callback>,
) -> Result<Response, Problem> {
    let Some(code) = porch.expected(&headers, back) else { return Ok(send_to("/?install=again", None)) };
    let made = porch.ask(|reply| Fitting::Made { code, reply }).await?;
    Ok(send_to(if made.is_ok() { "/" } else { "/?install=again" }, None))
}

async fn way_in(
    _: Installer,
    State(porch): State<Porch>,
    Query(Way { pick }): Query<Way>,
) -> Result<Response, Problem> {
    let state = (porch.random)();
    let remembered = porch.passes.remember(&state, (porch.now_ms)());
    let way = porch.ask(|reply| Fitting::WayIn { state, pick: pick.is_some(), reply }).await??;
    Ok(send_to(&way, Some(remembered)))
}

async fn come_in(
    State(porch): State<Porch>,
    headers: HeaderMap,
    Query(back): Query<Callback>,
) -> Result<Response, Problem> {
    let Some(code) = porch.expected(&headers, back) else { return Ok(send_to("/?login=again", None)) };
    let Ok(person) = porch.ask(|reply| Fitting::Who { code, reply }).await? else {
        return Ok(send_to("/?login=again", None));
    };
    Ok(send_to("/", Some(porch.passes.issue(&person, (porch.now_ms)()))))
}

async fn reset(_: Host, State(porch): State<Porch>) -> Result<Json<wire::InstallCode>, Problem> {
    let code = porch.ask(|reply| Fitting::Chore(Chore::Reset { code: None, reply })).await??;
    Ok(Json(wire::InstallCode { code }))
}

async fn rounds(_: Host, State(porch): State<Porch>) -> Result<Json<Vec<wire::RoundView>>, Problem> {
    Ok(Json(porch.ask(|reply| Fitting::Chore(Chore::Rounds { reply })).await??))
}

async fn back(_: Host, State(porch): State<Porch>, Path(round): Path<u64>) -> Done {
    porch.ask(|reply| Fitting::Chore(Chore::Return { round, reply })).await??;
    Ok(done())
}
