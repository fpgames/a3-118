use std::{
    fmt,
    sync::{Arc, PoisonError, RwLock},
};

use regex::{Captures, Regex};

const NAME_EDGE: &str = "[^A-Za-z0-9_-]";

const SECRETS: [&str; 6] = [
    r"\ba3[mg]_[a-z0-9]{30,}",
    r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_\w{20,})",
    r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
    r"\b(?:AKIA|ASIA|LTAI|AKID)[A-Za-z0-9]{12,}",
    r"\bsk-[A-Za-z0-9_-]{20,}",
    r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
];

const PLACES: [(&str, &str); 4] = [
    ("本机路径", r"\b[A-Za-z]:(?:\\+|/)[\w.-]+"),
    ("本机路径", r"(?:^|[^\w./-])(?P<found>/(?:Users|home)/[\w.-]+/[\w.-]*)"),
    (
        "内网地址",
        r"(?:^|[^\w.])(?P<found>(?:10\.\d{1,3}|192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3})(?:$|[^\w.])",
    ),
    ("内网地址", r"\b[\w-]+\.(?:internal|lan|corp|intranet)\b"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leak {
    what: &'static str,
    found: Option<String>,
}

impl Leak {
    pub fn what(&self) -> &'static str {
        self.what
    }

    pub(crate) fn said(&self) -> String {
        self.found.as_ref().map_or_else(|| self.what.to_owned(), |found| format!("{} {found}", self.what))
    }
}

impl fmt::Display for Leak {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "要写到 GitHub 上的内容里有{}", self.what)?;
        self.found.as_ref().map_or(Ok(()), |found| write!(formatter, "：{found}"))
    }
}

