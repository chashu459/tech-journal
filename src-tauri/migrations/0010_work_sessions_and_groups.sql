-- Migration 0010: automatic work sessions + retrospective command groups.
--
-- Automatic work sessions (see docs/DECISIONS.md, "Command Capture &
-- Session Workflow Improvements"): while a session is active, newly
-- captured commands on its primary device are automatically linked
-- to it. The link is decided at drain time from stored timestamps,
-- so the rule must survive start/close/reopen cycles — a session
-- can have several active periods (one per start/reopen). The
-- session row's started_at/completed_at cannot represent that, so
-- active periods live in their own table:
--   session_active_periods (session_id, started_at, ended_at)
-- A command associates with a session iff the command's device is
-- the session's primary device and its occurred_at falls inside an
-- open period (started_at <= occurred_at < ended_at, or ended_at
-- is NULL while the session is active). Pre-existing in_progress
-- sessions get one open period backfilled from started_at, so they
-- become active under the same rule — no silent special-casing.
--
-- Command groups (retrospective organization of a session's
-- commands, after it closes): session-scoped groups with a
-- junction table. One group per command per session (move
-- semantics); a group never spans sessions; a command can only be
-- grouped if it is associated with the session (enforced in the
-- backend, not the schema).

CREATE TABLE session_active_periods (
    id         INTEGER PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES experiment_sessions(id) ON DELETE CASCADE,
    started_at TEXT NOT NULL,
    ended_at   TEXT,
    CHECK (ended_at IS NULL OR ended_at >= started_at)
);
CREATE INDEX idx_session_active_periods_session
    ON session_active_periods(session_id);

-- Every pre-existing in_progress session is active from its start:
-- one open period per such session, so automatic association applies
-- to them under the same rule as sessions started after this change.
-- started_at is normally never NULL for a session created through
-- the app, but hand-built or very old rows can have it NULL — fall
-- back to created_at (also NOT NULL) rather than failing the
-- migration on a NULL.
INSERT INTO session_active_periods (session_id, started_at, ended_at)
SELECT id, COALESCE(started_at, created_at), NULL FROM experiment_sessions
WHERE status = 'in_progress';

CREATE TABLE command_groups (
    id          TEXT PRIMARY KEY,
    session_id  TEXT NOT NULL REFERENCES experiment_sessions(id) ON DELETE CASCADE,
    title       TEXT NOT NULL,
    description TEXT,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    CHECK (title <> '')
);
CREATE INDEX idx_command_groups_session
    ON command_groups(session_id);

CREATE TABLE command_group_commands (
    group_id   TEXT NOT NULL REFERENCES command_groups(id) ON DELETE CASCADE,
    command_id TEXT NOT NULL REFERENCES command_activity(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    PRIMARY KEY (group_id, command_id)
);
CREATE INDEX idx_command_group_commands_command
    ON command_group_commands(command_id);
