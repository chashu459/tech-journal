# Architecture

## Layers

```text
React frontend (src/)
      │  invoke() — Tauri commands, JSON only
      ▼
Tauri commands (src-tauri/src/commands.rs) — thin wrappers, no SQL
      │
      ▼
Db (src-tauri/src/db.rs) — all SQLite access, migrations, transactions
      │
      ▼
SQLite file (rusqlite, bundled) + filesystem attachments (paths.rs)
```

Rules:

1. **The Rust backend owns all database access and business logic.**
   The frontend never opens SQLite, never runs SQL, and never reads the
   database file. It only calls Tauri commands.
2. **Commands are thin.** A command takes typed input, calls one `Db`
   method, and maps errors to strings. No business rules live there.
3. **Persistence is behind one abstraction (`Db`).** Everything the app
   does with data goes through `Db` methods. This is what makes a later
   encrypted-database swap (SQLCipher) a contained change instead of a
   rewrite.
4. **Platform-specific code is isolated** in `paths.rs` (data-directory
   resolution) and in Tauri's platform layer. The data model has no
   platform-specific tables or columns — a Windows device is a row with
   `platform = 'windows'`, nothing more.

## Data model

Schema: `src-tauri/migrations/0001_initial.sql`. Entities:

- `devices` — one row per computer. Identity is the UUID; the optional
  `device_identifier` is opaque and never trusted as identity, because
  an OS reinstall can change OS-issued identifiers.
- `journal_entries` — deliberately documented information; `device_id`
  is nullable for general knowledge.
- `experiment_sessions` — groups related troubleshooting attempts.
- `change_records` — individual attempted modifications. `outcome`
  (what happened when attempted) and `disposition` (what is true now)
  are independent columns — see below.
- `configurations` — known configuration states, JSON `value`, with a
  verification status that is never auto-confirmed.
- `software` + `software_installations` — software catalog vs.
  per-device installs. No unique constraint on
  `(software_id, device_id, version)` so reinstall history is preserved.
- `knowledge_items` — reusable, mostly device-independent knowledge.
- `attachments` — file metadata only; files live under `attachments/`.
- `tags`, `journal_entry_tags`, `knowledge_item_tags`.
- `entry_relationships` — typed links between journal entries.

### IDs and timestamps

- Every domain table: `id TEXT PRIMARY KEY`, a UUID v4 string generated
  in Rust at insert time. No integer autoincrement IDs anywhere.
- Every table: `created_at` / `updated_at`, TEXT ISO-8601 UTC
  (`2026-12-04T20:00:00Z`). TEXT was chosen over INTEGER epoch for
  readability and debuggability (you can read a database dump directly);
  the sync trade-off is noted in `docs/DECISIONS.md`.

### Outcome vs. disposition (change_records)

These two columns answer different questions and must never be conflated:

| Column | Question | Values |
|---|---|---|
| `outcome` | What happened when the change was attempted? | attempted / succeeded / failed |
| `disposition` | What is true about the change now? | unknown / active / reverted / superseded |

Example: a directory junction created successfully (`outcome =
'succeeded'`) that is later removed keeps `outcome = 'succeeded'` and
moves to `disposition = 'reverted'`. The code path that changes a
disposition (`Db::update_change_disposition`) deliberately does not
touch `outcome`.

### Configuration history

A configuration is never confirmed merely because a command ran:
`verification_status` defaults to `'unverified'` and only becomes
`'verified'` when the state is actually checked and recorded.

Superseding a configuration means: insert a new row, mark the old row
`'superseded'` with `effective_until` set — in one transaction
(`Db::supersede_configuration`). The old row's `value` is never edited
in place. This is enforced by application convention, not by a trigger,
because a future verified-correction workflow may legitimately need to
amend a row's metadata; the rule is documented here and in the schema
comments, and covered by a test.

### Attachments: why junction tables, not a polymorphic owner

