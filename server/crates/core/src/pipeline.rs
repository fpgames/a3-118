use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{FileKind, PipelineId, SKILL_LIMIT, StepId};

const MAX_BACK: u32 = 3;
const MOST_BACK: u32 = 20;
const MOST_STEPS: usize = 20;
const MOST_PIPELINES: usize = 50;
const NAME_LIMIT: usize = 60;
const ONLY: &str = "work";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepKind {
    Human,
    Session { skill: Option<Skill>, team: bool, output: BTreeSet<FileKind> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: StepId,
    pub name: String,
    pub back: Option<StepId>,
    pub kind: StepKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pipeline {
    pub id: PipelineId,
    pub name: String,
    pub when: String,
    pub max_back: u32,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub pipelines: Vec<Pipeline>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{place}{problem}")]
pub struct ConfigError {
    place: String,
    problem: String,
}

struct Place(String);

impl Place {
    fn wrong<T>(&self, problem: impl Into<String>) -> Result<T, ConfigError> {
        Err(ConfigError { place: self.0.clone(), problem: problem.into() })
    }

    fn object<'a>(&self, value: &'a Value, known: &[&str]) -> Result<&'a Map<String, Value>, ConfigError> {
        let Some(fields) = value.as_object() else { return self.wrong("要写成 { } 包起来的一组") };
        match fields.keys().find(|name| !known.contains(&name.as_str())) {
            Some(strange) => self.wrong(format!("不认识 {strange}，只能写 {}", known.join("、"))),
            None => Ok(fields),
        }
    }

    fn text(&self, fields: &Map<String, Value>, name: &str) -> Result<Option<String>, ConfigError> {
        match fields.get(name) {
            None => Ok(None),
            Some(Value::String(text)) if !text.trim().is_empty() && text.len() <= NAME_LIMIT * 10 => {
                Ok(Some(text.trim().to_owned()))
            }
            Some(_) => self.wrong(format!("{name} 要写成一段不空的文字")),
        }
    }

    fn flag(&self, fields: &Map<String, Value>, name: &str) -> Result<bool, ConfigError> {
        match fields.get(name) {
            None => Ok(false),
            Some(Value::Bool(flag)) => Ok(*flag),
            Some(_) => self.wrong(format!("{name} 只能写 true 或 false")),
        }
    }
}

impl Pipeline {
    pub fn plain() -> Self {
        let id = StepId::parse(ONLY).expect("写在代码里的编号合规");
        let kind = StepKind::Session { skill: None, team: false, output: BTreeSet::new() };
        Self {
            id: PipelineId::parse(ONLY).expect("写在代码里的编号合规"),
            name: "一个会话做完".to_owned(),
            when: String::new(),
            max_back: MAX_BACK,
            steps: vec![Step { id, name: "做".to_owned(), back: None, kind }],
        }
    }

    pub fn step(&self, id: &StepId) -> Option<&Step> {
        self.steps.iter().find(|step| step.id == *id)
    }

    pub fn first(&self) -> &Step {
        self.steps.first().expect("流水线至少有一个节点")
    }

    pub fn after(&self, id: &StepId) -> Option<&Step> {
        self.steps.iter().skip_while(|step| step.id != *id).nth(1)
    }

    pub fn reaches_back(&self, from: &StepId, to: &StepId) -> bool {
        let place = |id: &StepId| self.steps.iter().position(|step| step.id == *id);
        place(to).zip(place(from)).is_some_and(|(to, from)| to <= from)
    }
}

impl Config {
    pub fn plain() -> Self {
        Self { pipelines: vec![Pipeline::plain()] }
    }

    pub fn find(&self, id: &PipelineId) -> Option<&Pipeline> {
        self.pipelines.iter().find(|pipeline| pipeline.id == *id)
    }

    pub fn skills(text: &str) -> Result<BTreeSet<String>, ConfigError> {
        let names = BTreeMap::new();
        let config = Self::read(text, &names, false)?;
        let steps = config.pipelines.into_iter().flat_map(|pipeline| pipeline.steps);
        Ok(steps
            .filter_map(|step| match step.kind {
                StepKind::Session { skill: Some(skill), .. } => Some(skill.name),
                StepKind::Session { skill: None, .. } | StepKind::Human => None,
            })
            .collect())
    }

    pub fn parse(text: &str, skills: &BTreeMap<String, String>) -> Result<Self, ConfigError> {
        Self::read(text, skills, true)
    }

    fn read(text: &str, skills: &BTreeMap<String, String>, complete: bool) -> Result<Self, ConfigError> {
        let top = Place(String::new());
        let value: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(error) => {
                return top.wrong(format!("第 {} 行第 {} 列不是正确的 JSON", error.line(), error.column()));
            }
        };
        let fields = top.object(&value, &["$schema", "pipelines"])?;
        let Some(Value::Object(listed)) = fields.get("pipelines") else {
            return top.wrong("要有 pipelines，里面写每条流水线");
        };
        if listed.is_empty() || listed.len() > MOST_PIPELINES {
            return top.wrong(format!("pipelines 里要有 1 到 {MOST_PIPELINES} 条流水线"));
        }
        let pipelines = listed.iter().map(|(id, value)| pipeline(id, value, skills, complete));
        Ok(Self { pipelines: pipelines.collect::<Result<_, _>>()? })
    }
}

