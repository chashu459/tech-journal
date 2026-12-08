-- Migration 0011: simplify the session lifecycle to In progress / Ended.
--
-- A session is a period of work, not a task that succeeds or fails, so
-- the three terminal statuses (successful / failed / abandoned) collapse
-- into one: `ended`. Ending a session only records its end time; the
-- retrospective is separate content (see below), never a verdict.
--
--   * status: 'in_progress' stays; 'successful', 'failed', 'abandoned'
--     all become 'ended'. No session is deleted, no other column changes.
--   * outcome: preserved verbatim on every row. It no longer means "the
--     final result of a verdict" — it is the session's retrospective
--     text, editable any time (see docs/DECISIONS.md, "Session Workflow
--     and Activity UX Refinement"). Nothing is discarded: a session
--     closed as successful with "Drive rebuilt." keeps exactly that text
--     as its retrospective.
--
-- SQLite cannot change a CHECK constraint in place, so the table is
-- recreated with the new CHECK and the data copied across. This needs
-- foreign-key enforcement OFF while the table is swapped: with FKs on,
-- DROP TABLE would first delete the session rows, cascading into
-- experiment_session_commands / command_groups /
-- session_active_periods and nulling journal_entries.session_id and
-- change_records.session_id (verified empirically, 2026-12-07). The
-- migration runner disables FK enforcement for the duration of each
-- migration transaction and restores it afterwards, so this file
-- relies on that — it does NOT issue its own PRAGMA (a no-op inside
-- the runner's transaction anyway). The two indexes on the table
-- (device, status+updated_at) are dropped with the table and recreated
-- here with the same definitions.
--
-- Backups: a v10 backup restored into this build migrates through
-- this file on its staged copy, so old terminal sessions become
-- 'ended' with their outcome intact. Row counts do not change — no
-- rows are added or removed — so COUNTED_TABLES verification is
-- unaffected. A v11 backup is newer-schema for older builds and is
-- rejected there, as before.

CREATE TABLE experiment_sessions_new (
    id              TEXT PRIMARY KEY,
    device_id       TEXT REFERENCES devices (id) ON DELETE SET NULL,
    title           TEXT NOT NULL,
    objective       TEXT,
    description     TEXT,
    status          TEXT NOT NULL DEFAULT 'in_progress'
                    CHECK (status IN ('in_progress', 'ended')),
    started_at      TEXT,
    completed_at    TEXT,
    outcome         TEXT,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

INSERT INTO experiment_sessions_new
    (id, device_id, title, objective, description, status,
     started_at, completed_at, outcome, created_at, updated_at)
SELECT id, device_id, title, objective, description,
       CASE WHEN status = 'in_progress' THEN 'in_progress' ELSE 'ended' END,
       started_at, completed_at, outcome, created_at, updated_at
FROM experiment_sessions;

DROP TABLE experiment_sessions;

ALTER TABLE experiment_sessions_new RENAME TO experiment_sessions;

CREATE INDEX IF NOT EXISTS idx_experiment_sessions_device
    ON experiment_sessions (device_id);
CREATE INDEX IF NOT EXISTS idx_experiment_sessions_status
    ON experiment_sessions (status, updated_at);
