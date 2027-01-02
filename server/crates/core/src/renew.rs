use std::collections::BTreeMap;

use crate::{Machine, MachineId, plugin_version};

const MINUTE_MS: u64 = 60_000;
const FIRST_WAIT_MS: u64 = 20 * MINUTE_MS;
const LONGEST_WAIT_MS: u64 = 24 * 60 * MINUTE_MS;
const BACK_WITHIN_MS: u64 = 10 * MINUTE_MS;
const NEEDS_A_HAND: u32 = 3;

type Version = (u32, u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renewal {
    Next,
    Going,
    Stuck,
    Asks,
    Failing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renews {
    Itself,
    Asks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Load {
    pub open: usize,
    pub waits_for_people: bool,
}

#[derive(Debug, Clone, Copy)]
struct Target {
    version: Version,
    known_at_ms: u64,
}

#[derive(Debug, Clone)]
struct Away {
    machine: MachineId,
    since_ms: u64,
}

#[derive(Debug, Clone, Copy, Default)]
struct Tries {
    times: u32,
    last_ms: u64,
}

impl Tries {
    fn is_over(self, now_ms: u64) -> bool {
        let wait_ms = FIRST_WAIT_MS << self.times.saturating_sub(1).min(8);
        self.times == 0 || now_ms >= self.last_ms + wait_ms.min(LONGEST_WAIT_MS)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Renewals {
    target: Option<Target>,
    ways: BTreeMap<MachineId, Renews>,
    away: Option<Away>,
    next: Option<MachineId>,
    tries: BTreeMap<MachineId, Tries>,
}

impl Renewals {
    pub(crate) fn aim(&mut self, version: Version, now_ms: u64) {
        self.target = Some(Target { version, known_at_ms: now_ms });
    }

    pub(crate) fn learn(&mut self, machine: &MachineId, way: Option<Renews>) {
        match way {
            Some(way) => self.ways.insert(machine.clone(), way),
            None => self.ways.remove(machine),
        };
    }

    pub(crate) fn back(&mut self, machine: &MachineId, version: Option<&str>, now_ms: u64) {
        if self.is_current(version) {
            self.tries.remove(machine);
        } else if self.is_away(machine) {
            self.missed(machine, now_ms);
        }
        self.away.take_if(|away| away.machine == *machine);
    }

    pub(crate) fn forget(&mut self, machine: &MachineId) {
        self.ways.remove(machine);
        self.tries.remove(machine);
        self.away.take_if(|away| away.machine == *machine);
    }

    pub(crate) fn plan<'a>(
        &mut self,
        crew: impl Iterator<Item = (&'a Machine, Load)>,
        now_ms: u64,
    ) -> Option<MachineId> {
        let crew: Vec<_> = crew.collect();
        self.next = None;
        if let Some(Away { machine, since_ms }) = self.away.clone() {
            let ignored =
                crew.iter().any(|(there, _)| there.id == machine) && now_ms >= since_ms + BACK_WITHIN_MS;
            if !ignored {
                return None;
            }
            self.missed(&machine, now_ms);
            self.away = None;
        }
        let due =
            crew.iter().filter(|(machine, load)| !load.waits_for_people && self.is_due(machine, now_ms));
        let (machine, load) = due.min_by_key(|(machine, load)| (load.open, &machine.id))?;
        let machine = machine.id.clone();
        if load.open > 0 {
            self.next = Some(machine);
            return None;
        }
        self.away = Some(Away { machine: machine.clone(), since_ms: now_ms });
        Some(machine)
    }

    pub(crate) fn away(&self) -> Option<&MachineId> {
        self.away.as_ref().map(|away| &away.machine)
    }

    pub(crate) fn reserved(&self) -> Option<&MachineId> {
        self.away().or(self.next.as_ref())
    }

    pub(crate) fn of(&self, machine: &MachineId, now_ms: u64) -> Option<Renewal> {
        if let Some(away) = self.away.as_ref().filter(|away| away.machine == *machine) {
            let late = now_ms >= away.since_ms + BACK_WITHIN_MS;
            return Some(if late { Renewal::Stuck } else { Renewal::Going });
        }
        if self.next.as_ref() == Some(machine) {
            return Some(Renewal::Next);
        }
        if self.ways.get(machine) == Some(&Renews::Asks) {
            return Some(Renewal::Asks);
        }
        self.tries.get(machine).filter(|tries| tries.times >= NEEDS_A_HAND).map(|_| Renewal::Failing)
    }

    fn is_away(&self, machine: &MachineId) -> bool {
        self.away() == Some(machine)
    }

    fn is_current(&self, version: Option<&str>) -> bool {
        let Some(target) = self.target else { return true };
        version.and_then(plugin_version).is_some_and(|version| version >= target.version)
    }

    fn is_due(&self, machine: &Machine, now_ms: u64) -> bool {
        let ripe = self.target.is_some_and(|target| now_ms >= target.known_at_ms + FIRST_WAIT_MS);
        let tries = self.tries.get(&machine.id).copied().unwrap_or_default();
        ripe && self.ways.get(&machine.id) == Some(&Renews::Itself)
            && !self.is_current(machine.version.as_deref())
            && tries.is_over(now_ms)
    }

    fn missed(&mut self, machine: &MachineId, now_ms: u64) {
        let tries = self.tries.entry(machine.clone()).or_default();
        *tries = Tries { times: tries.times + 1, last_ms: now_ms };
    }
}
