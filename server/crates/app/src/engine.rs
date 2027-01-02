use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use a3_core::{
    Action, Ask, Changes, Command, CommandKey, Event, Factory, File, FileKind, Given, Kept, MachineId, Move,
    Offer, Order, OrderId, OrderKey, Outcome, Person, PipelineId, Question, Receipt, Refusal, RepoId, Run,
    RunId, Site, Spec, Stage, Work, Works, Write,
};
use a3_files::{Storage, StorageError};
use a3_gateway::{
    Access, Arrange, Author, Bench, Call, Checkout, Chore, Directory, Doing, Errand as Push, Following,
    HandedIn, Hitch, InputLink, Keys, Lent, Link, Listening, Local, Offered, Offers, Parcel, Request,
    Shopfront, Shown, Standing, Station, Summary, Ticket, Trouble, Upload, fingerprint,
};
use a3_github::{Door, GitHubError, Role, Stamped};
use a3_protocol::Catalog;
use a3_store::{Batch, Part, Saved, Store, StoreError};
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinSet},
    time::{MissedTickBehavior, interval},
};
use tracing::{error, info, warn};

use crate::{
    Supply, World,
    clerk::{Desk, Errand, Heard, Telling},
    feed::Feed,
    house::House,
    network::Network,
    world::{new_code, new_state},
};

const LINE_DEPTH: usize = 64;
const WAITING_NEWS: usize = 64;
const WAITING_SHOWN: usize = 5;
const HIDDEN: &str = "原因里有不能公开的内容，到那台电脑的会话里看";

struct Line {
    number: u64,
    calls: mpsc::Sender<Call>,
    watcher: AbortHandle,
    _live: oneshot::Sender<()>,
}

struct Checked {
    run: RunId,
    machine: MachineId,
    found: Result<Vec<u32>, StorageError>,
    reply: oneshot::Sender<Result<HandedIn, Trouble>>,
}

type Placing = oneshot::Sender<Result<Shown, Trouble>>;

struct Looking {
    machine: MachineId,
    reply: oneshot::Sender<Result<Catalog, Trouble>>,
}

pub struct Tools {
    pub storage: Option<Storage>,
    pub supply: Option<Supply>,
    pub door: Option<Door>,
    pub people: Option<mpsc::UnboundedReceiver<Stamped>>,
    pub store: Option<Store>,
    pub house: Option<House>,
}

struct Shop {
    desk: Desk,
    inspecting: BTreeMap<OrderId, (u64, Arc<AtomicBool>)>,
    surveying: Option<OrderId>,
    url: String,
    proposal: Option<a3_core::Proposal>,
}

impl Shop {
    fn inspect(&mut self, factory: &Factory, order: &Order) {
        let Some(review) = order.formal() else { return };
        if order.paused || self.inspecting.contains_key(&order.id) {
            return;
        }
        let authorized =
            review.policy.auto_merge && review.policy.enabled && review.policy == *factory.review_policy();
        let current = Arc::new(AtomicBool::new(true));
        self.inspecting.insert(order.id, (review.generation, current.clone()));
        self.desk.send(Errand::Inspect { order: Box::new(order.clone()), authorized, current });
    }
}

pub struct Engine {
    works: Works,
    world: World,
    storage: Option<Storage>,
    supply: Option<Supply>,
    shops: BTreeMap<RepoId, Shop>,
    telling: Telling,
    news: mpsc::Receiver<(RepoId, Heard)>,
    door: Option<Door>,
    people: Option<mpsc::UnboundedReceiver<Stamped>>,
    store: Option<Store>,
    house: Option<House>,
    feed: Feed,
    keys: Keys,
    looking: BTreeMap<String, Looking>,
    placing: BTreeMap<(RepoId, OrderKey), Vec<Placing>>,
    checks: JoinSet<Checked>,
    visits: JoinSet<()>,
    lines: BTreeMap<MachineId, Line>,
    networks: BTreeMap<MachineId, Network>,
    gone: JoinSet<(MachineId, u64)>,
    opened: u64,
}

impl Engine {
    pub async fn open(access: &Access, world: World, tools: Tools) -> Result<Self, StoreError> {
        let Tools { storage, supply, door, people, mut store, house } = tools;
        let (mut saved, mut recent, mut fresh) = (Saved::default(), Vec::new(), Vec::new());
        let keys = access.keys();
        let mut works = Works::new(access.machines().filter(|_| store.is_none()).cloned());
        if let Some(store) = &mut store {
            fresh = store.adopt(&access.fingerprints()).await?;
            if let Some(first) = supply.as_ref().and_then(Supply::first) {
                store.settle(first).await?;
            }
            saved = store.load().await?;
            recent = store.recent(Feed::LOADED).await?;
            if let Some(door) = &door {
                door.wallet().recall(store.people().await?).await;
            }
            let (orders, runs) =
                (saved.sites.iter().map(|(_, kept)| kept.orders.len()).sum::<usize>(), saved.yard.runs.len());
            info!(projects = saved.sites.len(), orders, runs, "从数据库读回来了");
            keys.replace(saved.keys);
        } else if let Some(first) = supply.as_ref().and_then(Supply::first) {
            let given = access.machines().map(|machine| (machine.clone(), None)).collect();
            saved.sites = vec![(
                Site {
                    repo: first.clone(),
                    given,
                    fits: BTreeMap::new(),
                    sessions: Box::default(),
                    review: a3_core::ReviewPolicy::default(),
                },
                Kept::default(),
            )];
        }
        works.restore(saved.yard, (world.now_ms)());
        if let Some(version) = world.plugin {
            works.renew_to(version, (world.now_ms)());
        }
        let (telling, news) = mpsc::channel(WAITING_NEWS);
        let mut engine = Self {
            works,
            world,
            storage,
            supply,
            shops: BTreeMap::new(),
            telling,
            news,
            door,
            people,
            store,
            house,
            feed: Feed::new(recent, saved.last_seq),
            keys,
            looking: BTreeMap::new(),
            placing: BTreeMap::new(),
            checks: JoinSet::new(),
            visits: JoinSet::new(),
            lines: BTreeMap::new(),
            networks: BTreeMap::new(),
            gone: JoinSet::new(),
            opened: 0,
        };
        engine.learn_names();
        for (site, kept) in saved.sites {
            let repo = site.repo.clone();
            if let Err(problem) = engine.open_shop(site, kept).await {
                error!(%repo, "这个项目打不开，先放着。{problem}");
            }
        }
        for machine in fresh {
            engine.welcome(&machine).await;
        }
        Ok(engine)
    }

