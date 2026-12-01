//! What the agent and the control plane say to each other. JSON over a WebSocket:
//!
//! - **Join** (`/agent/join`): the agent sends one [`Join`], the server answers one
//!   [`JoinReply`] and closes. A join token goes in; a machine credential comes out.
//! - **Connect** (`/agent/connect`, `Authorization: Bearer <credential>`): the agent sends
//!   [`AgentMessage`]s (hello, then heartbeats); the server sends [`ServerMessage`]s
//!   (the WireGuard config it should have, whenever it changes).
//!
//! Serde only, so the agent stays small: no database, no web framework.

use std::net::{IpAddr, SocketAddr};

use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Bumped on breaking changes. The server refuses agents speaking an older one.
pub const VERSION: u32 = 1;

/// Path of the join WebSocket.
pub const JOIN_PATH: &str = "/agent/join";

/// Path of the long-lived WebSocket.
pub const CONNECT_PATH: &str = "/agent/connect";

/// What kind of computer the agent runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Any Linux box.
    Linux,
    /// A Mac.
    Mac,
    /// A Raspberry Pi.
    RaspberryPi,
}

/// Hardware and OS, as the agent sees them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// `x86_64`, `aarch64`, `armv7`.
    pub arch: Option<String>,
    /// e.g. "Debian GNU/Linux 12 (bookworm)".
    pub os: Option<String>,
    /// Kernel release.
    pub kernel: Option<String>,
    /// Logical CPUs.
    pub cpu_cores: Option<u32>,
    /// Total memory.
    pub memory_bytes: Option<u64>,
    /// Total disk of the root filesystem.
    pub disk_bytes: Option<u64>,
    /// When the machine booted, unix seconds.
    #[serde(default)]
    pub booted_at: Option<i64>,
}

/// The first and only message on `/agent/join`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Join {
    /// [`VERSION`] of the agent.
    pub protocol: u32,
    /// The agent's release, e.g. `0.1.0`.
    pub agent_version: String,
    /// The join token, `join_…`.
    pub token: Secret,
    /// Machine name; also its mesh hostname.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// WireGuard public key, base64. The private key never leaves the machine.
    pub public_key: String,
    /// Addresses on the machine's own interfaces. If the server sees the connection
    /// come from one of these, the machine has a public IP (no NAT in between).
    pub addresses: Vec<IpAddr>,
    /// Hardware and OS.
    pub facts: Facts,
}

/// The server's answer on `/agent/join`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JoinReply {
    /// In. Keep `credential` secret: it is how this machine connects from now on.
    Joined {
        /// The machine's public id.
        machine: Uuid,
        /// For `Authorization: Bearer` on `/agent/connect`. Shown once.
        credential: Secret,
        /// The WireGuard config to apply now.
        config: Config,
    },
    /// Not in.
    Refused {
        /// Machine-readable reason, e.g. `token_expired`.
        code: String,
        /// For people.
        message: String,
        /// How to fix it.
        hint: Option<String>,
    },
}

/// The WireGuard interface the machine should have. Sent whole every time: applying it
/// twice is harmless.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// The machine's mesh address with the pool's prefix, e.g. `10.80.1.3/24`.
    pub address: IpNet,
    /// UDP port to listen on; 0 for any free port (machines that only dial out, so a port
    /// another program holds, like OrbStack forwarding a VM's 51820, can't get in the way).
    pub listen_port: u16,
    /// The hub forwards traffic between machines, so it needs IP forwarding.
    pub forward: bool,
    /// Who to talk to.
    pub peers: Vec<Peer>,
    /// What the machine accepts over the mesh. `None`: everything (allow-all pools), and
    /// the agent removes its firewall tables.
    #[serde(default)]
    pub firewall: Option<Firewall>,
}

/// Inbound traffic a machine accepts on its mesh interface. Everything else coming in is
/// dropped and counted; replies to its own connections always get back in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Firewall {
    /// Names this set of rules; the agent reports which one it applied.
    pub version: u64,
    /// What gets through.
    pub allow: Vec<Allow>,
}

/// One kind of traffic from one machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allow {
    /// The sender's mesh address.
    pub from: IpAddr,
    /// Over what.
    pub protocol: Protocol,
    /// Destination port ranges, inclusive; empty = all. Only for TCP and UDP.
    pub ports: Vec<(u16, u16)>,
}

/// A protocol a firewall rule names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
    /// ICMP (ping).
    Icmp,
    /// Everything.
    Any,
}

/// What the agent last did with its firewall.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallStatus {
    /// The [`Firewall::version`] in force; `None` when no rules are (allow-all).
    pub applied: Option<u64>,
    /// Why the last rules couldn't be applied; the mesh is down until they are.
    pub error: Option<String>,
    /// Packets dropped for no rule since the agent started.
    pub dropped: u64,
}

