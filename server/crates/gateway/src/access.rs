use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, PoisonError, RwLock},
};

use a3_core::{MachineId, NameError, Person};
use axum::http::{HeaderMap, header::AUTHORIZATION};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const SHORTEST_SECRET: usize = 32;
const MADE_THERE: &str = "a3k_";
const MADE_LENGTH: usize = 64;

#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn parse(text: &str) -> Result<Self, AccessError> {
        let usable = text.len() >= SHORTEST_SECRET && text.bytes().all(|byte| byte.is_ascii_graphic());
        if usable { Ok(Self(text.to_owned())) } else { Err(AccessError::WeakSecret) }
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }

    fn matches(&self, given: &str) -> bool {
        self.0.as_bytes().ct_eq(given.as_bytes()).into()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("***")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AccessError {
    #[error("口令至少要 {SHORTEST_SECRET} 个字符，不能有空格")]
    WeakSecret,
    #[error("机器要写成「名字=口令」，多台用逗号隔开")]
    BadMachine,
    #[error("机器名重复")]
    RepeatedMachine,
    #[error("两个身份用了同一个口令")]
    SharedSecret,
    #[error(transparent)]
    Name(#[from] NameError),
}

pub fn fingerprint(code: &str) -> String {
    Sha256::digest(code.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().concat()
}

#[derive(Clone, Default)]
pub struct Keys(Arc<RwLock<BTreeMap<MachineId, String>>>);

impl fmt::Debug for Keys {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("***")
    }
}

impl Keys {
    pub fn replace(&self, all: BTreeMap<MachineId, String>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = all;
    }

    pub fn give(&self, machine: MachineId, code: &str) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).insert(machine, fingerprint(code));
    }

    pub fn admit(&self, machine: MachineId, key: String) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).insert(machine, key);
    }

    pub fn revoke(&self, machine: &MachineId) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).remove(machine);
    }

    pub(crate) fn key(&self, machine: &MachineId) -> Option<String> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).get(machine).cloned()
    }

    pub(crate) fn all(&self) -> BTreeMap<MachineId, String> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn holder(&self, code: &str) -> Option<MachineId> {
        let given = fingerprint(code);
        let keys = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let holder = keys.iter().find(|(_, key)| key.as_bytes().ct_eq(given.as_bytes()).into());
        holder.map(|(machine, _)| machine.clone())
    }
}

#[derive(Debug, Clone)]
pub struct Access {
    admin: Secret,
    machines: Vec<(MachineId, Secret)>,
    keys: Keys,
    owners: Vec<Person>,
}

impl Access {
    pub fn parse(admin: &str, machines: &str) -> Result<Self, AccessError> {
        let admin = Secret::parse(admin)?;
        let mut known: Vec<(MachineId, Secret)> = Vec::new();
        for entry in machines.split(',').map(str::trim).filter(|entry| !entry.is_empty()) {
            let (name, secret) = entry.split_once('=').ok_or(AccessError::BadMachine)?;
            let (name, secret) = (MachineId::parse(name)?, Secret::parse(secret)?);
            if known.iter().any(|(other, _)| other == &name) {
                return Err(AccessError::RepeatedMachine);
            }
            let shared = known.iter().map(|(_, other)| other).chain([&admin]);
            if shared.into_iter().any(|other| other.matches(secret.reveal())) {
                return Err(AccessError::SharedSecret);
            }
            known.push((name, secret));
        }
        let keys = Keys::default();
        for (name, secret) in &known {
            keys.give(name.clone(), secret.reveal());
        }
        Ok(Self { admin, machines: known, keys, owners: Vec::new() })
    }

    pub fn owned_by(self, names: &str) -> Result<Self, AccessError> {
        let names = names.split(',').map(str::trim).filter(|name| !name.is_empty());
        Ok(Self { owners: names.map(Person::parse).collect::<Result<_, _>>()?, ..self })
    }

    pub(crate) fn has_owners(&self) -> bool {
        !self.owners.is_empty()
    }

    pub(crate) fn is_owner(&self, person: &Person) -> bool {
        self.owners.iter().any(|owner| owner.as_str().eq_ignore_ascii_case(person.as_str()))
    }

