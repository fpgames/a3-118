use crate::{
    Action, Advice, AdviceKind, Command, CommandKind, Config, Glance, NOTE_LIMIT, NewsKind, OpenPull, Order,
    OrderId, Person, Pipeline, PipelineId, Receipt, Refusal, RunId, Stage, StepKind,
    look::{self, Sight},
};

use super::{Change, Orders, failed, ignored, jotting};

type Setup<'a> = (Option<&'a Config>, Option<&'a String>);

impl Orders {
    pub fn looking(&self) -> Option<&Order> {
        self.all().find(|order| order.stage == Stage::Looking)
    }

    pub fn surveyed(&mut self, id: OrderId, pulls: Result<Vec<OpenPull>, String>, now_ms: u64) -> Change {
        let Ok(order) = self.find(id) else { return ignored() };
        let waits = order.stage == Stage::Looking;
        let Some(look) = order.look.as_mut().filter(|look| waits && look.glance == Glance::Survey) else {
            return ignored();
        };
        match pulls {
            Ok(pulls) => {
                look.glance = Glance::Queued(pulls);
                self.touched.insert(id);
            }
            Err(reason) => self.advise(id, failed(&reason), now_ms),
        }
        (Receipt::Applied, Vec::new())
    }

    fn waits_for(&self, order: &Order, on: OrderId) -> bool {
        let mut current = order;
        for _ in 0..self.known.len() {
            let Stage::Waiting { on: next } = current.stage else { return false };
            if next == on {
                return true;
            }
            let Some(next) = self.known.get(&next) else { return false };
            current = next;
        }
        true
    }

    pub fn look_over(&self, id: OrderId, config: &Config) -> Option<String> {
        let order = self.known.get(&id)?;
        let Glance::Queued(pulls) = &order.look.as_ref()?.glance else { return None };
        let counts = |other: &&Order| {
            let gone = matches!(other.stage, Stage::Cancelling | Stage::Cancelled);
            let unseen = matches!(other.stage, Stage::Looking | Stage::Advised) && other.id > id;
            other.id != id && !gone && !unseen && !self.waits_for(other, id)
        };
        let others: Vec<_> = self.all().filter(counts).collect();
        Some(look::brief(order, &others, pulls, config))
    }

    pub fn gazing(&mut self, id: OrderId, run: RunId, now_ms: u64) {
        let Ok(order) = self.find(id) else { return };
        let Some(look) = &mut order.look else { return };
        let Glance::Queued(pulls) = &look.glance else { return };
        let pulls = pulls.iter().map(|pull| pull.number).collect();
        look.glance = Glance::Working { run, since_ms: now_ms, pulls };
        self.touched.insert(id);
    }

    pub fn looked(
        &mut self,
        id: OrderId,
        run: &RunId,
        said: Result<String, String>,
        (config, commit): Setup<'_>,
        now_ms: u64,
    ) -> Vec<Action> {
        let Some(order) = self.known.get(&id).filter(|order| order.looker() == Some(run)) else {
            return Vec::new();
        };
        let unsaid = said.is_err();
        let sight =
            said.and_then(|text| Sight::read(&text).map_err(|problem| format!("工头没说清楚：{problem}")));
        let judged = sight.and_then(|sight| self.judge(order, sight, config));
        let fresh = order.look.as_ref().is_some_and(|look| !look.again);
        if judged.is_err() && !unsaid && fresh {
            return self.ask_again(id);
        }
        let (advice, after) = match judged {
            Ok(judged) => judged,
            Err(reason) => (failed(&reason), None),
        };
        let route = config.and_then(|config| config.find(advice.pipeline.as_ref()?)).cloned();
        let Ok(order) = self.find(id) else { return Vec::new() };
        let Some(look) = &mut order.look else { return Vec::new() };
        look.after = after;
        if let Some(route) = route.filter(|_| look.picks) {
            (order.pipeline, order.commit) = (route, commit.cloned());
        }
        self.advise(id, advice, now_ms);
        let mut actions = self.follow(id).1;
        actions.extend(self.known.get(&id).and_then(jotting));
        actions
    }

