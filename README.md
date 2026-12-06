# TechJournal

A local-first, cross-platform personal technology journal and knowledge
base. It helps you remember what you changed on your computers, why you
changed it, how you did it, what didn't work, and how to undo it — plus
the software you've discovered and the technical knowledge you've picked
up along the way.

**Terminal Command Capture** (this repo state): opt-in capture of
finished interactive terminal commands (zsh, bash, PowerShell;
CMD unsupported) via shell hooks that spool JSON lines to a queue
file the app drains — Activity list with filters and detail view,
Settings for enable/pause, shell-integration install/remove, and
exclusions, migration 0005. See `docs/COMMAND_CAPTURE.md`. No sync,
no AI, no server, and no other monitoring: filesystem, registry,
service, and system monitoring are still out of scope.

Backup and Restore (Settings → Backup and Restore) creates a verified, portable `.tjbackup` file — the whole database, attachments, and any commands still waiting in the queue — and restores it, replacing current data after a preview and confirmation, with a pre-restore safety backup kept in `backups/`. See [docs/BACKUP_AND_RESTORE.md](docs/BACKUP_AND_RESTORE.md). Backups are not encrypted.

Milestone 2 delivered the Journal interface — a real app shell
(sidebar navigation, Journal + Devices working, the other sections
as clearly-marked placeholders), a journal editor with tags,
experiment sessions, commands, file paths and attachments,
filtered/searchable chronological journal list, entry detail view,
device management with "Register this Mac", and migration 0002.

Milestone 1 delivered the project skeleton, SQLite data model, Rust
backend with Tauri commands, tests, seed data, and docs.

## Principles

- **Local-first.** Works completely offline. No server, no network, no
  external service is required — or used.
- **Privacy-first.** No telemetry, no background monitoring, no data
  transmission. Nothing is collected automatically except terminal
  commands, and only when you explicitly enable command capture —
  every other record is entered or imported by you.
- **Manual documentation, with one opt-in exception.** The app never
  watches your keystrokes, clipboard, filesystem, registry, or
  system configuration. Terminal command capture is the single
  exception: opt-in, pausable, and limited to finished commands
  (never output). See `docs/COMMAND_CAPTURE.md`.
- **Durable identity.** Domain records use UUIDs, not integer IDs, so
  records keep their identity across devices and a future sync.
- **Historical integrity.** History is preserved, not overwritten:
  configurations are superseded (never edited in place), and a change
  record's outcome is never rewritten when its disposition changes.

## Stack

| Layer | Choice |
|---|---|
| Desktop framework | Tauri 2 |
| Frontend | React + TypeScript (Vite) |
| Backend | Rust |
| Database | SQLite (rusqlite, bundled SQLite with FTS5) |
| Search | SQLite FTS5 |
| Attachments | Local filesystem, metadata in SQLite (real SHA-256) |
| File picker | tauri-plugin-dialog (OS file picker) |
| Hashing | sha2 crate (real SHA-256 of attachment bytes) |

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the layering and
[docs/DECISIONS.md](docs/DECISIONS.md) for why rusqlite was chosen over
SQLx, and the other decisions baked into Milestone 1.

## Quickstart

Prerequisites: Rust stable (`rustup`), Node 20+, macOS for the desktop
target (the data model already represents Windows devices; see below).

```sh
# Install frontend dependencies
npm install

# Run the app in development (Vite + Tauri)
npm run tauri dev

# Run the Rust tests (real SQLite files in temp dirs — no mocks)
cargo test --manifest-path src-tauri/Cargo.toml

# Type-check + build the frontend only
npm run build
```

## Where data lives

On macOS:

```text
~/Library/Application Support/TechJournal/
  database/techjournal.db   # SQLite, WAL mode
  attachments/              # files; the DB stores relative paths only
  backups/
  config/
```

Paths are resolved portably (see `src-tauri/src/paths.rs`) and never
hardcode a username. For development and tests, set
`TECHJOURNAL_DATA_DIR` to point the tree somewhere else.

## Seeding the test scenario

The dev UI has a **Seed iCloud scenario** button, or from Rust tests the
`seed_icloud_scenario` function builds the full iCloud Photos /
directory-junction scenario (Windows desktop, three change attempts,
verified configuration, knowledge item, tags, relationship) in one
transaction. It refuses to run unless the database is empty. See
`src-tauri/src/seed.rs`.

Note: the scenario's Windows commands (`mklink /J …`, `rmdir …`) are
stored as **text only**. The app never executes them, and the macOS dev
machine never runs them.

## Project layout

```text
.
├── src/                    # React + TypeScript frontend (M2 app shell)
│   ├── App.tsx             # shell: sidebar + section routing + theme
│   ├── styles.css          # CSS variables, light/dark themes
│   ├── lib/
│   │   ├── api.ts          # centralised Tauri invoke() wrappers
│   │   ├── types.ts        # mirrors of the Rust models
│   │   └── dates.ts        # the one date-formatting strategy (UTC stored, local displayed)
│   └── components/         # Sidebar, JournalPage, EntryList/Card/Editor/Detail,
│                           # DevicesPage, FilterBar, TagInput, EmptyState, PlaceholderPage
├── src-tauri/
│   ├── Cargo.toml
│   ├── tauri.conf.json     # bundle id: com.chashu.techjournal
│   ├── capabilities/       # Tauri 2 capability sets (incl. dialog:default)
│   ├── migrations/
│   │   ├── 0001_initial.sql
│   │   └── 0002_journal_editor_fields.sql
│   ├── src/
│   │   ├── main.rs         # binary entry point
│   │   ├── lib.rs          # Tauri app wiring (+ dialog plugin)
│   │   ├── db.rs           # all SQLite access + migrations runner
│   │   ├── models.rs       # domain structs
│   │   ├── commands.rs     # Tauri commands (thin wrappers over Db)
│   │   ├── device_detect.rs # "Register this Mac" detection (macOS/Windows only)
│   │   ├── paths.rs        # portable data-directory resolution
│   │   └── seed.rs         # iCloud scenario seed data
│   └── tests/              # integration tests (real temp-file SQLite)
├── docs/
│   ├── ARCHITECTURE.md
│   ├── DEVELOPMENT.md
│   └── DECISIONS.md        # outstanding decisions + assumptions
└── package.json
```

## What is NOT in Milestone 2

- Experiments, Configurations, Software, Knowledge, and Settings pages
  (placeholders in the sidebar; coming in later milestones).
- Synchronization, a server, or any network feature.
- Encryption at rest (FileVault is the interim protection; see
  [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#encryption)).
- AI integration or automatic activity monitoring (both explicitly out
  of scope, permanently for monitoring).
- Markdown rendering: entry text renders as plain text with preserved
  line breaks (see [docs/DECISIONS.md](docs/DECISIONS.md)).