A single `attachments(owner_type, owner_id)` design cannot carry a real
foreign key — nothing would stop a link from pointing at a deleted
entry, and every query would need a type switch. Instead there is one
junction table per linkable entity, each with true foreign keys:

- `journal_entry_attachments`
- `change_record_attachments`
- `knowledge_item_attachments`

Deleting an entry cascades its link rows, never the attachment row
itself. Files live on disk under `attachments/`; the database stores a
`relative_path` (UNIQUE) and never a blob or an absolute path.

## Migrations

- One SQL file per version in `src-tauri/migrations/`, named
  `NNNN_name.sql`, applied in order.
- The runner (`Db::run_migrations`) is hand-rolled: a
  `schema_migrations(version, applied_at)` table records applied
  versions; each migration runs inside a transaction; re-running is a
  no-op, so migrations are repeatable and idempotent.
- No migration crate was added — one table plus one `include_str!` per
  migration is the entire mechanism, and it keeps the dependency list
  minimal. When migration 0002 is added, append its constant and extend
  the version list in `db.rs`.

## Full-text search (FTS5)

- `journal_entries_fts` (title, description, reason, procedure, outcome)
  and `knowledge_items_fts` (title, content) are **external-content**
  FTS5 tables: the text lives in the source tables, the FTS tables hold
  only the inverted index.
- INSERT / UPDATE / DELETE triggers on the source tables keep the index
  in sync. An UPDATE trigger deletes the old FTS row and inserts the
  new one (the standard external-content pattern).
- Queries go through `Db::search_journal_entries` /
  `Db::search_knowledge_items`, which tokenise user input into plain
  words and AND them as quoted phrases — user input can never break
  FTS5 query syntax or inject operators.
- The bundled-SQLite feature of rusqlite guarantees FTS5 is compiled
  in, regardless of the SQLite the host OS ships.

## Connection settings

Every connection is opened with:

- `PRAGMA foreign_keys = ON` — integrity is enforced, not assumed.
- `PRAGMA journal_mode = WAL` — readers don't block the writer; better
  crash behaviour than rollback-journal mode.
- `PRAGMA synchronous = NORMAL` — safe with WAL for a single-user app.
- `PRAGMA busy_timeout = 5000` — tolerate brief contention.

## File layout

```text
~/Library/Application Support/TechJournal/   (macOS)
  database/techjournal.db
  attachments/
  backups/
  config/
```

Resolved in `paths.rs` from the OS application-data directory
(`dirs::data_dir()`), with a `TECHJOURNAL_DATA_DIR` environment
override for development and tests. Attachments are addressed by
relative path so the whole tree can move.

Backup design (for a later milestone): copy the database file and the
`attachments/` tree together, with the database copied via SQLite's
backup API or after a checkpoint, so the two stay consistent. Not
implemented in Milestone 1.

## Encryption

**Current state: the database file is plaintext SQLite.** There is no
custom cryptography in this codebase, no passwords, tokens, or secrets
are stored, and none should be added without a design review.

Interim protection is whole-disk encryption (FileVault on macOS). That
protects the file when the machine is off, and does nothing once the
machine is unlocked and running — anyone (or any process) who can read
the file can read its contents.

The mitigation is structural: all database access goes through the `Db`
abstraction, so SQLCipher (or another encrypted SQLite implementation)
can replace the rusqlite backend later without changing callers or the
frontend. That swap needs a key-management design first (where the key
lives, how it is derived, what happens if it is lost) — see
`docs/DECISIONS.md`. Do not bolt encryption onto the current code
without that design.

## What this architecture deliberately excludes

- Automatic activity monitoring (no shell-history, keystroke,
  clipboard, filesystem, registry, or config collection) — out of scope
  by design, not by omission.
- Synchronization and conflict resolution — the schema is
  sync-*ready* (UUIDs, UTC timestamps) but not sync-*capable*; see
  `docs/DECISIONS.md` for why `updated_at` alone is not enough.
- Event sourcing — the append-only configuration history and the
  outcome/disposition split give the auditability this app needs
  without a full event log.
