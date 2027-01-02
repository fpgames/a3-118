use std::collections::{BTreeMap, BTreeSet};

mod gaze;

use crate::{
    Action, Advice, AdviceKind, Answer, Asked, Attempt, Code, Command, CommandKey, CommandKind, Delivery,
    File, Found, Glance, Held, Look, MachineId, MainSession, Merging, Model, News, NewsKind, ORDER_LIMIT,
    Order, OrderId, OrderKey, Person, Pipeline, PipelineId, Placing, Prompt, Pull, PullState, Question,
    Receipt, Refusal, Remark, RunId, Spec, Stage, Step, StepId, StepKind, Verdict, Write, order::brief,
    order::closes,
};

const COMMANDS_KEPT: usize = 50;

type Change = (Receipt, Vec<Action>);

#[derive(Debug, Default)]
pub(crate) struct Orders {
    placing: BTreeMap<OrderKey, Placing>,
    known: BTreeMap<OrderId, Order>,
    touched: BTreeSet<OrderId>,
    placed: BTreeSet<OrderKey>,
    news: Vec<News>,
}

#[derive(Debug, Default)]
pub(crate) struct Touched {
    pub orders: BTreeSet<OrderId>,
    pub placing: BTreeSet<OrderKey>,
    pub news: Vec<News>,
}

impl Orders {
    pub fn restore(&mut self, orders: Vec<Order>, placing: Vec<Placing>) -> Vec<Action> {
        let waiting = placing.iter().map(|placing| Action::Write(Write::Issue(placing.clone())));
        let mut actions: Vec<_> = waiting.collect();
        self.placing = placing.into_iter().map(|placing| (placing.key.clone(), placing)).collect();
        self.known = orders.into_iter().map(|order| (order.id, order)).collect();
        actions.extend(self.known.values().filter_map(pending));
        actions.extend(self.known.values().flat_map(unnoted));
        actions
    }

