use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use a3_core::{Code, OrderId, Person, RepoId};
use base64::{Engine, prelude::BASE64_STANDARD};
use tokio::{fs, process::Command, sync::Mutex, time::timeout};

use crate::{Author, Place, Screen, Warehouse, keyring::Keyring, warehouse::Big};

const GIT_LIMIT: Duration = Duration::from_secs(240);
const PATCH_LIMIT: usize = 30_000_000;
const COMMITS_LIMIT: u32 = 200;
const MAIN: &str = "refs/a3-118/main";
const CHECKS: &str = ".github/workflows/";
const POINTER: &str = "version https://git-lfs.github.com/spec/";
const POINTER_DIGITS: usize = 4;
const POINTER_LINES: usize = 3;
const PATHS_AT_ONCE: usize = 200;
const NAMES_SHOWN: usize = 5;
const OBJECTS_SHOWN: usize = 50;
const NOT_POINTED: &str = "该走 Git LFS，交上来的却是原文件，多半是这台电脑没有装 Git LFS。\
                           装好后运行 git lfs install 和 git add --renormalize，";
const LEFTOVERS: [&str; 3] = ["out", "in", ".claude"];
const HOSTS: [&str; 5] = [".local", ".lan", ".internal", ".localdomain", ".(none)"];
const NAMELESS: &str = "提交的作者邮箱是 git 拿电脑名凑的，会带出机器名。先在这个仓库里配上 \
                        git config user.name A3-118 和 git config user.email a3-118@users.noreply.github.com，\
                        再用 git rebase origin/HEAD --exec \"git commit --amend --no-edit --reset-author\" 把提交改过来，重新打包";
const REDO: &str = "这些内容在提交里，后面再补一个提交也去不掉。改好以后用 git commit --amend 或者 git rebase \
                    把那个提交本身改掉，再重新打包。\
                    不许换个写法绕过去。订单非要写它不可，就交做不了，说清楚为什么";

#[derive(Debug, thiserror::Error)]
pub enum CodeError {
    #[error("{0}")]
    Refused(String),
    #[error("连不上 GitHub，代码还没推上去：{0}")]
    Down(String),
    #[error("Server 上的 git 用不了：{0}")]
    Broken(String),
}

#[derive(Clone)]
pub struct Depot {
    home: PathBuf,
    remote: String,
    keyring: Option<(Keyring, RepoId)>,
    screen: Screen,
    door: Arc<Mutex<()>>,
}

#[derive(Clone, Copy)]
pub struct Store<'a> {
    pub warehouse: &'a Warehouse,
    pub person: Option<&'a Person>,
    pub run: &'a str,
    pub session: &'a str,
}

struct Told {
    ok: bool,
    said: Vec<u8>,
    complained: String,
}

fn refused(reason: impl Into<String>) -> CodeError {
    CodeError::Refused(reason.into())
}

pub(crate) fn branch(OrderId(order): OrderId) -> String {
    format!("a3-118/{order}")
}

impl Depot {
    pub fn new(place: &Place, screen: Screen, home: PathBuf) -> Self {
        let Place { repo, config } = place;
        let remote = format!("{}/{repo}.git", config.web);
        let keyring = Some((config.keyring.clone(), repo.clone()));
        Self { home, remote, keyring, screen, door: Arc::default() }
    }

    pub fn local(remote: String, screen: Screen, home: PathBuf) -> Self {
        Self { home, remote, keyring: None, screen, door: Arc::default() }
    }

    pub fn page(&self) -> &str {
        self.remote.strip_suffix(".git").unwrap_or(&self.remote)
    }

    pub async fn push(
        &self,
        order: OrderId,
        author: Option<&Author>,
        bundle: &[u8],
        store: Option<Store<'_>>,
    ) -> Result<Code, CodeError> {
        let turn = self.door.lock().await;
        let name = branch(order);
        let (tip, coming) = (format!("refs/{name}/tip"), format!("refs/{name}/coming"));
        self.catch_up(&name, &tip).await?;
        let pushed = self.take((&name, &tip, &coming), author, bundle, store).await;
        for old in [&tip, &coming] {
            self.git(&["update-ref", "-d", old]).await?;
        }
        drop(turn);
        pushed
    }

