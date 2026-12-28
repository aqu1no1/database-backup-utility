CREATE TABLE remotes (
    name TEXT PRIMARY KEY NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    bucket TEXT NOT NULL,
    region TEXT NOT NULL,
    prefix TEXT NOT NULL CHECK (length(prefix) > 0),
    endpoint TEXT,
    access_key_id TEXT NOT NULL,
    credential_file TEXT,
    keyring INTEGER NOT NULL CHECK (keyring IN (0, 1)),
    CHECK ((credential_file IS NULL) = (keyring = 1))
) STRICT;

ALTER TABLE schedules ADD COLUMN remote TEXT;