    pub fn get(&self, id: OrderId) -> Option<&Order> {
        self.known.get(&id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Order> {
        self.known.values()
    }

    pub fn unfinished(&self) -> usize {
        let over = |order: &&Order| matches!(order.stage, Stage::Merged | Stage::Cancelled);
        self.placing.len() + self.known.values().filter(|order| !over(order)).count()
    }

    pub fn placing(&self, key: &OrderKey) -> Option<&Placing> {
        self.placing.get(key)
    }

    pub fn take_touched(&mut self) -> Touched {
        Touched {
            orders: std::mem::take(&mut self.touched),
            placing: std::mem::take(&mut self.placed),
            news: std::mem::take(&mut self.news),
        }
    }

    pub fn again(
        &self,
        key: &OrderKey,
        spec: &Spec,
        pipeline: Option<&PipelineId>,
    ) -> Option<Result<Change, Refusal>> {
        let known = self.all().find(|order| order.key == *key).map(|order| (&order.spec, &order.pipeline));
        let waiting = || self.placing.get(key).map(|placing| (&placing.spec, &placing.pipeline));
        let (earlier, on) = known.or_else(waiting)?;
        let same = earlier == spec && pipeline.is_none_or(|pipeline| on.id == *pipeline);
        Some(if same { Ok(ignored()) } else { Err(Refusal::RepeatedOrder(key.clone())) })
    }

    pub fn place(&mut self, placing: Placing) -> Result<Change, Refusal> {
        if self.known.len() + self.placing.len() >= ORDER_LIMIT {
            return Err(Refusal::TooManyOrders);
        }
        self.placed.insert(placing.key.clone());
        self.placing.insert(placing.key.clone(), placing.clone());
        Ok((Receipt::Applied, vec![Action::Write(Write::Issue(placing))]))
    }

    pub fn opened(&mut self, key: &OrderKey, id: OrderId, now_ms: u64) -> Change {
        let Some(Placing { key, spec, by, pipeline, commit, review, look, sessions }) =
            self.placing.remove(key)
        else {
            return ignored();
        };
        self.placed.insert(key.clone());
        self.tell(id, now_ms, NewsKind::Placed { by: by.clone() });
        let order = Order {
            sessions,
            review: review.map(crate::Review::new).map(Box::new),
            id,
            key,
            spec,
            by,
            pipeline,
            commit,
            pull: None,
            attempts: Vec::new(),
            stage: if look.is_some() { Stage::Looking } else { Stage::Opening },
            look: look.map(Look::new).map(Box::new),
            paused: false,
            main: None,
            unfit: BTreeSet::new(),
            template: String::new(),
            title: None,
            description: None,
            described: false,
            forgiven: 0,
            commands: Vec::new(),
            questions: 0,
            answers: Vec::new(),
            remarks: Vec::new(),
            placed_at_ms: now_ms,
            merging: None,
            ci: crate::Ci::default(),
        };
        self.known.insert(id, order);
        self.follow(id)
    }

    pub fn pull_opened(
        &mut self,
        id: OrderId,
        pull: u64,
        template: String,
        now_ms: u64,
    ) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        if order.stage != Stage::Opening {
            return Ok(ignored());
        }
        let fresh = order.pull.is_none();
        order.pull = Some(pull);
        order.template = template;
        if order.attempts.is_empty() {
            let step = order.pipeline.first().id.clone();
            order.stage = Stage::Queued { step: step.clone(), note: None };
            if fresh {
                self.tell(id, now_ms, NewsKind::PullOpened { pull });
            }
            self.tell(id, now_ms, NewsKind::Queued { step });
        } else {
            order.stage = Stage::Recording;
        }
        Ok(self.follow(id))
    }

    pub fn queued(&self) -> Vec<OrderId> {
        let waits = |order: &&Order| {
            let next = matches!(order.stage, Stage::Queued { .. }) || order.review_queue().is_some();
            (next || order.is_up_for_a_look()) && !order.paused
        };
        self.all().filter(waits).map(|order| order.id).collect()
    }

    pub fn brief(&self, id: OrderId, model: Option<&Model>) -> Option<(&Step, String)> {
        let order = self.known.get(&id)?;
        let Stage::Queued { step, note } = &order.stage else { return None };
        let step = order.pipeline.step(step)?;
        let after = order.look.as_ref().and_then(|look| self.known.get(&look.after?));
        Some((step, brief(order, step, note.as_deref(), model, after)))
    }

    pub fn overdue(&mut self, id: OrderId, reason: &str, now_ms: u64) {
        let Ok(order) = self.find(id) else { return };
        if order.reviewer().is_some() {
            self.review_step(id, crate::Phase::Stopped(format!("评审机器故障，请重试。{reason}")), now_ms);
            return;
        }
        if order.looker().is_some() {
            self.advise(id, failed(reason), now_ms);
            return;
        }
        let Stage::Working { step, .. } = &order.stage else { return };
        let resume = Box::new(Stage::Queued { step: step.clone(), note: None });
        order.stage = Stage::Stopped { resume, reason: reason.to_owned() };
        self.touched.insert(id);
        self.tell(id, now_ms, NewsKind::Stopped { reason: reason.to_owned() });
    }

    pub fn working(&mut self, id: OrderId, run: RunId, now_ms: u64) {
        let Ok(order) = self.find(id) else { return };
        let Stage::Queued { step, note } = &order.stage else { return };
        let (step, note) = (step.clone(), note.clone());
        let number = order.next_number(&step);
        for remark in &mut order.remarks {
            (remark.seen, remark.urgent) = (true, None);
        }
        order.stage =
            Stage::Working { step: step.clone(), run, since_ms: now_ms, note, held: None, asked: None };
        self.touched.insert(id);
        self.tell(id, now_ms, NewsKind::Started { step, number });
    }

    pub fn unfit(&mut self, id: OrderId, run: &RunId, machine: &MachineId) {
        let Ok(order) = self.find(id) else { return };
        let Stage::Working { step, run: current, note, .. } = &order.stage else { return };
        if current == run {
            order.stage = Stage::Queued { step: step.clone(), note: note.clone() };
            order.unfit.insert(machine.clone());
            self.touched.insert(id);
        }
    }

    pub fn stuck(&mut self, id: OrderId, reason: String, now_ms: u64) {
        let Ok(order) = self.find(id) else { return };
        if matches!(order.stage, Stage::Queued { .. }) {
            order.stage = Stage::Stopped { resume: Box::new(order.stage.clone()), reason: reason.clone() };
            order.unfit.clear();
            self.touched.insert(id);
            self.tell(id, now_ms, NewsKind::Stopped { reason });
        }
    }

    pub fn attached(&mut self, id: OrderId, main: MainSession) {
        let Ok(order) = self.find(id) else { return };
        if let Some(review) = &mut order.review {
            review.participants.insert(main.session.clone());
        }
        if order.main.as_ref() != Some(&main) {
            order.main = Some(main);
            self.touched.insert(id);
        }
    }

    pub fn prompted(&mut self, id: OrderId, run: &RunId, seen: Option<Prompt>, now_ms: u64) -> Receipt {
        let Ok(order) = self.find(id) else { return Receipt::AlreadyDone };
        let Stage::Working { step, run: current, since_ms, held, asked, .. } = &mut order.stage else {
            return Receipt::AlreadyDone;
        };
        if current != run || held.as_ref().map(|held| &held.prompt) == seen.as_ref() {
            return Receipt::AlreadyDone;
        }
        let step = step.clone();
        let held_at_ms = held.take().map_or(now_ms, |held| held.since_ms);
        let news = if let Some(prompt) = seen {
            let what = prompt.what;
            *held = Some(Held { prompt, since_ms: held_at_ms });
            NewsKind::Prompted { step, what }
        } else {
            match asked {
                Some(asked) => asked.since_ms = asked.since_ms.min(held_at_ms),
                None => *since_ms += now_ms.saturating_sub(held_at_ms),
            }
            NewsKind::Answered { step }
        };
        self.touched.insert(id);
        self.tell(id, now_ms, news);
        Receipt::Applied
    }

    pub fn questioned(
        &mut self,
        id: OrderId,
        run: &RunId,
        question: Question,
        now_ms: u64,
    ) -> Result<Receipt, Refusal> {
        let order = self.find(id)?;
        let Stage::Working { step, run: current, asked, .. } = &mut order.stage else {
            return Err(Refusal::AlreadyFinished(run.clone()));
        };
        if current != run {
            return Err(Refusal::AlreadyFinished(run.clone()));
        }
        match asked {
            Some(earlier) if earlier.question == question => return Ok(Receipt::AlreadyDone),
            Some(_) => return Err(Refusal::StillAsking),
            None => {}
        }
        order.questions += 1;
        let news = NewsKind::Questioned { step: step.clone(), text: question.text.clone() };
        *asked = Some(Asked { number: order.questions, question, since_ms: now_ms });
        self.touched.insert(id);
        self.tell(id, now_ms, news);
        Ok(Receipt::Applied)
    }

    pub fn heard(&mut self, id: OrderId, run: &RunId, number: u32) -> Receipt {
        let marked = self.mark(id, |answer| {
            let theirs = answer.run == *run && answer.number == number && !answer.heard;
            answer.heard |= theirs;
            theirs
        });
        if marked { Receipt::Applied } else { Receipt::AlreadyDone }
    }

    pub fn noted(&mut self, id: OrderId, number: u32) {
        self.mark(id, |answer| {
            let theirs = answer.number == number && !answer.noted;
            answer.noted |= theirs;
            theirs
        });
    }

    pub fn urge(&mut self, id: OrderId, run: &RunId) {
        let last = self.find(id).ok().and_then(|order| order.remarks.last_mut());
        if let Some(last) = last {
            last.urgent = Some(run.clone());
            self.touched.insert(id);
        }
    }

    pub fn nudged(&mut self, id: OrderId, run: &RunId, number: u32) -> Receipt {
        let changed = self.remarked(id, |remark| {
            let theirs = remark.number == number && remark.urgent.as_ref() == Some(run);
            remark.urgent.take_if(|_| theirs).is_some()
        });
        if changed { Receipt::Applied } else { Receipt::AlreadyDone }
    }

    pub fn saw(&mut self, id: OrderId, run: &RunId) -> Receipt {
        let current = self.known.get(&id).is_some_and(
            |order| matches!(&order.stage, Stage::Working { run: current, .. } if current == run),
        );
        let changed = current
            && self.remarked(id, |remark| {
                remark.urgent = None;
                !std::mem::replace(&mut remark.seen, true)
            });
        if changed { Receipt::Applied } else { Receipt::AlreadyDone }
    }

    pub fn wrote_down(&mut self, id: OrderId, number: u32) {
        self.remarked(id, |remark| remark.number == number && !std::mem::replace(&mut remark.noted, true));
    }

    fn remarked(&mut self, id: OrderId, change: impl FnMut(&mut Remark) -> bool) -> bool {
        let Ok(order) = self.find(id) else { return false };
        let changed = order.remarks.iter_mut().map(change).filter(|changed| *changed).count() > 0;
        if changed {
            self.touched.insert(id);
        }
        changed
    }

    fn mark(&mut self, id: OrderId, marks: impl FnMut(&mut Answer) -> bool) -> bool {
        let Ok(order) = self.find(id) else { return false };
        let marked = order.answers.iter_mut().map(marks).filter(|marked| *marked).count() > 0;
        if marked {
            self.touched.insert(id);
        }
        marked
    }

    pub fn pushed(&mut self, id: OrderId, run: &RunId, commits: u32, files: u32, now_ms: u64) {
        let Ok(order) = self.find(id) else { return };
        let Stage::Working { step, run: current, .. } = &order.stage else { return };
        if current == run {
            let step = step.clone();
            order.ci = crate::Ci::default();
            self.touched.insert(id);
            self.tell(id, now_ms, NewsKind::Pushed { step, commits, files });
        }
    }

    pub fn check(&self, id: OrderId, run: &RunId, delivery: &Delivery) -> Result<(), Refusal> {
        let order = self.known.get(&id).ok_or(Refusal::UnknownOrder(id))?;
        let Stage::Working { step, run: current, asked, .. } = &order.stage else { return Ok(()) };
        if current != run {
            return Ok(());
        }
        let on_the_way = order.answers.iter().any(|answer| answer.run == *run && !answer.heard);
        if asked.is_some() || on_the_way {
            return Err(Refusal::Unanswered);
        }
        let from_main = order.main.as_ref().is_some_and(|main| main.session == delivery.session);
        let team = matches!(
            order.pipeline.step(step).map(|step| &step.kind),
            Some(StepKind::Session { team: true, .. })
        );
        match (team, from_main) {
            (true, true) if delivery.verdict != Verdict::Blocked => Err(Refusal::NotByMain),
            (false, false) if order.main.is_some() => Err(Refusal::OnlyByMain),
            _ if !team
                && delivery.verdict == Verdict::Passed
                && !order.described
                && delivery.description.is_none() =>
            {
                Err(Refusal::NoDescription)
            }
            _ if delivery.description.as_ref().is_some_and(|text| !closes(id, text)) => {
                Err(Refusal::Unlinked(id))
            }
            _ if delivery.verdict == Verdict::Passed && order.remarks.iter().any(|remark| !remark.seen) => {
                let unseen = order.remarks.iter().filter(|remark| !remark.seen);
                Err(Refusal::Unheard(crate::remarks(unseen)))
            }
            _ => Ok(()),
        }
    }

    pub fn delivered(
        &mut self,
        id: OrderId,
        run: &RunId,
        delivery: Delivery,
        (files, code): (Vec<File>, Option<Code>),
        now_ms: u64,
    ) -> Vec<Action> {
        let Ok(order) = self.find(id) else { return Vec::new() };
        let Stage::Working { step, run: current, .. } = &order.stage else { return Vec::new() };
        if current != run {
            return Vec::new();
        }
        let step = step.clone();
        if let Some(review) = &mut order.review {
            review.participants.insert(delivery.session.clone());
        }
        let Delivery { verdict, note, checks, title, description, used, .. } = delivery;
        let back = order
            .pipeline
            .step(&step)
            .and_then(|step| step.back.clone())
            .filter(|_| verdict == Verdict::Rejected);
        order.title = title;
        if let Some(description) = description {
            order.description = Some(description);
            order.described = true;
            order.template = String::new();
        }
        let number = order.next_number(&step);
        let run = run.clone();
        let (by, at_ms) = (None, now_ms);
        let attempt =
            Attempt { step, number, run, verdict, back, by, note, checks, files, at_ms, used, code };
        self.attempted(id, attempt)
    }

    pub fn lost_machine(&mut self, machine: &MachineId) {
        let theirs = |order: &Order| order.main.as_ref().is_some_and(|main| main.machine == *machine);
        for order in self.known.values_mut().filter(|order| theirs(order)) {
            order.main = None;
            self.touched.insert(order.id);
        }
    }

    pub fn lost_session(&mut self, id: OrderId) {
        if let Ok(order) = self.find(id) {
            order.main = None;
            self.touched.insert(id);
        }
    }

    fn attempted(&mut self, id: OrderId, attempt: Attempt) -> Vec<Action> {
        let news = NewsKind::Delivered {
            step: attempt.step.clone(),
            number: attempt.number,
            verdict: attempt.verdict,
            note: attempt.note.clone(),
            files: attempt.files.len(),
        };
        if attempt.by.is_none() {
            self.tell(id, attempt.at_ms, news);
        }
        if let Ok(order) = self.find(id) {
            order.attempts.push(attempt);
            order.stage = Stage::Recording;
        }
        self.follow(id).1
    }

    pub fn recorded(&mut self, id: OrderId, run: &RunId, now_ms: u64) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        let last = order.attempts.last().filter(|last| last.run == *run && order.stage == Stage::Recording);
        let Some(last) = last.cloned() else { return Ok(ignored()) };
        order.title = None;
        order.description = None;
        order.unfit.clear();
        let (stage, news) = advance(order, &last);
        order.stage = stage;
        for kind in news {
            self.tell(id, now_ms, kind);
        }
        Ok(self.follow(id))
    }