    async fn open_shop(&mut self, site: Site, kept: Kept) -> Result<(), Trouble> {
        let repo = site.repo.clone();
        let supply = self.supply.as_ref().ok_or(Trouble::NoWorkspace)?;
        let workspace = supply
            .workspace(&repo, self.door.as_ref().map(Door::wallet))
            .map_err(|problem| Trouble::GitHub(problem.to_string()))?;
        let others = match &mut self.store {
            None => BTreeSet::new(),
            Some(store) => store.elsewhere(&repo).await.map_err(|problem| {
                error!(%repo, "读不了以前的订单。{problem}");
                Trouble::Store
            })?,
        };
        let workspace = workspace.leaving_out(others);
        let moves = self.works.open(site, kept, (self.world.now_ms)())?;
        let url = workspace.url();
        let (pace, now_ms) = (self.world.pace, self.world.now_ms.clone());
        let desk = Desk::open(repo.clone(), workspace, pace, now_ms, self.telling.clone());
        self.shops
            .insert(repo, Shop { desk, url, proposal: None, inspecting: BTreeMap::new(), surveying: None });
        self.keep().await;
        self.act(moves).await;
        Ok(())
    }

    fn learn_names(&self) {
        let Some(supply) = &self.supply else { return };
        for (machine, _) in self.works.machines() {
            supply.screen.learn(machine.id.as_str());
        }
    }

    async fn welcome(&mut self, machine: &MachineId) {
        let Some(only) = self.works.only().cloned() else { return };
        let mut given = self.works.site(&only).map(|site| site.given).unwrap_or_default();
        given.insert(machine.clone(), None);
        if let Err(refusal) = self.give(&only, given).await {
            warn!(%machine, "没能给到唯一的项目。{refusal}");
        }
    }

    pub async fn run(
        mut self,
        mut requests: mpsc::Receiver<Request>,
        stop: impl Future<Output = ()>,
    ) -> (Option<House>, Option<Store>) {
        tokio::pin!(stop);
        let mut timer = interval(self.world.pace.tick);
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
        while !self.house.as_ref().is_some_and(|house| house.moved) {
            tokio::select! {
                () = &mut stop => break,
                Some(Ok((machine, number))) = self.gone.join_next(), if !self.gone.is_empty() => {
                    if self.lines.get(&machine).is_some_and(|line| line.number == number) {
                        self.close(&machine).await;
                    }
                }
                Some((person, sealed)) = stamped(&mut self.people) => {
                    if let Some(store) = &mut self.store
                        && let Err(problem) = store.keep_person(&person, sealed.as_deref()).await
                    {
                        error!(%person, "登录凭据没存下来，重启后要重新登录。{problem}");
                    }
                }
                Some((repo, news)) = self.news.recv() => match news {
                    Heard::Observed(order,generation,observation) => {
                        if let Some(shop) = self.shops.get_mut(&repo)
                            && let Some((_,current)) = shop.inspecting.remove(&order)
                            && current.load(Ordering::Acquire) {
                            self.hear(&repo, Event::Observed{order,generation,observation}).await;
                        }
                    }
                    Heard::Surveyed(order, pulls) => {
                        if let Some(shop) = self.shops.get_mut(&repo) {
                            shop.surveying = None;
                        }
                        self.hear(&repo, Event::Surveyed { order, pulls }).await;
                    }
                    Heard::Event(event) => self.hear(&repo, *event).await,
                    Heard::Proposal(proposal) => {
                        if let Some(shop) = self.shops.get_mut(&repo) {
                            shop.proposal = proposal;
                        }
                        self.feed.changed();
                    }
                    Heard::Settled(answer) => answer(),
                },
                Some(Ok(checked)) = self.checks.join_next(), if !self.checks.is_empty() => {
                    self.record(checked).await;
                }
                Some(_) = self.visits.join_next(), if !self.visits.is_empty() => {}
                _ = timer.tick() => {
                    drop(self.apply(None, Event::Ticked).await);
                    for (repo,shop) in &mut self.shops {
                        if let Ok(factory) = self.works.at(repo) {
                            for order in factory.orders().filter(|o| o.formal().is_some()) {
                                shop.inspect(factory,order);
                            }
                        }
                    }
                },
                request = requests.recv() => match request {
                    Some(request) => self.handle(request).await,
                    None => break,
                },
            }
        }
        (self.house, self.store)
    }

    async fn handle(&mut self, request: Request) {
        match request {
            Request::Ask { ask, reply } => answer(reply, self.ask(ask).await),
            Request::Attach { run, machine, session, reply } => {
                answer(reply, self.apply(None, Event::Attached { run, machine, session }).await);
            }
            Request::Prompted { run, machine, prompt, reply } => {
                answer(reply, self.apply(None, Event::Prompted { run, machine, prompt }).await);
            }
            Request::Questioned { run, machine, question, reply } => {
                let receipt = self.question(run.clone(), machine, question).await;
                info!(%run, accepted = receipt.is_ok(), "会话有问题要问");
                answer(reply, receipt);
            }
            Request::Heard { run, machine, number, reply } => {
                answer(reply, self.apply(None, Event::Heard { run, machine, number }).await);
            }
            Request::Nudged { run, machine, number, reply } => {
                answer(reply, self.apply(None, Event::Nudged { run, machine, number }).await);
            }
            Request::Tidied { run, machine, reply } => {
                info!(%run, %machine, "工作目录清掉了");
                answer(reply, self.apply(None, Event::Tidied { run, machine }).await);
            }
            Request::MayPush { run, machine, session, reply } => {
                answer(reply, self.may_push(&run, &machine, &session).await);
            }
            Request::Pushed { run, machine, code, reply } => {
                info!(%run, commits = code.commits, files = code.files, "推了代码");
                answer(reply, self.apply(None, Event::Pushed { run, machine, code }).await);
            }
            Request::Inputs { run, machine, reply } => answer(reply, self.inputs(&run, &machine)),
            Request::Offer { run, machine, offers, reply } => {
                answer(reply, self.offer(&run, machine, offers).await);
            }
            Request::Check { run, machine, reply } => self.check(run, machine, reply),
            Request::Link { run, number, reply } => answer(reply, self.link(&run, number)),
            Request::Finish { run, machine, outcome, reply } => {
                let result = self.finish(run.clone(), machine, outcome).await;
                info!(%run, accepted = result.is_ok(), "收到结果");
                answer(reply, result);
            }
            Request::Listen { machine, version, can_renew, reply } => {
                self.works.can_renew(&machine, can_renew);
                answer(reply, self.listen(machine, version).await);
            }
            Request::Show { run, reply } => answer(reply, self.works.run(&run).cloned()),
            Request::WayIn { state, reply } => {
                let way = self.door.as_ref().map(|door| door.way_in(&state));
                answer(reply, way.ok_or(Trouble::NoLogin));
            }
            Request::Who { code, reply } => {
                self.visit(reply, async move |door| door.who(&code).await);
            }
            Request::At { repo, local } => self.local(repo, local).await,
            Request::Directory { reply } => {
                let home = self.supply.as_ref().and_then(Supply::first).cloned();
                answer(reply, Directory { repos: self.works.repos().cloned().collect(), home });
            }
            Request::Projects { repos, reply } => {
                answer(reply, repos.iter().filter_map(|repo| self.summary(repo)).collect());
            }
            Request::Whose { run, reply } => answer(reply, self.works.home_of(&run).cloned()),
            Request::Checkouts { machine, reply } => answer(reply, self.checkouts(&machine)),
            Request::Known { person, reply } => {
                self.visit(reply, async move |door| Ok(door.knows(&person).await));
            }
            Request::Offers { person, reply } => {
                self.visit(reply, async move |door| {
                    let offers = door.offers(&person).await?.into_iter();
                    let repos = offers.map(|offer| Offered { repo: offer.repo, private: offer.private });
                    let (known, more_url) = (door.knows(&person).await, door.more().await?);
                    Ok(Offers { known, repos: repos.collect(), more_url })
                });
            }
            Request::Peek { repo, reply } => self.peek(&repo, reply),
            Request::Find { repo, reply } => {
                self.visit(reply, async move |door| door.find(&repo).await);
            }
            Request::Standing { repo, person, reply } => {
                self.visit(reply, async move |door| {
                    Ok(match door.role(&repo, &person).await? {
                        None => Standing::Outsider,
                        Some(Role::Writer) => Standing::Writer,
                        Some(Role::Admin) => Standing::Admin,
                    })
                });
            }
            Request::Machines { measure, reply } => answer(reply, self.stations(measure)),
            Request::Probed { machine, token, reply } => {
                if let Some(network) = self.networks.get_mut(&machine) {
                    network.receive(&token, Instant::now());
                }
                answer(reply, ());
            }
            Request::Arrange(arrange) => self.arrange(arrange).await,
            Request::Chore(chore) => self.chore(chore).await,
        }
    }

