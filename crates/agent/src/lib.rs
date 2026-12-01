//! The intf agent: joins this machine to a pool, then keeps one WebSocket to the control
//! plane, applies the WireGuard config it is sent and reports a heartbeat.

pub mod facts;
pub mod firewall;
pub mod host;
pub mod logs;
pub mod metrics;
pub mod ping;
pub mod state;
pub mod terminal;
pub mod update;

use std::{collections::HashMap, future::Future, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};
use wg::{PrivateKey, WireGuard};

use crate::host::Mode;

pub use host::Host;
pub use state::State;

/// How often the agent reports in.
pub const HEARTBEAT: Duration = Duration::from_secs(15);

/// Wait between reconnects: doubles from 1 s, at most a minute.
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The control plane said no.
    #[error("{message}{}", hint.as_deref().map(|h| format!("\n{h}")).unwrap_or_default())]
    Refused {
        /// e.g. `token_expired`.
        code: String,
        /// Why.
        message: String,
        /// How to fix it.
        hint: Option<String>,
    },
    /// The server URL isn't usable.
    #[error("server URL: {0}")]
    Url(String),
    /// Couldn't talk to the server.
    #[error("connecting: {0}")]
    Connect(Box<tokio_tungstenite::tungstenite::Error>),
    /// The server said something unexpected.
    #[error("protocol: {0}")]
    Protocol(String),
    /// WireGuard failed.
    #[error("wireguard: {0}")]
    WireGuard(#[from] wg::Error),
    /// Reading or writing the state file.
    #[error("state file: {0}")]
    State(#[from] std::io::Error),
    /// The server removed this machine.
    #[error("the server removed this machine: {0}")]
    Removed(String),
    /// Joined, but WireGuard didn't come up. The state must still be saved: the server has
    /// the machine now, and the agent applies the config again on every connection.
    #[error("joined, but WireGuard didn't come up: {source}. The agent keeps trying once it runs.")]
    NotUp {
        /// What to save.
        state: Unsaved,
        /// Why.
        source: wg::Error,
    },
    /// Joined, but WireGuard never shook hands with the hub: this network drops the UDP.
    #[error(
        "UDP to the hub is blocked: no WireGuard handshake with {hub} in {}s. This network (or a firewall) \
         drops outgoing UDP to it. Try another network, e.g. a phone hotspot; the agent connects by itself \
         once UDP gets through.",
        after.as_secs()
    )]
    UdpBlocked {
        /// The hub's endpoint.
        hub: std::net::SocketAddr,
        /// How long it waited.
        after: Duration,
    },
}

/// A joined machine's state that still has to be saved. Debug hides it: it holds the
/// agent's credential and private key.
pub struct Unsaved(pub Box<State>);

impl std::fmt::Debug for Unsaved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unsaved([redacted])")
    }
}

/// How long a new machine waits for its first handshake with the hub.
pub const HUB_HANDSHAKE_WAIT: Duration = Duration::from_secs(25);