    pub fn readied(&mut self, id: OrderId, now_ms: u64) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        if order.stage != Stage::Finishing {
            return Ok(ignored());
        }
        order.stage = Stage::Ready;
        if let Some(review) = &mut order.review {
            review.restart();
        }
        self.tell(id, now_ms, NewsKind::Finished);
        Ok(self.follow(id))
    }

    pub fn merged(&mut self, id: OrderId, now_ms: u64) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        if order.stage != Stage::Ready {
            return Ok(ignored());
        }
        order.stage = Stage::Merged;
        self.tell(id, now_ms, NewsKind::Merged);
        Ok(self.follow(id))
    }

    pub fn checked(&mut self, seen: BTreeMap<OrderId, crate::Ci>) -> Change {
        for (id, ci) in seen {
            if let Some(order) = self.known.get_mut(&id).filter(|order| order.ci != ci) {
                order.ci = ci;
                self.touched.insert(id);
            }
        }
        (Receipt::Applied, Vec::new())
    }

    pub fn cancelled(&mut self, id: OrderId, now_ms: u64) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        if matches!(order.stage, Stage::Cancelled | Stage::Merged) {
            return Ok(ignored());
        }
        order.stage = Stage::Cancelled;
        self.tell(id, now_ms, NewsKind::Cancelled);
        Ok(self.follow(id))
    }

    pub fn write_failed(&mut self, write: &Write, reason: String, now_ms: u64) -> Result<Change, Refusal> {
        let (id, stuck) = match write {
            Write::Issue(placing) => {
                self.placing.remove(&placing.key);
                self.placed.insert(placing.key.clone());
                return Ok((Receipt::Applied, Vec::new()));
            }
            Write::Pull { order, .. } => (*order, Stage::Opening),
            Write::Attempt { order, .. } => (*order, Stage::Recording),
            Write::Answer { .. } | Write::Remark { .. } | Write::Look { .. } => return Ok(ignored()),
            Write::Ready { order, .. } => (*order, Stage::Finishing),
            Write::Cancel { order, .. } => (*order, Stage::Cancelling),
            Write::Merge { order, .. } => return self.unmerged(*order, reason, now_ms),
        };
        let order = self.find(id)?;
        if order.stage != stuck {
            return Ok(ignored());
        }
        order.stage = Stage::Stopped { resume: Box::new(stuck), reason: reason.clone() };
        self.tell(id, now_ms, NewsKind::Stopped { reason });
        Ok(self.follow(id))
    }

    fn unmerged(&mut self, id: OrderId, reason: String, now_ms: u64) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        if !order.is_merging() {
            return Ok(ignored());
        }
        let Some(merging) = &mut order.merging else { return Ok(ignored()) };
        merging.problem = Some(reason.clone());
        self.tell(id, now_ms, NewsKind::Unmerged { reason });
        Ok(self.follow(id))
    }

    pub fn command(
        &mut self,
        id: OrderId,
        key: CommandKey,
        by: &Person,
        command: &Command,
        run: &RunId,
        now_ms: u64,
    ) -> Result<Change, Refusal> {
        let order = self.find(id)?;
        if order.commands.contains(&key) {
            return Ok(ignored());
        }
        let kind = command.kind();
        if !order.can().contains(&kind) {
            return Err(Refusal::NotNow(id));
        }
        let note = command.note().trim().to_owned();
        let at = order.standing_at().cloned();
        order.accepts(command, &note)?;
        order.commands.push(key);
        let extra = order.commands.len().saturating_sub(COMMANDS_KEPT);
        order.commands.drain(..extra);
        let target = if let Command::Back { to, .. } = command { Some(to.clone()) } else { at.clone() };
        let note = if let Command::Hand { to, .. } = command { to.to_string() } else { note };
        let told = NewsKind::Commanded { by: by.clone(), command: kind, step: target, note: note.clone() };
        let human = |order: &Order, verdict, back| {
            let step = at.clone().unwrap_or_else(|| order.pipeline.first().id.clone());
            let number = order.next_number(&step);
            let (checks, files) = (Vec::new(), Vec::new());
            Attempt {
                step,
                number,
                run: run.clone(),
                verdict,
                back,
                by: Some(by.clone()),
                note: note.clone(),
                checks,
                files,
                at_ms: now_ms,
                used: None,
                code: None,
            }
        };
        order.merging = None;
        let attempt = match command {
            Command::Approve { .. } => Some(human(order, Verdict::Passed, None)),
            Command::Back { to, .. } => Some(human(order, Verdict::Rejected, Some(to.clone()))),
            Command::Retry { .. }
            | Command::Answer { .. }
            | Command::Say { .. }
            | Command::Start { .. }
            | Command::Hand { .. }
            | Command::Pause
            | Command::Resume
            | Command::Cancel
            | Command::Merge => {
                order.obey(command, by, &note, now_ms);
                None
            }
        };
        if !matches!(kind, CommandKind::Pause | CommandKind::Resume | CommandKind::Answer | CommandKind::Say)
        {
            order.forgiven = order.attempts.len() + usize::from(attempt.is_some());
        }
        self.tell(id, now_ms, told);
        let mut actions = match attempt {
            Some(attempt) => self.attempted(id, attempt),
            None if kind == CommandKind::Say => {
                self.touched.insert(id);
                Vec::new()
            }
            None => self.follow(id).1,
        };
        let order = self.known.get(&id);
        if kind == CommandKind::Answer {
            actions.extend(order.into_iter().flat_map(unnoted));
        }
        if let Some(remark) =
            order.filter(|_| kind == CommandKind::Say).and_then(|order| order.remarks.last())
        {
            actions.push(Action::Write(Write::Remark { order: id, remark: remark.clone() }));
        }
        if kind == CommandKind::Hand {
            actions.extend(order.and_then(jotting));
        }
        Ok((Receipt::Applied, actions))
    }

    pub fn found(&mut self, found: Vec<Found>, now_ms: u64) -> Change {
        let mut actions = Vec::new();
        for one in found {
            let placing = self.placing.remove(&one.key);
            if placing.is_some() {
                self.placed.insert(one.key.clone());
            }
            let (id, news) = (one.id, history(&one));
            let mut order = rebuild(one);
            order.review = placing.and_then(|item| item.review).map(crate::Review::new).map(Box::new);
            let unseen = order.look.as_ref().is_some_and(|look| look.glance == Glance::Survey);
            if unseen && order.pull.is_none() && order.stage == Stage::Opening {
                order.stage = Stage::Looking;
            }
            let ended = [(Stage::Merged, NewsKind::Merged), (Stage::Cancelled, NewsKind::Cancelled)];
            let ended = ended.into_iter().find(|(stage, _)| *stage == order.stage).map(|(_, news)| news);
            let known = self.known.get_mut(&id);
            let reopened =
                known.as_ref().is_some_and(|known| known.stage == Stage::Cancelled) && ended.is_none();
            match known {
                Some(known) if !reopened => {
                    if let Some(ended) = ended.filter(|_| known.stage != order.stage) {
                        known.stage = order.stage;
                        self.touched.insert(id);
                        self.tell(id, now_ms, ended);
                    }
                }
                Some(_) => {
                    self.known.insert(id, order);
                    actions.extend(self.follow(id).1);
                }
                None => {
                    self.news.extend(news);
                    self.known.insert(id, order);
                    actions.extend(self.follow(id).1);
                }
            }
        }
        (Receipt::Applied, actions)
    }

    fn tell(&mut self, order: OrderId, at_ms: u64, kind: NewsKind) {
        self.news.push(News { order, at_ms, kind });
    }

    fn follow(&mut self, id: OrderId) -> Change {
        self.touched.insert(id);
        (Receipt::Applied, self.known.get(&id).and_then(pending).into_iter().collect())
    }

    fn find(&mut self, id: OrderId) -> Result<&mut Order, Refusal> {
        self.known.get_mut(&id).ok_or(Refusal::UnknownOrder(id))
    }
}

