CREATE TABLE notifications (
    channel TEXT PRIMARY KEY NOT NULL CHECK (channel = 'slack'),
    credential_file TEXT,
    keyring INTEGER NOT NULL CHECK (keyring IN (0, 1)),
    CHECK ((credential_file IS NULL) = (keyring = 1))
) STRICT;
