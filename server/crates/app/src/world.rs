use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use a3_core::{CommandKey, OrderKey, RunId};

use crate::Pace;

const LETTERS: u32 = 36;
const FAIR_BYTES: u8 = 252;
const RANDOM_LETTERS: usize = 12;
const PACE: Pace = Pace {
    refresh: Duration::from_secs(60),
    checking: Duration::from_secs(15),
    first_wait: Duration::from_secs(1),
    longest_wait: Duration::from_secs(300),
    tick: Duration::from_secs(30),
};

pub struct World {
    pub now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    pub new_run: Box<dyn FnMut() -> RunId + Send>,
    pub pace: Pace,
    pub plugin: Option<(u32, u32, u32)>,
}

impl World {
    pub fn real() -> Self {
        let plugin = plugin_version(include_str!("../../../../plugin/ghost.json"));
        Self { now_ms: Arc::new(now_ms), new_run: Box::new(new_run), pace: PACE, plugin: Some(plugin) }
    }
}

fn plugin_version(card: &str) -> (u32, u32, u32) {
    let card: serde_json::Value = serde_json::from_str(card).expect("插件的身份卡必须是 JSON");
    let version = card.get("version").and_then(|version| version.as_str());
    version.and_then(a3_core::plugin_version).expect("插件的版本必须是三段数字")
}

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).expect("系统时间早于 1970 年，没法继续");
    u64::try_from(since.as_millis()).expect("毫秒数几亿年内都放得下")
}

fn new_run() -> RunId {
    RunId::parse(&random_after("run-")).expect("只用了合规的字符")
}

pub fn new_order_key() -> OrderKey {
    OrderKey::parse(&random_after("order-")).expect("只用了合规的字符")
}

pub fn new_command_key() -> CommandKey {
    CommandKey::parse(&random_after("cmd-")).expect("只用了合规的字符")
}

pub(crate) fn new_code() -> String {
    format!("a3m_{}", new_state())
}

pub fn new_state() -> String {
    [(); 4].map(|()| random_after("")).concat()
}

fn random_after(prefix: &str) -> String {
    let mut name = prefix.to_owned();
    let full = name.len() + RANDOM_LETTERS;
    while name.len() < full {
        let mut byte = [0_u8; 1];
        getrandom::fill(&mut byte).expect("系统给不出随机数，没法继续");
        let [byte] = byte;
        if byte < FAIR_BYTES {
            name.extend(char::from_digit(u32::from(byte) % LETTERS, LETTERS));
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::new_run;

    #[test]
    fn run_names_do_not_repeat() {
        let names: BTreeSet<_> = (0..2000).map(|_| new_run()).collect();
        assert_eq!(names.len(), 2000);
    }
}
