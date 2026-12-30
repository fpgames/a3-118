use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use a3_core::{
    Config as Pipelines, ConfigError, Edit, Event, Person, Pipeline, PipelineId, Proposal, Skill, StepId,
};
use futures_util::future::try_join_all;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::{
    GitHubError, page, template,
    workspace::{CONFIG, Commit, Home, Target, Workspace},
};

const BRANCH: &str = "a3-118-config";
const OWN_SKILLS: &str = ".a3-118/skills";
const SHARED_SKILLS: &str = ".agents/skills";
const WAYS: [&str; 3] = ["squash", "merge", "rebase"];
const MERGE_TRIES: u32 = 4;
const MERGE_PAUSE: Duration = Duration::from_millis(700);

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("上一份改动还没生效。先让它生效，或者不要它，再改下一份")]
    Waiting,
    #[error("你打开以后，别人改过流水线。刷新一下再改")]
    Stale,
    #[error("没有改动")]
    Same,
    #[error("这份改动已经不在了，刷新一下")]
    Gone,
    #[error("Skill 的名字 {0} 不对，只能用小写字母、数字和连字符，最多 32 个字")]
    SkillName(String),
    #[error("Skill {0} 是空的，写上怎么做")]
    EmptySkill(String),
}

#[derive(Deserialize)]
struct Entry {
    number: u64,
    title: String,
    created_at: String,
}

struct Rewritten {
    name: String,
    path: String,
    text: String,
}

#[derive(Deserialize)]
struct Folder {
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

pub(crate) struct Found {
    path: String,
    text: String,
}

impl Found {
    pub(crate) fn words(&self) -> &str {
        template::without_front_matter(&self.text)
    }
}

impl Workspace {
    pub async fn proposal(&mut self) -> Result<Option<Proposal>, GitHubError> {
        let home = self.home().await?;
        let path = format!("{}/pulls?head={}:{BRANCH}&state=open", home.path, home.owner);
        let open: Vec<Entry> = self.api.get(&path).await?.unwrap_or_default();
        Ok(open.into_iter().next().map(|entry| self.proposed(entry)))
    }

    fn proposed(&self, Entry { number, title, created_at }: Entry) -> Proposal {
        let url = format!("{}/pull/{number}", self.url());
        Proposal { number, url, title, at_ms: page::read_moment(&created_at).unwrap_or_default() }
    }

    pub async fn skills(&mut self) -> Result<Vec<String>, GitHubError> {
        let home = self.home().await?;
        let mut names = BTreeSet::new();
        for place in [OWN_SKILLS, SHARED_SKILLS] {
            let path = format!("{}/contents/{place}?ref={}", home.path, home.branch);
            let folders: Vec<Folder> = self.api.get(&path).await?.unwrap_or_default();
            let usable = |folder: &Folder| folder.kind == "dir" && StepId::parse(&folder.name).is_ok();
            names.extend(folders.into_iter().filter(usable).map(|folder| folder.name));
        }
        Ok(names.into_iter().collect())
    }

    pub async fn skill(&mut self, name: &StepId) -> Result<Option<String>, GitHubError> {
        let home = self.home().await?;
        let found = self.skill_at(&home, name.as_str(), &home.branch).await?;
        Ok(found.map(|found| found.words().to_owned()))
    }

    pub(crate) async fn skill_at(
        &self,
        home: &Home,
        name: &str,
        at: &str,
    ) -> Result<Option<Found>, GitHubError> {
        for place in [OWN_SKILLS, SHARED_SKILLS] {
            let path = skill_path(place, name);
            if let Some(text) = self.api.text(&format!("{}/contents/{path}?ref={at}", home.path)).await? {
                return Ok(Some(Found { path, text }));
            }
        }
        Ok(None)
    }