fn pipeline(
    id: &str,
    value: &Value,
    skills: &BTreeMap<String, String>,
    complete: bool,
) -> Result<Pipeline, ConfigError> {
    let place = Place(format!("流水线 {id}："));
    let fields = place.object(value, &["name", "when", "maxBack", "steps"])?;
    let Ok(parsed) = PipelineId::parse(id) else {
        return place.wrong("编号只能用小写字母、数字和连字符，最多 32 个字");
    };
    let max_back = match fields.get("maxBack") {
        None => MAX_BACK,
        Some(value) => match value.as_u64().and_then(|count| u32::try_from(count).ok()) {
            Some(count) if count <= MOST_BACK => count,
            _ => return place.wrong(format!("maxBack 要写 0 到 {MOST_BACK} 的整数")),
        },
    };
    let listed = fields.get("steps").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    if listed.is_empty() || listed.len() > MOST_STEPS {
        return place.wrong(format!("steps 里要有 1 到 {MOST_STEPS} 个节点"));
    }
    let mut steps: Vec<Step> = Vec::new();
    for (number, value) in (1..).zip(listed) {
        let place = Place(format!("流水线 {id} 的第 {number} 个节点："));
        let step = step(&place, value, &steps, skills, complete)?;
        steps.push(step);
    }
    if steps.first().is_some_and(|step| step.kind == StepKind::Human) {
        return place.wrong("第一个节点不能是 human，还没有东西可看");
    }
    Ok(Pipeline {
        id: parsed,
        name: place.text(fields, "name")?.unwrap_or_else(|| id.to_owned()),
        when: place.text(fields, "when")?.unwrap_or_default(),
        max_back,
        steps,
    })
}

fn step(
    place: &Place,
    value: &Value,
    earlier: &[Step],
    skills: &BTreeMap<String, String>,
    complete: bool,
) -> Result<Step, ConfigError> {
    let fields = place.object(value, &["id", "name", "skill", "team", "output", "back", "human"])?;
    let Some(text) = place.text(fields, "id")? else { return place.wrong("要写 id") };
    let Ok(id) = StepId::parse(&text) else {
        return place.wrong(format!("id 写的是 {text}，只能用小写字母、数字和连字符，最多 32 个字"));
    };
    if earlier.iter().any(|step| step.id == id) {
        return place.wrong(format!("id 写的是 {id}，前面已经有一个了"));
    }
    let back = match place.text(fields, "back")? {
        None => None,
        Some(text) => match earlier.iter().find(|step| step.id.as_str() == text) {
            Some(step) if step.kind != StepKind::Human => Some(step.id.clone()),
            Some(_) => return place.wrong(format!("back 写的是 {text}，不能退回给人看的节点")),
            None => return place.wrong(format!("back 写的是 {text}，前面没有这个节点")),
        },
    };
    let name = place.text(fields, "name")?.unwrap_or_else(|| text.clone());
    if place.flag(fields, "human")? {
        if let Some(extra) = ["skill", "team", "output"].iter().find(|name| fields.contains_key(**name)) {
            return place.wrong(format!("写了 human 就不能再写 {extra}"));
        }
        return Ok(Step { id, name, back, kind: StepKind::Human });
    }
    let skill = match place.text(fields, "skill")? {
        None => None,
        Some(name) if StepId::parse(&name).is_err() => {
            return place.wrong(format!("skill 写的是 {name}，只能写一个 Skill 的名字"));
        }
        Some(name) => match skills.get(&name) {
            Some(text) if text.len() > SKILL_LIMIT => {
                return place.wrong(format!("Skill {name} 太长，最多 {SKILL_LIMIT} 字节"));
            }
            Some(text) => Some(Skill { name, text: text.clone() }),
            None if complete => {
                return place.wrong(format!("找不到 Skill {name}，要有 .agents/skills/{name}/SKILL.md"));
            }
            None => Some(Skill { name, text: String::new() }),
        },
    };
    let output = outputs(place, fields.get("output"))?;
    Ok(Step { id, name, back, kind: StepKind::Session { skill, team: place.flag(fields, "team")?, output } })
}

