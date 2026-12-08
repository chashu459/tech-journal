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

## Decisions made in the quick-entry redesign

### Migration 0003: entry-level recovery instructions

The quick-entry design surfaces "+ Add recovery instructions", but
`journal_entries` had no such field — `change_records` have
`undo_instructions` per attempted change, and an entry summarises
several changes, so the entry-level note (how to undo/repair this
change, what to check first, what never to do) is where a future
reader looks first. Migration 0003 adds `recovery_instructions TEXT`
to `journal_entries`; like `commands` it is deliberately NOT in the
FTS index. The seed's main entry now carries the `rmdir` undo note.

### Quick-entry card, not a form

The editor is one card: Title, Type/Device side by side, "What did
you do?", then "+ Add reason · + Add commands · + Add screenshots ·
+ Add recovery instructions" links that expand inline, plus "More
options" for procedure, outcome, file paths, tags, session, and
occurred-at. Fields are boxes with the label inside the box and a
large borderless control below. The dark theme went near-black
(#000 page, #0f0f0f surfaces, #262626 hairlines) to match. The
green pill "Save entry" is the publish action; Save Draft and Cancel
stay as quiet buttons on the left. Attachments to a just-published
entry go via Edit from the detail view; drafts reopen straight into
the editor (see below), so the draft → attach → publish flow is
one click each way.

### Default device: current computer, looked up — never registered

For a NEW entry the Device selector defaults to this machine's
registered device. New backend command `get_current_device`
(`commands::resolve_current_device`, testable without Tauri state):
detect via the existing `device_detect` logic, look up the device
whose `device_identifier` is the hostname, return null when
detection fails or the machine is not registered. It never registers
anything and never guesses; unregistered → no preselection. The
editor applies it only for new entries, only while the user has not
picked a device, and only once the device list has loaded. Editing
an existing entry never touches its device. The user can still pick
another computer or "General knowledge".

### Autosave on leaving, Cancel still discards

Leaving the editor any way except Publish / Save Draft / Cancel
(sidebar navigation, Back to Journal, opening another entry)
autosaves first: the parent calls the editor's registered autosave,
which saves a draft for a new entry, or updates an existing entry
keeping its current status — a published entry is NOT silently
demoted to draft. It runs only when dirty and a title or a
description exists; with a description but no title, the draft takes
the description's first line (max 80 chars) as its title, because
the backend requires a title — explicit saves keep the "Title is
required" error instead of inventing one. On backend confirmation a
small toast ("Saved as draft" / "Changes saved", bottom-right,
auto-dismisses after 4s) shows; on failure an error toast shows and
the user stays in the editor. Cancel is the only discard path and
never autosaves. Closing the window/tab still relies on the
beforeunload prompt (async autosave is not reliable there).

### Explicit Publish / Save Draft exits to the Journal

After the backend confirms an explicit save, the editor closes and
the Journal list refreshes to show the saved entry and its new
status. On a save error the editor stays open with the error shown.
The list also shows a brief "Published." / "Draft saved." toast.

### Drafts open directly in the editor

Clicking a draft in the Journal list opens the editor (not the
read-only detail view), keeping its draft status and its device /
tags / session / attachments. Published and archived entries still
open the detail view, with Edit from there. Related entries in the
detail view still open the detail view (their status is not known
from the relationship row).

**How the four behaviours above were verified (2026-12-05).**
Backend: `cargo test` 52 passed, 0 failed; `cargo clippy
--all-targets` clean; `npm run build` clean. GUI: a
stubbed-backend smoke test (`/tmp/tj-shot/smoke.js`,
playwright-core + cached Chromium against the production
`dist/` build) drove the real frontend and confirmed: a new
entry's Device defaults to the registered current computer;
typing a title then navigating to Devices created a draft via
`create_journal_entry` with status `draft` and showed a
"Saved as draft" toast; clicking the draft opened "Edit entry"
with its title and device intact; Publish exited to the
Journal list with a "Published." toast. Screenshots in
`docs/screenshots-quick-entry/`. The stub returns static
entries, so the list after Publish still shows the draft badge
— the real backend refetch would show the new status. All of
this is frontend-only verification; the real Tauri webview on
macOS is still unverified.

### Colour audit: black text in dark mode

Root causes, found by grepping every foreground colour in
`src/styles.css` and every component:

1. **Buttons do not inherit colour.** The UA stylesheet gives
   buttons `ButtonText`, which is black unless the page declares a
   dark color scheme. `.entry-card` is a `<button>` with no `color`
   set, so journal entries rendered black text on the dark surface.
   Fixed with a global `button { color: inherit; }` plus an explicit
   `color: var(--text)` on `.entry-card`.
2. **No `color-scheme` was declared.** Native controls (select
   popups, date inputs, scrollbars) rendered in the light scheme.
   Fixed with `color-scheme: light/dark` on the theme roots, an
   explicit `option { color; background }` rule, and a themed
   `::placeholder`.
3. **Hard-coded foregrounds.** `.new-entry-btn` / `.btn-primary`
   used literal `#0f172a` (dark text — correct on teal, but
   unauditable); now `--on-accent`, with `--accent-hover` for the
   hover states. No `color: #…` literal remains in the stylesheet;
   every foreground routes through `--text`, `--text-muted`,
   `--text-subtle`, `--accent-dark`, `--danger`, `--on-accent`, or
   `--save-text`.
4. **Four token pairs fell short of WCAG AA 4.5:1** and were
   darkened/lightened until they passed (verified by computation):
   light `--text-muted` #64748b → #57687d (5.7:1 on white, 5.2:1 on
   surface-muted), light `--accent-dark` #0d9488 → #0f766e (5.5:1),
   light `--save-bg` #16a34a → #15803d (white text 5.0:1), dark
   `--text-subtle` #71717a → #9ca3af (7.6:1 on the card). All other
   pairs were already AA (dark body text 20.1:1, dark muted 7.5:1,
   on-accent on teal 9.6:1, dark save text 6.5:1).

   **Verification (2026-12-05).** A stubbed-backend GUI smoke test
   (`/tmp/tj-shot/smoke.js`, playwright-core + cached Chromium,
   production `dist/` build, `window.__TAURI_INTERNALS__.invoke`
   stubbed — backend behaviour is covered by cargo tests, not by
   this) renders the app in dark mode and asserts computed styles:
   body / entry-card / card title `rgb(250, 250, 250)` on
   `rgb(15, 15, 15)` / `rgb(0, 0, 0)`, search placeholder
   `rgb(156, 163, 175)`, detail-view title near-white. Six
   screenshots in `docs/screenshots-quick-entry/` (Journal list,
   editor with the default device, autosave toast on the Devices
   page, draft opened in the editor, Journal list after Publish,
   detail view) were inspected visually — no black text anywhere.
   One cosmetic fix from the screenshots: the disabled "Save entry"
   pill was barely legible (dark-green text dimmed to opacity
   0.55), so `.btn-save-entry:disabled` is now opacity 0.7. The
   smoke test also covers the new behaviours end to end (see the
   quick-entry section above): default device, autosave-on-leaving
   with toast, draft-opens-editor, Publish exits to Journal.
   Two test-harness bugs were found and fixed along the way (the
   real detail command is `get_journal_entry_detail`, not
   `get_entry_detail`; update takes `{ id, patch, tags }`, not
   `input`) — both in the stub only, not the app. This is
   frontend-only verification: the real Tauri webview on macOS is
   still unverified.

## Decisions made in the pre-session cleanup

### Experiment Session design decisions

Recorded here before the Sessions milestone so its implementation
has an explicit reference. No code or migration was needed for these;
they are constraints on future work.

**Cross-device sessions.** A session may contain journal entries
associated with different devices. The session's `device_id` is its
*primary* device, not an exclusive restriction. Example:
troubleshooting a NAS issue may involve entries associated with a
MacBook, a Windows desktop, and the NAS itself. The session timeline
must therefore display each entry's own device association, never
assume every entry belongs to the session's primary device, and no
database constraint or validation may require an entry's device to
match its session's device. (Checked: no such check exists, and
`journal_entries.session_id` is a plain nullable FK.)

**Session lifecycle.** Closing a session must not change the status of
any associated journal entries. The session's status is the overall
result of the work; an entry's status is its editorial state
(draft/published/archived), and the two are independent. Deleting a
session must not delete its entries: the schema already gives
`journal_entries.session_id` (and `change_records.session_id`)
`ON DELETE SET NULL`, so deleting a session preserves the entries and
only clears their session association. There is no separate session
archiving state: closing a session uses one of the existing terminal
statuses — `successful`, `failed`, or `abandoned`. (Checked: no
session-delete operation exists yet; whoever implements it must rely
on the FK's `SET NULL` and must not cascade to entries, and the
future close/update operation must touch only the session row.)

### Session validation in Rust, reusable for update

`insert_session` previously inserted whatever it was given and let
the SQLite CHECK constraint fail with a raw database error. It now
validates first, following the journal-entry pattern
(`validate_entry_title` / `validate_entry_type` /
`validate_entry_status`): `validate_session_input(title, status)`
rejects an empty or whitespace-only title and any status outside
`in_progress` / `successful` / `failed` / `abandoned`, returning a
human-readable `DbError::InvalidInput` before any database work, so
no row is inserted on rejection. The validation is split into
`validate_session_title` and `validate_session_status` plus the
combined helper, so the future session-update operation can reuse the
per-field validators on the fields its patch sets, without
duplicating the rules. No update operation was implemented here.

### Atomic entry + tag updates (bug fix)

`Db::update_journal_entry_with_tags` updated the entry and then
replaced its tags in a *separate* transaction, despite its docstring
claiming one transaction — a tag failure could leave the entry update
committed. It now runs both steps in a single `in_transaction`
call: the entry update is applied by `Self::update_journal_entry_tx`
on the caller-owned transaction, then the old tag links are deleted
and `link_tags_tx` relinks, and the whole thing commits or rolls
back together. The mutex is acquired once (by `in_transaction`);
the helpers take the transaction/connection instead of calling
other `Db` methods, so there are no nested transactions. The public
API and the Tauri command are unchanged, and the frontend needed no
changes. Tag behaviour is preserved exactly (case-insensitive
uniqueness, wholesale replacement), with one new guard: `link_tags_tx`
rejects tag names longer than 100 characters. There was previously
no deterministic way for tag replacement to fail (empty names are
skipped, duplicates are deduplicated), so without the guard the
rollback behaviour could not be tested through the public API; the
guard is also a sensible limit for UI chips, and it is documented in
the code. The rollback is covered by tests that assert on database
state, not just on the error (see `atomic_entry_tag_update.rs`).

### Seed command restricted to dev builds

