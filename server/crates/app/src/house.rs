use std::{collections::BTreeMap, sync::Arc};

use a3_core::Person;
use a3_files::StorageError;
use a3_gateway::{Access, Chore, Hitch, Trouble};
use a3_github::{GitHubError, Safe};
use a3_protocol as wire;
use a3_store::{Past, Store, StoreError};
use tracing::{error, info, warn};

use crate::{
    book::{Book, Digits, Site, shelf, storage},
    digits::{Tries, fresh_secret, link, matching},
};

const LETTERS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const INSTALL_LETTERS: usize = 8;

pub struct House {
    pub(crate) book: Book,
    pub(crate) site: Site,
    pub(crate) access: Access,
    pub(crate) moved: bool,
    install: Option<String>,
    safe: Safe,
    digits: Tries,
    installs: Tries,
    pages: BTreeMap<String, Option<String>>,
    now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
}

#[derive(Debug, thiserror::Error)]
#[error("存着的设置打不开。A3_GITHUB_SIGN_KEY 是不是换过？要用原来那一把")]
pub struct Locked;

impl House {
    pub(crate) fn new(site: Site, access: Access, now_ms: Arc<dyn Fn() -> u64 + Send + Sync>) -> Self {
        Self {
            book: Book::default(),
            safe: Safe::new(&site.sign_key, "settings"),
            site,
            access,
            moved: false,
            install: None,
            digits: Tries::new(5, 15),
            installs: Tries::new(10, 1),
            pages: BTreeMap::new(),
            now_ms,
        }
    }

    pub(crate) fn read(&mut self, store: &Store) -> Result<bool, Locked> {
        self.moved = false;
        let round = store.round();
        self.book = match &round.settings {
            None => Book::default(),
            Some(sealed) => self.opened(round.id, sealed).ok_or(Locked)?,
        };
        Ok(round.settings.is_some())
    }

    fn opened(&self, round: i64, sealed: &str) -> Option<Book> {
        serde_json::from_slice(&self.safe.open(&round.to_string(), sealed)?).ok()
    }

    pub(crate) async fn keep(&mut self, store: &mut Store, book: Book) -> Result<(), StoreError> {
        let text = serde_json::to_vec(&book).expect("设置能写成 JSON");
        store.keep_settings(&self.safe.close(&store.round().id.to_string(), text)).await?;
        self.book = book;
        Ok(())
    }

    pub(crate) fn install_code(&mut self) -> String {
        self.install.get_or_insert_with(fresh_code).clone()
    }

    pub(crate) fn installed(&mut self) {
        (self.install, self.moved) = (None, true);
    }

    pub(crate) fn enter(&mut self, given: &str) -> Result<(), Hitch> {
        let now_ms = (self.now_ms)();
        self.installs.allow(now_ms)?;
        if bare(given) == bare(&self.install_code()) {
            self.installs.clear();
            return Ok(());
        }
        self.installs.miss(now_ms);
        Err(Hitch::WrongInstallCode)
    }

    pub(crate) async fn earlier(&self, store: &mut Store) -> Result<Vec<Book>, StoreError> {
        let current = store.round().id;
        let others = store.rounds().await?.into_iter().map(|past| past.round);
        let others = others.filter(|round| round.id != current);
        Ok(others.filter_map(|round| self.opened(round.id, &round.settings?)).collect())
    }

    pub(crate) async fn app_page(&mut self, book: &Book) -> Option<String> {
        if book.app_id.is_empty() {
            return None;
        }
        if let Some(known) = self.pages.get(&book.app_id) {
            return known.clone();
        }
        let config = book.github(&self.site, &self.access, 0).ok()?;
        let page = config.app_page().await;
        if let Err(problem) = &page {
            warn!("没查到 GitHub App 的名字。{problem}");
        }
        let gone = matches!(page, Err(GitHubError::Unauthorized | GitHubError::Refused { .. }));
        let page = page.ok().flatten();
        if page.is_some() || gone {
            self.pages.insert(book.app_id.clone(), page.clone());
        }
        page
    }

