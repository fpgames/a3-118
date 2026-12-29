use std::fmt::Write as _;

use hmac::{Hmac, KeyInit, Mac};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, macros::format_description};

const PLAIN: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
const PATH: &AsciiSet = &PLAIN.remove(b'/');

pub(crate) struct Dialect {
    algorithm: &'static str,
    key_prefix: &'static str,
    ending: &'static str,
    service: &'static str,
    parameter: &'static str,
    names_headers: bool,
}

pub(crate) const OSS: Dialect = Dialect {
    algorithm: "OSS4-HMAC-SHA256",
    key_prefix: "aliyun_v4",
    ending: "aliyun_v4_request",
    service: "oss",
    parameter: "x-oss-",
    names_headers: false,
};

pub(crate) const S3: Dialect = Dialect {
    algorithm: "AWS4-HMAC-SHA256",
    key_prefix: "AWS4",
    ending: "aws4_request",
    service: "s3",
    parameter: "X-Amz-",
    names_headers: true,
};

pub(crate) struct Key<'a> {
    pub id: &'a str,
    pub secret: &'a str,
    pub region: &'a str,
}

pub(crate) struct Call<'a> {
    pub method: &'a str,
    pub signed_path: &'a str,
    pub query: Vec<(&'a str, String)>,
    pub headers: Vec<(&'a str, String)>,
    pub at: OffsetDateTime,
    pub lasts_s: u64,
}

impl Dialect {
    pub(crate) fn query(&self, key: &Key<'_>, call: &Call<'_>) -> String {
        let at = call
            .at
            .format(format_description!("[year][month][day]T[hour][minute][second]Z"))
            .expect("年月日时分秒总能写出来");
        let day = at.chars().take(8).collect::<String>();
        let scope = format!("{day}/{}/{}/{}", key.region, self.service, self.ending);
        let name = |end: &str| format!("{}{end}", self.parameter);
        let case = |upper: &str| if self.names_headers { upper.to_owned() } else { upper.to_lowercase() };

        let mut headers: Vec<_> =
            call.headers.iter().map(|(name, value)| (name.to_lowercase(), value.trim())).collect();
        headers.sort();
        let signed = headers.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(";");

        let mut query: Vec<(String, String)> =
            call.query.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
        if self.names_headers {
            query.push((name("Algorithm"), self.algorithm.to_owned()));
            query.push((name("SignedHeaders"), signed.clone()));
        } else {
            query.push((name("signature-version"), self.algorithm.to_owned()));
        }
        query.push((name(&case("Credential")), format!("{}/{scope}", key.id)));
        query.push((name(&case("Date")), at.clone()));
        query.push((name(&case("Expires")), call.lasts_s.to_string()));
        let mut query: Vec<_> = query.iter().map(|(name, value)| (plain(name), plain(value))).collect();
        query.sort();
        let query = query.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("&");

        let mut lines = String::new();
        for (name, value) in &headers {
            writeln!(lines, "{name}:{value}").expect("写进内存不会失败");
        }
        let signed = if self.names_headers { signed.as_str() } else { "" };
        let request = format!(
            "{}\n{}\n{query}\n{lines}\n{signed}\nUNSIGNED-PAYLOAD",
            call.method,
            path(call.signed_path)
        );
        let text = format!("{}\n{at}\n{scope}\n{}", self.algorithm, hex(&Sha256::digest(request.as_bytes())));
        let first = format!("{}{}", self.key_prefix, key.secret).into_bytes();
        let last = [day.as_str(), key.region, self.service, self.ending]
            .iter()
            .fold(first, |key, part| mac(&key, part.as_bytes()));
        let signature = hex(&mac(&last, text.as_bytes()));
        format!("{query}&{}={signature}", name(&case("Signature")))
    }
}

pub(crate) fn plain(text: &str) -> String {
    utf8_percent_encode(text, PLAIN).to_string()
}

pub(crate) fn path(text: &str) -> String {
    utf8_percent_encode(text, PATH).to_string()
}

fn mac(key: &[u8], text: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("这种算法接受任何长度的密钥");
    mac.update(text);
    mac.finalize().into_bytes().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").expect("写进内存不会失败");
        text
    })
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::{Call, Key, OSS, S3};

    #[test]
    fn s3_matches_the_example_published_by_aws() {
        let key = Key {
            id: "AKIAIOSFODNN7EXAMPLE",
            secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            region: "us-east-1",
        };
        let call = Call {
            method: "GET",
            signed_path: "/test.txt",
            query: vec![],
            headers: vec![("host", "examplebucket.s3.amazonaws.com".to_owned())],
            at: datetime!(2013-05-24 00:00 UTC),
            lasts_s: 86_400,
        };
        assert_eq!(
            S3.query(&key, &call),
            "X-Amz-Algorithm=AWS4-HMAC-SHA256\
             &X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request\
             &X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host\
             &X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
        );
    }

    #[test]
    fn oss_matches_a_request_the_real_service_accepted() {
        let key = Key { id: "id", secret: "secret", region: "cn-shanghai" };
        let call = Call {
            method: "PUT",
            signed_path: "/bucket/a3-118/说明 1.md",
            query: vec![],
            headers: vec![
                ("x-oss-forbid-overwrite", "true".to_owned()),
                ("Content-MD5", "1B2M2Y8AsgTpgAmY7PhCfg==".to_owned()),
                ("Content-Type", "text/markdown".to_owned()),
            ],
            at: datetime!(2026-01-02 03:04:05 UTC),
            lasts_s: 900,
        };
        let query = OSS.query(&key, &call);
        assert!(
            query.ends_with(
                "&x-oss-signature=85606430205d519190252348907a55776a95e9cb4952d3b450f65214dbb78457"
            ),
            "{query}"
        );
    }
}
