use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    Action, Changes, Event, Factory, Fit, Kept, Machine, MachineId, OrderId, PipelineId, Receipt, Refusal,
    Renewal, Renews, RepoId, Run, RunId, Tuning,
    renew::{Load, Renewals},
};

pub type Given = BTreeMap<MachineId, Option<BTreeSet<PipelineId>>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    #[serde(default)]
    pub sessions: Box<crate::Sessions>,
    pub repo: RepoId,
    pub given: Given,
    #[serde(default)]
    pub review: crate::ReviewPolicy,
    #[serde(default)]
    pub fits: BTreeMap<MachineId, Fit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub repo: Option<RepoId>,
    pub action: Action,
}

#[derive(Debug)]
struct Shop {
    factory: Factory,
    given: Given,
}

#[derive(Debug)]
pub struct Works {
    yard: Factory,
    shops: BTreeMap<RepoId, Shop>,
    resited: BTreeSet<RepoId>,
    renewals: Renewals,
}

type Moved = Result<(Receipt, Vec<Move>), Refusal>;

impl Works {
    pub fn new(machines: impl IntoIterator<Item = MachineId>) -> Self {
        Self {
            yard: Factory::new(machines),
            shops: BTreeMap::new(),
            resited: BTreeSet::new(),
            renewals: Renewals::default(),
        }
    }

    pub fn renew_to(&mut self, version: (u32, u32, u32), now_ms: u64) {
        self.renewals.aim(version, now_ms);
    }

    pub fn renews(&mut self, machine: &MachineId, way: Option<Renews>) {
        self.renewals.learn(machine, way);
    }

    pub fn renewal(&self, machine: &MachineId, now_ms: u64) -> Option<Renewal> {
        self.renewals.of(machine, now_ms)
    }

    pub fn restore(&mut self, kept: Kept, now_ms: u64) {
        drop(self.yard.restore(kept, now_ms));
    }

    pub fn open(&mut self, site: Site, kept: Kept, now_ms: u64) -> Result<Vec<Move>, Refusal> {
        let Site { repo, given, fits, review, sessions } = site;
        if let Some(known) = self.shops.keys().find(|known| known.is_same(&repo)) {
            return Err(Refusal::RepeatedRepo(known.clone()));
        }
        let given: Given = given.into_iter().filter(|(id, _)| self.yard.machine(id).is_some()).collect();
        let mut factory = Factory::new([]);
        factory.needs_the_project();
        let machines = given.iter().filter_map(|(id, only)| self.lent(id, only.clone())).collect();
        factory.recall_fits(fits);
        factory.sessions = sessions;
        factory.review = review;
        let actions = factory.restore(Kept { machines, ..kept }, now_ms);
        for id in given.keys().filter(|id| self.is_online(id)) {
            let version = self.yard.machine(id).and_then(|machine| machine.version.clone());
            drop(factory.advance(Event::Connected { machine: id.clone(), version }, now_ms));
        }
        self.shops.insert(repo.clone(), Shop { factory, given });
        self.resited.insert(repo.clone());
        let moves = actions.into_iter().map(|action| Move { repo: Some(repo.clone()), action });
        Ok(self.settle(moves.collect(), now_ms))
    }

    pub fn shut(&mut self, repo: &RepoId) -> Result<(), Refusal> {
        let shop = self.shops.get(repo).ok_or_else(|| Refusal::UnknownRepo(repo.clone()))?;
        let open = shop.factory.orders().filter(|order| order.is_open()).count();
        if open > 0 {
            return Err(Refusal::StillOpen(repo.clone(), open));
        }
        self.shops.remove(repo);
        self.resited.insert(repo.clone());
        Ok(())
    }