    async fn catch_up(&self, name: &str, tip: &str) -> Result<(), CodeError> {
        fs::create_dir_all(&self.home).await.map_err(|problem| CodeError::Broken(problem.to_string()))?;
        self.must(&["init", "-q", "--bare"], CodeError::Broken).await?;
        let (main, theirs) = (format!("+HEAD:{MAIN}"), format!("+refs/heads/{name}:{tip}"));
        let fetch = ["fetch", "-q", "--no-tags", &self.remote, &main, &theirs];
        self.must(&fetch, CodeError::Down).await.map(drop)
    }

    async fn take(
        &self,
        (name, tip, coming): (&str, &str, &str),
        author: Option<&Author>,
        bundle: &[u8],
        store: Option<Store<'_>>,
    ) -> Result<Code, CodeError> {
        let file = self.home.join(format!("{}.bundle", name.replace('/', "-")));
        fs::write(&file, bundle).await.map_err(|problem| CodeError::Broken(problem.to_string()))?;
        let opened = self.open(&file, coming).await;
        fs::remove_file(&file).await.map_err(|problem| CodeError::Broken(problem.to_string()))?;
        opened?;
        if !self.git(&["merge-base", "--is-ancestor", tip, coming]).await?.ok {
            return Err(refused(format!(
                "{name} 上已经有的提交不在你的包里，推上去会盖掉它们。先 git fetch，把 origin/{name} 合进来再打包"
            )));
        }
        let code = self.measure(tip, coming).await?;
        self.look_at_places(coming).await?;
        self.look_at_authors(tip, coming, author).await?;
        self.look_at_messages(tip, coming).await?;
        let bigs = self.look_at_bigs(tip, coming).await?;
        self.look_at_lines(tip, coming, &bigs).await?;
        look_at_store(&bigs, store).await?;
        let to = format!("{coming}:refs/heads/{name}");
        self.must(&["push", "-q", &self.remote, &to], |said| {
            if said.contains("rejected") {
                refused(format!("GitHub 不收：{said}"))
            } else {
                CodeError::Down(said)
            }
        })
        .await?;
        Ok(code)
    }

    async fn open(&self, file: &Path, coming: &str) -> Result<(), CodeError> {
        let file = file.to_str().ok_or_else(|| CodeError::Broken("放代码的文件夹名字不对".to_owned()))?;
        let head = format!("+HEAD:{coming}");
        let fetch = ["-c", "fetch.fsckObjects=true", "fetch", "-q", "--no-tags", file, &head];
        let told = self.git(&fetch).await?;
        if told.ok {
            return Ok(());
        }
        let why = told.complained;
        Err(refused(if why.contains("prerequisite") {
            "包里缺前面的提交。照说明里的命令原样再打一次包".to_owned()
        } else {
            format!("包打不开，照说明里的命令原样再打一次。git 说：{why}")
        }))
    }

    async fn measure(&self, tip: &str, coming: &str) -> Result<Code, CodeError> {
        let main = format!("^{MAIN}");
        let commits = self.text(&["rev-list", "--count", "--no-merges", coming, &main]).await?;
        let commits = commits.parse::<u32>().map_err(|_| CodeError::Broken("数不清有几个提交".to_owned()))?;
        if commits > COMMITS_LIMIT {
            return Err(refused(format!("提交太多了，最多 {COMMITS_LIMIT} 个。合并成几个再打包")));
        }
        let since = format!("{MAIN}...{coming}");
        let stat = self.text(&["diff", "--shortstat", "--no-renames", &since]).await?;
        if stat.is_empty() {
            return Err(refused("和主线比没有改动。先把改动提交了再打包"));
        }
        let count = |word: &str| {
            let part = stat.split(',').find(|part| part.contains(word));
            part.and_then(|part| part.split_whitespace().next()?.parse().ok()).unwrap_or_default()
        };
        let (files, added, removed) = (count("changed"), count("insertion"), count("deletion"));
        let opening = u32::from(self.opened_by_the_factory(tip, coming).await?);
        let commit = self.text(&["rev-parse", coming]).await?;
        Ok(Code { commit, commits: commits - opening, files, added, removed })
    }

