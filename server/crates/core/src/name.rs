use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("机器名只能用小写字母、数字和连字符，最多 32 个字")]
    Machine,
    #[error("执行编号的格式不对")]
    Run,
    #[error("会话编号的格式不对")]
    Session,
    #[error("下单编号的格式不对")]
    Order,
    #[error("节点和流水线的编号只能用小写字母、数字和连字符，最多 32 个字")]
    Step,
    #[error("操作编号的格式不对")]
    Command,
    #[error("GitHub 用户名的格式不对")]
    Person,
    #[error("项目要写成「主人/仓库」")]
    Repo,
    #[error("文件名不能带文件夹、引号和换行，不能以点开头，最多 200 字节")]
    File,
    #[error("md5 要写成 32 位十六进制")]
    Md5,
}

macro_rules! name {
    ($type:ident, $error:ident, $valid:expr) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $type(String);

        impl TryFrom<String> for $type {
            type Error = NameError;

            fn try_from(text: String) -> Result<Self, NameError> {
                Self::parse(&text)
            }
        }

        impl From<$type> for String {
            fn from(name: $type) -> Self {
                name.0
            }
        }

        impl $type {
            pub fn parse(text: &str) -> Result<Self, NameError> {
                let valid: fn(&str) -> bool = $valid;
                if valid(text) { Ok(Self(text.to_owned())) } else { Err(NameError::$error) }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $type {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    };
}

fn is_short_name(text: &str) -> bool {
    (1..=32).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn is_random_after(prefix: &str, text: &str) -> bool {
    text.strip_prefix(prefix).is_some_and(|rest| {
        rest.len() == 12 && rest.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
}

name!(MachineId, Machine, is_short_name);
name!(StepId, Step, is_short_name);
name!(RunId, Run, |text| is_random_after("run-", text));
name!(PipelineId, Step, is_short_name);
name!(OrderKey, Order, |text| is_random_after("order-", text));
name!(CommandKey, Command, |text| is_random_after("cmd-", text));
name!(Person, Person, |text| {
    (1..=64).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_[]".contains(&byte))
});
name!(RepoId, Repo, |text| {
    let part = |text: &str| {
        (1..=100).contains(&text.len())
            && !text.starts_with('.')
            && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    text.split_once('/').is_some_and(|(owner, name)| part(owner) && part(name))
});
name!(SessionId, Session, |text| {
    (1..=128).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':' | b'.'))
});

impl RepoId {
    pub fn is_same(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }

    pub fn name(&self) -> &str {
        self.0.split_once('/').map_or("", |(_, name)| name)
    }
}

#[cfg(test)]
mod tests {
    use super::{MachineId, OrderKey, RepoId, RunId, SessionId};

    #[test]
    fn names_only_accept_their_own_shape() {
        for good in ["mac", "mac-1", "0"] {
            assert!(MachineId::parse(good).is_ok(), "{good}");
        }
        for bad in ["", "Mac", "mac 1", "mac/1", &"a".repeat(33)] {
            assert!(MachineId::parse(bad).is_err(), "{bad}");
        }
        assert!(RunId::parse("run-7f3k9qabcdef").is_ok());
        for bad in ["7f3k9qabcdef", "run-7f3k9q", "run-7F3K9QABCDEF", "run-7f3k9qabcde/"] {
            assert!(RunId::parse(bad).is_err(), "{bad}");
        }
        assert!(OrderKey::parse("order-7f3k9qabcdef").is_ok());
        assert!(OrderKey::parse("run-7f3k9qabcdef").is_err());
        assert!(SessionId::parse("1e2f-44_a:b.c").is_ok());
        assert_eq!(RepoId::parse("some-one/my.game").unwrap().name(), "my.game");
        for bad in ["", "game", "a/b/c", "a/..", "a b/c", "/game", "someone/"] {
            assert!(RepoId::parse(bad).is_err(), "{bad}");
        }
        for bad in ["", "a b", "a\nb", &"a".repeat(129)] {
            assert!(SessionId::parse(bad).is_err(), "{bad}");
        }
    }
}
