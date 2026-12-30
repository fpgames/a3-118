use std::sync::Arc;

use a3_core::OrderId;
use a3_gateway::{CodeCall, CodeSource, Trouble};
use a3_github::{CodeError, Depot, Heading, Mirror};
use axum::{body::Body, http::header::CONTENT_TYPE, response::Response};
use tracing::warn;

pub(crate) fn source(mirror: &Mirror, depot: &Depot) -> CodeSource {
    let (name, page) = (mirror.name().to_owned(), depot.page().to_owned());
    let (mirror, depot) = (mirror.clone(), depot.clone());
    CodeSource {
        take: Arc::new(move |order, bundle| {
            let depot = depot.clone();
            Box::pin(
                async move { depot.push(order, &bundle).await.map_err(|problem| trouble(order, problem)) },
            )
        }),
        name,
        page,
        fetch: Arc::new(move |call| {
            let mirror = mirror.clone();
            Box::pin(async move { fetch(mirror, call).await })
        }),
    }
}

fn trouble(order: OrderId, problem: CodeError) -> Trouble {
    warn!(%order, "代码没推上去。{problem}");
    match problem {
        CodeError::Refused(reason) => Trouble::BadCode(reason),
        CodeError::Down(_) | CodeError::Broken(_) => Trouble::GitHub(problem.to_string()),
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