    async fn opened_by_the_factory(&self, tip: &str, coming: &str) -> Result<bool, CodeError> {
        let since = format!("^{MAIN}");
        let first = self.text(&["rev-list", "--reverse", "--no-merges", coming, &since]).await?;
        let Some(first) = first.lines().next() else { return Ok(false) };
        let known = self.git(&["merge-base", "--is-ancestor", first, tip]).await?.ok;
        let empty = format!("{first}^!");
        Ok(known && self.text(&["diff", "--shortstat", &empty]).await?.is_empty())
    }

    async fn look_at_places(&self, coming: &str) -> Result<(), CodeError> {
        let since = format!("{MAIN}...{coming}");
        let changed = self.text(&["diff", "--name-only", "--no-renames", "-z", &since]).await?;
        let known = self.text(&["ls-tree", "--name-only", "-z", MAIN]).await?;
        let known: Vec<_> = known.split('\0').collect();
        for path in changed.split('\0').filter(|path| !path.is_empty()) {
            if let Err(leak) = self.screen.check_code(path) {
                return Err(refused(format!("有个文件的名字里有{}。{REDO}", leak.said())));
            }
            if path.starts_with(CHECKS) {
                return Err(refused(format!("{path} 是 GitHub 的自动检查，要人自己改，工厂不推")));
            }
            let top = path.split('/').next().unwrap_or_default();
            if LEFTOVERS.contains(&top) && !known.contains(&top) {
                return Err(refused(format!(
                    "{path} 不是这件活的改动，是工厂和 Cindy 放东西的文件夹，不能提交。{REDO}"
                )));
            }
        }
        Ok(())
    }

    async fn look_at_authors(
        &self,
        tip: &str,
        coming: &str,
        author: Option<&Author>,
    ) -> Result<(), CodeError> {
        let (old, main) = (format!("^{tip}"), format!("^{MAIN}"));
        let emails = self.text(&["log", "--format=%ae%n%ce", coming, &old, &main]).await?;
        let made_up = |email: &&str| {
            let host = email.rsplit('@').next().unwrap_or_default();
            !host.contains('.') || HOSTS.iter().any(|end| host.ends_with(end))
        };
        if emails.lines().any(|email| made_up(&email)) {
            return Err(refused(NAMELESS));
        }
        let Some(Author { name, email }) = author else { return Ok(()) };
        let written = self.text(&["log", "--no-merges", "--format=%ae", coming, &old, &main]).await?;
        if written.lines().any(|line| !line.eq_ignore_ascii_case(email)) {
            let who = format!("--author=\"{name} <{email}>\"");
            return Err(refused(format!(
                "提交的作者要写成下单的人。最后一个提交用 git commit --amend --no-edit {who} 改，前面的也要改，再重新打包"
            )));
        }
        Ok(())
    }

    async fn look_at_messages(&self, tip: &str, coming: &str) -> Result<(), CodeError> {
        let (old, main) = (format!("^{tip}"), format!("^{MAIN}"));
        let messages = self.text(&["log", "--format=%an%n%cn%n%B", coming, &old, &main]).await?;
        messages.lines().try_for_each(|line| {
            let leak = self.screen.check_code(line).err();
            leak.map_or(Ok(()), |leak| Err(refused(format!("提交说明或者作者名里有{}。{REDO}", leak.said()))))
        })
    }

    async fn look_at_bigs(&self, tip: &str, coming: &str) -> Result<BTreeMap<String, Vec<Big>>, CodeError> {
        let (old, main, source) = (format!("^{tip}"), format!("^{MAIN}"), format!("--source={coming}"));
        let added = ["rev-list", "--objects", "--filter=object:type=blob", coming, &old, &main];
        let added = self.must(&added, CodeError::Broken).await?;
        let added = String::from_utf8_lossy(&added);
        let files: Vec<_> = added.lines().filter_map(|line| line.split_once(' ')).collect();
        let mut bigs = BTreeMap::<String, Vec<Big>>::new();
        for some in files.chunks(PATHS_AT_ONCE) {
            let ask = ["check-attr", "-z", &source, "filter", "--"];
            let paths: Vec<_> = some.iter().map(|(_, path)| *path).collect();
            let told = self.must(&[&ask[..], &paths].concat(), CodeError::Broken).await?;
            let told = String::from_utf8_lossy(&told);
            let filters = told.split('\0').skip(2).step_by(3);
            for ((blob, path), _) in some.iter().zip(filters).filter(|(_, filter)| *filter == "lfs") {
                let is_small = self.text(&["cat-file", "-s", blob]).await?.len() < POINTER_DIGITS;
                let text =
                    if is_small { self.text(&["cat-file", "blob", blob]).await? } else { String::new() };
                let big = pointed(&text).ok_or_else(|| refused(format!("{path} {NOT_POINTED}{REDO}")))?;
                bigs.entry((*path).to_owned()).or_default().push(big);
            }
        }
        Ok(bigs)
    }