    async fn chore(&mut self, chore: Chore) {
        match (&mut self.house, &mut self.store) {
            (Some(house), Some(store)) => house.chore(store, self.works.unfinished(), chore).await,
            (_, _) => chore.refuse(Hitch::Fixed),
        }
    }

    async fn local(&mut self, repo: RepoId, local: Local) {
        let Ok(factory) = self.works.at(&repo) else { return };
        match local {
            Local::Place { key, spec, by, pipeline, reply } => {
                self.place(repo, (key, spec, by, pipeline), reply).await;
            }
            Local::Command { order, key, by, command, reply } => {
                answer(reply, self.command(&repo, order, (key, by, command)).await);
            }
            Local::Orders { reply } => {
                answer(reply, factory.orders().map(|order| self.shown(&repo, order)).collect());
            }
            Local::Order { order, reply } => {
                answer(reply, factory.order(order).map(|order| self.shown(&repo, order)));
            }
            Local::Shop { reply } => {
                answer(reply, self.front(&repo, factory));
            }
            Local::Follow { after, reply } => {
                let (backlog, coming) = self.feed.follow(&repo, after);
                answer(reply, Following { backlog, coming });
            }
            Local::Entries { order, reply } => {
                let entries = match &mut self.store {
                    None => Ok(self.feed.about(&repo, order)),
                    Some(store) => store.entries(&repo, order).await.map_err(|problem| {
                        error!("读不了事件。{problem}");
                        Trouble::Store
                    }),
                };
                answer(reply, entries);
            }
            Local::Bench { reply } => answer(reply, self.bench(&repo, factory)),
            Local::Edit { edit, seen, by, reply } => {
                self.entrust(&repo, reply, |reply| Errand::Edit { edit, seen, by, reply });
            }
            Local::Accept { number, reply } => {
                self.entrust(&repo, reply, |reply| Errand::Accept { number, reply });
            }
            Local::Withdraw { number, reply } => {
                self.entrust(&repo, reply, |reply| Errand::Withdraw { number, reply });
            }
            Local::Skills { reply } => self.entrust(&repo, reply, |reply| Errand::Skills { reply }),
            Local::Skill { name, reply } => self.entrust(&repo, reply, |reply| Errand::Skill { name, reply }),
            Local::Recheck { machine, reply } => {
                info!(%repo, %machine, "再查一次缺不缺东西");
                answer(reply, self.apply(Some(&repo), Event::Rechecked { machine }).await);
            }
            Local::Sessions { sessions, reply } => {
                answer(reply, self.apply(Some(&repo), Event::SessionsChanged { sessions }).await);
            }
            Local::Review { policy, reply } => {
                answer(reply, self.apply(Some(&repo), Event::ReviewChanged { policy }).await);
            }
            Local::Choose { step, model, reply } => {
                answer(reply, self.apply(Some(&repo), Event::Chosen { step, model }).await);
            }
        }
    }

    async fn arrange(&mut self, arrange: Arrange) {
        match arrange {
            Arrange::Join { machine, reply } => answer(reply, self.join(machine).await),
            Arrange::Rekey { machine, reply } => answer(reply, self.rekey(machine).await),
            Arrange::Admit { machine, key, reply } => answer(reply, self.admit(machine, key).await),
            Arrange::Tune { machine, tuning, at, reply } => {
                info!(%machine, enabled = tuning.enabled, slots = ?tuning.slots, "改机器的设置");
                answer(reply, self.tune(machine, tuning, at).await);
            }
            Arrange::Add { repo, given, reply } => answer(reply, self.add(repo, given).await),
            Arrange::Shut { repo, reply } => answer(reply, self.shut(&repo).await),
            Arrange::Give { repo, given, reply } => answer(reply, self.give(&repo, given).await),
            Arrange::Leave { machine, reply } => {
                let left = self.apply(None, Event::Left { machine: machine.clone() }).await;
                if left.is_ok() {
                    info!(%machine, "移除了机器");
                    self.keys.revoke(&machine);
                    self.networks.remove(&machine);
                    self.hang_up(&machine).await;
                }
                answer(reply, left);
            }
            Arrange::Prepared { machine, repo, project, reply } => {
                let repo = repo
                    .or_else(|| self.checkouts(&machine).into_iter().next().map(|checkout| checkout.repo));
                info!(%machine, ?repo, ?project, "项目的情况");
                answer(reply, self.apply(repo.as_ref(), Event::Prepared { machine, project }).await);
            }
            Arrange::Look { machine, reply } => self.look(machine, reply),
            Arrange::Looked { machine, look, catalog, reply } => {
                let asked = self.looking.remove(&look);
                let mine = asked.filter(|looking| looking.machine == machine);
                let receipt = if mine.is_some() { Receipt::Applied } else { Receipt::AlreadyDone };
                if let Some(looking) = mine {
                    answer(looking.reply, Ok(catalog));
                }
                answer(reply, receipt);
            }
        }
    }

    async fn tune(
        &mut self,
        machine: MachineId,
        tuning: a3_core::Tuning,
        at: Option<RepoId>,
    ) -> Result<Receipt, Refusal> {
        let lent: Vec<_> = self.works.given_to(&machine).cloned().collect();
        let alone = if let [only] = lent.as_slice() { Some(only.clone()) } else { None };
        let site = at.or(alone).and_then(|repo| self.works.site(&repo));
        if let Some(mut site) = site.filter(|site| site.given.contains_key(&machine)) {
            if !tuning.is_sound() {
                return Err(Refusal::BadTuning);
            }
            site.given.insert(machine.clone(), tuning.pipelines.clone());
            let moves = self.works.give(&site.repo, site.given, (self.world.now_ms)())?;
            self.keep().await;
            self.act(moves).await;
        } else if tuning.pipelines.is_some() {
            return Err(Refusal::WhichRepo);
        }
        self.apply(None, Event::Tuned { machine, tuning }).await
    }