/// One WireGuard peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    /// Base64 public key.
    pub public_key: String,
    /// Where to reach it; `None` for peers that connect to us.
    pub endpoint: Option<SocketAddr>,
    /// Addresses routed to it: the whole pool for the hub, one /32 for a spoke.
    pub allowed_ips: Vec<IpNet>,
    /// Keepalive seconds, so NAT mappings stay open.
    pub keepalive: Option<u16>,
}

/// Agent to server on `/agent/connect`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentMessage {
    /// First message after connecting.
    Hello {
        /// [`VERSION`].
        protocol: u32,
        /// The agent's release.
        agent_version: String,
        /// Hardware and OS.
        facts: Facts,
        /// Unix users this machine allows terminals for (`INTF_TERMINAL_USERS`). Empty:
        /// terminals are off here.
        terminal_users: Vec<String>,
    },
    /// Every few seconds: proof of life and what WireGuard sees.
    Heartbeat {
        /// Per peer: last handshake and traffic.
        peers: Vec<PeerStatus>,
        /// Addresses on the machine's own interfaces.
        addresses: Vec<IpAddr>,
        /// Load right now; `None` where the agent can't read it.
        metrics: Option<Metrics>,
        /// The firewall; `None` from agents that predate access rules.
        #[serde(default)]
        firewall: Option<FirewallStatus>,
    },
    /// The answer to a [`ServerMessage::Ping`].
    PingResult {
        /// The request's id.
        id: u64,
        /// One entry per packet sent: round trip in ms, `None` if no reply.
        replies: Vec<Option<f64>>,
    },
    /// Terminal output.
    TerminalOutput {
        /// The session.
        session: Uuid,
        /// Raw bytes, base64 (JSON can't carry them).
        data: Secret,
    },
    /// The shell ended, or couldn't start.
    TerminalClosed {
        /// The session.
        session: Uuid,
        /// Why, for the person.
        reason: String,
    },
    /// An offered update couldn't be installed; the agent carries on as it was.
    UpdateFailed {
        /// The version offered.
        version: String,
        /// Why.
        error: String,
    },
    /// Log lines, at most [`MAX_LOG_BATCH`] in one message.
    Logs {
        /// Per source.
        batches: Vec<LogBatch>,
    },
}

/// Most lines in one [`AgentMessage::Logs`].
pub const MAX_LOG_BATCH: usize = 500;

/// Load on the machine, sampled at a heartbeat.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    /// CPU busy since the last sample, 0-100.
    pub cpu_pct: Option<f64>,
    /// One-minute load average.
    pub load_1m: Option<f64>,
    /// Memory in use.
    pub mem_used_bytes: Option<u64>,
    /// Root filesystem in use.
    pub disk_used_bytes: Option<u64>,
    /// CPU temperature.
    pub temp_c: Option<f64>,
    /// Swap in use.
    #[serde(default)]
    pub swap_used_bytes: Option<u64>,
    /// Bytes received on the machine's network interfaces (not loopback or the mesh)
    /// since the previous sample.
    #[serde(default)]
    pub net_rx_bytes: Option<u64>,
    /// Bytes sent, the same way.
    #[serde(default)]
    pub net_tx_bytes: Option<u64>,
}

/// What WireGuard knows about one peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerStatus {
    /// Base64 public key.
    pub public_key: String,
    /// Where it was last seen.
    pub endpoint: Option<SocketAddr>,
    /// Unix seconds of the last handshake; `None` if never.
    pub last_handshake: Option<i64>,
    /// Bytes received from it.
    pub rx_bytes: u64,
    /// Bytes sent to it.
    pub tx_bytes: u64,
}

/// Server to agent on `/agent/connect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Apply this config.
    Config(Config),
    /// The server is closing the connection and the agent should not reconnect: the
    /// machine was removed, or the credential replaced.
    Goodbye {
        /// Why, for the agent's log.
        reason: String,
    },
    /// Ping `target` over the mesh, `count` times, and answer with a `PingResult`.
    Ping {
        /// Echoed back in the result.
        id: u64,
        /// A mesh address.
        target: IpAddr,
        /// Packets to send, 1-10.
        count: u8,
    },
    /// Start a shell for `user` in a pseudo-terminal. Only users the machine allows.
    TerminalOpen {
        /// Names the session in later messages.
        session: Uuid,
        /// Unix user to run as.
        user: String,
        /// Size.
        cols: u16,
        /// Size.
        rows: u16,
    },
    /// Keystrokes for a session.
    TerminalInput {
        /// The session.
        session: Uuid,
        /// Raw bytes, base64.
        data: Secret,
    },
    /// The browser window changed size.
    TerminalResize {
        /// The session.
        session: Uuid,
        /// Size.
        cols: u16,
        /// Size.
        rows: u16,
    },
    /// End a session.
    TerminalClose {
        /// The session.
        session: Uuid,
    },
    /// Restart the agent (the service manager starts it again). The mesh stays up.
    RestartAgent,
    /// Install this release and restart into it.
    Update(UpdateOffer),
    /// Reboot the machine.
    Reboot,
    /// The logs to ship, replacing the previous list. Sent after the first config and
    /// whenever the list changes.
    LogSources {
        /// Every source the machine should tail.
        sources: Vec<LogSource>,
    },
}