    async fn look_at_lines(
        &self,
        tip: &str,
        coming: &str,
        bigs: &BTreeMap<String, Vec<Big>>,
    ) -> Result<(), CodeError> {
        let (old, main) = (format!("^{tip}"), format!("^{MAIN}"));
        let show = ["log", "--format=", "--patch", "--unified=0", "--remerge-diff", "--no-renames"];
        let plain = ["--no-color", "--no-ext-diff", "--no-textconv", coming, &old, &main];
        let told = self.git(&[&show[..], &plain[..]].concat()).await?;
        if !told.ok {
            return Err(CodeError::Broken(told.complained));
        }
        if told.said.len() > PATCH_LIMIT {
            return Err(refused("改动太大了，查不过来。拆成几张订单"));
        }
        for Added { path, number, line } in added(&String::from_utf8_lossy(&told.said)) {
            if bigs.contains_key(path) {
                continue;
            }
            if line.starts_with(POINTER) {
                return Err(refused(format!(
                    "{path} 是 Git LFS 的指针，可是 .gitattributes 里没有写它走 Git LFS。{REDO}"
                )));
            }
            if let Err(leak) = self.screen.check_code(line) {
                return Err(refused(format!("{path} 第 {number} 行有{}。{REDO}", leak.said())));
            }
        }
        Ok(())
    }

    async fn text(&self, args: &[&str]) -> Result<String, CodeError> {
        let said = self.must(args, CodeError::Broken).await?;
        Ok(String::from_utf8_lossy(&said).trim().to_owned())
    }

    async fn must(
        &self,
        args: &[&str],
        otherwise: impl FnOnce(String) -> CodeError,
    ) -> Result<Vec<u8>, CodeError> {
        let Told { ok, said, complained } = self.git(args).await?;
        if ok { Ok(said) } else { Err(otherwise(complained)) }
    }

    async fn git(&self, args: &[&str]) -> Result<Told, CodeError> {
        let mut command = Command::new("git");
        command.current_dir(&self.home).args(args).kill_on_drop(true).stdin(Stdio::null());
        command.env("GIT_DIR", ".").env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
        command.env("GIT_CONFIG_NOSYSTEM", "1").env("HOME", &self.home).env("XDG_CONFIG_HOME", &self.home);
        let quiet = [("gc.auto", "0"), ("core.quotePath", "false")];
        let token = match &self.keyring {
            Some((keyring, repo)) => {
                Some(keyring.token(repo).await.map_err(|problem| CodeError::Down(problem.to_string()))?)
            }
            None => None,
        };
        let pass = token.map(|token| BASE64_STANDARD.encode(format!("x-access-token:{token}")));
        let pass = pass.map(|pass| format!("Authorization: Basic {pass}"));
        let pass = pass.as_deref().map(|pass| ("http.extraHeader", pass));
        let mut count = 0;
        for (name, value) in quiet.into_iter().chain(pass) {
            command.env(format!("GIT_CONFIG_KEY_{count}"), name);
            command.env(format!("GIT_CONFIG_VALUE_{count}"), value);
            count += 1;
        }
        command.env("GIT_CONFIG_COUNT", count.to_string());
        let done = timeout(GIT_LIMIT, command.output()).await;
        let done = done.map_err(|_| CodeError::Down("等太久了".to_owned()))?;
        let done = done.map_err(|problem| CodeError::Broken(problem.to_string()))?;
        let complained = String::from_utf8_lossy(&done.stderr).trim().replace('\n', "，");
        Ok(Told { ok: done.status.success(), said: done.stdout, complained })
    }
}