impl Order {
    fn obey(&mut self, command: &Command, by: &Person, note: &str, now_ms: u64) {
        match command {
            Command::Approve { .. } | Command::Back { .. } => {}
            Command::Retry { .. } if self.stage == Stage::Advised => self.look_again(),
            Command::Retry { .. } => self.retry(note),
            Command::Answer { .. } => self.settle(by, note, now_ms),
            Command::Say { .. } => {
                self.remark(by, note, now_ms);
                if matches!(self.stage, Stage::Looking | Stage::Advised | Stage::Waiting { .. }) {
                    self.look_again();
                }
            }
            Command::Start { .. } => self.stage = Stage::Opening,
            Command::Hand { to, .. } => {
                self.stage = Stage::Cancelling;
                self.jot(format!("转给了 {to}。"), false);
            }
            Command::Pause => self.paused = true,
            Command::Resume => self.paused = false,
            Command::Cancel => (self.stage, self.paused) = (Stage::Cancelling, false),
            Command::Merge => self.merging = Some(Merging { by: by.clone(), problem: None }),
        }
    }

    fn settle(&mut self, by: &Person, text: &str, now_ms: u64) {
        let Stage::Working { step, run, since_ms, held, asked, .. } = &mut self.stage else { return };
        let Some(Asked { number, question, since_ms: asked_at_ms }) = asked.take() else { return };
        match held {
            Some(held) => held.since_ms = held.since_ms.min(asked_at_ms),
            None => *since_ms += now_ms.saturating_sub(asked_at_ms),
        }
        self.answers.push(Answer {
            number,
            step: step.clone(),
            run: run.clone(),
            question,
            by: by.clone(),
            text: text.to_owned(),
            at_ms: now_ms,
            heard: false,
            noted: false,
        });
    }
}

