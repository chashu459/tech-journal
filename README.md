# TechJournal

A local-first, cross-platform personal technology journal and knowledge
base. It helps you remember what you changed on your computers, why you
changed it, how you did it, what didn't work, and how to undo it — plus
the software you've discovered and the technical knowledge you've picked
up along the way.

**Milestone 1** (this repo state): project skeleton, SQLite data model,
Rust backend with Tauri commands, tests, seed data, and docs. No polished
frontend yet, no sync, no AI, no monitoring, no server.

## Principles

- **Local-first.** Works completely offline. No server, no network, no
  external service is required — or used.
- **Privacy-first.** No telemetry, no background monitoring, no data
  transmission. Nothing is collected automatically; every record is
  entered or imported by you.
- **Manual documentation.** The app never watches your shell history,
  keystrokes, clipboard, filesystem, registry, or system configuration.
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
| Attachments | Local filesystem, metadata in SQLite |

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
├── src/                    # React + TypeScript frontend (minimal dev UI)
├── src-tauri/
│   ├── Cargo.toml
│   ├── tauri.conf.json     # bundle id: com.chashu.techjournal
│   ├── capabilities/       # Tauri 2 capability sets
│   ├── migrations/
│   │   └── 0001_initial.sql
│   ├── src/
│   │   ├── main.rs         # binary entry point
│   │   ├── lib.rs          # Tauri app wiring
│   │   ├── db.rs           # all SQLite access + migrations runner
│   │   ├── models.rs       # domain structs
│   │   ├── commands.rs     # Tauri commands (thin wrappers over Db)
│   │   ├── paths.rs        # portable data-directory resolution
│   │   └── seed.rs         # iCloud scenario seed data
│   └── tests/              # integration tests (real temp-file SQLite)
├── docs/
│   ├── ARCHITECTURE.md
│   ├── DEVELOPMENT.md
│   └── DECISIONS.md        # outstanding decisions + assumptions
└── package.json
```

## What is NOT in Milestone 1

- A polished frontend (the UI is a dev harness).
- Synchronization, a server, or any network feature.
- Encryption at rest (FileVault is the interim protection; see
  [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#encryption)).
- AI integration or automatic activity monitoring (both explicitly out
  of scope, permanently for monitoring).
