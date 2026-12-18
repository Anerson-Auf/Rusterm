CREATE TABLE groups (
    path TEXT PRIMARY KEY
) STRICT;

CREATE TABLE saved_servers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    folder TEXT NOT NULL REFERENCES groups(path),
    profile TEXT NOT NULL,
    favorite INTEGER NOT NULL CHECK (favorite IN (0, 1)),
    color INTEGER CHECK (color BETWEEN 0 AND 16777215)
) STRICT;

CREATE TABLE profile_tags (
    server_id INTEGER NOT NULL REFERENCES saved_servers(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    PRIMARY KEY (server_id, tag)
) STRICT;
