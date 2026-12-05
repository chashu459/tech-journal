-- TechJournal migration 0004 — experiment session outcome
--
-- Adds the one session field the Experiment Sessions milestone needs
-- that migration 0001 did not have:
--   * outcome — summary of the final result, recorded when a session
--     is closed (successful / failed / abandoned) and cleared when
--     the session is reopened, unless a revised outcome is supplied.
--     NULL while a session is in progress (or when a reopen clears it).
--
-- Nothing else about the session changes: `objective` (the seed's
-- one-line aim) stays as-is, `description` stays the longer
-- "what are you trying to accomplish" text, and the four statuses
-- are unchanged. No separate archived session state is introduced.
--
-- Indexes: sessions are listed in-progress first, then by most
-- recently updated, so (status, updated_at) earns an index; the
-- session timeline reads entries by session, so the existing
-- idx_journal_entries_session gains an occurred_at/created_at
-- companion for the chronological sort.

PRAGMA foreign_keys = ON;

ALTER TABLE experiment_sessions ADD COLUMN outcome TEXT;

CREATE INDEX IF NOT EXISTS idx_experiment_sessions_status
    ON experiment_sessions (status, updated_at);
CREATE INDEX IF NOT EXISTS idx_journal_entries_session_timeline
    ON journal_entries (session_id, occurred_at, created_at);
