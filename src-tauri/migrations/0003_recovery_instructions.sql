-- TechJournal migration 0003 — entry-level recovery instructions
--
-- Adds one column to journal_entries:
--   * recovery_instructions — how to undo or repair this change:
--     the reverse steps, the command that removes it, what to check
--     first, what never to do (e.g. never `del` a junction path).
--
-- Why a new column, not a reuse: change_records already have
-- `undo_instructions`, but those belong to one attempted change.
-- The quick-entry design (see docs/DECISIONS.md) surfaces
-- "+ Add recovery instructions" on the entry itself, and an entry
-- often summarises several changes — the entry-level note is where a
-- future reader looks first when something breaks. It is distinct
-- from `outcome` (what happened) and `procedure` (what was done).
--
-- FTS: deliberately NOT added to journal_entries_fts, same reasoning
-- as `commands` in migration 0002 — external-content FTS5 tables
-- cannot gain a column with ALTER TABLE, and recovery text is found
-- through the entry's title / description / procedure.

PRAGMA foreign_keys = ON;

ALTER TABLE journal_entries ADD COLUMN recovery_instructions TEXT;
