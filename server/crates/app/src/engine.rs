use std::{collections::BTreeMap, future::pending};

use a3_core::{
    Action, Ask, Event, Factory, File, MachineId, Offer, Order, OrderKey, Outcome, Receipt, Refusal, Run,
    RunId, Spec, Work, Write, description,
};
use a3_files::{Storage, StorageError};
use a3_gateway::{HandedIn, Link, Listening, Request, Ticket, Trouble, Upload};
use a3_github::Workspace;
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinSet},
};
use tracing::{info, warn};

use crate::{World, clerk::Desk};

const LINE_DEPTH: usize = 64;

struct Line {
    number: u64,
    work: mpsc::Sender<Work>,
    watcher: AbortHandle,
}

struct Checked {
    run: RunId,
    machine: MachineId,
    found: Result<Vec<u32>, StorageError>,
    reply: oneshot::Sender<Result<HandedIn, Trouble>>,
}

type Placing = oneshot::Sender<Result<Order, Trouble>>;

pub struct Engine {
    factory: Factory,
    world: World,
    storage: Option<Storage>,
    desk: Option<Desk>,
    placing: BTreeMap<OrderKey, Vec<Placing>>,
    checks: JoinSet<Checked>,
    lines: BTreeMap<MachineId, Line>,
    gone: JoinSet<(MachineId, u64)>,
    opened: u64,
}

impl Engine {
    pub fn new(
        factory: Factory,
        world: World,
        storage: Option<Storage>,
        workspace: Option<Workspace>,
    ) -> Self {
        let desk = workspace.map(|workspace| Desk::open(workspace, world.pace, world.now_ms.clone()));
        let (lines, gone, checks) = (BTreeMap::new(), JoinSet::new(), JoinSet::new());
        Self { factory, world, storage, desk, placing: BTreeMap::new(), checks, lines, gone, opened: 0 }
    }

    pub async fn run(mut self, mut requests: mpsc::Receiver<Request>, stop: impl Future<Output = ()>) {
        tokio::pin!(stop);
        loop {
            tokio::select! {
                () = &mut stop => break,
                Some(Ok((machine, number))) = self.gone.join_next(), if !self.gone.is_empty() => {
                    if self.lines.get(&machine).is_some_and(|line| line.number == number) {
                        self.close(&machine);
                    }
                }
                event = news(&mut self.desk) => self.hear(event),
                Some(Ok(checked)) = self.checks.join_next(), if !self.checks.is_empty() => self.record(checked),
                request = requests.recv() => match request {
                    Some(request) => self.handle(request),
                    None => break,
                },
            }
        }
    }

    fn handle(&mut self, request: Request) {
        match request {
            Request::Ask { ask, reply } => answer(reply, self.ask(ask)),
            Request::Offer { run, machine, offers, reply } => {
                answer(reply, self.offer(&run, machine, offers));
            }
            Request::Check { run, machine, reply } => self.check(run, machine, reply),
            Request::Link { run, number, reply } => answer(reply, self.link(&run, number)),
            Request::Finish { run, machine, outcome, reply } => {
                let result = self.finish(run.clone(), machine, outcome);
                info!(%run, accepted = result.is_ok(), "收到结果");
                answer(reply, result);
            }
            Request::Listen { machine, reply } => answer(reply, self.listen(machine)),
            Request::Show { run, reply } => answer(reply, self.factory.run(&run).cloned()),
            Request::Place { key, spec, reply } => self.place(key, spec, reply),
            Request::Orders { reply } => answer(reply, self.factory.orders().cloned().collect()),
            Request::Order { order, reply } => answer(reply, self.factory.order(order).cloned()),
            Request::Machines { reply } => {
                let machines = self.factory.machines().map(|(name, online)| (name.clone(), online));
                answer(reply, machines.collect());
            }
        }
    }

    fn ask(&mut self, ask: Ask) -> Result<RunId, Trouble> {
        if !ask.expects.is_empty() && self.storage.is_none() {
            return Err(Trouble::NoStorage);
        }
        let (run, at_ms) = ((self.world.new_run)(), (self.world.now_ms)());
        self.apply(Event::Asked { run: run.clone(), ask, at_ms })?;
        info!(%run, "派出一句话");
        Ok(run)
    }

    fn place(&mut self, key: OrderKey, spec: Spec, reply: Placing) {
        let allowed = match &self.desk {
            None => Err(Trouble::NoWorkspace),
            Some(_) if !spec.expects().is_empty() && self.storage.is_none() => Err(Trouble::NoStorage),
            Some(desk) => [spec.title(), spec.want(), spec.skip(), spec.done()]
                .into_iter()
                .try_for_each(|text| desk.screen.check(text))
                .map_err(|leak| Trouble::NotPublic(leak.to_string())),
        };
        let placed = allowed.and_then(|()| Ok(self.apply(Event::Placed { key: key.clone(), spec })?));
        if let Err(trouble) = placed {
            return answer(reply, Err(trouble));
        }
        let waiting = self.placing.entry(key).or_default();
        waiting.retain(|reply| !reply.is_closed());
        waiting.push(reply);
        self.settle();
    }

    fn hear(&mut self, event: Event) {
        if let Event::WriteFailed { write: Write::Issue { key, .. }, reason } = &event {
            for reply in self.placing.remove(key).unwrap_or_default() {
                answer(reply, Err(Trouble::GitHub(reason.clone())));
            }
        }
        if let Err(refusal) = self.apply(event) {
            warn!("GitHub 上的变化对不上。{refusal}");
        }
        self.settle();
    }

