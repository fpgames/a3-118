use a3_gateway::Hitch;
use aws_lc_rs::hmac::{HMAC_SHA1_FOR_LEGACY_USE_ONLY, Key, sign};

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const SECRET_BYTES: usize = 20;
const STEP_MS: u64 = 30_000;
const DRIFT: u64 = 1;
const MINUTE_MS: u64 = 60_000;

pub(crate) fn fresh_secret() -> String {
    let mut bytes = [0_u8; SECRET_BYTES];
    getrandom::fill(&mut bytes).expect("系统给不出随机数，没法继续");
    written(&bytes)
}

pub(crate) fn link(secret: &str, person: &str) -> String {
    format!("otpauth://totp/A3-118:{person}?secret={secret}&issuer=A3-118")
}

pub(crate) fn matching(secret: &str, given: &str, now_ms: u64) -> Option<u64> {
    let given: String = given.chars().filter(|one| !one.is_whitespace()).collect();
    let key = Key::new(HMAC_SHA1_FOR_LEGACY_USE_ONLY, &read(secret)?);
    let now = now_ms / STEP_MS;
    (now.saturating_sub(DRIFT)..=now + DRIFT).find(|step| at(&key, *step).as_deref() == Some(&*given))
}

pub fn digits_at(secret: &str, now_ms: u64) -> Option<String> {
    at(&Key::new(HMAC_SHA1_FOR_LEGACY_USE_ONLY, &read(secret)?), now_ms / STEP_MS)
}

fn at(key: &Key, step: u64) -> Option<String> {
    let tag = sign(key, &step.to_be_bytes());
    let bytes = tag.as_ref();
    let start = usize::from(bytes.last()? & 15);
    let four: [u8; 4] = bytes.get(start..start + 4)?.try_into().ok()?;
    Some(format!("{:06}", (u32::from_be_bytes(four) & 0x7fff_ffff) % 1_000_000))
}

fn written(bytes: &[u8]) -> String {
    let (mut text, mut held, mut bits) = (String::new(), 0_u32, 0_u32);
    for byte in bytes {
        held = (held << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let letter = usize::try_from((held >> bits) & 31).ok().and_then(|index| ALPHABET.get(index));
            text.extend(letter.map(|letter| char::from(*letter)));
        }
        held &= (1 << bits) - 1;
    }
    text
}

fn read(text: &str) -> Option<Vec<u8>> {
    let (mut bytes, mut held, mut bits) = (Vec::new(), 0_u32, 0_u32);
    for letter in text.bytes() {
        let value = ALPHABET.iter().position(|known| *known == letter)?;
        held = (held << 5) | u32::try_from(value).ok()?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push(u8::try_from((held >> bits) & 255).ok()?);
            held &= (1 << bits) - 1;
        }
    }
    Some(bytes)
}

pub(crate) struct Tries {
    limit: usize,
    within_ms: u64,
    wrong: Vec<u64>,
}

impl Tries {
    pub fn new(limit: usize, minutes: u64) -> Self {
        Self { limit, within_ms: minutes * MINUTE_MS, wrong: Vec::new() }
    }

    pub fn allow(&mut self, now_ms: u64) -> Result<(), Hitch> {
        self.wrong.retain(|at_ms| now_ms.saturating_sub(*at_ms) < self.within_ms);
        match self.wrong.first().filter(|_| self.wrong.len() >= self.limit) {
            None => Ok(()),
            Some(first) => {
                Err(Hitch::TooMany((first + self.within_ms).saturating_sub(now_ms).div_ceil(MINUTE_MS)))
            }
        }
    }

    pub fn miss(&mut self, now_ms: u64) {
        self.wrong.push(now_ms);
    }

    pub fn clear(&mut self) {
        self.wrong.clear();
    }
}

#[cfg(test)]
mod tests {
    use a3_gateway::Hitch;

    use super::{Tries, digits_at, fresh_secret, matching, read, written};

    #[test]
    fn it_counts_like_every_authenticator() {
        let secret = written(b"12345678901234567890");
        assert_eq!(secret, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        for (at_s, digits) in
            [(59, "287082"), (1_111_111_109, "081804"), (1_234_567_890, "005924"), (20_000_000_000, "353130")]
        {
            assert_eq!(digits_at(&secret, at_s * 1000).as_deref(), Some(digits));
        }
        assert_eq!(matching(&secret, "287 082", 59_000), Some(1));
        assert_eq!(matching(&secret, "287082", 89_000), Some(1), "慢半分钟也算");
        assert_eq!(matching(&secret, "287082", 120_000), None);
        for wrong in ["", "28708", "2870822", "abcdef"] {
            assert_eq!(matching(&secret, wrong, 59_000), None);
        }
        let fresh = fresh_secret();
        assert_eq!((fresh.len(), read(&fresh).unwrap().len()), (32, 20));
        assert_ne!(fresh, fresh_secret());
    }

    #[test]
    fn guessing_stops_after_a_few_and_opens_again_later() {
        let mut tries = Tries::new(2, 15);
        for at_ms in [0, 1000] {
            assert_eq!(tries.allow(at_ms), Ok(()));
            tries.miss(at_ms);
        }
        assert_eq!(tries.allow(2000), Err(Hitch::TooMany(15)));
        assert_eq!(tries.allow(14 * 60_000), Err(Hitch::TooMany(1)));
        assert_eq!(tries.allow(15 * 60_000), Ok(()));
        tries.miss(15 * 60_000);
        tries.clear();
        assert_eq!(tries.allow(15 * 60_000), Ok(()));
    }
}
