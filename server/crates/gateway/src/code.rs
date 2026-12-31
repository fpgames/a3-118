use std::{fmt, sync::Arc};

use a3_core::{Code, RepoId, RunId, SessionId};
use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, header::CONTENT_ENCODING},
    response::Response,
};
use futures_util::future::BoxFuture;

use crate::{Errand, Trouble};

pub(crate) const READ: &str = "git-upload-pack";
const PROTOCOL: &str = "git-protocol";
const HEADER_LIMIT: usize = 100;

#[derive(Debug)]
pub struct CodeCall {
    pub protocol: Option<String>,
    pub encoding: Option<String>,
    pub wanted: Option<Body>,
}

type Take = dyn Fn(Package, Bytes) -> BoxFuture<'static, Result<Code, Trouble>> + Send + Sync;
type Page = dyn Fn(&RepoId) -> String + Send + Sync;
type Fetch = dyn Fn(RepoId, CodeCall) -> BoxFuture<'static, Result<Response, Trouble>> + Send + Sync;

type Lend =
    dyn Fn(RepoId, Option<Errand>, Bytes) -> BoxFuture<'static, Result<String, Trouble>> + Send + Sync;

#[derive(Debug)]
pub struct Package {
    pub errand: Errand,
    pub run: RunId,
    pub session: SessionId,
}

#[derive(Clone)]
pub struct CodeSource {
    pub page: Arc<Page>,
    pub fetch: Arc<Fetch>,
    pub take: Arc<Take>,
    pub lend: Arc<Lend>,
}

impl fmt::Debug for CodeSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CodeSource")
    }
}

impl CodeCall {
    pub(crate) fn new(headers: &HeaderMap, wanted: Option<Body>) -> Self {
        let read = |name: &str| {
            let value = headers.get(name)?.to_str().ok()?;
            (value.len() <= HEADER_LIMIT).then(|| value.to_owned())
        };
        Self { protocol: read(PROTOCOL), encoding: read(CONTENT_ENCODING.as_str()), wanted }
    }
}
