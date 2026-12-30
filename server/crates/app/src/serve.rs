use std::{io, path::PathBuf, sync::Arc};

use a3_files::Storage;
use a3_gateway::{Access, Surroundings, router};
use tokio::{
    net::TcpListener,
    sync::{mpsc, watch},
};
use tracing::{error, info};

use crate::{
    World,
    engine::{Engine, Tools},
    mirror,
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
    let Setup { access, world, tools, web } = setup;
    let (requests, incoming) = mpsc::channel(WAITING_REQUESTS);
    let now_ms = world.now_ms.clone();
    let files = tools.storage.as_ref().map(|storage| storage.origin().to_owned());
    let probed = probe(tools.storage.clone(), now_ms());
    let code =
        tools.mirror.as_ref().zip(tools.depot.as_ref()).map(|(mirror, depot)| mirror::source(mirror, depot));
    let engine = Engine::open(&access, world, tools).await.map_err(io::Error::other)?;
    let (stopping, stopped) = watch::channel(false);
    let surroundings = Surroundings { now_ms, random: Arc::new(new_state), web, files, code };
    let routes = router(access, requests, surroundings);
    let http = axum::serve(listener, routes).with_graceful_shutdown(until(stopped.clone()));
    let signal = async {
        stop.await;
        stopping.send_replace(true);
    };
    let ((), (), (), served) =
        tokio::join!(probed, signal, engine.run(incoming, until(stopped)), http.into_future());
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
