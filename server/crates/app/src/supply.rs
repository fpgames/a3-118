use std::{
    collections::BTreeMap,
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use a3_core::{Code, OrderId, RepoId};
use a3_gateway::{CodeCall, CodeSource, Errand, Faces, Package, Trouble};
use a3_github::{
    Author, CodeError, Config, Depot, GitHubError, Heading, Mirror, Portraits, Screen, Store, Wallet,
    Warehouse, Workspace,
};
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

    pub(crate) fn first(&self) -> Option<&RepoId> {
        self.config.first()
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

    pub(crate) fn faces(&self) -> Option<Faces> {
        let portraits = Portraits::new(&self.config).ok()?;
        Some(Faces(Arc::new(move |person| {
            let portraits = portraits.clone();
            Box::pin(async move { portraits.of(&person).await.map(|(kind, bytes)| (kind, bytes.into())) })
        })))
    }

    pub(crate) fn source(&self, wallet: Option<Wallet>) -> CodeSource {
        let (pushing, paging, fetching, lending) = (self.clone(), self.clone(), self.clone(), self.clone());
        let theirs = wallet.clone();
        CodeSource {
            page: Arc::new(move |repo| paging.depot(repo).page().to_owned()),
            take: Arc::new(move |package, bundle| {
                let depot = pushing.depot(&package.errand.repo);
                let warehouse =
                    Warehouse::new(&pushing.config.at(package.errand.repo.clone()), wallet.clone());
                Box::pin(async move {
                    let order = package.errand.order;
                    let warehouse = warehouse.map_err(|problem| lost(&problem))?;
                    take(&depot, &warehouse, package, &bundle)
                        .await
                        .map_err(|problem| trouble(order, problem))
                })
            }),
            lend: Arc::new(move |repo, errand, wanted| {
                let warehouse = Warehouse::new(&lending.config.at(repo), theirs.clone());
                Box::pin(
                    async move { lend(&warehouse.map_err(|problem| lost(&problem))?, errand, &wanted).await },
                )
            }),
            fetch: Arc::new(move |repo, call| {
                let mirror = fetching.mirror(&repo);
                Box::pin(async move { fetch(mirror.map_err(|problem| lost(&problem))?, call).await })
            }),
        }
    }
}

async fn take(
    depot: &Depot,
    warehouse: &Warehouse,
    Package { errand, run, session }: Package,
    bundle: &[u8],
) -> Result<Code, CodeError> {
    let author = errand.author.map(|a3_gateway::Author { name, email }| Author { name, email });
    let (run, session, person) = (run.to_string(), session.to_string(), Some(&errand.person));
    let store = Store { warehouse, person, run: &run, session: &session };
    depot.push(errand.order, author.as_ref(), bundle, Some(store)).await
}

async fn lend(warehouse: &Warehouse, errand: Option<Errand>, wanted: &[u8]) -> Result<String, Trouble> {
    let uploader = errand.map(|errand| errand.person);
    warehouse.lend(uploader.as_ref(), wanted).await.map_err(|problem| {
        warn!("大文件没借到。{problem}");
        told(problem)
    })
}

fn told(problem: CodeError) -> Trouble {
    match problem {
        CodeError::Refused(reason) => Trouble::BadCode(reason),
        CodeError::Down(_) | CodeError::Broken(_) => Trouble::GitHub(problem.to_string()),
    }
}

fn trouble(order: OrderId, problem: CodeError) -> Trouble {
    warn!(%order, "代码没推上去。{problem}");
    told(problem)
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
