use std::{fmt, sync::Arc};

use a3_core::{Code, OrderId};
use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, header::CONTENT_ENCODING},
    response::Response,
};
use futures_util::future::BoxFuture;

use crate::Trouble;

pub(crate) const READ: &str = "git-upload-pack";
const PROTOCOL: &str = "git-protocol";
const HEADER_LIMIT: usize = 100;

#[derive(Debug)]
pub struct CodeCall {
    pub protocol: Option<String>,
    pub encoding: Option<String>,
    pub wanted: Option<Body>,
}

type Take = dyn Fn(OrderId, Bytes) -> BoxFuture<'static, Result<Code, Trouble>> + Send + Sync;
type Fetch = dyn Fn(CodeCall) -> BoxFuture<'static, Result<Response, Trouble>> + Send + Sync;

#[derive(Clone)]
pub struct CodeSource {
    pub name: String,
    pub page: String,
    pub fetch: Arc<Fetch>,
    pub take: Arc<Take>,
}

impl fmt::Debug for CodeSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.name)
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

impl CodeSource {
    pub(crate) fn path(&self, key: &str) -> String {
        format!("/git/{key}/{}.git", self.name)
    }
}
