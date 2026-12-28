CREATE TABLE schedules (
    name TEXT PRIMARY KEY NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    connection TEXT NOT NULL CHECK (length(connection) BETWEEN 1 AND 64),
    minute_of_day INTEGER NOT NULL CHECK (minute_of_day BETWEEN 0 AND 1439),
    weekdays INTEGER NOT NULL CHECK (weekdays BETWEEN 1 AND 127),
    timezone TEXT NOT NULL CHECK (length(timezone) BETWEEN 1 AND 64),
    window_minutes INTEGER NOT NULL CHECK (window_minutes BETWEEN 1 AND 1440),
    runner TEXT NOT NULL CHECK (runner IN ('auto', 'native', 'docker')),
    output_dir TEXT,
    compress INTEGER NOT NULL CHECK (compress IN (0, 1)),
    recipients TEXT NOT NULL,
    recipients_file TEXT,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    next_run_at TEXT NOT NULL,
    last_run_at TEXT,
    created_at TEXT NOT NULL
) STRICT;

ALTER TABLE jobs ADD COLUMN schedule TEXT;

CREATE INDEX idx_jobs_schedule ON jobs (schedule, queued_at);
