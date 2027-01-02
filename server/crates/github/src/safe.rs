use std::{fmt, sync::Arc};

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

#[derive(Clone)]
pub struct Safe(Arc<RandomizedNonceKey>);

impl fmt::Debug for Safe {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Safe")
    }
}

impl Safe {
    pub fn new(sign_key: &str, purpose: &str) -> Self {
        let lock = RandomizedNonceKey::new(&AES_256_GCM, &derived(sign_key, purpose));
        Self(Arc::new(lock.expect("HMAC-SHA256 的结果正好是 AES-256 要的长度")))
    }

    pub fn close(&self, place: &str, mut text: Vec<u8>) -> String {
        let nonce = self.0.seal_in_place_append_tag(Aad::from(place), &mut text);
        let nonce = nonce.expect("内容远没到 AES-GCM 的上限");
        BASE64_STANDARD.encode([&nonce.as_ref()[..], &text].concat())
    }

    pub fn open(&self, place: &str, sealed: &str) -> Option<Vec<u8>> {
        let mut all = BASE64_STANDARD.decode(sealed).ok()?;
        let mut text = all.split_off(NONCE_LEN.min(all.len()));
        let nonce = Nonce::try_assume_unique_for_key(&all).ok()?;
        self.0.open_in_place(nonce, Aad::from(place), &mut text).ok().map(|text| text.to_vec())
    }
}

pub fn derive(sign_key: &str, purpose: &str) -> String {
    derived(sign_key, purpose).iter().fold(String::new(), |hex, byte| format!("{hex}{byte:02x}"))
}

fn derived(sign_key: &str, purpose: &str) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(sign_key.as_bytes()).expect("HMAC 的钥匙多长都行");
    mac.update(format!("a3-118 {purpose}").as_bytes());
    mac.finalize().into_bytes().into()
}

#[cfg(test)]
mod tests {
    use super::{Safe, derive};

    #[test]
    fn only_the_same_key_purpose_and_place_open_it() {
        let safe = Safe::new("one", "settings");
        let sealed = safe.close("1", b"secret".to_vec());
        assert!(!sealed.contains("secret"));
        assert_ne!(sealed, safe.close("1", b"secret".to_vec()));
        assert_eq!(safe.open("1", &sealed).as_deref(), Some(&b"secret"[..]));
        assert_eq!(safe.open("2", &sealed), None, "不能搬到另一轮去");
        for other in [Safe::new("two", "settings"), Safe::new("one", "people")] {
            assert_eq!(other.open("1", &sealed), None);
        }
        assert_eq!(safe.open("1", "AAAA"), None);
        assert_ne!(derive("one", "host"), derive("two", "host"));
    }
}
