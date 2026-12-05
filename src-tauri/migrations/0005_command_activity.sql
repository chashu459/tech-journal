-- TechJournal migration 0005 — terminal command capture
--
-- Two new tables for the Automated Activity Collection milestone
-- (Phase 1: terminal command capture):
--
-- * app_settings — a small key/value store for application
--   preferences (collection enabled/paused, exclusion patterns).
--   Values are JSON. The `configurations` table is for observed
--   system configuration states, not app preferences, so it is not
--   reused here.
-- * command_activity — one row per finished interactive terminal
--   command, as reported by a shell integration through the queue
--   file. A command is an *observation*, not a journal entry or a
--   change record: nothing here is auto-promoted to either.
--
-- Columns that deliberately exist:
-- * device_identifier — the raw hostname the hook reported. The
--   device may not be registered when the command is ingested, so
--   the resolved device_id can be NULL while the identifier still
--   says which machine the command ran on.
-- * terminal_session_id — groups commands from one shell session
--   (a UUID the hook generates once per shell process). Plain text,
--   no foreign key: there is no terminal-session table in this
--   milestone.
-- * source — which integration wrote the record, e.g. "zsh-hook/1",
--   so a bad integration version can be diagnosed (and its rows
--   found) later.
--
-- Deliberately NOT stored: terminal output, keystrokes, clipboard
-- contents, or screen contents — see docs/DECISIONS.md.
--
-- Indexes: the Activity list reads newest-first (occurred_at DESC);
-- per-device browsing filters on (device_id, occurred_at DESC); the
-- terminal-session grouping reads one session oldest-first.

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS app_settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS command_activity (
    id                 TEXT PRIMARY KEY,
    device_id          TEXT REFERENCES devices(id) ON DELETE SET NULL,
    device_identifier  TEXT,
    command_text       TEXT NOT NULL CHECK (length(trim(command_text)) > 0),
    occurred_at        TEXT NOT NULL,
    duration_ms        INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    working_directory  TEXT,
    shell              TEXT NOT NULL CHECK (shell IN ('zsh', 'bash', 'powershell', 'cmd')),
    shell_version      TEXT,
    exit_code          INTEGER,
    status             TEXT NOT NULL CHECK (status IN ('success', 'failed', 'unknown')),
    terminal_session_id TEXT,
    source             TEXT NOT NULL,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_command_activity_occurred
    ON command_activity (occurred_at DESC);
CREATE INDEX IF NOT EXISTS idx_command_activity_device_occurred
    ON command_activity (device_id, occurred_at DESC);
CREATE INDEX IF NOT EXISTS idx_command_activity_terminal_session
    ON command_activity (terminal_session_id, occurred_at ASC);
