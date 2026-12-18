CREATE TABLE profiles (
    id INTEGER PRIMARY KEY,
    host TEXT NOT NULL,
    port INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    username TEXT NOT NULL,
    login_key TEXT NOT NULL,
    last_used INTEGER NOT NULL UNIQUE,
    UNIQUE (host, port, username, login_key)
) STRICT;

CREATE TABLE known_hosts (
    endpoint TEXT PRIMARY KEY,
    fingerprint TEXT NOT NULL CHECK (length(fingerprint) > 0)
) STRICT;

CREATE TABLE verified_accounts (
    endpoint TEXT NOT NULL,
    username TEXT NOT NULL,
    PRIMARY KEY (endpoint, username)
) STRICT;
