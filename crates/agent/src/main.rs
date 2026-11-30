//! `intf-agent`: join this machine to a pool, then keep it connected.
//!
//! ```text
//! INTF_JOIN_TOKEN=join_… intf-agent join --server https://panel.sam.dev --name pi-4
//! intf-agent run
//! ```

use std::{path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand, ValueEnum};
use wg::DriverName;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Where the agent keeps its key and credential.
    #[arg(long, env = "INTF_STATE_DIR", default_value = "/var/lib/intf")]
    state_dir: PathBuf,
    /// What the agent acts on: `linux`, `macos`, or `fake` (touches nothing; never in production).
    #[arg(long, env = "INTF_DRIVER", default_value = "linux")]
    driver: String,
    /// Unix users the web terminal may run as, e.g. `sam,root`. Empty: terminals off.
    #[arg(long, env = "INTF_TERMINAL_USERS", default_value = "")]
    terminal_users: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Join a pool with a join token, then stay connected.
    Join {
        /// Control plane URL, e.g. https://panel.sam.dev.
        #[arg(long, env = "INTF_SERVER")]
        server: String,
        /// The join token. Prefer the env var: arguments show up in `ps`.
        #[arg(long, env = "INTF_JOIN_TOKEN", hide_env_values = true)]
        token: String,
        /// Machine name; also its mesh hostname. Default: this host's name.
        #[arg(long)]
        name: Option<String>,
        /// What this machine is.
        #[arg(long, value_enum, default_value_t = Kind::Linux)]
        kind: Kind,
        /// Join, save the state and stop (an installer then starts `run` as a service).
        #[arg(long)]
        exit: bool,
    },
    /// Stay connected (after `join`).
    Run,
}

#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Linux,
    Mac,
    RaspberryPi,
}

impl From<Kind> for proto::Kind {
    fn from(k: Kind) -> Self {
        match k {
            Kind::Linux => Self::Linux,
            Kind::Mac => Self::Mac,
            Kind::RaspberryPi => Self::RaspberryPi,
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            // install.sh still installs the service on 3: the machine joins once UDP gets through.
            let udp_blocked = matches!(e.downcast_ref::<agent::Error>(), Some(agent::Error::UdpBlocked { .. }));
            if udp_blocked { ExitCode::from(3) } else { ExitCode::FAILURE }
        }
    }
}

async fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    // One TLS provider for the whole process: ring (see Cargo.toml).
    let _ = rustls::crypto::ring::default_provider().install_default();
    let host = agent::Host::new(cli.driver.parse::<DriverName>()?, agent::host::parse_users(&cli.terminal_users));
    if !host.wg.is_real() {
        tracing::warn!("driver `fake`: the agent touches nothing on this machine. Never use this in production.");
    }
    let state = match cli.command {
        Command::Join { server, token, name, kind, exit } => {
            if agent::state::load(&cli.state_dir)?.is_some() {
                return Err(format!(
                    "already joined; remove {} to join again",
                    agent::state::path(&cli.state_dir).display()
                )
                .into());
            }
            let name = name.or_else(hostname).ok_or("no --name and no hostname")?;
            let opts =
                agent::JoinOptions { server, token, name, kind: kind.into(), addresses: agent::facts::addresses() };
            let state = agent::join(&opts, &host).await?;
            agent::state::save(&cli.state_dir, &state)?;
            tracing::info!(machine = %state.machine, "joined");
            agent::wait_for_hub(&host, agent::HUB_HANDSHAKE_WAIT).await?;
            if exit {
                return Ok(());
            }
            state
        }
        Command::Run => agent::state::load(&cli.state_dir)?.ok_or("not joined yet: run `intf-agent join` first")?,
    };
    let stop = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    agent::run(&state, &host, agent::HEARTBEAT, &agent::facts::addresses, stop).await?;
    Ok(())
}

/// This host's name, lowercased, as a machine name.
fn hostname() -> Option<String> {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map(|h| h.trim().split('.').next().unwrap_or_default().to_lowercase())
        .filter(|h| !h.is_empty())
}
