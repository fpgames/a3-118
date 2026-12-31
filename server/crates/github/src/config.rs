use std::fmt;

use a3_core::RepoId;

use crate::Screen;

const SHORTEST_KEY: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("A3_GITHUB_REPO 要写成「主人/仓库」")]
    Repo,
    #[error("A3_GITHUB_TOKEN 没写，或者带了空格")]
    Token,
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
    pub sign_key: String,
    pub api: String,
    pub web: String,
    pub machines: Vec<String>,
    pub secrets: Vec<String>,
}

#[derive(Clone)]
pub struct Config {
    pub(crate) repo: RepoId,
    pub(crate) token: String,
    pub(crate) sign_key: String,
    pub(crate) api: String,
    pub(crate) web: String,
    pub(crate) machines: Vec<String>,
    pub(crate) secrets: Vec<String>,
}

impl fmt::Debug for Config {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.api, self.repo)
    }
}

impl Config {
    pub fn parse(settings: Settings) -> Result<Self, ConfigError> {
        let Settings { repo, token, sign_key, api, web, machines, mut secrets } = settings;
        let repo = RepoId::parse(&repo).map_err(|_| ConfigError::Repo)?;
        let visible = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic());
        if !visible(&token) {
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
        secrets.extend([token.clone(), sign_key.clone()]);
        secrets.retain(|secret| !secret.is_empty());
        Ok(Self { repo, token, sign_key, api, web, machines, secrets })
    }

    pub fn repo(&self) -> &RepoId {
        &self.repo
    }

    #[must_use]
    pub fn at(&self, repo: RepoId) -> Self {
        Self { repo, ..self.clone() }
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
            sign_key: "k".repeat(32),
            api: "https://api.github.com/".to_owned(),
            web: "https://github.com".to_owned(),
            machines: vec!["mac-7".to_owned()],
            secrets: vec![],
        }
    }

    #[test]
    fn every_mistake_names_its_setting_and_secrets_are_not_printed() {
        let config = Config::parse(settings()).unwrap();
        assert_eq!(config.api, "https://api.github.com");
        assert_eq!(format!("{config:?}"), "https://api.github.com someone/game");
        let bad = |change: fn(&mut Settings)| {
            let mut settings = settings();
            change(&mut settings);
            Config::parse(settings).map(|_| ()).unwrap_err()
        };
        for repo in ["", "game", "a/b/c", "a/..", "a b/c"] {
            let settings = Settings { repo: repo.to_owned(), ..settings() };
            assert_eq!(Config::parse(settings).map(|_| ()), Err(ConfigError::Repo), "{repo}");
        }
        assert_eq!(bad(|it| it.token = String::new()), ConfigError::Token);
        assert_eq!(bad(|it| it.sign_key = "short".to_owned()), ConfigError::SignKey);
        assert_eq!(bad(|it| it.api = "http://api.example.com".to_owned()), ConfigError::Api);
        assert_eq!(bad(|it| it.web = "github.com".to_owned()), ConfigError::Web);
        let plain = ConfigError::PlainMachine("mac".to_owned());
        assert_eq!(bad(|it| it.machines = vec!["mac".to_owned()]), plain);
    }
}