async fn look_at_store(bigs: &BTreeMap<String, Vec<Big>>, store: Option<Store<'_>>) -> Result<(), CodeError> {
    let all: BTreeMap<_, _> = bigs.values().flatten().map(|big| (big.oid.as_str(), big)).collect();
    if all.is_empty() {
        return Ok(());
    }
    let Store { warehouse, person, run, session } =
        store.ok_or_else(|| refused("这里没有放大文件的地方，走 Git LFS 的文件交不了"))?;
    let all: Vec<_> = all.into_values().cloned().collect();
    let missing = warehouse.missing(person, &all).await?;
    if missing.is_empty() {
        return Ok(());
    }
    let lacks = |(_, bigs): &(&String, &Vec<Big>)| bigs.iter().any(|big| missing.contains(&big.oid));
    let names: Vec<_> = bigs.iter().filter(lacks).map(|(path, _)| path.as_str()).take(NAMES_SHOWN).collect();
    let place = format!("$(git remote get-url origin)/info/lfs/{run}/{session}");
    let some = missing.iter().take(OBJECTS_SHOWN).map(String::as_str).collect::<Vec<_>>().join(" ");
    Err(refused(format!(
        "有 {} 个走 Git LFS 的大文件还没传，比如 {}。在项目里原样运行下面这条，要联网。\
         传完用原来的包再交一次，还有没传的会接着告诉你：\n\
         git -c \"lfs.url={place}\" -c \"lfs.pushurl={place}\" -c lfs.locksverify=false \
         lfs push --object-id origin {some}",
        missing.len(),
        names.join("、"),
    )))
}

fn pointed(text: &str) -> Option<Big> {
    let rest = text.strip_prefix(POINTER).filter(|rest| rest.lines().count() == POINTER_LINES)?;
    let read = |name: &str| rest.lines().find_map(|line| line.strip_prefix(name));
    let oid =
        read("oid sha256:").filter(|oid| oid.len() == 64 && oid.bytes().all(|b| b.is_ascii_hexdigit()))?;
    Some(Big { oid: oid.to_owned(), size: read("size ")?.parse().ok()? })
}

#[derive(Debug, PartialEq, Eq)]
struct Added<'a> {
    path: &'a str,
    number: u64,
    line: &'a str,
}

fn added(shown: &str) -> impl Iterator<Item = Added<'_>> {
    let (mut path, mut number, mut old, mut new) = ("", 0, 0, 0);
    shown.split('\n').filter_map(move |line| {
        if new > 0
            && let Some(line) = line.strip_prefix('+')
        {
            new -= 1;
            number += 1;
            return Some(Added { path, number: number - 1, line });
        }
        if old > 0 && line.starts_with('-') {
            old -= 1;
            return None;
        }
        if let Some(name) = line.strip_prefix("+++ ") {
            path = name.trim_end_matches('\t').trim_matches('"').strip_prefix("b/").unwrap_or(name);
        } else if let Some(hunk) = line.strip_prefix("@@ ") {
            let mut sides = hunk.split(' ').map(span);
            old = sides.next().flatten().map_or(0, |(_, count)| count);
            (number, new) = sides.next().flatten().unwrap_or_default();
        }
        None
    })
}

fn span(side: &str) -> Option<(u64, u64)> {
    let side = side.strip_prefix(['+', '-'])?;
    let (start, count) = side.split_once(',').unwrap_or((side, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::{Added, added};

    #[test]
    fn only_added_lines_count_and_each_knows_its_place() {
        let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -3 +3,2 @@ fn a\n-旧\n+新\n+++ b/假的\n\
                     @@ -9,2 +10,0 @@\n---- 删掉的\n-+++ b/也是删掉的\n\
                     diff --git \"a/一 二.md\" \"b/一 二.md\"\n--- /dev/null\n+++ \"b/一 二.md\"\n@@ -0,0 +1 @@\n+最后";
        let found: Vec<_> = added(patch).collect();
        let line = |path, number, line| Added { path, number, line };
        let expected = [line("a.rs", 3, "新"), line("a.rs", 4, "++ b/假的"), line("一 二.md", 1, "最后")];
        assert_eq!(found, expected);
    }
}