    pub(crate) async fn chore(&mut self, store: &mut Store, unfinished: usize, chore: Chore) {
        match chore {
            Chore::Step { reply } => drop(reply.send(self.step())),
            Chore::Look { reply } => drop(reply.send(self.look(store, unfinished).await)),
            Chore::Files { choice, reply } => drop(reply.send(self.files(store, choice).await)),
            Chore::Trust { hosts, reply } => drop(reply.send(self.trust(store, hosts).await)),
            Chore::Bind { person, code, reply } => {
                drop(reply.send(self.bind(store, &person, code.as_deref()).await));
            }
            Chore::Confirm { code, reply } => drop(reply.send(self.confirm(store, &code).await)),
            Chore::Unbind { reply } => drop(reply.send(self.unbind(store).await)),
            Chore::Reset { code, reply } => {
                drop(reply.send(self.reset(store, unfinished, code.as_deref()).await));
            }
            Chore::Rounds { reply } => drop(reply.send(self.rounds(store).await)),
            Chore::Return { round, reply } => drop(reply.send(self.back(store, unfinished, round).await)),
        }
    }

    fn step(&self) -> wire::InstallStep {
        if self.book.settled {
            wire::InstallStep::Done
        } else if self.book.digits.is_none() {
            wire::InstallStep::Digits
        } else {
            wire::InstallStep::Files
        }
    }

    async fn look(&mut self, store: &mut Store, unfinished: usize) -> Result<wire::HouseView, Trouble> {
        let book = self.book.clone();
        let app = if book.app_id.is_empty() {
            None
        } else {
            Some(wire::AppView { id: book.app_id.clone(), url: self.app_page(&book).await })
        };
        let earlier = self.earlier(store).await.map_err(lost)?.into_iter().find_map(|book| book.files);
        let round = store.round();
        Ok(wire::HouseView {
            address: book.address,
            app,
            files: book.files.as_ref().map(shelf),
            earlier: earlier.as_ref().map(shelf),
            lfs_hosts: book.lfs_hosts,
            bound: book.digits.is_some(),
            round: round.id.unsigned_abs(),
            began_at_ms: round.began_at_ms,
            unfinished,
        })
    }

    async fn files(&mut self, store: &mut Store, choice: wire::FilesChoice) -> Result<(), Trouble> {
        let files = match choice {
            wire::FilesChoice::Later => None,
            wire::FilesChoice::Given { files } => Some(files),
            wire::FilesChoice::Earlier => {
                let earlier = self.earlier(store).await.map_err(lost)?;
                Some(earlier.into_iter().find_map(|book| book.files).ok_or(Hitch::NothingEarlier)?)
            }
        };
        let Some(files) = files else {
            let book = Book { settled: true, ..self.book.clone() };
            return self.keep(store, book).await.map_err(lost);
        };
        let wrong = |problem: String| Trouble::Hitch(Hitch::Setting(problem));
        let depot = storage(files.clone(), self.book.link_minutes).map_err(|it| wrong(it.to_string()))?;
        depot.try_out((self.now_ms)()).await.map_err(|problem| {
            warn!("新填的存储用不了。{problem}");
            wrong(match problem {
                StorageError::Network(_) => "连不上这个存储，看看地域、桶和地址".to_owned(),
                StorageError::Refused(404) => "存储里没有这个桶，或者它不在这个地域".to_owned(),
                StorageError::Refused(403) => "存储不认这个密钥，或者它没有这个桶的权限".to_owned(),
                StorageError::Refused(status) => format!("存储不同意，回了 {status}"),
            })
        })?;
        let book = Book { files: Some(files), settled: true, ..self.book.clone() };
        self.keep(store, book).await.map_err(lost)?;
        info!("换了产物存储");
        self.moved = true;
        Ok(())
    }

