pub const VERSION: i64 = 2;

pub const SQL: &str = "
CREATE TABLE IF NOT EXISTS boards (
    id TEXT PRIMARY KEY,
    meta_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS cards (
    board TEXT NOT NULL,
    id TEXT NOT NULL,
    json TEXT NOT NULL,
    updated TEXT,
    PRIMARY KEY (board, id)
);
CREATE TABLE IF NOT EXISTS events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    board TEXT NOT NULL,
    card TEXT NOT NULL,
    ts TEXT,
    by_ TEXT,
    kind TEXT,
    line TEXT NOT NULL,
    actor TEXT
);
CREATE INDEX IF NOT EXISTS events_card ON events (board, card, seq);
CREATE TABLE IF NOT EXISTS messages (
    board TEXT NOT NULL,
    card TEXT NOT NULL,
    n INTEGER NOT NULL,
    to_ TEXT NOT NULL,
    open INTEGER NOT NULL,
    PRIMARY KEY (board, card, n)
);
CREATE TABLE IF NOT EXISTS claims (
    board TEXT NOT NULL,
    card TEXT NOT NULL,
    agent TEXT NOT NULL,
    since TEXT,
    until TEXT,
    until_ts REAL NOT NULL,
    note TEXT,
    PRIMARY KEY (board, card)
);
CREATE TABLE IF NOT EXISTS files (
    board TEXT NOT NULL,
    card TEXT NOT NULL,
    name TEXT NOT NULL,
    record TEXT NOT NULL,
    PRIMARY KEY (board, card, name)
);
CREATE TABLE IF NOT EXISTS archive_log (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    line TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS md_cache (
    board TEXT NOT NULL,
    card TEXT NOT NULL,
    mtime_ns INTEGER NOT NULL,
    size INTEGER NOT NULL,
    text BLOB NOT NULL,
    PRIMARY KEY (board, card)
);
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT
);
";
