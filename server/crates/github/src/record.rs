use a3_core::{
    Draft, File, FileKind, FileName, Md5, NameError, Offer, OrderId, OrderKey, RunId, Spec, SpecError, Step,
    StepId, Verdict,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Record {
    Order(OrderRecord),
    Pull { order: u64 },
    Step(StepRecord),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OrderRecord {
    key: String,
    title: String,
    want: String,
    skip: String,
    done: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    expects: Vec<Kind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StepRecord {
    pub order: u64,
    step: String,
    run: String,
    verdict: Outcome,
    at_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<FileRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Passed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Image,
    Video,
    Model,
    Document,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileRecord {
    number: u32,
    name: String,
    bytes: u64,
    md5: String,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum RecordError {
    #[error(transparent)]
    Name(#[from] NameError),
    #[error(transparent)]
    Spec(#[from] SpecError),
}

impl OrderRecord {
    pub fn new(key: &OrderKey, spec: &Spec) -> Self {
        Self {
            key: key.to_string(),
            title: spec.title().to_owned(),
            want: spec.want().to_owned(),
            skip: spec.skip().to_owned(),
            done: spec.done().to_owned(),
            expects: spec.expects().iter().copied().map(Kind::from).collect(),
        }
    }

    pub fn read(self) -> Result<(OrderKey, Spec), RecordError> {
        let Self { key, title, want, skip, done, expects } = self;
        let expects = expects.into_iter().map(FileKind::from).collect();
        Ok((OrderKey::parse(&key)?, Spec::parse(Draft { title, want, skip, done, expects })?))
    }
}

impl StepRecord {
    pub fn new(OrderId(order): OrderId, step: &Step) -> Self {
        let files = step.files.iter().map(|file| FileRecord {
            number: file.number,
            name: file.offer.name.to_string(),
            bytes: file.offer.bytes,
            md5: file.offer.md5.to_string(),
        });
        Self {
            order,
            step: step.id.to_string(),
            run: step.run.to_string(),
            verdict: match step.verdict {
                Verdict::Passed => Outcome::Passed,
                Verdict::Failed => Outcome::Failed,
            },
            at_ms: step.at_ms,
            files: files.collect(),
        }
    }

    pub fn read(self) -> Result<Step, RecordError> {
        let files = self.files.into_iter().map(|FileRecord { number, name, bytes, md5 }| {
            let offer = Offer { name: FileName::parse(&name)?, bytes, md5: Md5::parse(&md5)? };
            Ok(File { number, offer, stored: true })
        });
        Ok(Step {
            id: StepId::parse(&self.step)?,
            run: RunId::parse(&self.run)?,
            verdict: match self.verdict {
                Outcome::Passed => Verdict::Passed,
                Outcome::Failed => Verdict::Failed,
            },
            files: files.collect::<Result<_, NameError>>()?,
            at_ms: self.at_ms,
        })
    }
}

impl From<FileKind> for Kind {
    fn from(kind: FileKind) -> Self {
        match kind {
            FileKind::Image => Self::Image,
            FileKind::Video => Self::Video,
            FileKind::Model => Self::Model,
            FileKind::Document => Self::Document,
            FileKind::Other => Self::Other,
        }
    }
}

impl From<Kind> for FileKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Image => Self::Image,
            Kind::Video => Self::Video,
            Kind::Model => Self::Model,
            Kind::Document => Self::Document,
            Kind::Other => Self::Other,
        }
    }
}