    fn ask_again(&mut self, id: OrderId) -> Vec<Action> {
        if let Ok(order) = self.find(id) {
            order.look_again();
            if let Some(look) = &mut order.look {
                look.again = true;
            }
            self.touched.insert(id);
        }
        Vec::new()
    }

    fn judge(
        &self,
        order: &Order,
        sight: Sight,
        config: Option<&Config>,
    ) -> Result<(Advice, Option<OrderId>), String> {
        let Sight { mut kind, about, after, pipeline, reason } = sight;
        let look = order.look.as_ref().ok_or("这张单不用看")?;
        let Glance::Working { pulls, .. } = &look.glance else { return Err("这张单不在看".to_owned()) };
        let find = |number: u64| {
            let mut others = self.all().filter(|other| other.id != order.id);
            others.find(|other| other.id.0 == number || other.pull == Some(number))
        };
        let named = pipeline.and_then(|name| PipelineId::parse(&name).ok());
        let named = named.filter(|name| config.is_some_and(|config| config.find(name).is_some()));
        if look.picks && named.is_none() {
            return Err("工头没有选出一条能用的流水线".to_owned());
        }
        let mut after =
            after.and_then(find).filter(|other| other.stage == Stage::Merged).map(|other| other.id);
        let other = about.and_then(find);
        if about == Some(order.id.0) || (about.is_some() && about == order.pull) {
            return Err("工头说的是这张单自己".to_owned());
        }
        if let Some(number) = about
            && other.is_none()
            && !pulls.contains(&number)
        {
            return Err(format!("工头说到了 #{number}，但是没有这张单"));
        }
        if let Some(other) = other {
            match (&other.stage, kind) {
                (Stage::Cancelling | Stage::Cancelled, _) => {
                    return Err(format!("工头说到了 {}，但是它已经撤销了", other.id));
                }
                (Stage::Merged, AdviceKind::Belongs) => (kind, after) = (AdviceKind::Go, Some(other.id)),
                (_, AdviceKind::Wait) if self.waits_for(other, order.id) => {
                    return Err(format!("{} 正等着这张单，两边不能互相等", other.id));
                }
                _ => {}
            }
        }
        let about =
            about.filter(|_| kind != AdviceKind::Go).map(|number| other.map_or(number, |other| other.id.0));
        let pipeline = named.filter(|name| look.picks || *name != order.pipeline.id);
        Ok((Advice { kind, about, ours: other.is_some(), pipeline, reason }, after))
    }

    pub(super) fn advise(&mut self, id: OrderId, advice: Advice, now_ms: u64) {
        let Ok(order) = self.find(id) else { return };
        let on = advice.about.filter(|_| advice.ours).map(OrderId);
        order.stage = match (advice.kind, on) {
            (AdviceKind::Go, _) => Stage::Opening,
            (AdviceKind::Wait, Some(on)) => Stage::Waiting { on },
            _ => Stage::Advised,
        };
        let go = advice.kind == AdviceKind::Go;
        let (about, reason) = (advice.about.unwrap_or_default(), &advice.reason);
        let route = format!("走「{}」。", order.pipeline.name);
        let text = match advice.kind {
            AdviceKind::Go => {
                let look = order.look.as_ref();
                let route = look.filter(|look| look.picks).map_or("", |_| route.as_str());
                let after = look.and_then(|look| look.after).map(|id| format!("接着 {id} 做。"));
                Some(format!("可以开工。{route}{}{reason}", after.unwrap_or_default()))
            }
            AdviceKind::Belongs => Some(format!("像是 #{about} 的意见，先停下来等人定。{reason}")),
            AdviceKind::Same => Some(format!("和 #{about} 重复，先停下来等人定。{reason}")),
            AdviceKind::Wait if on.is_some() => Some(format!("等 #{about} 合并了再开工。{reason}")),
            AdviceKind::Wait => Some(format!("要等 #{about}，先停下来等人定。{reason}")),
            AdviceKind::Clash => Some(format!("和 #{about} 冲突，先停下来等人定。{reason}")),
            AdviceKind::Unclear => Some(format!("还没说清楚，先停下来等人定。{reason}")),
            AdviceKind::Failed => None,
        };
        let news = NewsKind::Looked { advice: advice.kind, about: advice.about, reason: reason.clone() };
        if let Some(look) = &mut order.look {
            (look.glance, look.advice) = (Glance::Done, Some(advice));
        }
        if let Some(text) = text {
            order.jot(format!("工头看过了：{text}"), go);
        }
        self.touched.insert(id);
        self.tell(id, now_ms, news);
    }