    pub async fn propose(
        &mut self,
        edit: &Edit,
        seen: Option<&str>,
        by: &Person,
    ) -> Result<Proposal, EditError> {
        let home = self.home().await?;
        if self.proposal().await?.is_some() {
            return Err(EditError::Waiting);
        }
        let empty = GitHubError::Refused { status: 404, message: "主线上还没有提交".into() };
        let tip = self.tip(&home, &home.branch).await?.ok_or(empty)?;
        if let Some(seen) = seen.filter(|seen| *seen != tip)
            && self.config_at(seen).await? != self.config_at(&tip).await?
        {
            return Err(EditError::Stale);
        }
        let current = self.api.text(&format!("{}/contents/{CONFIG}?ref={tip}", home.path)).await?;
        let (config, files, title) = match edit {
            Edit::Remove { pipeline } => {
                let config = Pipelines::without(current.as_deref(), pipeline)?;
                (config, Vec::new(), format!("删掉流水线：{}", self.name_of(&tip, pipeline).await?))
            }
            Edit::Save { pipeline, skills } => {
                let config = Pipelines::with(current.as_deref(), pipeline)?;
                let files = self.rewritten(&home, &tip, pipeline, skills).await?;
                (config, files, format!("改流水线：{}", pipeline.name))
            }
        };
        self.validate(&home, &tip, &config, edit).await?;
        if current.as_deref() == Some(&config) && files.is_empty() {
            return Err(EditError::Same);
        }
        let names: Vec<_> = files.iter().map(|file| file.name.as_str()).collect();
        let title = self.screen.pass(title).map_err(GitHubError::from)?;
        let body = self.screen.pass(page::proposal(edit, &names, by)).map_err(GitHubError::from)?;
        let mut tree = vec![blob(CONFIG, self.screen.pass(config).map_err(GitHubError::from)?.as_str())];
        for Rewritten { path, text, .. } in files {
            let text = self.screen.pass(text).map_err(GitHubError::from)?;
            tree.push(blob(&path, text.as_str()));
        }
        self.push(&home, &tip, title.as_str(), &tree).await?;
        let body = json!({
            "title": title.as_str(),
            "body": body.as_str(),
            "head": BRANCH,
            "base": home.branch,
        });
        let made = self.api.send(Method::POST, &format!("{}/pulls", home.path), &body).await?;
        Ok(self.proposed(made))
    }

    async fn name_of(&mut self, tip: &str, id: &PipelineId) -> Result<String, GitHubError> {
        let config = self.config_at(tip).await?.ok();
        let found = config.as_ref().and_then(|config| config.find(id)).map(|known| known.name.clone());
        Ok(found.unwrap_or_else(|| id.to_string()))
    }

    async fn rewritten(
        &self,
        home: &Home,
        tip: &str,
        pipeline: &Pipeline,
        skills: &[Skill],
    ) -> Result<Vec<Rewritten>, EditError> {
        let mut files = Vec::new();
        for Skill { name, text } in skills {
            if StepId::parse(name).is_err() {
                return Err(EditError::SkillName(name.clone()));
            }
            if text.trim().is_empty() {
                return Err(EditError::EmptySkill(name.clone()));
            }
            let earlier = self.skill_at(home, name, tip).await?;
            let head = earlier.as_ref().and_then(|found| template::front_matter(&found.text)).map_or_else(
                || {
                    let what = format!("工厂流水线「{}」用的做法", pipeline.name);
                    format!("---\nname: {name}\ndescription: {}\n---", json!(what))
                },
                ToOwned::to_owned,
            );
            if earlier.as_ref().map(Found::words) != Some(text.trim()) {
                let text = format!("{head}\n\n{}\n", text.trim());
                let path = earlier.map_or_else(|| skill_path(OWN_SKILLS, name), |found| found.path);
                files.push(Rewritten { name: name.clone(), path, text });
            }
        }
        Ok(files)
    }

