use std::fmt;

use a3_files::{Config as FilesConfig, Settings as FilesSettings, Storage, StorageError};
use a3_gateway::Access;
use a3_github::{Config, ConfigError, Door, LoginConfigError, LoginSettings, Made, Settings, Stamped};
use a3_protocol::{FilesForm, FilesView};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

const LINK_MINUTES: u64 = 15;

#[derive(Clone)]
pub struct Site {
    pub api: String,
    pub web: String,
    pub sign_key: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub first: String,
    pub owner: String,
    pub address: String,
    pub token: String,
    pub app_id: String,
    pub app_key: String,
    pub login_id: String,
    pub login_secret: String,
    pub files: Option<FilesForm>,
    pub link_minutes: u64,
    pub lfs_hosts: Vec<String>,
    pub digits: Option<Digits>,
    pub offered: Option<String>,
    pub settled: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Digits {
    pub secret: String,
    pub used: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum BookError {
    #[error(transparent)]
    GitHub(#[from] ConfigError),
    #[error(transparent)]
    Login(#[from] LoginConfigError),
    #[error("产物存储没配对：{0}")]
    Files(#[from] a3_files::ConfigError),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

impl Default for Book {
    fn default() -> Self {
        Self {
            first: String::new(),
            owner: String::new(),
            address: String::new(),
            token: String::new(),
            app_id: String::new(),
            app_key: String::new(),
            login_id: String::new(),
            login_secret: String::new(),
            files: None,
            link_minutes: LINK_MINUTES,
            lfs_hosts: Vec::new(),
            digits: None,
            offered: None,
            settled: false,
        }
    }
}

impl fmt::Debug for Book {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Book")
    }
}

impl Book {
    pub(crate) fn has_github(&self) -> bool {
        !self.token.is_empty() || (!self.app_id.is_empty() && !self.app_key.is_empty())
    }

    pub(crate) fn has_login(&self) -> bool {
        self.has_github()
            && ![&self.address, &self.login_id, &self.login_secret].iter().any(|it| it.is_empty())
    }

    pub(crate) fn is_installed(&self) -> bool {
        self.has_github() && !(self.owner.trim().is_empty() && self.first.is_empty())
    }

    pub(crate) fn use_app(&mut self, Made { id, key, login_id, login_secret }: Made) {
        (self.app_id, self.app_key, self.login_id, self.login_secret) = (id, key, login_id, login_secret);
    }

    pub(crate) fn app(&self) -> Option<Made> {
        (!self.app_key.is_empty()).then(|| Made {
            id: self.app_id.clone(),
            key: self.app_key.clone(),
            login_id: self.login_id.clone(),
            login_secret: self.login_secret.clone(),
        })
    }

    pub(crate) fn same_app_as(&mut self, earlier: &Self) {
        self.address.clone_from(&earlier.address);
        self.token.clone_from(&earlier.token);
        self.app_id.clone_from(&earlier.app_id);
        self.app_key.clone_from(&earlier.app_key);
        self.login_id.clone_from(&earlier.login_id);
        self.login_secret.clone_from(&earlier.login_secret);
        self.lfs_hosts.clone_from(&earlier.lfs_hosts);
    }

    pub(crate) fn github(&self, site: &Site, access: &Access, since_ms: u64) -> Result<Config, ConfigError> {
        let mine = [self.login_secret.clone()].into_iter();
        let mine = mine.chain(self.files.iter().map(|files| files.key_secret.clone()));
        let mine = mine.chain(self.digits.iter().map(|digits| digits.secret.clone()));
        Config::parse(Settings {
            repo: self.first.clone(),
            token: self.token.clone(),
            app_id: self.app_id.clone(),
            app_key: self.app_key.clone(),
            sign_key: site.sign_key.clone(),
            api: site.api.clone(),
            web: site.web.clone(),
            machines: access.machines().map(ToString::to_string).collect(),
            secrets: access.secrets().map(ToOwned::to_owned).chain(mine).collect(),
            lfs_hosts: self.lfs_hosts.clone(),
            since_ms,
        })
    }

    pub(crate) fn door(
        &self,
        github: &Config,
        keeping: mpsc::UnboundedSender<Stamped>,
    ) -> Result<Option<Door>, LoginConfigError> {
        if self.login_id.is_empty() && self.login_secret.is_empty() {
            return Ok(None);
        }
        let (address, id, secret) = (self.address.clone(), self.login_id.clone(), self.login_secret.clone());
        Door::new(github, LoginSettings { address, id, secret }, keeping).map(Some)
    }

    pub(crate) fn storage(&self) -> Result<Option<Storage>, BookError> {
        self.files.clone().map(|files| storage(files, self.link_minutes)).transpose()
    }
}

pub(crate) fn storage(files: FilesForm, link_minutes: u64) -> Result<Storage, BookError> {
    let FilesForm { kind, endpoint, region, bucket, prefix, key_id, key_secret } = files;
    let settings = FilesSettings { kind, endpoint, region, bucket, prefix, key_id, key_secret, link_minutes };
    Ok(Storage::new(FilesConfig::parse(settings)?)?)
}

pub(crate) fn shelf(files: &FilesForm) -> FilesView {
    let FilesForm { kind, endpoint, region, bucket, prefix, key_id: _, key_secret: _ } = files.clone();
    FilesView { kind, endpoint, region, bucket, prefix }
}
