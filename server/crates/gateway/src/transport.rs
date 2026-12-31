use std::io;

use tokio::net::TcpListener;

use crate::{Access, Requests, Surroundings, router};

pub trait Transport {
    fn run(
        self,
        access: Access,
        requests: Requests,
        surroundings: Surroundings,
        stop: impl Future<Output = ()> + Send + 'static,
    ) -> impl Future<Output = io::Result<()>> + Send;
}

pub struct Http(pub TcpListener);

impl Transport for Http {
    async fn run(
        self,
        access: Access,
        requests: Requests,
        surroundings: Surroundings,
        stop: impl Future<Output = ()> + Send + 'static,
    ) -> io::Result<()> {
        let routes = router(access, requests, surroundings);
        axum::serve(self.0, routes).with_graceful_shutdown(stop).await
    }
}
