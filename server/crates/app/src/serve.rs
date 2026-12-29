use std::io;

use a3_core::Factory;
use a3_files::Storage;
use a3_gateway::{Access, router};
use tokio::{
    net::TcpListener,
    sync::{mpsc, watch},
};

use crate::{Engine, World};

const WAITING_REQUESTS: usize = 256;

pub async fn serve(
    listener: TcpListener,
    access: Access,
    world: World,
    storage: Option<Storage>,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    let (requests, incoming) = mpsc::channel(WAITING_REQUESTS);
    let engine = Engine::new(Factory::new(access.machines().cloned()), world, storage);
    let (stopping, stopped) = watch::channel(false);
    let http = axum::serve(listener, router(access, requests)).with_graceful_shutdown(until(stopped.clone()));
    let signal = async {
        stop.await;
        stopping.send_replace(true);
    };
    let ((), (), served) = tokio::join!(signal, engine.run(incoming, until(stopped)), http.into_future());
    served
}

async fn until(mut stopped: watch::Receiver<bool>) {
    let waited = stopped.wait_for(|stopped| *stopped).await;
    drop(waited);
}
