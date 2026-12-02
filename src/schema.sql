-- Base schema. Storage initialization applies additive migrations here and to older databases.
CREATE TABLE investigations (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL
) STRICT;

CREATE TABLE entries (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    project_id TEXT NOT NULL,
    investigation_id TEXT NOT NULL REFERENCES investigations(id),
    idem_key TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    kind TEXT NOT NULL,
    version TEXT,
    detail TEXT NOT NULL,
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    UNIQUE(project_id, idem_key)
) STRICT;
CREATE INDEX entries_timeline ON entries (investigation_id, seq);
CREATE INDEX entries_project_seq ON entries (project_id, seq DESC);

CREATE TABLE evidence (
    id TEXT PRIMARY KEY,
    entry_id TEXT NOT NULL REFERENCES entries(id),
    ordinal INTEGER NOT NULL,
    snapshot TEXT NOT NULL,
    UNIQUE(entry_id, ordinal)
) STRICT;

CREATE VIRTUAL TABLE entry_fts USING fts5(
    question, answer, keywords, summary, verification,
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TABLE index_state (
    project_id TEXT PRIMARY KEY,
    config_hash TEXT NOT NULL,
    tree_hash TEXT NOT NULL,
    generation INTEGER NOT NULL,
    indexed_at TEXT NOT NULL,
    files INTEGER NOT NULL,
    chunks INTEGER NOT NULL,
    skipped INTEGER NOT NULL
) STRICT;

CREATE TABLE indexed_files (
    id INTEGER PRIMARY KEY,
    project_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    version TEXT,
    UNIQUE(project_id, source_id, path)
) STRICT;

CREATE TABLE indexed_chunks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    file_id INTEGER NOT NULL REFERENCES indexed_files(id),
    start_line INTEGER NOT NULL,
    end_line INTEGER NOT NULL
) STRICT;
CREATE INDEX indexed_chunks_file ON indexed_chunks(file_id);

CREATE VIRTUAL TABLE file_fts USING fts5(
    path, body,
    tokenize='unicode61 remove_diacritics 2'
);
