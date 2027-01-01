#![expect(clippy::unwrap_used, clippy::missing_panics_doc, reason = "只给测试用，出错就该立刻停下")]

mod bigs;
mod code;
mod database;
mod github;
mod machine;
mod oracle;

pub use database::Database;
pub use github::{BOT, Fault, GitHub, LOGIN, REPO, TOKEN, TOOL};
pub use machine::{Machine, Script, catalog, delivered};
pub use oracle::{Oracle, sure};
