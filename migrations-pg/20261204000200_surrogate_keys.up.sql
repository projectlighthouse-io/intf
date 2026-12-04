-- intf: Laravel's convention for a table's key (docs/models-plan.md, "Keys and locks"). A model
-- has one key, and these tables had composite primary keys, so their models named one column of
-- the key as the model's key, and anything Laravel did by key (find, save, delete, update of a
-- loaded row) could reach other rows. Each gets a surrogate `id` primary key; the old key stays
-- as a UNIQUE constraint on the same columns, so every unique rule and upsert conflict target is
-- unchanged. `alert_rule_channels` is a pivot (rules <-> channels) and stays one: no model, no id.
-- Existing rows get ids from the new sequence.

ALTER TABLE known_devices
    ADD CONSTRAINT known_devices_user_id_device_key UNIQUE (user_id, device),
    DROP CONSTRAINT known_devices_pkey,
    ADD COLUMN id BIGSERIAL PRIMARY KEY;

ALTER TABLE machine_labels
    ADD CONSTRAINT machine_labels_machine_id_label_key UNIQUE (machine_id, label),
    DROP CONSTRAINT machine_labels_pkey,
    ADD COLUMN id BIGSERIAL PRIMARY KEY;

ALTER TABLE alert_states
    ADD CONSTRAINT alert_states_alert_rule_id_machine_id_opened_at_key UNIQUE (alert_rule_id, machine_id, opened_at),
    DROP CONSTRAINT alert_states_pkey,
    ADD COLUMN id BIGSERIAL PRIMARY KEY;

ALTER TABLE agent_rollouts
    ADD CONSTRAINT agent_rollouts_version_machine_id_key UNIQUE (version, machine_id),
    DROP CONSTRAINT agent_rollouts_pkey,
    ADD COLUMN id BIGSERIAL PRIMARY KEY;

ALTER TABLE machine_metrics
    ADD CONSTRAINT machine_metrics_machine_id_recorded_at_key UNIQUE (machine_id, recorded_at),
    DROP CONSTRAINT machine_metrics_pkey,
    ADD COLUMN id BIGSERIAL PRIMARY KEY;

ALTER TABLE metric_rollups
    ADD CONSTRAINT metric_rollups_machine_id_size_bucket_at_key UNIQUE (machine_id, size, bucket_at),
    DROP CONSTRAINT metric_rollups_pkey,
    ADD COLUMN id BIGSERIAL PRIMARY KEY;