fn ignored() -> Change {
    (Receipt::AlreadyDone, Vec::new())
}

fn unnoted(order: &Order) -> impl Iterator<Item = Action> {
    let remarks = order.remarks.iter().filter(|remark| !remark.noted);
    let remarks =
        remarks.map(|remark| Action::Write(Write::Remark { order: order.id, remark: remark.clone() }));
    let answers = order.answers.iter().filter(|answer| !answer.noted).map(|answer| {
        let step = order.pipeline.step(&answer.step);
        let step = step.map_or_else(|| answer.step.to_string(), |step| step.name.clone());
        Action::Write(Write::Answer { order: order.id, answer: answer.clone(), step })
    });
    answers.chain(remarks).chain(jotting(order))
}

fn jotting(order: &Order) -> Option<Action> {
    let jot = order.look.as_ref()?.jot.clone()?;
    Some(Action::Write(Write::Look { order: order.id, jot }))
}

fn failed(reason: &str) -> Advice {
    let (kind, reason) = (AdviceKind::Failed, reason.to_owned());
    Advice { kind, about: None, ours: false, pipeline: None, reason }
}

fn pending(order: &Order) -> Option<Action> {
    let id = order.id;
    match (&order.stage, order.pull) {
        (Stage::Opening, _) => {
            Some(Action::Write(Write::Pull { order: id, title: order.spec.title().to_owned() }))
        }
        (Stage::Recording, Some(pull)) => {
            let attempt = order.attempts.last()?.clone();
            let name = |id: &StepId| {
                order.pipeline.step(id).map_or_else(|| id.to_string(), |step| step.name.clone())
            };
            let (step, back) = (name(&attempt.step), attempt.back.as_ref().map(name));
            let (title, description) = (order.title.clone(), order.description.clone());
            Some(Action::Write(Write::Attempt { order: id, pull, attempt, step, back, title, description }))
        }
        (Stage::Finishing, Some(pull)) => Some(Action::Write(Write::Ready { order: id, pull })),
        (Stage::Cancelling, pull) => Some(Action::Write(Write::Cancel { order: id, pull })),
        (Stage::Ready, Some(pull)) if order.is_merging() => {
            let by = order.merging.as_ref()?.by.clone();
            let commit = order.handed_in().map(ToOwned::to_owned);
            Some(Action::Write(Write::Merge { order: id, pull, commit, by }))
        }
        _ => None,
    }
}

