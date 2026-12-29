use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("机器名只能用小写字母、数字和连字符，最多 32 个字")]
    Machine,
    #[error("执行编号的格式不对")]
    Run,
    #[error("会话编号的格式不对")]
    Session,
    #[error("文件名不能带文件夹、引号和换行，不能以点开头，最多 200 字节")]
    File,
    #[error("md5 要写成 32 位十六进制")]
    Md5,
}

macro_rules! name {
    ($type:ident, $error:ident, $valid:expr) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $type(String);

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

name!(MachineId, Machine, |text| {
    (1..=32).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
});
name!(RunId, Run, |text| {
    text.strip_prefix("run-").is_some_and(|rest| {
        rest.len() == 12 && rest.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
});
name!(SessionId, Session, |text| {
    (1..=128).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':' | b'.'))
});

#[cfg(test)]
mod tests {
    use super::{MachineId, RunId, SessionId};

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
        assert!(SessionId::parse("1e2f-44_a:b.c").is_ok());
        for bad in ["", "a b", "a\nb", &"a".repeat(129)] {
            assert!(SessionId::parse(bad).is_err(), "{bad}");
        }
    }
}
