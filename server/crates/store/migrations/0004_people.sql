CREATE TABLE people (
  name TEXT PRIMARY KEY CHECK (name <> ''),
  sealed TEXT NOT NULL
);
