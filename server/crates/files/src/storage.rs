use std::{error::Error, time::Duration};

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
const TRIED: &str = "ok";

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("连不上产物存储：{0}")]
    Network(String),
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

impl From<reqwest::Error> for StorageError {
    fn from(error: reqwest::Error) -> Self {
        let error = error.without_url();
        let mut reason = error.to_string();
        let mut cause = error.source();
        while let Some(inner) = cause {
            reason = format!("{reason}，{inner}");
            cause = inner.source();
        }
        Self::Network(reason)
    }
}

impl Storage {
    pub fn new(config: Config) -> Result<Self, StorageError> {
        Ok(Self { config, http: reqwest::Client::builder().timeout(TIMEOUT).build()? })
    }

    pub fn origin(&self) -> &str {
        &self.config.origin
    }

    pub async fn probe(&self, now_ms: u64) -> Result<(), StorageError> {
        self.size(&format!("{}probe", self.config.prefix), now_ms).await.map(|_| ())
    }

    pub async fn try_out(&self, now_ms: u64) -> Result<(), StorageError> {
        let key = format!("{}tried", self.config.prefix);
        let url = self.sign("PUT", &key, Vec::new(), Vec::new(), now_ms, CHECK_S);
        let status = self.http.put(url).body(TRIED).send().await?.status();
        if !status.is_success() {
            return Err(StorageError::Refused(status.as_u16()));
        }
        match self.size(&key, now_ms).await? {
            Some(size) if size == u64::try_from(TRIED.len()).unwrap_or_default() => Ok(()),
            _ => Err(StorageError::Refused(StatusCode::NOT_FOUND.as_u16())),
        }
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
        Ok(self.size(&self.key(run, file), now_ms).await? == Some(file.offer.bytes))
    }

    async fn size(&self, key: &str, now_ms: u64) -> Result<Option<u64>, StorageError> {
        let url = self.sign("HEAD", key, Vec::new(), Vec::new(), now_ms, CHECK_S);
        let reply = self.http.head(url).send().await?;
        match reply.status() {
            StatusCode::OK => {
                let length = reply.headers().get(CONTENT_LENGTH).and_then(|length| length.to_str().ok());
                Ok(length.and_then(|length| length.parse().ok()))
            }
            StatusCode::NOT_FOUND => Ok(None),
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::{io::AsyncReadExt, net::TcpListener, time::timeout};

    use super::{Storage, StorageError};
    use crate::{Config, Settings};

    const TLS_HANDSHAKE: u8 = 0x16;

    #[tokio::test]
    async fn the_storage_is_reached_over_https_and_problems_do_not_leak_the_link() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let settings = Settings {
            kind: "s3".to_owned(),
            endpoint: format!("https://{}", listener.local_addr().unwrap()),
            region: "auto".to_owned(),
            bucket: "my-factory".to_owned(),
            prefix: "a3-118".to_owned(),
            key_id: "id".to_owned(),
            key_secret: "secret".to_owned(),
            link_minutes: 15,
        };
        let storage = Storage::new(Config::parse(settings).unwrap()).unwrap();
        let first = async {
            let (mut line, _) = listener.accept().await.unwrap();
            line.read_u8().await.unwrap()
        };
        let both = async { tokio::join!(first, storage.probe(1_700_000_000_000)) };
        let (first, probed) = timeout(Duration::from_secs(5), both).await.expect("没有发起 HTTPS 连接");
        assert_eq!(first, TLS_HANDSHAKE);
        let Err(StorageError::Network(reason)) = probed else { panic!("应该连不上") };
        assert!(!reason.contains("Signature") && !reason.contains("my-factory"), "{reason}");
    }
}