fn outputs(place: &Place, value: Option<&Value>) -> Result<BTreeSet<FileKind>, ConfigError> {
    const ALLOWED: &str = "output 只能写 image、video、model、document，放在 [ ] 里";
    match value {
        None => Ok(BTreeSet::new()),
        Some(Value::Array(kinds)) => {
            let kinds = kinds.iter().map(|kind| match kind.as_str() {
                Some("image") => Ok(FileKind::Image),
                Some("video") => Ok(FileKind::Video),
                Some("model") => Ok(FileKind::Model),
                Some("document") => Ok(FileKind::Document),
                _ => place.wrong(ALLOWED),
            });
            kinds.collect()
        }
        Some(_) => place.wrong(ALLOWED),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Config, StepKind};

    fn skills() -> BTreeMap<String, String> {
        BTreeMap::from([("do".to_owned(), "照着做".to_owned()), ("review".to_owned(), "检查".to_owned())])
    }

    fn with(steps: &str) -> String {
        format!(r#"{{"pipelines":{{"dev":{{"steps":[{steps}]}}}}}}"#)
    }

    #[test]
    fn a_pipeline_is_read_with_its_skills() {
        let text = r#"{"pipelines":{"dev":{"name":"开发","maxBack":1,"steps":[
            {"id":"do","name":"做","skill":"do","output":["image","document"]},
            {"id":"look","human":true,"back":"do"},
            {"id":"check","skill":"review","team":true,"back":"do"}]}}}"#;
        assert_eq!(Config::skills(text).unwrap().into_iter().collect::<Vec<_>>(), ["do", "review"]);
        let config = Config::parse(text, &skills()).unwrap();
        let dev = config.pipelines.first().unwrap();
        assert_eq!((dev.name.as_str(), dev.max_back, dev.steps.len()), ("开发", 1, 3));
        let StepKind::Session { skill: Some(skill), team, output } = &dev.first().kind else { panic!() };
        assert_eq!((skill.text.as_str(), *team, output.len()), ("照着做", false, 2));
        assert_eq!(dev.after(&dev.first().id).unwrap().kind, StepKind::Human);
        assert_eq!(dev.after(&dev.steps[2].id), None);
        assert!(dev.reaches_back(&dev.steps[2].id, &dev.steps[0].id));
        assert!(!dev.reaches_back(&dev.steps[0].id, &dev.steps[2].id));
    }

    #[test]
    fn the_example_in_the_repository_is_correct() {
        let text = include_str!("../../../../pipelines/example/.a3-118/config.json");
        let names = Config::skills(text).unwrap();
        let skills = names.into_iter().map(|name| (name, "怎么做".to_owned())).collect();
        assert_eq!(Config::parse(text, &skills).unwrap().pipelines.len(), 5);
    }

    #[test]
    fn every_mistake_is_pointed_at() {
        let cases = [
            ("{", "第 1 行第 1 列不是正确的 JSON"),
            ("[]", "要写成 { } 包起来的一组"),
            (r#"{"pipeline":{}}"#, "不认识 pipeline"),
            (r#"{"pipelines":{}}"#, "1 到 50 条"),
            (r#"{"pipelines":{"Dev":{"steps":[]}}}"#, "流水线 Dev：编号只能用"),
            (r#"{"pipelines":{"dev":{"steps":[]}}}"#, "流水线 dev：steps 里要有"),
            (r#"{"pipelines":{"dev":{"maxBack":-1,"steps":[{"id":"a"}]}}}"#, "maxBack 要写 0 到 20"),
            (&with(r"{}"), "第 1 个节点：要写 id"),
            (&with(r#"{"id":"A"}"#), "id 写的是 A"),
            (&with(r#"{"id":"a"},{"id":"a"}"#), "第 2 个节点：id 写的是 a，前面已经有一个了"),
            (&with(r#"{"id":"a"},{"id":"b","back":"cod"}"#), "back 写的是 cod，前面没有这个节点"),
            (&with(r#"{"id":"a","back":"a"}"#), "back 写的是 a，前面没有这个节点"),
            (&with(r#"{"id":"a"},{"id":"b","human":true},{"id":"c","back":"b"}"#), "不能退回给人看的节点"),
            (&with(r#"{"id":"a","human":true}"#), "第一个节点不能是 human"),
            (&with(r#"{"id":"a"},{"id":"b","human":true,"skill":"do"}"#), "写了 human 就不能再写 skill"),
            (&with(r#"{"id":"a","skill":["do"]}"#), "skill 要写成一段不空的文字"),
            (&with(r#"{"id":"a","skill":"paint"}"#), "找不到 Skill paint"),
            (&with(r#"{"id":"a","team":"yes"}"#), "team 只能写 true 或 false"),
            (&with(r#"{"id":"a","output":["png"]}"#), "output 只能写"),
            (&with(r#"{"id":"a","skills":["do"]}"#), "不认识 skills"),
        ];
        for (text, problem) in cases {
            let error = Config::parse(text, &skills()).unwrap_err().to_string();
            assert!(error.contains(problem), "{text} → {error}");
        }
    }
}
