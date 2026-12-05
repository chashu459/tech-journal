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

On macOS no extra system libraries are needed. On Linux, run
`npm run tauri dev` from a desktop session; on a headless Linux VM the
window cannot open (no display, no browser binary) — verify with
`cargo test` and `npm run build` instead (see "Linux notes" below).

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

- In the UI: click **Seed example data (dev)** in the Journal empty
  state or the Devices page footer.
- From Rust: `tech_journal::seed::seed_icloud_scenario(&db)`.

It builds the Windows-desktop / iCloud Photos / directory-junction
scenario in one transaction and refuses to run unless the database is
empty, so it can never duplicate or pollute real data. See
`src-tauri/src/seed.rs` for exactly what it creates. Since Milestone 2
the main entry also links its experiment session directly
(`session_id`) and carries the junction command and file paths.

## Linux notes (this VM)

The Rust tests and the frontend build run on Linux as-is. Building the
full Tauri app on Linux additionally needs the system libraries:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libsoup-3.0-dev \
  libjavascriptcoregtk-4.1-dev
```

macOS needs no extra system libraries for Tauri.

**This VM, December 2026:** the image ships the WebKitGTK/GTK
*runtime* libraries but not the `-dev` packages, and `libzstd-dev`
cannot install because the image pins `libzstd1` to a `+hatch2`
rebuild that conflicts with `libzstd-dev`'s exact version dependency
(`apt-get update` also stalls on this VM's mirror). `cargo test` and
`cargo clippy` were verified with minimal local pkg-config shims and
linker symlinks that live outside the repo — `/tmp/tj-pc/*.pc`
(`gtk+-3.0`, `gdk-3.0`, `gdk-x11-3.0`, `gdk-pixbuf-2.0`,
`webkit2gtk-4.1`, `ayatana-appindicator3-0.1`) and
`/tmp/tj-link-libs/*.so` (symlinks to the installed runtime `.so.0`
files) — invoked as:

```sh
PKG_CONFIG_PATH=/tmp/tj-pc RUSTFLAGS="-L /tmp/tj-link-libs" \
  cargo test --manifest-path src-tauri/Cargo.toml
```

The `-sys` crates only use pkg-config for link flags; no C is
compiled, so the shims are sufficient. Recreate them from
docs/DECISIONS.md if `/tmp` is cleared. In Milestone 2 the GUI was run
under Xvfb on this VM and 7 real screenshots were obtained in
`docs/screenshots-m2/`; the built frontend was also verified by serving
`dist/` with `vite preview` and fetching the HTML/JS with `curl`. macOS launch
remains untested — run the app on a Mac before release.

## Adding a migration

1. Add `src-tauri/migrations/000N_what_it_does.sql` (next number;
   current version is 3).
2. In `src-tauri/src/db.rs`, add the `include_str!` constant and the
   `(N, MIGRATION_000N)` entry in `run_migrations`, and bump
   `CURRENT_SCHEMA_VERSION` to N.
3. Add a test that opens a database, runs migrations, and asserts the
   new behaviour (and that a database migrated from an earlier version
   still works).

Never edit an applied migration after it has been applied anywhere —
migrations are append-only.
