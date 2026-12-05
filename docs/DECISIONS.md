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

## Decisions made in Milestone 2

### Migration 0002: session_id was a genuine schema gap

Migration 0001 let a change record point at a session and at an entry,
but there was no way for an entry to link a session directly. The M2
editor must let the user pick "this entry belongs to session X" without
inventing a change record, so `journal_entries.session_id` (FK,
`ON DELETE SET NULL`) was added in 0002, along with `commands` (TEXT,
stored only, never executed) and `file_paths` (JSON array, `json_valid`
CHECK). The seed's main entry now links its session directly. No
sync/AI/monitoring tables or speculative columns were added.

### FTS: commands left out of the index, deliberately

External-content FTS5 tables cannot gain a column with ALTER TABLE;
adding `commands` would mean dropping and rebuilding the FTS table and
all three triggers on existing databases. The content (shell fragments,
flags, paths) tokenises poorly and is rarely what a search targets, so
0002 leaves the FTS table untouched and documents it in the migration
file. Commands stay findable via the entry's title/description/
procedure. A dedicated rebuild migration with a test is the route if
command search is ever wanted.

### Entry types standardised to six ids

M1 left `entry_type` free-form (`'troubleshooting'`, `'note'`). M2
validates it in Rust (`insert`/`update`) against six stable ids:
`system_change`, `troubleshooting`, `software_discovery`,
`configuration`, `technical_knowledge`, `general_note`. Labels are
frontend-only. The seed's follow-up entry moved from `'note'` to
`'general_note'`, and M1 tests using `'note'`/`'setup'` were updated.
The CHECK constraint was deliberately NOT added to the schema — the
Rust validation is the enforcement point, and a future vocabulary
change should not need a migration to relax a CHECK.

### Patch semantics: explicit clear flags, not null-overloading

`UpdateJournalEntry` keeps M1's "None = unchanged" semantics. Clearing
`device_id`/`session_id` needs the explicit `clear_device_id` /
`clear_session_id` flags; text fields clear with an empty string,
`file_paths` with an empty array. Overloading JSON `null` to mean both
"unchanged" and "clear" would have made every patch ambiguous.

### No Markdown editor or library

Entry text (description, reason, procedure, outcome) renders as plain
text with preserved line breaks (`white-space: pre-wrap`). No Markdown
library was added: the journal's job is faithful record-keeping, and
Markdown rendering would add parsing, sanitising, and fidelity
questions for no M2 requirement. If rich text is ever wanted, it is a
deliberate feature decision, not a drive-by dependency.

### File picker: tauri-plugin-dialog, not a web file input

A standard `<input type="file">` in Tauri does not reliably expose a
filesystem path, and base64-ing file bytes through `invoke` would be
wrong for large files. So M2 added `tauri-plugin-dialog` (Rust +
`@tauri-apps/plugin-dialog` JS package, `dialog:default` capability):
`pick_attachment_file` opens the OS picker and returns a path, and
`add_attachment` copies the file into `attachments/`. The editor also
keeps a manual path field as a fallback (e.g. if the picker is
unavailable). No fake picker is presented anywhere.

### Attachments: real SHA-256 via the sha2 crate

`sha256` is a genuine SHA-256 of the copied bytes, streamed in 8 KiB
chunks (no whole-file buffering), computed with the `sha2` crate (new
dependency, justified: the schema already had a `sha256` column and M1
explicitly deferred "deduplication by hash" — a fake or null hash would
have made the column a lie). MIME type is a best-effort extension map;
unknown extensions get `None`, not a guessed `application/octet-stream`.

### Theme: CSS variables + manual toggle, no library

Light/dark via `[data-theme]` on `<html>` and CSS variables in
`src/styles.css`; the toggle persists in `localStorage`
(`techjournal-theme`), defaulting to `prefers-color-scheme`. No theming
library. Single accent teal `#2dd4bf`, dark navy `#0f172a` for text and
sidebar.

### register_current_device: macOS/Windows only, fails cleanly elsewhere

Detection (`device_detect.rs`) uses `std::env::consts::OS` and the
`hostname` command (macOS fallback `scutil --get LocalHostName`);
`device_identifier` is the hostname, so re-registering finds the
existing row and refreshes `last_observed_at`. On Linux (including
this dev VM) the command returns a clear error and registers nothing —
it never records a Linux machine as a fake "macos" row, because the
schema's platform CHECK only allows `windows`/`macos`. Observed on
this VM: the Devices page "Register this Mac" button shows that error,
which is the intended behaviour here; on a Mac it registers the Mac.

### Device hardware_info: raw JSON textarea

The Devices form takes `hardware_info` as a raw JSON textarea,
validated client-side (`JSON.parse`, inline error on invalid JSON),
stored as-is. The alternative (a free-text field silently wrapped as
`{"notes": "..."}`) would have hidden the shape of the data from the
user; the JSON textarea keeps the stored value visible and honest.

### Seed button placement

The seed action lives in the Journal empty state and the Devices page
footer, labelled "(dev)". It was deliberately NOT put in the Settings
placeholder (a placeholder page should not host working actions), and
it still refuses to run unless the database is empty.

### Linux dev-VM note: Tauri system libraries

This VM's image has the WebKitGTK/GTK runtime libraries but not the
`-dev` packages, and `libzstd-dev` cannot install because the image
pins `libzstd1` to a `+hatch2` rebuild that conflicts with
`libzstd-dev`'s exact version dependency. `cargo test` was verified by
supplying minimal local pkg-config shims (`/tmp/tj-pc/*.pc`, kept out
of the repo) plus linker symlinks (`/tmp/tj-link-libs/`) for the
missing `-lgtk-3`/`-lgdk-3`/`-lwebkit2gtk-4.1` names — the `-sys`
crates only use pkg-config for link flags, no C is compiled. That is a
VM workaround, not a repo change: on a Mac none of it is needed, and
on a stock Linux box `apt-get install libwebkit2gtk-4.1-dev
libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libsoup-3.0-dev
libjavascriptcoregtk-4.1-dev` is the supported route (see
docs/DEVELOPMENT.md). No GUI screenshot was obtained on this VM: no
Chromium/Chrome binary is installed and there is no display; the
frontend was verified by `npm run build` plus `vite preview` + `curl`.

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
4. **Attachment file handling — decided in Milestone 2.** Copying a
   user-picked file into `attachments/` is implemented
   (`Db::add_attachment_for_entry`): unique `<uuid>_<name>` filenames,
   real SHA-256, MIME guess, transactional DB insert + link, copied
   file removed on DB failure. Still open: deduplication by hash and
   orphaned-file cleanup (no UI deletes attachment files yet).
5. **Entry types and knowledge kinds — entry types decided in
   Milestone 2** (six ids, see above). Knowledge-item `kind` is still
   free TEXT; decide its vocabulary with real usage, not upfront.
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
- **Milestone 2 was verified on Linux; macOS launch is untested.**
  The Rust tests, `npm run build`, and the Tauri link all pass on this
  Linux VM, but the app window itself has never been run on macOS —
  run `npm run tauri dev` on a Mac before treating M2 as released.
  The "Register this Mac" button is the one feature whose behaviour
  differs by OS by design (see the M2 decisions above).
- **Single writer.** The app assumes one process owns the database.
  WAL + `busy_timeout` tolerates brief contention but is not a
  multi-writer design.
