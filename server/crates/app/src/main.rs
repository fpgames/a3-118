use std::{
    io::{Write, stdout},
    net::SocketAddr,
    process::ExitCode,
    time::Duration,
};

use a3_app::{Client, World, serve};
use a3_gateway::{Access, Secret};
use a3_protocol::{RunResult, RunState, RunView, Say};
use clap::{Args, Parser, Subcommand};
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
    },
    #[command(about = "对一台机器说一句话，等它回答")]
    Say {
        #[command(flatten)]
        server: Server,
        #[arg(long)]
        machine: String,
        #[arg(long, value_name = "执行编号", help = "接着哪一次的会话说")]
        after: Option<String>,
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
    #[command(about = "看每台机器在不在线")]
    Machines {
        #[command(flatten)]
        server: Server,
    },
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
        Command::Serve { listen, admin_token, machines } => {
            let access = Access::parse(&admin_token, &machines)?;
            let listener = TcpListener::bind(listen).await?;
            info!(%listen, version = env!("CARGO_PKG_VERSION"), "Server 启动了");
            serve(listener, access, World::real(), asked_to_stop()).await?;
            info!("Server 停下了");
            Ok(())
        }
        Command::Say { server, machine, after, wait_s, text } => {
            let client = server.connect()?;
            let run = client.say(&Say { machine, text, continues: after }).await?;
            info!(run, "已经派出，等回答");
            print(&client.wait(&run, Duration::from_secs(wait_s)).await?)
        }
        Command::Show { server, run } => print(&server.connect()?.show(&run).await?),
        Command::Machines { server } => {
            for view in server.connect()?.machines().await? {
                writeln!(stdout(), "{}\t{}", view.machine, if view.online { "在线" } else { "不在线" })?;
            }
            Ok(())
        }
    }
}

fn print(view: &RunView) -> Result<(), Failure> {
    let mut out = stdout().lock();
    writeln!(out, "执行编号  {}", view.run)?;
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
