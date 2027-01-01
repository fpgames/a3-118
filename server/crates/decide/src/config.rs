use std::{fmt, sync::Arc};

use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::Url;
use russh::keys::{Algorithm, PrivateKey, PublicKey, decode_secret_key};

const SSH_PORT: u16 = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("A3_DECIDE_URL 要写成 https:// 开头的完整地址，走 SSH 通道时要用域名，不能用 IP")]
    Url,
    #[error("A3_DECIDE_KEY 没写，或者带了空格")]
    Key,
    #[error("A3_DECIDE_MODEL 没写，或者带了空格")]
    Model,
    #[error("A3_DECIDE_SSH 要写成 用户@主机，端口不是 22 就写成 用户@主机:端口")]
    Ssh,
    #[error("A3_DECIDE_SSH_KEY 要是一把没有密码的 ed25519 私钥，整个文件转成一行 base64")]
    SshKey,
    #[error("A3_DECIDE_SSH_HOST_KEY 要写中转主机的 ed25519 公钥，ssh-ed25519 开头")]
    SshHostKey,
}

#[derive(Clone, Default)]
pub struct Settings {
    pub url: String,
    pub key: String,
    pub model: String,
    pub ssh: String,
    pub ssh_key: String,
    pub ssh_host_key: String,
}

#[derive(Clone)]
pub(crate) struct Ssh {
    pub user: String,
    pub host: String,
    pub port: u16,
    pub key: Arc<PrivateKey>,
    pub host_key: PublicKey,
}

#[derive(Clone)]
pub struct Config {
    pub(crate) url: Url,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) key: String,
    pub(crate) model: String,
    pub(crate) ssh: Option<Ssh>,
}

impl fmt::Debug for Config {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.model, self.way())
    }
}

impl Ssh {
    fn parse(ssh: &str, key: &str, host_key: &str) -> Result<Self, ConfigError> {
        let (user, place) = ssh.split_once('@').ok_or(ConfigError::Ssh)?;
        let (host, port) = match place.split_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| ConfigError::Ssh)?),
            None => (place, SSH_PORT),
        };
        let plain = |text: &str| {
            !text.is_empty()
                && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
        };
        if !plain(user) || !plain(host) || port == 0 {
            return Err(ConfigError::Ssh);
        }
        let file = BASE64_STANDARD.decode(key).ok().and_then(|file| String::from_utf8(file).ok());
        let key = file.and_then(|file| decode_secret_key(&file, None).ok());
        let key = key.filter(|key| key.algorithm() == Algorithm::Ed25519).ok_or(ConfigError::SshKey)?;
        let host_key = PublicKey::from_openssh(host_key.trim()).map_err(|_| ConfigError::SshHostKey)?;
        if host_key.algorithm() != Algorithm::Ed25519 {
            return Err(ConfigError::SshHostKey);
        }
        Ok(Self { user: user.to_owned(), host: host.to_owned(), port, key: Arc::new(key), host_key })
    }
}

impl Config {
    pub fn parse(settings: &Settings) -> Result<Self, ConfigError> {
        let Settings { url, key, model, ssh, ssh_key, ssh_host_key } = settings;
        let url = Url::parse(url).map_err(|_| ConfigError::Url)?;
        let host = url.host_str().ok_or(ConfigError::Url)?.to_owned();
        let port = url.port_or_known_default().ok_or(ConfigError::Url)?;
        let here = matches!(host.as_str(), "localhost" | "127.0.0.1");
        let bare = url.username().is_empty() && url.password().is_none();
        if !(url.scheme() == "https" || url.scheme() == "http" && here) || !bare {
            return Err(ConfigError::Url);
        }
        let word = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic());
        if !word(key) {
            return Err(ConfigError::Key);
        }
        if !word(model) {
            return Err(ConfigError::Model);
        }
        let ssh = if [ssh, ssh_key, ssh_host_key].iter().all(|setting| setting.is_empty()) {
            None
        } else if url.domain().is_none() {
            return Err(ConfigError::Url);
        } else {
            Some(Ssh::parse(ssh, ssh_key, ssh_host_key)?)
        };
        Ok(Self { url, host, port, key: key.clone(), model: model.clone(), ssh })
    }

    pub(crate) fn authority(&self) -> String {
        match self.url.port() {
            Some(port) => format!("{}:{port}", self.host),
            None => self.host.clone(),
        }
    }

    pub fn way(&self) -> String {
        match &self.ssh {
            Some(ssh) => format!("经 {} 的 SSH 通道连 {}", ssh.host, self.host),
            None => format!("直接连 {}", self.host),
        }
    }
}

#[cfg(test)]
mod tests {
    use base64::{Engine, prelude::BASE64_STANDARD};
    use russh::keys::{Algorithm, PrivateKey, ssh_key::LineEnding};

    use super::{Config, ConfigError, Settings};

    fn settings() -> Settings {
        let key = PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519).unwrap();
        Settings {
            url: "https://decide.example.com/v1/systemone".to_owned(),
            key: "very-secret".to_owned(),
            model: "decision-model".to_owned(),
            ssh: "relay@relay.example.com:2222".to_owned(),
            ssh_key: BASE64_STANDARD.encode(key.to_openssh(LineEnding::LF).unwrap().as_bytes()),
            ssh_host_key: format!("{} 备注", key.public_key().to_openssh().unwrap()),
        }
    }

    #[test]
    fn it_goes_straight_unless_a_relay_is_written_down() {
        let through = Config::parse(&settings()).unwrap();
        assert_eq!(through.way(), "经 relay.example.com 的 SSH 通道连 decide.example.com");
        assert_eq!(through.ssh.as_ref().unwrap().port, 2222);
        assert!(!format!("{through:?}").contains("secret"));
        let empty = String::new;
        let direct = Settings { ssh: empty(), ssh_key: empty(), ssh_host_key: empty(), ..settings() };
        assert_eq!(Config::parse(&direct).unwrap().way(), "直接连 decide.example.com");
        let here = Settings { url: "http://127.0.0.1:8000/v1/systemone".to_owned(), ..direct };
        assert!(Config::parse(&here).is_ok());
    }

    #[test]
    fn every_mistake_names_its_setting() {
        let bad = |change: fn(&mut Settings)| {
            let mut settings = settings();
            change(&mut settings);
            Config::parse(&settings).map(|_| ()).unwrap_err()
        };
        assert_eq!(bad(|it| it.url = "http://decide.example.com/x".to_owned()), ConfigError::Url);
        assert_eq!(bad(|it| it.url = "https://192.0.2.1/x".to_owned()), ConfigError::Url);
        assert_eq!(bad(|it| it.url = "https://a:b@decide.example.com/x".to_owned()), ConfigError::Url);
        assert_eq!(bad(|it| it.key = "a b".to_owned()), ConfigError::Key);
        assert_eq!(bad(|it| it.model = String::new()), ConfigError::Model);
        assert_eq!(bad(|it| it.ssh = "relay.example.com".to_owned()), ConfigError::Ssh);
        assert_eq!(bad(|it| it.ssh = "relay@host:0".to_owned()), ConfigError::Ssh);
        assert_eq!(bad(|it| it.ssh = String::new()), ConfigError::Ssh);
        assert_eq!(bad(|it| it.ssh_key = "AAAA".to_owned()), ConfigError::SshKey);
        assert_eq!(bad(|it| it.ssh_host_key = String::new()), ConfigError::SshHostKey);
    }
}