    pub fn keys(&self) -> Keys {
        self.keys.clone()
    }

    pub fn fingerprints(&self) -> Vec<(MachineId, String)> {
        self.machines.iter().map(|(name, secret)| (name.clone(), fingerprint(secret.reveal()))).collect()
    }

    pub fn machines(&self) -> impl Iterator<Item = &MachineId> {
        self.machines.iter().map(|(name, _)| name)
    }

    pub fn secrets(&self) -> impl Iterator<Item = &str> {
        self.machines.iter().map(|(_, secret)| secret).chain([&self.admin]).map(Secret::reveal)
    }

    pub(crate) fn admin(&self) -> &Secret {
        &self.admin
    }

    pub(crate) fn has_bearer(headers: &HeaderMap) -> bool {
        bearer(headers).is_some()
    }

    pub(crate) fn is_admin(&self, headers: &HeaderMap) -> bool {
        bearer(headers).is_some_and(|given| self.admin.matches(given))
    }

    pub(crate) fn machine(&self, headers: &HeaderMap) -> Option<MachineId> {
        self.keys.holder(bearer(headers)?)
    }

    pub(crate) fn stranger(&self, headers: &HeaderMap) -> Option<String> {
        let made = bearer(headers)?;
        let random = made.strip_prefix(MADE_THERE)?;
        let usable = random.len() == MADE_LENGTH && random.bytes().all(|byte| byte.is_ascii_hexdigit());
        (usable && self.keys.holder(made).is_none()).then(|| fingerprint(made))
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}

#[cfg(test)]
mod tests {
    use a3_core::MachineId;
    use axum::http::{HeaderMap, HeaderValue, header::AUTHORIZATION};

    use super::{Access, AccessError, Secret, fingerprint};

    #[test]
    fn a_code_works_from_the_moment_it_is_given_until_it_is_taken_back() {
        let old = "b".repeat(32);
        let access = Access::parse(&"a".repeat(32), &format!("mac-7={old}")).unwrap();
        let who = |code: &str| {
            let bearer = HeaderValue::from_str(&format!("Bearer {code}")).unwrap();
            access.machine(&HeaderMap::from_iter([(AUTHORIZATION, bearer)])).map(|name| name.to_string())
        };
        let (mac, win) = (MachineId::parse("mac-7").unwrap(), MachineId::parse("win-1").unwrap());
        assert_eq!((who(&old).as_deref(), who("new-code")), (Some("mac-7"), None));
        access.keys().give(mac, "new-code");
        assert_eq!((who(&old), who("new-code").as_deref()), (None, Some("mac-7")));
        access.keys().replace([(win.clone(), fingerprint("other"))].into());
        assert_eq!((who("new-code"), who("other").as_deref()), (None, Some("win-1")));
        access.keys().revoke(&win);
        assert_eq!(who("other"), None);
        assert_eq!(who(&fingerprint("other")), None);
    }

    #[test]
    fn secrets_are_long_unique_and_never_printed() {
        let (admin, mac, win) = ("a".repeat(32), "b".repeat(32), "c".repeat(32));
        let access = Access::parse(&admin, &format!("mac={mac}, win={win}")).unwrap();
        assert_eq!(access.machines().count(), 2);
        let printed = format!("{access:?}");
        for secret in [&admin, &mac, &win] {
            assert!(!printed.contains(secret.as_str()));
        }
        let refused = |machines: &str| Access::parse(&admin, machines).map(|_| ()).unwrap_err();
        assert_eq!(refused("mac=short"), AccessError::WeakSecret);
        assert_eq!(refused("mac"), AccessError::BadMachine);
        assert_eq!(refused(&format!("mac={mac},mac={win}")), AccessError::RepeatedMachine);
        assert_eq!(refused(&format!("mac={mac},win={mac}")), AccessError::SharedSecret);
        assert_eq!(refused(&format!("mac={admin}")), AccessError::SharedSecret);
        assert!(Secret::parse(&format!("{admin} ")).is_err());
    }
}
