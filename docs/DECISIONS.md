# Decisions, outstanding questions, and assumptions

## Decisions made in Milestone 1

### rusqlite, not SQLx

SQLx would force an async runtime (tokio) and compile-time query
checking that needs a live `DATABASE_URL` at build time — disproportionate
for a local-first, single-user app where every query is simple and
synchronous. rusqlite is synchronous, has a small API surface, and fits
Tauri commands (which are themselves synchronous handlers) directly.
The `bundled` feature compiles SQLite from source, which guarantees
FTS5 is available regardless of the host OS's SQLite build. Cost: no
compile-time SQL checking; mitigated by the integration tests, which
exercise every query against real SQLite files.

### Hand-rolled migrations, not a migration crate

One `schema_migrations` table plus one `include_str!` per migration.
The mechanism is ~30 lines, has no dependencies, and is easy to reason
about. If migrations ever need checksums or down-migrations, revisit.

### Attachment linking: junction tables, not a polymorphic owner

The brief's "flexible association mechanism" was implemented as one
junction table per linkable entity (`journal_entry_attachments`,
`change_record_attachments`, `knowledge_item_attachments`), each with
true foreign keys. A polymorphic `(owner_type, owner_id)` column cannot
carry a foreign key, so dangling links would be possible and every
query would need a type switch. Cost: adding a new linkable entity
means adding a new junction table — an acceptable, explicit cost.

### No UNIQUE constraint on software_installations

`(software_id, device_id, version)` is deliberately not unique: install
→ uninstall → reinstall of the same version is real history and must be
preserved as separate rows. Deduplication is a query concern.

### UTC timestamps as TEXT ISO-8601, not INTEGER epoch

TEXT (`2026-12-04T20:00:00Z`) is human-readable in database dumps and
debugging, sorts correctly, and needs no conversion to inspect. Cost:
slightly larger storage and no native date arithmetic in SQLite without
`strftime` — acceptable for this app. If sync later needs
sub-second precision or monotonic ordering, revisit (see below).

### No event sourcing

The auditability the brief asks for is delivered by narrower means:
configuration history is append-only in spirit, and
`outcome`/`disposition` on change records are independent. A full
event log would add a second source of truth for little benefit at
this scale.

### Config history by convention, not by trigger

`supersede_configuration` inserts a new row and marks the old one
superseded in one transaction, but no database trigger forbids updating
an old row's `value`. A trigger would also block legitimate future
corrections to a row's metadata. The rule is documented in the schema,
in `ARCHITECTURE.md`, and covered by a test.

### FTS5 via triggers, not app-maintained indexing

External-content FTS5 tables with INSERT/UPDATE/DELETE triggers keep
the index correct even if a future code path writes to the tables
directly. The app never maintains the index by hand.

### Tauri bundle identifier: `com.chashu.techjournal`

Product name `TechJournal`. This is a guess at a sensible reverse-DNS
id based on the repo owner; confirm before the first real release build
— changing it later orphans the macOS data directory and Keychain items.

### Device identity is the UUID, not any OS identifier

`device_identifier` is optional, opaque, and UNIQUE only. Reinstalling
the OS must not orphan a device's history, so nothing in the app treats
an OS-issued identifier as identity.

## Genuine schema problems found in the brief and fixed

1. **Polymorphic attachment FK** — the brief warned about this; fixed
   with per-entity junction tables (above).
2. **Configuration overwrite** — a naive `UPDATE configurations SET
   value = …` would destroy history. Fixed with the supersede pattern
   (insert new + mark old superseded).
3. **Outcome/disposition conflation** — the brief's example (succeeded
   junction later removed) only works if the two are separate columns
   with separate update paths. Implemented and tested.
4. **Integer IDs** — the brief required UUIDs; implemented as TEXT
   primary keys generated in Rust, never in the database.
5. **Reinstall history** — a UNIQUE constraint on software
   installations would have silently collapsed reinstalls. Left out
   deliberately.

## Outstanding decisions (not decided in Milestone 1)

1. **Encryption / SQLCipher.** The database file is currently plaintext
   SQLite; FileVault is the only protection. Before any sensitive data
   goes in, decide: SQLCipher with a key in the macOS Keychain
   (per-machine key, lost if the Keychain entry is lost)? A
   user-supplied passphrase (usability + recovery questions)? Key
   derivation, backup of the key, and what happens on key loss all need
   answers before implementation. The `Db` abstraction is the seam.
2. **Synchronization design.** UUIDs + `updated_at` are necessary but
   NOT sufficient for sync: clocks skew, `updated_at` cannot order
   concurrent edits, and there is no delete tracking. A future sync
   design needs per-record version numbers (or vector clocks), tombstones
   for deletes, and a defined conflict policy (last-writer-wins per
   field? manual merge?). None of this is implemented; do not assume
   the current schema "just syncs".
3. **Backup/restore UX.** The layout reserves `backups/`, but the copy
   procedure (SQLite backup API vs. file copy after checkpoint, plus
   the `attachments/` tree, plus restore semantics) is not designed or
   implemented.
4. **Attachment file handling.** Milestone 1 stores metadata and links
   only. Copying a user-picked file into `attachments/`, naming
   collisions, deduplication by hash, and orphaned-file cleanup are
   not implemented.
5. **Entry types and knowledge kinds.** `entry_type` and `kind` are
   free TEXT in Milestone 1 (the brief gives no fixed enum). If a fixed
   vocabulary is wanted, add a CHECK constraint in a later migration —
   decide the vocabulary with real usage, not upfront.
6. **Multi-user / multi-profile.** The app assumes one user on one
   machine. No profiles, no access control.
7. **Windows support scope.** The data model represents Windows
   devices, but no Windows build, installer, or Windows-specific path
   handling exists yet. The NAS sync server is also entirely future work.
8. **Seed-data command in production builds.** `seed_icloud_scenario`
   is a Tauri command in Milestone 1, guarded only by the empty-DB
   check. Decide whether to strip it from release builds.

## Assumptions

- **Seed scenario is representative, not a verbatim log.** The two
  failed iCloud attempts (no supported setting; manual move) are
  plausible reconstructions of the investigation, labelled as such in
  `seed.rs`. The junction command, undo command, and verified
  configuration are the scenario's factual core.
- **iCloud for Windows version "15.0"** in the seed is representative;
  the exact version installed was not specified.
- **macOS is the initial target; this VM is Linux.** The Rust tests and
  frontend build are verified on Linux; the Tauri app bundle itself is
  verified by `cargo build` on Linux with the Tauri system libraries
  installed (see `docs/DEVELOPMENT.md`). A macOS build still needs to
  be run on a Mac before release.
- **No secrets are stored.** The app stores no passwords, tokens, or
  credentials in Milestone 1. If a future feature needs one, it goes in
  the OS credential store, never in SQLite.
- **Single writer.** The app assumes one process owns the database.
  WAL + `busy_timeout` tolerates brief contention but is not a
  multi-writer design.
