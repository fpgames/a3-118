use std::fmt;

use a3_core::{MachineId, NameError};
use axum::http::{HeaderMap, header::AUTHORIZATION};
use subtle::ConstantTimeEq;

const SHORTEST_SECRET: usize = 32;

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

#[derive(Debug, Clone)]
pub struct Access {
    admin: Secret,
    machines: Vec<(MachineId, Secret)>,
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
        Ok(Self { admin, machines: known })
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
        let given = bearer(headers)?;
        self.machines.iter().find(|(_, secret)| secret.matches(given)).map(|(name, _)| name.clone())
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}

#[cfg(test)]
mod tests {
    use super::{Access, AccessError, Secret};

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
