use std::{
    collections::BTreeMap,
    env,
    io::{Write, stdout},
    net::SocketAddr,
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};

use a3_app::{Client, Setup, Supply, Tools, World, new_command_key, new_order_key, serve};
use a3_decide::{Answer, Config as DecideConfig, Judge, Question, Settings as DecideSettings};
use a3_files::{Config, Settings, Storage};
use a3_gateway::{Access, Secret};
use a3_github::{Config as GitHubConfig, Door, LoginSettings, Settings as GitHubSettings, Stamped};
use a3_protocol::{
    AttemptView, Command as OrderCommand, CommandOrder, FileKind, FileView, OrderState, OrderView,
    PlaceOrder, RunEnd, RunState, RunView, Say, Verdict,
};
use a3_store::Store;
use clap::{Args, Parser, Subcommand, ValueEnum};
use tokio::{net::TcpListener, signal, sync::mpsc};
use tracing::{error, info};

type Failure = Box<dyn std::error::Error>;

#[derive(Parser)]
#[command(name = "a3-118", version, about = "一间 Agent 工厂")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "启动 Server")]
    Serve(Box<Serve>),
    #[command(about = "下一张订单，建好 Issue 就返回")]
    Order {
        #[command(flatten)]
        server: Server,
        #[arg(long, value_name = "一句话")]
        title: String,
        #[arg(long, value_name = "要做什么")]
        want: String,
        #[arg(long, value_name = "不做什么")]
        skip: String,
        #[arg(long, value_name = "怎么算做好")]
        done: String,
        #[arg(long, value_name = "编号", help = "走哪条流水线，不写就用第一条")]
        pipeline: Option<String>,
        #[arg(long, value_name = "下单编号", help = "没等到回复时，带上它再下一次，不会重复")]
        key: Option<String>,
    },
    #[command(about = "操作一张订单")]
    Do {
        #[command(flatten)]
        server: Server,
        number: u64,
        #[arg(value_enum)]
        what: What,
        #[arg(long, default_value = "", value_name = "一句话")]
        note: String,
        #[arg(long, value_name = "节点", help = "退回到哪个节点")]
        to: Option<String>,
    },
    #[command(about = "看所有订单，或者看一张")]
    Orders {
        #[command(flatten)]
        server: Server,
        number: Option<u64>,
    },
    #[command(about = "对一台机器说一句话，等它回答")]
    Say {
        #[command(flatten)]
        server: Server,
        #[arg(long)]
        machine: String,
        #[arg(long, value_name = "执行编号", help = "接着哪一次的会话说")]
        after: Option<String>,
        #[arg(long, value_delimiter = ',', value_name = "种类", help = "必须交什么，多样用逗号隔开")]
        expect: Vec<Expect>,
        #[arg(long, default_value_t = 600, value_name = "秒")]
        wait_s: u64,
        text: String,
    },
    #[command(about = "看一次执行的结果")]
    Show {
        #[command(flatten)]
        server: Server,
        run: String,
    },
    #[command(about = "列出一次执行交来的文件，给出临时链接")]
    Files {
        #[command(flatten)]
        server: Server,
        run: String,
    },
    #[command(about = "看每台机器在不在线")]
    Machines {
        #[command(flatten)]
        server: Server,
        #[arg(long, help = "预告升级所需的最低插件版本，输出核对清单")]
        prepare_plugin: Option<String>,
    },
    #[command(about = "问决策模型一个现成的问题，看配置对不对")]
    Decide(Decide),
}

#[derive(Args)]
struct Decide {
    #[arg(long = "decide-url", env = "A3_DECIDE_URL", default_value = "", help = "决策模型的完整地址")]
    url: String,
    #[arg(long = "decide-key", env = "A3_DECIDE_KEY", default_value = "", hide_env_values = true)]
    key: String,
    #[arg(long = "decide-model", env = "A3_DECIDE_MODEL", default_value = "")]
    model: String,
    #[arg(
        long = "decide-ssh",
        env = "A3_DECIDE_SSH",
        default_value = "",
        help = "直接连不上时，经哪台主机转，写成 用户@主机:端口。不写就直接连"
    )]
    ssh: String,
    #[arg(
        long = "decide-ssh-key",
        env = "A3_DECIDE_SSH_KEY",
        default_value = "",
        hide_env_values = true,
        help = "连中转主机的 ed25519 私钥，整个文件转成一行 base64"
    )]
    ssh_key: String,
    #[arg(
        long = "decide-ssh-host-key",
        env = "A3_DECIDE_SSH_HOST_KEY",
        default_value = "",
        help = "中转主机的公钥，ssh-ed25519 开头。对不上就不连"
    )]
    ssh_host_key: String,
}