/// After joining: wait for a WireGuard handshake with the hub, so a network that drops UDP
/// fails the join with [`Error::UdpBlocked`] instead of silently. A machine with no peer to
/// dial (the hub itself) has nothing to wait for.
pub async fn wait_for_hub(host: &Host, within: Duration) -> Result<(), Error> {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        let peers = host.wg.status().await?;
        let Some(hub) = peers.iter().find_map(|p| p.endpoint) else { return Ok(()) };
        if peers.iter().any(|p| p.endpoint.is_some() && p.last_handshake.is_some()) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(Error::UdpBlocked { hub, after: within });
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

impl From<tokio_tungstenite::tungstenite::Error> for Error {
    fn from(e: tokio_tungstenite::tungstenite::Error) -> Self {
        Self::Connect(Box::new(e))
    }
}

/// `https://panel.example` → `wss://panel.example/agent/join`. Plain `http` only for
/// loopback (tests, local dev): the token and credential must never cross a network in
/// the clear.
pub fn ws_url(server: &str, path: &str) -> Result<String, Error> {
    let server = server.trim_end_matches('/');
    let (scheme, rest) = server.split_once("://").ok_or_else(|| Error::Url(format!("{server}: no scheme")))?;
    let host = rest.split(['/', ':']).next().unwrap_or_default();
    let ws = match scheme {
        "https" => "wss",
        "http" if matches!(host, "localhost" | "127.0.0.1" | "[") || rest.starts_with("[::1]") => "ws",
        "http" => return Err(Error::Url(format!("{server}: use https:// (plain http is only for localhost)"))),
        other => return Err(Error::Url(format!("{server}: unknown scheme {other}"))),
    };
    Ok(format!("{ws}://{rest}{path}"))
}

/// What the person running `join` chose.
#[derive(Debug, Clone)]
pub struct JoinOptions {
    /// Control plane, e.g. `https://panel.sam.dev`.
    pub server: String,
    /// The join token.
    pub token: String,
    /// Machine name.
    pub name: String,
    /// What it is.
    pub kind: proto::Kind,
    /// This machine's own addresses ([`facts::addresses`]): how the server tells a public
    /// IP from NAT.
    pub addresses: Vec<std::net::IpAddr>,
}

/// Lists this machine's addresses for each heartbeat; [`facts::addresses`] in production.
pub type Addresses = dyn Fn() -> Vec<std::net::IpAddr> + Send + Sync;

/// Join a pool: make a key, ask the server, apply the config, return the state to save.
pub async fn join(opts: &JoinOptions, host: &Host) -> Result<State, Error> {
    let key = PrivateKey::generate().map_err(|e| Error::Protocol(format!("random: {e}")))?;
    let request = proto::Join {
        protocol: proto::VERSION,
        agent_version: env!("CARGO_PKG_VERSION").to_owned(),
        token: opts.token.clone().into(),
        name: opts.name.clone(),
        kind: opts.kind,
        public_key: key.public().to_base64(),
        addresses: opts.addresses.clone(),
        facts: host.sampler().facts().await,
    };
    let (mut socket, _) = connect_async(ws_url(&opts.server, proto::JOIN_PATH)?).await?;
    socket.send(Message::text(json(&request)?)).await?;
    let reply = loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => break parse::<proto::JoinReply>(&text)?,
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(e.into()),
            None => return Err(Error::Protocol("the server closed without answering".into())),
        }
    };
    let _ = socket.close(None).await;
    match reply {
        proto::JoinReply::Refused { code, message, hint } => Err(Error::Refused { code, message, hint }),
        proto::JoinReply::Joined { machine, credential, config } => {
            let state =
                State { server: opts.server.clone(), machine, credential: credential.0, private_key: key.to_base64() };
            match host.wg.apply(&key, &config).await {
                Ok(()) => Ok(state),
                Err(source) => Err(Error::NotUp { state: Unsaved(Box::new(state)), source }),
            }
        }
    }
}

