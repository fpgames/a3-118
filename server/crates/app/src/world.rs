use std::time::{SystemTime, UNIX_EPOCH};

use a3_core::RunId;

const LETTERS: u32 = 36;
const FAIR_BYTES: u8 = 252;
const RUN_LETTERS: usize = 12;

pub struct World {
    pub now_ms: Box<dyn FnMut() -> u64 + Send>,
    pub new_run: Box<dyn FnMut() -> RunId + Send>,
}

impl World {
    pub fn real() -> Self {
        Self { now_ms: Box::new(now_ms), new_run: Box::new(new_run) }
    }
}

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).expect("系统时间早于 1970 年，没法继续");
    u64::try_from(since.as_millis()).expect("毫秒数几亿年内都放得下")
}

fn new_run() -> RunId {
    let mut name = "run-".to_owned();
    let full = name.len() + RUN_LETTERS;
    while name.len() < full {
        let mut byte = [0_u8; 1];
        getrandom::fill(&mut byte).expect("系统给不出随机数，没法继续");
        let [byte] = byte;
        if byte < FAIR_BYTES {
            name.extend(char::from_digit(u32::from(byte) % LETTERS, LETTERS));
        }
    }
    RunId::parse(&name).expect("上面只用了合规的字符")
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