    async fn add(&mut self, repo: RepoId, given: Given) -> Result<Receipt, Trouble> {
        if let Some(unknown) = given.keys().find(|machine| self.works.machine(machine).is_none()) {
            return Err(Refusal::UnknownMachine(unknown.clone()).into());
        }
        let store = self.store.as_mut().ok_or(Trouble::NoStore)?;
        let kept = store.of(&repo).await.map_err(|problem| {
            error!("读不了这个项目以前的订单。{problem}");
            Trouble::Store
        })?;
        let machines: Vec<_> = given.keys().cloned().collect();
        self.open_shop(
            Site {
                repo: repo.clone(),
                given,
                fits: BTreeMap::new(),
                sessions: Box::default(),
                review: a3_core::ReviewPolicy::default(),
            },
            kept,
        )
        .await?;
        info!(%repo, machines = machines.len(), "加了项目");
        for machine in machines {
            self.hang_up(&machine).await;
        }
        self.feed.changed();
        Ok(Receipt::Applied)
    }

    async fn shut(&mut self, repo: &RepoId) -> Result<Receipt, Refusal> {
        let machines = self.works.site(repo).map(|site| site.given).unwrap_or_default();
        self.works.shut(repo)?;
        self.shops.remove(repo);
        self.keep().await;
        info!(%repo, "移除了项目");
        for machine in machines.into_keys() {
            self.hang_up(&machine).await;
        }
        self.feed.changed();
        Ok(Receipt::Applied)
    }

    async fn give(&mut self, repo: &RepoId, given: Given) -> Result<Receipt, Refusal> {
        let before = self.works.site(repo).map(|site| site.given).unwrap_or_default();
        let moves = self.works.give(repo, given.clone(), (self.world.now_ms)())?;
        info!(%repo, machines = given.len(), "改了给项目用的机器");
        self.keep().await;
        self.act(moves).await;
        let changed = before.keys().filter(|machine| !given.contains_key(*machine));
        let changed: Vec<_> =
            changed.chain(given.keys().filter(|machine| !before.contains_key(*machine))).cloned().collect();
        for machine in changed {
            self.hang_up(&machine).await;
        }
        self.feed.changed();
        Ok(Receipt::Applied)
    }

    fn peek(&mut self, repo: &RepoId, reply: oneshot::Sender<Result<Shopfront, Trouble>>) {
        let workspace = self.supply.as_ref().map(|supply| supply.workspace(repo, None));
        let Some(workspace) = workspace else { return answer(reply, Err(Trouble::NoWorkspace)) };
        self.visits.spawn(async move {
            let seen = async {
                let mut workspace = workspace?;
                let repo_url = workspace.url();
                let foreman = false;
                let config = match workspace.configure().await? {
                    Some(Event::Configured { config, .. }) => Some(config),
                    _ => None,
                };
                Ok(Shopfront { repo_url, config, foreman })
            };
            let seen: Result<_, GitHubError> = seen.await;
            answer(reply, seen.map_err(|problem| Trouble::GitHub(problem.to_string())));
        });
    }

    fn checkouts(&self, machine: &MachineId) -> Vec<Checkout> {
        let shared =
            |repo: &RepoId| self.works.repos().filter(|other| other.name() == repo.name()).count() > 1;
        let mut checkouts: Vec<_> = self
            .works
            .given_to(machine)
            .map(|repo| Checkout {
                repo: repo.clone(),
                name: if shared(repo) { repo.as_str().replace('/', ".") } else { repo.name().to_owned() },
            })
            .collect();
        let first = self.supply.as_ref().and_then(Supply::first);
        checkouts.sort_by_key(|checkout| Some(&checkout.repo) != first);
        checkouts
    }

    async fn may_push(
        &mut self,
        run: &RunId,
        machine: &MachineId,
        session: &a3_core::SessionId,
    ) -> Result<Push, Refusal> {
        let order = self.works.home(run).may_push(run, machine, session)?;
        let repo = self.works.home_of(run).cloned().ok_or(Refusal::NoCodeHere)?;
        let author = self.author(Some(&repo), Some(order)).await;
        let placed = self.works.at(&repo).ok().and_then(|factory| factory.order(order));
        let person = placed.ok_or(Refusal::UnknownOrder(order))?.by.clone();
        Ok(Push { repo, order, person, author })
    }

    async fn author(&mut self, repo: Option<&RepoId>, order: Option<OrderId>) -> Option<Author> {
        let by = self.works.at(repo?).ok()?.order(order?)?.by.clone();
        let wallet = self.door.as_ref()?.wallet();
        let a3_github::Author { name, email } = wallet.author(&by).await?;
        Some(Author { name, email })
    }

    fn entrust<T>(
        &self,
        repo: &RepoId,
        reply: oneshot::Sender<Result<T, Trouble>>,
        errand: impl FnOnce(oneshot::Sender<Result<T, Trouble>>) -> Errand,
    ) {
        match self.shops.get(repo) {
            Some(shop) => shop.desk.send(errand(reply)),
            None => answer(reply, Err(Trouble::NoWorkspace)),
        }
    }

    fn front(&self, repo: &RepoId, factory: &Factory) -> Shopfront {
        let repo_url = self.shops.get(repo).map(|shop| shop.url.clone()).unwrap_or_default();
        Shopfront { repo_url, config: factory.config().cloned(), foreman: factory.foreman().is_some() }
    }

    fn summary(&self, repo: &RepoId) -> Option<Summary> {
        let factory = self.works.at(repo).ok()?;
        let given = self.works.site(repo)?.given;
        let working = factory
            .orders()
            .filter(|order| matches!(order.stage, Stage::Working { .. }) || order.reviewer().is_some())
            .count();
        Some(Summary {
            repo: repo.clone(),
            shop: self.front(repo, factory),
            working,
            asking: factory.orders().filter(|order| waits(order).is_some()).count(),
            waiting: factory.orders().filter_map(waits).take(WAITING_SHOWN).collect(),
            doing: factory.orders().filter_map(goes_on).take(WAITING_SHOWN).collect(),
            online: self
                .works
                .machines()
                .filter(|(machine, on)| *on && given.contains_key(&machine.id))
                .count(),
            machines: given.into_keys().collect(),
        })
    }

    fn shown(&self, repo: &RepoId, order: &Order) -> Shown {
        let factory = self.works.at(repo).ok();
        let run = if let Stage::Working { run, .. } = &order.stage { self.works.run(run) } else { None };
        let machine = run.map(|run| run.machine.clone());
        let hearing = factory.is_some_and(|factory| factory.hearing(order.id).is_some());
        let wait = factory.and_then(|factory| factory.wait(order));
        Shown { order: order.clone(), wait, hearing, machine }
    }

