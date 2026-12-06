-- Migration 0009: command associations — two independent many-to-many
-- junction tables linking captured commands to journal entries and to
-- experiment sessions.
--
-- A captured command is an observation, not a journal entry: linking
-- one to an entry or a session only records that the user judged it
-- relevant to that work. The links are explicit, reversible, and
-- independent:
-- * a command can be linked to many entries and many sessions;
-- * an entry or a session can hold many commands;
-- * linking a command to an entry that belongs to a session does NOT
--   create a direct session link — the session view derives the
--   inherited commands from its entries at read time, so the two
--   kinds of association stay independent and a command linked both
--   ways is shown once, with both sources.
-- * associations use command ids only and never depend on device_id:
--   commands with a NULL device_id link exactly like registered ones.
-- * nothing is ever linked automatically (no timestamp, device,
--   text, or membership matching) — see docs/DECISIONS.md.
--
-- All foreign keys cascade: deleting an entry, a session, or a
-- command removes only the association rows, never the other side.
-- The composite primary keys prevent duplicate associations. No
-- existing table is touched and no data is rewritten, so the
-- migration is non-destructive. There is no implicit entry↔session
-- link stored here: entry membership in a session is still the
-- journal_entries.session_id column alone.

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS journal_entry_commands (
    journal_entry_id TEXT NOT NULL REFERENCES journal_entries(id) ON DELETE CASCADE,
    command_id TEXT NOT NULL REFERENCES command_activity(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    PRIMARY KEY (journal_entry_id, command_id)
);
CREATE INDEX IF NOT EXISTS idx_journal_entry_commands_command
    ON journal_entry_commands(command_id, journal_entry_id);

CREATE TABLE IF NOT EXISTS experiment_session_commands (
    session_id TEXT NOT NULL REFERENCES experiment_sessions(id) ON DELETE CASCADE,
    command_id TEXT NOT NULL REFERENCES command_activity(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    PRIMARY KEY (session_id, command_id)
);
CREATE INDEX IF NOT EXISTS idx_experiment_session_commands_command
    ON experiment_session_commands(command_id, session_id);
