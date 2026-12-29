use std::collections::BTreeMap;

use a3_core::{Action, Event, Factory, MachineId, Receipt, Refusal, RunId, Work};
use a3_gateway::{Listening, Request};
use tokio::{
    sync::mpsc,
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

pub struct Engine {
    factory: Factory,
    world: World,
    lines: BTreeMap<MachineId, Line>,
    gone: JoinSet<(MachineId, u64)>,
    opened: u64,
}

impl Engine {
    pub fn new(factory: Factory, world: World) -> Self {
        Self { factory, world, lines: BTreeMap::new(), gone: JoinSet::new(), opened: 0 }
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
                request = requests.recv() => match request {
                    Some(request) => self.handle(request),
                    None => break,
                },
            }
        }
    }

    fn handle(&mut self, request: Request) {
        match request {
            Request::Ask { machine, text, continues, reply } => {
                answer(reply, self.ask(machine, text, continues));
            }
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

    fn ask(&mut self, machine: MachineId, text: String, continues: Option<RunId>) -> Result<RunId, Refusal> {
        let (run, at_ms) = ((self.world.new_run)(), (self.world.now_ms)());
        self.apply(Event::Asked { run: run.clone(), machine, text, continues, at_ms })?;
        info!(%run, "派出一句话");
        Ok(run)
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