/// Stay connected until `stop` resolves or the server removes the machine. Reconnects with
/// backoff; every connection starts with a fresh config from the server.
pub async fn run(
    state: &State,
    host: &Host,
    heartbeat: Duration,
    addresses: &Addresses,
    stop: impl Future<Output = ()>,
) -> Result<(), Error> {
    let key = PrivateKey::from_base64(&state.private_key).map_err(|e| Error::Protocol(e.to_string()))?;
    // One sampler for the agent's life: CPU use compares with the previous sample, so a new
    // one per connection would report nothing after every reconnect.
    let mut sampler = host.sampler();
    tokio::pin!(stop);
    let mut backoff = Duration::from_secs(1);
    loop {
        tokio::select! {
            () = &mut stop => return Ok(()),
            result = session(state, &key, host, &mut sampler, heartbeat, addresses) => match result {
                Err(Error::Removed(reason)) => return Err(Error::Removed(reason)),
                Err(Error::Url(e)) => return Err(Error::Url(e)),
                Ok(()) => {
                    tracing::warn!("connection closed; reconnecting");
                    backoff = Duration::from_secs(1);
                }
                Err(e) => tracing::warn!(error = %e, wait = ?backoff, "connection lost; retrying"),
            },
        }
        tokio::select! {
            () = &mut stop => return Ok(()),
            () = tokio::time::sleep(jitter(backoff)) => {}
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

/// A WebSocket ping this often keeps proxies with a 60 s idle timeout (App Platform,
/// Caddy, load balancers) from cutting the connection, and proves the server is there.
const PING_EVERY: Duration = Duration::from_secs(20);

/// Nothing from the server for this long: the connection is dead even if TCP hasn't noticed.
const SILENCE: Duration = Duration::from_secs(60);

/// `wait` shortened by up to half, so agents that lost the same server don't all come back
/// in the same instant.
fn jitter(wait: Duration) -> Duration {
    // ponytail: clock nanos as the random source; spreading reconnects needs nothing better.
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    wait.mul_f64(1.0 - f64::from(nanos % 1000) / 2000.0)
}

/// One connection, until it drops.
async fn session(
    state: &State,
    key: &PrivateKey,
    host: &Host,
    sampler: &mut metrics::Sampler,
    heartbeat: Duration,
    addresses: &Addresses,
) -> Result<(), Error> {
    let mut request = ws_url(&state.server, proto::CONNECT_PATH)?.into_client_request()?;
    let bearer =
        HeaderValue::from_str(&format!("Bearer {}", state.credential)).map_err(|e| Error::Protocol(e.to_string()))?;
    request.headers_mut().insert("authorization", bearer);
    let (mut socket, _) = connect_async(request).await?;
    tracing::info!("connected");

    let hello = proto::AgentMessage::Hello {
        protocol: proto::VERSION,
        agent_version: host.version(),
        facts: sampler.facts().await,
        terminal_users: host.terminal_users.clone(),
    };
    socket.send(Message::text(json(&hello)?)).await?;

    // Pings and terminals answer through here while the loop keeps running.
    let (out, mut outbox) = mpsc::channel::<proto::AgentMessage>(64);
    let mut terminals: HashMap<uuid::Uuid, terminal::Handle> = HashMap::new();
    let mut beat = tokio::time::interval(heartbeat);
    let mut ship = tokio::time::interval(Duration::from_secs(1));
    let mut ping = tokio::time::interval(PING_EVERY);
    let mut heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = ping.tick() => {
                if heard.elapsed() > SILENCE {
                    return Err(Error::Protocol(format!("nothing from the server for {} s", SILENCE.as_secs())));
                }
                socket.send(Message::Ping(Vec::new().into())).await?;
            }
            _ = beat.tick() => {
                let peers = host.wg.status().await.unwrap_or_else(|e| {
                    tracing::warn!(error = %e, "reading WireGuard status");
                    Vec::new()
                });
                let metrics = Some(sampler.sample().await);
                let firewall = Some(host.firewall.status().await);
                let msg = proto::AgentMessage::Heartbeat { peers, addresses: addresses(), metrics, firewall };
                socket.send(Message::text(json(&msg)?)).await?;
            }
            _ = ship.tick() => {
                // One batch a second: a busy log can't crowd out heartbeats or terminals.
                if let Some(batches) = host.logs.take() {
                    socket.send(Message::text(json(&proto::AgentMessage::Logs { batches })?)).await?;
                }
            }
            Some(msg) = outbox.recv() => {
                if let proto::AgentMessage::TerminalClosed { session, .. } = &msg {
                    terminals.remove(session);
                }
                socket.send(Message::text(json(&msg)?)).await?;
            }
            incoming = socket.next() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    heard = tokio::time::Instant::now();
                    let msg = parse::<proto::ServerMessage>(&text)?;
                    if let Some(reason) = handle(msg, key, host, &out, &mut terminals, &state.server).await? {
                        return Err(Error::Removed(reason));
                    }
                }
                Some(Ok(Message::Close(_))) | None => return Ok(()),
                // Pongs (and anything else) prove the server is there.
                Some(Ok(_)) => heard = tokio::time::Instant::now(),
                Some(Err(e)) => return Err(e.into()),
            },
        }
    }
}

/// One message from the server. `Some(reason)` when the server said goodbye.
async fn handle(
    msg: proto::ServerMessage,
    key: &PrivateKey,
    host: &Host,
    out: &mpsc::Sender<proto::AgentMessage>,
    terminals: &mut HashMap<uuid::Uuid, terminal::Handle>,
    server: &str,
) -> Result<Option<String>, Error> {
    tracing::debug!(kind = msg.kind(), "server message");
    match msg {
        proto::ServerMessage::Config(config) => {
            host.wg.apply(key, &config).await?;
            // ponytail: the rules follow WireGuard by milliseconds (pf needs the utun name
            // WireGuard picks). Tightened rules on a live mesh only ever add peers late.
            if let Err(e) = host.firewall.apply(config.firewall.as_ref()).await {
                // Fail closed: no mesh until the rules are in force. The heartbeat reports
                // why, and the next config tries again.
                tracing::error!(error = %e, "firewall rules couldn't be applied; mesh down");
                let _ = host.wg.down().await;
                return Ok(None);
            }
            tracing::info!(
                peers = config.peers.len(),
                rules = config.firewall.as_ref().map(|f| f.allow.len()),
                "config applied"
            );
            // Reached the panel and working: a just-installed version stays.
            if !host.update_committed.swap(true, std::sync::atomic::Ordering::SeqCst)
                && host.mode == Mode::System
                && let Ok(exe) = std::env::current_exe()
            {
                update::commit(&exe);
            }
        }
        proto::ServerMessage::RestartAgent => host.restart_agent(),
        proto::ServerMessage::Update(offer) => match update::install(host, server, &offer).await {
            // Only the fake driver gets here: reconnect as the new version.
            Ok(()) => return Err(Error::Protocol(format!("updated to {}; reconnecting", offer.version))),
            Err(error) => {
                tracing::warn!(version = %offer.version, %error, "refused the update");
                let _ = out.send(proto::AgentMessage::UpdateFailed { version: offer.version, error }).await;
            }
        },
        proto::ServerMessage::Reboot => host.reboot().await,
        proto::ServerMessage::LogSources { sources } => {
            host.logs.apply(&sources);
        }
        proto::ServerMessage::Goodbye { reason } => {
            host.logs.stop();
            let _ = host.wg.down().await;
            let _ = host.firewall.apply(None).await;
            return Ok(Some(reason));
        }
        proto::ServerMessage::Ping { id, target, count } => {
            let (host, out) = (host.clone(), out.clone());
            tokio::spawn(async move {
                let replies = host.ping(target, count.clamp(1, 10)).await;
                let _ = out.send(proto::AgentMessage::PingResult { id, replies }).await;
            });
        }
        proto::ServerMessage::TerminalOpen { session, user, cols, rows } => {
            if host.may_open_terminal(&user) {
                tracing::info!(%session, %user, "terminal opened");
                terminals.insert(session, terminal::open(host.mode, session, &user, cols, rows, out.clone()));
            } else {
                tracing::warn!(%session, %user, "terminal refused: user not allowed on this machine");
                let reason = format!("{user} isn't allowed here; set INTF_TERMINAL_USERS on the machine");
                let _ = out.send(proto::AgentMessage::TerminalClosed { session, reason }).await;
            }
        }
        proto::ServerMessage::TerminalInput { session, data } => {
            if let (Some(t), Ok(bytes)) = (terminals.get(&session), STANDARD.decode(data.0)) {
                let _ = t.tx.send(terminal::Command::Input(bytes)).await;
            }
        }
        proto::ServerMessage::TerminalResize { session, cols, rows } => {
            if let Some(t) = terminals.get(&session) {
                let _ = t.tx.send(terminal::Command::Resize { cols, rows }).await;
            }
        }
        proto::ServerMessage::TerminalClose { session } => {
            terminals.remove(&session);
        }
    }
    Ok(None)
}