impl Decide {
    fn judge(self) -> Result<Judge, Failure> {
        let Self { url, key, model, ssh, ssh_key, ssh_host_key } = self;
        let settings = DecideSettings { url, key, model, ssh, ssh_key, ssh_host_key };
        Ok(Judge::new(DecideConfig::parse(&settings)?))
    }
}

#[derive(Args)]
struct Serve {
    #[arg(long, env = "A3_LISTEN", default_value = "127.0.0.1:8118")]
    listen: SocketAddr,
    #[arg(long, env = "A3_ADMIN_TOKEN", hide_env_values = true)]
    admin_token: String,
    #[arg(
        long,
        env = "A3_MACHINES",
        default_value = "",
        hide_env_values = true,
        help = "名字=口令，多台用逗号隔开。平时在界面里加机器，不用写"
    )]
    machines: String,
    #[arg(
        long,
        env = "A3_OWNER",
        default_value = "",
        help = "工厂主人的 GitHub 用户名，多个用逗号隔开。能加项目、管机器。不写就是第一个项目的管理员"
    )]
    owner: String,
    #[command(flatten)]
    files: Files,
    #[command(flatten)]
    github: GitHub,
    #[command(flatten)]
    login: Login,
    #[arg(long, env = "A3_DATABASE_URL", default_value = "", hide_env_values = true)]
    database_url: String,
    #[arg(long, env = "A3_CODE_DIR", help = "推代码时放工作仓库的目录，丢了会重新拉")]
    code_dir: Option<PathBuf>,
    #[arg(long, env = "A3_WEB", help = "界面的文件在哪个目录")]
    web: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
enum What {
    Approve,
    Back,
    Retry,
    Say,
    Start,
    Pause,
    Resume,
    Cancel,
}

impl What {
    fn command(self, note: String, to: Option<String>) -> Result<OrderCommand, Failure> {
        Ok(match self {
            Self::Approve => OrderCommand::Approve { note },
            Self::Back => OrderCommand::Back { to: to.ok_or("退回要写 --to 节点")?, note },
            Self::Retry => OrderCommand::Retry { note },
            Self::Say => OrderCommand::Say { note, now: true },
            Self::Start => OrderCommand::Start { pipeline: to },
            Self::Pause => OrderCommand::Pause,
            Self::Resume => OrderCommand::Resume,
            Self::Cancel => OrderCommand::Cancel,
        })
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Expect {
    Image,
    Video,
    Model,
    Document,
}

impl From<Expect> for FileKind {
    fn from(expect: Expect) -> Self {
        match expect {
            Expect::Image => Self::Image,
            Expect::Video => Self::Video,
            Expect::Model => Self::Model,
            Expect::Document => Self::Document,
        }
    }
}

#[derive(Args)]
struct Files {
    #[arg(long = "files-kind", env = "A3_FILES_KIND", default_value = "")]
    kind: String,
    #[arg(long = "files-endpoint", env = "A3_FILES_ENDPOINT", default_value = "")]
    endpoint: String,
    #[arg(long = "files-region", env = "A3_FILES_REGION", default_value = "")]
    region: String,
    #[arg(long = "files-bucket", env = "A3_FILES_BUCKET", default_value = "")]
    bucket: String,
    #[arg(long = "files-prefix", env = "A3_FILES_PREFIX", default_value = "a3-118/")]
    prefix: String,
    #[arg(long = "files-key-id", env = "A3_FILES_KEY_ID", default_value = "", hide_env_values = true)]
    key_id: String,
    #[arg(
        long = "files-key-secret",
        env = "A3_FILES_KEY_SECRET",
        default_value = "",
        hide_env_values = true
    )]
    key_secret: String,
    #[arg(long = "files-link-minutes", env = "A3_FILES_LINK_MINUTES", default_value_t = 15)]
    link_minutes: u64,
}

impl Files {
    fn storage(self) -> Result<Option<Storage>, Failure> {
        let settings = Settings {
            kind: self.kind,
            endpoint: self.endpoint,
            region: self.region,
            bucket: self.bucket,
            prefix: self.prefix,
            key_id: self.key_id,
            key_secret: self.key_secret,
            link_minutes: self.link_minutes,
        };
        let untouched = [&settings.kind, &settings.region, &settings.bucket, &settings.key_id];
        if untouched.iter().all(|setting| setting.is_empty()) {
            return Ok(None);
        }
        Ok(Some(Storage::new(Config::parse(settings)?)?))
    }
}

