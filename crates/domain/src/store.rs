//! Store traits: the seam between the app and its database. `store` implements them on
//! SQLite. Every method takes `now` instead of reading a clock, so tests control time.
//!
//! Lookups by public uuid are always scoped to their parent (team or pool): a uuid from
//! another team must not reach the row, even if someone guesses or leaks it.

use std::future::Future;

use crate::{
    access::{AccessMode, AccessRule, FirewallState, RuleSpec},
    activity::{ActivityEvent, NewActivity},
    alerts::{
        AlertChannel, AlertKind, AlertRule, Delivery, NewDelivery, NewNotification, Notification, RuleDefaults,
        RuleSettings,
    },
    ids::{
        AccessRuleId, AccessRuleUuid, ActivityEventId, AgentConnectionId, AlertChannelId, AlertChannelUuid,
        AlertDeliveryId, AlertRuleId, JoinAttemptId, JoinTokenId, JoinTokenUuid, MachineId, MachineUuid,
        NotificationUuid, PingRunId, PoolId, PoolUuid, TeamId, TerminalSessionId, TerminalSessionUuid, UserId,
    },
    join::{JoinAttempt, JoinError, JoinErrorKind, JoinToken, NewJoinToken, StepState},
    machines::{Machine, MachineEdit, MachineFacts, MachineStatus, MachineWithPresence, NewMachine, PresenceUpdate},
    mesh::{
        DisconnectReason, LinkPath, MachineMetric, MachinePair, MeshLink, PingRun, TerminalEndReason, TerminalSession,
    },
    pools::{NewPool, Pool, PoolSettings, PoolSummary},
    time::Timestamp,
    types::{AgentVersion, Bytes, Cidr, IpAddress, Label, MachineName, Millis, TokenHash},
};

