use std::collections::BTreeMap;

use a3_core::{Action, Ask, Event, Factory, File, MachineId, Offer, Receipt, Refusal, Run, RunId, Work};
use a3_files::{Storage, StorageError};
use a3_gateway::{HandedIn, Link, Listening, Request, Ticket, Trouble, Upload};
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinSet},
};
use tracing::{info, warn};

use crate::World;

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

pub struct Engine {
    factory: Factory,
    world: World,
    storage: Option<Storage>,
    checks: JoinSet<Checked>,
    lines: BTreeMap<MachineId, Line>,
    gone: JoinSet<(MachineId, u64)>,
    opened: u64,
}

impl Engine {
    pub fn new(factory: Factory, world: World, storage: Option<Storage>) -> Self {
        let (lines, gone, checks) = (BTreeMap::new(), JoinSet::new(), JoinSet::new());
        Self { factory, world, storage, checks, lines, gone, opened: 0 }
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
                let at_ms = (self.world.now_ms)();
                let result = self.apply(Event::Finished { run: run.clone(), machine, outcome, at_ms });
                info!(%run, accepted = result.is_ok(), "收到结果");
                answer(reply, result);
            }
            Request::Listen { machine, reply } => answer(reply, self.listen(machine)),
            Request::Show { run, reply } => answer(reply, self.factory.run(&run).cloned()),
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

    fn offer(&mut self, run: &RunId, machine: MachineId, offers: Vec<Offer>) -> Result<Vec<Ticket>, Trouble> {
        let storage = self.storage.clone().ok_or(Trouble::NoStorage)?;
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
        let found = self.factory.run(run).ok_or_else(|| Refusal::UnknownRun(run.clone()))?;
        let file = found.files.iter().find(|file| file.number == number && file.stored);
        let file = file.ok_or(Refusal::UnknownFile(number))?;
        let link = storage.link(run, file, (self.world.now_ms)());
        Ok(Link { url: link.url, expires_at_ms: link.expires_at_ms })
    }

    fn listen(&mut self, machine: MachineId) -> Result<Listening, Refusal> {
        let (_, actions) = self.factory.apply(Event::Connected { machine: machine.clone() })?;
        let backlog: Vec<_> = actions.into_iter().map(|Action::Send { work, .. }| work).collect();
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
        Ok(Listening { backlog, coming })
    }

    fn apply(&mut self, event: Event) -> Result<Receipt, Refusal> {
        let (receipt, actions) = self.factory.apply(event)?;
        for Action::Send { machine, work } in actions {
            let sent = self.lines.get(&machine).is_some_and(|line| line.work.try_send(work).is_ok());
            if !sent {
                warn!(%machine, "发不过去，等它重新连上再发");
                self.close(&machine);
            }
        }
        Ok(receipt)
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

fn answer<T>(reply: tokio::sync::oneshot::Sender<T>, value: T) {
    if reply.send(value).is_err() {
        warn!("问的人已经走了");
    }
}
