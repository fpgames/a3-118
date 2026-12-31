use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::{
        HeaderMap, StatusCode,
        header::{AUTHORIZATION, USER_AGENT},
    },
    response::{IntoResponse, Response},
    routing::{post, put},
};
use serde_json::{Value, json};

#[derive(Default)]
struct Store {
    kept: BTreeMap<String, Bytes>,
    settled: BTreeSet<String>,
    asked: Vec<String>,
}

#[derive(Clone, Default)]
pub(crate) struct Bigs(Arc<Mutex<Store>>);

impl Bigs {
    pub(crate) fn routes(&self) -> Router {
        Router::new()
            .route("/bigs/{oid}", put(keep).get(give))
            .route("/bigs/{oid}/verify", post(settle))
            .with_state(self.clone())
    }

    pub(crate) fn asked(&self) -> Vec<String> {
        self.0.lock().unwrap().asked.clone()
    }

    pub(crate) fn batch(&self, url: &str, who: &str, headers: &HeaderMap, wanted: &Value) -> Response {
        let way = wanted.get("operation").and_then(Value::as_str).unwrap();
        let mut store = self.0.lock().unwrap();
        store.asked.push(format!("{who} {way}"));
        let pass = headers.get(AUTHORIZATION).unwrap().to_str().unwrap();
        let objects = wanted.get("objects").and_then(Value::as_array).unwrap().iter().map(|object| {
            let mut object = object.clone();
            let oid = object.get("oid").and_then(Value::as_str).unwrap().to_owned();
            let there = format!("{url}/bigs/{oid}");
            let more = match (way, store.settled.contains(&oid)) {
                ("upload", true) => return object,
                ("upload", false) => {
                    let verify =
                        json!({ "href": format!("{there}/verify"), "header": { "Authorization": pass } });
                    ("actions", json!({ "upload": { "href": there }, "verify": verify }))
                }
                (_, true) => ("actions", json!({ "download": { "href": there, "expires_in": 60 } })),
                (_, false) => ("error", json!({ "code": 404, "message": "Object does not exist" })),
            };
            object.as_object_mut().unwrap().insert(more.0.to_owned(), more.1);
            object
        });
        Json(json!({ "transfer": "basic", "objects": objects.collect::<Vec<_>>() })).into_response()
    }
}

async fn keep(State(Bigs(store)): State<Bigs>, Path(oid): Path<String>, body: Bytes) {
    store.lock().unwrap().kept.insert(oid, body);
}

async fn give(State(Bigs(store)): State<Bigs>, Path(oid): Path<String>) -> Result<Bytes, StatusCode> {
    store.lock().unwrap().kept.get(&oid).cloned().ok_or(StatusCode::NOT_FOUND)
}

async fn settle(State(Bigs(store)): State<Bigs>, Path(oid): Path<String>, headers: HeaderMap) -> StatusCode {
    let mut store = store.lock().unwrap();
    if !headers.contains_key(AUTHORIZATION) {
        return StatusCode::UNAUTHORIZED;
    }
    if !headers.contains_key(USER_AGENT) {
        return StatusCode::FORBIDDEN;
    }
    if !store.kept.contains_key(&oid) {
        return StatusCode::NOT_FOUND;
    }
    store.settled.insert(oid);
    StatusCode::OK
}
