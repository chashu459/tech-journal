-- Migration 0008: deterministic execution order for captured commands.
--
-- Commands executed within the same second previously sorted by
-- random UUID (`ORDER BY occurred_at DESC, id DESC`), so the list
-- order was arbitrary. `seq` is a monotonic per-insert sequence:
-- new drains assign `MAX(seq) + 1`, incremented per inserted row
-- inside the drain transaction, and the list orders by
-- `occurred_at DESC, seq DESC`.
--
-- Historical rows get `seq = rowid`: rowid is the original insertion
-- order, which is the best reconstruction available — two commands
-- with the same timestamp keep the order they were drained in, and
-- commands from different drains keep drain order. It cannot recover
-- the true execution order of same-second commands that arrived in
-- one batch (their queue order is not stored), only their drain order.
--
-- The index is deliberately NOT unique: two application processes
-- draining at the same instant can compute the same `MAX(seq) + 1`.
-- A unique index would turn that race into a swallowed insert (the
-- ingestion uses `INSERT OR IGNORE`, which cannot distinguish a seq
-- collision from a genuine duplicate id). A duplicated seq only
-- degrades ordering between those two rows to the id tiebreak —
-- the pre-existing behaviour for that vanishingly rare case — and
-- no command is ever lost.
ALTER TABLE command_activity ADD COLUMN seq INTEGER NOT NULL DEFAULT 0;
UPDATE command_activity SET seq = rowid;
CREATE INDEX IF NOT EXISTS idx_command_activity_seq ON command_activity(seq);
