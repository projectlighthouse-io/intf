-- Back to the composite primary keys, dropping the surrogate ids (and their sequences).

ALTER TABLE known_devices DROP COLUMN id;
ALTER TABLE known_devices DROP CONSTRAINT known_devices_user_id_device_key, ADD PRIMARY KEY (user_id, device);

ALTER TABLE machine_labels DROP COLUMN id;
ALTER TABLE machine_labels DROP CONSTRAINT machine_labels_machine_id_label_key, ADD PRIMARY KEY (machine_id, label);

ALTER TABLE alert_states DROP COLUMN id;
ALTER TABLE alert_states
    DROP CONSTRAINT alert_states_alert_rule_id_machine_id_opened_at_key,
    ADD PRIMARY KEY (alert_rule_id, machine_id, opened_at);

ALTER TABLE agent_rollouts DROP COLUMN id;
ALTER TABLE agent_rollouts DROP CONSTRAINT agent_rollouts_version_machine_id_key, ADD PRIMARY KEY (version, machine_id);

ALTER TABLE machine_metrics DROP COLUMN id;
ALTER TABLE machine_metrics
    DROP CONSTRAINT machine_metrics_machine_id_recorded_at_key,
    ADD PRIMARY KEY (machine_id, recorded_at);

ALTER TABLE metric_rollups DROP COLUMN id;
ALTER TABLE metric_rollups
    DROP CONSTRAINT metric_rollups_machine_id_size_bucket_at_key,
    ADD PRIMARY KEY (machine_id, size, bucket_at);
