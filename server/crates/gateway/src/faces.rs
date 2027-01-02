use std::{fmt, future::Future, pin::Pin, sync::Arc};

use a3_core::Person;
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{
        HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
};

use crate::{
    reply::Problem,
    routes::{Gate, Visitor},
};

const KEPT: &str = "private, max-age=86400";

pub type Face = (&'static str, Bytes);
type Seeing = Pin<Box<dyn Future<Output = Option<Face>> + Send>>;

#[derive(Clone)]
pub struct Faces(pub Arc<dyn Fn(Person) -> Seeing + Send + Sync>);

impl fmt::Debug for Faces {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Faces")
    }
}

pub(crate) async fn face(
    _: Visitor,
    State(gate): State<Gate>,
    Path(login): Path<String>,
) -> Result<Response, Problem> {
    let person = Person::parse(&login)?;
    let seen = match &gate.faces {
        Some(Faces(look)) => look(person).await,
        None => None,
    };
    let Some((kind, bytes)) = seen else { return Ok(StatusCode::NOT_FOUND.into_response()) };
    let headers = [(CONTENT_TYPE, kind), (CACHE_CONTROL, KEPT)];
    Ok((headers.map(|(name, value)| (name, HeaderValue::from_static(value))), bytes).into_response())
}
