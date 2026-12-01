//! The bus: messages to whoever holds a socket, without knowing where it is. An agent's
//! socket listens on its machine's topic; a terminal's browser socket on the session's.
//! Senders publish and never touch another connection's task.
//!
//! One implementation for now, in-process, because the panel runs as one instance. Several
//! instances would add one over Postgres `LISTEN/NOTIFY`, and it must pass [`contract`].
//! Messages are plain serde data so they can cross a process boundary unchanged.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

/// Messages a subscriber may fall behind by. One that falls further is closed, never
/// silently skipped: an agent reconnects and gets its whole config again, a terminal ends.
pub const QUEUE: usize = 256;

/// Where a message goes. Raw row ids: they never leave the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Topic {
    /// The socket of a machine's agent (machine id), wherever it is connected.
    Agent(i64),
    /// The browser socket of a terminal session.
    Terminal(uuid::Uuid),
}

/// What travels on the bus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Message {
    /// For the agent to send down its socket.
    ToAgent(proto::ServerMessage),
    /// A newer connection (its id) took over the machine: any other one closes.
    Replaced {
        /// The new connection's id.
        connection: i64,
    },
    /// Terminal output bytes.
    TerminalOutput(Vec<u8>),
    /// The shell ended, and why.
    TerminalClosed(String),
}

/// The bus could not be reached. In-process, never.
#[derive(Debug, thiserror::Error)]
#[error("bus: {0}")]
pub struct BusError(pub String);

/// Publish and subscribe by topic.
pub trait Bus: Clone + Send + Sync + 'static {
    /// Deliver `msg` to every current subscriber of `topic`, in publish order. Nobody
    /// listening: it's dropped.
    fn publish(&self, topic: Topic, msg: Message) -> impl Future<Output = Result<(), BusError>> + Send;

    /// Receive what is published to `topic` from now on, until the subscription is dropped.
    fn subscribe(&self, topic: Topic) -> impl Future<Output = Result<Subscription, BusError>> + Send;
}

/// Messages for one topic. Dropping it unsubscribes.
pub struct Subscription {
    rx: mpsc::Receiver<Message>,
    _unsubscribe: Box<dyn Send + Sync>,
}

impl Subscription {
    /// A subscription reading `rx`; `unsubscribe` is dropped with it.
    pub fn new(rx: mpsc::Receiver<Message>, unsubscribe: Box<dyn Send + Sync>) -> Self {
        Self { rx, _unsubscribe: unsubscribe }
    }

    /// The next message. `None`: closed, because this subscriber fell more than [`QUEUE`]
    /// behind or the bus went away.
    pub async fn recv(&mut self) -> Option<Message> {
        self.rx.recv().await
    }
}

type Subscribers = Arc<Mutex<HashMap<Topic, Vec<(u64, mpsc::Sender<Message>)>>>>;

/// The bus inside this process.
#[derive(Clone, Default)]
pub struct LocalBus {
    subs: Subscribers,
    next: Arc<AtomicU64>,
}

struct Unsubscribe {
    subs: Subscribers,
    topic: Topic,
    id: u64,
}

impl Drop for Unsubscribe {
    fn drop(&mut self) {
        let mut subs = self.subs.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(list) = subs.get_mut(&self.topic) {
            list.retain(|(id, _)| *id != self.id);
            if list.is_empty() {
                subs.remove(&self.topic);
            }
        }
    }
}

impl Bus for LocalBus {
    async fn publish(&self, topic: Topic, msg: Message) -> Result<(), BusError> {
        let mut subs = self.subs.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(list) = subs.get_mut(&topic) {
            // A full or closed queue loses its sender, so that subscriber sees the end.
            list.retain(|(_, tx)| tx.try_send(msg.clone()).is_ok());
        }
        Ok(())
    }

    async fn subscribe(&self, topic: Topic) -> Result<Subscription, BusError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(QUEUE);
        self.subs.lock().unwrap_or_else(PoisonError::into_inner).entry(topic).or_default().push((id, tx));
        Ok(Subscription::new(rx, Box::new(Unsubscribe { subs: self.subs.clone(), topic, id })))
    }
}

/// What every [`Bus`] must do. A new implementation runs this in its tests.
pub mod contract {
    use std::time::Duration;

    use super::{Bus, Message, QUEUE, Subscription, Topic};

    async fn next(sub: &mut Subscription) -> Option<Message> {
        tokio::time::timeout(Duration::from_secs(5), sub.recv()).await.expect("a message or the end within 5 s")
    }

    async fn nothing(sub: &mut Subscription) {
        let got = tokio::time::timeout(Duration::from_millis(100), sub.recv()).await;
        assert!(got.is_err(), "expected nothing, got {got:?}");
    }

    fn out(n: usize) -> Message {
        Message::TerminalOutput(n.to_le_bytes().to_vec())
    }

    /// Delivery in order to every subscriber of a topic and only that topic, unsubscribe on
    /// drop, and a subscriber that falls behind is closed rather than skipped.
    ///
    /// # Panics
    /// When `bus` breaks the contract.
    pub async fn run<B: Bus>(bus: B) {
        let a = Topic::Agent(1);
        let b = Topic::Terminal(uuid::Uuid::now_v7());
        bus.publish(a, out(0)).await.expect("publishing to nobody is fine");

        let mut a1 = bus.subscribe(a).await.expect("subscribe");
        let mut a2 = bus.subscribe(a).await.expect("subscribe");
        let mut b1 = bus.subscribe(b).await.expect("subscribe");
        for n in 1..=3 {
            bus.publish(a, out(n)).await.expect("publish");
        }
        for sub in [&mut a1, &mut a2] {
            for n in 1..=3 {
                assert_eq!(next(sub).await, Some(out(n)), "every subscriber, in order");
            }
        }
        nothing(&mut b1).await;

        drop(a2);
        bus.publish(a, out(4)).await.expect("publish after an unsubscribe");
        assert_eq!(next(&mut a1).await, Some(out(4)));

        // Nobody reads b1: past QUEUE it ends, after the messages it did keep.
        for n in 0..=QUEUE {
            bus.publish(b, out(n)).await.expect("publish");
        }
        let mut kept = 0;
        while let Some(msg) = next(&mut b1).await {
            assert_eq!(msg, out(kept), "kept messages stay in order");
            kept += 1;
        }
        assert!(kept <= QUEUE, "a slow subscriber is closed, not buffered forever");
        bus.publish(a, out(5)).await.expect("publish");
        assert_eq!(next(&mut a1).await, Some(out(5)), "one slow subscriber doesn't hold up another");
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn local_bus_passes_the_contract() {
        super::contract::run(super::LocalBus::default()).await;
    }
}