fn json<T: serde::Serialize>(value: &T) -> Result<String, Error> {
    serde_json::to_string(value).map_err(|e| Error::Protocol(e.to_string()))
}

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, Error> {
    serde_json::from_str(text).map_err(|e| Error::Protocol(format!("{e}: {text}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(
            ws_url("https://panel.sam.dev/", "/agent/join").ok().as_deref(),
            Some("wss://panel.sam.dev/agent/join")
        );
        assert_eq!(ws_url("http://127.0.0.1:3000", "/x").ok().as_deref(), Some("ws://127.0.0.1:3000/x"));
        assert_eq!(ws_url("http://localhost", "/x").ok().as_deref(), Some("ws://localhost/x"));
        assert!(ws_url("http://panel.sam.dev", "/x").is_err(), "no plain http over a network");
        assert!(ws_url("http://127.0.0.1.evil.com", "/x").is_err());
        assert!(ws_url("panel.sam.dev", "/x").is_err());
    }
}

#[cfg(test)]
mod jitter_tests {
    #[test]
    fn jitter_waits_between_half_and_all() {
        let wait = std::time::Duration::from_secs(8);
        for _ in 0..50 {
            let j = super::jitter(wait);
            assert!(j <= wait && j >= wait / 2, "{j:?}");
        }
    }
}

#[cfg(test)]
mod hub_wait_tests {
    use super::*;
    use wg::{Driver, DriverName, PrivateKey, WireGuard};

    async fn spoke() -> (Host, wg::fake::Fake) {
        let host = Host::new(DriverName::Fake, vec![]);
        let Driver::Fake(fake) = &host.wg else { unreachable!("asked for fake") };
        let hub = proto::Peer {
            public_key: "hub".into(),
            endpoint: Some("203.0.113.1:51820".parse().expect("addr")),
            allowed_ips: vec![],
            keepalive: Some(25),
        };
        let config = proto::Config {
            address: "10.80.0.2/24".parse().expect("net"),
            listen_port: 51820,
            forward: false,
            peers: vec![hub],
            firewall: None,
        };
        fake.apply(&PrivateKey::generate().expect("key"), &config).await.expect("apply");
        let fake = fake.clone();
        (host, fake)
    }

    #[tokio::test]
    async fn no_handshake_with_the_hub_is_udp_blocked() {
        let (host, fake) = spoke().await;
        let err = wait_for_hub(&host, Duration::ZERO).await.expect_err("no handshake");
        assert!(matches!(err, Error::UdpBlocked { .. }));
        assert!(err.to_string().starts_with("UDP to the hub is blocked"));

        fake.handshake(1);
        wait_for_hub(&host, Duration::ZERO).await.expect("handshake");
        // The hub itself has nobody to dial.
        wait_for_hub(&Host::new(DriverName::Fake, vec![]), Duration::ZERO).await.expect("hub");
    }
}
