use std::{io, path::PathBuf, sync::Arc};

use a3_files::Storage;
use a3_gateway::{Access, Http, Surroundings, Transport};
use a3_github::Door;
use tokio::{
    net::TcpListener,
    sync::{mpsc, watch},
};
use tracing::{error, info};

use crate::{
    World,
    engine::{Engine, Tools},
    world::new_state,
};

const WAITING_REQUESTS: usize = 256;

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
    let Setup { access, world, tools, web } = setup;
    let (requests, incoming) = mpsc::channel(WAITING_REQUESTS);
    let now_ms = world.now_ms.clone();
    let files = tools.storage.as_ref().map(|storage| storage.origin().to_owned());
    let probed = probe(tools.storage.clone(), now_ms());
    let wallet = tools.door.as_ref().map(Door::wallet);
    let code = tools.supply.as_ref().map(|supply| supply.source(wallet));
    let engine = Engine::open(&access, world, tools).await.map_err(io::Error::other)?;
    let (stopping, stopped) = watch::channel(false);
    let surroundings = Surroundings { now_ms, random: Arc::new(new_state), web, files, code };
    let serving = transport.run(access, requests, surroundings, until(stopped.clone()));
    let drive = async {
        tokio::pin!(serving);
        tokio::select! {
            () = stop => {
                stopping.send_replace(true);
                serving.await
            }
            result = &mut serving => {
                stopping.send_replace(true);
                result
            }
        }
    };
    let ((), (), served) = tokio::join!(probed, Box::pin(engine.run(incoming, until(stopped))), drive);
    served
}

async fn probe(storage: Option<Storage>, now_ms: u64) {
    let Some(storage) = storage else { return };
    match storage.probe(now_ms).await {
        Ok(()) => info!("产物存储能用"),
        Err(problem) => error!("要交文件的活会失败。{problem}"),
    }
}

async fn until(mut stopped: watch::Receiver<bool>) {
    let waited = stopped.wait_for(|stopped| *stopped).await;
    drop(waited);
}
