use std::fmt;

use a3_core::RepoId;

use crate::{GitHubError, Screen, keyring::Keyring};

const SHORTEST_KEY: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("A3_GITHUB_REPO 要写成「主人/仓库」")]
    Repo,
    #[error("A3_GITHUB_TOKEN 和 A3_GITHUB_APP_KEY 要写一个，不能带空格")]
    Token,
    #[error("A3_GITHUB_APP_KEY 要写成私钥文件整个转成 base64 的一行，还要写 A3_GITHUB_APP_ID")]
    AppKey,
    #[error("A3_GITHUB_SIGN_KEY 至少要 {SHORTEST_KEY} 个字符，不能有空格")]
    SignKey,
    #[error("A3_GITHUB_API 要写成 https:// 开头的地址")]
    Api,
    #[error("A3_GITHUB_WEB 要写成 https:// 开头的地址")]
    Web,
    #[error("机器名 {0} 太常见，正常的内容也会被拦下。改成带数字或连字符的，比如 {0}-7")]
    PlainMachine(String),
}

#[derive(Clone, Default)]
pub struct Settings {
    pub repo: String,
    pub token: String,
    pub app_id: String,
    pub app_key: String,
    pub sign_key: String,
    pub api: String,
    pub web: String,
    pub machines: Vec<String>,
    pub secrets: Vec<String>,
    pub lfs_hosts: Vec<String>,
    pub since_ms: u64,
}

#[derive(Clone)]
pub struct Config {
    pub(crate) first: Option<RepoId>,
    pub(crate) keyring: Keyring,
    pub(crate) sign_key: String,
    pub(crate) api: String,
    pub(crate) web: String,
    pub(crate) machines: Vec<String>,
    pub(crate) secrets: Vec<String>,
    pub(crate) lfs_hosts: Vec<String>,
    pub(crate) since_ms: u64,
}

#[derive(Clone)]
pub struct Place {
    pub(crate) repo: RepoId,
    pub(crate) config: Config,
}

impl fmt::Debug for Config {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.api)
    }
}

impl Config {
    pub fn parse(settings: Settings) -> Result<Self, ConfigError> {
        let Settings { repo, token, app_id, app_key, sign_key, api, web, .. } = settings;
        let Settings { machines, mut secrets, lfs_hosts, since_ms, .. } = settings;
        let named = Some(repo).filter(|repo| !repo.is_empty());
        let first = named.map(|repo| RepoId::parse(&repo)).transpose().map_err(|_| ConfigError::Repo)?;
        let visible = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic());
        let has_app = !app_id.is_empty() || !app_key.is_empty();
        if !has_app && !visible(&token) {
            return Err(ConfigError::Token);
        }
        if !visible(&sign_key) || sign_key.len() < SHORTEST_KEY {
            return Err(ConfigError::SignKey);
        }
        let (api, web) = (api.trim_end_matches('/').to_owned(), web.trim_end_matches('/').to_owned());
        let site = |text: &str| {
            visible(text) && (text.starts_with("https://") || text.starts_with("http://127.0.0.1:"))
        };
        if !site(&api) {
            return Err(ConfigError::Api);
        }
        if !site(&web) {
            return Err(ConfigError::Web);
        }
        let plain = |name: &&String| name.bytes().all(|byte| byte.is_ascii_alphabetic());
        if let Some(name) = machines.iter().find(plain) {
            return Err(ConfigError::PlainMachine(name.clone()));
        }
        let keyring = if has_app {
            if !visible(&app_id) {
                return Err(ConfigError::AppKey);
            }
            Keyring::app(app_id, &app_key, api.clone())?
        } else {
            Keyring::fixed(token.clone())
        };
        secrets.extend([token, app_key, sign_key.clone()]);
        secrets.retain(|secret| !secret.is_empty());
        Ok(Self { first, keyring, sign_key, api, web, machines, secrets, lfs_hosts, since_ms })
    }

    pub fn first(&self) -> Option<&RepoId> {
        self.first.as_ref()
    }

    pub async fn app_page(&self) -> Result<Option<String>, GitHubError> {
        self.keyring.page().await
    }

    pub fn at(&self, repo: RepoId) -> Place {
        Place { repo, config: self.clone() }
    }

    pub fn screen(&self) -> Screen {
        Screen::new(&self.machines, self.secrets.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, ConfigError, Settings};

    fn settings() -> Settings {
        Settings {
            repo: "someone/game".to_owned(),
            token: "very-secret".to_owned(),
            app_id: String::new(),
            app_key: String::new(),
            sign_key: "k".repeat(32),
            api: "https://api.github.com/".to_owned(),
            web: "https://github.com".to_owned(),
            machines: vec!["mac-7".to_owned()],
            secrets: vec![],
            lfs_hosts: vec![],
            since_ms: 0,
        }
    }

    #[test]
    fn every_mistake_names_its_setting_and_secrets_are_not_printed() {
        let config = Config::parse(settings()).unwrap();
        assert_eq!(config.api, "https://api.github.com");
        assert_eq!(config.first().map(ToString::to_string).as_deref(), Some("someone/game"));
        assert_eq!(format!("{config:?}"), "https://api.github.com");
        let bare = Config::parse(Settings { repo: String::new(), ..settings() }).unwrap();
        assert!(bare.first().is_none(), "不写第一个项目也行");
        let bad = |change: fn(&mut Settings)| {
            let mut settings = settings();
            change(&mut settings);
            Config::parse(settings).map(|_| ()).unwrap_err()
        };
        for repo in ["game", "a/b/c", "a/..", "a b/c"] {
            let settings = Settings { repo: repo.to_owned(), ..settings() };
            assert_eq!(Config::parse(settings).map(|_| ()), Err(ConfigError::Repo), "{repo}");
        }
        assert_eq!(bad(|it| it.token = String::new()), ConfigError::Token);
        assert_eq!(bad(|it| it.app_id = "Iv1".to_owned()), ConfigError::AppKey);
        assert_eq!(bad(|it| it.app_key = "AAAA".to_owned()), ConfigError::AppKey);
        assert_eq!(bad(|it| it.sign_key = "short".to_owned()), ConfigError::SignKey);
        assert_eq!(bad(|it| it.api = "http://api.example.com".to_owned()), ConfigError::Api);
        assert_eq!(bad(|it| it.web = "github.com".to_owned()), ConfigError::Web);
        let plain = ConfigError::PlainMachine("mac".to_owned());
        assert_eq!(bad(|it| it.machines = vec!["mac".to_owned()]), plain);
    }
}
