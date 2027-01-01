use std::collections::BTreeMap;

use a3_core::{Factory, Order, OrderId, Pipeline, PipelineId, Spec, Stage};
use a3_decide::{Answer, Judge, Question, Verdicts};
use a3_gateway::{Advice, Concern};
use serde_json::{Value, json};
use tracing::warn;

const OPEN_LIMIT: usize = 180;
const DONE_LIMIT: usize = 60;
const WANT_LIMIT: usize = 200;
const SURELY_SAME: f64 = 0.8;
const SURELY_TOUCH: f64 = 0.6;
const SURELY_ELSEWHERE: f64 = 0.8;
const HARDLY_CLEAR: f64 = 0.3;
const NONE: &str = "none";

pub(crate) struct Intake {
    state: Value,
    questions: BTreeMap<String, Question>,
    chosen: PipelineId,
    pipelines: Vec<Pipeline>,
    orders: BTreeMap<String, (OrderId, String)>,
}

fn choice(instructions: &str, criteria: BTreeMap<String, String>) -> Question {
    Question::Choice { instructions: instructions.to_owned(), criteria }
}

fn names<'a>(orders: impl Iterator<Item = &'a &'a Order>, none: &str) -> BTreeMap<String, String> {
    let named = orders.map(|order| (order.id.0.to_string(), format!("第 {} 号", order.id.0)));
    named.chain([(NONE.to_owned(), none.to_owned())]).collect()
}

impl Intake {
    pub fn new(factory: &Factory, spec: &Spec, chosen: PipelineId) -> Self {
        let mut all: Vec<_> = factory.orders().collect();
        all.sort_by_key(|order| std::cmp::Reverse(order.id));
        let open =
            |order: &&&Order| !matches!(order.stage, Stage::Merged | Stage::Cancelling | Stage::Cancelled);
        let open: Vec<_> = all.iter().filter(open).copied().take(OPEN_LIMIT).collect();
        let done: Vec<_> =
            all.iter().filter(|order| order.stage == Stage::Merged).copied().take(DONE_LIMIT).collect();
        let pipelines = factory.config().and_then(|config| config.as_ref().ok());
        let pipelines = pipelines.map(|config| config.pipelines.clone()).unwrap_or_default();

        let about = |order: &Order| {
            let want: String = order.spec.want().chars().take(WANT_LIMIT).collect();
            format!("{}：{want}", order.spec.title())
        };
        let doing: BTreeMap<_, _> = open.iter().map(|order| (order.id.0.to_string(), about(order))).collect();
        let finished: BTreeMap<_, _> =
            done.iter().map(|order| (order.id.0.to_string(), order.spec.title())).collect();
        let state = json!({
            "新单": {
                "标题": spec.title(), "要做什么": spec.want(),
                "不做什么": spec.skip(), "怎么算做好": spec.done(),
            },
            "正在做的单": doing,
            "做完的单": finished,
        });

        let clear = "新单写清楚了要做什么、怎么算做好，不用再问就能开工";
        let mut questions =
            BTreeMap::from([("clear".to_owned(), Question::Likely { instructions: clear.to_owned() })]);
        if !(open.is_empty() && done.is_empty()) {
            let same = "新单要的东西，和哪一张单要的是同一件事，那张做了新单就不用再做";
            let options = names(open.iter().chain(&done), "没有，是一件新的事");
            questions.insert("same".to_owned(), choice(same, options));
        }
        if !open.is_empty() {
            let touch = "新单要改的页面或功能，和哪一张正在做的单是同一块，同时做会互相影响";
            questions.insert("touch".to_owned(), choice(touch, names(open.iter(), "没有，可以同时做")));
        }
        if pipelines.len() > 1 && pipelines.iter().all(|pipeline| !pipeline.when.is_empty()) {
            let options = pipelines.iter().map(|one| (one.id.to_string(), one.when.clone())).collect();
            questions.insert("pipeline".to_owned(), choice("新单符合哪一种情况", options));
        }
        let orders = open.iter().chain(&done);
        let orders =
            orders.map(|one| (one.id.0.to_string(), (one.id, one.spec.title().to_owned()))).collect();
        Self { state, questions, chosen, pipelines, orders }
    }

    pub async fn ask(self, judge: &Judge) -> Advice {
        match judge.ask(&self.state, &self.questions).await {
            Ok(answers) => Advice { concerns: self.concerns(&answers), problem: None },
            Err(problem) => {
                warn!("接单时没查成。{problem}");
                Advice { concerns: Vec::new(), problem: Some(problem.to_string()) }
            }
        }
    }

    fn concerns(&self, answers: &Verdicts) -> Vec<Concern> {
        let best = |name: &str| match answers.get(name) {
            Some(Answer::Choice { choice, probabilities }) => {
                Some((choice.as_str(), probabilities.get(choice).copied()?))
            }
            Some(Answer::Likely { .. }) | None => None,
        };
        let order = |name: &str, enough: f64| {
            let (choice, sure) = best(name).filter(|(_, sure)| *sure >= enough)?;
            let (order, title) = self.orders.get(choice)?;
            Some((*order, title.clone(), sure))
        };
        let same = order("same", SURELY_SAME);
        let touch = order("touch", SURELY_TOUCH)
            .filter(|(order, ..)| same.as_ref().is_none_or(|(known, ..)| known != order));
        let unclear = match answers.get("clear") {
            Some(Answer::Likely { noul }) if *noul < HARDLY_CLEAR => Some(Concern::Unclear),
            _ => None,
        };
        let elsewhere = best("pipeline")
            .filter(|(choice, sure)| *sure >= SURELY_ELSEWHERE && *choice != self.chosen.as_str());
        let elsewhere =
            elsewhere.and_then(|(choice, _)| self.pipelines.iter().find(|one| one.id.as_str() == choice));
        let same = same.map(|(order, title, sure)| Concern::Same { order, title, sure });
        let touch = touch.map(|(order, title, sure)| Concern::Touch { order, title, sure });
        let elsewhere = elsewhere.map(|one| Concern::Pipeline { id: one.id.clone(), name: one.name.clone() });
        [same, touch, unclear, elsewhere].into_iter().flatten().collect()
    }
}
