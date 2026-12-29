use std::collections::BTreeMap;

use crate::{
    Action, Found, ORDER_LIMIT, Order, OrderId, OrderKey, Pull, PullState, Receipt, Refusal, RunId, Spec,
    Stage, Step, Verdict, Write,
};

const NOT_DONE: &str = "这一步没做成，用执行编号查原因";

type Change = (Receipt, Vec<Action>);

#[derive(Debug, Default)]
pub(crate) struct Orders {
    placing: BTreeMap<OrderKey, Spec>,
    known: BTreeMap<OrderId, Order>,
}

impl Orders {
    pub fn get(&self, id: OrderId) -> Option<&Order> {
        self.known.get(&id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Order> {
        self.known.values()
    }

    pub fn place(&mut self, key: OrderKey, spec: Spec) -> Result<Change, Refusal> {
        let earlier = self.all().find(|order| order.key == key).map(|order| &order.spec);
        match earlier.or_else(|| self.placing.get(&key)) {
            Some(same) if *same == spec => Ok((Receipt::AlreadyDone, Vec::new())),
            Some(_) => Err(Refusal::RepeatedOrder(key)),
            None if self.known.len() + self.placing.len() >= ORDER_LIMIT => Err(Refusal::TooManyOrders),
            None => {
                self.placing.insert(key.clone(), spec.clone());
                Ok(applied([Action::Write(Write::Issue { key, spec })]))
            }
        }
    }

    pub fn opened(&mut self, key: OrderKey, id: OrderId) -> Change {
        let Some(spec) = self.placing.remove(&key) else { return (Receipt::AlreadyDone, Vec::new()) };
        let title = spec.title().to_owned();
        let order = Order { id, key, spec, pull: None, steps: Vec::new(), stage: Stage::Opening };
        self.known.insert(id, order);
        applied([Action::Write(Write::Pull { order: id, title })])
    }

    pub fn pull_opened(&mut self, id: OrderId, pull: u64, template: String) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        if order.stage != Stage::Opening {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        order.pull = Some(pull);
        if let Some(step) = order.steps.last().cloned() {
            order.stage = Stage::Recording { run: step.run.clone() };
            return Ok(applied([record(id, pull, step, None)]));
        }
        order.stage = Stage::Queued { template };
        Ok(applied([Action::Start { order: id }]))
    }

    pub fn queued(&self) -> impl Iterator<Item = OrderId> {
        self.all().filter(|order| matches!(order.stage, Stage::Queued { .. })).map(|order| order.id)
    }

    pub fn working(&mut self, id: OrderId, run: RunId) -> Result<(), Refusal> {
        self.find(id)?.stage = Stage::Working { run };
        Ok(())
    }

    pub fn finished(&mut self, id: OrderId, step: Step, description: Option<String>) -> Vec<Action> {
        let Ok(order) = self.find(id) else { return Vec::new() };
        let (Stage::Working { run }, Some(pull)) = (&order.stage, order.pull) else { return Vec::new() };
        if *run != step.run {
            return Vec::new();
        }
        order.stage = Stage::Recording { run: step.run.clone() };
        order.steps.push(step.clone());
        vec![record(id, pull, step, description)]
    }

    pub fn recorded(&mut self, id: OrderId, run: &RunId) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        let waiting = matches!(&order.stage, Stage::Recording { run: waiting } if waiting == run);
        let (true, Some(pull), Some(step)) = (waiting, order.pull, order.steps.last()) else {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        };
        match step.verdict {
            Verdict::Passed => {
                order.stage = Stage::Finishing;
                Ok(applied([Action::Write(Write::Ready { order: id, pull })]))
            }
            Verdict::Failed => {
                order.stage = Stage::Stopped { reason: NOT_DONE.to_owned() };
                Ok(applied([]))
            }
        }
    }

    pub fn readied(&mut self, id: OrderId) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        if order.stage != Stage::Finishing {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        order.stage = Stage::Ready;
        Ok(applied([]))
    }

    pub fn write_failed(&mut self, write: &Write, reason: String) -> Result<Change, Refusal> {
        let (id, stuck) = match write {
            Write::Issue { key, .. } => {
                self.placing.remove(key);
                return Ok(applied([]));
            }
            Write::Pull { order, .. } => (*order, Stage::Opening),
            Write::Step { order, step, .. } => (*order, Stage::Recording { run: step.run.clone() }),
            Write::Ready { order, .. } => (*order, Stage::Finishing),
        };
        let order = self.find(id)?;
        if order.stage != stuck {
            return Ok((Receipt::AlreadyDone, Vec::new()));
        }
        order.stage = Stage::Stopped { reason };
        Ok(applied([]))
    }

    pub fn found(&mut self, found: Vec<Found>) -> Change {
        let mut actions = Vec::new();
        for one in found {
            self.placing.remove(&one.key);
            let (order, next) = resume(one);
            let known = self.known.get_mut(&order.id);
            match (known, &order.stage) {
                (None, _) => {
                    actions.extend(next);
                    self.known.insert(order.id, order);
                }
                (Some(known), Stage::Merged | Stage::Cancelled) => known.stage = order.stage,
                (Some(known), _) if known.stage == Stage::Cancelled => {
                    actions.extend(next);
                    *known = order;
                }
                (Some(_), _) => {}
            }
        }
        (Receipt::Applied, actions)
    }

    fn find(&mut self, id: OrderId) -> Result<&mut Order, Refusal> {
        self.known.get_mut(&id).ok_or(Refusal::UnknownOrder(id))
    }
}

fn applied(actions: impl Into<Vec<Action>>) -> Change {
    (Receipt::Applied, actions.into())
}

fn record(order: OrderId, pull: u64, step: Step, description: Option<String>) -> Action {
    Action::Write(Write::Step { order, pull, step, description })
}

fn resume(Found { id, key, spec, closed, pull, steps }: Found) -> (Order, Option<Action>) {
    let open_pull = Action::Write(Write::Pull { order: id, title: spec.title().to_owned() });
    let (stage, next) = match (pull, steps.last()) {
        (Some(Pull { state: PullState::Merged, .. }), _) => (Stage::Merged, None),
        (Some(Pull { state: PullState::Closed, .. }), _) => (Stage::Cancelled, None),
        _ if closed => (Stage::Cancelled, None),
        (None, _) | (_, None) => (Stage::Opening, Some(open_pull)),
        (Some(Pull { state: PullState::Ready, .. }), Some(Step { verdict: Verdict::Passed, .. })) => {
            (Stage::Ready, None)
        }
        (Some(Pull { number, .. }), Some(step)) => {
            (Stage::Recording { run: step.run.clone() }, Some(record(id, number, step.clone(), None)))
        }
    };
    (Order { id, key, spec, pull: pull.map(|pull| pull.number), steps, stage }, next)
}
