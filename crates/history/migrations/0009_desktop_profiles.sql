CREATE TABLE sqlite_profiles (
    name TEXT PRIMARY KEY NOT NULL CHECK(length(name) BETWEEN 1 AND 64),
    path TEXT NOT NULL CHECK(length(path) BETWEEN 1 AND 4096)
) STRICT;

CREATE TABLE profile_validations (
    name TEXT PRIMARY KEY NOT NULL REFERENCES profiles (name) ON DELETE CASCADE,
    validated_at TEXT NOT NULL
) STRICT;

CREATE TRIGGER profiles_name_not_in_sqlite_profiles
BEFORE INSERT ON profiles
WHEN EXISTS (SELECT 1 FROM sqlite_profiles WHERE name = NEW.name)
BEGIN
    SELECT RAISE(IGNORE);
END;

CREATE TRIGGER sqlite_profiles_name_not_in_profiles
BEFORE INSERT ON sqlite_profiles
WHEN EXISTS (SELECT 1 FROM profiles WHERE name = NEW.name)
BEGIN
    SELECT RAISE(IGNORE);
END;
