CREATE TABLE orders (
  number BIGINT PRIMARY KEY CHECK (number > 0),
  key TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  stage TEXT NOT NULL,
  body JSONB NOT NULL
);

CREATE TABLE unopened (
  key TEXT PRIMARY KEY,
  body JSONB NOT NULL
);

CREATE TABLE runs (
  id TEXT PRIMARY KEY,
  order_number BIGINT,
  machine TEXT NOT NULL,
  session TEXT,
  open BOOLEAN NOT NULL,
  asked_at_ms BIGINT NOT NULL,
  body JSONB NOT NULL
);

CREATE UNIQUE INDEX one_open_run_per_order ON runs (order_number) WHERE open;
CREATE INDEX runs_by_time ON runs (asked_at_ms);

CREATE TABLE events (
  seq BIGINT PRIMARY KEY CHECK (seq > 0),
  order_number BIGINT NOT NULL,
  at_ms BIGINT NOT NULL,
  body JSONB NOT NULL
);

CREATE INDEX events_by_order ON events (order_number, seq);
