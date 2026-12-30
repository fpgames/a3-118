use std::{
    collections::{BTreeMap, VecDeque},
    future::pending,
};

use a3_core::{
    Action, Ask, Command, CommandKey, Event, Factory, File, FileKind, MachineId, Offer, Order, OrderId,
    OrderKey, Outcome, Person, PipelineId, Receipt, Refusal, Run, RunId, Spec, Stage, Write,
};
use a3_files::{Storage, StorageError};
use a3_gateway::{
    Access, Arrange, Bench, Call, Doing, Following, HandedIn, InputLink, Keys, Link, Listening, Request,
    Shopfront, Shown, Standing, Station, Ticket, Trouble, Upload, fingerprint,
};
use a3_github::{Depot, Door, GitHubError, Mirror, Role, Workspace};
use a3_protocol::Catalog;
use a3_store::{Batch, Saved, Store, StoreError};
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinSet},
    time::{MissedTickBehavior, interval},
};
use tracing::{error, info, warn};

use crate::{
    World,
    clerk::{Desk, Errand, Heard},
    feed::Feed,
    world::{new_code, new_state},
};

const LINE_DEPTH: usize = 64;
const HIDDEN: &str = "原因里有不能公开的内容，到那台电脑的会话里看";

struct Line {
    number: u64,
    calls: mpsc::Sender<Call>,
    watcher: AbortHandle,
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
    pub workspace: Option<Workspace>,
    pub door: Option<Door>,
    pub store: Option<Store>,
    pub mirror: Option<Mirror>,
    pub depot: Option<Depot>,
}

pub struct Engine {
    factory: Factory,
    world: World,
    storage: Option<Storage>,
    desk: Option<Desk>,
    door: Option<Door>,
    store: Option<Store>,
    repo_url: String,
    feed: Feed,
    keys: Keys,
    proposal: Option<a3_core::Proposal>,
    looking: BTreeMap<String, Looking>,
    placing: BTreeMap<OrderKey, Vec<Placing>>,
    checks: JoinSet<Checked>,
    visits: JoinSet<()>,
    lines: BTreeMap<MachineId, Line>,
    gone: JoinSet<(MachineId, u64)>,
    opened: u64,
}

impl Engine {
    pub async fn open(access: &Access, world: World, tools: Tools) -> Result<Self, StoreError> {
        let Tools { storage, workspace, door, mut store, mirror: _, depot: _ } = tools;
        let (mut saved, mut recent) = (Saved::default(), Vec::new());
        let keys = access.keys();
        let mut factory = Factory::new(access.machines().filter(|_| store.is_none()).cloned());
        if let Some(store) = &mut store {
            store.adopt(&access.fingerprints()).await?;
            saved = store.load().await?;
            recent = store.recent(Feed::LOADED).await?;
            let kept = &saved.kept;
            info!(orders = kept.orders.len(), runs = kept.runs.len(), "从数据库读回来了");
            keys.replace(saved.keys);
        }
        if workspace.is_some() {
            factory.needs_the_project();
        }
        let actions = factory.restore(saved.kept, (world.now_ms)());
        if let Some(workspace) = &workspace {
            for (machine, _) in factory.machines() {
                workspace.screen().learn(machine.id.as_str());
            }
        }
        let repo_url = workspace.as_ref().map(Workspace::url).unwrap_or_default();
        let desk = workspace.map(|workspace| Desk::open(workspace, world.pace, world.now_ms.clone()));
        let mut engine = Self {
            factory,
            world,
            storage,
            desk,
            door,
            store,
            repo_url,
            feed: Feed::new(recent, saved.last_seq),
            keys,
            proposal: None,
            looking: BTreeMap::new(),
            placing: BTreeMap::new(),
            checks: JoinSet::new(),
            visits: JoinSet::new(),
            lines: BTreeMap::new(),
            gone: JoinSet::new(),
            opened: 0,
        };
        engine.act(actions).await;
        Ok(engine)
    }

