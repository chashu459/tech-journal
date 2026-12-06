-- Stars on captured commands. A command is starred at ingestion when it
-- matches the important list in force at that moment, or starred
-- manually later from its detail view. Changing the important list
-- never changes stars on already-stored commands, so the flag is a
-- stored column, not computed from the current lists. Default 0 keeps
-- every pre-existing row unstarred.
ALTER TABLE command_activity
    ADD COLUMN important INTEGER NOT NULL DEFAULT 0 CHECK (important IN (0, 1));

CREATE INDEX idx_command_activity_important_occurred
    ON command_activity (important, occurred_at DESC);
