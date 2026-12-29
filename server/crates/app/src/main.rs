use std::{
    io::{Write, stdout},
    net::SocketAddr,
    process::ExitCode,
    time::Duration,
};

use a3_app::{Client, World, serve};
use a3_files::{Config, Settings, Storage};
use a3_gateway::{Access, Secret};
use a3_protocol::{FileKind, FileView, RunResult, RunState, RunView, Say};
use clap::{Args, Parser, Subcommand, ValueEnum};
use tokio::{net::TcpListener, signal};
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
    Serve {
        #[arg(long, env = "A3_LISTEN", default_value = "127.0.0.1:8118")]
        listen: SocketAddr,
        #[arg(long, env = "A3_ADMIN_TOKEN", hide_env_values = true)]
        admin_token: String,
        #[arg(long, env = "A3_MACHINES", hide_env_values = true, help = "名字=口令，多台用逗号隔开")]
        machines: String,
        #[command(flatten)]
        files: Files,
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
    },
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
struct Server {
    #[arg(long, env = "A3_SERVER", default_value = "http://127.0.0.1:8118")]
    server: String,
    #[arg(long, env = "A3_ADMIN_TOKEN", hide_env_values = true)]
    admin_token: String,
}

impl Server {
    fn connect(&self) -> Result<Client, Failure> {
        Ok(Client::new(&self.server, Secret::parse(&self.admin_token)?)?)
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().json().with_writer(std::io::stderr).init();
    match start(Cli::parse().command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            error!("{problem}");
            ExitCode::FAILURE
        }
    }
}

async fn start(command: Command) -> Result<(), Failure> {
    match command {
        Command::Serve { listen, admin_token, machines, files } => {
            let access = Access::parse(&admin_token, &machines)?;
            let storage = files.storage()?;
            let listener = TcpListener::bind(listen).await?;
            info!(%listen, version = env!("CARGO_PKG_VERSION"), files = storage.is_some(), "Server 启动了");
            serve(listener, access, World::real(), storage, asked_to_stop()).await?;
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
        Command::Show { server, run } => print(&server.connect()?.show(&run).await?),
        Command::Files { server, run } => {
            let client = server.connect()?;
            for file in client.show(&run).await?.files.iter().filter(|file| file.stored) {
                let link = client.link(&run, file.number).await?;
                writeln!(stdout(), "{}\n{}\n", describe(file), link.url)?;
            }
            Ok(())
        }
        Command::Machines { server } => {
            for view in server.connect()?.machines().await? {
                writeln!(stdout(), "{}\t{}", view.machine, if view.online { "在线" } else { "不在线" })?;
            }
            Ok(())
        }
    }
}

fn describe(file: &FileView) -> String {
    let state = if file.stored { "" } else { "  没传完" };
    format!("{:>3}  {}  {} 字节  md5 {}{state}", file.number, file.name, file.bytes, file.md5)
}

fn print(view: &RunView) -> Result<(), Failure> {
    let mut out = stdout().lock();
    writeln!(out, "执行编号  {}", view.run)?;
    for file in &view.files {
        writeln!(out, "文件      {}", describe(file))?;
    }
    match &view.state {
        RunState::Waiting => writeln!(out, "状态      等机器连上")?,
        RunState::Sent => writeln!(out, "状态      机器在做")?,
        RunState::Finished { at_ms, result } => {
            let spent_ms = at_ms.saturating_sub(view.asked_at_ms);
            writeln!(out, "用时      {}.{} 秒", spent_ms / 1000, spent_ms % 1000 / 100)?;
            match result {
                RunResult::Answered { session, answer } => {
                    writeln!(out, "会话      {session}\n回答      {answer}")?;
                }
                RunResult::Failed { session, reason } => {
                    let session = session.as_deref().unwrap_or("没开成");
                    writeln!(out, "会话      {session}\n没做成    {reason}")?;
                }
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