    pub async fn run(mut self, mut requests: mpsc::Receiver<Request>, stop: impl Future<Output = ()>) {
        tokio::pin!(stop);
        let mut timer = interval(self.world.pace.tick);
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = &mut stop => break,
                Some(Ok((machine, number))) = self.gone.join_next(), if !self.gone.is_empty() => {
                    if self.lines.get(&machine).is_some_and(|line| line.number == number) {
                        self.close(&machine).await;
                    }
                }
                news = news(&mut self.desk) => match news {
                    Heard::Event(event) => self.hear(*event).await,
                    Heard::Proposal(proposal) => {
                        self.proposal = proposal;
                        self.feed.changed();
                    }
                    Heard::Settled(answer) => answer(),
                },
                Some(Ok(checked)) = self.checks.join_next(), if !self.checks.is_empty() => {
                    self.record(checked).await;
                }
                Some(_) = self.visits.join_next(), if !self.visits.is_empty() => {}
                _ = timer.tick() => drop(self.apply(Event::Ticked).await),
                request = requests.recv() => match request {
                    Some(request) => self.handle(request).await,
                    None => break,
                },
            }
        }
    }

    async fn handle(&mut self, request: Request) {
        match request {
            Request::Ask { ask, reply } => answer(reply, self.ask(ask).await),
            Request::Attach { run, machine, session, reply } => {
                answer(reply, self.apply(Event::Attached { run, machine, session }).await);
            }
            Request::Prompted { run, machine, prompt, reply } => {
                answer(reply, self.apply(Event::Prompted { run, machine, prompt }).await);
            }
            Request::MayPush { run, machine, session, reply } => {
                answer(reply, self.factory.may_push(&run, &machine, &session));
            }
            Request::Pushed { run, machine, code, reply } => {
                info!(%run, commits = code.commits, files = code.files, "推了代码");
                answer(reply, self.apply(Event::Pushed { run, machine, code }).await);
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
            Request::Listen { machine, version, reply } => {
                answer(reply, self.listen(machine, version).await);
            }
            Request::Show { run, reply } => answer(reply, self.factory.run(&run).cloned()),
            Request::Place { key, spec, by, pipeline, reply } => {
                self.place(key, spec, by, pipeline, reply).await;
            }
            Request::Command { order, key, by, command, reply } => {
                answer(reply, self.command(order, key, by, command).await);
            }
            Request::Orders { reply } => {
                answer(reply, self.factory.orders().map(|order| self.shown(order)).collect());
            }
            Request::Order { order, reply } => {
                answer(reply, self.factory.order(order).map(|order| self.shown(order)));
            }
            Request::Shop { reply } => {
                let config = self.factory.config().cloned();
                answer(reply, Shopfront { repo_url: self.repo_url.clone(), config });
            }
            Request::Follow { after, reply } => {
                let (backlog, coming) = self.feed.follow(after);
                answer(reply, Following { backlog, coming });
            }
            Request::Entries { order, reply } => {
                let entries = match &mut self.store {
                    None => Ok(self.feed.about(order)),
                    Some(store) => store.entries(order).await.map_err(|problem| {
                        error!("读不了事件。{problem}");
                        Trouble::Store
                    }),
                };
                answer(reply, entries);
            }
            Request::WayIn { state, reply } => {
                let way = self.door.as_ref().map(|door| door.way_in(&state));
                answer(reply, way.ok_or(Trouble::NoLogin));
            }
            Request::Who { code, reply } => {
                self.visit(reply, async move |door| door.who(&code).await);
            }
            Request::Standing { person, reply } => {
                self.visit(reply, async move |door| {
                    Ok(match door.role(&person).await? {
                        None => Standing::Outsider,
                        Some(Role::Writer) => Standing::Writer,
                        Some(Role::Admin) => Standing::Admin,
                    })
                });
            }
            Request::Machines { reply } => answer(reply, self.stations()),
            Request::Arrange(arrange) => self.arrange(arrange).await,
            Request::Bench { reply } => answer(reply, self.bench()),
            Request::Edit { edit, seen, by, reply } => {
                self.entrust(reply, |reply| Errand::Edit { edit, seen, by, reply });
            }
            Request::Accept { number, reply } => {
                self.entrust(reply, |reply| Errand::Accept { number, reply });
            }
            Request::Withdraw { number, reply } => {
                self.entrust(reply, |reply| Errand::Withdraw { number, reply });
            }
            Request::Skills { reply } => self.entrust(reply, |reply| Errand::Skills { reply }),
            Request::Skill { name, reply } => self.entrust(reply, |reply| Errand::Skill { name, reply }),
        }
    }

    async fn arrange(&mut self, arrange: Arrange) {
        match arrange {
            Arrange::Join { machine, reply } => answer(reply, self.join(machine).await),
            Arrange::Rekey { machine, reply } => answer(reply, self.rekey(machine).await),
            Arrange::Admit { machine, key, reply } => answer(reply, self.admit(machine, key).await),
            Arrange::Tune { machine, tuning, reply } => {
                info!(%machine, enabled = tuning.enabled, slots = tuning.slots, "改机器的设置");
                answer(reply, self.apply(Event::Tuned { machine, tuning }).await);
            }
            Arrange::Leave { machine, reply } => {
                let left = self.apply(Event::Left { machine: machine.clone() }).await;
                if left.is_ok() {
                    info!(%machine, "移除了机器");
                    self.keys.revoke(&machine);
                    self.hang_up(&machine).await;
                }
                answer(reply, left);
            }
            Arrange::Choose { step, model, reply } => {
                answer(reply, self.apply(Event::Chosen { step, model }).await);
            }
            Arrange::Prepared { machine, project, reply } => {
                info!(%machine, ?project, "项目的情况");
                answer(reply, self.apply(Event::Prepared { machine, project }).await);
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

    fn entrust<T>(
        &self,
        reply: oneshot::Sender<Result<T, Trouble>>,
        errand: impl FnOnce(oneshot::Sender<Result<T, Trouble>>) -> Errand,
    ) {
        match &self.desk {
            Some(desk) => desk.send(errand(reply)),
            None => answer(reply, Err(Trouble::NoWorkspace)),
        }
    }

    fn shown(&self, order: &Order) -> Shown {
        let run = if let Stage::Working { run, .. } = &order.stage { self.factory.run(run) } else { None };
        let machine = run.map(|run| run.machine.clone());
        Shown { order: order.clone(), wait: self.factory.wait(order), machine }
    }

    fn stations(&self) -> Vec<Station> {
        let stations = self.factory.machines().map(|(machine, online)| Station {
            machine: machine.clone(),
            online,
            project: self.factory.project(&machine.id).cloned(),
            doing: self.factory.orders().filter_map(|order| self.doing(order, &machine.id)).collect(),
        });
        stations.collect()
    }

    fn doing(&self, order: &Order, machine: &MachineId) -> Option<Doing> {
        let Stage::Working { step, run, since_ms, held, .. } = &order.stage else { return None };
        self.factory.run(run).filter(|run| run.machine == *machine)?;
        let step = order.pipeline.step(step).map(|step| step.name.clone()).unwrap_or_default();
        Some(Doing {
            order: order.id,
            title: order.spec.title().to_owned(),
            step,
            since_ms: *since_ms,
            prompted: held.is_some(),
        })
    }

    fn bench(&self) -> Bench {
        let mut running: BTreeMap<PipelineId, usize> = BTreeMap::new();
        for order in self.factory.orders().filter(|order| order.is_open()) {
            *running.entry(order.pipeline.id.clone()).or_default() += 1;
        }
        let chosen = self.factory.models().iter();
        Bench {
            commit: self.factory.commit().map(ToOwned::to_owned),
            config: self.factory.config().cloned(),
            chosen: chosen.map(|(step, model)| (step.clone(), model.clone())).collect(),
            running: running.into_iter().collect(),
            proposal: self.proposal.clone(),
        }
    }

    async fn join(&mut self, machine: MachineId) -> Result<String, Trouble> {
        if self.store.is_none() {
            return Err(Trouble::NoStore);
        }
        self.apply(Event::Joined { machine: machine.clone() }).await?;
        if let Some(desk) = &self.desk {
            desk.screen.learn(machine.as_str());
        }
        info!(%machine, "加了机器");
        self.new_key(machine).await
    }

    async fn rekey(&mut self, machine: MachineId) -> Result<String, Trouble> {
        if self.factory.machine(&machine).is_none() {
            return Err(Refusal::UnknownMachine(machine).into());
        }
        info!(%machine, "换了接入码");
        self.new_key(machine).await
    }

    async fn admit(&mut self, machine: MachineId, key: String) -> Result<Receipt, Trouble> {
        if self.lines.contains_key(&machine) {
            return Err(Refusal::RepeatedMachine(machine).into());
        }
        if self.factory.machine(&machine).is_none() {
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
        self.apply(Event::Asked { run: run.clone(), ask }).await?;
        info!(%run, "派出一句话");
        Ok(run)
    }

    async fn place(&mut self, key: OrderKey, spec: Spec, by: Person, pipeline: PipelineId, reply: Placing) {
        let placed = if self.desk.is_none() {
            Err(Trouble::NoWorkspace)
        } else if self.storage.is_none() && self.needs_storage(&pipeline) {
            Err(Trouble::NoStorage)
        } else {
            self.apply(Event::Placed { key: key.clone(), spec, by, pipeline }).await.map_err(Trouble::from)
        };
        if let Err(trouble) = placed {
            return answer(reply, Err(trouble));
        }
        let waiting = self.placing.entry(key).or_default();
        waiting.retain(|reply| !reply.is_closed());
        waiting.push(reply);
        self.settle();
    }

    fn needs_storage(&self, pipeline: &PipelineId) -> bool {
        let config = self.factory.config().and_then(|config| config.as_ref().ok());
        let steps = config.and_then(|config| config.find(pipeline)).map(|pipeline| pipeline.steps.as_slice());
        steps.unwrap_or_default().iter().any(|step| match &step.kind {
            a3_core::StepKind::Session { output, .. } => output.iter().any(|kind| *kind != FileKind::Code),
            a3_core::StepKind::Human => false,
        })
    }

    async fn command(
        &mut self,
        order: OrderId,
        key: CommandKey,
        by: Person,
        command: Command,
    ) -> Result<Shown, Trouble> {
        self.screen([command.note()])?;
        let run = (self.world.new_run)();
        info!(%order, %by, command = ?command.kind(), "收到操作");
        self.apply(Event::Commanded { order, key, by, command, run }).await?;
        let order = self.factory.order(order).ok_or(Refusal::UnknownOrder(order))?;
        Ok(self.shown(order))
    }

    async fn hear(&mut self, event: Event) {
        let configured = matches!(event, Event::Configured { .. });
        if let Event::WriteFailed { write: Write::Issue(placing), reason } = &event {
            for reply in self.placing.remove(&placing.key).unwrap_or_default() {
                answer(reply, Err(Trouble::GitHub(reason.clone())));
            }
        }
        if let Err(refusal) = self.apply(event).await {
            warn!("GitHub 上的变化对不上。{refusal}");
        }
        if configured {
            self.feed.changed();
        }
        self.settle();
    }

    fn settle(&mut self) {
        if self.placing.is_empty() {
            return;
        }
        let mut placing = std::mem::take(&mut self.placing);
        for order in self.factory.orders() {
            for reply in placing.remove(&order.key).unwrap_or_default() {
                answer(reply, Ok(self.shown(order)));
            }
        }
        self.placing = placing;
    }

    async fn finish(&mut self, run: RunId, machine: MachineId, outcome: Outcome) -> Result<Receipt, Trouble> {
        let ordered = self.is_ordered(&run);
        let outcome = match outcome {
            Outcome::Delivered(mut delivery) => {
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
            other @ (Outcome::Failed { .. } | Outcome::Answered { .. } | Outcome::Unfit { .. }) => other,
        };
        Ok(self.apply(Event::Finished { run, machine, outcome }).await?)
    }

    fn is_ordered(&self, run: &RunId) -> bool {
        self.factory.run(run).is_some_and(|run| run.order.is_some())
    }

    fn screen<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> Result<(), Trouble> {
        let Some(desk) = &self.desk else { return Ok(()) };
        let mut texts = texts.into_iter();
        texts.try_for_each(|text| desk.screen.check(text)).map_err(|leak| {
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
        self.apply(Event::Offered { run: run.clone(), machine, offers }).await?;
        let now_ms = (self.world.now_ms)();
        let found = self.factory.run(run).into_iter().flat_map(Run::latest);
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
        let files = self.factory.inputs(run, machine)?;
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
            .factory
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
                self.apply(Event::Stored { run: run.clone(), machine, numbers }).await.map_err(Trouble::from)
            }
        };
        answer(reply, result.and_then(|_| self.handed_in(run)));
    }

    fn handed_in(&self, run: RunId) -> Result<HandedIn, Trouble> {
        let found = self.factory.run(&run).ok_or(Refusal::UnknownRun(run))?;
        let absent = found.latest().filter(|file| !file.stored).map(|file| file.offer.name.clone());
        let missing = found.missing().into_iter().filter(|kind| *kind != FileKind::Code);
        Ok(HandedIn { absent: absent.collect(), missing: missing.collect() })
    }

    fn link(&mut self, run: &RunId, number: u32) -> Result<Link, Trouble> {
        let storage = self.storage.as_ref().ok_or(Trouble::NoStorage)?;
        let file = self.factory.file(run, number).ok_or(Refusal::UnknownFile(number))?;
        let link = storage.link(run, file, (self.world.now_ms)());
        Ok(Link { url: link.url, expires_at_ms: link.expires_at_ms })
    }

    async fn listen(&mut self, machine: MachineId, version: Option<String>) -> Result<Listening, Refusal> {
        let event = Event::Connected { machine: machine.clone(), version };
        let (_, actions) = self.factory.apply(event, (self.world.now_ms)())?;
        self.keep().await;
        let (mut backlog, mut others) = (Vec::new(), Vec::new());
        for action in actions {
            match action {
                Action::Send { work, .. } => backlog.push(work),
                other @ (Action::Start { .. } | Action::Write(_) | Action::Drop { .. }) => others.push(other),
            }
        }
        let (calls, coming) = mpsc::channel(LINE_DEPTH);
        self.opened += 1;
        let number = self.opened;
        let far_end = calls.clone();
        let name = machine.clone();
        let watcher = self.gone.spawn(async move {
            far_end.closed().await;
            (name, number)
        });
        info!(%machine, backlog = backlog.len(), "机器连上了");
        if let Some(old) = self.lines.insert(machine, Line { number, calls, watcher }) {
            old.watcher.abort();
        }
        self.act(others).await;
        Ok(Listening { backlog, coming })
    }

    async fn apply(&mut self, event: Event) -> Result<Receipt, Refusal> {
        let (receipt, actions) = self.factory.apply(event, (self.world.now_ms)())?;
        self.keep().await;
        self.act(actions).await;
        Ok(receipt)
    }

    async fn keep(&mut self) {
        let changes = self.factory.take_changes();
        let rearranged = !changes.machines.is_empty() || !changes.models.is_empty();
        let entries = self.feed.number(changes.news);
        if let Some(store) = &mut self.store {
            let batch = Batch {
                orders: changes.orders.iter().filter_map(|id| self.factory.order(*id)).collect(),
                placing: changes.placing.iter().map(|key| (key, self.factory.placing(key))).collect(),
                runs: changes.runs.iter().filter_map(|id| self.factory.run(id)).collect(),
                machines: changes.machines.iter().map(|id| (id, self.factory.machine(id))).collect(),
                models: changes.models.iter().map(|step| (step, self.factory.models().get(step))).collect(),
                entries: &entries,
            };
            if !batch.is_empty() {
                let kept = store.save(&batch).await;
                assert!(kept.is_ok(), "没记下来就不能往下走，停下来等重新启动：{kept:?}");
            }
        }
        self.feed.tell(entries);
        if rearranged {
            self.feed.changed();
        }
    }

    async fn act(&mut self, actions: Vec<Action>) {
        let mut waiting = VecDeque::from(actions);
        while let Some(action) = waiting.pop_front() {
            match action {
                Action::Drop { machine, run } => {
                    if let Some(line) = self.lines.get(&machine) {
                        drop(line.calls.try_send(Call::Drop(run)));
                    }
                }
                Action::Send { machine, work } => {
                    let line = self.lines.get(&machine);
                    let sent = line.is_some_and(|line| line.calls.try_send(Call::Do(Box::new(work))).is_ok());
                    if !sent {
                        warn!(%machine, "发不过去，等它重新连上再发");
                        if let Some(line) = self.lines.remove(&machine) {
                            line.watcher.abort();
                        }
                        let left = self.factory.apply(Event::Disconnected { machine }, (self.world.now_ms)());
                        assert!(left.is_ok(), "断开总是会被接受");
                        self.keep().await;
                    }
                }
                Action::Start { order } => {
                    let run = (self.world.new_run)();
                    let started = Event::Started { order, run: run.clone() };
                    match self.factory.apply(started, (self.world.now_ms)()) {
                        Ok((receipt, actions)) => {
                            self.keep().await;
                            if receipt == Receipt::Applied {
                                info!(%order, %run, "派出一个节点");
                            }
                            waiting.extend(actions);
                        }
                        Err(refusal) => warn!(%order, "派不出去。{refusal}"),
                    }
                }
                Action::Write(write) => {
                    if let Some(desk) = &self.desk {
                        desk.send(Errand::Write(write));
                    } else {
                        warn!("没有配工作仓库，这件事先放着");
                    }
                }
            }
        }
    }

    async fn close(&mut self, machine: &MachineId) {
        if let Some(line) = self.lines.remove(machine) {
            line.watcher.abort();
        }
        let closed = self.apply(Event::Disconnected { machine: machine.clone() }).await;
        assert!(closed.is_ok(), "断开总是会被接受");
        info!(%machine, "机器断开了");
    }
}

async fn news(desk: &mut Option<Desk>) -> Heard {
    match desk {
        Some(desk) => desk.news().await,
        None => pending().await,
    }
}

fn answer<T>(reply: oneshot::Sender<T>, value: T) {
    if reply.send(value).is_err() {
        warn!("问的人已经走了");
    }
}