    pub fn give(&mut self, repo: &RepoId, given: Given, now_ms: u64) -> Result<Vec<Move>, Refusal> {
        for (id, only) in &given {
            if self.yard.machine(id).is_none() {
                return Err(Refusal::UnknownMachine(id.clone()));
            }
            if only.as_ref().is_some_and(BTreeSet::is_empty) {
                return Err(Refusal::BadTuning);
            }
        }
        let lent: BTreeMap<_, _> =
            given.iter().filter_map(|(id, only)| Some((id.clone(), self.lent(id, only.clone())?))).collect();
        let online: BTreeSet<_> = given.keys().filter(|id| self.is_online(id)).cloned().collect();
        let shop = self.shops.get_mut(repo).ok_or_else(|| Refusal::UnknownRepo(repo.clone()))?;
        let gone: Vec<_> = shop.given.keys().filter(|id| !given.contains_key(*id)).cloned().collect();
        if let Some(busy) = gone.iter().find(|id| shop.factory.busy(id) > 0) {
            return Err(Refusal::StillWorking(busy.clone(), shop.factory.busy(busy)));
        }
        for machine in gone {
            shop.factory.advance(Event::Left { machine }, now_ms)?;
        }
        for (machine, Machine { tuning, version, .. }) in lent {
            if shop.factory.machine(&machine).is_none() {
                shop.factory.advance(Event::Joined { machine: machine.clone() }, now_ms)?;
                if online.contains(&machine) {
                    shop.factory.advance(Event::Connected { machine: machine.clone(), version }, now_ms)?;
                }
            }
            shop.factory.advance(Event::Tuned { machine, tuning }, now_ms)?;
        }
        shop.given = given;
        self.resited.insert(repo.clone());
        Ok(self.settle(Vec::new(), now_ms))
    }

    pub fn apply(&mut self, repo: Option<&RepoId>, event: Event, now_ms: u64) -> Moved {
        let (receipt, moves) = match &event {
            Event::Ticked
            | Event::Connected { .. }
            | Event::Disconnected { .. }
            | Event::Joined { .. }
            | Event::Tuned { .. }
            | Event::Left { .. } => self.tell_all(event, now_ms)?,
            Event::Asked { .. } => tagged(None, self.yard.advance(event, now_ms)?),
            Event::Attached { run, .. }
            | Event::Prompted { run, .. }
            | Event::Questioned { run, .. }
            | Event::Heard { run, .. }
            | Event::Nudged { run, .. }
            | Event::Saw { run, .. }
            | Event::Tidied { run, .. }
            | Event::Offered { run, .. }
            | Event::Stored { run, .. }
            | Event::Pushed { run, .. }
            | Event::Finished { run, .. } => {
                let home = self.home_of(run).cloned();
                tagged(home.as_ref(), self.at_mut(home.as_ref())?.advance(event, now_ms)?)
            }
            Event::Configured { .. }
            | Event::Placed { .. }
            | Event::Opened { .. }
            | Event::PullOpened { .. }
            | Event::Started { .. }
            | Event::Recorded { .. }
            | Event::Noted { .. }
            | Event::Remarked { .. }
            | Event::Readied { .. }
            | Event::Merged { .. }
            | Event::Checked { .. }
            | Event::Cancelled { .. }
            | Event::Commanded { .. }
            | Event::WriteFailed { .. }
            | Event::Found { .. }
            | Event::Surveyed { .. }
            | Event::Jotted { .. }
            | Event::Prepared { .. }
            | Event::Preparing { .. }
            | Event::Rechecked { .. }
            | Event::Observed { .. }
            | Event::SessionsChanged { .. }
            | Event::ReviewChanged { .. }
            | Event::Chosen { .. } => {
                let repo = repo.ok_or(Refusal::WhichRepo)?;
                tagged(Some(repo), self.at_mut(Some(repo))?.advance(event, now_ms)?)
            }
        };
        Ok((receipt, self.settle(moves, now_ms)))
    }