fn advance(order: &Order, last: &Attempt) -> (Stage, Vec<NewsKind>) {
    let stop = |step: &StepId, reason: String| {
        let resume = Box::new(Stage::Queued { step: step.clone(), note: None });
        (Stage::Stopped { resume, reason: reason.clone() }, vec![NewsKind::Stopped { reason }])
    };
    let name = |id: &StepId| order.pipeline.step(id).map_or_else(|| id.to_string(), |step| step.name.clone());
    match (last.verdict, &last.back) {
        (Verdict::Passed, _) => match order.pipeline.after(&last.step) {
            None => (Stage::Finishing, Vec::new()),
            Some(Step { id, kind: StepKind::Human, .. }) => {
                (Stage::Asking { step: id.clone() }, vec![NewsKind::Asking { step: id.clone() }])
            }
            Some(Step { id, .. }) => {
                (Stage::Queued { step: id.clone(), note: None }, vec![NewsKind::Queued { step: id.clone() }])
            }
        },
        (Verdict::Rejected, Some(to)) => {
            let own = |attempt: &&Attempt| {
                attempt.step == last.step && attempt.verdict == Verdict::Rejected && attempt.by.is_none()
            };
            let times = order.attempts.iter().skip(order.forgiven).filter(own).count();
            let limit = usize::try_from(order.pipeline.max_back).expect("上限是个小数字");
            if last.by.is_none() && times > limit {
                return stop(to, format!("「{}」退回了 {limit} 次还没通过。{}", name(&last.step), last.note));
            }
            let news = NewsKind::Returned { from: last.step.clone(), to: to.clone() };
            (Stage::Queued { step: to.clone(), note: None }, vec![news])
        }
        (Verdict::Rejected, None) => {
            stop(&last.step, format!("「{}」没通过。{}", name(&last.step), last.note))
        }
        (Verdict::Blocked, _) => stop(&last.step, format!("「{}」做不了。{}", name(&last.step), last.note)),
    }
}