    fn stations(&mut self, measure: bool) -> Vec<Station> {
        let now = Instant::now();
        if measure {
            for (machine, line) in &self.lines {
                if let Some(network) = self.networks.get_mut(machine) {
                    network.probe(&line.calls, now);
                }
            }
        }
        let stations = self.works.machines().map(|(machine, online)| Station {
            network: measure.then(|| {
                self.networks.get(&machine.id).unwrap_or(&Network::default()).view(
                    online,
                    machine.seen_at_ms,
                    now,
                )
            }),
            machine: machine.clone(),
            online,
            renewal: self.works.renewal(&machine.id, (self.world.now_ms)()),
            lent: self.works.given_to(&machine.id).filter_map(|repo| self.lent(repo, &machine.id)).collect(),
            doing: self.doings(&machine.id),
        });
        stations.collect()
    }

    fn lent(&self, repo: &RepoId, machine: &MachineId) -> Option<Lent> {
        let pipelines = self.works.site(repo)?.given.remove(machine)?;
        let factory = self.works.at(repo).ok()?;
        let (project, fit) = (factory.project(machine).cloned(), factory.fit(machine).cloned());
        Some(Lent { repo: repo.clone(), project, pipelines, fit })
    }

    fn doings(&self, machine: &MachineId) -> Vec<Doing> {
        let doing = self.works.doing(machine).into_iter().filter_map(|(repo, order)| {
            let order = self.works.at(&repo).ok()?.order(order)?;
            self.doing(repo, order, machine)
        });
        doing.collect()
    }

    fn doing(&self, repo: RepoId, order: &Order, machine: &MachineId) -> Option<Doing> {
        if let Some(a3_core::Phase::Working { since_ms, .. }) = order.formal().map(|review| &review.phase) {
            return Some(Doing {
                repo,
                order: order.id,
                title: order.spec.title().to_owned(),
                step: "正式 PR 独立评审".into(),
                since_ms: *since_ms,
                prompted: false,
            });
        }
        if let Some(since_ms) = order.gazed_since() {
            return Some(Doing {
                repo,
                order: order.id,
                title: order.spec.title().to_owned(),
                step: "工头在看".into(),
                since_ms,
                prompted: false,
            });
        }
        let Stage::Working { step, run, since_ms, held, asked, .. } = &order.stage else { return None };
        self.works.run(run).filter(|run| run.machine == *machine)?;
        let step = order.pipeline.step(step).map(|step| step.name.clone()).unwrap_or_default();
        Some(Doing {
            repo,
            order: order.id,
            title: order.spec.title().to_owned(),
            step,
            since_ms: *since_ms,
            prompted: held.is_some() || asked.is_some(),
        })
    }

    fn bench(&self, repo: &RepoId, factory: &Factory) -> Bench {
        let mut running: BTreeMap<PipelineId, usize> = BTreeMap::new();
        for order in factory.orders().filter(|order| order.is_open()) {
            *running.entry(order.pipeline.id.clone()).or_default() += 1;
        }
        let chosen = factory.models().iter();
        Bench {
            sessions: factory.sessions().clone(),
            review: factory.review_policy().clone(),
            commit: factory.commit().map(ToOwned::to_owned),
            config: factory.config().cloned(),
            chosen: chosen.map(|(step, model)| (step.clone(), model.clone())).collect(),
            running: running.into_iter().collect(),
            proposal: self.shops.get(repo).and_then(|shop| shop.proposal.clone()),
        }
    }

    async fn join(&mut self, machine: MachineId) -> Result<String, Trouble> {
        if self.store.is_none() {
            return Err(Trouble::NoStore);
        }
        self.apply(None, Event::Joined { machine: machine.clone() }).await?;
        if let Some(supply) = &self.supply {
            supply.screen.learn(machine.as_str());
        }
        self.welcome(&machine).await;
        info!(%machine, "加了机器");
        self.new_key(machine).await
    }

    async fn rekey(&mut self, machine: MachineId) -> Result<String, Trouble> {
        if self.works.machine(&machine).is_none() {
            return Err(Refusal::UnknownMachine(machine).into());
        }
        info!(%machine, "换了接入码");
        self.new_key(machine).await
    }

    async fn admit(&mut self, machine: MachineId, key: String) -> Result<Receipt, Trouble> {
        if self.lines.contains_key(&machine) {
            return Err(Refusal::RepeatedMachine(machine).into());
        }
        if self.works.machine(&machine).is_none() {
            self.join(machine.clone()).await?;
        }
        info!(%machine, "同意接入");
        self.keep_key(machine, key).await?;
        Ok(Receipt::Applied)
    }

    async fn new_key(&mut self, machine: MachineId) -> Result<String, Trouble> {
        let code = new_code();
        self.keep_key(machine, fingerprint(&code)).await?;
        Ok(code)
    }

    async fn keep_key(&mut self, machine: MachineId, key: String) -> Result<(), Trouble> {
        if let Some(known) = self.works.machine(&machine)
            && known.tuning.full_access
        {
            let tuning = a3_core::Tuning { full_access: false, ..known.tuning.clone() };
            self.apply(None, Event::Tuned { machine: machine.clone(), tuning }).await?;
        }
        let store = self.store.as_mut().ok_or(Trouble::NoStore)?;
        store.give_key(&machine, &key).await.map_err(|problem| {
            error!("接入码没存下来。{problem}");
            Trouble::Store
        })?;
        self.keys.admit(machine.clone(), key);
        self.hang_up(&machine).await;
        Ok(())
    }

    async fn hang_up(&mut self, machine: &MachineId) {
        if self.lines.contains_key(machine) {
            self.close(machine).await;
        }
    }

    fn look(&mut self, machine: MachineId, reply: oneshot::Sender<Result<Catalog, Trouble>>) {
        self.looking.retain(|_, looking| !looking.reply.is_closed());
        let look = new_state();
        let line = self.lines.get(&machine);
        if line.is_some_and(|line| line.calls.try_send(Call::Look(look.clone())).is_ok()) {
            self.looking.insert(look, Looking { machine, reply });
        } else {
            answer(reply, Err(Trouble::Away(machine)));
        }
    }

    fn visit<T, V>(
        &mut self,
        reply: oneshot::Sender<Result<T, Trouble>>,
        asking: impl FnOnce(Door) -> V + Send + 'static,
    ) where
        T: Send + 'static,
        V: Future<Output = Result<T, GitHubError>> + Send + 'static,
    {
        let Some(door) = self.door.clone() else { return answer(reply, Err(Trouble::NoLogin)) };
        self.visits.spawn(async move {
            let found = asking(door).await.map_err(|problem| {
                warn!("登录没成功。{problem}");
                Trouble::GitHub(problem.to_string())
            });
            answer(reply, found);
        });
    }

    async fn ask(&mut self, ask: Ask) -> Result<RunId, Trouble> {
        if !ask.expects.is_empty() && self.storage.is_none() {
            return Err(Trouble::NoStorage);
        }
        let run = (self.world.new_run)();
        self.apply(None, Event::Asked { run: run.clone(), ask }).await?;
        info!(%run, "派出一句话");
        Ok(run)
    }