    async fn trust(&mut self, store: &mut Store, hosts: Vec<String>) -> Result<(), Trouble> {
        let hosts: Vec<_> = hosts.iter().map(|host| host.trim().to_ascii_lowercase()).collect();
        let plain = |host: &String| {
            host.contains('.')
                && host.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':'))
        };
        if let Some(bad) = hosts.iter().find(|host| !plain(host)) {
            return Err(Hitch::Setting(format!("「{bad}」不是域名，写成 lfs.example.com 这样")).into());
        }
        let book = Book { lfs_hosts: hosts, ..self.book.clone() };
        self.keep(store, book).await.map_err(lost)?;
        self.moved = true;
        Ok(())
    }

    async fn bind(
        &mut self,
        store: &mut Store,
        person: &Person,
        code: Option<&str>,
    ) -> Result<wire::Binding, Trouble> {
        if self.book.digits.is_some() {
            self.check(store, code.unwrap_or_default()).await?;
        }
        let secret = self.book.offered.clone().unwrap_or_else(fresh_secret);
        let book = Book { offered: Some(secret.clone()), ..self.book.clone() };
        self.keep(store, book).await.map_err(lost)?;
        Ok(wire::Binding { link: link(&secret, person.as_str()), secret })
    }

    async fn confirm(&mut self, store: &mut Store, code: &str) -> Result<(), Trouble> {
        let now_ms = (self.now_ms)();
        self.digits.allow(now_ms)?;
        let secret = self.book.offered.clone().ok_or(Hitch::Unbound)?;
        let Some(used) = matching(&secret, code, now_ms) else {
            self.digits.miss(now_ms);
            return Err(Hitch::WrongDigits.into());
        };
        self.digits.clear();
        let digits = Some(Digits { secret, used });
        let book = Book { digits, offered: None, ..self.book.clone() };
        self.keep(store, book).await.map_err(lost)?;
        info!("绑定了验证码");
        Ok(())
    }

    async fn check(&mut self, store: &mut Store, code: &str) -> Result<(), Trouble> {
        let now_ms = (self.now_ms)();
        self.digits.allow(now_ms)?;
        let Digits { secret, used } = self.book.digits.clone().ok_or(Hitch::Unbound)?;
        let Some(step) = matching(&secret, code, now_ms) else {
            self.digits.miss(now_ms);
            return Err(Hitch::WrongDigits.into());
        };
        if step <= used {
            return Err(Hitch::UsedDigits.into());
        }
        self.digits.clear();
        let book = Book { digits: Some(Digits { secret, used: step }), ..self.book.clone() };
        self.keep(store, book).await.map_err(lost)
    }

    async fn unbind(&mut self, store: &mut Store) -> Result<(), Trouble> {
        self.digits.clear();
        let book = Book { digits: None, offered: None, ..self.book.clone() };
        self.keep(store, book).await.map_err(lost)?;
        info!("在主机上解开了验证码");
        Ok(())
    }

    async fn reset(
        &mut self,
        store: &mut Store,
        unfinished: usize,
        code: Option<&str>,
    ) -> Result<String, Trouble> {
        if !self.book.is_installed() {
            self.install = Some(fresh_code());
            return Ok(self.install_code());
        }
        if unfinished > 0 {
            return Err(Hitch::Unfinished(unfinished).into());
        }
        if let Some(code) = code {
            self.check(store, code).await?;
        }
        store.begin_again((self.now_ms)()).await.map_err(lost)?;
        info!(round = store.round().id, on_the_host = code.is_none(), "工厂重置了，以前的数据都还在");
        self.install = Some(fresh_code());
        self.moved = true;
        Ok(self.install_code())
    }

    async fn rounds(&mut self, store: &mut Store) -> Result<Vec<wire::RoundView>, Trouble> {
        let rounds = store.rounds().await.map_err(lost)?;
        let shown = |Past { round, active, projects, orders }: Past| {
            let book = round.settings.as_ref().and_then(|sealed| self.opened(round.id, sealed));
            wire::RoundView {
                number: round.id.unsigned_abs(),
                began_at_ms: round.began_at_ms,
                active,
                owner: book.map(|book| book.owner).filter(|owner| !owner.is_empty()),
                projects,
                orders,
            }
        };
        Ok(rounds.into_iter().map(shown).collect())
    }

    async fn back(&mut self, store: &mut Store, unfinished: usize, round: u64) -> Result<(), Trouble> {
        if unfinished > 0 {
            return Err(Hitch::Unfinished(unfinished).into());
        }
        let id = i64::try_from(round).map_err(|_| Hitch::NoRound(round))?;
        if !store.return_to(id).await.map_err(lost)? {
            return Err(Hitch::NoRound(round).into());
        }
        info!(round, "换到这一轮");
        (self.install, self.moved) = (None, true);
        Ok(())
    }
}

pub(crate) fn lost<E: std::error::Error>(problem: E) -> Trouble {
    error!("设置没存下来。{problem}");
    Trouble::Store
}

fn bare(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|one| one.to_ascii_uppercase()).collect()
}

fn fresh_code() -> String {
    let mut bytes = [0_u8; INSTALL_LETTERS];
    getrandom::fill(&mut bytes).expect("系统给不出随机数，没法继续");
    let letters = bytes.iter().filter_map(|byte| LETTERS.get(usize::from(byte % 32)));
    let mut code: String = letters.map(|letter| char::from(*letter)).collect();
    code.insert(INSTALL_LETTERS / 2, '-');
    code
}
