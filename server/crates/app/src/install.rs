use a3_core::Person;
use a3_gateway::{Fitting, Hitch, Trouble};
use a3_github::{Made, Recipe};
use a3_protocol as wire;
use a3_store::Store;
use tokio::sync::mpsc;
use tracing::{error, info, warn};

use crate::{
    book::Book,
    house::{House, lost},
    world::new_state,
};

const NAME_LETTERS: usize = 5;

pub(crate) struct Installer {
    pub house: House,
    pub store: Store,
}

impl Installer {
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
            Fitting::Look { entered, reply } => drop(reply.send(self.look(entered).await)),
            Fitting::Enter { code, reply } => {
                drop(reply.send(self.house.enter(&code).map_err(Trouble::from)));
            }
            Fitting::Reuse { reply } => drop(reply.send(self.reuse().await)),
            Fitting::Draft { draft, state, reply } => drop(reply.send(self.draft(&draft, &state).await)),
            Fitting::Made { code, reply } => drop(reply.send(self.made(&code).await)),
            Fitting::WayIn { state, reply } => drop(reply.send(self.way_in(&state))),
            Fitting::Who { code, reply } => drop(reply.send(self.who(&code).await)),
            Fitting::Chore(chore) => self.house.chore(&mut self.store, 0, chore).await,
        }
    }

    async fn look(&mut self, entered: bool) -> wire::InstallView {
        let step = if !entered {
            wire::InstallStep::Code
        } else if self.house.book.has_login() {
            wire::InstallStep::Login
        } else {
            wire::InstallStep::App
        };
        let earlier = if step == wire::InstallStep::App { self.earlier().await } else { None };
        let named = match &earlier {
            None => None,
            Some(book) => {
                let page = self.house.app_page(book).await;
                let name = page.as_deref().and_then(|page| page.rsplit('/').next()).map(ToOwned::to_owned);
                Some(name.unwrap_or_else(|| book.login_id.clone()))
            }
        };
        wire::InstallView { step, earlier: named }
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
        self.house.keep(&mut self.store, book).await.map_err(lost)
    }

    async fn draft(&mut self, draft: &wire::DraftApp, state: &str) -> Result<wire::AppDraft, Trouble> {
        let address = draft.address.trim_end_matches('/').to_owned();
        let host = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://127.0.0.1:"));
        let plain = |host: &str| {
            !host.is_empty()
                && host.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':'))
        };
        if !host.is_some_and(plain) {
            return Err(Hitch::Setting("工厂的网址要以 https:// 开头，后面不带路径".to_owned()).into());
        }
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
        let book = Book { address, ..self.house.book.clone() };
        self.house.keep(&mut self.store, book).await.map_err(lost)?;
        Ok(wire::AppDraft { url, manifest })
    }

    async fn made(&mut self, code: &str) -> Result<(), Trouble> {
        let made = Made::claim(&self.house.site.api, code).await.map_err(|problem| {
            warn!("GitHub App 没建成。{problem}");
            Trouble::GitHub(problem.to_string())
        })?;
        let mut book = self.house.book.clone();
        book.use_app(made);
        book.github(&self.house.site, &self.house.access, 0)
            .map_err(|problem| Hitch::Setting(problem.to_string()))?;
        self.house.keep(&mut self.store, book).await.map_err(lost)?;
        info!("建好了 GitHub App");
        Ok(())
    }

    fn way_in(&self, state: &str) -> Result<String, Trouble> {
        let (keeping, _) = mpsc::unbounded_channel();
        Ok(self.door(keeping)?.way_in(state))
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
        while let Ok((person, sealed)) = people.try_recv() {
            self.store.keep_person(&person, sealed.as_deref()).await.map_err(lost)?;
        }
        let book = Book { owner: person.to_string(), ..self.house.book.clone() };
        self.house.keep(&mut self.store, book).await.map_err(lost)?;
        info!(%person, "工厂有主人了");
        self.house.installed();
        Ok(person)
    }
}
