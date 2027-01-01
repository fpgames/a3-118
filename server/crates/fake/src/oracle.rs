use std::sync::{Arc, Mutex};

use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use serde_json::{Value, json};
use tokio::net::TcpListener;

type Think = Box<dyn Fn(&Value) -> (u16, Value) + Send>;

#[derive(Clone)]
struct Mind {
    think: Arc<Mutex<Think>>,
    heard: Arc<Mutex<Vec<Value>>>,
}

pub struct Oracle {
    pub url: String,
    mind: Mind,
}

impl Oracle {
    pub async fn start(think: impl Fn(&Value) -> (u16, Value) + Send + 'static) -> Self {
        let mind = Mind { think: Arc::new(Mutex::new(Box::new(think))), heard: Arc::default() };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1/systemone", listener.local_addr().unwrap());
        let routes = Router::new().route("/v1/systemone", post(answer)).with_state(mind.clone());
        tokio::spawn(async { axum::serve(listener, routes).await });
        Self { url, mind }
    }

    pub fn now(&self, think: impl Fn(&Value) -> (u16, Value) + Send + 'static) {
        *self.mind.think.lock().unwrap() = Box::new(think);
    }

    pub fn heard(&self) -> Vec<Value> {
        self.mind.heard.lock().unwrap().clone()
    }
}

fn share(option: &str, choice: &str, chance: f64) -> f64 {
    match option {
        _ if option == choice => chance,
        "apart" => 1.0 - chance,
        _ => 0.0,
    }
}

pub fn sure(body: &Value, wanted: &[(&str, &str, f64)]) -> Value {
    let empty = serde_json::Map::new();
    let questions = body.get("questions").and_then(Value::as_object).unwrap_or(&empty);
    let answers: serde_json::Map<_, _> = questions
        .iter()
        .map(|(name, question)| {
            let said = wanted.iter().find(|(asked, ..)| asked == name);
            let answer = if let Some(options) = question.get("criteria").and_then(Value::as_object) {
                let first = options.keys().next().map_or("none", String::as_str);
                let idle = if options.contains_key("apart") { ("apart", 0.99) } else { (first, 0.5) };
                let (choice, chance) = said.map_or(idle, |(_, choice, chance)| (*choice, *chance));
                let chances: serde_json::Map<_, _> = options
                    .keys()
                    .map(|option| (option.clone(), json!(share(option, choice, chance))))
                    .collect();
                json!({ "type": "choice", "choice": choice, "probabilities": chances })
            } else {
                json!({ "type": "noul", "noul": said.map_or(0.01, |(.., chance)| *chance) })
            };
            (name.clone(), answer)
        })
        .collect();
    json!({ "answers": answers })
}

async fn answer(State(mind): State<Mind>, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    let (status, reply) = (mind.think.lock().unwrap())(&body);
    mind.heard.lock().unwrap().push(body);
    (StatusCode::from_u16(status).unwrap(), Json(reply))
}
