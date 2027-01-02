use std::{collections::BTreeMap, time::Duration};

use a3_core::{Person, RepoId};
use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::{
    Client, StatusCode, Url,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CodeError, GitHubError, Place, Wallet, api::Api, keyring::Keyring};

const KIND: &str = "application/vnd.git-lfs+json";
const TIMEOUT: Duration = Duration::from_secs(60);
const AT_ONCE: usize = 1000;
const NAME: &str = "git-lfs/a3-118";
const LOCAL: &str = "127.0.0.1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Big {
    pub(crate) oid: String,
    pub(crate) size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Way {
    Download,
    Upload,
}

#[derive(Debug, Deserialize)]
struct Wanted {
    operation: Way,
    objects: Vec<Big>,
}

#[derive(Clone)]
pub struct Warehouse {
    http: Client,
    api: Api,
    usual: String,
    hosts: Vec<String>,
    keyring: Keyring,
    repo: RepoId,
    wallet: Option<Wallet>,
}

#[derive(Deserialize)]
struct Answer {
    objects: Vec<Answered>,
}

#[derive(Deserialize)]
struct Answered {
    #[serde(flatten)]
    big: Big,
    #[serde(default)]
    actions: BTreeMap<String, Link>,
    error: Option<Value>,
}

#[derive(Serialize, Deserialize)]
struct Link {
    href: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    header: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_in: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at: Option<String>,
}

#[derive(Serialize)]
struct Shown {
    oid: String,
    size: u64,
    authenticated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    actions: Option<BTreeMap<&'static str, Link>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

#[derive(Deserialize)]
struct Complaint {
    message: String,
}

struct Visit {
    place: Url,
    token: String,
    pass: String,
}

impl Warehouse {
    pub fn new(Place { repo, config }: &Place, wallet: Option<Wallet>) -> Result<Self, GitHubError> {
        let (keyring, repo) = (config.keyring.clone(), repo.clone());
        Ok(Self {
            http: Client::builder().timeout(TIMEOUT).user_agent(NAME).build()?,
            api: Api::repo(config.api.clone(), keyring.clone(), repo.clone())?,
            usual: format!("{}/{repo}.git/info/lfs", config.web),
            hosts: config.lfs_hosts.clone(),
            keyring,
            repo,
            wallet,
        })
    }

    pub async fn lend(&self, uploader: Option<&Person>, wanted: &[u8]) -> Result<String, CodeError> {
        let wanted = serde_json::from_slice(wanted).map_err(|_| refused("要大文件的请求看不懂"))?;
        let Wanted { operation, objects } = wanted;
        if operation == Way::Upload && uploader.is_none() {
            return Err(refused("这个地址只能拉。要传大文件，先交一次代码，照着回复里的命令传"));
        }
        if objects.len() > AT_ONCE {
            return Err(refused(format!("一次最多要 {AT_ONCE} 个大文件")));
        }
        let visit = self.visit(operation, uploader).await?;
        let answered = self.ask(&visit, operation, &objects).await?;
        let name = if operation == Way::Upload { "upload" } else { "download" };
        let shown = answered.into_iter().map(|Answered { big: Big { oid, size }, mut actions, error }| {
            let actions = actions.remove(name).map(|link| BTreeMap::from([(name, link)]));
            Shown { oid, size, authenticated: true, actions, error }
        });
        let reply = json!({ "transfer": "basic", "objects": shown.collect::<Vec<_>>() });
        let text = reply.to_string();
        if text.contains(&visit.token) || text.contains(&visit.pass) {
            return Err(CodeError::Broken("大文件存储把工厂的授权写进了回复，不能发给机器".to_owned()));
        }
        Ok(text)
    }

    pub(crate) async fn missing(
        &self,
        person: Option<&Person>,
        bigs: &[Big],
    ) -> Result<Vec<String>, CodeError> {
        let visit = self.visit(Way::Upload, person).await?;
        let mut missing = Vec::new();
        for some in bigs.chunks(AT_ONCE) {
            for Answered { big, actions, error } in self.ask(&visit, Way::Upload, some).await? {
                if let Some(error) = error {
                    return Err(CodeError::Refused(format!("大文件存储不收 {}：{error}", big.oid)));
                }
                if !actions.is_empty() && !self.settle(&visit, actions.get("verify"), &big).await? {
                    missing.push(big.oid);
                }
            }
        }
        Ok(missing)
    }

    async fn settle(&self, visit: &Visit, verify: Option<&Link>, big: &Big) -> Result<bool, CodeError> {
        let Some(Link { href, header, .. }) = verify else { return Ok(false) };
        let place = Url::parse(href).map_err(|_| refused("大文件存储给的核对地址不对"))?;
        if !self.is_trusted(&place) && !is_theirs(&place, &visit.place) {
            return Err(refused("大文件存储让工厂去别的地方核对，没有照做"));
        }
        let mut request = self.http.post(place).header(ACCEPT, KIND).header(CONTENT_TYPE, KIND);
        for (name, value) in header {
            request = request.header(name, value);
        }
        let reply = request.body(json!(big).to_string()).send().await.map_err(|problem| lost(&problem))?;
        match reply.status() {
            status if status.is_success() => Ok(true),
            StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY => Ok(false),
            status if status.is_server_error() => {
                Err(CodeError::Down(format!("大文件存储出错了，状态 {}", status.as_u16())))
            }
            status => Err(refused(format!(
                "大文件存储不让工厂核对，状态 {}。这不是没传，重传没用",
                status.as_u16()
            ))),
        }
    }

