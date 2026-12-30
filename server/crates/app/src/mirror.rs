use std::sync::Arc;

use a3_gateway::{CodeCall, CodeSource, Trouble};
use a3_github::{Heading, Mirror};
use axum::{body::Body, http::header::CONTENT_TYPE, response::Response};
use tracing::warn;

pub(crate) fn source(mirror: &Mirror) -> CodeSource {
    let name = mirror.name().to_owned();
    let mirror = mirror.clone();
    CodeSource {
        name,
        fetch: Arc::new(move |call| {
            let mirror = mirror.clone();
            Box::pin(async move { fetch(mirror, call).await })
        }),
    }
}

async fn fetch(mirror: Mirror, call: CodeCall) -> Result<Response, Trouble> {
    let CodeCall { protocol, encoding, wanted } = call;
    let heading = Heading { protocol, encoding };
    let fetched = match wanted {
        None => mirror.branches(heading).await,
        Some(wanted) => mirror.objects(heading, reqwest::Body::wrap_stream(wanted.into_data_stream())).await,
    };
    let reply = fetched.map_err(|problem| {
        warn!("机器拉代码没成功。{problem}");
        Trouble::GitHub(problem.to_string())
    })?;
    let kind = reply.headers().get(CONTENT_TYPE).cloned();
    let mut response = Response::new(Body::from_stream(reply.bytes_stream()));
    if let Some(kind) = kind {
        response.headers_mut().insert(CONTENT_TYPE, kind);
    }
    Ok(response)
}
