//! The delivery worker: claims due messages from the queue, sends them, and retries
//! failures with backoff (30 s, 1, 2, 4, 8 min) before giving up and showing the failure
//! on the channel. Claims are exclusive, so any number of workers can run.

use domain::{
    alerts::{Delivery, DeliveryEvent},
    store::{AlertStore, StoreResult},
    time::Timestamp,
};

use super::{channels::ChannelConfig, send};
use crate::state::App;

/// Tries before a message is given up.
pub const MAX_ATTEMPTS: i64 = 6;

/// How long a claim lasts: a sender that dies mid-send frees it after this.
const HOLD_SECS: i64 = 60;

/// Messages claimed per pass.
const BATCH: i64 = 20;

/// When to try again after attempt `n` (1-based) failed; `None` to give up.
pub fn retry_at(now: Timestamp, attempts: i64) -> Option<Timestamp> {
    (attempts < MAX_ATTEMPTS).then(|| Timestamp(now.0 + (30_i64 << (attempts - 1).clamp(0, 10)).min(3600)))
}

/// Run forever. Spawned by `serve`.
pub async fn run(app: App) {
    let mut every = tokio::time::interval(std::time::Duration::from_secs(2));
    loop {
        every.tick().await;
        if let Err(e) = pass(&app, Timestamp::now()).await {
            tracing::error!(error = %e, "alert deliveries");
        }
    }
}

/// One pass: claim, send, record. Returns how many were handled. Public for tests.
pub async fn pass(app: &App, now: Timestamp) -> StoreResult<usize> {
    let batch = app.store.claim_deliveries(now, HOLD_SECS, BATCH).await?;
    for d in &batch {
        let result = deliver(app, d).await;
        let now = Timestamp::now();
        match result {
            Ok(()) => app.store.delivery_sent(d.id, now).await?,
            Err(e) => {
                let retry = if d.event == DeliveryEvent::Test { None } else { retry_at(now, d.attempts) };
                tracing::warn!(delivery = %d.uuid, attempts = d.attempts, error = %e, gave_up = retry.is_none(), "alert delivery failed");
                app.store.delivery_failed(d.id, &e, retry, now).await?;
            }
        }
    }
    Ok(batch.len())
}

async fn deliver(app: &App, d: &Delivery) -> Result<(), String> {
    let (channel, deleted) =
        app.store.alert_channel_by_id(d.channel_id).await.map_err(|e| e.to_string())?.ok_or("channel not found")?;
    if deleted {
        return Err("the channel was removed".into());
    }
    let config = ChannelConfig::open(&channel.config, &*app.sealer)?;
    let id = d.uuid.to_string();
    let event = match d.event {
        DeliveryEvent::Opened => "opened",
        DeliveryEvent::Closed => "closed",
        DeliveryEvent::Test => "test",
    };
    let m = send::Message { title: &d.title, body: &d.body, link: d.link.as_deref(), event, id: &id };
    send::send(app, &config, &m).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_then_gives_up() {
        let at = |n| retry_at(Timestamp(0), n).map(|t| t.0);
        assert_eq!([at(1), at(2), at(3), at(5)], [Some(30), Some(60), Some(120), Some(480)]);
        assert_eq!(at(MAX_ATTEMPTS), None);
    }
}
