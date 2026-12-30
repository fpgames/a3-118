CREATE TABLE machines (
  id TEXT PRIMARY KEY,
  key_hash TEXT UNIQUE,
  body JSONB
);

CREATE TABLE models (
  pipeline TEXT NOT NULL,
  step TEXT NOT NULL,
  body JSONB NOT NULL,
  PRIMARY KEY (pipeline, step)
);
