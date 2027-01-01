use std::{borrow::Cow, future::ready, net::SocketAddr, sync::Arc};

use russh::{
    client::{self, Handle},
    keys::{Algorithm, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate},
};
use tokio::{io::copy_bidirectional, net::TcpListener, task::JoinHandle};

use crate::config::Ssh;

#[derive(Debug, thiserror::Error)]
pub enum TunnelError {
    #[error("连不上中转主机：{0}")]
    Unreachable(russh::Error),
    #[error("中转主机的公钥和配置里写的不一样，没有连")]
    Stranger,
    #[error("中转主机不认这把钥匙")]
    Refused,
    #[error("中转主机不让转发到这个地址，或者它自己也连不上：{0}")]
    NoWay(russh::Error),
    #[error("本机开不了临时端口：{0}")]
    Local(#[from] std::io::Error),
}

struct Host {
    key: PublicKey,
}

impl client::Handler for Host {
    type Error = russh::Error;

    fn check_server_key(
        &mut self,
        shown: &PublicKeyOrCertificate,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send {
        let known = match shown {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.key_data() == self.key.key_data(),
            PublicKeyOrCertificate::Certificate(_) => false,
        };
        ready(Ok(known))
    }
}

pub(crate) struct Tunnel {
    pub entrance: SocketAddr,
    carrying: JoinHandle<()>,
    _session: Handle<Host>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.carrying.abort();
    }
}

impl Tunnel {
    pub async fn open(ssh: &Ssh, host: &str, port: u16) -> Result<Self, TunnelError> {
        let mut config = client::Config::default();
        config.preferred.key = Cow::Borrowed(&[Algorithm::Ed25519]);
        let known = Host { key: ssh.host_key.clone() };
        let mut session = client::connect(Arc::new(config), (ssh.host.as_str(), ssh.port), known)
            .await
            .map_err(|problem| {
                if matches!(problem, russh::Error::UnknownKey) {
                    TunnelError::Stranger
                } else {
                    TunnelError::Unreachable(problem)
                }
            })?;
        let key = PrivateKeyWithHashAlg::new(ssh.key.clone(), None);
        let entered =
            session.authenticate_publickey(&ssh.user, key).await.map_err(TunnelError::Unreachable)?;
        if !entered.success() {
            return Err(TunnelError::Refused);
        }
        let channel = session
            .channel_open_direct_tcpip(host, u32::from(port), "127.0.0.1", 0)
            .await
            .map_err(TunnelError::NoWay)?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let entrance = listener.local_addr()?;
        let carrying = tokio::spawn(async move {
            if let Ok((mut near, _)) = listener.accept().await {
                drop(copy_bidirectional(&mut near, &mut channel.into_stream()).await);
            }
        });
        Ok(Self { entrance, carrying, _session: session })
    }
}
