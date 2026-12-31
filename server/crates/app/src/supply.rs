use std::{
    collections::BTreeMap,
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use a3_core::{OrderId, RepoId};
use a3_gateway::{CodeCall, CodeSource, Errand, Trouble};
use a3_github::{Author, CodeError, Config, Depot, GitHubError, Heading, Mirror, Screen, Wallet, Workspace};
use axum::{body::Body, http::header::CONTENT_TYPE, response::Response};
use tracing::warn;

#[derive(Clone)]
pub struct Supply {
    config: Config,
    home: PathBuf,
    pub(crate) screen: Screen,
    depots: Arc<Mutex<BTreeMap<RepoId, Depot>>>,
}

impl fmt::Debug for Supply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}", self.config)
    }
}

impl Supply {
    pub fn new(config: Config, home: PathBuf) -> Self {
        let screen = config.screen();
        Self { config, home, screen, depots: Arc::default() }
    }

    pub(crate) fn first(&self) -> &RepoId {
        self.config.repo()
    }

    pub(crate) fn workspace(&self, repo: &RepoId, wallet: Option<Wallet>) -> Result<Workspace, GitHubError> {
        let workspace = Workspace::behind(self.config.at(repo.clone()), self.screen.clone())?;
        Ok(workspace.speaking_for(wallet))
    }

    fn mirror(&self, repo: &RepoId) -> Result<Mirror, GitHubError> {
        Mirror::new(&self.config.at(repo.clone()))
    }

    fn depot(&self, repo: &RepoId) -> Depot {
        let mut depots = self.depots.lock().unwrap_or_else(PoisonError::into_inner);
        let made = || {
            let home = self.home.join(repo.as_str().to_ascii_lowercase());
            Depot::new(&self.config.at(repo.clone()), self.screen.clone(), home)
        };
        depots.entry(repo.clone()).or_insert_with(made).clone()
    }

    pub(crate) fn source(&self) -> CodeSource {
        let (pushing, paging, fetching) = (self.clone(), self.clone(), self.clone());
        CodeSource {
            page: Arc::new(move |repo| paging.depot(repo).page().to_owned()),
            take: Arc::new(move |Errand { repo, order, author }, bundle| {
                let depot = pushing.depot(&repo);
                let author = author.map(|a3_gateway::Author { name, email }| Author { name, email });
                Box::pin(async move {
                    depot
                        .push(order, author.as_ref(), &bundle)
                        .await
                        .map_err(|problem| trouble(order, problem))
                })
            }),
            fetch: Arc::new(move |repo, call| {
                let mirror = fetching.mirror(&repo);
                Box::pin(async move { fetch(mirror.map_err(|problem| lost(&problem))?, call).await })
            }),
        }
    }
}

fn trouble(order: OrderId, problem: CodeError) -> Trouble {
    warn!(%order, "代码没推上去。{problem}");
    match problem {
        CodeError::Refused(reason) => Trouble::BadCode(reason),
        CodeError::Down(_) | CodeError::Broken(_) => Trouble::GitHub(problem.to_string()),
    }
}

fn lost(problem: &GitHubError) -> Trouble {
    warn!("机器拉代码没成功。{problem}");
    Trouble::GitHub(problem.to_string())
}

async fn fetch(mirror: Mirror, call: CodeCall) -> Result<Response, Trouble> {
    let CodeCall { protocol, encoding, wanted } = call;
    let heading = Heading { protocol, encoding };
    let fetched = match wanted {
        None => mirror.branches(heading).await,
        Some(wanted) => mirror.objects(heading, reqwest::Body::wrap_stream(wanted.into_data_stream())).await,
    };
    let reply = fetched.map_err(|problem| lost(&problem))?;
    let kind = reply.headers().get(CONTENT_TYPE).cloned();
    let mut response = Response::new(Body::from_stream(reply.bytes_stream()));
    if let Some(kind) = kind {
        response.headers_mut().insert(CONTENT_TYPE, kind);
    }
    Ok(response)
}
