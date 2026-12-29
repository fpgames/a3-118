use std::fmt;

const LONGEST_LINK_MINUTES: u64 = 7 * 24 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("A3_FILES_KIND 只能写 oss 或 s3")]
    Kind,
    #[error("A3_FILES_ENDPOINT 要写成 https:// 开头的地址，后面不带路径")]
    Endpoint,
    #[error("A3_FILES_REGION 没写，或者格式不对")]
    Region,
    #[error("A3_FILES_BUCKET 没写，或者格式不对")]
    Bucket,
    #[error("A3_FILES_PREFIX 只能用字母、数字、连字符、下划线和斜杠")]
    Prefix,
    #[error("A3_FILES_KEY_ID 或 A3_FILES_KEY_SECRET 没写，或者带了空格")]
    Key,
    #[error("A3_FILES_LINK_MINUTES 要在 1 到 {LONGEST_LINK_MINUTES} 之间")]
    LinkMinutes,
}

#[derive(Clone, Default)]
pub struct Settings {
    pub kind: String,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub key_id: String,
    pub key_secret: String,
    pub link_minutes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Oss,
    S3,
}

#[derive(Clone)]
pub struct Config {
    pub(crate) kind: Kind,
    pub(crate) origin: String,
    pub(crate) host: String,
    pub(crate) bucket_in_path: bool,
    pub(crate) region: String,
    pub(crate) bucket: String,
    pub(crate) prefix: String,
    pub(crate) key_id: String,
    pub(crate) key_secret: String,
    pub(crate) link_s: u64,
}

impl fmt::Debug for Config {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?} {}/{}/{}", self.kind, self.origin, self.bucket, self.prefix)
    }
}

impl Config {
    pub fn parse(settings: Settings) -> Result<Self, ConfigError> {
        let Settings { kind, endpoint, region, bucket, prefix, key_id, key_secret, link_minutes } = settings;
        let kind = match kind.as_str() {
            "oss" => Kind::Oss,
            "s3" => Kind::S3,
            _ => return Err(ConfigError::Kind),
        };
        let part = |text: &str, extra: &[u8]| {
            text.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || extra.contains(&byte)
            })
        };
        if region.is_empty() || !part(&region, b"") {
            return Err(ConfigError::Region);
        }
        if !(3..=63).contains(&bucket.len()) || !part(&bucket, b".") {
            return Err(ConfigError::Bucket);
        }
        let prefix = prefix.trim_matches('/');
        let folder = |text: &str| {
            text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                && !text.is_empty()
        };
        if !prefix.split('/').all(folder) {
            return Err(ConfigError::Prefix);
        }
        let secret = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic());
        if !secret(&key_id) || !secret(&key_secret) {
            return Err(ConfigError::Key);
        }
        if !(1..=LONGEST_LINK_MINUTES).contains(&link_minutes) {
            return Err(ConfigError::LinkMinutes);
        }
        let own_endpoint = !endpoint.is_empty();
        let endpoint = match kind {
            _ if own_endpoint => endpoint,
            Kind::Oss => format!("https://oss-{region}.aliyuncs.com"),
            Kind::S3 => format!("https://s3.{region}.amazonaws.com"),
        };
        let (scheme, host) = endpoint.split_once("://").ok_or(ConfigError::Endpoint)?;
        let plain_host = !host.is_empty()
            && host.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-:".contains(&byte));
        if !matches!(scheme, "https" | "http") || !plain_host {
            return Err(ConfigError::Endpoint);
        }
        let bucket_in_path = kind == Kind::S3 && own_endpoint;
        let host = if bucket_in_path { host.to_owned() } else { format!("{bucket}.{host}") };
        Ok(Self {
            kind,
            origin: format!("{scheme}://{host}"),
            host,
            bucket_in_path,
            region,
            bucket,
            prefix: format!("{prefix}/"),
            key_id,
            key_secret,
            link_s: link_minutes * 60,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, ConfigError, Settings};

    fn settings() -> Settings {
        Settings {
            kind: "oss".to_owned(),
            region: "cn-shanghai".to_owned(),
            bucket: "my-factory".to_owned(),
            prefix: "a3-118/".to_owned(),
            key_id: "id".to_owned(),
            key_secret: "very-secret".to_owned(),
            link_minutes: 15,
            ..Settings::default()
        }
    }

    #[test]
    fn addresses_follow_the_provider() {
        let origin = |settings| Config::parse(settings).unwrap().origin;
        assert_eq!(origin(settings()), "https://my-factory.oss-cn-shanghai.aliyuncs.com");
        let s3 = Settings { kind: "s3".to_owned(), region: "us-east-1".to_owned(), ..settings() };
        assert_eq!(origin(s3.clone()), "https://my-factory.s3.us-east-1.amazonaws.com");
        let own = Settings { endpoint: "https://files.example.com:9000".to_owned(), ..s3 };
        assert_eq!(origin(own), "https://files.example.com:9000");
    }

    #[test]
    fn every_mistake_names_its_setting_and_secrets_are_not_printed() {
        assert!(!format!("{:?}", Config::parse(settings()).unwrap()).contains("secret"));
        let bad = |change: fn(&mut Settings)| {
            let mut settings = settings();
            change(&mut settings);
            Config::parse(settings).map(|_| ()).unwrap_err()
        };
        assert_eq!(bad(|it| it.kind = "ftp".to_owned()), ConfigError::Kind);
        assert_eq!(bad(|it| it.region = String::new()), ConfigError::Region);
        assert_eq!(bad(|it| it.bucket = "A/b".to_owned()), ConfigError::Bucket);
        assert_eq!(bad(|it| it.prefix = "../x".to_owned()), ConfigError::Prefix);
        assert_eq!(bad(|it| it.prefix = String::new()), ConfigError::Prefix);
        assert_eq!(bad(|it| it.key_secret = "a b".to_owned()), ConfigError::Key);
        assert_eq!(bad(|it| it.link_minutes = 0), ConfigError::LinkMinutes);
        assert_eq!(bad(|it| it.endpoint = "files.example.com".to_owned()), ConfigError::Endpoint);
        assert_eq!(bad(|it| it.endpoint = "https://a.example.com/x".to_owned()), ConfigError::Endpoint);
    }
}
