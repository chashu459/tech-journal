-- TechJournal initial schema — migration 0001
--
-- Conventions:
--   * Every domain table uses a UUID string (TEXT) as its primary key,
--     generated in Rust (uuid v4). No integer autoincrement IDs anywhere.
--   * All timestamps are TEXT ISO-8601 UTC, e.g. 2026-12-04T20:00:00Z.
--   * Enums are enforced with CHECK constraints, not separate lookup tables,
--     so the schema stays readable and portable.
--   * JSON columns are validated with json_valid() CHECK constraints.
--   * Foreign keys use ON DELETE SET NULL / CASCADE deliberately (see below).
--   * This migration is applied exactly once per database; the Rust runner
--     records the version in schema_migrations, so re-running it is a no-op.
--
-- Foreign-key actions, per table:
--   * journal_entries / experiment_sessions / change_records / configurations
--     reference devices with ON DELETE SET NULL: deleting a device must never
--     destroy the historical record of what was done on it.
--   * software_installations reference software and devices with
--     ON DELETE CASCADE: an installation is meaningless without both ends.
--   * Attachment links and tag links use ON DELETE CASCADE: deleting an
--     entry removes its links, but never the attachment/tag itself (except
--     where the attachment row itself is deleted).
--   * entry_relationships use ON DELETE CASCADE on both ends.

PRAGMA foreign_keys = ON;