#[derive(Args)]
struct GitHub {
    #[arg(long = "github-repo", env = "A3_GITHUB_REPO", default_value = "")]
    repo: String,
    #[arg(long = "github-token", env = "A3_GITHUB_TOKEN", default_value = "", hide_env_values = true)]
    token: String,
    #[arg(long = "github-app-id", env = "A3_GITHUB_APP_ID", default_value = "")]
    app_id: String,
    #[arg(
        long = "github-app-key",
        env = "A3_GITHUB_APP_KEY",
        default_value = "",
        hide_env_values = true,
        help = "GitHub App 的私钥，整个文件转成一行 base64"
    )]
    app_key: String,
    #[arg(long = "github-sign-key", env = "A3_GITHUB_SIGN_KEY", default_value = "", hide_env_values = true)]
    sign_key: String,
    #[arg(long = "github-api", env = "A3_GITHUB_API", default_value = "https://api.github.com")]
    api: String,
    #[arg(
        id = "github_web",
        long = "github-web",
        env = "A3_GITHUB_WEB",
        default_value = "https://github.com"
    )]
    web: String,
    #[arg(
        long = "lfs-hosts",
        env = "A3_LFS_HOSTS",
        default_value = "",
        help = "信得过哪些项目自己的大文件存储，写域名，多个用逗号隔开。拉和推大文件时会把授权带过去"
    )]
    lfs_hosts: String,
}

impl GitHub {
    fn config(self, access: &Access, secrets: [String; 2]) -> Result<Option<GitHubConfig>, Failure> {
        let Self { repo, token, app_id, app_key, sign_key, api, web, lfs_hosts } = self;
        if [&repo, &token, &app_key, &sign_key].iter().all(|setting| setting.is_empty()) {
            return Ok(None);
        }
        let machines = access.machines().map(ToString::to_string).collect();
        let secrets = access.secrets().map(ToOwned::to_owned).chain(secrets).collect();
        Ok(Some(GitHubConfig::parse(GitHubSettings {
            repo,
            token,
            app_id,
            app_key,
            sign_key,
            api,
            web,
            machines,
            secrets,
            lfs_hosts: lfs_hosts
                .split(',')
                .map(str::trim)
                .filter(|host| !host.is_empty())
                .map(Into::into)
                .collect(),
        })?))
    }
}

#[derive(Args)]
struct Login {
    #[arg(long = "address", env = "A3_ADDRESS", default_value = "")]
    address: String,
    #[arg(long = "login-id", env = "A3_LOGIN_ID", default_value = "")]
    id: String,
    #[arg(long = "login-secret", env = "A3_LOGIN_SECRET", default_value = "", hide_env_values = true)]
    secret: String,
}

impl Login {
    fn door(
        self,
        github: Option<&GitHubConfig>,
        keeping: mpsc::UnboundedSender<Stamped>,
    ) -> Result<Option<Door>, Failure> {
        let Self { address, id, secret } = self;
        let Some(github) = github.filter(|_| !(id.is_empty() && secret.is_empty())) else { return Ok(None) };
        Ok(Some(Door::new(github, LoginSettings { address, id, secret }, keeping)?))
    }
}

#[derive(Args)]
struct Server {
    #[arg(id = "to_server", long = "server", env = "A3_SERVER", default_value = "http://127.0.0.1:8118")]
    address: String,
    #[arg(long, env = "A3_ADMIN_TOKEN", hide_env_values = true)]
    admin_token: String,
    #[arg(
        long,
        env = "A3_PROJECT",
        value_name = "主人/仓库",
        help = "在哪个项目里。工厂里只有一个项目时不用写"
    )]
    project: Option<String>,
}

impl Server {
    fn connect(&self) -> Result<Client, Failure> {
        Ok(Client::new(&self.address, Secret::parse(&self.admin_token)?)?.on(self.project.clone()))
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().json().with_writer(std::io::stderr).init();
    match Box::pin(start(Cli::parse().command)).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            error!("{problem}");
            ExitCode::FAILURE
        }
    }
}

