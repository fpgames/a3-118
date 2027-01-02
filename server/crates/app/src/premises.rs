use std::{env, future::pending, io, path::PathBuf, sync::Arc};

use a3_gateway::{Access, AccessError, Foyer, install_router};
use a3_github::{ConfigError, LoginConfigError};
use a3_store::{Store, StoreError};
use tokio::{
    net::TcpListener,
    sync::{mpsc, watch},
};
use tracing::{info, warn};

use crate::{
    Supply, Tools, World,
    book::{Book, BookError, Site},
    house::{House, Locked},
    install::Installer,
    serve::{Setup, WAITING_REQUESTS, drive, until},
    world::new_state,
};

pub struct Premises {
    pub store: Store,
    pub admin: String,
    pub site: Site,
    pub code_dir: Option<PathBuf>,
    pub web: Option<PathBuf>,
    pub written: Option<Book>,
    pub machines: String,
    pub world: Box<dyn Fn() -> World + Send + Sync>,
}

#[derive(Debug, thiserror::Error)]
pub enum PremisesError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Access(#[from] AccessError),
    #[error(transparent)]
    GitHub(#[from] ConfigError),
    #[error(transparent)]
    Login(#[from] LoginConfigError),
    #[error(transparent)]
    Book(#[from] BookError),
    #[error(transparent)]
    Locked(#[from] Locked),
}

pub async fn occupy(
    listener: TcpListener,
    premises: Premises,
    stop: impl Future<Output = ()>,
) -> Result<(), PremisesError> {
    let (asked, stopped) = watch::channel(false);
    let relay = async {
        stop.await;
        asked.send_replace(true);
        pending::<()>().await;
    };
    tokio::select! {
        () = relay => Ok(()),
        left = Box::pin(live(listener, premises, stopped)) => left,
    }
}

async fn live(
    listener: TcpListener,
    premises: Premises,
    stopped: watch::Receiver<bool>,
) -> Result<(), PremisesError> {
    let Premises { mut store, admin, site, code_dir, web, written, machines, world } = premises;
    let code_dir = code_dir.unwrap_or_else(|| env::temp_dir().join("a3-118-code"));
    let listener = listener.into_std()?;
    let mut access = Access::parse(&admin, "")?;
    let mut house = House::new(site, access.clone(), world().now_ms);
    if !house.read(&store)?
        && store.round().id == 1
        && let Some(book) = written
    {
        access = Access::parse(&admin, &machines)?;
        check(&house, &book, &access)?;
        house.keep(&mut store, Book { settled: book.is_installed(), ..book }).await?;
        info!("主机上写的设置搬进数据库了，以后以数据库里的为准。主机上只用留数据库的地址和钥匙");
    }
    loop {
        let listener = TcpListener::from_std(listener.try_clone()?)?;
        let round = store.round().id;
        (house, store) = if house.book.is_installed() {
            let (keeping, people) = mpsc::unbounded_channel();
            let access = access.clone().owned_by(&house.book.owner)?;
            let github = house.book.github(&house.site, &access, store.round().began_at_ms)?;
            let door = house.book.door(&github, keeping)?;
            let storage = house.book.storage()?;
            info!(round, files = storage.is_some(), login = door.is_some(), "工厂开门了");
            let tools = Tools {
                storage,
                supply: Some(Supply::new(github, code_dir.clone())),
                door,
                people: Some(people),
                store: Some(store),
                house: Some(house),
            };
            let setup = Setup { access, world: world(), tools, web: web.clone() };
            let left = Box::pin(drive(a3_gateway::Http(listener), setup, until(stopped.clone()))).await?;
            let (Some(house), Some(store)) = left else { return Ok(()) };
            (house, store)
        } else {
            let code = house.install_code();
            warn!(round, code, "工厂还没装好。打开网页，填上这个安装码");
            let foyer = Foyer {
                access: access.clone(),
                round: round.unsigned_abs(),
                github: house.site.web.clone(),
                web: web.clone(),
                now_ms: world().now_ms,
                random: Arc::new(new_state),
            };
            greet(listener, foyer, Installer::new(house, store), stopped.clone()).await?
        };
        if *stopped.borrow() || !house.moved {
            return Ok(());
        }
        access = Access::parse(&admin, "")?;
        house.read(&store)?;
    }
}

fn check(house: &House, book: &Book, access: &Access) -> Result<(), PremisesError> {
    access.clone().owned_by(&book.owner)?;
    if book.has_github() {
        let github = book.github(&house.site, access, 0)?;
        book.door(&github, mpsc::unbounded_channel().0)?;
    }
    book.storage()?;
    Ok(())
}

async fn greet(
    listener: TcpListener,
    foyer: Foyer,
    installer: Installer,
    stopped: watch::Receiver<bool>,
) -> io::Result<(House, Store)> {
    let (fittings, incoming) = mpsc::channel(WAITING_REQUESTS);
    let routes = install_router(foyer, fittings);
    let (leaving, left) = watch::channel(false);
    let serving = axum::serve(listener, routes).with_graceful_shutdown(until(left));
    let installing = async {
        let kept = installer.run(incoming, until(stopped)).await;
        leaving.send_replace(true);
        kept
    };
    let (kept, served) = tokio::join!(Box::pin(installing), async { serving.await });
    served.map(|()| kept)
}
