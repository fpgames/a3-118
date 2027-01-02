CREATE TABLE rounds (
  id BIGINT PRIMARY KEY CHECK (id > 0),
  began_at_ms BIGINT NOT NULL,
  active BOOLEAN NOT NULL,
  settings TEXT
);

CREATE UNIQUE INDEX one_active_round ON rounds (active) WHERE active;
INSERT INTO rounds (id, began_at_ms, active) VALUES (1, 0, TRUE);

ALTER TABLE orders ADD COLUMN round BIGINT NOT NULL DEFAULT 1 REFERENCES rounds (id);
ALTER TABLE orders ALTER COLUMN round DROP DEFAULT;
ALTER TABLE orders DROP CONSTRAINT orders_pkey;
ALTER TABLE orders ADD PRIMARY KEY (round, repo, number);
ALTER TABLE orders DROP CONSTRAINT orders_key_key;
ALTER TABLE orders ADD CONSTRAINT one_order_per_key UNIQUE (round, key);

ALTER TABLE unopened ADD COLUMN round BIGINT NOT NULL DEFAULT 1 REFERENCES rounds (id);
ALTER TABLE unopened ALTER COLUMN round DROP DEFAULT;
ALTER TABLE unopened DROP CONSTRAINT unopened_pkey;
ALTER TABLE unopened ADD PRIMARY KEY (round, key);

ALTER TABLE runs ADD COLUMN round BIGINT NOT NULL DEFAULT 1 REFERENCES rounds (id);
ALTER TABLE runs ALTER COLUMN round DROP DEFAULT;
DROP INDEX one_open_run_per_order;
CREATE UNIQUE INDEX one_open_run_per_order ON runs (round, repo, order_number) WHERE open;

ALTER TABLE events ADD COLUMN round BIGINT NOT NULL DEFAULT 1 REFERENCES rounds (id);
ALTER TABLE events ALTER COLUMN round DROP DEFAULT;
DROP INDEX events_by_order;
CREATE INDEX events_by_order ON events (round, repo, order_number, seq);

ALTER TABLE machines ADD COLUMN round BIGINT NOT NULL DEFAULT 1 REFERENCES rounds (id);
ALTER TABLE machines ALTER COLUMN round DROP DEFAULT;
ALTER TABLE machines DROP CONSTRAINT machines_pkey;
ALTER TABLE machines ADD PRIMARY KEY (round, id);
ALTER TABLE machines DROP CONSTRAINT machines_key_hash_key;
ALTER TABLE machines ADD CONSTRAINT one_machine_per_key UNIQUE (round, key_hash);

ALTER TABLE models ADD COLUMN round BIGINT NOT NULL DEFAULT 1 REFERENCES rounds (id);
ALTER TABLE models ALTER COLUMN round DROP DEFAULT;
ALTER TABLE models DROP CONSTRAINT models_pkey;
ALTER TABLE models ADD PRIMARY KEY (round, repo, pipeline, step);

ALTER TABLE projects ADD COLUMN round BIGINT NOT NULL DEFAULT 1 REFERENCES rounds (id);
ALTER TABLE projects ALTER COLUMN round DROP DEFAULT;
ALTER TABLE projects DROP CONSTRAINT projects_pkey;
ALTER TABLE projects ADD PRIMARY KEY (round, repo);

ALTER TABLE people ADD COLUMN round BIGINT NOT NULL DEFAULT 1 REFERENCES rounds (id);
ALTER TABLE people ALTER COLUMN round DROP DEFAULT;
ALTER TABLE people DROP CONSTRAINT people_pkey;
ALTER TABLE people ADD PRIMARY KEY (round, name);