    fn tell_all(&mut self, event: Event, now_ms: u64) -> Moved {
        let mut before = Vec::new();
        if let Event::Tuned { machine, tuning: Tuning { foreman: true, .. } } = &event {
            let old = self.yard.foreman().filter(|old| old.id != *machine);
            if let Some(Machine { id, tuning, .. }) = old.cloned() {
                let tuning = Tuning { foreman: false, ..tuning };
                before = self.tell_all(Event::Tuned { machine: id, tuning }, now_ms)?.1;
            }
        }
        if let Event::Left { machine } = &event {
            let busy: usize = self.shops.values().map(|shop| shop.factory.busy(machine)).sum();
            if busy > 0 {
                return Err(Refusal::StillWorking(machine.clone(), busy));
            }
        }
        let event = if let Event::Tuned { machine, tuning } = event {
            Event::Tuned { machine, tuning: Tuning { pipelines: None, ..tuning } }
        } else {
            event
        };
        let (receipt, mut moves) = tagged(None, self.yard.advance(event.clone(), now_ms)?);
        if let Event::Connected { machine, version } = &event {
            self.renewals.back(machine, version.as_deref(), now_ms);
        } else if let Event::Left { machine } = &event {
            self.renewals.forget(machine);
        }
        moves.extend(before);
        for (repo, shop) in &mut self.shops {
            let theirs = if let Event::Tuned { machine, tuning } = &event {
                let Some(only) = shop.given.get(machine) else { continue };
                let tuning = Tuning { pipelines: only.clone(), ..tuning.clone() };
                Event::Tuned { machine: machine.clone(), tuning }
            } else if let Event::Left { machine } = &event {
                if shop.given.remove(machine).is_none() {
                    continue;
                }
                self.resited.insert(repo.clone());
                event.clone()
            } else if let Event::Connected { machine, .. } | Event::Disconnected { machine } = &event {
                if !shop.given.contains_key(machine) {
                    continue;
                }
                event.clone()
            } else if matches!(event, Event::Ticked) {
                event.clone()
            } else {
                continue;
            };
            moves.extend(tagged(Some(repo), shop.factory.advance(theirs, now_ms)?).1);
        }
        Ok((receipt, moves))
    }

    fn renew(&mut self, now_ms: u64) -> Option<Move> {
        let (yard, shops) = (&self.yard, &self.shops);
        let crew = yard.machines().filter(|(_, online)| *online).map(|(machine, _)| {
            let factories = shops.values().map(|shop| &shop.factory).chain([yard]);
            let loads = factories.map(|factory| factory.load(&machine.id));
            let all = loads.fold(Load { open: 0, waits_for_people: false }, |all, load| Load {
                open: all.open + load.open,
                waits_for_people: all.waits_for_people || load.waits_for_people,
            });
            (machine, all)
        });
        let told = self.renewals.plan(crew, now_ms);
        let reserved = self.renewals.reserved();
        self.yard.reserve(self.renewals.away());
        self.shops.values_mut().for_each(|shop| shop.factory.reserve(reserved));
        told.map(|machine| Move { repo: None, action: Action::Renew { machine } })
    }

    fn settle(&mut self, mut moves: Vec<Move>, now_ms: u64) -> Vec<Move> {
        moves.extend(self.renew(now_ms));
        let loads: BTreeMap<_, _> =
            self.shops.iter().map(|(repo, shop)| (repo.clone(), shop.factory.loads())).collect();
        let mut waiting = Vec::new();
        for (repo, shop) in &mut self.shops {
            let mut elsewhere: BTreeMap<MachineId, usize> = BTreeMap::new();
            for (machine, load) in loads.iter().filter(|(other, _)| *other != repo).flat_map(|(_, load)| load)
            {
                *elsewhere.entry(machine.clone()).or_default() += load;
            }
            shop.factory.share(elsewhere);
            let going: usize = loads.get(repo).into_iter().flat_map(BTreeMap::values).sum();
            let bare = shop.factory.unprepared().into_iter();
            moves.extend(
                bare.map(|machine| Move { repo: Some(repo.clone()), action: Action::Prepare { machine } }),
            );
            let ready = shop.factory.ready().into_iter().enumerate();
            waiting.extend(ready.map(|(place, order)| (going + place, repo.clone(), order)));
        }
        waiting.sort_by_key(|(place, _, _)| *place);
        let starts = waiting
            .into_iter()
            .map(|(_, repo, order)| Move { repo: Some(repo), action: Action::Start { order } });
        moves.extend(starts);
        moves
    }

