use std::{io, path::PathBuf, sync::Arc, time::Duration};

use a3_files::Storage;
use a3_gateway::{Access, Http, Surroundings, Transport};
use a3_github::Door;
use tokio::{
    net::TcpListener,
    sync::{mpsc, watch},
    time::timeout,
};
use tracing::{error, info};

use a3_store::Store;

use crate::{
    Supply, World,
    engine::{Engine, Tools},
    house::House,
    world::new_state,
};

pub(crate) const WAITING_REQUESTS: usize = 256;
const LAST_REPLIES: Duration = Duration::from_secs(10);

pub struct Setup {
    pub access: Access,
    pub world: World,
    pub tools: Tools,
    pub web: Option<PathBuf>,
}

pub async fn serve(listener: TcpListener, setup: Setup, stop: impl Future<Output = ()>) -> io::Result<()> {
    serve_with(Http(listener), setup, stop).await
}

pub async fn serve_with(
    transport: impl Transport,
    setup: Setup,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    Box::pin(drive(transport, setup, stop)).await.map(drop)
}

pub(crate) async fn drive(
    transport: impl Transport,
    setup: Setup,
    stop: impl Future<Output = ()>,
) -> io::Result<(Option<House>, Option<Store>)> {
    let Setup { access, world, tools, web } = setup;
    let (requests, incoming) = mpsc::channel(WAITING_REQUESTS);
    let now_ms = world.now_ms.clone();
    let files = tools.storage.as_ref().map(|storage| storage.origin().to_owned());
    let round = tools.store.as_ref().map_or(1, |store| store.round().id.unsigned_abs());
    let probed = probe(tools.storage.clone(), now_ms());
    let wallet = tools.door.as_ref().map(Door::wallet);
    let code = tools.supply.as_ref().map(|supply| supply.source(wallet));
    let faces = tools.supply.as_ref().and_then(Supply::faces);
    let engine = Engine::open(&access, world, tools).await.map_err(io::Error::other)?;
    let (stopping, stopped) = watch::channel(false);
    let surroundings = Surroundings { now_ms, random: Arc::new(new_state), web, files, code, round, faces };
    let serving = transport.run(access, requests, surroundings, until(stopped.clone()));
    let drive = async {
        tokio::pin!(serving);
        tokio::select! {
            () = stop => {
                stopping.send_replace(true);
                serving.await
            }
            () = until(stopped.clone()) => timeout(LAST_REPLIES, &mut serving).await.unwrap_or(Ok(())),
            result = &mut serving => {
                stopping.send_replace(true);
                result
            }
        }
    };
    let working = async {
        let left = engine.run(incoming, until(stopped.clone())).await;
        stopping.send_replace(true);
        left
    };
    let ((), left, served) = tokio::join!(probed, Box::pin(working), drive);
    served.map(|()| left)
}

async fn probe(storage: Option<Storage>, now_ms: u64) {
    let Some(storage) = storage else { return };
    match storage.probe(now_ms).await {
        Ok(()) => info!("产物存储能用"),
        Err(problem) => error!("要交文件的活会失败。{problem}"),
    }
}

pub(crate) async fn until(mut stopped: watch::Receiver<bool>) {
    let waited = stopped.wait_for(|stopped| *stopped).await;
    drop(waited);
}
