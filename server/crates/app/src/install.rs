use std::collections::BTreeMap;

use a3_core::Person;
use a3_gateway::{Fitting, Hitch, Trouble};
use a3_github::{Existing, Made, Recipe, Unfit};
use a3_protocol as wire;
use a3_store::Store;
use tokio::sync::mpsc;
use tracing::{error, info, warn};

use crate::{
    book::{Book, Site},
    house::{House, lost},
    world::new_state,
};

const NAME_LETTERS: usize = 5;

pub(crate) struct Installer {
    pub house: House,
    pub store: Store,
    waiting: BTreeMap<Person, Option<String>>,
    drafting: String,
}

impl Installer {
    pub fn new(house: House, store: Store) -> Self {
        Self { house, store, waiting: BTreeMap::new(), drafting: String::new() }
    }

    pub async fn run(
        mut self,
        mut fittings: mpsc::Receiver<Fitting>,
        stop: impl Future<Output = ()>,
    ) -> (House, Store) {
        tokio::pin!(stop);
        while !self.house.moved {
            tokio::select! {
                () = &mut stop => break,
                fitting = fittings.recv() => match fitting {
                    Some(fitting) => self.handle(fitting).await,
                    None => break,
                },
            }
        }
        (self.house, self.store)
    }

    async fn handle(&mut self, fitting: Fitting) {
        match fitting {
            Fitting::Look { entered, person, reply } => {
                drop(reply.send(self.look(entered, person).await));
            }
            Fitting::Enter { code, reply } => {
                drop(reply.send(self.house.enter(&code).map_err(Trouble::from)));
            }
            Fitting::Reuse { reply } => drop(reply.send(self.reuse().await)),
            Fitting::Adopt { app, reply } => drop(reply.send(self.adopt(app).await)),
            Fitting::Draft { draft, state, reply } => drop(reply.send(self.draft(&draft, &state).await)),
            Fitting::Made { code, reply } => drop(reply.send(self.made(&code).await)),
            Fitting::WayIn { state, pick, reply } => drop(reply.send(self.way_in(&state, pick))),
            Fitting::Who { code, reply } => drop(reply.send(self.who(&code).await)),
            Fitting::Crown { person, reply } => drop(reply.send(self.crown(person).await)),
            Fitting::Chore(chore) => self.house.chore(&mut self.store, 0, chore).await,
        }
    }

    async fn look(&mut self, entered: bool, person: Option<Person>) -> wire::InstallView {
        let has_app = self.house.book.has_login();
        let step = if !entered {
            wire::InstallStep::Code
        } else if has_app {
            wire::InstallStep::Login
        } else {
            wire::InstallStep::App
        };
        let (earlier, now) = if entered {
            (self.earlier().await, Some(self.house.book.clone()).filter(|_| has_app))
        } else {
            (None, None)
        };
        let person = person.filter(|person| entered && has_app && self.waiting.contains_key(person));
        wire::InstallView {
            step,
            earlier: self.named(earlier).await,
            app: self.named(now).await,
            person: person.map(|person| person.to_string()),
        }
    }

    async fn named(&mut self, book: Option<Book>) -> Option<String> {
        let book = book?;
        let page = self.house.app_page(&book).await;
        let name = page.as_deref().and_then(|page| page.rsplit('/').next()).map(ToOwned::to_owned);
        Some(name.unwrap_or(book.login_id))
    }

    async fn earlier(&mut self) -> Option<Book> {
        let books = self.house.earlier(&mut self.store).await;
        let books = books.inspect_err(|problem| error!("读不了以前的设置。{problem}")).ok()?;
        books.into_iter().find(Book::has_login)
    }

    async fn reuse(&mut self) -> Result<(), Trouble> {
        let earlier = self.earlier().await.ok_or(Hitch::NothingEarlier)?;
        let mut book = self.house.book.clone();
        book.same_app_as(&earlier);
        if let Some(app) = book.app() {
            self.check(&book.address, &app).await?;
        }
        self.settle_on(book).await
    }

    async fn adopt(&mut self, given: wire::ExistingApp) -> Result<(), Trouble> {
        let wire::ExistingApp { address, client_id, client_secret, key } = given;
        let address = plain_address(&address)?;
        let app = Made::already(&client_id, &client_secret, &key);
        self.check(&address, &app).await?;
        let mut book = Book { address, token: String::new(), ..self.house.book.clone() };
        book.use_app(app);
        self.settle_on(book).await?;
        info!("接上了已经有的 GitHub App");
        Ok(())
    }