    pub fn release(&mut self, foreman: bool, now_ms: u64) -> Vec<Action> {
        let stage = |on: &OrderId| self.known.get(on).map(|order| &order.stage);
        let moves = self.all().filter_map(|order| {
            if let Stage::Waiting { on } = &order.stage {
                let other = stage(on);
                let gone = matches!(other, Some(Stage::Cancelled | Stage::Cancelling) | None);
                return match other {
                    Some(Stage::Merged) => Some((order.id, Some(*on))),
                    _ if gone => Some((order.id, None)),
                    _ => None,
                };
            }
            (order.stage == Stage::Looking && !foreman).then_some((order.id, None))
        });
        let mut actions = Vec::new();
        for (id, on) in moves.collect::<Vec<_>>() {
            let Ok(order) = self.find(id) else { continue };
            let chosen = order.look.as_ref().is_none_or(|look| !look.picks || look.jots > 0);
            match on {
                Some(on) => {
                    order.stage = Stage::Opening;
                    order.jot(format!("{on} 合并了，开工。"), true);
                    self.tell(id, now_ms, NewsKind::Released { on });
                }
                None if foreman => order.look_again(),
                None if chosen => order.stage = Stage::Opening,
                None => self.advise(id, failed("现在没有工头，选一条流水线再开工"), now_ms),
            }
            actions.extend(self.follow(id).1);
            actions.extend(self.known.get(&id).and_then(jotting));
        }
        actions
    }

    pub fn jotted(&mut self, id: OrderId, number: u32) {
        let look = self.find(id).ok().and_then(|order| order.look.as_mut());
        if let Some(look) = look
            && look.jot.take_if(|jot| jot.number == number).is_some()
        {
            self.touched.insert(id);
        }
    }

    pub fn started_anyway(
        &mut self,
        id: OrderId,
        by: &Person,
        route: Option<(Pipeline, Option<String>)>,
    ) -> Option<Action> {
        let order = self.find(id).ok()?;
        if let Some(route) = route {
            (order.pipeline, order.commit) = route;
        }
        let look = order.look.as_mut()?;
        look.glance = Glance::Done;
        let text = format!("{by} 让它直接开工，走「{}」。", order.pipeline.name);
        order.jot(text, true);
        let jot = jotting(order);
        self.touched.insert(id);
        jot
    }

    pub fn handing(&self, id: OrderId, to: OrderId, now: bool) -> Result<Command, Refusal> {
        let order = self.known.get(&id).ok_or(Refusal::UnknownOrder(id))?;
        let target = self.known.get(&to).filter(|_| to != id).ok_or(Refusal::UnknownOrder(to))?;
        let (spec, can) = (&order.spec, target.can());
        let mut note = format!(
            "{}\n\n要做什么：{}\n不做什么：{}\n怎么算做好：{}",
            spec.title(),
            spec.want(),
            spec.skip(),
            spec.done()
        );
        if !order.remarks.is_empty() {
            note = format!("{note}\n{}", crate::remarks(&order.remarks));
        }
        if can.contains(&CommandKind::Say) {
            return Ok(Command::Say { note, now });
        }
        let at = target.standing_at().filter(|_| can.contains(&CommandKind::Back));
        let behind = at.and_then(|at| {
            let mut steps = target.pipeline.steps.iter().rev();
            steps.find(|step| step.kind != StepKind::Human && target.pipeline.reaches_back(at, &step.id))
        });
        let step = behind.ok_or(Refusal::NotNow(to))?;
        let tail = format!("（全文见 {id}）");
        let short = crate::factory::clip(&note, NOTE_LIMIT - tail.len());
        let note = if short.len() < note.len() { format!("{short}{tail}") } else { note };
        Ok(Command::Back { to: step.id.clone(), note })
    }
}