    pub fn take_changes(&mut self) -> Vec<(Option<RepoId>, Changes)> {
        let mut changes = vec![(None, self.yard.take_changes())];
        for (repo, shop) in &mut self.shops {
            if shop.factory.take_refitted() {
                self.resited.insert(repo.clone());
            }
            let theirs = shop.factory.take_changes();
            changes.push((Some(repo.clone()), Changes { machines: BTreeSet::new(), ..theirs }));
        }
        changes
    }

    pub fn take_resited(&mut self) -> Vec<(RepoId, Option<Site>)> {
        let resited = std::mem::take(&mut self.resited).into_iter();
        resited.map(|repo| (repo.clone(), self.site(&repo))).collect()
    }

    pub fn site(&self, repo: &RepoId) -> Option<Site> {
        self.shops.get(repo).map(|shop| Site {
            repo: repo.clone(),
            given: shop.given.clone(),
            fits: shop.factory.fits().clone(),
            sessions: shop.factory.sessions.clone(),
            review: shop.factory.review.clone(),
        })
    }

    pub fn repos(&self) -> impl Iterator<Item = &RepoId> {
        self.shops.keys()
    }

    pub fn unfinished(&self) -> usize {
        let factories = self.shops.values().map(|shop| &shop.factory).chain([&self.yard]);
        factories.map(Factory::unfinished).sum()
    }

    pub fn only(&self) -> Option<&RepoId> {
        let mut repos = self.shops.keys();
        repos.next().filter(|_| repos.next().is_none())
    }

    pub fn at(&self, repo: &RepoId) -> Result<&Factory, Refusal> {
        let shop = self.shops.get(repo).ok_or_else(|| Refusal::UnknownRepo(repo.clone()))?;
        Ok(&shop.factory)
    }

    pub fn home(&self, run: &RunId) -> &Factory {
        self.home_of(run).and_then(|repo| self.shops.get(repo)).map_or(&self.yard, |shop| &shop.factory)
    }

    pub fn home_of(&self, run: &RunId) -> Option<&RepoId> {
        self.shops.iter().find(|(_, shop)| shop.factory.knows(run)).map(|(repo, _)| repo)
    }

    pub fn run(&self, run: &RunId) -> Option<&Run> {
        self.home(run).run(run)
    }

    pub fn machines(&self) -> impl Iterator<Item = (&Machine, bool)> {
        self.yard.machines()
    }

    pub fn machine(&self, id: &MachineId) -> Option<&Machine> {
        self.yard.machine(id)
    }

    pub fn given_to(&self, machine: &MachineId) -> impl Iterator<Item = &RepoId> {
        self.shops.iter().filter(move |(_, shop)| shop.given.contains_key(machine)).map(|(repo, _)| repo)
    }

    pub fn doing(&self, machine: &MachineId) -> Vec<(RepoId, OrderId)> {
        let shops = self.shops.iter();
        let all =
            shops.flat_map(|(repo, shop)| shop.factory.on(machine).map(move |order| (repo.clone(), order)));
        all.collect()
    }

    fn is_online(&self, id: &MachineId) -> bool {
        self.yard.machines().any(|(machine, online)| online && machine.id == *id)
    }

    fn lent(&self, id: &MachineId, pipelines: Option<BTreeSet<PipelineId>>) -> Option<Machine> {
        let machine = self.yard.machine(id)?.clone();
        Some(Machine { tuning: Tuning { pipelines, ..machine.tuning }, ..machine })
    }

    fn at_mut(&mut self, repo: Option<&RepoId>) -> Result<&mut Factory, Refusal> {
        let Some(repo) = repo else { return Ok(&mut self.yard) };
        let shop = self.shops.get_mut(repo).ok_or_else(|| Refusal::UnknownRepo(repo.clone()))?;
        Ok(&mut shop.factory)
    }
}

fn tagged(repo: Option<&RepoId>, (receipt, actions): (Receipt, Vec<Action>)) -> (Receipt, Vec<Move>) {
    (receipt, actions.into_iter().map(|action| Move { repo: repo.cloned(), action }).collect())
}