    async fn validate(&self, home: &Home, tip: &str, config: &str, edit: &Edit) -> Result<(), EditError> {
        let changed: BTreeMap<_, _> = match edit {
            Edit::Remove { .. } => BTreeMap::new(),
            Edit::Save { skills, .. } => {
                skills.iter().map(|skill| (skill.name.clone(), skill.text.trim().to_owned())).collect()
            }
        };
        let names = Pipelines::skills(config)?.into_iter().filter(|name| !changed.contains_key(name));
        let reading = names.map(async |name| {
            let found = self.skill_at(home, &name, tip).await?;
            Ok::<_, GitHubError>(found.map(|found| (name, found.words().to_owned())))
        });
        let mut skills: BTreeMap<_, _> = try_join_all(reading).await?.into_iter().flatten().collect();
        skills.extend(changed);
        Pipelines::parse(config, &skills)?;
        Ok(())
    }

    async fn push(&self, home: &Home, tip: &str, title: &str, tree: &[Value]) -> Result<(), GitHubError> {
        let path = |rest: &str| format!("{}/git/{rest}", home.path);
        let lost = GitHubError::Unreadable("找不到主线的提交");
        let base: Commit = self.api.get(&path(&format!("commits/{tip}"))).await?.ok_or(lost)?;
        let body = json!({ "base_tree": base.tree.sha, "tree": tree });
        let made: Target = self.api.send(Method::POST, &path("trees"), &body).await?;
        let body = json!({ "message": title, "tree": made.sha, "parents": [tip] });
        let commit: Target = self.api.send(Method::POST, &path("commits"), &body).await?;
        if self.tip(home, BRANCH).await?.is_some() {
            let body = json!({ "sha": commit.sha, "force": true });
            let refs = path(&format!("refs/heads/{BRANCH}"));
            return self.api.send::<Value>(Method::PATCH, &refs, &body).await.map(|_| ());
        }
        let body = json!({ "ref": format!("refs/heads/{BRANCH}"), "sha": commit.sha });
        self.api.send::<Value>(Method::POST, &path("refs"), &body).await.map(|_| ())
    }

    pub async fn accept(&mut self, number: u64) -> Result<Option<Event>, EditError> {
        let home = self.current(number).await?;
        self.merge(&home, number).await?;
        self.clean_up(&home).await;
        Ok(self.configure().await?)
    }

    pub async fn withdraw(&mut self, number: u64) -> Result<(), EditError> {
        let home = self.current(number).await?;
        let path = format!("{}/pulls/{number}", home.path);
        self.api.send::<Value>(Method::PATCH, &path, &json!({ "state": "closed" })).await?;
        self.clean_up(&home).await;
        Ok(())
    }

    async fn current(&mut self, number: u64) -> Result<Home, EditError> {
        let open = self.proposal().await?.is_some_and(|proposal| proposal.number == number);
        if open { Ok(self.home().await?) } else { Err(EditError::Gone) }
    }

    async fn merge(&self, home: &Home, number: u64) -> Result<(), GitHubError> {
        let path = format!("{}/pulls/{number}/merge", home.path);
        let mut ways = WAYS.iter().peekable();
        let mut tries = 0;
        loop {
            let way = ways.peek().copied().unwrap_or(&"merge");
            match self.api.send::<Value>(Method::PUT, &path, &json!({ "merge_method": way })).await {
                Ok(_) => return Ok(()),
                Err(GitHubError::Refused { status: 405, message }) if message.contains("not allowed") => {
                    ways.next();
                    if ways.peek().is_none() {
                        return Err(GitHubError::Refused { status: 405, message });
                    }
                }
                Err(GitHubError::Refused { status: 405, .. }) if tries < MERGE_TRIES => {
                    tries += 1;
                    sleep(MERGE_PAUSE).await;
                }
                Err(problem) => return Err(problem),
            }
        }
    }

    async fn clean_up(&self, home: &Home) {
        drop(self.api.remove(&format!("{}/git/refs/heads/{BRANCH}", home.path)).await);
    }
}

fn skill_path(place: &str, name: &str) -> String {
    format!("{place}/{name}/SKILL.md")
}

fn blob(path: &str, content: &str) -> Value {
    json!({ "path": path, "mode": "100644", "type": "blob", "content": content })
}
