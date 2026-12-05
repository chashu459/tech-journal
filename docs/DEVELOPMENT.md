# Development

## Prerequisites

- Rust stable — install via [rustup](https://rustup.rs/):
  `curl https://sh.rustup.rs -sSf | sh -s -- -y --default-toolchain stable`
- Node 20+ and npm (Node 24 works).
- macOS for the desktop target. Linux works for Rust tests and the
  frontend build; running the Tauri app on Linux needs the Tauri system
  libraries (see below).

## Setup

```sh
npm install
```

## Running the app

```sh
npm run tauri dev        # Vite dev server + Tauri window
```

The database is created on first run under the OS application-data
directory (`~/Library/Application Support/TechJournal/` on macOS). To
point it somewhere else during development:

```sh
TECHJOURNAL_DATA_DIR=/tmp/tj-dev npm run tauri dev
```

## Running tests

```sh
# All Rust tests (unit + integration)
cargo test --manifest-path src-tauri/Cargo.toml

# One test file
cargo test --manifest-path src-tauri/Cargo.toml --test icloud_scenario

# Frontend type-check + production build (no Tauri needed)
npm run build
```

Integration tests use real SQLite files in fresh temp dirs
(`tempfile`) — no mocks, no shared state, and they never touch the
real application-data directory.

## Formatting and warnings

```sh
cargo fmt --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets
```

Keep the tree warning-free; fix warnings rather than silencing them.

## Resetting the dev database

Delete the database file (and its `-wal` / `-shm` sidecars) while the
app is not running:

```sh
rm ~/Library/Application\ Support/TechJournal/database/techjournal.db*
```

The app recreates it and re-runs migrations on next launch. There is
no "reset" button in the app — deleting a database is a deliberate,
manual act.

## Seeding the iCloud scenario

- In the dev UI: click **Seed iCloud scenario**.
- From Rust: `tech_journal::seed::seed_icloud_scenario(&db)`.

It builds the Windows-desktop / iCloud Photos / directory-junction
scenario in one transaction and refuses to run unless the database is
empty, so it can never duplicate or pollute real data. See
`src-tauri/src/seed.rs` for exactly what it creates.

## Linux notes (this VM)

The Rust tests and the frontend build run on Linux as-is. Building the
full Tauri app on Linux additionally needs the system libraries:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libsoup-3.0-dev \
  libjavascriptcoregtk-4.1-dev
```

macOS needs no extra system libraries for Tauri.

## Adding a migration

1. Add `src-tauri/migrations/0002_what_it_does.sql`.
2. In `src-tauri/src/db.rs`, add the `include_str!` constant and the
   `(2, MIGRATION_0002)` entry in `run_migrations`, and bump
   `CURRENT_SCHEMA_VERSION` to 2.
3. Add a test that opens a database, runs migrations, and asserts the
   new behaviour (and that a database migrated from 0001 still works).

Never edit `0001_initial.sql` after it has been applied anywhere —
migrations are append-only.