-- ---------------------------------------------------------------- devices
CREATE TABLE IF NOT EXISTS devices (
    id                  TEXT PRIMARY KEY,
    nickname            TEXT NOT NULL,
    platform            TEXT NOT NULL CHECK (platform IN ('windows', 'macos')),
    os_version          TEXT,
    hardware_info       TEXT CHECK (hardware_info IS NULL OR json_valid(hardware_info)),
    -- Optional, opaque identifier (e.g. a user-chosen label or a hardware
    -- serial the user pastes in). Device identity MUST NOT depend on an
    -- OS-install identifier: reinstalling the OS must not orphan the
    -- device's history, so this field is never required and never trusted
    -- as the identity of the row -- the UUID is.
    device_identifier   TEXT UNIQUE,
    first_observed_at   TEXT,
    last_observed_at    TEXT,
    status              TEXT NOT NULL DEFAULT 'active'
                        CHECK (status IN ('active', 'retired')),
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

-- --------------------------------------------------------- journal_entries
CREATE TABLE IF NOT EXISTS journal_entries (
    id              TEXT PRIMARY KEY,
    device_id       TEXT REFERENCES devices (id) ON DELETE SET NULL,
    title           TEXT NOT NULL,
    entry_type      TEXT NOT NULL,
    description     TEXT,
    reason          TEXT,
    procedure       TEXT,
    outcome         TEXT,
    source          TEXT NOT NULL DEFAULT 'manual'
                    CHECK (source IN ('manual', 'imported')),
    status          TEXT NOT NULL DEFAULT 'draft'
                    CHECK (status IN ('draft', 'published', 'archived')),
    occurred_at     TEXT,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

-- ------------------------------------------------------ experiment_sessions
CREATE TABLE IF NOT EXISTS experiment_sessions (
    id              TEXT PRIMARY KEY,
    device_id       TEXT REFERENCES devices (id) ON DELETE SET NULL,
    title           TEXT NOT NULL,
    objective       TEXT,
    description     TEXT,
    status          TEXT NOT NULL DEFAULT 'in_progress'
                    CHECK (status IN ('in_progress', 'successful', 'failed', 'abandoned')),
    started_at      TEXT,
    completed_at    TEXT,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

-- ----------------------------------------------------------- change_records
-- outcome and disposition are INDEPENDENT by design:
--   outcome     = what happened when the change was attempted
--                 (attempted / succeeded / failed)
--   disposition = what is true about the change NOW
--                 (unknown / active / reverted / superseded)
-- Example: a directory junction created successfully (outcome = succeeded)
-- that is later removed keeps outcome = 'succeeded' and moves to
-- disposition = 'reverted'. Never overwrite outcome to record a revert.
CREATE TABLE IF NOT EXISTS change_records (
    id                  TEXT PRIMARY KEY,
    device_id           TEXT REFERENCES devices (id) ON DELETE SET NULL,
    session_id          TEXT REFERENCES experiment_sessions (id) ON DELETE SET NULL,
    journal_entry_id    TEXT REFERENCES journal_entries (id) ON DELETE SET NULL,
    target              TEXT NOT NULL,
    action              TEXT NOT NULL,
    outcome             TEXT NOT NULL
                        CHECK (outcome IN ('attempted', 'succeeded', 'failed')),
    disposition         TEXT NOT NULL DEFAULT 'unknown'
                        CHECK (disposition IN ('unknown', 'active', 'reverted', 'superseded')),
    command             TEXT,
    before_state        TEXT,
    after_state         TEXT,
    undo_instructions   TEXT,
    occurred_at         TEXT,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

-- ------------------------------------------------------------ configurations
-- Configuration history is append-only in spirit. A configuration must NOT
-- become "confirmed" merely because a command ran: verification_status
-- defaults to 'unverified' and only becomes 'verified' when the user (or an
-- explicit verification step they record) confirms the state.
-- Superseding a configuration = INSERT a new row and UPDATE the old row's
-- status to 'superseded' with effective_until set. NEVER UPDATE the old
-- row's value in place. This is enforced by application convention (see
-- Db::supersede_configuration) and documented in docs/ARCHITECTURE.md;
-- no trigger blocks updates, because a future verified-correction workflow
-- may legitimately need to amend metadata (status, verification) on a row.
CREATE TABLE IF NOT EXISTS configurations (
    id                  TEXT PRIMARY KEY,
    device_id           TEXT REFERENCES devices (id) ON DELETE SET NULL,
    source_change_id    TEXT REFERENCES change_records (id) ON DELETE SET NULL,
    name                TEXT NOT NULL,
    category            TEXT,
    value               TEXT NOT NULL CHECK (json_valid(value)),
    status              TEXT NOT NULL DEFAULT 'unknown'
                        CHECK (status IN ('active', 'superseded', 'removed', 'unknown')),
    verification_status TEXT NOT NULL DEFAULT 'unverified'
                        CHECK (verification_status IN ('unverified', 'verified', 'failed')),
    verified_at         TEXT,
    effective_from      TEXT,
    effective_until     TEXT,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

-- ------------------------------------------------------------------ software
CREATE TABLE IF NOT EXISTS software (
    id                  TEXT PRIMARY KEY,
    name                TEXT NOT NULL,
    description         TEXT,
    purpose             TEXT,
    official_website    TEXT,
    why_useful          TEXT,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

-- --------------------------------------------------- software_installations
-- Deliberately NO UNIQUE constraint on (software_id, device_id, version).
-- A user can install, uninstall, and reinstall the same version; each of
-- those is a separate historical fact and must be preserved as its own row.
-- Deduplication, if ever needed, is a query concern, not a schema one.
CREATE TABLE IF NOT EXISTS software_installations (
    id                  TEXT PRIMARY KEY,
    software_id         TEXT NOT NULL REFERENCES software (id) ON DELETE CASCADE,
    device_id           TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
    version             TEXT,
    status              TEXT NOT NULL DEFAULT 'unknown'
                        CHECK (status IN ('installed', 'uninstalled', 'unknown')),
    installed_at        TEXT,
    removed_at          TEXT,
    last_verified_at    TEXT,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

-- ----------------------------------------------------------- knowledge_items
CREATE TABLE IF NOT EXISTS knowledge_items (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    title           TEXT NOT NULL,
    content         TEXT NOT NULL,
    platform        TEXT CHECK (platform IS NULL OR platform IN ('windows', 'macos')),
    source_url      TEXT,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

-- --------------------------------------------------------------- attachments
-- Files live on the filesystem under attachments/; the database stores
-- metadata plus a RELATIVE path only -- never a blob, never an absolute
-- path (absolute paths break the day the data directory moves).
CREATE TABLE IF NOT EXISTS attachments (
    id                  TEXT PRIMARY KEY,
    original_filename   TEXT NOT NULL,
    relative_path       TEXT NOT NULL UNIQUE,
    mime_type           TEXT,
    size_bytes          INTEGER,
    sha256              TEXT,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

-- ------------------------------------------- attachment links (junction tables)
-- No polymorphic owner_id column: a single (owner_type, owner_id) pair
-- cannot carry a real foreign key, so nothing would stop a link from
-- pointing at a deleted entry. Each linkable entity gets its own junction
-- table with true foreign keys and CASCADE deletes instead.
CREATE TABLE IF NOT EXISTS journal_entry_attachments (
    journal_entry_id    TEXT NOT NULL REFERENCES journal_entries (id) ON DELETE CASCADE,
    attachment_id       TEXT NOT NULL REFERENCES attachments (id) ON DELETE CASCADE,
    PRIMARY KEY (journal_entry_id, attachment_id)
);

CREATE TABLE IF NOT EXISTS change_record_attachments (
    change_record_id    TEXT NOT NULL REFERENCES change_records (id) ON DELETE CASCADE,
    attachment_id       TEXT NOT NULL REFERENCES attachments (id) ON DELETE CASCADE,
    PRIMARY KEY (change_record_id, attachment_id)
);

CREATE TABLE IF NOT EXISTS knowledge_item_attachments (
    knowledge_item_id   TEXT NOT NULL REFERENCES knowledge_items (id) ON DELETE CASCADE,
    attachment_id       TEXT NOT NULL REFERENCES attachments (id) ON DELETE CASCADE,
    PRIMARY KEY (knowledge_item_id, attachment_id)
);

-- ---------------------------------------------------------------------- tags
CREATE TABLE IF NOT EXISTS tags (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE COLLATE NOCASE,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS journal_entry_tags (
    journal_entry_id    TEXT NOT NULL REFERENCES journal_entries (id) ON DELETE CASCADE,
    tag_id              TEXT NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    PRIMARY KEY (journal_entry_id, tag_id)
);

CREATE TABLE IF NOT EXISTS knowledge_item_tags (
    knowledge_item_id   TEXT NOT NULL REFERENCES knowledge_items (id) ON DELETE CASCADE,
    tag_id              TEXT NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    PRIMARY KEY (knowledge_item_id, tag_id)
);

-- -------------------------------------------------------- entry_relationships
CREATE TABLE IF NOT EXISTS entry_relationships (
    id                  TEXT PRIMARY KEY,
    from_entry_id       TEXT NOT NULL REFERENCES journal_entries (id) ON DELETE CASCADE,
    to_entry_id         TEXT NOT NULL REFERENCES journal_entries (id) ON DELETE CASCADE,
    relationship_type   TEXT NOT NULL
                        CHECK (relationship_type IN
                               ('explains', 'relates_to', 'supersedes', 'caused_by', 'part_of')),
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL,
    CHECK (from_entry_id <> to_entry_id)
);

-- -------------------------------------------------------------------- indexes
CREATE INDEX IF NOT EXISTS idx_journal_entries_device
    ON journal_entries (device_id, occurred_at);
CREATE INDEX IF NOT EXISTS idx_change_records_device
    ON change_records (device_id, occurred_at);
CREATE INDEX IF NOT EXISTS idx_change_records_session
    ON change_records (session_id);
CREATE INDEX IF NOT EXISTS idx_change_records_entry
    ON change_records (journal_entry_id);
CREATE INDEX IF NOT EXISTS idx_configurations_device
    ON configurations (device_id, name, status);
CREATE INDEX IF NOT EXISTS idx_software_installations
    ON software_installations (software_id, device_id);
CREATE INDEX IF NOT EXISTS idx_experiment_sessions_device
    ON experiment_sessions (device_id);
CREATE INDEX IF NOT EXISTS idx_knowledge_items_kind
    ON knowledge_items (kind, platform);

-- ------------------------------------------------------------------ FTS5
-- External-content FTS5 tables. The indexed text lives in the source
-- tables; the FTS tables hold only the inverted index. Triggers below
-- keep them in sync on INSERT / UPDATE / DELETE.
CREATE VIRTUAL TABLE IF NOT EXISTS journal_entries_fts USING fts5(
    title, description, reason, procedure, outcome,
    content = 'journal_entries', content_rowid = 'rowid'
);

CREATE VIRTUAL TABLE IF NOT EXISTS knowledge_items_fts USING fts5(
    title, content,
    content = 'knowledge_items', content_rowid = 'rowid'
);

CREATE TRIGGER IF NOT EXISTS journal_entries_fts_ai
AFTER INSERT ON journal_entries BEGIN
    INSERT INTO journal_entries_fts (rowid, title, description, reason, procedure, outcome)
    VALUES (new.rowid, new.title, new.description, new.reason, new.procedure, new.outcome);
END;

CREATE TRIGGER IF NOT EXISTS journal_entries_fts_ad
AFTER DELETE ON journal_entries BEGIN
    INSERT INTO journal_entries_fts (journal_entries_fts, rowid, title, description, reason, procedure, outcome)
    VALUES ('delete', old.rowid, old.title, old.description, old.reason, old.procedure, old.outcome);
END;

CREATE TRIGGER IF NOT EXISTS journal_entries_fts_au
AFTER UPDATE ON journal_entries BEGIN
    INSERT INTO journal_entries_fts (journal_entries_fts, rowid, title, description, reason, procedure, outcome)
    VALUES ('delete', old.rowid, old.title, old.description, old.reason, old.procedure, old.outcome);
    INSERT INTO journal_entries_fts (rowid, title, description, reason, procedure, outcome)
    VALUES (new.rowid, new.title, new.description, new.reason, new.procedure, new.outcome);
END;

CREATE TRIGGER IF NOT EXISTS knowledge_items_fts_ai
AFTER INSERT ON knowledge_items BEGIN
    INSERT INTO knowledge_items_fts (rowid, title, content)
    VALUES (new.rowid, new.title, new.content);
END;

CREATE TRIGGER IF NOT EXISTS knowledge_items_fts_ad
AFTER DELETE ON knowledge_items BEGIN
    INSERT INTO knowledge_items_fts (knowledge_items_fts, rowid, title, content)
    VALUES ('delete', old.rowid, old.title, old.content);
END;

CREATE TRIGGER IF NOT EXISTS knowledge_items_fts_au
AFTER UPDATE ON knowledge_items BEGIN
    INSERT INTO knowledge_items_fts (knowledge_items_fts, rowid, title, content)
    VALUES ('delete', old.rowid, old.title, old.content);
    INSERT INTO knowledge_items_fts (rowid, title, content)
    VALUES (new.rowid, new.title, new.content);
END;
