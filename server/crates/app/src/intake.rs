use std::{cmp::Reverse, collections::BTreeMap};

use a3_core::{Factory, Order, OrderId, Pipeline, PipelineId, Spec, Stage};
use a3_decide::{Answer, Judge, Question, Verdicts};
use a3_gateway::{Advice, Concern};
use futures_util::future::join_all;
use serde_json::{Value, json};
use tracing::warn;

const OPEN_LIMIT: usize = 60;
const DONE_LIMIT: usize = 60;
const AT_ONCE: usize = 12;
const SHOWN: usize = 5;
const WANT_LIMIT: usize = 200;
const SURELY_SAME: f64 = 0.5;
const HARDLY_APART: f64 = 0.3;
const SURELY_VAGUE: f64 = 0.8;
const SURELY_ELSEWHERE: f64 = 0.8;
const VAGUE: &str = "vague";
const PIPELINE: &str = "pipeline";
const SAME: &str = "same";
const NEEDS: &str = "needs";
const FOLLOWS: &str = "follows";
const TOUCHES: &str = "touches";
const APART: &str = "apart";
const RELATIONS: [(&str, &str); 5] = [
    (SAME, "要的结果一模一样，那张做完，新单就完全不用做了"),
    (NEEDS, "新单要用到那张做出来的东西，得先有它"),
    (FOLLOWS, "在那张做好的基础上接着改，比如修它的毛病、改回去、再加点东西"),
    (TOUCHES, "是两件不同的事，但要改同一个页面或同一个功能"),
    (APART, "没有关系"),
];

struct Known {
    id: OrderId,
    title: String,
    about: String,
    open: bool,
}

struct Paper {
    state: Value,
    questions: BTreeMap<String, Question>,
}

pub(crate) struct Intake {
    papers: Vec<Paper>,
    known: Vec<Known>,
    chosen: PipelineId,
    pipelines: Vec<Pipeline>,
}

impl Known {
    fn read(order: &Order, open: bool) -> Self {
        let want: String = order.spec.want().chars().take(WANT_LIMIT).collect();
        let (title, state) = (order.spec.title().to_owned(), if open { "正在做" } else { "做完了" });
        Self { id: order.id, about: format!("{state}：{title}。{want}"), title, open }
    }

    fn ask(&self) -> (String, Question) {
        let criteria = RELATIONS.map(|(name, about)| (name.to_owned(), about.to_owned())).into();
        let instructions = format!("新单和已有的第 {} 号是什么关系", self.id.0);
        (self.id.0.to_string(), Question::Choice { instructions, criteria })
    }

    fn concern(&self, answers: &Verdicts) -> Option<Concern> {
        let Answer::Choice { probabilities, .. } = answers.get(&self.id.0.to_string())? else { return None };
        let chance = |name: &str| probabilities.get(name).copied().unwrap_or_default();
        let (order, title) = (self.id, self.title.clone());
        let (same, wait, touch) = (chance(SAME), chance(NEEDS) + chance(FOLLOWS), chance(TOUCHES));
        if same >= SURELY_SAME {
            return Some(Concern::Same { order, title, sure: same });
        }
        if !self.open || chance(APART) > HARDLY_APART {
            return None;
        }
        Some(if wait >= touch {
            Concern::Wait { order, title, sure: wait }
        } else {
            Concern::Touch { order, title, sure: touch }
        })
    }
}

fn weight(concern: &Concern) -> (u8, f64) {
    match concern {
        Concern::Same { sure, .. } => (0, *sure),
        Concern::Wait { sure, .. } => (1, *sure),
        Concern::Touch { sure, .. } => (2, *sure),
        Concern::Unclear | Concern::Pipeline { .. } => (3, 1.0),
    }
}

impl Intake {
    pub fn new(factory: &Factory, spec: &Spec, chosen: PipelineId) -> Self {
        let mut all: Vec<_> = factory.orders().collect();
        all.sort_by_key(|order| Reverse(order.id));
        let over =
            |order: &Order| matches!(order.stage, Stage::Merged | Stage::Cancelling | Stage::Cancelled);
        let open = all.iter().filter(|order| !over(order)).take(OPEN_LIMIT);
        let done = all.iter().filter(|order| order.stage == Stage::Merged).take(DONE_LIMIT);
        let known: Vec<_> = open
            .map(|order| Known::read(order, true))
            .chain(done.map(|order| Known::read(order, false)))
            .collect();
        let pipelines = factory.config().and_then(|config| config.as_ref().ok());
        let pipelines = pipelines.map(|config| config.pipelines.clone()).unwrap_or_default();

        let new = json!({
            "标题": spec.title(), "要做什么": spec.want(),
            "不做什么": spec.skip(), "怎么算做好": spec.done(),
        });
        let vague = "新单太笼统，看不出到底要改什么东西、想要什么结果".to_owned();
        let mut own = BTreeMap::from([(VAGUE.to_owned(), Question::Likely { instructions: vague })]);
        if pipelines.len() > 1 && pipelines.iter().all(|pipeline| !pipeline.when.is_empty()) {
            let criteria = pipelines.iter().map(|one| (one.id.to_string(), one.when.clone())).collect();
            let instructions = "新单符合哪一种情况".to_owned();
            own.insert(PIPELINE.to_owned(), Question::Choice { instructions, criteria });
        }
        let compared = known.chunks(AT_ONCE).map(|some| {
            let about: BTreeMap<_, _> = some.iter().map(|one| (one.id.0.to_string(), &one.about)).collect();
            let state = json!({ "新单": new, "已有的单": about });
            Paper { state, questions: some.iter().map(Known::ask).collect() }
        });
        let alone = Paper { state: json!({ "新单": new }), questions: own };
        let papers = [alone].into_iter().chain(compared).collect();
        Self { papers, known, chosen, pipelines }
    }

    pub async fn ask(self, judge: &Judge) -> Advice {
        let asking = self.papers.iter().map(|paper| judge.ask(&paper.state, &paper.questions));
        let (mut answers, mut problem) = (Verdicts::new(), None);
        for reply in join_all(asking).await {
            match reply {
                Ok(some) => answers.extend(some),
                Err(reason) => {
                    warn!("接单时没查成。{reason}");
                    problem = Some(reason.to_string());
                }
            }
        }
        Advice { concerns: self.concerns(&answers), problem }
    }

    fn concerns(&self, answers: &Verdicts) -> Vec<Concern> {
        let mut concerns: Vec<_> = self.known.iter().filter_map(|one| one.concern(answers)).collect();
        concerns.sort_by(|one, other| {
            let ((kind, sure), (other_kind, other_sure)) = (weight(one), weight(other));
            kind.cmp(&other_kind).then(other_sure.total_cmp(&sure))
        });
        concerns.truncate(SHOWN);
        if matches!(answers.get(VAGUE), Some(Answer::Likely { noul }) if *noul >= SURELY_VAGUE) {
            concerns.push(Concern::Unclear);
        }
        if let Some(Answer::Choice { choice, probabilities }) = answers.get(PIPELINE)
            && choice != self.chosen.as_str()
            && probabilities.get(choice).is_some_and(|sure| *sure >= SURELY_ELSEWHERE)
            && let Some(other) = self.pipelines.iter().find(|one| one.id.as_str() == choice)
        {
            concerns.push(Concern::Pipeline { id: other.id.clone(), name: other.name.clone() });
        }
        concerns
    }
}