    fn settle(&mut self) {
        for order in self.factory.orders() {
            for reply in self.placing.remove(&order.key).unwrap_or_default() {
                answer(reply, Ok(order.clone()));
            }
        }
    }

    fn finish(&mut self, run: RunId, machine: MachineId, outcome: Outcome) -> Result<Receipt, Trouble> {
        if let Outcome::Answered { answer, .. } = &outcome {
            self.screen(&run, description(answer))?;
        }
        let at_ms = (self.world.now_ms)();
        Ok(self.apply(Event::Finished { run, machine, outcome, at_ms })?)
    }

    fn screen<'a>(&self, run: &RunId, texts: impl IntoIterator<Item = &'a str>) -> Result<(), Trouble> {
        let ordered = self.factory.run(run).is_some_and(|run| run.order.is_some());
        let Some(desk) = self.desk.as_ref().filter(|_| ordered) else { return Ok(()) };
        let mut texts = texts.into_iter();
        texts
            .try_for_each(|text| desk.screen.check(text))
            .map_err(|leak| Trouble::NotPublic(leak.to_string()))
    }

    fn offer(&mut self, run: &RunId, machine: MachineId, offers: Vec<Offer>) -> Result<Vec<Ticket>, Trouble> {
        let storage = self.storage.clone().ok_or(Trouble::NoStorage)?;
        self.screen(run, offers.iter().map(|offer| offer.name.as_str()))?;
        let names: Vec<_> = offers.iter().map(|offer| offer.name.clone()).collect();
        self.apply(Event::Offered { run: run.clone(), machine, offers })?;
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

    fn record(&mut self, Checked { run, machine, found, reply }: Checked) {
        let result = match found {
            Err(problem) => Err(Trouble::Storage(problem.to_string())),
            Ok(numbers) => {
                info!(%run, arrived = numbers.len(), "核对了交来的文件");
                self.apply(Event::Stored { run: run.clone(), machine, numbers }).map_err(Trouble::from)
            }
        };
        answer(reply, result.and_then(|_| self.handed_in(run)));
    }

    fn handed_in(&self, run: RunId) -> Result<HandedIn, Trouble> {
        let found = self.factory.run(&run).ok_or(Refusal::UnknownRun(run))?;
        let absent = found.latest().filter(|file| !file.stored).map(|file| file.offer.name.clone());
        Ok(HandedIn { absent: absent.collect(), missing: found.missing() })
    }

    fn link(&mut self, run: &RunId, number: u32) -> Result<Link, Trouble> {
        let storage = self.storage.as_ref().ok_or(Trouble::NoStorage)?;
        let file = self.factory.file(run, number).ok_or(Refusal::UnknownFile(number))?;
        let link = storage.link(run, file, (self.world.now_ms)());
        Ok(Link { url: link.url, expires_at_ms: link.expires_at_ms })
    }

    fn listen(&mut self, machine: MachineId) -> Result<Listening, Refusal> {
        let (_, actions) = self.factory.apply(Event::Connected { machine: machine.clone() })?;
        let (mut backlog, mut others) = (Vec::new(), Vec::new());
        for action in actions {
            match action {
                Action::Send { work, .. } => backlog.push(work),
                other @ (Action::Start { .. } | Action::Write(_)) => others.push(other),
            }
        }
        let (work, coming) = mpsc::channel(LINE_DEPTH);
        self.opened += 1;
        let number = self.opened;
        let far_end = work.clone();
        let name = machine.clone();
        let watcher = self.gone.spawn(async move {
            far_end.closed().await;
            (name, number)
        });
        info!(%machine, backlog = backlog.len(), "机器连上了");
        if let Some(old) = self.lines.insert(machine, Line { number, work, watcher }) {
            old.watcher.abort();
        }
        self.act(others);
        Ok(Listening { backlog, coming })
    }

    fn apply(&mut self, event: Event) -> Result<Receipt, Refusal> {
        let (receipt, actions) = self.factory.apply(event)?;
        self.act(actions);
        Ok(receipt)
    }

    fn act(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Send { machine, work } => {
                    let sent = self.lines.get(&machine).is_some_and(|line| line.work.try_send(work).is_ok());
                    if !sent {
                        warn!(%machine, "发不过去，等它重新连上再发");
                        self.close(&machine);
                    }
                }
                Action::Start { order } => {
                    let (run, at_ms) = ((self.world.new_run)(), (self.world.now_ms)());
                    match self.apply(Event::Started { order, run: run.clone(), at_ms }) {
                        Ok(_) if self.factory.run(&run).is_some() => info!(%order, %run, "派出一张订单"),
                        Ok(_) => info!(%order, "没有机器在线，先等着"),
                        Err(refusal) => warn!(%order, "派不出去。{refusal}"),
                    }
                }
                Action::Write(write) => {
                    self.desk.as_ref().expect("没有工作仓库就不会有订单").write(write);
                }
            }
        }
    }

    fn close(&mut self, machine: &MachineId) {
        if let Some(line) = self.lines.remove(machine) {
            line.watcher.abort();
        }
        let closed = self.factory.apply(Event::Disconnected { machine: machine.clone() });
        assert!(closed.is_ok(), "断开总是会被接受");
        info!(%machine, "机器断开了");
    }
}

async fn news(desk: &mut Option<Desk>) -> Event {
    match desk {
        Some(desk) => desk.news().await,
        None => pending().await,
    }
}

fn answer<T>(reply: tokio::sync::oneshot::Sender<T>, value: T) {
    if reply.send(value).is_err() {
        warn!("问的人已经走了");
    }
}
