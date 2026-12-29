use std::fmt::Write;

use hmac::{Hmac, KeyInit, Mac};
use regex::Regex;
use serde::{Serialize, de::DeserializeOwned};
use sha2::Sha256;
use subtle::ConstantTimeEq;

const FORMAT: &str = "a3-118 1";

#[derive(Clone)]
pub(crate) struct Seal {
    key: Vec<u8>,
    marks: Regex,
}

impl Seal {
    pub fn new(key: &str) -> Self {
        let marks = Regex::new(&format!(r"<!-- {FORMAT} (\{{[^\r\n]*\}}) ([0-9a-f]{{64}}) -->"));
        Self { key: key.as_bytes().to_vec(), marks: marks.expect("写在代码里的格式合规") }
    }

    pub fn close(&self, repo: u64, record: &impl Serialize) -> String {
        let text = serde_json::to_string(record).expect("这些类型都能写成 JSON");
        let text = text.replace('<', "\\u003c").replace('>', "\\u003e");
        let sign = self.sign(repo, &text);
        format!("<!-- {FORMAT} {text} {sign} -->")
    }

    pub fn open<T: DeserializeOwned>(&self, repo: u64, body: &str) -> Vec<T> {
        let signed = self.marks.captures_iter(body).filter_map(|mark| {
            let (_, [text, sign]) = mark.extract();
            let right: bool = self.sign(repo, text).as_bytes().ct_eq(sign.as_bytes()).into();
            right.then_some(text)
        });
        signed.filter_map(|text| serde_json::from_str(text).ok()).collect()
    }

    fn sign(&self, repo: u64, text: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC 的钥匙多长都行");
        mac.update(format!("{FORMAT}\n{repo}\n{text}").as_bytes());
        mac.finalize().into_bytes().iter().fold(String::new(), |mut hex, byte| {
            write!(hex, "{byte:02x}").expect("写进内存不会失败");
            hex
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::Seal;

    #[test]
    fn only_untouched_records_written_with_the_key_are_read() {
        let seal = Seal::new(&"k".repeat(32));
        let record = json!({ "want": "一行\n两行 --> <b>灯</b>", "order": 12 });
        let mark = seal.close(7, &record);
        assert_eq!(mark.matches("-->").count(), 1);
        let body = format!("看得见的内容\n\n{mark}\n别的\n{mark}");
        assert_eq!(seal.open::<Value>(7, &body), [record.clone(), record]);

        let none: [Value; 0] = [];
        assert_eq!(seal.open::<Value>(8, &mark), none);
        assert_eq!(Seal::new(&"x".repeat(32)).open::<Value>(7, &mark), none);
        assert_eq!(seal.open::<Value>(7, &mark.replace("12", "13")), none);
        let forged = format!("<!-- a3-118 1 {{\"order\":12}} {} -->", "0".repeat(64));
        assert_eq!(seal.open::<Value>(7, &forged), none);
    }
}