    async fn place(
        &mut self,
        repo: RepoId,
        (key, spec, by, pipeline): (OrderKey, Spec, Person, Option<PipelineId>),
        reply: Placing,
    ) {
        let placed = if self.storage.is_none() && self.needs_storage(&repo, pipeline.as_ref()) {
            Err(Trouble::NoStorage)
        } else {
            let placed = Event::Placed { key: key.clone(), spec, by, pipeline };
            self.apply(Some(&repo), placed).await.map_err(Trouble::from)
        };
        if let Err(trouble) = placed {
            return answer(reply, Err(trouble));
        }
        let waiting = self.placing.entry((repo, key)).or_default();
        waiting.retain(|reply| !reply.is_closed());
        waiting.push(reply);
        self.settle();
    }

    fn needs_storage(&self, repo: &RepoId, pipeline: Option<&PipelineId>) -> bool {
        let config = self.works.at(repo).ok().and_then(Factory::config);
        let config = config.and_then(|config| config.as_ref().ok());
        let pipelines = config.into_iter().flat_map(|config| &config.pipelines);
        let chosen = pipelines.filter(|known| pipeline.is_none_or(|pipeline| known.id == *pipeline));
        chosen.flat_map(|pipeline| &pipeline.steps).any(|step| match &step.kind {
            a3_core::StepKind::Session { output, .. } => output.iter().any(|kind| *kind != FileKind::Code),
            a3_core::StepKind::Human => false,
        })
    }

    async fn command(
        &mut self,
        repo: &RepoId,
        order: OrderId,
        (key, by, command): (CommandKey, Person, Command),
    ) -> Result<Shown, Trouble> {
        self.screen([command.note()])?;
        let run = (self.world.new_run)();
        info!(%repo, %order, %by, command = ?command.kind(), "收到操作");
        self.apply(Some(repo), Event::Commanded { order, key, by, command, run }).await?;
        let order = self.works.at(repo)?.order(order).ok_or(Refusal::UnknownOrder(order))?;
        Ok(self.shown(repo, order))
    }

    async fn hear(&mut self, repo: &RepoId, event: Event) {
        let configured = matches!(event, Event::Configured { .. });
        if let Event::WriteFailed { write: Write::Issue(placing), reason } = &event {
            for reply in self.placing.remove(&(repo.clone(), placing.key.clone())).unwrap_or_default() {
                answer(reply, Err(Trouble::GitHub(reason.clone())));
            }
        }
        if let Err(refusal) = self.apply(Some(repo), event).await {
            warn!(%repo, "GitHub 上的变化对不上。{refusal}");
        }
        if configured {
            self.feed.changed();
        }
        self.settle();
    }

    fn settle(&mut self) {
        for ((repo, key), replies) in std::mem::take(&mut self.placing) {
            let factory = self.works.at(&repo).ok();
            let order = factory.and_then(|factory| factory.orders().find(|order| order.key == key));
            match order {
                Some(order) => {
                    for reply in replies {
                        answer(reply, Ok(self.shown(&repo, order)));
                    }
                }
                None => drop(self.placing.insert((repo, key), replies)),
            }
        }
    }

    async fn finish(&mut self, run: RunId, machine: MachineId, outcome: Outcome) -> Result<Receipt, Trouble> {
        let ordered = self.is_ordered(&run);
        let outcome = match outcome {
            Outcome::Answered { session, answer }
                if self.works.run(&run).is_some_and(|r| r.kind.reports()) =>
            {
                if self.screen([answer.as_str()]).is_err() {
                    Outcome::Failed { session: Some(session), reason: HIDDEN.into() }
                } else {
                    Outcome::Answered { session, answer }
                }
            }
            Outcome::Delivered(mut delivery) if ordered => {
                delivery.used =
                    delivery.used.filter(|used| used.len() <= 200 && self.screen([&**used]).is_ok());
                let checks = delivery.checks.iter().flat_map(|check| [&check.what, &check.note]);
                let about = delivery.title.iter().chain(&delivery.description);
                let texts = [&delivery.note].into_iter().chain(about).chain(checks);
                self.screen(texts.map(String::as_str))?;
                Outcome::Delivered(delivery)
            }
            Outcome::Failed { session, reason } if ordered && self.screen([reason.as_str()]).is_err() => {
                Outcome::Failed { session, reason: HIDDEN.to_owned() }
            }
            other @ (Outcome::Delivered(_)
            | Outcome::Failed { .. }
            | Outcome::Answered { .. }
            | Outcome::Unfit { .. }) => other,
        };
        let (again, by) = (run.clone(), machine.clone());
        let finished = self.apply(None, Event::Finished { run, machine, outcome }).await;
        if matches!(finished, Err(Refusal::Unheard(_))) {
            drop(self.apply(None, Event::Saw { run: again, machine: by }).await);
        }
        Ok(finished?)
    }

    async fn question(
        &mut self,
        run: RunId,
        machine: MachineId,
        question: Question,
    ) -> Result<Receipt, Trouble> {
        let choices = question.choices.iter().flat_map(|choice| [&choice.label, &choice.about]);
        self.screen([&question.text].into_iter().chain(choices).map(String::as_str))?;
        Ok(self.apply(None, Event::Questioned { run, machine, question }).await?)
    }

    fn is_ordered(&self, run: &RunId) -> bool {
        self.works.run(run).is_some_and(|run| run.order.is_some())
    }

    fn screen<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> Result<(), Trouble> {
        let Some(supply) = &self.supply else { return Ok(()) };
        let mut texts = texts.into_iter();
        texts.try_for_each(|text| supply.screen.check(text)).map_err(|leak| {
            info!(what = leak.what(), "有不能公开的内容，退回去改");
            Trouble::NotPublic(leak.to_string())
        })
    }

    async fn offer(
        &mut self,
        run: &RunId,
        machine: MachineId,
        offers: Vec<Offer>,
    ) -> Result<Vec<Ticket>, Trouble> {
        let storage = self.storage.clone().ok_or(Trouble::NoStorage)?;
        if self.is_ordered(run) {
            self.screen(offers.iter().map(|offer| offer.name.as_str()))?;
        }
        let names: Vec<_> = offers.iter().map(|offer| offer.name.clone()).collect();
        self.apply(None, Event::Offered { run: run.clone(), machine, offers }).await?;
        let now_ms = (self.world.now_ms)();
        let found = self.works.run(run).into_iter().flat_map(Run::latest);
        let tickets = found.filter(|file| names.contains(&file.offer.name)).map(|file| Ticket {
            number: file.number,
            name: file.offer.name.clone(),
            upload: (!file.stored).then(|| {
                let upload = storage.upload(run, file, now_ms);
                Upload { url: upload.url, headers: upload.headers }
            }),
        });
        Ok(tickets.collect())
    }

    fn inputs(&self, run: &RunId, machine: &MachineId) -> Result<Vec<InputLink>, Trouble> {
        let files = self.works.home(run).inputs(run, machine)?;
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let storage = self.storage.as_ref().ok_or(Trouble::NoStorage)?;
        let now_ms = (self.world.now_ms)();
        let links = files.into_iter().map(|(run, file)| {
            let url = storage.link(&run, &file, now_ms).url;
            InputLink { run, file, url }
        });
        Ok(links.collect())
    }

