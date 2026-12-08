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

Shell hooks (src-tauri/shell/*.zsh|*.bash|*.ps1) — NOT part of the
invoke path: they append JSON lines to activity-queue/commands.jsonl,
and Db::drain_command_queue ingests them. See docs/COMMAND_CAPTURE.md.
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
   resolution), `device_detect.rs` (current-machine detection), and in
   Tauri's platform layer. The data model has no platform-specific
   tables or columns — a Windows device is a row with
   `platform = 'windows'`, nothing more.

## Frontend structure (Milestone 2)

```text
src/
  App.tsx            # shell: sidebar + section routing + theme + shared data
  styles.css         # CSS variables; light/dark via [data-theme] on <html>
  lib/
    api.ts           # the ONLY place that calls invoke() — one wrapper per command
    types.ts         # mirrors of the Rust models (field-for-field)
    dates.ts         # the ONE date strategy: UTC ISO-8601 stored, local time displayed
  components/
    Sidebar.tsx      # nav, New Entry, device filter, theme toggle
    JournalPage.tsx  # header + search + FilterBar + EntryList + empty states
    EntryList.tsx    # chronological groups: Today / Yesterday / Earlier This Week / Earlier
    EntryCard.tsx    # one row: title, preview, type, device, date, tags, experiment badge
    EntryEditor.tsx  # create/edit; collapsible "More details"; dirty protection
    EntryDetail.tsx  # read-only sections, shown only when they have content
    DevicesPage.tsx  # device list + counts + register/edit/retire/delete + form
    FilterBar.tsx    # device / type / status / tag / date-range filters
    TagInput.tsx     # free-form tags, Enter/comma to add
    EmptyState.tsx / PlaceholderPage.tsx
    ActivityPage.tsx # captured commands: filters, list, drain status, clear-all
    CommandDetail.tsx # one command: full metadata, delete
    SettingsPage.tsx # collection on/off/pause, integrations, exclusions, queue
```

`App` also owns the collection settings (for the sidebar's collecting
dot) and drains the command queue on launch and every 30s while open,
so commands captured while the app was closed appear without a manual
refresh. A failed drain is silent there — the Activity view's Refresh
button surfaces errors, and the queue file keeps the lines for the
next attempt.

The Activity view is a compact one-row-per-command history
(`ActivityPage.tsx` + `CommandDetail.tsx`): checkbox multi-select
with Shift-click ranges, Select All over loaded visible rows only,
and bulk delete via `delete_command_activity_bulk` (one transaction,
returns the count). Exclusions can be added from a command's detail
view through the existing `set_collection_exclusions` path, with a
live match preview over the loaded rows; see `docs/DECISIONS.md`.
The GUI smoke test lives at `scripts/activity-smoke.js` (stubbed
Tauri backend, Playwright, serves the production build).

Rules:

- The frontend never touches SQLite and never calls `invoke()` outside
  `lib/api.ts`.
- No state-management library: `App` holds the shared lists (devices,
  sessions, tags, counts) and each page holds its own list state.
- Entry text is rendered as plain text with preserved line breaks
  (`white-space: pre-wrap`). There is no Markdown rendering — see
  `docs/DECISIONS.md`.

## Data model

Schema: `src-tauri/migrations/0001_initial.sql` through
`0010_work_sessions_and_groups.sql` (below). Current schema version is 10
(see `CURRENT_SCHEMA_VERSION` in `src-tauri/src/db.rs`). Entities:

- `devices` — one row per computer. Identity is the UUID; the
  `device_identifier` is the canonical hostname (lowercase, no
  trailing `.local`) used to match captured commands to their device
  row, and `raw_identifier` keeps the hostname exactly as reported.
  The UUID is the row's identity — an OS reinstall must not orphan
  the device's history — but matching runs on the canonical
  identifier; see `docs/COMMAND_CAPTURE.md`, "Device identity".
- `journal_entries` — deliberately documented information; `device_id`
  is nullable for general knowledge. Migration 0002 added `commands`
  (multiline text, never executed), `file_paths` (JSON array of
  strings), and `session_id` (direct link to an experiment session —
  0001 had no way for an entry to link a session except via a change
  record). `entry_type` is validated in Rust against six ids
  (`system_change`, `troubleshooting`, `software_discovery`,
  `configuration`, `technical_knowledge`, `general_note`); the seed's
  old free-form `'note'` became `'general_note'`.
- `experiment_sessions` — groups related troubleshooting attempts.
  Migration 0004 added `outcome` (summary of the final result, NULL
  while in progress). The session lifecycle lives in
  `Db::update_experiment_session`: closing stamps `completed_at` and
  preserves `started_at`; reopening clears `completed_at` and the
  outcome unless a revised one is supplied. Sessions are listed
  in-progress first, then most recently updated. The timeline is
  `Db::list_journal_entries_for_session`: chronological by
  `COALESCE(occurred_at, created_at)`, then `created_at`, then `id`,
  so identical timestamps still order deterministically; drafts and
  archived entries are included. Linking/unlinking entries is
  explicit (`link_entry_to_session` / `unlink_entry_from_session`);
  linking to the session an entry already has is a no-op, and the
  entry's content, status, and device are never touched by either.
  Deleting a session unlinks its entries via `ON DELETE SET NULL` —
  entries are never deleted with it.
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

### Patch semantics (UpdateJournalEntry)

`Update*` structs are all-`Option`: `None` means "leave unchanged".
That means a patch cannot clear a field to NULL by omission. The two
nullable links an editor must be able to clear — `device_id` and
`session_id` — have explicit flags instead (`clear_device_id`,
`clear_session_id`); text fields are cleared by sending an empty string
(stored as `""`, treated as absent by the detail view) and `file_paths`
by sending an empty array. This keeps `null` from meaning both
"unchanged" and "clear" at once.

### Journal list, detail, and attachments (Milestone 2)

- `Db::list_journal_entries_filtered` takes an `EntryFilters` struct
  (device, type, status, tag, date range, FTS query — all optional) and
  builds one SQL query; the FTS branch reuses the same safe tokeniser
  as search, and an empty query means no FTS filter. Results are
  newest-first by `COALESCE(occurred_at, created_at)`.
- `Db::get_journal_entry_detail` returns entry + tags + linked session
  + attachments + related entries in both directions, resolved to
  titles — one call for the detail view.
- Entry creation links tags in the same transaction as the insert
  (`create_journal_entry_with_tags`); updates replace tag links in the
  same transaction as the update. There is no path where an entry is
  saved with half its tags.
- `Db::add_attachment_for_entry` copies the picked file into
  `attachments/` under `<uuid>_<sanitised name>`, computes a real
  SHA-256 of the copied bytes (sha2 crate), and inserts the attachment
  row + junction link in one transaction; a failed DB write removes
  the copied file again, so there are no orphaned files. The file
  picker is the OS picker via tauri-plugin-dialog (`pick_attachment_file`
  command); the frontend also offers a manual path field as a fallback.
- `register_current_device` (in `commands.rs`, detection in
  `device_detect.rs`) maps `std::env::consts::OS` to the schema's
  platform enum, reads the hostname from `hostname` (macOS fallback:
  `scutil --get LocalHostName`), and is idempotent on
  `device_identifier = hostname`. On any OS other than macOS/Windows
  it fails with a clear message and registers nothing.

## Migrations

- One SQL file per version in `src-tauri/migrations/`, named
  `NNNN_name.sql`, applied in order.
- The runner (`Db::run_migrations`) is hand-rolled: a
  `schema_migrations(version, applied_at)` table records applied
  versions; each migration runs inside a transaction; re-running is a
  no-op, so migrations are repeatable and idempotent.
- No migration crate was added — one table plus one `include_str!` per
  migration is the entire mechanism, and it keeps the dependency list
  minimal. When a new migration is added, append its constant and
  extend the version list in `db.rs`.

Migration 0002 (`0002_journal_editor_fields.sql`) adds `commands`,
`file_paths`, and `session_id` to `journal_entries` (see above) and an
index on `session_id`. It deliberately does NOT add `commands` to the
FTS index: external-content FTS5 tables cannot gain a column via ALTER
TABLE, so that would mean dropping and rebuilding the FTS table and its
triggers on existing databases. Commands remain findable through the
entry's title/description/procedure text; a dedicated rebuild
migration with a test is the way to add command search later, if
wanted.

Migration 0003 (`0003_recovery_instructions.sql`) adds
`recovery_instructions` to `journal_entries` (entry-level undo/repair
notes; also left out of FTS, same reasoning).

Migration 0004 (`0004_session_outcome.sql`) adds `outcome` to
`experiment_sessions` and two indexes: `(status, updated_at)` for the
list order, and `(session_id, occurred_at, created_at)` for the
timeline sort.

Migration 0005 (`0005_command_activity.sql`) adds `command_activity`
(one row per finished terminal command — see
`docs/COMMAND_CAPTURE.md`) and `app_settings` (key/value application
preferences, currently collection settings). Indexes:
`(occurred_at DESC)` for the Activity list,
`(device_id, occurred_at DESC)` for per-device browsing, and
`(terminal_session_id, occurred_at ASC)` for terminal-session
grouping. Tests migrate a hand-built 0004 database to 5 and verify
old rows survive.

Migration 0006 (`0006_command_important.sql`) adds `important`
(INTEGER 0/1) to `command_activity` plus an index on
`(important, occurred_at DESC)` for the Important-only filter. The
flag is set at ingestion (the drain stars a command matching the
important lists in force then) or by hand from a command's detail
view — never computed from the current lists, so changing the lists
never rewrites history. Tests migrate a hand-built 0005 database to
6 and verify old rows read back unstarred. New commands:
`set_important_patterns`, `set_command_activity_important`;
`CommandFilters.important_only` filters server-side.

Migration 0007 (`0007_device_raw_identifier.sql`) adds
`raw_identifier` to `devices`: the hostname exactly as the machine
reported it at registration, kept for display and troubleshooting,
while `device_identifier` holds the canonical form (lowercase, no
trailing `.local`) used to match captured commands. Existing rows
are backfilled from the stored identifier. Tests migrate a
hand-built 0006 database to 7 and verify the backfill and that a
pre-canonicalisation row is still findable by its canonical form.

Migration 0008 (`0008_command_activity_seq.sql`) adds `seq` to
`command_activity`: a monotonic per-insert sequence assigned at
drain time (`MAX(seq) + 1` per row inside the drain transaction).
The Activity list orders by `occurred_at DESC, seq DESC`, so
commands executed in the same second appear in drain order instead
of by random UUID. Historical rows are backfilled with
`seq = rowid` (original insertion order). The index on `seq` is
deliberately not unique — two processes draining at the same instant
could compute the same next value, and a unique index would turn
that race into a swallowed insert (ingestion uses
`INSERT OR IGNORE`). Tests migrate a hand-built 0007 database to 8
and verify the backfill order, and that same-second commands list
in drain order with stable pagination. `CURRENT_SCHEMA_VERSION` is
8.

Migration 0009 (`0009_command_associations.sql`) adds two junction
tables, `journal_entry_commands` and `experiment_session_commands`,
linking captured commands to journal entries and to experiment
sessions (many-to-many both ways, composite primary keys so
duplicates cannot arise, all foreign keys `ON DELETE CASCADE` so
deleting an entry, a session, or a command removes only the
association rows). Manual links are explicit only; since migration
0010, sessions can also gain links automatically (see below) — both
are direct `experiment_session_commands` rows, keyed by command id,
never by device: commands with a NULL `device_id` link exactly like
registered ones.
A session's command list is the union of its direct links and the
commands linked to its entries, combined at read time (see
`Db::commands_for_session`); linking a command to an entry never
creates a direct session link. Association views order oldest-first
(`occurred_at ASC, seq ASC, id ASC`), unlike the newest-first
Activity list. Tests migrate a hand-built 0008 database to 9 and
verify old data survives, plus bulk-link atomicity, FK cascades,
and direct/inherited deduplication with source metadata.
`CURRENT_SCHEMA_VERSION` is 9.

Migration 0010 (`0010_work_sessions_and_groups.sql`) turns sessions
into automatic work sessions and adds retrospective command groups.
`session_active_periods` records one row per active period (open
while the session is active, `ended_at` NULL; closed when the
session closes) so a session that is started, closed, and reopened
has several periods — the session row's `started_at`/`completed_at`
cannot express that. At drain, a newly ingested command is
auto-associated with a session iff its device is the session's
primary device and its `occurred_at` falls inside an active period
(`started_at <= occurred_at < ended_at`, or `ended_at` NULL); the
rule is a pure function of stored timestamps, so commands captured
during a session but drained after it closed still associate, and
commands captured while closed but drained after a reopen do not.
Only one active session per device is enforced in the backend.
`command_groups` (session-scoped: title, optional description) plus
the `command_group_commands` junction give retrospective
organization: one group per command per session (move semantics),
membership requires the command to be in the session, and deleting
a group never deletes commands. The session's retrospective blurb
is the existing `outcome` field (relabeled "Retrospective" in the
UI). The migration backfills one open period for each pre-existing
`in_progress` session, so those auto-associate too.
`CURRENT_SCHEMA_VERSION` is 10.

Migration 0011 (`0011_session_ended_lifecycle.sql`) simplifies the
session lifecycle to In progress / Ended: a session is a period of
work, not a task that succeeds or fails. The three old terminal
statuses (`successful` / `failed` / `abandoned`) all map to `ended`;
the retrospective (`outcome`) is preserved verbatim and is now
content, not a verdict — ending only stamps `completed_at` and
closes the open active period, reopening clears `completed_at` and
opens a fresh period, and neither ever touches the retrospective.
The old terminal→terminal outcome rule and the
close-after-reopen blank-clears-outcome rule are both gone with the
verdicts. SQLite cannot change a CHECK in place, so the migration
recreates the table with the new CHECK and copies the rows across;
that required the migration runner to disable FK enforcement for
the duration of each migration transaction (restored afterwards,
even on failure) — with FKs on, `DROP TABLE` would cascade-delete
the session rows' relationships. No rows are added or removed, so
backup row-count verification is unaffected; a v10 backup restored
into this build migrates through 0011 on its staged copy.
`CURRENT_SCHEMA_VERSION` is 11.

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
    shell/               # installed hook scripts + collection-state files
  activity-queue/
    commands.jsonl       # spool: one JSON line per finished command
```

Resolved in `paths.rs` from the OS application-data directory
(`dirs::data_dir()`), with a `TECHJOURNAL_DATA_DIR` environment
override for development and tests. Attachments are addressed by
relative path so the whole tree can move.

Backup and Restore (implemented 2026-12-06; see
`docs/BACKUP_AND_RESTORE.md` and `docs/DECISIONS.md`): a manual,
versioned `.tjbackup` archive holding a `VACUUM INTO` database
snapshot, the attachment files, and the undrained queue file,
with a SHA-256 manifest — written to a temp file, independently
verified, then renamed into place. Restore validates first, keeps
a pre-restore safety backup in `backups/`, closes the live
connection before replacing files, and rolls back to the safety
backup on failure. The backup module is `src-tauri/src/backup.rs`
(archive format, manifest, validation); orchestration lives in
`Db::create_backup` / `Db::restore_backup` (`db.rs`) and the
dialog + command layer in `commands.rs`.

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
