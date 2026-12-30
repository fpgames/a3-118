use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex, PoisonError},
};

const LETTERS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const WAITING: usize = 20;
const TURNED_AWAY: usize = 200;
const FORGET_MS: u64 = 60_000;
const AWAY_MS: u64 = 24 * 60 * 60_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Knock {
    pub number: String,
    pub since_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unheard {
    TurnedAway,
    Crowded,
}

struct Heard {
    since_ms: u64,
    seen_at_ms: u64,
}

#[derive(Default)]
struct Porch {
    waiting: BTreeMap<String, Heard>,
    turned_away: BTreeMap<String, u64>,
}

#[derive(Clone, Default)]
pub(crate) struct Knocks(Arc<Mutex<Porch>>);

impl fmt::Debug for Knocks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("***")
    }
}

impl Knocks {
    fn with<T>(&self, now_ms: u64, act: impl FnOnce(&mut Porch) -> T) -> T {
        let mut porch = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        porch.waiting.retain(|_, heard| now_ms.saturating_sub(heard.seen_at_ms) < FORGET_MS);
        porch.turned_away.retain(|_, at_ms| now_ms.saturating_sub(*at_ms) < AWAY_MS);
        act(&mut porch)
    }

    pub fn hear(&self, key: &str, now_ms: u64) -> Result<String, Unheard> {
        self.with(now_ms, |porch| {
            if porch.turned_away.contains_key(key) {
                return Err(Unheard::TurnedAway);
            }
            if porch.waiting.len() >= WAITING && !porch.waiting.contains_key(key) {
                return Err(Unheard::Crowded);
            }
            let heard = Heard { since_ms: now_ms, seen_at_ms: now_ms };
            porch.waiting.entry(key.to_owned()).or_insert(heard).seen_at_ms = now_ms;
            Ok(number(key))
        })
    }

    pub fn waiting(&self, now_ms: u64) -> Vec<Knock> {
        self.with(now_ms, |porch| {
            let shown =
                |(key, heard): (&String, &Heard)| Knock { number: number(key), since_ms: heard.since_ms };
            let mut all: Vec<_> = porch.waiting.iter().map(shown).collect();
            all.sort_by_key(|knock| knock.since_ms);
            all
        })
    }

    pub fn key(&self, wanted: &str, now_ms: u64) -> Option<String> {
        self.with(now_ms, |porch| porch.waiting.keys().find(|key| number(key) == wanted).cloned())
    }

    pub fn let_in(&self, key: &str, now_ms: u64) {
        self.with(now_ms, |porch| porch.waiting.remove(key));
    }

    pub fn turn_away(&self, key: String, now_ms: u64) {
        self.with(now_ms, |porch| {
            porch.waiting.remove(&key);
            if porch.turned_away.len() >= TURNED_AWAY {
                let oldest = porch.turned_away.iter().min_by_key(|(_, at_ms)| **at_ms);
                if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                    porch.turned_away.remove(&oldest);
                }
            }
            porch.turned_away.insert(key, now_ms);
        });
    }
}

fn number(key: &str) -> String {
    let bits = key.chars().filter_map(|digit| digit.to_digit(16)).take(10);
    let mut bits = bits.fold(0_u64, |bits, digit| bits << 4 | u64::from(digit));
    let mut letters = Vec::new();
    for _ in 0..8 {
        let place = usize::try_from(bits % 32).expect("余数小于 32");
        letters.push(char::from(*LETTERS.get(place).expect("正好 32 个字")));
        bits /= 32;
    }
    letters.insert(4, '-');
    letters.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::{AWAY_MS, FORGET_MS, Knocks, Unheard, WAITING, number};
    use crate::fingerprint;

    #[test]
    fn a_stranger_keeps_one_number_until_it_stops_knocking() {
        let knocks = Knocks::default();
        let key = fingerprint("one");
        let shown = knocks.hear(&key, 5).unwrap();
        assert_eq!((shown.len(), shown.as_bytes()[4]), (9, b'-'));
        assert_eq!(knocks.hear(&key, FORGET_MS), Ok(shown.clone()));
        let waiting = knocks.waiting(FORGET_MS + 1);
        assert_eq!((waiting.len(), waiting[0].since_ms, &waiting[0].number), (1, 5, &shown));
        assert_eq!(knocks.key(&shown, FORGET_MS + 1), Some(key.clone()));
        assert_eq!(knocks.key("2222-2222", FORGET_MS + 1), None);
        assert_eq!(knocks.waiting(2 * FORGET_MS), []);
        assert_eq!(knocks.key(&shown, 2 * FORGET_MS), None);
        knocks.hear(&key, 0).unwrap();
        knocks.let_in(&key, 0);
        assert_eq!(knocks.waiting(0), []);
    }

    #[test]
    fn a_crowd_cannot_push_out_those_already_waiting() {
        let knocks = Knocks::default();
        let first = fingerprint("first");
        knocks.hear(&first, 0).unwrap();
        for count in 1..WAITING {
            knocks.hear(&fingerprint(&count.to_string()), 0).unwrap();
        }
        assert_eq!(knocks.hear(&fingerprint("late"), 1), Err(Unheard::Crowded));
        assert!(knocks.hear(&first, 1).is_ok());
        assert_eq!(knocks.waiting(1).len(), WAITING);
    }

    #[test]
    fn who_was_turned_away_is_not_shown_again_for_a_day() {
        let knocks = Knocks::default();
        let key = fingerprint("one");
        knocks.hear(&key, 0).unwrap();
        knocks.turn_away(key.clone(), 0);
        assert_eq!((knocks.waiting(0), knocks.hear(&key, 1)), (vec![], Err(Unheard::TurnedAway)));
        assert!(knocks.hear(&key, AWAY_MS).is_ok());
        for count in 0..300 {
            knocks.turn_away(fingerprint(&count.to_string()), 1);
        }
        assert!(knocks.0.lock().unwrap().turned_away.len() <= 200);
    }

    #[test]
    fn numbers_are_easy_to_read_and_differ() {
        let all: std::collections::BTreeSet<_> =
            (0..500).map(|count| number(&fingerprint(&count.to_string()))).collect();
        assert_eq!(all.len(), 500);
        assert!(all.iter().all(|number| !number.contains(['0', '1', 'I', 'O'])));
    }
}
