use std::{collections::BTreeSet, fmt};

use crate::{DESCRIPTION_LIMIT, File, FileKind, OrderKey, RunId, SPEC_LIMIT, StepId};

const TITLE_LIMIT: usize = 200;
const OPEN: &str = "<pull>";
const CLOSE: &str = "</pull>";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OrderId(pub u64);

impl fmt::Display for OrderId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "#{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    #[error("订单没写全，缺：{}", .0.join("、"))]
    Missing(Vec<&'static str>),
    #[error("标题要写在一行里，最多 {TITLE_LIMIT} 字节")]
    Title,
    #[error("订单太长，最多 {SPEC_LIMIT} 字节")]
    TooLong,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub title: String,
    pub want: String,
    pub skip: String,
    pub done: String,
    pub expects: BTreeSet<FileKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec(Draft);

impl Spec {
    pub fn parse(draft: Draft) -> Result<Self, SpecError> {
        let Draft { title, want, skip, done, expects } = draft;
        let trimmed = |text: String| text.trim().to_owned();
        let draft = Draft {
            title: trimmed(title),
            want: trimmed(want),
            skip: trimmed(skip),
            done: trimmed(done),
            expects,
        };
        let parts = [
            ("标题", &draft.title),
            ("要做什么", &draft.want),
            ("不做什么", &draft.skip),
            ("怎么算做好", &draft.done),
        ];
        let missing: Vec<_> =
            parts.iter().filter(|(_, text)| text.is_empty()).map(|(name, _)| *name).collect();
        if !missing.is_empty() {
            return Err(SpecError::Missing(missing));
        }
        if draft.title.len() > TITLE_LIMIT || draft.title.contains(char::is_control) {
            return Err(SpecError::Title);
        }
        if parts.iter().map(|(_, text)| text.len()).sum::<usize>() > SPEC_LIMIT {
            return Err(SpecError::TooLong);
        }
        Ok(Self(draft))
    }

    pub fn title(&self) -> &str {
        &self.0.title
    }

    pub fn want(&self) -> &str {
        &self.0.want
    }

    pub fn skip(&self) -> &str {
        &self.0.skip
    }

    pub fn done(&self) -> &str {
        &self.0.done
    }

    pub fn expects(&self) -> &BTreeSet<FileKind> {
        &self.0.expects
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub id: StepId,
    pub run: RunId,
    pub verdict: Verdict,
    pub files: Vec<File>,
    pub at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullState {
    Draft,
    Ready,
    Merged,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    pub state: PullState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub id: OrderId,
    pub key: OrderKey,
    pub spec: Spec,
    pub closed: bool,
    pub pull: Option<Pull>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    Opening,
    Queued { template: String },
    Working { run: RunId },
    Recording { run: RunId },
    Finishing,
    Ready,
    Merged,
    Cancelled,
    Stopped { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub id: OrderId,
    pub key: OrderKey,
    pub spec: Spec,
    pub pull: Option<u64>,
    pub steps: Vec<Step>,
    pub stage: Stage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    Issue { key: OrderKey, spec: Spec },
    Pull { order: OrderId, title: String },
    Step { order: OrderId, pull: u64, step: Step, description: Option<String> },
    Ready { order: OrderId, pull: u64 },
}

pub fn description(answer: &str) -> Option<&str> {
    let (_, rest) = answer.rsplit_once(OPEN)?;
    let (text, _) = rest.split_once(CLOSE)?;
    let text = text.trim();
    (1..=DESCRIPTION_LIMIT).contains(&text.len()).then_some(text)
}

pub(crate) fn brief(id: OrderId, spec: &Spec, template: &str) -> String {
    format!(
        "你在替工厂做一张订单，下面是下单人的原话。照着做，不做没写的。\n\n\
         # {}\n\n## 要做什么\n\n{}\n\n## 不做什么\n\n{}\n\n## 怎么算做好\n\n{}\n\n---\n\n\
         做完以后，最后一条回复里写一份 PR 说明，放在 {OPEN} 和 {CLOSE} 之间，照这份模板写：\n\n\
         {OPEN}\n{}\n{CLOSE}\n\n\
         - 关联的 Issue 是 {id}。\n\
         - 只写真的做过的。没测的写没测，用不上的写无，模板里的提示不要留着。\n\
         - 它会放到 GitHub 上，不能写本机路径、机器名和密钥。",
        spec.title(),
        spec.want(),
        spec.skip(),
        spec.done(),
        template.trim(),
    )
}

#[cfg(test)]
mod tests {
    use super::{Draft, OrderId, Spec, SpecError, brief, description};
    use crate::{DESCRIPTION_LIMIT, SPEC_LIMIT};

    fn draft() -> Draft {
        let text = |text: &str| text.to_owned();
        Draft {
            title: text(" 做一盏灯 "),
            want: text("一盏台灯"),
            skip: text("不做开关"),
            done: text("看得出是灯"),
            ..Draft::default()
        }
    }

    #[test]
    fn an_order_needs_every_part() {
        let spec = Spec::parse(draft()).unwrap();
        assert_eq!(spec.title(), "做一盏灯");
        let empty = Draft { skip: "  ".to_owned(), done: String::new(), ..draft() };
        assert_eq!(Spec::parse(empty), Err(SpecError::Missing(vec!["不做什么", "怎么算做好"])));
        let two_lines = Draft { title: "一\n二".to_owned(), ..draft() };
        assert_eq!(Spec::parse(two_lines), Err(SpecError::Title));
        let long = Draft { want: "x".repeat(SPEC_LIMIT), ..draft() };
        assert_eq!(Spec::parse(long), Err(SpecError::TooLong));
    }

    #[test]
    fn the_description_is_taken_from_the_last_pair_of_marks() {
        assert_eq!(description("好了\n<pull>\n## 做了什么\n一盏灯\n</pull>\n"), Some("## 做了什么\n一盏灯"));
        assert_eq!(description("照 <pull>模板</pull> 写：<pull>正文</pull>"), Some("正文"));
        for bad in ["", "没写", "<pull>没关上", "<pull> \n </pull>", "</pull>反了<pull>"] {
            assert_eq!(description(bad), None, "{bad}");
        }
        assert_eq!(description(&format!("<pull>{}</pull>", "x".repeat(DESCRIPTION_LIMIT + 1))), None);
    }

    #[test]
    fn the_brief_quotes_the_order_and_the_template() {
        let text = brief(OrderId(12), &Spec::parse(draft()).unwrap(), "## 能做什么\n");
        for part in ["做一盏灯", "一盏台灯", "不做开关", "看得出是灯", "## 能做什么", "#12"]
        {
            assert!(text.contains(part), "{part}");
        }
    }
}