    fn check(&mut self, run: RunId, machine: MachineId, reply: oneshot::Sender<Result<HandedIn, Trouble>>) {
        let Some(storage) = self.storage.clone() else { return answer(reply, Err(Trouble::NoStorage)) };
        let waiting: Vec<File> = self
            .works
            .run(&run)
            .into_iter()
            .flat_map(Run::latest)
            .filter(|file| !file.stored)
            .cloned()
            .collect();
        let now_ms = (self.world.now_ms)();
        self.checks.spawn(async move {
            let mut found = Ok(Vec::new());
            for file in &waiting {
                match (&mut found, storage.arrived(&run, file, now_ms).await) {
                    (Ok(numbers), Ok(true)) => numbers.push(file.number),
                    (_, Ok(_)) => {}
                    (_, Err(problem)) => {
                        found = Err(problem);
                        break;
                    }
                }
            }
            Checked { run, machine, found, reply }
        });
    }

    async fn record(&mut self, Checked { run, machine, found, reply }: Checked) {
        let result = match found {
            Err(problem) => Err(Trouble::Storage(problem.to_string())),
            Ok(numbers) => {
                info!(%run, arrived = numbers.len(), "核对了交来的文件");
                self.apply(None, Event::Stored { run: run.clone(), machine, numbers })
                    .await
                    .map_err(Trouble::from)
            }
        };
        answer(reply, result.and_then(|_| self.handed_in(run)));
    }

    fn handed_in(&self, run: RunId) -> Result<HandedIn, Trouble> {
        let found = self.works.run(&run).ok_or(Refusal::UnknownRun(run))?;
        let absent = found.latest().filter(|file| !file.stored).map(|file| file.offer.name.clone());
        let missing = found.missing().into_iter().filter(|kind| *kind != FileKind::Code);
        Ok(HandedIn { absent: absent.collect(), missing: missing.collect() })
    }

    fn link(&mut self, run: &RunId, number: u32) -> Result<Link, Trouble> {
        let storage = self.storage.as_ref().ok_or(Trouble::NoStorage)?;
        let file = self.works.home(run).file(run, number).ok_or(Refusal::UnknownFile(number))?;
        let link = storage.link(run, file, (self.world.now_ms)());
        Ok(Link { url: link.url, expires_at_ms: link.expires_at_ms })
    }

    async fn listen(&mut self, machine: MachineId, version: Option<String>) -> Result<Listening, Refusal> {
        let event = Event::Connected { machine: machine.clone(), version };
        let (_, moves) = self.works.apply(None, event, (self.world.now_ms)())?;
        self.keep().await;
        let (mut backlog, mut others): (Vec<Parcel>, Vec<Move>) = (Vec::new(), Vec::new());
        let (mut replies, mut nudges, mut tidies) = (Vec::new(), Vec::new(), Vec::new());
        for Move { repo, action } in moves {
            match action {
                Action::Send { work, .. } => backlog.push(self.parcel(repo, work).await),
                Action::Reply { reply, .. } => replies.push(reply),
                Action::Nudge { remark, .. } => nudges.push(remark),
                Action::Tidy { run, session, .. } => tidies.push((run, session)),
                action @ (Action::Start { .. }
                | Action::Prepare { .. }
                | Action::Renew { .. }
                | Action::Write(_)
                | Action::Drop { .. }) => {
                    others.push(Move { repo, action });
                }
            }
        }
        let repos = self.checkouts(&machine);
        let (calls, coming) = mpsc::channel(LINE_DEPTH);
        let (live, expired) = oneshot::channel();
        self.opened += 1;
        let number = self.opened;
        let far_end = calls.clone();
        let name = machine.clone();
        let watcher = self.gone.spawn(async move {
            far_end.closed().await;
            (name, number)
        });
        info!(%machine, backlog = backlog.len(), "机器连上了");
        self.networks
            .entry(machine.clone())
            .or_default()
            .connected(self.lines.contains_key(&machine), (self.world.now_ms)());
        if let Some(old) = self.lines.insert(machine, Line { number, calls, watcher, _live: live }) {
            old.watcher.abort();
        }
        self.act(others).await;
        Ok(Listening::new(repos, backlog, (replies, nudges), tidies, coming, expired))
    }

    async fn parcel(&mut self, repo: Option<RepoId>, work: Work) -> Parcel {
        let author = if work.review { None } else { self.author(repo.as_ref(), work.order).await };
        Parcel { author, repo, work }
    }

    async fn apply(&mut self, repo: Option<&RepoId>, event: Event) -> Result<Receipt, Refusal> {
        let (receipt, moves) = self.works.apply(repo, event, (self.world.now_ms)())?;
        self.keep().await;
        self.act(moves).await;
        Ok(receipt)
    }

    async fn keep(&mut self) {
        let mut changes = self.works.take_changes();
        for (repo, shop) in &mut self.shops {
            let Ok(factory) = self.works.at(repo) else { continue };
            for (id, (generation, current)) in &shop.inspecting {
                if factory
                    .order(*id)
                    .filter(|o| !o.paused)
                    .and_then(Order::formal)
                    .is_none_or(|review| review.generation != *generation)
                {
                    current.store(false, Ordering::Release);
                }
            }
        }
        let sites = self.works.take_resited();
        let mut entries = Vec::new();
        for (repo, changes) in &mut changes {
            let news = std::mem::take(&mut changes.news);
            entries.extend(repo.as_ref().map(|repo| self.feed.number(repo, news)).unwrap_or_default());
        }
        let yard = changes.iter().find(|(repo, _)| repo.is_none()).map(|(_, changes)| &changes.machines);
        let rearranged = yard.is_some_and(|machines| !machines.is_empty())
            || !sites.is_empty()
            || changes.iter().any(|(_, changes)| !changes.models.is_empty() || !changes.machines.is_empty());
        if let Some(store) = &mut self.store {
            let parts = changes.iter().map(|(repo, changes)| part(&self.works, repo.as_ref(), changes));
            let machines = yard.into_iter().flatten().map(|id| (id, self.works.machine(id)));
            let batch = Batch {
                parts: parts.collect(),
                machines: machines.collect(),
                sites: &sites,
                entries: &entries,
            };
            if !batch.is_empty() {
                let kept = store.save(&batch).await;
                assert!(kept.is_ok(), "没记下来就不能往下走，停下来等重新启动：{kept:?}");
            }
        }
        for (repo, changes) in &changes {
            let Some(repo) = repo else { continue };
            let (Some(shop), Ok(factory)) = (self.shops.get_mut(repo), self.works.at(repo)) else { continue };
            for order in changes.orders.iter().filter_map(|id| factory.order(*id)) {
                if order.formal().is_some_and(|review| {
                    review.block.is_empty()
                        && matches!(
                            review.phase,
                            a3_core::Phase::Inspect | a3_core::Phase::Posting(_) | a3_core::Phase::Posted(_)
                        )
                }) {
                    shop.inspect(factory, order);
                }
            }
        }
        for (repo, shop) in &mut self.shops {
            let next = self.works.at(repo).ok().and_then(Factory::survey);
            if let Some(order) = next.filter(|_| shop.surveying.is_none()) {
                shop.surveying = Some(order);
                shop.desk.send(Errand::Survey(order));
            }
        }
        self.feed.tell(entries);
        if rearranged {
            self.feed.changed();
        }
    }