    async fn check(&self, address: &str, app: &Made) -> Result<(), Trouble> {
        let Site { api, web, .. } = &self.house.site;
        Existing { base: api, web, address }.check(app).await.map_err(|unfit| {
            warn!("这个 GitHub App 用不了。{unfit}");
            match unfit {
                Unfit::GitHub(problem) => Trouble::GitHub(problem.to_string()),
                Unfit::Key
                | Unfit::Id
                | Unfit::Secret
                | Unfit::Callback(_)
                | Unfit::Pair
                | Unfit::Permissions(_) => Hitch::Setting(unfit.to_string()).into(),
            }
        })
    }

    async fn settle_on(&mut self, book: Book) -> Result<(), Trouble> {
        self.house.keep(&mut self.store, book).await.map_err(lost)?;
        self.waiting.clear();
        Ok(())
    }

    async fn draft(&mut self, draft: &wire::DraftApp, state: &str) -> Result<wire::AppDraft, Trouble> {
        let address = plain_address(&draft.address)?;
        let name = new_state().chars().take(NAME_LETTERS).collect::<String>();
        let recipe = Recipe {
            web: &self.house.site.web,
            address: &address,
            name: &format!("a3-118-{name}"),
            owner: draft.owner.as_deref().map(str::trim).filter(|owner| !owner.is_empty()),
            state,
        };
        let url =
            recipe.page().ok_or_else(|| Hitch::Setting("组织的名字不对，照 GitHub 上的写".to_owned()))?;
        let manifest = recipe.manifest();
        self.drafting = address;
        Ok(wire::AppDraft { url, manifest })
    }

    async fn made(&mut self, code: &str) -> Result<(), Trouble> {
        let made = Made::claim(&self.house.site.api, code).await.map_err(|problem| {
            warn!("GitHub App 没建成。{problem}");
            Trouble::GitHub(problem.to_string())
        })?;
        let address = if self.drafting.is_empty() { &self.house.book.address } else { &self.drafting };
        let mut book = Book { address: address.clone(), token: String::new(), ..self.house.book.clone() };
        book.use_app(made);
        book.github(&self.house.site, &self.house.access, 0)
            .map_err(|problem| Hitch::Setting(problem.to_string()))?;
        self.settle_on(book).await?;
        info!("建好了 GitHub App");
        Ok(())
    }

    fn way_in(&self, state: &str, pick: bool) -> Result<String, Trouble> {
        let (keeping, _) = mpsc::unbounded_channel();
        let way = self.door(keeping)?.way_in(state);
        Ok(if pick { format!("{way}&prompt=select_account") } else { way })
    }

    fn door(&self, keeping: mpsc::UnboundedSender<a3_github::Stamped>) -> Result<a3_github::Door, Trouble> {
        let wrong = |problem: String| Trouble::Hitch(Hitch::Setting(problem));
        let House { book, site, access, .. } = &self.house;
        let github = book.github(site, access, 0).map_err(|problem| wrong(problem.to_string()))?;
        let door = book.door(&github, keeping).map_err(|problem| wrong(problem.to_string()))?;
        door.ok_or(Trouble::NoLogin)
    }

    async fn who(&mut self, code: &str) -> Result<Person, Trouble> {
        let (keeping, mut people) = mpsc::unbounded_channel();
        let person = self.door(keeping)?.who(code).await.map_err(|problem| {
            warn!("登录没成功。{problem}");
            Trouble::GitHub(problem.to_string())
        })?;
        let sealed = people.try_recv().ok().and_then(|(_, sealed)| sealed);
        self.waiting.insert(person.clone(), sealed);
        Ok(person)
    }

    async fn crown(&mut self, person: Person) -> Result<(), Trouble> {
        let again = || Hitch::Setting("登录过期了，再登录一次".to_owned());
        let sealed = self.waiting.remove(&person).ok_or_else(again)?;
        if let Some(sealed) = sealed {
            self.store.keep_person(&person, Some(&sealed)).await.map_err(lost)?;
        }
        let book = Book { owner: person.to_string(), ..self.house.book.clone() };
        self.house.keep(&mut self.store, book).await.map_err(lost)?;
        info!(%person, "工厂有主人了");
        self.house.installed();
        Ok(())
    }
}

fn plain_address(given: &str) -> Result<String, Hitch> {
    let address = given.trim_end_matches('/').to_owned();
    let host = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://127.0.0.1:"));
    let plain = |host: &str| {
        !host.is_empty()
            && host.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':'))
    };
    if !host.is_some_and(plain) {
        return Err(Hitch::Setting("工厂的网址要以 https:// 开头，后面不带路径".to_owned()));
    }
    Ok(address)
}
