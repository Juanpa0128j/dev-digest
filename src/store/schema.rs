//! Schema versions and the migration table.

pub(super) const SCHEMA_V1: &str = "
CREATE TABLE cards(
    id TEXT PRIMARY KEY,
    track TEXT NOT NULL,
    concept TEXT NOT NULL,
    source_url TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    lesson_json TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1,
    updated_at_ms INTEGER NOT NULL
);
CREATE TABLE schedule(
    card_id TEXT PRIMARY KEY REFERENCES cards(id) ON DELETE CASCADE,
    ease REAL NOT NULL DEFAULT 2.5,
    interval_days INTEGER NOT NULL DEFAULT 0,
    reps INTEGER NOT NULL DEFAULT 0,
    lapses INTEGER NOT NULL DEFAULT 0,
    due_at_ms INTEGER NOT NULL DEFAULT 0,
    first_reviewed_at_ms INTEGER,
    last_reviewed_at_ms INTEGER
);
CREATE TABLE reviews(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id TEXT NOT NULL,
    grade INTEGER NOT NULL,
    elapsed_ms INTEGER NOT NULL,
    reviewed_at_ms INTEGER NOT NULL,
    ease_after REAL NOT NULL,
    interval_after INTEGER NOT NULL
);
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

const SCHEMA_V2: &str = "
CREATE TABLE sources(
    id TEXT PRIMARY KEY,
    etag TEXT,
    last_modified TEXT,
    last_fetch_ms INTEGER NOT NULL DEFAULT 0,
    last_ok_ms INTEGER,
    last_error TEXT
);
CREATE TABLE items(
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    url TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    published_at_ms INTEGER NOT NULL,
    fetched_at_ms INTEGER NOT NULL,
    weight REAL NOT NULL,
    seen_at_ms INTEGER
);
CREATE INDEX items_published ON items(published_at_ms DESC);
CREATE INDEX items_unseen ON items(seen_at_ms) WHERE seen_at_ms IS NULL;
";

pub(super) const MIGRATIONS: [(i64, &str); 2] = [(1, SCHEMA_V1), (2, SCHEMA_V2)];
