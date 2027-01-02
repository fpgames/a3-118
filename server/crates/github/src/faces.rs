use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use a3_core::Person;
use reqwest::{
    Client,
    header::{CONTENT_TYPE, USER_AGENT},
};
use tokio::time::Instant;

use crate::{Config, GitHubError};

const TIMEOUT: Duration = Duration::from_secs(15);
const KEPT: Duration = Duration::from_hours(24);
const TRIED: Duration = Duration::from_mins(5);
const KNOWN: usize = 200;
const LARGEST: usize = 512 * 1024;
const KINDS: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

type Seen = Option<(&'static str, Vec<u8>)>;

#[derive(Clone)]
pub struct Portraits {
    http: Client,
    web: String,
    known: Arc<Mutex<BTreeMap<String, (Seen, Instant)>>>,
}

impl fmt::Debug for Portraits {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.web)
    }
}

impl Portraits {
    pub fn new(config: &Config) -> Result<Self, GitHubError> {
        let http = Client::builder().timeout(TIMEOUT).build()?;
        Ok(Self { http, web: config.web.clone(), known: Arc::default() })
    }

    pub async fn of(&self, person: &Person) -> Seen {
        let name = person.as_str().to_ascii_lowercase();
        if let Some((seen, until)) = self.known().get(&name)
            && Instant::now() < *until
        {
            return seen.clone();
        }
        let seen = self.look(&name).await.unwrap_or_default();
        let until = Instant::now() + if seen.is_some() { KEPT } else { TRIED };
        let mut known = self.known();
        if known.len() >= KNOWN {
            known.clear();
        }
        known.insert(name, (seen.clone(), until));
        seen
    }

    fn known(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, (Seen, Instant)>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn look(&self, name: &str) -> Result<Seen, GitHubError> {
        let request = self.http.get(format!("{}/{name}.png?size=96", self.web));
        let mut reply = request.header(USER_AGENT, "a3-118").send().await?;
        let given = reply.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok());
        let kind = given.and_then(|given| KINDS.into_iter().find(|kind| *kind == given));
        let Some(kind) = kind.filter(|_| reply.status().is_success()) else { return Ok(None) };
        let mut bytes = Vec::new();
        while let Some(chunk) = reply.chunk().await? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > LARGEST {
                return Ok(None);
            }
        }
        Ok(Some((kind, bytes)))
    }
}
