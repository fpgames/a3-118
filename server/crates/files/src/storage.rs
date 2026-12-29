use std::time::Duration;

use a3_core::{File, FileName, RunId};
use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::{StatusCode, header::CONTENT_LENGTH};
use time::OffsetDateTime;

use crate::{
    Config,
    config::Kind,
    sign::{Call, Key, OSS, S3, path, plain},
};

const TIMEOUT: Duration = Duration::from_secs(15);
const UPLOAD_S: u64 = 60 * 60;
const CHECK_S: u64 = 60;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("连不上产物存储")]
    Network,
    #[error("产物存储不同意，回了 {0}")]
    Refused(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone)]
pub struct Storage {
    config: Config,
    http: reqwest::Client,
}

impl Storage {
    pub fn new(config: Config) -> Result<Self, StorageError> {
        let http = reqwest::Client::builder().timeout(TIMEOUT).build().map_err(|_| StorageError::Network)?;
        Ok(Self { config, http })
    }

    pub fn upload(&self, run: &RunId, file: &File, now_ms: u64) -> Upload {
        let once = match self.config.kind {
            Kind::Oss => ("x-oss-forbid-overwrite", "true".to_owned()),
            Kind::S3 => ("If-None-Match", "*".to_owned()),
        };
        let headers = vec![
            ("Content-Type", content_type(&file.offer.name).to_owned()),
            ("Content-MD5", BASE64_STANDARD.encode(file.offer.md5.bytes())),
            once,
        ];
        let url = self.sign("PUT", &self.key(run, file), Vec::new(), headers.clone(), now_ms, UPLOAD_S);
        Upload { url, headers }
    }

    pub fn link(&self, run: &RunId, file: &File, now_ms: u64) -> Link {
        let shown = format!("inline; filename*=UTF-8''{}", plain(file.offer.name.as_str()));
        let query = vec![("response-content-disposition", shown)];
        let url = self.sign("GET", &self.key(run, file), query, Vec::new(), now_ms, self.config.link_s);
        Link { url, expires_at_ms: now_ms + self.config.link_s * 1000 }
    }

    pub async fn arrived(&self, run: &RunId, file: &File, now_ms: u64) -> Result<bool, StorageError> {
        let url = self.sign("HEAD", &self.key(run, file), Vec::new(), Vec::new(), now_ms, CHECK_S);
        let reply = self.http.head(url).send().await.map_err(|_| StorageError::Network)?;
        match reply.status() {
            StatusCode::OK => {
                let length = reply.headers().get(CONTENT_LENGTH).and_then(|length| length.to_str().ok());
                Ok(length.and_then(|length| length.parse().ok()) == Some(file.offer.bytes))
            }
            StatusCode::NOT_FOUND => Ok(false),
            other => Err(StorageError::Refused(other.as_u16())),
        }
    }

    fn key(&self, run: &RunId, file: &File) -> String {
        let end = file.offer.name.extension().map(|end| format!(".{end}")).unwrap_or_default();
        format!("{}{run}/{}{end}", self.config.prefix, file.number)
    }

    fn sign(
        &self,
        method: &str,
        key: &str,
        query: Vec<(&str, String)>,
        mut headers: Vec<(&str, String)>,
        now_ms: u64,
        lasts_s: u64,
    ) -> String {
        let config = &self.config;
        let in_bucket = format!("/{}/{key}", config.bucket);
        let address = if config.bucket_in_path { in_bucket.clone() } else { format!("/{key}") };
        let (dialect, signed_path) = match config.kind {
            Kind::Oss => (OSS, &in_bucket),
            Kind::S3 => (S3, &address),
        };
        if config.kind == Kind::S3 {
            headers.push(("host", config.host.clone()));
        }
        let seconds = i64::try_from(now_ms / 1000).expect("几亿年内都放得下");
        let at = OffsetDateTime::from_unix_timestamp(seconds).expect("现在的时间写得出年月日");
        let who = Key { id: &config.key_id, secret: &config.key_secret, region: &config.region };
        let signed = dialect.query(&who, &Call { method, signed_path, query, headers, at, lasts_s });
        format!("{}{}?{signed}", config.origin, path(&address))
    }
}

fn content_type(name: &FileName) -> &'static str {
    match name.extension().as_deref().unwrap_or_default() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "md" => "text/markdown; charset=utf-8",
        "txt" | "csv" | "html" => "text/plain; charset=utf-8",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}
