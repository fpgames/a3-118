CREATE TABLE projects (
  repo TEXT PRIMARY KEY CHECK (repo <> ''),
  body JSONB
);

ALTER TABLE orders ADD COLUMN repo TEXT NOT NULL DEFAULT '';
ALTER TABLE orders DROP CONSTRAINT orders_pkey;
ALTER TABLE orders ADD PRIMARY KEY (repo, number);

ALTER TABLE unopened ADD COLUMN repo TEXT NOT NULL DEFAULT '';

ALTER TABLE runs ADD COLUMN repo TEXT NOT NULL DEFAULT '';
DROP INDEX one_open_run_per_order;
CREATE UNIQUE INDEX one_open_run_per_order ON runs (repo, order_number) WHERE open;

ALTER TABLE events ADD COLUMN repo TEXT NOT NULL DEFAULT '';
DROP INDEX events_by_order;
CREATE INDEX events_by_order ON events (repo, order_number, seq);

ALTER TABLE models ADD COLUMN repo TEXT NOT NULL DEFAULT '';
ALTER TABLE models DROP CONSTRAINT models_pkey;
ALTER TABLE models ADD PRIMARY KEY (repo, pipeline, step);
