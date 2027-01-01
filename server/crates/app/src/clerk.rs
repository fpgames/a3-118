use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use a3_core::{
    Ci, Edit, Event, Observation, OpenPull, Order, OrderId, Person, Proposal, RepoId, StepId, Write,
};
use a3_gateway::Trouble;
use a3_github::{EditError, GitHubError, Workspace};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{MissedTickBehavior, interval, sleep},
};
use tracing::{error, info, warn};

const TRY_LIMIT: u32 = 300;

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub refresh: Duration,
    pub checking: Duration,
    pub first_wait: Duration,
    pub longest_wait: Duration,
    pub tick: Duration,
}

type Reply<T> = oneshot::Sender<Result<T, Trouble>>;

#[derive(Debug)]
pub(crate) enum Errand {
    Write(Write),
    Survey(OrderId),
    Inspect { order: Box<Order>, authorized: bool, current: Arc<AtomicBool> },
    Edit { edit: Edit, seen: Option<String>, by: Person, reply: Reply<Proposal> },
    Accept { number: u64, reply: Reply<()> },
    Withdraw { number: u64, reply: Reply<()> },
    Skills { reply: Reply<Vec<String>> },
    Skill { name: StepId, reply: Reply<Option<String>> },
}

pub(crate) enum Heard {
    Event(Box<Event>),
    Observed(OrderId, u64, Box<Observation>),
    Surveyed(OrderId, Result<Vec<OpenPull>, String>),
    Proposal(Option<Proposal>),
    Settled(Box<dyn FnOnce() + Send>),
}

pub(crate) type Telling = mpsc::Sender<(RepoId, Heard)>;

pub(crate) struct Desk {
    errands: mpsc::UnboundedSender<Errand>,
    _clerk: JoinSet<()>,
}

impl Desk {
    pub fn open(repo: RepoId, workspace: Workspace, pace: Pace, now_ms: Clock, telling: Telling) -> Self {
        let (errands, waiting) = mpsc::unbounded_channel();
        let mut clerk = JoinSet::new();
        let known = None;
        clerk.spawn(
            Clerk { repo, workspace, pace, now_ms, telling, has_read: false, known, watching: false }
                .work(waiting),
        );
        Self { errands, _clerk: clerk }
    }

    pub fn send(&self, errand: Errand) {
        self.errands.send(errand).expect("写 GitHub 的任务和主循环一起停");
    }
}

struct Clerk {
    repo: RepoId,
    workspace: Workspace,
    pace: Pace,
    now_ms: Clock,
    telling: Telling,
    has_read: bool,
    watching: bool,
    known: Option<Proposal>,
}

impl Clerk {
    async fn tell(&self, heard: Heard) -> Result<(), mpsc::error::SendError<(RepoId, Heard)>> {
        self.telling.send((self.repo.clone(), heard)).await
    }