impl std::error::Error for Leak {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Public(String);

impl Public {
    pub fn sealed(self, seal: &str) -> Self {
        Self(format!("{}\n\n{seal}\n", self.0.trim_end()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

const HOMES: [&str; 2] = [
    r"\b[A-Za-z]:(?:\\+|/)Users(?:\\+|/)[\w.-]+",
    r"(?:^|[^\w./-])(?P<found>/(?:Users|home)/[\w.-]+/[\w.-]*)",
];

const DISGUISED: &str = r"&#(?P<ten>\d{1,6});|&#[xX](?P<sixteen>[0-9a-fA-F]{1,6});|%(?P<percent>[2-7][0-9a-fA-F])|\\(?:u00|x)(?P<escaped>[2-7][0-9a-fA-F])|&sol;|\\/";

#[derive(Clone)]
pub struct Screen {
    known: Vec<String>,
    secrets: Vec<Regex>,
    homes: Vec<Regex>,
    disguised: Regex,
    places: Vec<(&'static str, Regex)>,
    machines: Arc<RwLock<Vec<Regex>>>,
}

impl Screen {
    pub(crate) fn new(machines: &[String], secrets: Vec<String>) -> Self {
        let rule = |text: &str| Regex::new(text).expect("写在代码里的规则都合规");
        let screen = Self {
            known: secrets,
            secrets: SECRETS.iter().map(|text| rule(text)).collect(),
            disguised: rule(DISGUISED),
            homes: HOMES.iter().map(|text| rule(text)).collect(),
            places: PLACES.iter().map(|(what, text)| (*what, rule(text))).collect(),
            machines: Arc::default(),
        };
        for name in machines {
            screen.learn(name);
        }
        screen
    }

    pub fn learn(&self, machine: &str) {
        let name = regex::escape(machine);
        let rule = format!("(?:^|{NAME_EDGE})(?P<found>{name})(?:$|{NAME_EDGE})");
        let rule = Regex::new(&rule).expect("机器名里的符号都转义过");
        let mut machines = self.machines.write().unwrap_or_else(PoisonError::into_inner);
        if machines.iter().all(|known| known.as_str() != rule.as_str()) {
            machines.push(rule);
        }
    }

    pub fn check(&self, text: &str) -> Result<(), Leak> {
        self.pass(text).map(|_| ())
    }

    pub(crate) fn pass(&self, text: impl Into<String>) -> Result<Public, Leak> {
        let text = text.into();
        self.look(&text, self.places.iter().map(|(what, rule)| (*what, rule)))?;
        Ok(Public(text))
    }

    pub(crate) fn check_code(&self, line: &str) -> Result<(), Leak> {
        let homes = || self.homes.iter().map(|rule| ("本机路径", rule));
        self.look(line, homes())?;
        let plain = self.plain(line);
        if plain == line { Ok(()) } else { self.look(&plain, homes()) }
    }

    fn plain(&self, line: &str) -> String {
        let letters = self.disguised.replace_all(line, |found: &Captures<'_>| {
            let code = |name: &str, base| {
                let digits = found.name(name)?.as_str();
                char::from_u32(u32::from_str_radix(digits, base).ok()?)
            };
            let letter = code("ten", 10).or_else(|| code("sixteen", 16)).or_else(|| code("percent", 16));
            letter.or_else(|| code("escaped", 16)).unwrap_or('/').to_string()
        });
        letters.into_owned()
    }

    fn look<'a>(
        &self,
        text: &str,
        places: impl Iterator<Item = (&'static str, &'a Regex)>,
    ) -> Result<(), Leak> {
        let known = self.known.iter().any(|secret| text.contains(secret));
        if known || self.secrets.iter().any(|rule| rule.is_match(text)) {
            return Err(Leak { what: "密钥", found: None });
        }
        let machines = self.machines.read().unwrap_or_else(PoisonError::into_inner);
        let places: Vec<_> = places.collect();
        for (what, rule) in places.into_iter().chain(machines.iter().map(|rule| ("机器名", rule))) {
            if let Some(hit) = rule.captures(text) {
                let found = hit.name("found").or_else(|| hit.get(0));
                return Err(Leak { what, found: found.map(|found| found.as_str().to_owned()) });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Screen;

    fn screen() -> Screen {
        Screen::new(&["mac-7".to_owned()], vec!["server-token-1234".to_owned()])
    }

    #[test]
    fn private_things_are_stopped_and_secrets_are_not_repeated() {
        let github = format!("ghp_{}", "a".repeat(30));
        let cloud = format!("LTAI{}", "5t".repeat(8));
        let model = format!("sk-{}", "x1".repeat(12));
        let key = ["-----BEGIN RSA", "PRIVATE KEY-----"].join(" ");
        for secret in ["口令 server-token-1234。", &github, &cloud, &model, &key] {
            let leak = screen().pass(secret).unwrap_err();
            assert_eq!(leak.to_string(), "要写到 GitHub 上的内容里有密钥", "{secret}");
        }
        let slash = '/';
        let places = [
            (["放在 D:", "work", "lamp.png"].join("\\"), "本机路径"),
            (format!("看 V:{slash}work{slash}a.md"), "本机路径"),
            (format!("在 {slash}Users{slash}someone{slash}out"), "本机路径"),
            (format!("在 {slash}home{slash}someone{slash}out"), "本机路径"),
            (["连 192", "168", "1", "20"].join("."), "内网地址"),
            (["连 10", "0", "0", "5"].join("."), "内网地址"),
            (["nas", "lan"].join("."), "内网地址"),
            ("在 mac-7 上跑的".to_owned(), "机器名"),
        ];
        for (text, what) in places {
            let leak = screen().pass(text.as_str()).unwrap_err().to_string();
            assert!(leak.contains(what) && leak.contains('：'), "{text} → {leak}");
        }
    }

    #[test]
    fn ordinary_words_go_through() {
        let (two_lines, page) = (["方案 C:", "做一盏灯"].join("\n"), ["", "home", "settings"].join("/"));
        let web = format!("打开 https://example.com{page}/more，再点 {page}");
        let fine = [
            "支持 Mac 和 Windows，版本 10.0.26300",
            &two_lines,
            &web,
            "mac-70 和 imac-7 不是它",
            "run-7f3k9qabcdef · md5 d41d8cd98f00b204e9800998ecf8427e",
            "```sh\nnpm run check\n```",
        ];
        for text in fine {
            assert_eq!(screen().pass(text).unwrap().as_str(), text);
        }
    }
}