fn history(found: &Found) -> Vec<News> {
    let placed =
        News { order: found.id, at_ms: found.at_ms, kind: NewsKind::Placed { by: found.by.clone() } };
    let answers = found.answers.iter().map(|answer| {
        let (by, step, note) = (answer.by.clone(), Some(answer.step.clone()), answer.text.clone());
        let kind = NewsKind::Commanded { by, command: CommandKind::Answer, step, note };
        News { order: found.id, at_ms: answer.at_ms, kind }
    });
    let remarks = found.remarks.iter().map(|remark| {
        let (by, note) = (remark.by.clone(), remark.text.clone());
        let kind = NewsKind::Commanded { by, command: CommandKind::Say, step: None, note };
        News { order: found.id, at_ms: remark.at_ms, kind }
    });
    let attempts = found.attempts.iter().map(|attempt| {
        let kind = match &attempt.by {
            None => NewsKind::Delivered {
                step: attempt.step.clone(),
                number: attempt.number,
                verdict: attempt.verdict,
                note: attempt.note.clone(),
                files: attempt.files.len(),
            },
            Some(by) => NewsKind::Commanded {
                by: by.clone(),
                command: if attempt.back.is_some() { CommandKind::Back } else { CommandKind::Approve },
                step: attempt.back.clone().or_else(|| Some(attempt.step.clone())),
                note: attempt.note.clone(),
            },
        };
        News { order: found.id, at_ms: attempt.at_ms, kind }
    });
    let mut all: Vec<_> = std::iter::once(placed).chain(attempts).chain(answers).chain(remarks).collect();
    all.sort_by_key(|news| news.at_ms);
    all
}

