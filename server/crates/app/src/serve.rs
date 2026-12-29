use std::io;

use a3_core::Factory;
use a3_files::Storage;
use a3_gateway::{Access, router};
use a3_github::Workspace;
use tokio::{
    net::TcpListener,
    sync::{mpsc, watch},
};

use tracing::{error, info};

use crate::{Engine, World};

const WAITING_REQUESTS: usize = 256;

pub async fn serve(
    listener: TcpListener,
    access: Access,
    world: World,
    storage: Option<Storage>,
    workspace: Option<Workspace>,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    let (requests, incoming) = mpsc::channel(WAITING_REQUESTS);
    let probed = probe(storage.clone(), (world.now_ms)());
    let engine = Engine::new(Factory::new(access.machines().cloned()), world, storage, workspace);
    let (stopping, stopped) = watch::channel(false);
    let http = axum::serve(listener, router(access, requests)).with_graceful_shutdown(until(stopped.clone()));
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
