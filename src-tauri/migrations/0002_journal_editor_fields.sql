-- TechJournal migration 0002 — journal editor fields
--
-- Adds the three columns the Milestone 2 journal editor needs:
--   * commands    — multiline text, stored only, NEVER executed.
--   * file_paths  — JSON array of strings (paths the user typed or pasted).
--   * session_id  — direct link from an entry to an experiment session.
--
-- Why session_id is a genuine gap, not a nicety: migration 0001 lets a
-- change_record point at a session and at an entry, but there was no way
-- for an entry to link a session directly. The editor must let the user
-- pick "this entry belongs to session X" without inventing a change
-- record for it, so the link lives on journal_entries itself, with
-- ON DELETE SET NULL (deleting a session must not destroy the entry).
--
-- FTS: the `commands` column is deliberately NOT added to the
-- journal_entries_fts table. External-content FTS5 tables cannot gain a
-- column with ALTER TABLE; doing it properly means dropping and
-- rebuilding the FTS table and all three triggers, which risks the
-- search index on existing databases for a column whose content (shell
-- fragments, flags, paths) tokenises poorly and is rarely what a user
-- searches for. Commands remain findable through the entry's title /
-- description / procedure text. If command search is ever wanted, it
-- should be a dedicated rebuild migration with a test that rebuilds the
-- index and verifies old rows are still searchable. See docs/DECISIONS.md.

PRAGMA foreign_keys = ON;

ALTER TABLE journal_entries ADD COLUMN commands TEXT;
ALTER TABLE journal_entries ADD COLUMN file_paths TEXT
    CHECK (file_paths IS NULL OR json_valid(file_paths));
ALTER TABLE journal_entries ADD COLUMN session_id TEXT
    REFERENCES experiment_sessions (id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_journal_entries_session
    ON journal_entries (session_id);
