use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use a3_core::{Person, RepoId};
use axum::http::{HeaderMap, HeaderValue, header::COOKIE};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::{Faces, Secret, Standing, code::CodeSource};

type Known = BTreeMap<(Person, RepoId), (Standing, u64)>;

const PASS: &str = "a3_pass";
const STATE: &str = "a3_state";
const INSTALL: &str = "a3_install";
const PASS_MS: u64 = 30 * 24 * 60 * 60 * 1000;
const STATE_MS: u64 = 10 * 60 * 1000;
const INSTALL_MS: u64 = 24 * 60 * 60 * 1000;
const ROLE_MS: u64 = 5 * 60 * 1000;

pub struct Surroundings {
    pub now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    pub random: Arc<dyn Fn() -> String + Send + Sync>,
    pub web: Option<PathBuf>,
    pub files: Option<String>,
    pub code: Option<CodeSource>,
    pub round: u64,
    pub faces: Option<Faces>,
}

#[derive(Clone)]
pub(crate) struct Passes {
    key: Vec<u8>,
    round: u64,
    roles: Arc<Mutex<Known>>,
}

impl Passes {
    pub fn new(secret: &Secret, round: u64) -> Self {
        Self { key: secret.reveal().as_bytes().to_vec(), round, roles: Arc::default() }
    }

    pub fn let_install(&self, now_ms: u64) -> HeaderValue {
        cookie(INSTALL, &self.close("install", INSTALL, now_ms + INSTALL_MS), INSTALL_MS)
    }

    pub fn may_install(&self, headers: &HeaderMap, now_ms: u64) -> bool {
        read(headers, INSTALL).and_then(|text| self.open("install", &text, now_ms)).is_some()
    }

    pub fn git_key(&self, fingerprint: &str) -> String {
        format!("a3g_{}", self.sign("git", fingerprint, 0))
    }

    pub fn issue(&self, person: &Person, now_ms: u64) -> HeaderValue {
        cookie(PASS, &self.close("pass", person.as_str(), now_ms + PASS_MS), PASS_MS)
    }

    pub fn person(&self, headers: &HeaderMap, now_ms: u64) -> Option<Person> {
        Person::parse(&self.open("pass", &read(headers, PASS)?, now_ms)?).ok()
    }

    pub fn remember(&self, state: &str, now_ms: u64) -> HeaderValue {
        cookie(STATE, &self.close("state", state, now_ms + STATE_MS), STATE_MS)
    }

    pub fn expects(&self, headers: &HeaderMap, state: &str, now_ms: u64) -> bool {
        let known = read(headers, STATE).and_then(|text| self.open("state", &text, now_ms));
        known.is_some_and(|known| known.as_bytes().ct_eq(state.as_bytes()).into())
    }

    pub fn role(&self, person: &Person, repo: &RepoId, now_ms: u64) -> Option<Standing> {
        let roles = self.roles.lock().unwrap_or_else(PoisonError::into_inner);
        roles
            .get(&(person.clone(), repo.clone()))
            .filter(|(_, until_ms)| now_ms < *until_ms)
            .map(|(role, _)| *role)
    }

    pub fn learn(&self, person: &Person, repo: &RepoId, role: Standing, now_ms: u64) {
        let mut roles = self.roles.lock().unwrap_or_else(PoisonError::into_inner);
        roles.retain(|_, (_, until_ms)| now_ms < *until_ms);
        roles.insert((person.clone(), repo.clone()), (role, now_ms + ROLE_MS));
    }

    fn close(&self, what: &str, text: &str, until_ms: u64) -> String {
        format!("{text}.{until_ms}.{}", self.sign(what, text, until_ms))
    }

    fn open(&self, what: &str, closed: &str, now_ms: u64) -> Option<String> {
        let (rest, sign) = closed.rsplit_once('.')?;
        let (text, until) = rest.rsplit_once('.')?;
        let until_ms: u64 = until.parse().ok()?;
        let right: bool = self.sign(what, text, until_ms).as_bytes().ct_eq(sign.as_bytes()).into();
        (right && now_ms < until_ms).then(|| text.to_owned())
    }