fn rebuild(found: Found) -> Order {
    let Found { id, key, spec, by, pipeline, commit, closed, pull, attempts, answers, remarks, look, at_ms } =
        found;
    let trouble = pipeline.as_ref().err().cloned();
    let pipeline = pipeline.unwrap_or_else(|_| Pipeline::plain());
    let done = attempts.last().is_some_and(|last| {
        last.verdict == Verdict::Passed
            && pipeline.step(&last.step).is_some()
            && pipeline.after(&last.step).is_none()
    });
    let stage = match pull {
        Some(Pull { state: PullState::Merged, .. }) => Stage::Merged,
        Some(Pull { state: PullState::Closed, .. }) => Stage::Cancelled,
        _ if closed => Stage::Cancelled,
        _ if trouble.is_some() => {
            Stage::Stopped { resume: Box::new(Stage::Opening), reason: trouble.unwrap_or_default() }
        }
        Some(Pull { state: PullState::Ready, .. }) if done => Stage::Ready,
        _ => Stage::Opening,
    };
    let described = attempts.iter().any(|attempt| attempt.by.is_none() && attempt.verdict == Verdict::Passed);
    Order {
        sessions: Box::default(),
        review: None,
        look: look.map(Look::recall).map(Box::new),
        id,
        key,
        spec,
        by,
        pipeline,
        commit,
        pull: pull.map(|pull| pull.number),
        attempts,
        stage,
        paused: false,
        main: None,
        unfit: BTreeSet::new(),
        template: String::new(),
        title: None,
        description: None,
        described,
        forgiven: 0,
        commands: Vec::new(),
        questions: answers.iter().map(|answer| answer.number).max().unwrap_or_default(),
        answers,
        remarks,
        placed_at_ms: at_ms,
        merging: None,
        ci: crate::Ci::default(),
    }
}

impl Orders {
    pub fn revoke_merges(&mut self, now_ms: u64) {
        for placing in self.placing.values_mut() {
            if let Some(policy) = &mut placing.review {
                policy.auto_merge = false;
                self.placed.insert(placing.key.clone());
            }
        }
        for order in self.known.values_mut() {
            if let Some(review) = &mut order.review
                && review.policy.auto_merge
                && !matches!(order.stage, Stage::Merged | Stage::Cancelled)
            {
                review.policy.auto_merge = false;
                review.generation += 1;
                self.touched.insert(order.id);
                self.news.push(News {
                    order: order.id,
                    at_ms: now_ms,
                    kind: NewsKind::Review { status: "已取消自动合并授权".into() },
                });
            }
        }
    }

    pub fn review_step(&mut self, id: OrderId, phase: crate::Phase, now_ms: u64) {
        let Ok(order) = self.find(id) else { return };
        let Some(review) = &mut order.review else { return };
        review.phase = phase;
        review.generation += 1;
        let status = review.status().to_owned();
        self.touched.insert(id);
        self.tell(id, now_ms, NewsKind::Review { status });
    }

    pub fn observed(
        &mut self,
        id: OrderId,
        generation: u64,
        observation: crate::Observation,
        now_ms: u64,
    ) -> Result<Change, Refusal> {
        use crate::{Finding, Observation, Phase};
        let order = self.find(id)?;
        if order.formal().is_none_or(|review| review.generation != generation) {
            return Ok(ignored());
        }
        let review = order.review.as_mut().expect("正在审这张单");
        let before = review.clone();
        match observation {
            Observation::Merged => {
                order.stage = Stage::Merged;
                self.tell(id, now_ms, NewsKind::Merged);
                return Ok(self.follow(id));
            }
            Observation::Unavailable(reason) => {
                review.block = reason;
            }
            Observation::Snapshot { version, brief, ci, block, published } => {
                review.ci = ci;
                review.block = block;
                if review.version.as_ref() != Some(&version) {
                    review.phase = Phase::Queued(brief);
                    review.version = Some(version);
                } else if published && let Phase::Posting(report) = &review.phase {
                    let report = report.clone();
                    review.previous.clone_from(&report.text);
                    review.phase = Phase::Posted(report.clone());
                    if report.finding == Finding::Revise {
                        let code=order.pipeline.steps.iter().rev().find(|step|{
                            matches!(&step.kind, StepKind::Session {output,..} if output.contains(&crate::FileKind::Code))
                        });
                        if let Some(code) = code {
                            review.generation += 1;
                            let step = code.id.clone();
                            let number = order.next_number(&step);
                            let note = format!(
                                "独立评审要求修改，完整报告见 PR。\n{}",
                                report.text.chars().take(650).collect::<String>()
                            );
                            let attempt = Attempt {
                                step: step.clone(),
                                number,
                                run: report.run,
                                verdict: Verdict::Rejected,
                                back: Some(step),
                                by: None,
                                note,
                                checks: Vec::new(),
                                files: Vec::new(),
                                at_ms: now_ms,
                                used: None,
                                code: None,
                            };
                            return Ok((Receipt::Applied, self.attempted(id, attempt)));
                        }
                        review.block = "没有交代码的节点，请手动选择退回位置".into();
                    }
                }
            }
        }
        if *review == before {
            return Ok(ignored());
        }
        review.generation += 1;
        let status = format!("{}　{}　{}", review.status(), review.ci, review.block);
        self.tell(id, now_ms, NewsKind::Review { status });
        Ok(self.follow(id))
    }
}