    async fn visit(&self, way: Way, person: Option<&Person>) -> Result<Visit, CodeError> {
        let place = self.place(way).await?;
        let theirs = match (&self.wallet, person) {
            (Some(wallet), Some(person)) if way == Way::Upload => {
                wallet.token(person).await.map_err(|problem| down(&problem))?
            }
            _ => None,
        };
        let token = match theirs {
            Some(token) => token,
            None => self.keyring.token(&self.repo).await.map_err(|problem| down(&problem))?,
        };
        let pass = BASE64_STANDARD.encode(format!("x-access-token:{token}"));
        Ok(Visit { place, token, pass })
    }

    async fn place(&self, way: Way) -> Result<Url, CodeError> {
        let path = format!("/repos/{}/contents/.lfsconfig", self.repo);
        let config = self.api.text(&path).await.map_err(|problem| down(&problem))?.unwrap_or_default();
        let own = (way == Way::Upload).then(|| setting(&config, "pushurl")).flatten();
        let Some(own) = own.or_else(|| setting(&config, "url")) else {
            return Url::parse(&self.usual).map_err(|_| refused("仓库的地址不对"));
        };
        let place = Url::parse(&own).map_err(|_| refused(".lfsconfig 里大文件存储的地址不对"))?;
        if self.is_trusted(&place) {
            return Ok(place);
        }
        let host = host(&place);
        Err(refused(format!(
            "大文件放在 {host}，工厂还不能把授权带过去。工厂的主人信得过它，就写进 A3_LFS_HOSTS"
        )))
    }

    fn is_trusted(&self, place: &Url) -> bool {
        let sealed = place.scheme() == "https" || place.host_str() == Some(LOCAL);
        sealed && self.hosts.contains(&host(place))
    }

    async fn ask(&self, visit: &Visit, way: Way, objects: &[Big]) -> Result<Vec<Answered>, CodeError> {
        let place = format!("{}/objects/batch", visit.place.as_str().trim_end_matches('/'));
        let body = json!({ "operation": way, "transfers": ["basic"], "objects": objects });
        let request = self.http.post(place).header(ACCEPT, KIND).header(CONTENT_TYPE, KIND);
        let request = request.header(AUTHORIZATION, format!("Basic {}", visit.pass));
        let reply = request.body(body.to_string()).send().await.map_err(|problem| lost(&problem))?;
        let status = reply.status();
        if status.is_success() {
            let answer: Answer = reply.json().await.map_err(|_| refused("大文件存储的回复看不懂"))?;
            return Ok(answer.objects);
        }
        if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
            return Err(CodeError::Down(format!("大文件存储出错了，状态 {}", status.as_u16())));
        }
        let said = reply.json::<Complaint>().await.map(|complaint| complaint.message).unwrap_or_default();
        let who = if way == Way::Upload {
            "。下单的人在工厂里退出再登录一次，或者看看他能不能写入这个仓库"
        } else {
            ""
        };
        Err(refused(format!("大文件存储不让用，状态 {}，{said}{who}", status.as_u16())))
    }
}

fn is_theirs(place: &Url, store: &Url) -> bool {
    let (Some(host), Some(store_host)) = (place.host_str(), store.host_str()) else { return false };
    let inside = host.strip_suffix(store_host).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
    inside && place.scheme() == store.scheme()
}

fn host(place: &Url) -> String {
    let name = place.host_str().unwrap_or_default();
    place.port().map_or_else(|| name.to_owned(), |port| format!("{name}:{port}"))
}

fn setting(config: &str, wanted: &str) -> Option<String> {
    let mut inside = false;
    let mut found = None;
    for line in config.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[') {
            inside = section.trim_end_matches(']').trim().eq_ignore_ascii_case("lfs");
        } else if inside
            && let Some((name, value)) = line.split_once('=')
            && name.trim().eq_ignore_ascii_case(wanted)
        {
            found = Some(value.trim().trim_matches('"').to_owned());
        }
    }
    found.filter(|value| !value.is_empty())
}

fn refused(reason: impl Into<String>) -> CodeError {
    CodeError::Refused(reason.into())
}

fn down(problem: &GitHubError) -> CodeError {
    CodeError::Down(problem.to_string())
}

fn lost(problem: &reqwest::Error) -> CodeError {
    CodeError::Down(if problem.is_timeout() { "大文件存储没有回应" } else { "连不上大文件存储" }.to_owned())
}

#[cfg(test)]
mod tests {
    use reqwest::Url;

    use super::{is_theirs, setting};

    #[test]
    fn checking_happens_only_at_the_store_itself() {
        let theirs = |place: &str| {
            is_theirs(
                &Url::parse(place).unwrap(),
                &Url::parse("https://github.com/o/r.git/info/lfs").unwrap(),
            )
        };
        assert!(theirs("https://github.com/verify") && theirs("https://lfs.github.com/o/r/verify"));
        assert!(
            !theirs("https://evil-github.com/verify") && !theirs("https://github.com.example.com/verify")
        );
        assert!(!theirs("http://lfs.github.com/verify"), "不加密的地方不去");
    }

    #[test]
    fn the_place_is_read_from_the_lfs_section_only() {
        let config =
            "[core]\n\turl = https://a\n[lfs]\n\turl = https://b/o/r\n  PushURL=\"https://c\"\n[x]\nurl=d";
        assert_eq!(setting(config, "url").as_deref(), Some("https://b/o/r"));
        assert_eq!(setting(config, "pushurl").as_deref(), Some("https://c"));
        assert_eq!(setting("[lfs \"https://e\"]\nurl = f\n[lfs]\nlocksverify = false\n", "url"), None);
        assert_eq!(setting("", "url"), None);
    }
}
