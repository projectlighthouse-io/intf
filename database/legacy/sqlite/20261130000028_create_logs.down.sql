DROP TRIGGER log_lines_fts_delete;
DROP TRIGGER log_lines_fts_insert;
DROP TABLE log_lines_fts;
DROP TABLE log_lines;
DROP TABLE log_sources;
ALTER TABLE pools DROP COLUMN log_retention_days;