    async fn work(mut self, mut waiting: mpsc::UnboundedReceiver<Errand>) {
        self.configure().await;
        let mut timer = interval(self.pace.refresh);
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let news = tokio::select! {
                biased;
                _ = timer.tick() => {
                    self.configure().await;
                    self.look_at_proposal().await;
                    let found = self.read().await.unwrap_or_else(|problem| {
                        error!("读不了工作仓库。{problem}");
                        None
                    });
                    if let Some(found) = found
                        && self.tell(Heard::Event(Box::new(found))).await.is_err()
                    {
                        return;
                    }
                    self.look_at_ci().await
                }
                errand = waiting.recv() => match errand {
                    Some(errand) => self.run(errand).await,
                    None => return,
                },
                () = sleep(self.pace.checking), if self.watching => self.look_at_ci().await,
            };
            if let Some(news) = news
                && self.tell(Heard::Event(Box::new(news))).await.is_err()
            {
                return;
            }
        }
    }

    async fn run(&mut self, errand: Errand) -> Option<Event> {
        match errand {
            Errand::Inspect { order, authorized, current } => {
                let generation = order.formal()?.generation;
                let valid = || current.load(Ordering::Acquire);
                let observation = if valid() {
                    self.workspace.inspect(&order, authorized, valid).await.unwrap_or_else(|problem| {
                        warn!(order = order.id.0, "核对正式 PR 没成功。{problem}");
                        Observation::Unavailable(format!("核对 GitHub 没成功，稍后重试。{problem}"))
                    })
                } else {
                    Observation::Unavailable("版本已变".into())
                };
                drop(self.tell(Heard::Observed(order.id, generation, Box::new(observation))).await);
            }
            Errand::Survey(order) => {
                let seen = self.survey().await.map_err(|problem| {
                    warn!(order = order.0, "看不了没合并的 PR。{problem}");
                    format!("看不了没合并的 PR。{problem}")
                });
                drop(self.tell(Heard::Surveyed(order, seen)).await);
            }
            Errand::Write(write) => {
                self.watching = true;
                return Some(self.write(write).await);
            }
            Errand::Edit { edit, seen, by, reply } => {
                let made = self.workspace.propose(&edit, seen.as_deref(), &by).await;
                if let Ok(proposal) = &made {
                    info!(number = proposal.number, %by, "开了一份流水线的改动");
                }
                self.look_at_proposal().await;
                self.settle(reply, made).await;
            }
            Errand::Accept { number, reply } => {
                let accepted = self.workspace.accept(number).await;
                info!(number, accepted = accepted.is_ok(), "让流水线的改动生效");
                self.look_at_proposal().await;
                let accepted = match accepted {
                    Ok(event) => {
                        if let Some(event) = event {
                            drop(self.tell(Heard::Event(Box::new(event))).await);
                        }
                        Ok(())
                    }
                    Err(problem) => Err(problem),
                };
                self.settle(reply, accepted).await;
            }
            Errand::Withdraw { number, reply } => {
                let withdrawn = self.workspace.withdraw(number).await;
                self.look_at_proposal().await;
                self.settle(reply, withdrawn).await;
            }
            Errand::Skills { reply } => {
                let skills = self.workspace.skills().await.map_err(EditError::from);
                self.settle(reply, skills).await;
            }
            Errand::Skill { name, reply } => {
                let skill = self.workspace.skill(&name).await.map_err(EditError::from);
                self.settle(reply, skill).await;
            }
        }
        None
    }

    async fn settle<T: Send + 'static>(&self, reply: Reply<T>, result: Result<T, EditError>) {
        let result = result.map_err(|problem| {
            warn!("改流水线没成功。{problem}");
            trouble(&problem)
        });
        let answer = Box::new(move || drop(reply.send(result)));
        drop(self.tell(Heard::Settled(answer)).await);
    }

    async fn look_at_proposal(&mut self) {
        match self.workspace.proposal().await {
            Ok(proposal) if proposal != self.known => {
                self.known.clone_from(&proposal);
                drop(self.tell(Heard::Proposal(proposal)).await);
            }
            Ok(_) => {}
            Err(problem) => warn!("看不了流水线的改动。{problem}"),
        }
    }

    async fn look_at_ci(&mut self) -> Option<Event> {
        match self.workspace.ci().await {
            Ok(seen) => {
                self.watching = seen.values().any(Ci::is_running);
                (!seen.is_empty()).then_some(Event::Checked { seen })
            }
            Err(problem) => {
                warn!("看不了自动检查。{problem}");
                self.watching = false;
                None
            }
        }
    }

    async fn configure(&mut self) {
        let mut tries = 0;
        let configured = loop {
            match self.workspace.configure().await {
                Ok(configured) => break configured,
                Err(problem) => {
                    if let Err(problem) = self.wait(problem, &mut tries).await {
                        error!("读不了流水线配置。{problem}");
                        return;
                    }
                }
            }
        };
        let Some(event) = configured else { return };
        if let Event::Configured { config, .. } = &event {
            match config {
                Ok(config) => info!(pipelines = config.pipelines.len(), "读到了流水线配置"),
                Err(problem) => warn!("流水线配置写错了，先不收新订单。{problem}"),
            }
        }
        drop(self.tell(Heard::Event(Box::new(event))).await);
    }

    async fn read(&mut self) -> Result<Option<Event>, GitHubError> {
        let mut tries = 0;
        let orders = loop {
            match self.workspace.read((self.now_ms)()).await {
                Ok(orders) => break orders,
                Err(problem) => self.wait(problem, &mut tries).await?,
            }
        };
        if !self.has_read {
            info!(orders = orders.len(), "从工作仓库读回了订单");
            self.has_read = true;
        }
        Ok((!orders.is_empty()).then_some(Event::Found { orders }))
    }

    async fn survey(&mut self) -> Result<Vec<OpenPull>, GitHubError> {
        let mut tries = 0;
        loop {
            match self.workspace.survey().await {
                Ok(pulls) => return Ok(pulls),
                Err(problem) => self.wait(problem, &mut tries).await?,
            }
        }
    }

    async fn write(&mut self, write: Write) -> Event {
        if !self.has_read {
            match self.read().await {
                Ok(Some(found)) => drop(self.tell(Heard::Event(Box::new(found))).await),
                Ok(None) => {}
                Err(problem) => return failed(write, &problem),
            }
        }
        let mut tries = 0;
        loop {
            match self.workspace.write(&write, (self.now_ms)()).await {
                Ok(done) => return done,
                Err(problem) => {
                    if let Err(problem) = self.wait(problem, &mut tries).await {
                        return failed(write, &problem);
                    }
                }
            }
        }
    }

    async fn wait(&self, problem: GitHubError, tries: &mut u32) -> Result<(), GitHubError> {
        if !problem.is_passing() || *tries >= TRY_LIMIT {
            return Err(problem);
        }
        let Pace { first_wait, longest_wait, .. } = self.pace;
        let growing = first_wait.saturating_mul(2_u32.saturating_pow(*tries)).min(longest_wait);
        let wait = problem.wait_s().map_or(growing, |wait_s| growing.max(Duration::from_secs(wait_s)));
        *tries += 1;
        warn!(tries, wait_ms = wait.as_millis(), "等一会儿再试。{problem}");
        sleep(wait).await;
        Ok(())
    }
}

fn trouble(problem: &EditError) -> Trouble {
    let text = problem.to_string();
    match problem {
        EditError::GitHub(GitHubError::Leaked(_)) => Trouble::NotPublic(text),
        EditError::GitHub(_) => Trouble::GitHub(text),
        EditError::Waiting => Trouble::ProposalWaiting(text),
        EditError::Stale | EditError::Gone => Trouble::Stale(text),
        EditError::Config(_) | EditError::Same | EditError::SkillName(_) | EditError::EmptySkill(_) => {
            Trouble::BadPipeline(text)
        }
    }
}

fn failed(write: Write, problem: &GitHubError) -> Event {
    let what = match &write {
        Write::Issue(_) => "建 Issue",
        Write::Pull { .. } => "开 PR",
        Write::Attempt { .. } => "记结果",
        Write::Answer { .. } => "记答案",
        Write::Remark { .. } => "记补充的话",
        Write::Look { .. } => "记工头的结论",
        Write::Ready { .. } => "PR 转正",
        Write::Cancel { .. } => "撤销",
        Write::Merge { .. } => "合并",
    };
    error!(what, "没有写进 GitHub");
    Event::WriteFailed { write, reason: format!("{what}没成功。{problem}") }
}
