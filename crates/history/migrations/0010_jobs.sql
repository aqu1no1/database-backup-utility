CREATE TABLE jobs (
    id TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('backup', 'restore')),
    origin TEXT NOT NULL CHECK (origin IN ('desktop', 'schedule')),
    connection TEXT NOT NULL CHECK (length(connection) BETWEEN 1 AND 64),
    status TEXT NOT NULL CHECK (status IN ('queued', 'running', 'succeeded', 'failed', 'canceled')),
    queued_at TEXT NOT NULL,
    started_at TEXT,
    finished_at TEXT,
    error_code TEXT,
    CHECK (status <> 'running' OR started_at IS NOT NULL),
    CHECK ((finished_at IS NULL) = (status IN ('queued', 'running')))
) STRICT;

CREATE INDEX idx_jobs_status ON jobs (status);
CREATE INDEX idx_jobs_queued_at ON jobs (queued_at);