async fn start(command: Command) -> Result<(), Failure> {
    match command {
        Command::Serve(settings) => {
            let Serve {
                listen,
                admin_token,
                machines,
                owner,
                files,
                github,
                login,
                database_url,
                code_dir,
                web,
            } = *settings;
            let access = Access::parse(&admin_token, &machines)?.owned_by(&owner)?;
            let github = github.config(&access, [files.key_secret.clone(), login.secret.clone()])?;
            let (keeping, people) = mpsc::unbounded_channel();
            let door = login.door(github.as_ref(), keeping)?;
            let code_dir = code_dir.unwrap_or_else(|| env::temp_dir().join("a3-118-code"));
            let supply = github.map(|config| Supply::new(config, code_dir));
            let storage = files.storage()?;
            let store = if database_url.is_empty() { None } else { Some(Store::open(&database_url).await?) };
            let listener = TcpListener::bind(listen).await?;
            info!(
                %listen,
                version = env!("CARGO_PKG_VERSION"),
                files = storage.is_some(),
                github = supply.is_some(),
                login = door.is_some(),
                database = store.is_some(),
                "Server 启动了"
            );
            let tools = Tools { storage, supply, door, people: Some(people), store };
            let setup = Setup { access, world: World::real(), tools, web };
            Box::pin(serve(listener, setup, asked_to_stop())).await?;
            info!("Server 停下了");
            Ok(())
        }
        Command::Say { server, machine, after, expect, wait_s, text } => {
            let client = server.connect()?;
            let expects = expect.into_iter().map(FileKind::from).collect();
            let run = client.say(&Say { machine, text, continues: after, expects }).await?;
            info!(run, "已经派出，等回答");
            print(&client.wait(&run, Duration::from_secs(wait_s)).await?)
        }
        Command::Order { server, title, want, skip, done, pipeline, key } => {
            let client = server.connect()?;
            let key = key.unwrap_or_else(|| new_order_key().to_string());
            let pipeline = match pipeline {
                Some(pipeline) => Some(pipeline),
                None => {
                    let shop = client.shop().await?;
                    let first = shop.pipelines.into_iter().next().ok_or("没有流水线")?.id;
                    Some(first).filter(|_| !shop.foreman)
                }
            };
            info!(key, pipeline, "正在下单");
            print_order(&client.place(&PlaceOrder { key, pipeline, title, want, skip, done }).await?)
        }
        Command::Do { server, number, what, note, to } => {
            let order = CommandOrder { key: new_command_key().to_string(), command: what.command(note, to)? };
            print_order(&server.connect()?.command(number, &order).await?)
        }
        Command::Orders { server, number: Some(number) } => {
            print_order(&server.connect()?.order(number).await?)
        }
        Command::Orders { server, number: None } => {
            for order in server.connect()?.orders().await? {
                writeln!(stdout(), "#{}\t{}\t{}", order.number, state(&order), order.title)?;
            }
            Ok(())
        }
        Command::Show { server, run } => print(&server.connect()?.show(&run).await?),
        Command::Files { server, run } => {
            let client = server.connect()?;
            for file in handed_in(&client, &run).await?.iter().filter(|file| file.stored) {
                let link = client.link(&run, file.number).await?;
                writeln!(stdout(), "{}\n{}\n", describe(file), link.url)?;
            }
            Ok(())
        }
        Command::Machines { server, prepare_plugin } => machines(&server.connect()?, prepare_plugin).await,
        Command::Decide(settings) => try_deciding(&settings.judge()?).await,
    }
}

async fn try_deciding(judge: &Judge) -> Result<(), Failure> {
    writeln!(stdout(), "{}", judge.way())?;
    let state = serde_json::json!({
        "正在做的单": "结算页的评分下面加一行「最高连击」",
        "新来的单": "打完一局要能看到最大连击数",
    });
    let same =
        Question::Likely { instructions: "新来的单和正在做的单要的是同一件事".to_owned() };
    let started = Instant::now();
    let answers = judge.ask(&state, &BTreeMap::from([("same".to_owned(), same)])).await?;
    writeln!(stdout(), "通了，用了 {} 毫秒", started.elapsed().as_millis())?;
    if let Some(Answer::Likely { noul }) = answers.get("same") {
        writeln!(stdout(), "两张说法不同的重复订单，它认为是同一件事的把握：{:.0}%", noul * 100.0)?;
    }
    Ok(())
}

async fn machines(client: &Client, prepare_plugin: Option<String>) -> Result<(), Failure> {
    if let Some(minimum) = prepare_plugin {
        if !client.announce_plugin(&minimum).await? {
            return Err("未能预告插件版本".into());
        }
        let views = client.machines().await?;
        let rows: Vec<_> = views
            .iter()
            .map(|v| {
                serde_json::json!({
                    "machine": v.machine, "version": v.version, "online": v.online,
                    "needed": v.online || v.tuning.enabled || !v.doing.is_empty(),
                })
            })
            .collect();
        writeln!(stdout(), "{}", serde_json::to_string(&rows)?)?;
        return Ok(());
    }
    for view in client.machines().await? {
        writeln!(stdout(), "{}\t{}", view.machine, if view.online { "在线" } else { "不在线" })?;
    }
    Ok(())
}