Decided: the seed command is stripped from release builds (this
resolves outstanding decision 8 below). The gate is compile-time,
not UI-hiding: `seed_icloud_scenario` in `commands.rs` and the
`seed` module in `lib.rs` are both `#[cfg(debug_assertions)]`, and
the Tauri command list in `lib.rs::run` is written out twice — once
per profile — because `generate_handler!` takes a literal list and
cannot conditionally include one command. In release builds the
command is not registered and cannot be invoked, and no seed code
ships in the binary. The frontend seed buttons (Journal empty state,
Devices footer) are gated on Vite's `import.meta.env.DEV`, which is
true under `vite dev` (Tauri dev) and false in a production build
(Tauri release) — the same boundary as the backend gate, with no
runtime flag anyone could flip. Dev builds keep the existing seed
functionality and the empty-database safeguard. Consequence:
integration tests import `tech_journal::seed`, so they only compile
in debug builds; `cargo test --release` will not compile the seed
tests, by design. Verified by building both profiles and checking
the binaries (see `docs/DEVELOPMENT.md`).

## Decisions made in the Experiment Sessions milestone

### Migration 0004: `outcome` is the only new session column

The spec's field table lists an Outcome the 0001 schema did not
have, so migration 0004 adds `outcome TEXT` to
`experiment_sessions` — nothing else. `objective` (the seed's
one-line aim) and `description` (the longer "what are you trying to
accomplish") both stay; the editor edits `description`, and the
detail view shows `objective` only when it differs. No archived
session state was introduced, and the four statuses are unchanged.
Two indexes come with the migration: `(status, updated_at)` for the
list order (in-progress first, then most recently updated) and
`(session_id, occurred_at, created_at)` for the timeline sort.

### Session update: one patch, lifecycle derived from current status

`UpdateExperimentSession` follows the `UpdateJournalEntry`
convention (`None` = unchanged, explicit `clear_device_id` /
`clear_outcome` flags, empty text clears). The lifecycle is computed
inside `Db::update_experiment_session` from the session's *current*
status, never from what the caller assumes: closing
(`in_progress` → terminal) stamps `completed_at` and preserves
`started_at`; reopening (terminal → `in_progress`) clears
`completed_at` and the outcome unless the patch supplies a revised
one; moving between two terminal statuses keeps the existing
`completed_at`. `started_at` is not patchable at all, and
`completed_at` is never set directly by the caller — the frontend
never computes it. A new session's `started_at` defaults to now
(`insert_session` fills it when the caller passes none); the seed
still backfills its historical start. Creating with an explicit
terminal status is still possible at the DB layer (the seed does
it, and the earlier validation test expects it) — the frontend
always creates `in_progress`. An unknown `device_id` in a patch is
a readable validation error, not a raw SQLite foreign-key failure.

### Terminal→terminal changes require a new outcome

Decided 2026-12-05, after the Sessions verification review (the old
outcome was silently preserved when the verdict changed, e.g. a
session reading successful / "Drive is dead"):

| Transition | Outcome behaviour |
|---|---|
| In progress → Successful / Failed / Abandoned | Record the supplied outcome; leaving it blank closes with no outcome — a blank close also clears any outcome carried over from a reopen (see below) |
| Successful → Failed, Failed → Successful (and any other change between two different terminal statuses, including Abandoned) | Require a new, non-empty outcome in the same update |
| Any terminal → In progress (reopen) | Clear the outcome by default, unless a revised one is supplied |
| Edit outcome without changing status | Allowed; `completed_at` is preserved |

The rule is enforced in `Db::update_experiment_session`, which
rejects a terminal switch with no (or blank, or cleared) outcome
with a readable `InvalidInput` before writing anything, so a
rejected switch changes nothing — status, outcome, and
`completed_at` are all preserved. The Edit outcome panel in
`SessionDetail.tsx` enforces it up front too (blank outcome blocks
the save with an error, and the outcome is sent explicitly when
the status changes), and prompts the user to edit the text to
explain the new result. "New" here means supplied in the same
update; the UI does not police whether the wording differs from
the old text.

### Close-after-reopen outcome semantics

Decided 2026-12-06, after the Sessions + Associations audit: a
session reopened with a revised outcome carries that outcome while
in progress, and closing it again with the outcome field left blank
must NOT attach the reopen rationale to the new verdict — e.g.
close "Drive is dead" → reopen "Retrying with a new drive" →
close as Successful with a blank field must read Successful with
no outcome, not Successful / "Retrying with a new drive". The
close panel sends `clear_outcome: true` in that case (the backend
already supported the flag); a fresh in-progress session can still
close with no outcome, and reopening is unchanged. The close-panel
hint says so plainly. Regression test:
`closing_a_reopened_session_with_blank_outcome_clears_the_carried_over_outcome`
in `src-tauri/tests/backend_session_fixes.rs`.

### Link / unlink are explicit operations, not side effects

`link_entry_to_session` and `unlink_entry_from_session` are the only
ways to change an entry's session outside the entry editor's own
save, and they change nothing else about the entry — content,
publication status, and device are untouched. Linking an entry to
the session it already has is a no-op (no rewrite, no
`updated_at` bump), so duplicate associations cannot arise. Moving
an entry from another session is a deliberate call: the backend
performs it, but only the session detail UI asks, with a confirm
dialog naming the other session. Deleting a session relies on the
existing `ON DELETE SET NULL` — entries (and change records) are
unlinked, never deleted — and the list/detail delete confirms name
the entry count so the user sees what is kept.

### Timeline order: occurred_at, then created_at, then id

The timeline sorts by `COALESCE(occurred_at, created_at)` ascending,
then `created_at`, then `id`. The `id` tiebreak matters because
timestamps have one-second resolution: three entries created in the
same second would otherwise come back in arbitrary order. Drafts
and archived entries are included, with their status chips shown —
the timeline is the owner's view of the work, not a published-only
feed. Each row shows its own device; the session's primary device
is never substituted.

### Session editor vs. lifecycle actions are separate UI

The create/edit form has only title, description, and primary
device. Status and outcome are changed from the detail view via
"Close session" (pick a terminal status + optional outcome) and
"Reopen" (optional revised outcome, blank clears it) — so closing
is a deliberate act, not a form field the user might change by
accident. The journal editor's session picker labels closed
sessions "(closed)" and warns inline when one is picked; creating
an entry from a session pre-links it and opens the editor's "More
options" section so the link is visible, and the editor returns to
that session on save or Cancel.

**How this was verified (2026-12-05).** Backend: `cargo test` 86
passed, 0 failed (20 new tests in
`src-tauri/tests/session_lifecycle.rs`: CRUD, lifecycle, cross-device
associations, timeline ordering, migration 0004 on a hand-built
0003 database); `cargo clippy --all-targets` clean; `npm run build`
clean. GUI: a stubbed-backend smoke test (`/tmp/tj-shot/sessions-smoke.js`,
playwright-core + cached Chromium against the production `dist/`
build) drove the real frontend — 19/19 checks passed: list order
and counts, timeline with draft + cross-device entries, associate,
close with outcome, reopen clearing it, create session with empty
timeline, new entry pre-linked, closed-session warning, dark-mode
text colour. Screenshots in `docs/screenshots-sessions/`. One real
bug found by the smoke test and fixed: a pre-linked session was
hidden behind the editor's collapsed "More options" — it now opens
that section. As before, this is frontend-only verification; the
real Tauri webview on macOS is still unverified.

## Session & Association Audit Remediation (2026-12-06)

The 2026-12-06 independent audit of Sessions + Associations +
Create Session returned CONDITIONAL PASS with two High and several
Medium findings; the fixes below are the remediation, applied
before Backup and Restore is started.

- **Stale async responses (H1).** `EntryDetail` and
  `SessionDetail` load data with a monotonic request id; only the
  latest load may update detail, loading, or error state. The
  same guard covers `App.editEntry()`'s editor-detail fetch. The
  guard applies to READ responses only — it never cancels a valid
  mutation.
- **Activity debounce + stale-response guard (H2).** The search
  box keeps a local `query` state and applies it to the filters
  ~250 ms after the last keystroke (mirroring `JournalPage`); the
  Activity `load()` carries the same monotonic request id as the
  link panel, guarding rows, `hasMore`, selection pruning, the
  shift-click anchor, error, loading, and the queued count.
- **Close-after-reopen outcome (M1).** See "Close-after-reopen
  outcome semantics" above: a blank close clears a carried-over
  outcome.
- **Inherited visibility moves with the entry (M2).** No model
  change — `commands_for_session` derives inherited visibility
  from the entry's current `session_id` at read time. Backend
  tests now prove a reassignment moves the command between
  sessions, unlinking drops the inherited visibility, the
  entry↔command link survives both, and direct session links are
  untouched by either operation.
- **Show More duplicates (M3).** A synchronous `loadingMoreRef`
  guard plus a `loadingMore` state disables the button while an
  append is in flight, and appended rows are deduplicated by
  command id as a second safeguard. Appends never reset the
  selection or the shift-click anchor.
- **Selection during mutations (M4).** Link, create-session, and
  bulk delete snapshot the ids they mutate and, on success, remove
  only those ids from the selection — commands selected while the
  request was in flight stay selected. Failure leaves the
  selection untouched.
- **Cancel during in-flight requests (M5).** Both panels' Cancel
  buttons are disabled while their request is in flight, so a
  create cannot navigate to the new session after an apparent
  cancel. No request is cancelled after the backend mutation has
  begun.
- **Draft-aware related-entry hop (M7).** `App.openRelatedEntry`
  resolves the related entry's status first and routes through the
  existing `openEntry()`, so a related draft opens in the editor;
  the session return context is threaded through unchanged.
- **Session reassignment and autosave (M8).** The editor's
  confirmed-session ref now tracks only sessions the entry was
  actually persisted with — a preset session on a new entry is not
  confirmed until the first save, so changing it before then never
  prompts. Autosave-on-leave defers an unconfirmed move: it
  returns `{ ok: false }` with a toast explaining the move needs
  an explicit save, and `leaveEditor()` shows that toast and keeps
  the user in the editor. No `window.confirm` can appear
  mid-navigation, and nothing is silently applied or discarded.
- **Detail preserved after refresh failure (M9).** `EntryDetail`
  and `SessionDetail` show the full error screen only when no
  detail has ever loaded; with detail on screen, a failed refresh
  renders an inline error with Retry and Dismiss instead, so a
  successful mutation followed by a failed refetch does not look
  like a failed mutation.
- **Create-session in-flight guard (L12).** `confirmCreate` sets a
  ref synchronously before the first await and releases it in
  `finally`; a second invocation while creation is in flight
  returns without submitting. State-based button disabling stays
  for user feedback. No backend idempotency-key system.


## Backup and Restore (2026-12-06)

### Consistency: VACUUM INTO, not a file copy — and not the backup API

The live database file is never copied while the app runs: in WAL
mode the file alone can be stale (uncheckpointed transactions live
in `-wal`), and copying it mid-write can produce a corrupt or
half-written database. Two supported mechanisms were considered:

- rusqlite's online backup API needs the `backup` feature flag.
  It is the textbook answer, but it would have meant a second
  SQLite connection writing the destination while the app's
  connection kept serving, plus API surface for progress and
  failure modes the app does not need.
- `VACUUM INTO` is a single statement on the existing connection:
  it produces a self-contained, consistent snapshot of the live
  WAL database (including uncheckpointed transactions) with no
  extra connection and no file copy. The connection lock is held
  for the whole snapshot phase (snapshot + attachment copies), so
  no writer can interleave and the database and the attachment
  files are one logical snapshot.

`VACUUM INTO` was chosen. Cost: the snapshot rewrites the whole
database file even for a small change (fine at this scale), and it
cannot run inside a transaction — no `Db` method holds one across
calls, and the lock guarantees none starts during a backup.

### What's in the backup — and what isn't

The archive holds the database snapshot, every attachment file
referenced by an `attachments` row, and the undrained queue:
the live queue file (`activity-queue/commands.jsonl`) plus any
leftover `commands.drain-*.jsonl` files from an interrupted drain.
The queue is included because commands waiting there are real
user data that is not yet in the database; after a restore the
app drains them normally (ingestion is idempotent, so a re-drain
is harmless). Queue files are copied under the drain lock: the
live queue is rotated aside (the hooks recreate it) and the
rotated copy plus the leftovers are concatenated into the single
queue entry with a newline forced between sources, so a torn
partial tail in one file becomes its own invalid line instead of
gluing onto the next file's first line. After a restore, stale
drain files from the previous installation are removed, so
pre-restore commands cannot reappear. Settings live in
`app_settings`, so they travel inside the database snapshot — no
separate settings file is needed.

The schema version, row counts, and attachment rows in the
manifest are read from the snapshot file itself, not the live
connection: a writer on another connection could commit between
`VACUUM INTO` and a live read, making the manifest disagree with
the snapshot. (Found by the concurrency test added in the
post-audit remediation; the live read was the original code.)

Excluded, deliberately: `config/shell/` (installed hook scripts
are bundled and reinstallable; state files are regenerated from
`app_settings` on startup and on every settings change),
`backups/` itself, orphaned files under `attachments/` (referenced
by no row — counted in the report, never included), the theme
(browser `localStorage`), and shell rc-file edits. There is no
persistent user data outside the data directory that a backup
could include; the theme is the only user-facing state left out,
and it is a display preference, not data.

### Verification before success is reported

A backup is written to a temp file in the destination directory,
then independently re-validated before the rename into place:
the archive is re-read and every entry's size and SHA-256 are
checked against the manifest, and the staged database is opened
for `integrity_check` plus a row-count comparison against the
manifest. Row counts cover all 24 domain tables, including the
migration-0010 tables (`session_active_periods`,
`command_groups`, `command_group_commands`); a counted table
missing from the actual counts is a verification failure, not a
skip. Only then is the file renamed to the destination.
A missing attachment file, a file that changes mid-backup, or a
failed verification aborts with no destination file left behind.
An existing destination is never silently overwritten — the
backend refuses it, and the UI asks the user to pick a new name.

### Durability: flush before rename, restrict temp files

Renames are atomic, not durable: on a crash or power loss an
unflushed rename can vanish. Backup/restore therefore flushes
at every handoff (`src-tauri/src/durability.rs`):

- the finished archive is flushed before its final rename;
- the safety backup is flushed before destructive installation
  begins;
- the staged database is flushed before installation, and the
  installed database plus the fresh attachment tree and the
  containing directories are flushed after replacement;
- temp files are created owner-only (0600 on Unix) from the
  moment they exist, not only after rename, and stale temp files
  (`.techjournal-backup-tmp-*` older than one hour, in the
  backups directory and in backup destinations) are cleaned up
  on backup and at startup — the one-hour age floor means an
  active backup's files can never be deleted by cleanup.

Platform limits: on Unix, `fsync` covers files and directories;
on Windows, `FlushFileBuffers` covers files, but directory
flushes are a documented no-op (NTFS journals metadata, but
this code does not guarantee it). A failed flush fails the
operation it guards — it is propagated, never swallowed. The
swap is still not crash-atomic across the database file and the
attachment tree (see "Known limitations"): durability narrows
the window, it does not close it.

### Restore: validate first, safety copy, swap, verify, roll back

Restore is replacement, never merge, and the order is fixed:

1. **Preflight, live data untouched.** The archive is validated
   into a staging directory (magic, format version, manifest,
   entry order, paths, sizes, SHA-256, no trailing bytes), the
   staged database is opened for `integrity_check` +
   `foreign_key_check`, and its schema version is compared with
   the manifest. The staged database's schema *shape* is also
   validated against the expected tables and required columns
   for its declared version — a database claiming the current
   schema but missing a table or column is rejected, and
   `schema_migrations` alone is never trusted. Shape validation
   runs after migration for older backups, so a legitimate older
   database is never rejected before it has had the chance to
   migrate. Attachment entries are cross-checked against the
   staged database's `attachments` rows in both directions: a
   referenced file missing from the archive, or an archive entry
   with no database row, rejects the restore. A schema newer
   than this build is rejected; an older one is migrated on the
   staged copy with the normal migration runner, then
   checkpointed so the single `.db` file is self-contained.
   Entry paths are validated on read (no absolute paths, no
   `..`, only the three expected locations), so a crafted archive
   cannot write outside staging. The preview reports the
   compatibility verdict (`schema_compatible`,
   `compatibility_note`, `staged_database_ok`) and the UI
   disables the Restore button when the backup is unsupported.
2. **Safety copy.** A full backup of the current state is written
   to `backups/pre-restore-<timestamp>-<id>.tjbackup` and kept
   after a successful restore, so a restore can be undone by
   restoring that file. If the safety copy cannot be written,
   the restore aborts before touching anything — unless the user
   explicitly confirms the raw-recovery path (see "Corrupt live
   database" below).
3. **Swap.** The live connection is closed first (replaced with a
   dummy in-memory connection while files move) — required on
   Windows, where an open file cannot be replaced, and correct
   everywhere, since the old connection must not keep pointing at
   the replaced file. Attachments are swapped by rename, the
   queue by temp-file + rename (or removed when the backup has
   none), and the database last (it is the source of truth for
   which files exist). The live database is then reopened on the
   new file, migrations run (no-op when current), and integrity +
   row counts are verified against the manifest.
4. **Rollback.** Any failure in the swap reinstalls the safety
   backup the same way and reopens the original connection, and
   the rollback is verified the same way as a successful install
   (integrity + foreign keys + row counts against the safety
   manifest). Rollback is exercised end to end in tests by an
   internal fault-injection hook (`Db::set_install_fault`, not a
   Tauri command and with no UI): failures are forced after
   attachment replacement, after queue installation, and after
   database installation, and the original data and attachments
   are asserted to be live afterwards. If rollback itself fails,
   the app best-effort reopens the on-disk database — refusing
   to create a fresh empty one — and verifies it before treating
   recovery as successful; the error names the safety backup
   path and states which data the live database actually holds
   (pre-restore, restored, or possibly mixed). The on-disk files
   after a failed rollback may be partial or mixed — the earlier
   claim that they are the pre-restore state was wrong; only the
   safety-backup *file* is guaranteed to be the pre-restore
   state. If reopening or verification also fails, the app enters
   an explicit unrecovered state: ordinary database operations
   are blocked and the UI shows a persistent banner telling the
   user to restart and restore the safety backup manually, and
   not to enter new data. Reads through direct connection locks
   are not gated (they can return empty results from the dummy
   in-memory connection until restart); the banner makes the
   state explicit, and no write can land in the dummy.

### Corrupt live database: raw recovery copy, explicit confirmation only

The safety-copy step refuses to proceed when the live database
cannot be backed up validly — which also blocked restoring a
good backup over a corrupt current database. The recovery policy
(added in the post-audit remediation) is: when the safety backup
cannot be written, the restore stops and the error names the
failure; the UI then offers an explicit-confirmation path
(`restore_backup_with_raw_recovery`) that first preserves the
current files as a raw recovery copy — live database file plus
`-wal`/`-shm`, the attachment tree (symlinks skipped and
recorded, never followed), the queue file and leftover drain
files — in a timestamped directory under `backups/` with a
`RECOVERY-README.txt` explaining it is NOT a `.tjbackup`, cannot
be restored via Restore Backup, and giving manual recovery steps.
The raw copy is kept indefinitely and never auto-deleted. Only
after the raw copy succeeds does the restore proceed; if the raw
copy also fails, the restore aborts and nothing is touched. The
restore report carries the raw copy path
(`raw_recovery_path`) so the UI can tell the user where it is.

After success the command layer rewrites the hook state files
from the restored settings, and the frontend reloads all lists —
no app restart is needed. The `Db` holds its path (new `db_path`
field) so restore can reopen exactly that file; the connection
itself cannot be swapped live by replacing the file underneath
it, which is why the close-and-reopen step exists.

### Schema compatibility

- Backup schema == current: restore as-is.
- Backup schema older (>= 1): the normal migrations run on the
  staged copy before installation. Tested with a hand-built
  schema-8 database (migrations 0001–0008) restored into a
  schema-9 build.
- Backup schema newer: rejected with an update-the-app message.
  Never silently downgraded, and no migration path is invented
  for versions the app does not know.
- Format version newer than 1: rejected the same way. A future
  writer must keep version-1 archives readable.

### Encryption: still none, and backups make it visible

Backups are not encrypted — the database is plaintext SQLite and
there is no reusable key mechanism in the architecture (see
"Encryption / SQLCipher" above). The Settings UI says so plainly
next to the buttons, and the report path is a file the user chose.
Adding encryption later means a key-management design first, not
a flag on the archive writer.

### Known limitations of this milestone

- The swap is not crash-atomic across the database file and the
  attachment tree: a crash between the attachment rename and the
  database install can leave an inconsistent tree. The safety
  backup is the recovery path; the window is small but real.
  Durability flushes narrow it; they do not close it.
- An install failure is covered by the rollback code path and is
  now exercised end to end in tests via the internal
  fault-injection hook (failures after attachment replacement,
  after queue installation, and after database installation;
  rollback verified the same way as a successful install). The
  rollback-failure path is also tested: the app reopens the
  on-disk database, verifies it, and otherwise enters an explicit
  unrecovered state that blocks writes. Reads through direct
  connection locks are not gated in that state and can return
  empty results from the dummy until restart.
- On Windows, directory flushes are a no-op in this code (see
  "Durability" above); only file flushes are guaranteed there.
- Restore has not been verified live on macOS or Windows; only
  the Linux test suite exercises the replacement steps. Verify
  on a Mac before relying on restore there.
- No incremental backup: every backup is a full snapshot.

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
3. **Backup/restore UX — decided in the Backup and Restore milestone
   (2026-12-06).** See `docs/BACKUP_AND_RESTORE.md` for the user-facing
   version. Manual create/restore only, from Settings; no scheduling,
   cloud, NAS sync, or backup history. Format is a versioned,
   std-only archive (`.tjbackup`, format version 1): magic +
   manifest JSON (format/app/schema version, UTC creation time,
   per-entry size + SHA-256, per-table row counts) + length-framed
   entries. No zip/tar dependency was added — the format is small
   enough to write and validate with std I/O plus the `sha2` crate
   already present, and a future reader can parse version 1 from
   its version field alone. `tempfile` moved from dev-dependencies
   to dependencies (already in Cargo.lock): backup/restore stages
   files in temp dirs at runtime.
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
8. **Seed-data command in production builds — decided in the
   pre-session cleanup.** `seed_icloud_scenario` is now
   `#[cfg(debug_assertions)]` on the command, the `seed` module, and
   the Tauri command registration, and the seed buttons are gated on
   `import.meta.env.DEV` in the frontend. Release builds contain no
   seed code and the command cannot be invoked; dev builds keep it
   with the empty-database safeguard.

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

## Decisions made in the Terminal Command Capture milestone

### An explicit, opt-in exception to "no automatic monitoring"

Milestone 1 decided the app never watches shell history, keystrokes,
clipboard, filesystem, registry, or system configuration — manual
documentation only. This milestone is a deliberate, narrow exception
to that decision, made at the owner's explicit request: **interactive
terminal command capture only, opt-in, default off**. Everything else
in the original prohibition still stands (no filesystem/registry/
service monitoring, no keystrokes, no clipboard, no output capture).
The exception is recorded here rather than silently editing the
Milestone 1 text, so the reversal is visible and its guard (opt-in)
is part of the decision, not an afterthought.

### A command is an observation, not a change

Captured commands live in their own table (`command_activity`) and
are never auto-promoted to journal entries or change records. The
distinction the spec draws is kept in the data model:

- **Command activity:** something was executed.
- **Attempted change:** an action intended to modify something
  (`change_records`, manual).
- **Confirmed change:** a modification whose result was verified
  (`change_records` with `disposition`, manual).
- **Current configuration:** the actual observed state
  (`configurations`, manual).

A command may eventually be associated with an entry, a change
record, or a session by the user, but no such link exists in this
milestone — not even a nullable foreign key. Adding one later is a
small migration, not a redesign.

### Queue file, not a listener: hooks never touch the database

The shell hooks append one JSON line per finished command to
`activity-queue/commands.jsonl`; the app drains it into SQLite
(`Db::drain_command_queue`, on launch and every 30s while open).
Alternatives considered and rejected:

- **Local HTTP/Unix-socket listener in the app:** commands would be
  lost whenever the app is closed, and it adds a port/socket, a
  protocol, and firewall prompts for no benefit.
- **Direct SQLite writes from the hook:** breaks the "Rust backend
  owns all DB access" rule, couples shell scripts to the schema, and
  risks WAL lock contention from a shell.

The queue is what makes the lifecycle work: app closed, crashed, or
DB busy — commands wait in the file. The drain consumes only
complete lines (cut at the last newline, so a line a hook is still
appending stays for the next drain), validates each line in Rust
before storing it, counts invalid lines and duplicate ids instead of
failing the batch, and removes the consumed prefix while preserving
bytes appended during the drain. The queue is capped at 5,000 lines;
past the cap the oldest lines are dropped and the count is reported,
so the loss is visible, not silent.

### State files, not a database read, gate the hooks

The hooks check `config/shell/collection-state.sh` (zsh/bash) or
`collection-state.ps1` (PowerShell) before recording anything. The
app rewrites both files on startup and after every settings change,
so disabling or pausing works even while the app is closed. The
state file also carries the exclusion patterns, so excluded text
never reaches the queue file. Defaults are fail-closed: no state
file, no capture. The state files are plain assignments (no logic)
so both POSIX shells parse the same file identically.

### Settings live in a key/value table, not `configurations`

`app_settings(key, value, updated_at)` holds collection preferences
as JSON. The `configurations` table is for observed system
configuration states, not app preferences, so it was not reused.
Settings are read by `Db::get_collection_settings` (defaults:
disabled, not paused, no exclusions) and written by the three
`set_collection_*` methods; the Tauri commands rewrite the hook
state files afterwards, since the database alone cannot stop a hook.

### Hooks: native mechanisms, no history scraping

- **zsh:** `preexec` (command + start time) and `precmd` (exit code
  + end time) via `add-zsh-hook`, so multiple hooks coexist.
  Duration comes from `EPOCHREALTIME` (`zmodload zsh/datetime`,
  with a whole-second fallback when the module is unavailable).
- **bash:** `PROMPT_COMMAND` (runs first, so `$?` is still the
  finished command's status) + `history 1`. The history number is
  the dedupe key: pressing Enter on an empty line adds no history
  entry, so nothing is recorded twice. Bash cannot see when a
  command started, so `duration_ms` is always NULL.
- **PowerShell:** the `prompt` function is wrapped (the user's
  existing prompt is renamed and called), reading the last history
  entry and `$LASTEXITCODE`. Exit codes are approximate:
  `$LASTEXITCODE` is only set by native commands and can be stale
  after a cmdlet, so a cmdlet's outcome comes from `$?` with no exit
  code. JSON escaping is `ConvertTo-Json`, and the queue append uses
  `[System.IO.File]::AppendAllText` with UTF-8 no-BOM (Add-Content
  writes a BOM on Windows PowerShell 5.1).
- **CMD:** no integration. CMD has no hook mechanism short of a
  console-hook binary, so Phase 1 documents it as unsupported
  rather than shipping a fragile workaround. PowerShell is the
  Windows path.

JSON escaping in the POSIX hooks is a shell function (backslash,
quote, newline, tab, CR) — no `jq` or Python dependency. A command
containing any other raw control character is written as-is and the
drain rejects the line (counted invalid). Commands are recorded when
they finish, never while being typed; partially typed commands and
keystrokes are never seen by the hook.

### Install is explicit, marked, and reversible

Installing writes the rendered script to `config/shell/` (with the
real data directory and version substituted) and appends one marked
block (`# >>> TechJournal command capture >>>` … `<<<`) to the
shell's startup file — `~/.zshrc`, `~/.bash_profile` on macOS
(login shells read that, not `~/.bashrc`), `~/.bashrc` on Linux,
both PowerShell profile paths on Windows. Re-installing rewrites the
script (an update) but never duplicates the block. Uninstall removes
the block and the script and leaves the rest of the file
byte-for-byte identical (verified by test). Install does not enable
collection — that is a separate setting.

### Sensitive-command handling is best-effort, stated as such

The hooks skip a small built-in denylist (first-word / first-two-word
matches for credential-entry utilities: `passwd`, `aws configure`,
`gcloud auth`, `az login`, `vault login`, `gh auth`, `npm login`,
`docker login`, `security`), skip commands typed with a leading
space, and skip user exclusion patterns (substring on the command,
prefix on the directory). None of this guarantees a secret is never
stored — a token typed as part of any other command is stored like
any other command text — and the docs and the Settings page say so
plainly. No redaction engine was built: silently altering stored
command text would make the record unreliable, and a generic secret
detector cannot be trusted to catch everything. Per-command delete
and clear-all are the correction mechanism.

### Pattern matching semantics (block list)

Canonical description: `docs/COMMAND_CAPTURE.md`, "Pattern matching
semantics". Summary: the built-in denylist is anchored at the start
of the command (first word / first two words); user command
exclusions are unanchored substrings, identical in hooks, Rust, and
the Activity preview; directory exclusions use the M7 boundary
rule; important lists reuse the exclusion semantics at ingestion
time. All matching is case-sensitive. One known layer difference:
zsh/bash implement the denylist with `case` globs (`passwd*`
matches `passwdfoo` — no token boundary), while PowerShell uses
`-cmatch` regexes requiring whitespace or end-of-line after the
matched words (`passwdfoo` does not match). Best-effort either way;
left as is. The Ignore list deliberately uses a fourth rule —
command-token prefix matching — because substring matching is too
blunt for hiding routine commands; see its own section below.

### UUIDs even without uuidgen

The drain rejects a non-UUID command id, so the hooks must produce
real UUIDs. `uuidgen` is preferred when present; the fallback builds
a UUIDv4 from `/dev/urandom` via `od` (both exist on macOS and
Linux), with a time+pid fallback if even that fails. An early
version fell back to a `tj-$$-...` string, which the drain would
have counted invalid on every machine without uuidgen — caught by
the live-shell tests on this VM, which has no uuidgen.

### Terminal sessions are a plain-text group, not a table

`terminal_session_id` is a UUID the hook generates once per shell
process and attaches to every command from that process. It is
plain text with no foreign key: there is no terminal-session table
in this milestone, and grouping is a filter in the Activity list,
not a hierarchy.

### Verification status of each shell (2026-12-05)

- **zsh, bash:** verified with real interactive shell processes on
  this Linux VM (success/failure exit codes, working directory,
  multiline commands, quotes/backslashes, disabled/paused, denylist,
  exclusions, rc preservation). The hooks are the same scripts that
  ship on macOS; only the install paths and the macOS `scutil`
  hostname lookup are macOS-specific and untested live.
- **PowerShell:** implemented and code-reviewed, but **not verified
  live** — there is no PowerShell or Windows on this VM. Manual
  verification steps are in `docs/COMMAND_CAPTURE.md`. It must not
  be called supported until that pass is done on Windows.
- **CMD:** unsupported by design (see above).

## Decisions made in the Activity View Simplification milestone

### Compact history, not a dashboard

The Activity tab is a lightweight history for retrospectively picking
commands to associate with entries or sessions later — not a
monitoring dashboard. Each command is one 32px row: checkbox,
monospace command text (truncated with ellipsis, taking the width),
right-aligned short time, small exit status (`✕ 1` in red for
failures, muted `✓` / `?` otherwise). No per-row device or shell
labels, no cards, no per-row metadata. The full metadata still lives
in the detail view. Group headings are Today / Yesterday / the date,
reusing `localDayKey`; the journal's "Earlier This Week" grouping was
not reused because a command from three days ago is more usefully
labelled with its date than with a relative bucket.

### Selection is always a subset of the visible rows

Multi-select exists to prepare the future association workflow. The
rules that keep it predictable:

- Select All covers the loaded, filtered rows only — never rows
  hidden by a filter, and never rows not yet loaded via Show more
  (the toolbar says so when more rows exist).
- Changing the filters prunes the selection to ids still loaded.
- Shift-click selects a contiguous range in list order, taking the
  clicked row's new state (selecting selects the range, deselecting
  deselects it).
- Selection survives opening and closing a command's detail view,
  because the detail replaces the list inside the same mounted
  ActivityPage.

The action bar only offers Clear and Delete selected. Bulk delete is
one backend call (`delete_command_activity_bulk`, single
transaction, returns the count) behind a confirm naming the count;
it touches `command_activity` only, verified by a test that creates
a journal entry first and asserts it survives.

### Exclusions can be added from a command's detail view

The detail view offers "Block commands like this" and "Block this
directory", reusing the existing `set_collection_exclusions`
settings path — no second filtering system. The editor shows the
exact pattern/directory to be added, editable before saving, and a
live preview of how many of the currently loaded commands it would
match, computed with the hooks' own semantics (substring on the
command, prefix on the directory). A warning appears when the
pattern would match 5 or more loaded commands, or when the directory
is only one or two segments deep. Saving confirms with the
future-only wording; Settings already lists and removes rules, and
now states that rules affect future collection only. No bulk-block
action was added to the multi-select bar: blocking N commands at
once is exactly the overly-broad-rules failure mode, so it stays a
per-command, reviewed action.

### Allowlist: considered, not implemented

There is no allowlist, and one was deliberately not added in this
milestone. An allowlist is not the inverse of the blocklist: the
blocklist says "never collect X", while an allowlist would say
"collect ONLY X" — a mode change, not a list. The minimal design,
if a concrete need appears:

- Two new settings arrays, `allow_commands` / `allow_directories`,
  in the same `app_settings` store (no migration — key/value).
- Hook precedence: blocklist wins over allowlist; when the allowlist
  is non-empty, a command is collected only if it matches at least
  one allow pattern; when it is empty, behaviour is today's
  collect-everything-except-blocked.
- Same substring/prefix semantics, same state-file delivery to the
  hooks, same pills UI in Settings, with a prominent warning that a
  non-empty allowlist restricts collection to matches only.
- The failure mode to guard is silent non-collection: a typo'd or
  too-narrow allowlist collects nothing and looks like a broken
  hook, so the UI would need to show the effective state plainly.

No use case for it has been named yet — directory exclusions already
cover "don't collect in this project" — so it stays a design note
until one is. (Update 2026-12-05: Chashu instead asked for an
"important list" — see the next section. That supersedes the
allowlist direction: marking what matters, not restricting what is
collected.)

### Important list: stars set at ingestion, never retroactively

An "important list" replaces the allowlist idea. It does not change
what is collected — it stars commands that matter, so they are easy
to find later when picking commands to attach to a journal entry.
Design, as built (schema v6, migration `0006_command_important.sql`):

- Two settings arrays, `important_commands` / `important_directories`,
  in the same `app_settings` store as the exclusions (no new table).
  Same substring/prefix semantics as exclusions.
- The star is a stored column, `command_activity.important`, set
  **once, at ingestion**: the drain reads the lists once per batch
  and stars a command that matches them. Changing the lists later
  never changes stars on already-stored commands — this was an
  explicit user correction: an earlier draft computed importance at
  display time from the current lists, which would have rewritten
  history on every edit.
- Manual starring: `set_command_activity_important` toggles one
  command's star from its detail view. It is the only way to change
  a star after ingestion.
- Filtering: `CommandFilters.important_only` filters server-side
  (`important = 1`), so paging stays correct; the Activity list has
  a "★ Important" toggle and starred rows show a teal ★.
- Deliberately not built: starring selected commands in bulk (the
  user named it as a separate, future feature — star-all-by-filter),
  and no "add to important list" action in the detail view (the
  lists are managed in Settings → Important; the detail view only
  stars the one command).

## Decisions made in the Command Capture Remediation milestone (2026-12-05)

### Device identity: one canonical hostname (H2)

The audit found the app and the shell hooks used opposite hostname
precedence on macOS (`hostname` first vs `scutil --get LocalHostName`
first), and ingestion matched identifiers with an exact, case-sensitive
comparison — so a Mac registered as `MacBook.local` never matched
commands reported as `macbook`, and vice versa.

- Canonical form (the mechanism established by this milestone):
  `normalize_device_identifier` (Rust, `device_detect.rs`) — trim,
  lowercase, strip one trailing `.local`. `my.local.host` is unchanged;
  only a trailing suffix is stripped.
- Detection precedence, app and hooks alike: on macOS `scutil --get
  LocalHostName` first, `hostname` only as fallback. The hooks apply
  the same canonicalisation (`tr 'A-Z' 'a-z'` + `${var%.local}` in
  zsh/bash; `.ToLowerInvariant()` in PowerShell).
- `devices.device_identifier` stores the canonical form; the hostname
  exactly as reported is kept in `devices.raw_identifier` (migration
  0007 backfills it from the stored identifier). The raw value is for
  display and troubleshooting only.
- Ingestion (`resolve_device_id`) and registration lookup
  (`get_device_by_identifier`) compare canonical forms, so rows
  registered before canonicalisation still match.
- Re-registration normalises the stored identifier in place (keeping
  the old value as `raw_identifier` when it was unset), unless another
  row already holds the canonical form — then the stored identifier is
  left alone, because `device_identifier` is UNIQUE. Historical
  commands are never reassigned: the device row id never changes.
- Limitation (L15): two physical machines sharing a hostname still
  merge — ingestion resolves to the oldest registration. The stable
  device UUID below is the long-term fix.

### Stable per-installation device UUID: designed, not implemented

Investigated as the long-term identity mechanism for H2 and
deliberately **not** implemented in this milestone:

- Design: a UUID generated once and stored in
  `config/device-uuid` (inside the app data dir, so it survives app
  updates but not a data-directory wipe); delivered to the shell hooks
  via the collection state file, so hooks report it alongside the
  hostname; registration adopts the existing hostname-matched row
  before assigning the UUID, so history does not split; a fresh
  install on a machine whose row already has a UUID adopts that row
  instead of minting a second one.
- Why not now: minting a UUID on first launch would split device
  history (existing rows have no UUID to match against), and the
  adoption/migration path needs live Mac verification — registration
  flow, hook delivery, reinstall and data-directory migration
  behaviour. Hostname canonicalisation fixes the reported bug with
  far less risk; the UUID is the follow-up when device identity is
  next touched.

### Queue draining: rotation, not truncation (H1, M2)

The old drain read the queue file, inserted the rows, then re-read
and truncated the file — any command appended in between was silently
lost. The new drain:

- Renames the live queue file aside (`commands.drain-<pid>-<nanos>.jsonl`)
  and ingests the renamed file, so hooks appending to the queue path
  create a fresh file and are never blocked or lost. A shell that
  already had the queue open keeps writing to the rotated file, which
  the drain still catches via a late-write re-check loop (up to 4
  passes, tracking consumed bytes). Residual limitation: a shell that
  writes after the final stability check loses that one command
  (sub-millisecond window).
- Ingests leftover `commands.drain-*.jsonl` files first, oldest first,
  so a crash mid-drain recovers on the next drain. Ingestion is
  idempotent (`INSERT OR IGNORE`), so a line already stored is
  counted as a duplicate, never stored twice.
- Serialises drains in-process with a mutex, but cross-process safety
  does not depend on it: rotation is atomic and ingestion is
  idempotent, so two processes draining at once can only duplicate
  work, never lose lines.
- Only complete lines are consumed; a partial line is preserved (the
  file is rewritten to tail-only when a torn tail is the only thing
  left) and counts as one waiting line. Non-UTF-8 lines are counted
  invalid, never stored lossy. Timestamps with numeric offsets are
  normalised to UTC `Z` on ingest.
- Clear All removes the persisted rows **and** the live queue plus
  all leftover drain files, under the drain lock, so nothing
  reappears on the next drain.

### Refresh is split by subsystem (H5)

The old `refreshAll()` ran one `Promise.all` over every data call,
so a single failing call blanked the whole app, and the 30-second
drain tick reloaded the journal list every time. Now:

- Journal data (app info, devices, sessions, tags, counts) and
  collection data (settings, queued count) load independently via
  `Promise.allSettled`: a failure keeps the last good value for its
  section and records a per-section error instead of blanking
  unrelated views. Settings stays reachable when collection fails.
- The drain tick bumps only a separate activity token and refreshes
  the collection counts — the journal list no longer reloads every
  30 seconds. The Activity view's own refresh/delete calls reload
  itself directly and only ask App for fresh collection counts, so a
  manual Refresh no longer double-loads either.
- Drain failures are no longer swallowed: the App keeps the latest
  drain report and error in state and the Activity view surfaces
  them (report line when anything was skipped/dropped, warning when
  a background drain failed).

### Selection anchor resets on fresh loads (H4)

`ActivityPage` resets its shift-click anchor on every fresh
(non-append) load — refresh, filter/search change, pagination
replace, new commands arriving via a background drain. "Show more"
appends, so it keeps the anchor. The bulk-delete confirmation now
names the commands (up to three texts plus the total count), so a
stale selection cannot wipe commands the user did not mean to pick.

### Same-second ordering: monotonic seq (M1)

`command_activity.seq` is assigned at drain time (`MAX(seq) + 1`
per row inside the drain transaction) and the list orders by
`occurred_at DESC, seq DESC`. Historical rows were backfilled with
`seq = rowid` — insertion order is the best reconstruction
available; true execution order within one same-second batch cannot
be recovered. The `seq` index is deliberately not unique: two
processes draining at the same instant could compute the same next
value, and a unique index would turn that race into a swallowed
insert (`INSERT OR IGNORE` cannot distinguish a seq collision from a
genuine duplicate id). A duplicated seq only degrades ordering
between those two rows to the id tiebreak.

### Collection settings update atomically (M5)

The four setters used to read the settings (one lock acquisition),
mutate, then write six independent upserts (another) — concurrent
updates could clobber each other, and a failure mid-write left half
the keys updated. They now go through `update_collection_settings`,
which holds one connection lock and writes all six keys inside one
transaction; a failure rolls back. A concurrent-update regression
test (four threads × 50 updates on different fields) guards it.

### Matching is case-sensitive everywhere (M4)

Policy: case-sensitive matching in every component. POSIX hooks and
the Rust backend already were (substring `contains`, prefix
`starts_with`, shell `case` patterns). PowerShell was the exception
— its denylist used `-match` (case-insensitive) and its directory
prefix used `OrdinalIgnoreCase` — and is now `-cmatch` and
`Ordinal`, matching the rest. The Activity exclusion preview was
already case-sensitive (`includes` / `startsWith`).

### Directory matching has segment boundaries (M7)

One rule, applied in the zsh hook, the bash hook, the PowerShell
hook, the Rust backend (`matches_directory_pattern`), and the
Activity exclusion preview: a directory pattern P matches working
directory D iff `D == P` or D starts with `P + "/"` (or `P + "\"`
on Windows, where `\` is the separator). A trailing `/` on the
pattern is ignored; the root pattern `/` matches every absolute
path; an empty pattern never matches. The sibling trap this fixes:
`/Users/example/secret` must not match
`/Users/example/secret-project`. Existing patterns narrow accordingly
— a pattern that used to (wrongly) exclude a sibling no longer does.

### Bash leading-space privacy: check before stripping (M10)

Bash `history 1` prints each line as a width-5 number, two spaces,
then the command verbatim (verified live: the typed leading space
survives in history output). The hook extracts the command by
removing through the first space, then used to strip all leading
whitespace *before* checking for a leading space — so the check
could never fire and leading-space commands were recorded (unless
the denylist happened to catch them). The check now runs on the raw
remainder before the strip: the remainder starts with one separator
space, plus one more exactly when the command was typed with a
leading space, so the test is two leading spaces. Verified live for
both shells with a leading-space command that is not on the denylist
(` echo leading-space-secret` is never recorded). `HISTCONTROL`
interactions: `ignorespace` drops the line from history entirely
(same outcome, verified live); `ignoredups` / `erasedups` can hide
repeated commands.

## Decisions made in the Command Associations milestone (2026-12-05)

### Two independent many-to-many relationships (migration 0009)

Captured commands can be linked to journal entries and to experiment
sessions, through two junction tables — `journal_entry_commands`
and `experiment_session_commands` — each with a composite primary
key (so duplicate associations cannot arise) and `ON DELETE CASCADE`
on both foreign keys (so deleting an entry, a session, or a command
removes only the association rows, never the other side). A command
can be linked to many entries and many sessions, and an entry or a
session can hold many commands. The relationships are independent:
linking a command to an entry never creates a session link, and
linking to a session never touches any entry link. No implicit
entry↔session link is stored — entry membership in a session is
still the `journal_entries.session_id` column alone.

### Links are explicit only — no automatic matching

Nothing is ever linked automatically: no timestamp, device, command
text, or session-membership matching, and no automatic entry or
session creation. The only way a link comes to exist is the user
selecting commands in Activity and confirming a target, or the
equivalent explicit call. This follows from the remediation audit's
acceptance that capture is best-effort observation: an automatic
match would present a guess as a fact.

### Associations use command ids, never device identity

Links are keyed by command id (`command_activity.id`) only. They do
not depend on `device_id`: commands captured before registration
(`device_id` NULL) link exactly like registered ones, and a link
survives any later device merge/split because it never references a
device. This is why the associations milestone could proceed while
device identity stays hostname-based (see "Device identity remains
hostname-based for now" above) — nothing in the association model
leans on `device_id` being reliable.

### Direct vs inherited session commands

A session's command list has two sources, combined at read time by
`Db::commands_for_session`:

- **Direct:** the user explicitly linked the command to the session
  (`experiment_session_commands`).
- **Inherited (via entry):** the command is linked to a journal
  entry that belongs to the session (`journal_entry_commands` +
  `journal_entries.session_id`).

The two are stored independently and only combined in the read
query (one query for the commands with a direct flag, one for all
the entry sources — no N+1). A command with both sources is listed
once, with `direct: true` and its entry sources named; a command
linked through two entries in the same session is listed once with
both entries named. Removing the direct link leaves the inherited
visibility intact, and vice versa — unlinking never touches the
other kind of association.

### Association views are chronological, oldest first

Both `commands_for_journal_entry` and `commands_for_session` order
by `occurred_at ASC, seq ASC, id ASC` — oldest first, like the
session timeline, so a reader follows the work in the order it
happened. This deliberately differs from the Activity list
(newest-first): an association view tells the story of one piece of
work, not the latest activity. The `seq` tiebreak keeps same-second
commands in drain order.

### Unlinking removes only the relationship

Unlinking a command from an entry or a session deletes exactly one
junction row. It never deletes the command activity record, the
entry, or the session. In the session view, only a direct link can
be unlinked: a command that is there only through an entry has no
direct link to remove, and the user must unlink it from the entry
instead — the session view never offers an action that would
silently remove an entry association.

### The free-text `commands` field is separate

A journal entry's `commands` field (migration 0002) is manually
authored text, stored only and never executed. It is untouched by
this milestone and is never merged with captured command activity:
the entry detail shows it as "Commands" and the linked rows as
"Captured commands", as two distinct sections.

### Linking flow: select, pick, confirm, persist atomically

From Activity: select one or more commands, choose "Link to
entry…" or "Link to session…", pick an existing target (the picker
shows type/status and date alongside the title, so similar titles
can be told apart, and can be filtered by title), and confirm in
the panel, which names the target and the number of selected
commands and states the scope (entry-only, or direct session link).
The bulk link runs in one transaction: an unknown target or
command id fails the whole selection (nothing partially applied),
already-linked commands are harmless no-ops, and the selection is
cleared only on success — on failure it is preserved so the user
can retry. Selection itself is unchanged: Select All, Shift-click,
filtering, and bulk delete behave exactly as before, and linking
never links to both an entry and its session.

### Pre-existing navigation fix found while building this

Opening a published entry from a session timeline (or from a
session's captured-commands list) visibly did nothing: `openDetail`
in `App.tsx` changed the view but left the Experiments section
mounted, and the entry detail only renders in the journal section.
(Drafts worked, because the editor path did switch sections.) The
fix is one line — `openDetail` now switches to the journal section;
returning (Back / Esc) already restores the session via
`detailReturn`. Covered by the smoke test's via-entry round trip.

### Link panel: request guard, loading state, distinct load error (audit M1, 2026-12-06)

The 2026-12-06 associations audit found the link panel in
`ActivityPage` could briefly show the wrong kind's targets: it set
`linkKind` immediately but applied the candidates only after the
awaited list call, with no guard — switching kinds mid-load let the
slower first call overwrite the second kind's list. The backend
rejected any mismatched pick, so no wrong link was possible, but
the failure was confusing. The same code path also rendered a
false "No journal entries yet" while candidates were still loading
(the list starts empty) and on load failure. Fixed with a
monotonic request id (only the latest open's results apply), the
candidates cleared plus a "Loading…" state on open, and a distinct
panel-local load-failure message. The create-session panel reuses
the same panel conventions.

### Related entries keep the session return context (audit M2, 2026-12-06)

The audit found that opening a related entry from an entry detail
dropped the session return context: `EntryDetail`'s related-entry
buttons called `onOpenEntry` wired directly to `openDetail`, which
unconditionally reset `detailReturn` to journal — so Back from the
related entry landed on the Journal list instead of the session.
Fixed by threading the current session `detailReturn` through in
`App.tsx` (same pattern as the Edit button beside it). Covered by
a smoke check: session → entry → related entry → Back returns to
the session.

### Create session from selected commands (2026-12-06)

From Activity: select one or more commands, choose "Create
session…", enter a required title and optional description, and
confirm. `Db::create_session_with_commands` creates the session
(`in_progress`, no outcome, no `completed_at`) and links every
selected command directly to it through
`experiment_session_commands` in **one** transaction — a blank
title, an empty selection, or an unknown command id fails the
whole operation with no orphan session and no partial links.
Duplicate ids in one call are deduplicated. No journal entry is
created and no existing relationship is touched. The frontend
clears the selection only on success (on failure it is preserved
with the panel open) and opens the new session detail, after
refreshing App's lists so the session is present on Back.

### Command capture is best-effort observation, not an authoritative audit log

Recorded as an accepted limitation by the 2026-12-05 independent
post-remediation audit (verdict: conditional pass). Command capture
is intended to provide a useful record of typed shell commands, but
it provides no absolute no-loss guarantee, and it must not be relied
on as an audit log. Known limitations:

- A narrow drain race remains: a shell process that opened the queue
  file before rotation and writes after the drain's final stability
  check but before the rotated file is deleted writes to an unlinked
  file, and that one command is lost (sub-millisecond window,
  documented in `drain_one_file`). Closing it would need a
  cross-platform file lock around rotation + stability check, or
  hook-side acknowledgement — neither is implemented in this task.
- Concurrent shell appends can interleave mid-line for very large
  commands written in multiple chunks (L5); a torn line is counted
  invalid at drain, never silently merged. Non-UTF-8 lines are
  counted invalid, never stored lossy. (The old 8,000-character
  command cap was removed in the Command Capture & Session Workflow
  Improvements milestone — commands are now stored in full; see
  below.)
- Shell-history-based deduplication is imperfect: the bash hook
  dedups on the history number alone, so after `history -c` (or
  history rotation) the next command can be skipped as a duplicate
  (L11); `HISTCONTROL=ignoredups` / `erasedups` can hide repeated
  commands.
- Commands or arguments may contain secrets. The denylist and
  exclusions are best-effort, not a security boundary: they match
  the command as typed and have documented bypasses (see
  `COMMAND_CAPTURE.md`). The reliable protections are the
  leading-space convention, a command exclusion, or deleting the
  record.

### Device identity remains hostname-based for now

Also recorded as an accepted limitation by the 2026-12-05
independent post-remediation audit. Device identity is based on
normalized hostnames (see "Device identity: one canonical hostname"
above), not on a stable per-installation UUID — the UUID is designed
but not implemented, and this task does not implement it or any
retroactive device reconciliation. Consequences:

- Machines sharing a hostname may be merged: ingestion resolves to
  the oldest registration.
- A hostname change may split a device's history: re-registration
  under the new name creates a new device row, and the old row and
  its commands stay behind with no warning and no backfill.
- Commands captured before device registration may retain a null
  `device_id` (the raw identifier is kept); there is no later
  reconciliation or backfill.
- Command associations must use command IDs and must not depend on
  `device_id`: the association design has to work with `NULL`
  `device_id` rows and with merged or split device history.

## Decisions made in the Command Ignore List milestone (2026-12-06)

Motivation: the existing block list is too severe for routine
commands like `ls`, `cd`, `pwd` — useful occasionally, but noise
in the Activity view. The Ignore list hides them from the view
without deleting them or stopping their capture. User-facing
semantics live in `COMMAND_CAPTURE.md` ("Ignore list" and
"Pattern matching semantics"); this section records the design
decisions behind them.

### Block vs ignore: different mechanisms, deliberately

- **Block list (unchanged):** enforced at capture time by the
  shell hooks and by the Rust drain. A blocked command is never
  recorded. Matching is unanchored substring, case-sensitive
  (`secret` matches `topsecret`), kept for backward compatibility.
- **Ignore list (new):** enforced only at display/filter time.
  An ignored command is captured and stored exactly like any
  other command and can be inspected again via the "Show ignored"
  toggle. Matching is command-token prefix matching, not
  substring — substring matching is too blunt for hiding
  routine commands (ignoring `ls` by substring would also hide
  `gls` and `false`).
- No block patterns were migrated into the Ignore list, and
  there are no default ignore patterns and no automatic
  categorization.

### Tokenizer and matching (token-prefix, case-sensitive)

The tokenizer (`Db::tokenize_command` in Rust, mirrored in
`src/lib/commandTokens.ts` for the frontend preview) splits on
ASCII whitespace, respecting single and double quotes: a quoted
segment is one token with the quotes stripped; an unmatched
quote runs to the end of the command; backslashes are kept
literally. A pattern matches when its tokens match the
beginning of the command's tokens, token for token,
case-sensitively (the same case-sensitive policy as the rest of
capture matching). Arguments after the matched prefix do not
affect the match. The pattern's own tokens are normalized the
same way as the command's — the same tokenizer runs on both
sides.

Explicit limits, kept simple rather than pretending to be a
shell parser:

- No stripping of a leading `sudo` or environment assignments:
  `sudo passwd` does not match the pattern `passwd` (the
  pattern would have to be `sudo passwd`). Stripping would
  silently broaden patterns in a way the user did not ask for.
- No splitting of pipelines, `;`, or `&&` chains: a pattern
  only ever matches the first command in the line. (Matching
  later segments would need real shell parsing; the first
  command is the routine-noise case this list exists for.)
- Leading whitespace is irrelevant (tokenization skips it);
  an empty pattern never matches.
- The examples table in `COMMAND_CAPTURE.md` is the contract:
  `ls` matches `ls -la` but not `gls -la`; `git fetch`
  matches `git fetch origin` but not `git pull origin` or
  `git fetch-all`; `git` matches `git status`.

### Display/filter layer: filtering inside the Rust list query

Ignore filtering happens in `Db::list_command_activity`, not
in the frontend. The frontend-only alternative was rejected
because pagination and counts would go strange (a page of 100
rows could shrink to a handful, and the "N commands" count
would count rows the user cannot see). With backend filtering,
`offset`/`limit` count matching rows only: the filtered path
pages through unfiltered rows in 500-row chunks and applies
the Rust matcher, so a page is always a full page of visible
rows and the count is the visible count.

- `CommandFilters.include_ignored: Option<bool>` — absent or
  false means ignored rows are excluded; true means they are
  included. The Activity "Show ignored" toggle sets it; when
  it is on, ignored rows carry a muted "Ignored" badge.
- An `include_ignored: true` list also filters out rows the
  other filters exclude, exactly like a normal list.
- Ignored rows are still fully inspectable: opening one shows
  its detail view, and the detail reports which ignore pattern
  is hiding it, with a "Remove that pattern" action.
- The Activity list reloads when an ignore rule is saved from
  a detail view, because the rule changes which rows the list
  shows (unlike a block rule, which only affects future
  collection and needs no reload). Removing a pattern makes
  matching commands visible again with no other action.

### Persistence: a settings key, no migration

Ignore patterns live in `app_settings` under the key
`collection.ignore_commands`, alongside the block and
important lists (`CollectionSettings.ignore_commands`).
`store_collection_settings` now writes seven keys, and
`Db::set_ignore_patterns` goes through the existing
`update_collection_settings` path with a dedicated
`set_ignore_patterns` Tauri command. No schema change was
needed: the patterns are display-only state, not per-command
data, so a column or a table would have been the wrong shape.
Validation reuses the exclusion limits (non-empty, ≤500
characters, ≤100 patterns) with its own error wording.

### Hooks never see the list

The shell hooks receive no ignore state: nothing is excluded
at capture time, so there is nothing for the hooks to enforce,
and `write_collection_state_files` does not write the list.
(The `set_ignore_patterns` command likewise does not call
`sync_collection_state_files`, mirroring `set_important_patterns`.)
Backups carry the patterns automatically because they travel
inside `app_settings` in the database.

### Detail prefill: the first token

The CommandDetail "Ignore similar commands" action prefills
the command's **first token** (the executable), not the full
command text: under token-prefix matching the full text would
be an over-specific pattern that hides only that exact
invocation (and its argument tail). The live preview shows
exactly which loaded commands the draft would hide, with a
broadness warning at ≥5 matches, so the user can extend the
draft (e.g. `git` → `git fetch`) before saving. The same
prefill logic (`firstCommandToken`) lives in
`src/lib/commandTokens.ts` next to the TS matcher.

### Proposal: migrate block matching to token-prefix (future, not implemented)

The block list's substring matching and the Ignore list's
token-prefix matching now disagree by design, and the
difference is documented in `COMMAND_CAPTURE.md`. A future
milestone could migrate block matching to the same
token-prefix rule for consistency — `secret` would stop
matching `topsecret`, and the denylist's first-word matching
would become a one-token prefix match. That migration needs
care: existing user exclusion patterns were written under
substring semantics, so it would have to either re-interpret
them (a silent behavior change for patterns that relied on
substring matching) or ask the user to review them. It is
recorded here as a proposal only; this milestone deliberately
did not change block semantics.

## Decisions made in the Command Capture & Session Workflow Improvements milestone (2026-12-06)

### No command-length cap: commands are stored in full

The 8,000-character cap in `validate_queued_command` (`MAX_COMMAND_TEXT_CHARS`) was removed, not raised. The pipeline inspection found it was the only length-based truncation anywhere:

- The hooks never truncate: zsh/bash `__tj_json_escape` escapes backslash/quote/newline/tab/CR so a multiline command stays one JSONL line, and PowerShell uses `ConvertTo-Json -Compress`.
- The queue layer has no per-line length cap (only the 5,000-line queue cap, which drops oldest lines and reports it).
- SQLite TEXT has no practical limit at this scale.
- The frontend truncated only the *display*: `.command-text` used `text-overflow: ellipsis`. That is now a horizontal scroll inside the row (`overflow-x: auto`, `white-space: nowrap`, `overscroll-behavior-x: contain`), so the compact one-row layout keeps its 32px height, timestamps and exit status stay visible, and scrolling the text does not select the row (the scroll happens on the text span, not the row button).
- There was no copy action anywhere; the detail view now has a "Copy full command" button that copies `command_text` straight from the record — never the displayed text — with a clipboard-API fallback to `execCommand`.

A truncated command would be a misleading record, so the deliberate decision is: no length limit at all. A pathological command costs disk only. Empty commands are still rejected. Existing stored commands are untouched.

### Activity actions move out of the detail view

The Star / Block / Ignore section was removed from `CommandDetail` (it now shows only the full text, a copy button, metadata, and Delete). The Settings sections and all underlying persistence and matching are unchanged.

- **Star:** a star toggle button on each Activity row (`★`/`☆`, `aria-pressed`, tooltip). Clicking it stars/unstars immediately without opening the detail view or changing the selection; the list reloads afterwards so the Important-only filter reflects the change. Ingestion-time starring, manual toggle, and the Important-only filter keep their existing semantics.
- **Toolbar:** Block command, Block directory, and Ignore command live in the Activity toolbar for the current selection, reusing the existing settings persistence and matching (block = never recorded, substring; ignore = recorded but hidden, token-prefix). The panel is the confirmation step: it names the exact pattern and shows a live preview (match count over the loaded rows, an example, a broadness warning at ≥5 matches) before anything is saved. Block and ignore stay distinct; a pattern already in the list is reported, not duplicated.
- **"Meaningful common working directory":** every selected command has a working directory, and they are all the same non-empty value. Anything else — a missing directory, or two different ones — disables directory blocking (with a tooltip explaining why). Prefills: block command uses the full text for a single selection and is blank for several (concatenating several commands into one pattern would be nonsense); ignore uses the first token (the executable), because under token-prefix matching the full text would hide only that exact invocation; block directory uses the common working directory.

### Automatic work sessions: drain-time lookup over active periods (migration 0010)

A session is a period of work. While it is active, commands captured on its primary device are automatically associated until it closes. The design decision — recorded here because the brief required it explicitly — is a **hybrid: drain-time lookup against stored active periods**, not a live lookup of "the currently active session" and not a plain `[started_at, completed_at)` window.

- **Representation:** a new table `session_active_periods` (one row per active period: session started/reopened → open period with `ended_at` NULL; close → period ends). The session row's `started_at`/`completed_at` cannot represent multiple active periods (start → close → reopen), which is the data-model change the brief anticipated — no workaround was needed, the table is the change.
- **Association rule (pure function of stored timestamps):** a command associates with a session iff the command's device is the session's primary device AND its `occurred_at` falls inside an active period (`started_at <= occurred_at < ended_at`, or `ended_at` NULL while active). The check runs in `ingest_queued_command_conn`, after a successful insert only (duplicates were already associated — or not — at first ingest), inside the drain transaction. Because the rule uses `occurred_at` (when the command ran), not drain time: a command captured during a session but drained after it closed still associates, and a command captured while the session was closed but drained after a reopen does not. At most one session can match (one active session per device, and a session's periods never overlap), so `LIMIT 1` is a safety net, not a tie-break.
- **Boundary races:** drain and session close both take the single `Db` connection mutex, and the period end is written in the same transaction as the `completed_at` stamp — so association is deterministic: no interleaving within a transaction can make a command's fate depend on timing.
- **One active session per device:** enforced in the backend (`create_experiment_session`, and `update_experiment_session` on any transition to `in_progress` — reopening, or moving an in_progress session to a device that already has one) and surfaced in the UI as the backend's error naming the conflicting session. Sessions with no device never auto-associate and are never checked. The frontend shows "Capturing commands on <device>" on an active session's detail and in the Experiments list.
- **Pre-existing `in_progress` sessions:** migration 0010 backfills one open period from `started_at` (falling back to `created_at` if `started_at` is NULL, so a hand-built row cannot fail the migration), so they DO auto-associate under the same rule — no silent special-casing. Caveat: the backfilled period spans any pre-migration reopen gap (a session that was closed and reopened before the migration has only one period from its original start). Minor in practice: drains run every 30 s, so the spanned gap is at most the time between the last pre-migration close/reopen and the migration.
- **What automatic association does not do:** it preserves ALL captured commands (failed, irrelevant, routine included); it never auto-creates journal entries, change records, or summaries; it never infers success from execution or exit code zero; closing never changes journal entry statuses or implies success. Manual linking (Activity link panels, create-session-from-selection) is unchanged and coexists with automatic links — both are direct `experiment_session_commands` rows.

### Retrospective blurb maps onto the existing `outcome` field

Closing a session allows a short retrospective description/blurb describing what happened and what was accomplished. It maps onto the existing `outcome` field — no new field. Rationale: the close panel already prompts for an outcome, and the blurb *is* the session's outcome as recorded at close. The existing semantics are preserved, not corrupted: closing from `in_progress` keeps the outcome optional; reopening clears it by default unless a revised one is supplied (the M1 blank-clears-outcome rule); changing between terminal statuses still requires a new outcome in the same update. The UI now labels it "Retrospective" (close panel, outcome box, edit panel) to match what it is, but the field, the backend rules, and the stored data are unchanged.

### Retrospective command groups: session-scoped, single membership (migration 0010)

After a session closes, its commands can be organized into groups (e.g. "Initial installation", "Failed experiments", "Final working solution"). Representation, decided explicitly:

- `command_groups` (id, session_id FK `ON DELETE CASCADE`, title, description, created_at, updated_at) + `command_group_commands` junction (PK group_id + command_id, both FKs `ON DELETE CASCADE`).
- **Session-scoped:** a group never spans sessions. Deleting a session deletes its groups; deleting a group deletes only its memberships.
- **Single group per command per session** (move semantics): assigning a command to a group removes it from any other group of the same session in the same transaction. A command can be in a group in one session and ungrouped (or differently grouped) in another.
- **Membership requires session association:** a command can only be grouped if it is in the session's combined command list (directly linked or through an entry in the session) — enforced in `assign_commands_to_group`, which rejects the whole call otherwise. A group never creates an association, and removing a command from a group (or deleting the group) never deletes the command.
- **Display:** `SessionCommand` gains a `group_id` (populated via a LEFT JOIN restricted to the session's groups, so a command grouped in another session never shows a group here, and the join never duplicates a row); `ExperimentSessionDetail` gains `groups` in creation order (`ORDER BY rowid` — `created_at` is only second-precision, so two groups created in the same second would otherwise tie and fall back to random UUID order). The detail view shows each group with its members plus an Ungrouped section, a per-row group picker, and create/rename/delete group actions. Groups never become journal entries.

### Concepts kept distinct

- **Session** = an automatically collected work period (start → capture → close).
- **Command group** = retrospective organization of part of a session.
- **Journal entry** = a narrative record.
- **Change record** = an attempted modification + its result.

Groups do not turn into entries, sessions do not imply success, and automatic association does not create narrative. The four stay separate in the schema, the backend, and the UI.

## Decisions made in the Backup/Restore dialog-hang fix (2026-12-07)

### Why the async dialog API: the blocking call deadlocked the main thread

End-to-end validation (2026-12-06) found "Create Backup" reproducibly
froze the whole UI in the headless VM: no dialog, no file, no error, UI
dead until killed. Root cause, established from the tauri-plugin-dialog
2.9.0 / rfd 0.18.0 / tauri 2.13.0 sources: Tauri 2 executes synchronous
`#[tauri::command]` functions on the **main thread**, and the plugin's
`blocking_fn!` macro calls the non-blocking dialog API (which posts the
dialog work to the main thread) and then blocks the calling thread on
`rx.recv()`. On the main thread that is a deadlock — the event loop is
blocked waiting for a callback only the event loop can deliver.

The fix replaces all `blocking_*` dialog calls with the plugin's
callback API bridged into an awaitable future:

- `await_dialog` (`src-tauri/src/commands.rs`) wraps a plugin call that
  takes a callback (`save_file(f)` / `pick_file(f)`) in a
  `tokio::sync::oneshot` channel and awaits it. The dialog runs on the
  main thread; the future only resolves when it answers; no thread ever
  blocks. `Err` only if the callback is dropped without answering.
- All three dialog commands are now `async fn`: `pick_backup_destination`,
  `pick_backup_file`, `pick_attachment_file`. No `blocking_*` dialog call
  remains anywhere in the app (verified by grep). `tokio` (sync feature)
  was added as a direct dependency; it was already in the lockfile via
  tauri, so no new crate entered the build graph.
- The three commands are generic over `R: tauri::Runtime` so the dialog
  tests can drive the real commands through a mock app
  (`src-tauri/tests/dialog_commands.rs`).

### What happens on dialog failure, and what never happens

- **Cancellation is a quiet no-op.** rfd returns `Option<FilePath>`,
  and `None` conflates user cancellation with dialog failure — the
  plugin exposes no way to distinguish them. The fix treats `None` as
  cancellation: no error banner, busy state cleared, nothing chosen.
  This is a documented limitation, not a bug we can fix at our layer.
- **A genuine dialog failure** (the callback dropped without answering)
  surfaces as an error naming the dialog ("Failed to open the save
  dialog") and the operation can be retried — the UI never retries
  silently and never falls back to a default path.
- **Never silently choose a backup path.** No default destination is
  ever invented; if the user closes the dialog without picking, no
  backup is created and no restore is attempted.

### Picking is not working: the busy overlay names the phase

The file dialog is not an operation yet — no data is read or replaced
while the user is still choosing a file — so the app-wide overlay now
names the phase instead of claiming work is in progress
(`BackupBusyPhase = "picking" | "working"` in `SettingsPage.tsx` /
`App.tsx`). While picking, the Create Backup button reads "Waiting for
dialog…" and the overlay says the file dialog is open and nothing has
changed yet; once a path is chosen it switches to "Working…" /
"Backup or restore in progress".

### Overlapping operations cannot be launched

`backupOpRef` (a ref set synchronously at handler entry, released in
`finally`) guards all four backup/restore handlers
(`createBackup`, `pickBackupToRestore`, `confirmRestore`,
`confirmRawRecoveryRestore`), so at most one backup/restore operation
can ever be in flight even if a second click lands before React
re-renders and disables the buttons. The guard is synchronous (a ref,
not state) precisely because state updates are not immediate.

### Verification limits (honest statement)

- The async commands are verified end-to-end through the real plugin
  and the real GTK dialog in `src-tauri/tests/dialog_commands.rs`
  (mock app + `xdotool` dismissal; environment-gated to an X display,
  passes vacuously elsewhere). A probe also confirmed the GTK save
  dialog opens and resolves on cancel in this environment.
- The original freeze cannot be reproduced or re-verified in the real
  app on this VM: its EGL stack is broken below the app
  (`eglGetDisplay` fails with `EGL_BAD_PARAMETER` even for the
  surfaceless platform, before any driver loads, with a consistent
  mesa set), so the WebKit web process never starts and the app stays
  blank. The dialog fix therefore still needs verification in the real
  app on a normal desktop/macOS — the smoke tests (stubbed backend)
  and the Rust suite are the verification so far. The dialog backend
  itself is gtk3 (the plugin's default feature), not xdg-portal: the
  portal is only used when the plugin's `xdg-portal` feature is
  enabled, which it is not — so the validation's "portal failure"
  premise was wrong, and the headless error path (dialog genuinely
  failing) is not reproducible here either.

## Decisions made in the Session Workflow and Activity UX Refinement milestone (2026-12-07/08)

### (a) The new lifecycle: In progress / Ended, and what died with the verdicts

A session is a period of work, not a task that succeeds or fails, so
the status model is exactly `in_progress` / `ended`. Migration 0011
maps `successful` / `failed` / `abandoned` to `ended` and admits only
the two statuses in the new CHECK. Two rules defined in terms of the
old statuses are gone, not adapted:

- The **terminal→terminal outcome rule** (changing between terminal
  statuses required a new outcome in the same update) has nothing to
  switch between anymore — there is one ended status. Retired
  statuses are rejected as invalid on create and update, and a raw
  insert of one fails at the CHECK.
- The **close-after-reopen blank-clears-outcome rule** (M1) is gone
  for the same reason: ending never clears the retrospective, so
  there is no carried-over outcome to clear.

Ending only stamps `completed_at` and closes the open active period;
it requires no title, description, or retrospective. Ending an
already-ended session is a no-op (no `completed_at` rewrite, no
`updated_at` bump).

### (b) The retrospective is content: `outcome` keeps its name, edited inline

The `outcome` column keeps its name and content — it IS the
retrospective text now. Renaming the column would churn every query,
the backup shape list, and the tests for no benefit; its docs were
rewritten to say so. Title, description, outcome, and primary device
are edited inline in SessionDetail (draft state + Save/Discard when
dirty, one patch with only changed fields; empty title rejected,
empty description/outcome clears the field, clearing the device uses
the explicit clear flag). The separate Edit and Edit Retrospective
actions and the `SessionEditor` component are removed. No automatic
summaries, labels, or AI-generated retrospective content.

### (c) Reopening an ended session preserves everything

Reopening (`ended` → `in_progress`) clears `completed_at`, opens a
fresh active period, and **preserves** the retrospective — never
silently discard existing retrospective content. Reopening with a
supplied outcome sets it; reopening without one keeps the old text.
A session ended with a retrospective written while in progress keeps
that text through the end, too.

### (d) One active session per device, and `session_active_periods`, are unchanged

They key off `in_progress` vs not, so the new lifecycle needs no
change there: ending closes the open period in the same transaction
as the `completed_at` stamp, reopening opens a fresh one, and the
one-active-session-per-device enforcement (backend + UI) still
applies to `in_progress` sessions only. The drain-time
auto-association rule is untouched.

### Migration 0011 mechanics: why the runner disables FKs

SQLite cannot change a CHECK constraint in place, so 0011 recreates
`experiment_sessions` with the new CHECK, copies rows with the CASE
mapping, drops the old table, renames, and recreates both indexes.
With FK enforcement ON, `DROP TABLE` first deletes the session rows,
cascading into `experiment_session_commands` / `command_groups` /
`session_active_periods` and nulling `journal_entries.session_id`
and `change_records.session_id` (verified empirically 2026-12-07);
`PRAGMA legacy_alter_table=ON` did NOT prevent RENAME from updating
child FK references on this SQLite version. So `run_migrations_conn`
now disables FK enforcement for the duration of each migration
transaction and restores it afterwards (restore in a `let` binding,
not `?`, so FKs come back even when the migration fails).
Migrations never rely on FK enforcement to fail, so this changes
nothing for 0001–0010; restore still verifies foreign keys on the
installed DB afterwards (`check_live_integrity`). No rows are
added/removed, so `COUNTED_TABLES` verification is unaffected; v10
backups migrate through 0011 on staged copies, v11 backups are
newer-schema for older builds and rejected there.

### Immediate session start (Part 2)

`Db::start_session(device_id, title)` + the `start_session` Tauri
command: no form, no required title; `started_at` is now; the
device is the current registered device resolved by the existing
`resolve_current_device` (hostname → registered device, `None` if
unregistered — never registers or invents a device). If an active
session already exists for that device, the existing session is
returned (`created: false`) and the frontend navigates to it with a
toast, instead of creating a duplicate. Lookup + insert run under
the single Db mutex, so concurrent starts cannot duplicate. The
device-less scope is one scope too: a start with no device returns
the active device-less session instead of stacking up untitled
duplicates. The default title is generated by the **frontend** from
local time ("Session — Dec 7, 2026, 6:36 PM" via `formatDateTime`);
the backend falls back to "Untitled session" for a blank title. The
user fills in a real title later as part of the retrospective.
No-device case: the session is created with `device_id = None` and
never auto-associates until a device is set; the detail shows the
existing "No primary device — automatic capture needs one" copy.
The "Create session from selected commands" flow is unchanged
(required title + optional description, device None, links
commands): the two paths coexist — from-selection creation
deliberately names a session; quick start generates a timestamped
title and captures on the current device.

### Command detail actions (Part 1)

Block/ignore moved from the Activity toolbar back into
`CommandDetail` ("Block commands like this", "Block this directory",
"Manage ignore-list behavior"), where the target is unambiguous.
Semantics unchanged (blocked = never recorded, substring for
commands / directory-boundary for directories; ignored = recorded
but hidden, token-prefix). The preview (count of matching loaded
rows + example + broadness warning at ≥5) is computed in the detail
against rows passed in as a prop from ActivityPage. The detail also
names the ignore pattern currently hiding the command, if any, with
a "Remove that pattern" action. `matchesDirectoryPattern` moved
from ActivityPage into `src/lib/commandTokens.ts` as a shared
export. Starring stays on the Activity row (★/☆ toggle).

### Session command list (Part 3)

New shared `src/components/CommandRow.tsx`, used by both
ActivityPage and SessionDetail — same compact one-row presentation
(command text scrolling horizontally, local time, exit status
✓/✕/?, star). Activity: checkbox + star toggle button + main area
is a button opening the detail + Ignored badge. Session: no
checkbox, star as static indicator only (starring stays an
Activity-list action), main area is a div, plus a slim meta line
beneath each row with source chips (Direct link / Via entries),
group picker, and "Unlink direct link" (direct only). Group
sections (Ungrouped + groups) preserved. EntryDetail keeps its
existing assoc-row presentation (out of scope).

### Local date/time display (Part 5)

All display formatting goes through `src/lib/dates.ts` helpers
(`formatDateTime` / `formatDate` / `formatTime` / `localDayKey` /
`dateGroupLabel`) using `new Date(iso)` + `toLocale*` — local
timezone, DST-aware via Intl; no `toLocale*` calls outside
`dates.ts`. Storage is unchanged (UTC instants); ordering stays on
stored timestamps, never formatted strings; no fixed offset is ever
applied. One hardening fix: `parseStored` treats timezone-less ISO
strings as UTC (append `Z`, normalise space→`T`), so a legacy or
hand-built row without `Z` can't display shifted (previously `new
Date("2026-12-04T20:00:00")` parsed as local time). Tests:
`scripts/dates-test.mts` (Node 24 native TS, child processes per
TZ) covers UTC→local conversion, DST spring-forward 2026-03-08 /
fall-back 2026-11-01, near-midnight dates, and timezone-less
strings. The only direct `new Date(` outside dates.ts is
ActivityPage's today/yesterday computation (local, correct).
