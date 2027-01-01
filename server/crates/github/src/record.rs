use a3_core::{
    Answer, Attempt, Check, Checked, Choice, Code, Draft, File, Glimpse, Jot, NameError, OrderId, OrderKey,
    Person, PipelineId, Placing, Question, Remark, RunId, Spec, SpecError, StepId, Verdict,
};
use serde::{Deserialize, Serialize};

const UNKNOWN: &str = "unknown";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Record {
    Order(OrderRecord),
    Pull { order: u64 },
    Step(AttemptRecord),
    Answer(AnswerRecord),
    Remark(RemarkRecord),
    Look(LookRecord),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LookRecord {
    pub order: u64,
    pub number: u32,
    pub go: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    pub pipeline: PipelineId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RemarkRecord {
    pub order: u64,
    number: u32,
    by: String,
    text: String,
    at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AnswerRecord {
    pub order: u64,
    number: u32,
    step: String,
    run: String,
    question: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    choices: Vec<Choice>,
    by: String,
    text: String,
    at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OrderRecord {
    key: String,
    title: String,
    want: String,
    skip: String,
    done: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pipeline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OrderRead {
    pub key: OrderKey,
    pub spec: Spec,
    pub by: Person,
    pub pipeline: Option<PipelineId>,
    pub commit: Option<String>,
    pub look: Option<Glimpse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AttemptRecord {
    pub order: u64,
    step: String,
    #[serde(default = "first")]
    number: u32,
    run: String,
    verdict: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    back: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    checks: Vec<CheckRecord>,
    at_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<FileRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    used: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code: Option<Code>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Passed,
    Rejected,
    #[serde(alias = "failed")]
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CheckRecord {
    what: String,
    verdict: Checked,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileRecord {
    number: u32,
    #[serde(flatten)]
    offer: a3_core::Offer,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum RecordError {
    #[error(transparent)]
    Name(#[from] NameError),
    #[error(transparent)]
    Spec(#[from] SpecError),
}

fn first() -> u32 {
    1
}

impl OrderRecord {
    pub fn new(placing: &Placing) -> Self {
        let Placing { key, spec, by, pipeline, commit, look, .. } = placing;
        Self {
            key: key.to_string(),
            title: spec.title().to_owned(),
            want: spec.want().to_owned(),
            skip: spec.skip().to_owned(),
            done: spec.done().to_owned(),
            by: Some(by.to_string()),
            pipeline: Some(pipeline.id.to_string()),
            commit: commit.clone(),
            look: look.as_ref().map(|look| look.picks),
        }
    }

    pub fn read(self) -> Result<OrderRead, RecordError> {
        let Self { key, title, want, skip, done, by, pipeline, commit, look } = self;
        Ok(OrderRead {
            key: OrderKey::parse(&key)?,
            spec: Spec::parse(Draft { title, want, skip, done })?,
            by: Person::parse(by.as_deref().unwrap_or(UNKNOWN))?,
            pipeline: pipeline.as_deref().map(PipelineId::parse).transpose()?,
            commit,
            look: look.map(|picks| Glimpse { picks, ..Glimpse::default() }),
        })
    }
}

impl LookRecord {
    pub fn new(OrderId(order): OrderId, jot: &Jot) -> Self {
        let Jot { number, go, after, pipeline, commit, .. } = jot.clone();
        Self { order, number, go, after: after.map(|OrderId(after)| after), pipeline, commit }
    }
}

impl RemarkRecord {
    pub fn new(OrderId(order): OrderId, remark: &Remark) -> Self {
        let (by, text) = (remark.by.to_string(), remark.text.clone());
        Self { order, number: remark.number, by, text, at_ms: remark.at_ms }
    }

    pub fn read(self) -> Result<Remark, RecordError> {
        let Self { order: _, number, by, text, at_ms } = self;
        Ok(Remark { number, by: Person::parse(&by)?, text, at_ms, seen: true, urgent: None, noted: true })
    }
}

impl AnswerRecord {
    pub fn new(OrderId(order): OrderId, answer: &Answer) -> Self {
        Self {
            order,
            number: answer.number,
            step: answer.step.to_string(),
            run: answer.run.to_string(),
            question: answer.question.text.clone(),
            choices: answer.question.choices.clone(),
            by: answer.by.to_string(),
            text: answer.text.clone(),
            at_ms: answer.at_ms,
        }
    }

    pub fn read(self) -> Result<Answer, RecordError> {
        Ok(Answer {
            number: self.number,
            step: StepId::parse(&self.step)?,
            run: RunId::parse(&self.run)?,
            question: Question { text: self.question, choices: self.choices },
            by: Person::parse(&self.by)?,
            text: self.text,
            at_ms: self.at_ms,
            heard: true,
            noted: true,
        })
    }
}

impl AttemptRecord {
    pub fn new(OrderId(order): OrderId, attempt: &Attempt) -> Self {
        let checks = attempt.checks.iter().map(|Check { what, verdict, note }| CheckRecord {
            what: what.clone(),
            verdict: *verdict,
            note: note.clone(),
        });
        let files = attempt.files.iter();
        Self {
            order,
            step: attempt.step.to_string(),
            number: attempt.number,
            run: attempt.run.to_string(),
            verdict: match attempt.verdict {
                Verdict::Passed => Outcome::Passed,
                Verdict::Rejected => Outcome::Rejected,
                Verdict::Blocked => Outcome::Blocked,
            },
            back: attempt.back.as_ref().map(ToString::to_string),
            by: attempt.by.as_ref().map(ToString::to_string),
            note: attempt.note.clone(),
            checks: checks.collect(),
            at_ms: attempt.at_ms,
            files: files.map(|file| FileRecord { number: file.number, offer: file.offer.clone() }).collect(),
            used: attempt.used.clone(),
            code: attempt.code.clone(),
        }
    }

    pub fn read(self) -> Result<Attempt, RecordError> {
        let checks = self.checks.into_iter();
        let files = self.files.into_iter();
        Ok(Attempt {
            step: StepId::parse(&self.step)?,
            number: self.number,
            run: RunId::parse(&self.run)?,
            verdict: match self.verdict {
                Outcome::Passed => Verdict::Passed,
                Outcome::Rejected => Verdict::Rejected,
                Outcome::Blocked => Verdict::Blocked,
            },
            back: self.back.as_deref().map(StepId::parse).transpose()?,
            by: self.by.as_deref().map(Person::parse).transpose()?,
            note: self.note,
            checks: checks.map(|CheckRecord { what, verdict, note }| Check { what, verdict, note }).collect(),
            files: files.map(|FileRecord { number, offer }| File { number, offer, stored: true }).collect(),
            at_ms: self.at_ms,
            used: self.used,
            code: self.code,
        })
    }
}