async fn handed_in(client: &Client, run: &str) -> Result<Vec<FileView>, Failure> {
    let recorded = client.orders().await?.into_iter().flat_map(|order| order.attempts);
    if let Some(attempt) = recorded.into_iter().find(|attempt| attempt.run == run) {
        return Ok(attempt.files);
    }
    Ok(client.show(run).await?.files)
}

fn state(order: &OrderView) -> String {
    let named = order.pipeline.steps.iter().find(|step| Some(&step.id) == order.step.as_ref());
    let step = named.map_or("", |step| step.name.as_str());
    let text = match &order.state {
        OrderState::Looking { .. } => "工头在看".to_owned(),
        OrderState::Advised => match order.look.as_ref().and_then(|look| look.advice.as_ref()) {
            Some(advice) => format!("工头拦下来了：{}", advice.reason),
            None => "工头拦下来了".to_owned(),
        },
        OrderState::Waiting { on } => format!("等 #{on} 合并"),
        OrderState::Opening => "正在开 PR".to_owned(),
        OrderState::Queued { .. } => format!("「{step}」等机器"),
        OrderState::Working { run, prompt: Some(_), .. } => format!("「{step}」在做 {run}，会话停下来等人点"),
        OrderState::Working { run, .. } => format!("「{step}」在做 {run}"),
        OrderState::Asking => format!("「{step}」等人看"),
        OrderState::Recording => format!("「{step}」正在记结果"),
        OrderState::Finishing => "PR 正在转正".to_owned(),
        OrderState::Ready => "做完了，等合并".to_owned(),
        OrderState::Cancelling => "正在撤销".to_owned(),
        OrderState::Merged => "已合并".to_owned(),
        OrderState::Cancelled => "已撤销".to_owned(),
        OrderState::Stopped { reason } => format!("停下来了：{reason}"),
    };
    if order.paused { format!("{text}（已暂停）") } else { text }
}

fn print_order(order: &OrderView) -> Result<(), Failure> {
    let mut out = stdout().lock();
    writeln!(out, "订单      #{} {}\n流水线    {}", order.number, order.title, order.pipeline.name)?;
    if let Some(pull) = order.pull {
        writeln!(out, "PR        #{pull}")?;
    }
    writeln!(out, "状态      {}", state(order))?;
    for AttemptView { step, number, run, verdict, by, note, files, .. } in &order.attempts {
        let verdict = match verdict {
            Verdict::Passed => "通过",
            Verdict::Rejected => "没通过",
            Verdict::Blocked => "做不了",
        };
        let who = by.as_deref().unwrap_or(run);
        writeln!(out, "{step} 第 {number} 次  {verdict}  {who}  {note}")?;
        for file in files {
            writeln!(out, "文件      {}", describe(file))?;
        }
    }
    Ok(())
}

fn describe(file: &FileView) -> String {
    let state = if file.stored { "" } else { "  没传完" };
    format!("{:>3}  {}  {} 字节  md5 {}{state}", file.number, file.name, file.bytes, file.md5)
}

fn print(view: &RunView) -> Result<(), Failure> {
    let mut out = stdout().lock();
    writeln!(out, "执行编号  {}", view.run)?;
    writeln!(out, "机器      {}", view.machine)?;
    for file in &view.files {
        writeln!(out, "文件      {}", describe(file))?;
    }
    match &view.state {
        RunState::Waiting => writeln!(out, "状态      等机器连上")?,
        RunState::Sent => writeln!(out, "状态      机器在做")?,
        RunState::Finished { at_ms, result } => {
            let spent_ms = at_ms.saturating_sub(view.asked_at_ms);
            writeln!(out, "用时      {}.{} 秒", spent_ms / 1000, spent_ms % 1000 / 100)?;
            let session = view.session.as_deref().unwrap_or("没开成");
            match result {
                RunEnd::Answered { answer } => writeln!(out, "会话      {session}\n回答      {answer}")?,
                RunEnd::Delivered => writeln!(out, "会话      {session}\n已经交付")?,
                RunEnd::Failed { reason } => writeln!(out, "会话      {session}\n没做成    {reason}")?,
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
async fn asked_to_stop() {
    let mut terminate =
        signal::unix::signal(signal::unix::SignalKind::terminate()).expect("启动时系统允许登记信号");
    tokio::select! {
        _ = signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}

#[cfg(not(unix))]
async fn asked_to_stop() {
    signal::ctrl_c().await.expect("启动时系统允许登记信号");
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::Cli;

    #[test]
    fn the_command_line_is_put_together_correctly() {
        Cli::command().debug_assert();
    }
}
