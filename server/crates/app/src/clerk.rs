use std::{sync::Arc, time::Duration};

use a3_core::{Event, Write};
use a3_github::{GitHubError, Screen, Workspace};
use tokio::{
    sync::mpsc,
    task::JoinSet,
    time::{MissedTickBehavior, interval, sleep},
};
use tracing::{error, info, warn};

const TRY_LIMIT: u32 = 300;
const WAITING_NEWS: usize = 64;

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub refresh: Duration,
    pub first_wait: Duration,
    pub longest_wait: Duration,
    pub tick: Duration,
}

pub(crate) struct Desk {
    writes: mpsc::UnboundedSender<Write>,
    news: mpsc::Receiver<Event>,
    pub screen: Screen,
    _clerk: JoinSet<()>,
}

impl Desk {
    pub fn open(workspace: Workspace, pace: Pace, now_ms: Clock) -> Self {
        let (writes, waiting) = mpsc::unbounded_channel();
        let (telling, news) = mpsc::channel(WAITING_NEWS);
        let screen = workspace.screen();
        let mut clerk = JoinSet::new();
        clerk.spawn(Clerk { workspace, pace, now_ms, telling, has_read: false }.work(waiting));
        Self { writes, news, screen, _clerk: clerk }
    }

    pub fn write(&self, write: Write) {
        self.writes.send(write).expect("写 GitHub 的任务和主循环一起停");
    }

    pub async fn news(&mut self) -> Event {
        self.news.recv().await.expect("写 GitHub 的任务和主循环一起停")
    }
}

struct Clerk {
    workspace: Workspace,
    pace: Pace,
    now_ms: Clock,
    telling: mpsc::Sender<Event>,
    has_read: bool,
}

impl Clerk {
    async fn work(mut self, mut waiting: mpsc::UnboundedReceiver<Write>) {
        self.configure().await;
        let mut timer = interval(self.pace.refresh);
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let news = tokio::select! {
                biased;
                _ = timer.tick() => {
                    self.configure().await;
                    self.read().await.unwrap_or_else(|problem| {
                        error!("读不了工作仓库。{problem}");
                        None
                    })
                }
                write = waiting.recv() => match write {
                    Some(write) => Some(self.write(write).await),
                    None => return,
                },
            };
            if let Some(news) = news
                && self.telling.send(news).await.is_err()
            {
                return;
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
        drop(self.telling.send(event).await);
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

    async fn write(&mut self, write: Write) -> Event {
        if !self.has_read {
            match self.read().await {
                Ok(Some(found)) => drop(self.telling.send(found).await),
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

fn failed(write: Write, problem: &GitHubError) -> Event {
    let what = match &write {
        Write::Issue(_) => "建 Issue",
        Write::Pull { .. } => "开 PR",
        Write::Attempt { .. } => "记结果",
        Write::Ready { .. } => "PR 转正",
        Write::Cancel { .. } => "撤销",
    };
    error!(what, "没有写进 GitHub");
    Event::WriteFailed { write, reason: format!("{what}没成功。{problem}") }
}