/// A release for the agent to install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateOffer {
    /// Its version.
    pub version: String,
    /// Where to download the binary, on the panel, e.g. `/agent/linux-arm64/intf-agent`.
    pub path: String,
    /// SHA-256 of the binary, hex.
    pub sha256: String,
    /// ed25519 signature over that digest, base64.
    pub signature: String,
}

/// A log to tail.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LogSource {
    /// The panel's id for it; lines come back tagged with it.
    pub id: u64,
    /// A journald unit or a file.
    pub kind: LogKind,
    /// `nginx.service`, or an absolute path.
    pub target: String,
}

/// Where a log lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogKind {
    /// A systemd unit's journal.
    JournaldUnit,
    /// A text file.
    File,
}

/// How serious a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    /// Debug.
    Debug,
    /// Info.
    Info,
    /// Notice.
    Notice,
    /// Warning.
    Warning,
    /// Error.
    Error,
    /// Critical and worse.
    Critical,
}

/// One log line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// When it was logged, unix seconds.
    pub at: i64,
    /// How serious.
    pub level: LogLevel,
    /// The text, at most [`MAX_LOG_LINE`] bytes.
    pub message: String,
}

/// Lines from one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogBatch {
    /// [`LogSource::id`].
    pub source: u64,
    /// Oldest first.
    pub lines: Vec<LogEntry>,
    /// Lines the agent dropped since its last batch (it fell behind, or its spool was full).
    pub dropped: u64,
    /// Why it can't read the source; `None` when it reads fine.
    pub error: Option<String>,
}

/// Longest log line kept, in bytes; longer ones are cut.
pub const MAX_LOG_LINE: usize = 4096;

/// A systemd unit name: letters, digits and `@._:-\\`, not starting with `-`, so it can't
/// be read as an option. Checked by the panel and again by the agent.
pub fn is_unit_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('-')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "@._:-\\".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_tagged_json() {
        let hb = AgentMessage::Heartbeat {
            peers: vec![],
            addresses: vec!["10.0.0.2".parse().expect("ip")],
            metrics: None,
            firewall: Some(FirewallStatus::default()),
        };
        let json = serde_json::to_value(&hb).expect("json");
        assert_eq!(json["type"], "heartbeat");
        assert_eq!(serde_json::from_value::<AgentMessage>(json).expect("back"), hb);

        let refused = JoinReply::Refused { code: "token_expired".into(), message: "m".into(), hint: None };
        assert_eq!(serde_json::to_value(&refused).expect("json")["type"], "refused");

        let cfg = ServerMessage::Config(Config {
            address: "10.80.1.3/24".parse().expect("net"),
            listen_port: 51820,
            forward: false,
            peers: vec![],
            firewall: None,
        });
        let json = serde_json::to_string(&cfg).expect("json");
        assert!(json.contains(r#""type":"config""#) && json.contains(r#""address":"10.80.1.3/24""#), "{json}");

        // An older panel's config, without a firewall: allow-all.
        let old = r#"{"type":"config","address":"10.80.1.3/24","listen_port":0,"forward":false,"peers":[]}"#;
        assert!(matches!(serde_json::from_str(old), Ok(ServerMessage::Config(Config { firewall: None, .. }))));
    }
}

impl AgentMessage {
    /// The message's `type`, for traces.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Hello { .. } => "hello",
            Self::Heartbeat { .. } => "heartbeat",
            Self::PingResult { .. } => "ping_result",
            Self::TerminalOutput { .. } => "terminal_output",
            Self::TerminalClosed { .. } => "terminal_closed",
            Self::Logs { .. } => "logs",
            Self::UpdateFailed { .. } => "update_failed",
        }
    }
}

impl ServerMessage {
    /// The message's `type`, for traces.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Config(_) => "config",
            Self::Goodbye { .. } => "goodbye",
            Self::Ping { .. } => "ping",
            Self::TerminalOpen { .. } => "terminal_open",
            Self::TerminalInput { .. } => "terminal_input",
            Self::TerminalResize { .. } => "terminal_resize",
            Self::TerminalClose { .. } => "terminal_close",
            Self::LogSources { .. } => "log_sources",
            Self::RestartAgent => "restart_agent",
            Self::Update(_) => "agent_update",
            Self::Reboot => "reboot",
        }
    }
}

/// A value that must never reach a log: join tokens, agent credentials, terminal keystrokes
/// and output. Serializes as the plain string; `Debug` prints `[redacted]`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

impl From<String> for Secret {
    fn from(s: String) -> Self {
        Self(s)
    }
}

#[cfg(test)]
mod secret_tests {
    #[test]
    fn debug_hides_the_value_and_serde_keeps_it() {
        let s = super::Secret("join_abc".into());
        assert_eq!(format!("{s:?}"), "[redacted]");
        assert_eq!(serde_json::to_string(&s).expect("json"), "\"join_abc\"");
    }
}