/// Why a store call failed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// No such row (or it belongs to someone else, or is soft-deleted).
    #[error("not found")]
    NotFound,
    /// A uniqueness rule refused it; the field says which, e.g. `slug`.
    #[error("{0} is already taken")]
    Taken(&'static str),
    /// Refused while something still depends on it, e.g. a pool with machines.
    #[error("still in use: {0}")]
    InUse(&'static str),
    /// No free pool slice left in the team's range.
    #[error("no free network left in the team's range")]
    RangeFull,
    /// No free address left in the pool.
    #[error("no free address left in the pool")]
    PoolFull,
    /// A row in the database doesn't parse (bad JSON, unknown enum value).
    #[error("corrupt row: {0}")]
    Corrupt(String),
    /// The database itself failed.
    #[error("database: {0}")]
    Db(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Result of a store call.
pub type StoreResult<T> = Result<T, StoreError>;

/// Team and user data intf reads next to the toolkit's tables.
pub trait TeamStore {
    /// The range a team's pools are carved from.
    fn mesh_range(&self, team: TeamId) -> impl Future<Output = StoreResult<Cidr>> + Send;

    /// The team a user is working in, if they picked one.
    fn current_team(&self, user: UserId) -> impl Future<Output = StoreResult<Option<TeamId>>> + Send;

    /// What to call a user in logs: their name, else their email.
    fn display_name(&self, user: UserId) -> impl Future<Output = StoreResult<Option<String>>> + Send;

    /// The database answers (for readiness checks).
    fn ping(&self) -> impl Future<Output = StoreResult<()>> + Send;
}

/// Pools.
pub trait PoolStore {
    /// Create a pool with its network: the first free slice of the team's range, or one
    /// picked (refused with `Taken("mesh_cidr")` if it overlaps a live pool). Atomic: two
    /// pools created at once never get overlapping networks.
    fn create_pool(&self, new: NewPool, now: Timestamp) -> impl Future<Output = StoreResult<Pool>> + Send;

    /// A live pool of `team`.
    fn pool(&self, team: TeamId, uuid: PoolUuid) -> impl Future<Output = StoreResult<Pool>> + Send;

    /// A live pool by its public id, whoever's it is. Only for resolving `{pool}` in a
    /// path, after which the caller checks the user belongs to its team.
    fn find_pool(&self, uuid: PoolUuid) -> impl Future<Output = StoreResult<Option<Pool>>> + Send;

    /// A live pool by internal id (e.g. a join token's pool).
    fn pool_by_id(&self, pool: PoolId) -> impl Future<Output = StoreResult<Option<Pool>>> + Send;

    /// Every live pool of every team, for background jobs.
    fn live_pools(&self) -> impl Future<Output = StoreResult<Vec<Pool>>> + Send;

    /// The team's live pools with machine counts, by name.
    fn pools(&self, team: TeamId) -> impl Future<Output = StoreResult<Vec<PoolSummary>>> + Send;

    /// Change a live pool's settings.
    fn update_pool(&self, pool: PoolId, settings: PoolSettings) -> impl Future<Output = StoreResult<()>> + Send;

    /// Soft-delete a pool. Refused while it still has machines.
    fn delete_pool(&self, pool: PoolId, now: Timestamp) -> impl Future<Output = StoreResult<()>> + Send;

    /// Make `machine` (which must be in the pool) the hub, or clear it with `None`.
    fn set_hub(&self, pool: PoolId, machine: Option<MachineId>) -> impl Future<Output = StoreResult<()>> + Send;
}

/// Machines, their presence, facts and labels.
pub trait MachineStore {
    /// Add a machine with the first free address in the pool, an empty presence row and
    /// its labels, in one transaction.
    fn add_machine(&self, new: NewMachine, now: Timestamp) -> impl Future<Output = StoreResult<Machine>> + Send;

    /// A machine of `pool` that isn't removed.
    fn machine(&self, pool: PoolId, uuid: MachineUuid) -> impl Future<Output = StoreResult<Machine>> + Send;

    /// The pool's machines that aren't removed, with presence, by name.
    fn machines(&self, pool: PoolId) -> impl Future<Output = StoreResult<Vec<MachineWithPresence>>> + Send;

    /// The mesh IPs in use in a pool.
    fn mesh_ips(&self, pool: PoolId) -> impl Future<Output = StoreResult<Vec<IpAddress>>> + Send;

    /// Set the lifecycle state. `joined_at` is set the first time it goes online.
    fn set_status(
        &self,
        machine: MachineId,
        status: MachineStatus,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// Remove a machine: frees its name and address. Clears it as hub.
    fn remove_machine(&self, machine: MachineId, now: Timestamp) -> impl Future<Output = StoreResult<()>> + Send;

    /// Heartbeat. Touches only `machine_presence`.
    fn record_presence(
        &self,
        machine: MachineId,
        update: PresenceUpdate,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// Online machines with no heartbeat since `cutoff`: marks them offline and returns them.
    fn mark_stale_offline(
        &self,
        cutoff: Timestamp,
    ) -> impl Future<Output = StoreResult<Vec<(MachineId, PoolId)>>> + Send;

    /// Replace what the agent last reported.
    fn save_facts(&self, facts: MachineFacts) -> impl Future<Output = StoreResult<()>> + Send;

    /// A machine (not removed) by public id, whoever's it is. Only for resolving `{machine}`,
    /// after which the caller checks it is in the pool the user may open.
    fn find_machine(&self, uuid: MachineUuid) -> impl Future<Output = StoreResult<Option<Machine>>> + Send;

    /// Change name, note, location and labels. A taken name is `Taken("name")`.
    fn edit_machine(&self, machine: MachineId, edit: MachineEdit) -> impl Future<Output = StoreResult<()>> + Send;

    /// The pool's machine labels, by machine.
    fn labels(&self, pool: PoolId) -> impl Future<Output = StoreResult<Vec<(MachineId, Label)>>> + Send;

    /// Store the hash of the machine's agent credential, replacing any older one.
    fn set_agent_secret(&self, machine: MachineId, hash: &TokenHash) -> impl Future<Output = StoreResult<()>> + Send;

    /// The machine (not removed) whose agent credential hashes to `hash`.
    fn machine_by_agent_secret(&self, hash: &TokenHash) -> impl Future<Output = StoreResult<Option<Machine>>> + Send;

    /// What the agent last reported, if anything.
    fn facts(&self, machine: MachineId) -> impl Future<Output = StoreResult<Option<MachineFacts>>> + Send;

    /// The pool a machine belongs to (removed machines too).
    fn pool_of(&self, machine: MachineId) -> impl Future<Output = StoreResult<Option<PoolId>>> + Send;
}

/// Join tokens.
pub trait JoinTokenStore {
    /// Save a new token.
    fn create_join_token(
        &self,
        new: NewJoinToken,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<JoinToken>> + Send;

    /// The token with this hash, without spending a use: to check a join request before
    /// committing to it. Tokens of deleted pools aren't found.
    fn find_join_token(&self, hash: &TokenHash) -> impl Future<Output = StoreResult<Option<JoinToken>>> + Send;

    /// A token's public id from its row id.
    fn join_token_uuid(&self, token: JoinTokenId) -> impl Future<Output = StoreResult<Option<JoinTokenUuid>>> + Send;

    /// A token by public id (any pool): for naming it in the activity feed.
    fn find_join_token_by_uuid(
        &self,
        uuid: JoinTokenUuid,
    ) -> impl Future<Output = StoreResult<Option<JoinToken>>> + Send;

    /// Replace the labels a token gives the machines that join with it.
    fn set_token_labels(
        &self,
        token: crate::ids::JoinTokenId,
        labels: &[Label],
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// The pool's tokens, newest first.
    fn join_tokens(&self, pool: PoolId) -> impl Future<Output = StoreResult<Vec<JoinToken>>> + Send;

    /// Spend one use of the token with this hash. Atomic: a single-use token used by two
    /// machines at once succeeds for exactly one. `Ok(Err(..))` says why it was refused.
    fn use_join_token(
        &self,
        hash: &TokenHash,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<Result<JoinToken, JoinErrorKind>>> + Send;

    /// The first machine that joined with each of the pool's tokens, with when it joined.
    fn token_machines(
        &self,
        pool: PoolId,
    ) -> impl Future<Output = StoreResult<Vec<(JoinTokenId, MachineUuid, MachineName, Timestamp)>>> + Send;

    /// Revoke a token of `pool`. Revoking twice keeps the first time.
    fn revoke_join_token(
        &self,
        pool: PoolId,
        uuid: JoinTokenUuid,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;
}

/// Join attempts.
pub trait JoinAttemptStore {
    /// The token's most recent attempt.
    fn token_attempt(
        &self,
        token: crate::ids::JoinTokenId,
    ) -> impl Future<Output = StoreResult<Option<JoinAttempt>>> + Send;

    /// An attempt by public id.
    fn attempt(
        &self,
        uuid: crate::ids::JoinAttemptUuid,
    ) -> impl Future<Output = StoreResult<Option<JoinAttempt>>> + Send;

    /// Start an attempt with all steps pending.
    fn start_attempt(
        &self,
        token: crate::ids::JoinTokenId,
        source_ip: Option<IpAddress>,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<JoinAttempt>> + Send;

    /// The machine's most recent attempt.
    fn latest_attempt(&self, machine: MachineId) -> impl Future<Output = StoreResult<Option<JoinAttempt>>> + Send;

    /// Attempts still waiting for their handshake that started before `cutoff`.
    fn stalled_attempts(&self, cutoff: Timestamp) -> impl Future<Output = StoreResult<Vec<JoinAttempt>>> + Send;

    /// Fail a stalled attempt, once: `false` when it already has an error (another
    /// instance, during a rolling deploy, got there first). Only the caller that gets
    /// `true` records the failure.
    fn fail_attempt(
        &self,
        attempt: JoinAttemptId,
        steps: &[StepState],
        error: &JoinError,
    ) -> impl Future<Output = StoreResult<bool>> + Send;

    /// Save the attempt's progress.
    fn update_attempt(
        &self,
        attempt: JoinAttemptId,
        machine: Option<MachineId>,
        steps: &[StepState],
        error: Option<&JoinError>,
    ) -> impl Future<Output = StoreResult<()>> + Send;
}

/// Agent connections: one row per long-lived connection, for history and diagnosis.
pub trait AgentConnectionStore {
    /// A connection opened.
    fn open_connection(
        &self,
        machine: MachineId,
        agent_version: Option<AgentVersion>,
        remote_addr: Option<IpAddress>,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<AgentConnectionId>> + Send;

    /// A connection closed.
    fn close_connection(
        &self,
        connection: AgentConnectionId,
        reason: DisconnectReason,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// Whether `machine` has a connection open: its agent can be sent messages.
    fn is_connected(&self, machine: MachineId) -> impl Future<Output = StoreResult<bool>> + Send;

    /// Close every connection still open: at server start, they died with the old process.
    fn close_all_connections(&self, now: Timestamp) -> impl Future<Output = StoreResult<u64>> + Send;
}

/// Links between machines, kept up to date from heartbeats.
pub trait MeshLinkStore {
    /// Insert or update the link for `pair`.
    #[allow(clippy::too_many_arguments)]
    fn upsert_link(
        &self,
        pool: PoolId,
        pair: MachinePair,
        path: LinkPath,
        last_handshake_at: Option<Timestamp>,
        rx: Bytes,
        tx: Bytes,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// Record a measured round trip on the link.
    fn set_latency(&self, pair: MachinePair, ms: Millis) -> impl Future<Output = StoreResult<()>> + Send;

    /// The pool's links.
    fn links(&self, pool: PoolId) -> impl Future<Output = StoreResult<Vec<MeshLink>>> + Send;
}

/// Health samples.
pub trait MetricsStore {
    /// Keep one sample. A second sample for the same machine and second is ignored.
    fn record_metric(&self, metric: MachineMetric) -> impl Future<Output = StoreResult<()>> + Send;

    /// A machine's samples since `since`, oldest first.
    fn metrics(
        &self,
        machine: MachineId,
        since: Timestamp,
    ) -> impl Future<Output = StoreResult<Vec<MachineMetric>>> + Send;

    /// Delete samples older than `before`; returns how many.
    fn prune_metrics(&self, before: Timestamp) -> impl Future<Output = StoreResult<u64>> + Send;

    /// (Re)compute every machine's `size` rollups for buckets starting in `[from, to)`:
    /// minutes from raw samples, hours from minutes. Safe to repeat. Returns how many rows.
    fn roll_up(
        &self,
        size: crate::mesh::RollupSize,
        from: Timestamp,
        to: Timestamp,
    ) -> impl Future<Output = StoreResult<u64>> + Send;

    /// A machine's `size` rollups since `since`, oldest first.
    fn rollups(
        &self,
        machine: MachineId,
        size: crate::mesh::RollupSize,
        since: Timestamp,
    ) -> impl Future<Output = StoreResult<Vec<crate::mesh::MetricRollup>>> + Send;

    /// Delete `size` rollups older than `before`; returns how many.
    fn prune_rollups(
        &self,
        size: crate::mesh::RollupSize,
        before: Timestamp,
    ) -> impl Future<Output = StoreResult<u64>> + Send;
}

/// Ping runs.
pub trait PingStore {
    /// A run that has started (replies unknown yet).
    fn start_ping(
        &self,
        from: Option<MachineId>,
        to: MachineId,
        by: UserId,
        count: u8,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<PingRun>> + Send;

    /// The run finished with these replies (ms, or `None` for a lost packet). Claimed: only
    /// a run still going, and only one sent `from` that machine when given. `None` when
    /// nothing matched (finished already, or another machine's run).
    fn finish_ping(
        &self,
        run: PingRunId,
        from: Option<MachineId>,
        replies: &[Option<f64>],
    ) -> impl Future<Output = StoreResult<Option<PingRun>>> + Send;

    /// Runs still going that started `grace` seconds or more before their packets were
    /// all due (one per second) as of `now`.
    fn unanswered_pings(&self, now: Timestamp, grace: i64) -> impl Future<Output = StoreResult<Vec<PingRun>>> + Send;

    /// The latest run to `to`.
    fn latest_ping(&self, to: MachineId) -> impl Future<Output = StoreResult<Option<PingRun>>> + Send;
}

/// Terminal sessions: who opened a shell where, as whom, and how it ended. Never contents.
pub trait TerminalStore {
    /// A session opened.
    fn open_terminal(
        &self,
        machine: MachineId,
        user: UserId,
        unix_user: &str,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<TerminalSession>> + Send;

    /// A session ended. Ending twice keeps the first; `true` when this call ended it, so
    /// only one caller records the end.
    fn close_terminal(
        &self,
        session: TerminalSessionId,
        reason: TerminalEndReason,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<bool>> + Send;

    /// A session by public id.
    fn terminal(&self, uuid: TerminalSessionUuid) -> impl Future<Output = StoreResult<Option<TerminalSession>>> + Send;

    /// The user's sessions still open, newest first.
    fn open_terminals(&self, user: UserId) -> impl Future<Output = StoreResult<Vec<TerminalSession>>> + Send;

    /// End every open session (server start: they died with the old process).
    fn close_all_terminals(&self, now: Timestamp) -> impl Future<Output = StoreResult<u64>> + Send;
}

/// The activity log.
pub trait ActivityStore {
    /// Append an event.
    fn record(&self, event: NewActivity, now: Timestamp) -> impl Future<Output = StoreResult<ActivityEvent>> + Send;

    /// The pool's events, newest first: up to `limit` older than `before` (a page cursor).
    fn pool_activity(
        &self,
        pool: PoolId,
        before: Option<ActivityEventId>,
        limit: u32,
    ) -> impl Future<Output = StoreResult<Vec<ActivityEvent>>> + Send;

    /// An event by public id, to turn a page cursor back into an id.
    fn activity_event(
        &self,
        uuid: crate::ids::ActivityEventUuid,
    ) -> impl Future<Output = StoreResult<Option<ActivityEvent>>> + Send;

    /// Note that `user` signed in from `device`. Returns `(new, first)`: whether it's a
    /// device not seen before, and whether it's their very first.
    fn remember_device(
        &self,
        user: UserId,
        device: &str,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<(bool, bool)>> + Send;

    /// The latest event about `machine` with this `action` (e.g. `machine.offline`).
    fn latest_machine_event(
        &self,
        machine: MachineId,
        action: &str,
    ) -> impl Future<Output = StoreResult<Option<ActivityEventId>>> + Send;

    /// The team's events, newest first: up to `limit` older than `before` (a page cursor).
    fn activity(
        &self,
        team: TeamId,
        before: Option<ActivityEventId>,
        limit: u32,
    ) -> impl Future<Output = StoreResult<Vec<ActivityEvent>>> + Send;
}

/// Access rules and what agents report about applying them.
pub trait AccessStore {
    /// Switch a pool between allowing everything and default-deny.
    fn set_access_mode(&self, pool: PoolId, mode: AccessMode) -> impl Future<Output = StoreResult<()>> + Send;

    /// A pool's rules, oldest first.
    fn access_rules(&self, pool: PoolId) -> impl Future<Output = StoreResult<Vec<AccessRule>>> + Send;

    /// One of a pool's rules.
    fn access_rule(&self, pool: PoolId, uuid: AccessRuleUuid) -> impl Future<Output = StoreResult<AccessRule>> + Send;

    /// A new rule. A machine selector must be one of `pool`'s machines: checked by the caller.
    fn create_access_rule(
        &self,
        pool: PoolId,
        spec: RuleSpec,
        by: UserId,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<AccessRule>> + Send;

    /// Replace a rule's editable part.
    fn update_access_rule(
        &self,
        rule: AccessRuleId,
        spec: RuleSpec,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<AccessRule>> + Send;

    /// Delete a rule.
    fn delete_access_rule(&self, rule: AccessRuleId) -> impl Future<Output = StoreResult<()>> + Send;

    /// Record an agent's firewall report, replacing its last one.
    fn save_firewall_state(&self, state: FirewallState) -> impl Future<Output = StoreResult<()>> + Send;

    /// The last firewall report of each of a pool's live machines that sent one.
    fn firewall_states(&self, pool: PoolId) -> impl Future<Output = StoreResult<Vec<FirewallState>>> + Send;
}

/// A new alert channel. `config` is already sealed.
#[derive(Debug, Clone)]
pub struct NewChannel {
    /// Its pool.
    pub pool_id: PoolId,
    /// What it is.
    pub kind: crate::alerts::ChannelKind,
    /// What the page shows.
    pub name: String,
    /// Sealed settings.
    pub config: Vec<u8>,
    /// Who added it.
    pub created_by: UserId,
}

/// Alert rules, channels, open alerts and the delivery queue.
pub trait AlertStore {
    /// A channel by id, live or not (`deleted` tells), for the sender.
    fn alert_channel_by_id(
        &self,
        channel: AlertChannelId,
    ) -> impl Future<Output = StoreResult<Option<(AlertChannel, bool)>>> + Send;

    /// A pool's live channels, oldest first.
    fn alert_channels(&self, pool: PoolId) -> impl Future<Output = StoreResult<Vec<AlertChannel>>> + Send;

    /// One of a pool's live channels.
    fn alert_channel(
        &self,
        pool: PoolId,
        uuid: AlertChannelUuid,
    ) -> impl Future<Output = StoreResult<AlertChannel>> + Send;

    /// Add a channel.
    fn create_alert_channel(
        &self,
        new: NewChannel,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<AlertChannel>> + Send;

    /// Remove a channel (kept for its delivery history) and take it off every rule.
    fn delete_alert_channel(
        &self,
        channel: AlertChannelId,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// A pool's rules, one per kind: missing ones are made from `defaults` first.
    fn alert_rules(
        &self,
        pool: PoolId,
        defaults: fn(AlertKind) -> RuleDefaults,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<Vec<AlertRule>>> + Send;

    /// Change a rule.
    fn save_alert_rule(
        &self,
        rule: AlertRuleId,
        settings: RuleSettings,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// Open an alert for `machine`. `false`: one is already open (nothing to send).
    fn open_alert(
        &self,
        rule: AlertRuleId,
        machine: MachineId,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<bool>> + Send;

    /// Close the open alert for `machine`. `false`: none was open.
    fn close_alert(
        &self,
        rule: AlertRuleId,
        machine: MachineId,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<bool>> + Send;

    /// The open alerts of a pool's rules: (rule, machine, opened at).
    fn open_alerts(
        &self,
        pool: PoolId,
    ) -> impl Future<Output = StoreResult<Vec<(AlertRuleId, MachineId, Timestamp)>>> + Send;

    /// Queue a message.
    fn enqueue_delivery(&self, new: NewDelivery, now: Timestamp) -> impl Future<Output = StoreResult<()>> + Send;

    /// Claim up to `limit` messages that are due (or whose sender stopped before
    /// `claimed_until`), each for `hold` seconds. Two senders never get the same one.
    fn claim_deliveries(
        &self,
        now: Timestamp,
        hold: i64,
        limit: i64,
    ) -> impl Future<Output = StoreResult<Vec<Delivery>>> + Send;

    /// A claimed message went through.
    fn delivery_sent(&self, delivery: AlertDeliveryId, now: Timestamp) -> impl Future<Output = StoreResult<()>> + Send;

    /// A claimed message failed: try again at `retry_at`, or give up when `None`.
    fn delivery_failed(
        &self,
        delivery: AlertDeliveryId,
        error: &str,
        retry_at: Option<Timestamp>,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// The channel kinds an activity event was sent to (or is being sent to).
    fn delivered_to(
        &self,
        event: ActivityEventId,
    ) -> impl Future<Output = StoreResult<Vec<crate::alerts::ChannelKind>>> + Send;

    /// A pool's latest messages that gave up, newest first.
    fn failed_deliveries(&self, pool: PoolId, limit: i64) -> impl Future<Output = StoreResult<Vec<Delivery>>> + Send;
}

/// In-app notifications.
pub trait NotificationStore {
    /// Give `users` the same notification.
    fn notify(
        &self,
        users: &[UserId],
        new: NewNotification,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// A user's notifications, newest first, `before` a given one.
    fn notifications(
        &self,
        user: UserId,
        before: Option<NotificationUuid>,
        limit: i64,
    ) -> impl Future<Output = StoreResult<Vec<Notification>>> + Send;

    /// How many are unread.
    fn unread_notifications(&self, user: UserId) -> impl Future<Output = StoreResult<i64>> + Send;

    /// Mark one read (`Some`) or all of them (`None`).
    fn mark_read(
        &self,
        user: UserId,
        which: Option<NotificationUuid>,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;
}

/// Log sources and their lines.
pub trait LogStore {
    /// A machine's sources, oldest first.
    fn log_sources(&self, machine: MachineId) -> impl Future<Output = StoreResult<Vec<crate::logs::LogSource>>> + Send;

    /// Add a source. `Taken("target")` if the machine already has it.
    fn create_log_source(
        &self,
        machine: MachineId,
        kind: crate::logs::LogSourceKind,
        target: &str,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<crate::logs::LogSource>> + Send;

    /// Remove a source and its lines.
    fn delete_log_source(&self, source: crate::ids::LogSourceId) -> impl Future<Output = StoreResult<()>> + Send;

    /// Keep lines for `source`; `dropped` more were lost on the way. `error` is what the
    /// agent says about reading it (`None`: it reads fine).
    fn append_logs(
        &self,
        source: crate::ids::LogSourceId,
        lines: &[crate::logs::NewLogLine],
        dropped: i64,
        error: Option<&str>,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// A machine's lines matching `q`, newest first.
    fn logs(
        &self,
        machine: MachineId,
        q: &crate::logs::LogQuery,
    ) -> impl Future<Output = StoreResult<Vec<crate::logs::LogLine>>> + Send;

    /// Delete a pool's lines logged before `before`; returns how many.
    fn prune_logs(&self, pool: PoolId, before: Timestamp) -> impl Future<Output = StoreResult<u64>> + Send;
}

/// Maintenance windows.
pub trait MaintenanceStore {
    /// Put `machine` in maintenance (or change its window); `None` ends it.
    fn set_maintenance(
        &self,
        machine: MachineId,
        maintenance: Option<crate::machines::Maintenance>,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<()>> + Send;

    /// End every window whose end time has passed; returns those machines and their pools.
    fn end_expired_maintenance(
        &self,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<Vec<(MachineId, PoolId)>>> + Send;
}

/// Agent rollouts.
pub trait RolloutStore {
    /// Start rolling `version` out to `machines` in this order. Machines already in a
    /// rollout of it are left as they are. Returns how many were added.
    fn start_rollout(
        &self,
        version: &str,
        machines: &[MachineId],
        by: UserId,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<u64>> + Send;

    /// Every step of rollouts still going (some step pending or updating), in order.
    fn active_rollout_steps(&self) -> impl Future<Output = StoreResult<Vec<crate::rollouts::RolloutStep>>> + Send;

    /// A pool's machines' steps for `version`.
    fn rollout_steps(
        &self,
        pool: PoolId,
        version: &str,
    ) -> impl Future<Output = StoreResult<Vec<crate::rollouts::RolloutStep>>> + Send;

    /// Move a step from one status to another. `false`: it wasn't in `from` any more
    /// (someone else moved it).
    fn move_rollout_step(
        &self,
        version: &str,
        machine: MachineId,
        from: crate::rollouts::RolloutStatus,
        to: crate::rollouts::RolloutStatus,
        error: Option<&str>,
        now: Timestamp,
    ) -> impl Future<Output = StoreResult<bool>> + Send;

    /// Fail every pending step of `version` with `error` (the rollout stops). Returns how many.
    fn stop_rollout(&self, version: &str, error: &str, now: Timestamp)
    -> impl Future<Output = StoreResult<u64>> + Send;
}