    async fn act(&mut self, moves: Vec<Move>) {
        let mut waiting = VecDeque::from(moves);
        while let Some(Move { repo, action }) = waiting.pop_front() {
            match action {
                Action::Drop { machine, run } => {
                    if self.lines.contains_key(&machine) {
                        self.dispatch(machine, Call::Drop(run)).await;
                    }
                }
                Action::Send { machine, work } => {
                    let call = Call::Do(Box::new(self.parcel(repo, work).await));
                    self.dispatch(machine, call).await;
                }
                Action::Reply { machine, reply } => {
                    if self.lines.contains_key(&machine) {
                        self.dispatch(machine, Call::Reply(reply)).await;
                    }
                }
                Action::Nudge { machine, remark } => {
                    if self.lines.contains_key(&machine) {
                        self.dispatch(machine, Call::Nudge(remark)).await;
                    }
                }
                Action::Tidy { machine, run, session } => {
                    if self.lines.contains_key(&machine) {
                        self.dispatch(machine, Call::Tidy { run, session }).await;
                    }
                }
                Action::Renew { machine } => {
                    info!(%machine, "叫它更新插件");
                    self.dispatch(machine, Call::Renew).await;
                }
                Action::Prepare { machine } => {
                    let run = (self.world.new_run)();
                    info!(?repo, %machine, %run, "看看缺不缺东西");
                    let preparing = Event::Preparing { machine, run };
                    match self.works.apply(repo.as_ref(), preparing, (self.world.now_ms)()) {
                        Ok((_, moves)) => {
                            self.keep().await;
                            waiting.extend(moves);
                        }
                        Err(refusal) => warn!(?repo, "没法准备。{refusal}"),
                    }
                }
                Action::Start { order } => {
                    let run = (self.world.new_run)();
                    let started = Event::Started { order, run: run.clone() };
                    match self.works.apply(repo.as_ref(), started, (self.world.now_ms)()) {
                        Ok((receipt, moves)) => {
                            self.keep().await;
                            if receipt == Receipt::Applied {
                                info!(?repo, %order, %run, "派出一个节点");
                            }
                            waiting.extend(moves);
                        }
                        Err(refusal) => warn!(?repo, %order, "派不出去。{refusal}"),
                    }
                }
                Action::Write(write) => {
                    if let Some(shop) = repo.and_then(|repo| self.shops.get(&repo)) {
                        shop.desk.send(Errand::Write(write));
                    } else {
                        warn!("没有配工作仓库，这件事先放着");
                    }
                }
            }
        }
    }

    async fn dispatch(&mut self, machine: MachineId, call: Call) {
        let sent = self.lines.get(&machine).is_some_and(|line| line.calls.try_send(call).is_ok());
        if sent {
            return;
        }
        warn!(%machine, "机器收不到指令，断开后重新核对任务");
        if let Some(line) = self.lines.remove(&machine) {
            line.watcher.abort();
        }
        let left = self.works.apply(None, Event::Disconnected { machine }, (self.world.now_ms)());
        assert!(left.is_ok(), "断开总是会被接受");
        self.keep().await;
    }

    async fn close(&mut self, machine: &MachineId) {
        if let Some(line) = self.lines.remove(machine) {
            line.watcher.abort();
        }
        let closed = self.apply(None, Event::Disconnected { machine: machine.clone() }).await;
        assert!(closed.is_ok(), "断开总是会被接受");
        info!(%machine, "机器断开了");
    }
}

fn part<'a>(works: &'a Works, repo: Option<&'a RepoId>, changes: &'a Changes) -> Part<'a> {
    let Some(factory) = repo.and_then(|repo| works.at(repo).ok()) else {
        let runs = changes.runs.iter().filter_map(|id| works.run(id)).collect();
        return Part { runs, ..Part::default() };
    };
    Part {
        repo,
        orders: changes.orders.iter().filter_map(|id| factory.order(*id)).collect(),
        placing: changes.placing.iter().map(|key| (key, factory.placing(key))).collect(),
        runs: changes.runs.iter().filter_map(|id| factory.run(id)).collect(),
        models: changes.models.iter().map(|step| (step, factory.models().get(step))).collect(),
    }
}

async fn stamped(people: &mut Option<mpsc::UnboundedReceiver<Stamped>>) -> Option<Stamped> {
    match people {
        Some(people) => people.recv().await,
        None => None,
    }
}

fn goes_on(order: &Order) -> Option<(OrderId, String, String)> {
    let Stage::Working { step, asked: None, .. } = &order.stage else { return None };
    let step = order.pipeline.step(step)?.name.clone();
    Some((order.id, order.spec.title().to_owned(), step))
}

fn waits(order: &Order) -> Option<(OrderId, String, String)> {
    if let Some(review) = order.formal().filter(|r| r.needs_help()) {
        return Some((order.id, order.spec.title().to_owned(), review.status().to_owned()));
    }
    let what = match &order.stage {
        Stage::Asking { step } => order.pipeline.step(step).map(|step| step.name.clone())?,
        Stage::Stopped { .. } => "停下来了".to_owned(),
        Stage::Advised => "工头拦下来了".to_owned(),
        Stage::Working { asked: Some(_), .. } => "会话想问你".to_owned(),
        Stage::Looking
        | Stage::Waiting { .. }
        | Stage::Opening
        | Stage::Queued { .. }
        | Stage::Working { .. }
        | Stage::Recording
        | Stage::Finishing
        | Stage::Ready
        | Stage::Cancelling
        | Stage::Merged
        | Stage::Cancelled => return None,
    };
    Some((order.id, order.spec.title().to_owned(), what))
}

fn answer<T>(reply: oneshot::Sender<T>, value: T) {
    if reply.send(value).is_err() {
        warn!("问的人已经走了");
    }
}

#[cfg(test)]
mod tests {
    use super::{Engine, Tools, World};
    use a3_core::{Action, MachineId, Move};
    use a3_gateway::{Access, Call};
    use futures_util::StreamExt;

    #[tokio::test]
    async fn full_line_cannot_silently_lose_a_cancellation() {
        let machine = MachineId::parse("worker").expect("机器名");
        let access = Access::parse(&"a".repeat(40), &format!("worker={}", "m".repeat(40))).expect("配置");
        let tools = Tools { storage: None, supply: None, door: None, people: None, store: None, house: None };
        let mut engine = Engine::open(&access, World::real(), tools).await.expect("启动");
        let line = engine.listen(machine.clone(), None).await.expect("连接");
        let calls = &engine.lines.get(&machine).expect("有连接").calls;
        for _ in 0..calls.max_capacity() {
            calls.try_send(Call::Look("query".to_owned())).expect("填满队列");
        }
        let run = (engine.world.new_run)();
        let action = Action::Drop { machine: machine.clone(), run };
        engine.act(vec![Move { repo: None, action }]).await;
        assert!(!engine.lines.contains_key(&machine));
        assert!(line.calls().next().await.is_none());
        let fresh = engine.listen(machine, None).await.expect("重新连接");
        assert!(fresh.open().next().is_none());
    }
}
