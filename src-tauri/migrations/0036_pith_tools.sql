CREATE TABLE tool_access (
    family TEXT NOT NULL,
    tool TEXT NOT NULL,
    enabled INTEGER NOT NULL,
    PRIMARY KEY (family, tool)
) STRICT;

CREATE TABLE tool_calls (
    family TEXT NOT NULL,
    tool TEXT NOT NULL,
    calls INTEGER NOT NULL DEFAULT 0,
    last_at TEXT,
    PRIMARY KEY (family, tool)
) STRICT;

CREATE TABLE tool_clients (
    family TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    first_at TEXT NOT NULL,
    last_at TEXT NOT NULL
) STRICT;