    fn sign(&self, what: &str, text: &str, until_ms: u64) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC 的钥匙多长都行");
        let round = if self.round > 1 { format!("round {}\n", self.round) } else { String::new() };
        mac.update(format!("a3-118 {what}\n{round}{text}\n{until_ms}").as_bytes());
        mac.finalize().into_bytes().iter().fold(String::new(), |hex, byte| format!("{hex}{byte:02x}"))
    }
}

pub(crate) fn forget() -> HeaderValue {
    cookie(PASS, "", 0)
}

fn cookie(name: &str, value: &str, lasts_ms: u64) -> HeaderValue {
    let text = format!("{name}={value}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax", lasts_ms / 1000);
    HeaderValue::from_str(&text).expect("用户名、数字和十六进制都能放进请求头")
}

fn read(headers: &HeaderMap, name: &str) -> Option<String> {
    let all = headers.get_all(COOKIE).into_iter().filter_map(|value| value.to_str().ok());
    let mut pairs = all.flat_map(|line| line.split(';')).filter_map(|pair| pair.trim().split_once('='));
    pairs.find(|(known, _)| *known == name).map(|(_, value)| value.to_owned())
}

#[cfg(test)]
mod tests {
    use a3_core::{Person, RepoId};
    use axum::http::{HeaderMap, HeaderValue, header::COOKIE};

    use super::{PASS_MS, Passes, ROLE_MS};
    use crate::{Secret, Standing};

    fn carry(cookie: &HeaderValue) -> HeaderMap {
        let pair = cookie.to_str().unwrap().split(';').next().unwrap().to_owned();
        HeaderMap::from_iter([(COOKIE, HeaderValue::from_str(&format!("other=1; {pair}")).unwrap())])
    }

    #[test]
    fn a_pass_cannot_be_made_up_changed_or_used_too_long() {
        let passes = Passes::new(&Secret::parse(&"a".repeat(40)).unwrap(), 1);
        let someone = Person::parse("some-one").unwrap();
        let pass = passes.issue(&someone, 1000);
        assert!(pass.to_str().unwrap().contains("HttpOnly; Secure; SameSite=Lax"));
        assert_eq!(passes.person(&carry(&pass), 1000), Some(someone.clone()));
        assert_eq!(passes.person(&carry(&pass), 1000 + PASS_MS), None);
        let changed = HeaderValue::from_str(&pass.to_str().unwrap().replace("some-one", "admin-1")).unwrap();
        assert_eq!(passes.person(&carry(&changed), 1000), None);
        for (key, round) in [("b", 1), ("a", 2)] {
            let other = Passes::new(&Secret::parse(&key.repeat(40)).unwrap(), round);
            assert_eq!(other.person(&carry(&pass), 1000), None, "换了钥匙或者重置过，都要重新登录");
        }
        let entered = passes.let_install(1000);
        assert!(passes.may_install(&carry(&entered), 1000) && !passes.may_install(&carry(&pass), 1000));
        let state = passes.remember("abc", 1000);
        assert!(passes.expects(&carry(&state), "abc", 1000) && !passes.expects(&carry(&state), "abd", 1000));
        assert!(!passes.expects(&carry(&pass), "some-one", 1000));
        let (game, tool) = (RepoId::parse("a/game").unwrap(), RepoId::parse("a/tool").unwrap());
        passes.learn(&someone, &game, Standing::Writer, 1000);
        assert_eq!(passes.role(&someone, &game, 999 + ROLE_MS), Some(Standing::Writer));
        assert_eq!(passes.role(&someone, &game, 1000 + ROLE_MS), None);
        assert_eq!(passes.role(&someone, &tool, 1000), None, "一个项目的权限不带到另一个");
    }
}
