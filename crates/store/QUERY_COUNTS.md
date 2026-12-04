# Query counts

How many SQL statements each `domain::store` method sends, per driver: the N+1 baseline.
`tests/query_counts.rs` calls every method once in a realistic pool (four machines with
labels, presence and facts, several tokens, rules, channels, deliveries, log lines...) and
fails when a method sends more statements than recorded here.

A statement is one `sqlx::query` log event: every query, plus transaction statements where
sqlx logs them. A write-locked transaction (`models::write_lock`) adds its lock on both
drivers: a no-op `UPDATE` on SQLite, `PG_ADVISORY_XACT_LOCK` on Postgres. On SQLite sqlx logs
neither `BEGIN` nor `COMMIT`; on Postgres it logs one transaction statement, which is most of
the difference between the columns.

Regenerate a column after a change that is meant to alter it:

```sh
INTF_WRITE_COUNTS=1 cargo test -p store --test query_counts
INTF_WRITE_COUNTS=1 TEST_DATABASE_URL=postgres://intf@127.0.0.1:5432/intf_test \
  cargo test -p store --test query_counts
```

| Method | SQLite | Postgres |
| --- | ---: | ---: |
| `TeamStore::mesh_range` | 1 | 1 |
| `TeamStore::current_team` | 1 | 1 |
| `TeamStore::display_name` | 1 | 1 |
| `TeamStore::ping` | 1 | 1 |
| `PoolStore::create_pool` | 4 | 5 |
| `PoolStore::pool` | 1 | 1 |
| `PoolStore::find_pool` | 1 | 1 |
| `PoolStore::pool_by_id` | 1 | 1 |
| `PoolStore::live_pools` | 1 | 1 |
| `PoolStore::pools` | 1 | 1 |
| `PoolStore::update_pool` | 1 | 1 |
| `PoolStore::delete_pool` | 3 | 4 |
| `PoolStore::set_hub` | 1 | 1 |
| `MachineStore::add_machine` | 6 | 7 |
| `MachineStore::machine` | 1 | 1 |
| `MachineStore::machines` | 1 | 1 |
| `MachineStore::mesh_ips` | 1 | 1 |
| `MachineStore::set_status` | 1 | 1 |
| `MachineStore::remove_machine` | 3 | 4 |
| `MachineStore::record_presence` | 1 | 1 |
| `MachineStore::mark_stale_offline` | 4 | 5 |
| `MachineStore::save_facts` | 1 | 1 |
| `MachineStore::find_machine` | 1 | 1 |
| `MachineStore::edit_machine` | 4 | 5 |
| `MachineStore::labels` | 1 | 1 |
| `MachineStore::set_agent_secret` | 1 | 1 |
| `MachineStore::machine_by_agent_secret` | 1 | 1 |
| `MachineStore::facts` | 1 | 1 |
| `MachineStore::pool_of` | 1 | 1 |
| `JoinTokenStore::create_join_token` | 1 | 1 |
| `JoinTokenStore::find_join_token` | 1 | 1 |
| `JoinTokenStore::join_token_uuid` | 1 | 1 |
| `JoinTokenStore::find_join_token_by_uuid` | 1 | 1 |
| `JoinTokenStore::set_token_labels` | 1 | 1 |
| `JoinTokenStore::join_tokens` | 1 | 1 |
| `JoinTokenStore::use_join_token` | 1 | 1 |
| `JoinTokenStore::token_machines` | 1 | 1 |
| `JoinTokenStore::revoke_join_token` | 1 | 1 |
| `JoinAttemptStore::token_attempt` | 1 | 1 |
| `JoinAttemptStore::attempt` | 1 | 1 |
| `JoinAttemptStore::start_attempt` | 1 | 1 |
| `JoinAttemptStore::latest_attempt` | 1 | 1 |
| `JoinAttemptStore::stalled_attempts` | 1 | 1 |
| `JoinAttemptStore::fail_attempt` | 1 | 1 |
| `JoinAttemptStore::update_attempt` | 1 | 1 |
| `AgentConnectionStore::open_connection` | 1 | 1 |
| `AgentConnectionStore::close_connection` | 1 | 1 |
| `AgentConnectionStore::is_connected` | 1 | 1 |
| `AgentConnectionStore::close_all_connections` | 1 | 1 |
| `MeshLinkStore::upsert_link` | 1 | 1 |
| `MeshLinkStore::set_latency` | 1 | 1 |
| `MeshLinkStore::links` | 1 | 1 |
| `MetricsStore::record_metric` | 1 | 1 |
| `MetricsStore::metrics` | 1 | 1 |
| `MetricsStore::prune_metrics` | 1 | 1 |
| `MetricsStore::roll_up` | 1 | 1 |
| `MetricsStore::rollups` | 1 | 1 |
| `MetricsStore::prune_rollups` | 1 | 1 |
| `PingStore::start_ping` | 1 | 1 |
| `PingStore::finish_ping` | 2 | 3 |
| `PingStore::unanswered_pings` | 1 | 1 |
| `PingStore::latest_ping` | 1 | 1 |
| `TerminalStore::open_terminal` | 1 | 1 |
| `TerminalStore::close_terminal` | 1 | 1 |
| `TerminalStore::terminal` | 1 | 1 |
| `TerminalStore::open_terminals` | 1 | 1 |
| `TerminalStore::close_all_terminals` | 1 | 1 |
| `ActivityStore::record` | 1 | 1 |
| `ActivityStore::pool_activity` | 1 | 1 |
| `ActivityStore::activity_event` | 1 | 1 |
| `ActivityStore::remember_device` | 3 | 4 |
| `ActivityStore::latest_machine_event` | 1 | 1 |
| `ActivityStore::activity` | 1 | 1 |
| `AccessStore::set_access_mode` | 1 | 1 |
| `AccessStore::access_rules` | 1 | 1 |
| `AccessStore::access_rule` | 1 | 1 |
| `AccessStore::create_access_rule` | 1 | 1 |
| `AccessStore::update_access_rule` | 2 | 3 |
| `AccessStore::delete_access_rule` | 1 | 1 |
| `AccessStore::save_firewall_state` | 1 | 1 |
| `AccessStore::firewall_states` | 1 | 1 |
| `AlertStore::alert_channel_by_id` | 1 | 1 |
| `AlertStore::alert_channels` | 1 | 1 |
| `AlertStore::alert_channel` | 1 | 1 |
| `AlertStore::create_alert_channel` | 1 | 1 |
| `AlertStore::delete_alert_channel` | 3 | 4 |
| `AlertStore::alert_rules` | 3 | 3 |
| `AlertStore::save_alert_rule` | 4 | 5 |
| `AlertStore::open_alert` | 1 | 1 |
| `AlertStore::close_alert` | 1 | 1 |
| `AlertStore::open_alerts` | 1 | 1 |
| `AlertStore::enqueue_delivery` | 1 | 1 |
| `AlertStore::claim_deliveries` | 3 | 4 |
| `AlertStore::delivery_sent` | 3 | 4 |
| `AlertStore::delivery_failed` | 3 | 4 |
| `AlertStore::delivered_to` | 1 | 1 |
| `AlertStore::failed_deliveries` | 1 | 1 |
| `NotificationStore::notify` | 1 | 1 |
| `NotificationStore::notifications` | 1 | 1 |
| `NotificationStore::unread_notifications` | 1 | 1 |
| `NotificationStore::mark_read` | 1 | 1 |
| `LogStore::log_sources` | 1 | 1 |
| `LogStore::create_log_source` | 1 | 1 |
| `LogStore::delete_log_source` | 3 | 4 |
| `LogStore::append_logs` | 3 | 4 |
| `LogStore::logs` | 1 | 1 |
| `LogStore::prune_logs` | 1 | 1 |
| `MaintenanceStore::set_maintenance` | 1 | 1 |
| `MaintenanceStore::end_expired_maintenance` | 1 | 1 |
| `RolloutStore::start_rollout` | 1 | 1 |
| `RolloutStore::active_rollout_steps` | 1 | 1 |
| `RolloutStore::rollout_steps` | 1 | 1 |
| `RolloutStore::move_rollout_step` | 1 | 1 |
| `RolloutStore::stop_rollout` | 1 | 1 |
