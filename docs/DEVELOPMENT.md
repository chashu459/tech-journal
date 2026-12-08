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

**Development builds only.** The seed command, the `seed` module,
and the seed buttons are all compile-time gated out of release
builds (`#[cfg(debug_assertions)]` on the backend, `import.meta.env.DEV`
on the frontend — see docs/DECISIONS.md). In the UI, click **Seed
example data (dev)** in the Journal empty state or the Devices page
footer; those controls do not exist in a production build. From Rust
(debug builds / tests only):
`tech_journal::seed::seed_icloud_scenario(&db)`.

It builds the Windows-desktop / iCloud Photos / directory-junction
scenario in one transaction and refuses to run unless the database is
empty, so it can never duplicate or pollute real data. See
`src-tauri/src/seed.rs` for exactly what it creates. Since Milestone 2
the main entry also links its experiment session directly
(`session_id`) and carries the junction command and file paths.

To verify the gate: build both profiles and check the seed command
name is present in the debug binary and absent in the release binary
(`strings target/debug/tech-journal | grep -c seed_icloud_scenario`
should be > 0; the same on `target/release/tech-journal` should be
0), and check the production frontend bundle contains no seed UI
(`grep -c "Seed example data" dist/assets/*.js` should be 0) while
the Vite dev server serves it. Note: `vite build --mode development`
does NOT turn the seed UI on — `import.meta.env.DEV` is true under
the dev server, not under a `--mode development` build — so do not
use a `--mode` build to verify the dev side; use `npm run dev`.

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
PKG_CONFIG_PATH=/tmp/tj-pc RUSTFLAGS="-L /tmp/tj-link-libs -C link-args=-Wl,--unresolved-symbols=ignore-all" \
  cargo test --manifest-path src-tauri/Cargo.toml
```

The `-sys` crates only use pkg-config for link flags; no C is
compiled, so the shims are sufficient. If `/tmp` is cleared, recreate
them: minimal `.pc` files in `/tmp/tj-pc/` (`gtk+-3.0`, `gdk-3.0`,
`gdk-x11-3.0`, `gdk-pixbuf-2.0`, `webkit2gtk-4.1`,
`javascriptcoregtk-4.1`, `libsoup-3.0`, `ayatana-appindicator3-0.1`,
`dbus-1` — each with `Libs: -l<name>` and a `Requires:` line pointing
at `.pc` files the image does ship, e.g. `webkit2gtk-4.1` requires
`javascriptcoregtk-4.1`, `gtk+-3.0`, and `libsoup-3.0`), plus
linker names in `/tmp/tj-link-libs/`. Symlinks to the installed
runtime libraries for the ones that exist under
`/usr/lib/x86_64-linux-gnu/`: `libgtk-3.so -> libgtk-3.so.0`,
`libgdk-3.so -> libgdk-3.so.0`,
`libgdk_pixbuf-2.0.so -> libgdk_pixbuf-2.0.so.0`,
`libdbus-1.so -> libdbus-1.so.3`, `libatk-1.0.so -> libatk-1.0.so.0`.
The same holds for the rest of the stack: the runtime libraries
`libjavascriptcoregtk-4.1.so.0`, `libsoup-3.0.so.0`, and
`libayatana-appindicator3.so.1` are all installed under
`/usr/lib/x86_64-linux-gnu/` (or `/lib/x86_64-linux-gnu/`), so
those are symlinks to the real files too — only `libwebkit2gtk-4.1`
itself is missing from the image. (An earlier version of this
paragraph claimed the whole WebKitGTK stack was absent and those
four were empty stubs; that was wrong — the stubs were only ever
needed for `libwebkit2gtk-4.1`.)

`libwebkit2gtk-4.1-0` cannot be installed with apt: the image pins
mesa packages in a half-upgraded state (`libegl-mesa0` wants
`libgbm1`/`mesa-libgallium` 25.2.8-0ubuntu0.24.04.2 while .5 is
installed, so apt refuses). For a real app launch, extract the
packages without installing them and point the loader at the
extracted tree:

```sh
mkdir -p /tmp/webkit-root && cd /tmp
for pkg in libwebkit2gtk-4.1-0 libgstreamer-gl1.0-0 libegl1 \
  libegl-mesa0 mesa-libgallium=25.2.8-0ubuntu0.24.04.2 \
  libgbm1=25.2.8-0ubuntu0.24.04.2; do
  apt-get download "$pkg" && dpkg-deb -x ${pkg%%=*}_*.deb /tmp/webkit-root/
done
```

The mesa libraries must be a consistent set: mixing the extracted
`.2` `libgallium` with the installed `.5` `libgbm` breaks EGL
initialisation (`Could not create default EGL display`), so the
`.2` `libgbm1` is extracted too and the extracted tree takes
precedence at runtime (`LD_LIBRARY_PATH=/tmp/webkit-root/usr/lib/x86_64-linux-gnu`).
WebKit's helper processes live in the extracted tree as well, so
either symlink them into place:

```sh
mkdir -p /usr/lib/x86_64-linux-gnu/webkit2gtk-4.1
for f in /tmp/webkit-root/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/*; do
  ln -sf "$f" /usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/
done
ln -sf /tmp/webkit-root/usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0 \
  /usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0
ln -sf /tmp/webkit-root/usr/lib/x86_64-linux-gnu/libgstgl-1.0.so.0 \
  /usr/lib/x86_64-linux-gnu/libgstgl-1.0.so.0
ldconfig
```

and run the app under Xvfb with software rendering (no GPU here):

```sh
Xvfb :99 -screen 0 1280x800x24 &
DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_COMPOSITING_MODE=1 \
  TECHJOURNAL_DATA_DIR=/tmp/tj-dialog-test \
  ./src-tauri/target/debug/tech-journal
```

(`WEBKIT_EXEC_PATH` does not redirect the helper lookup in this
WebKitGTK build, so the symlinks above are the working route.)
In Milestone 2 the GUI was run
under Xvfb on this VM and 7 real screenshots were obtained in
`docs/screenshots-m2/`; the built frontend was also verified by serving
`dist/` with `vite preview` and fetching the HTML/JS with `curl`. macOS launch
remains untested — run the app on a Mac before release.

## GUI smoke tests

`scripts/activity-smoke.js` drives the production build with
Playwright (stubbed Tauri backend, no real app needed) and checks the
Activity view end to end — compact rows, grouping, selection,
Shift-click, bulk delete, exclusions from detail, and the Settings
page. It needs `playwright-core` (`npm install playwright-core
--no-save` in the repo root) and the cached Chromium at
`~/.cache/ms-playwright/chromium-1243/chrome-linux64/chrome`. Run
from the repo root: `node scripts/activity-smoke.js`. Screenshots go
to `docs/screenshots-activity-compact/`. The script lives in the repo
(not `/tmp`) so a VM `/tmp` wipe doesn't lose it.

## Date/time display tests

`scripts/dates-test.mts` checks the frontend date helpers
(`src/lib/dates.ts`) under several timezones: UTC-to-local
conversion, the spring-forward and fall-back DST transitions, dates
near local midnight, and timezone-less stored strings (treated as
UTC). Node reads `TZ` at process start, so each case runs in a
child process with `TZ` set. Run from the repo root:
`node scripts/dates-test.mts` (Node 24 runs `.ts` natively).

## Adding a migration

1. Add `src-tauri/migrations/000N_what_it_does.sql` (next number;
   current version is 11).
2. In `src-tauri/src/db.rs`, add the `include_str!` constant and the
   `(N, MIGRATION_000N)` entry in `run_migrations`, and bump
   `CURRENT_SCHEMA_VERSION` to N.
3. Add a test that opens a database, runs migrations, and asserts the
   new behaviour (and that a database migrated from an earlier version
   still works).

Never edit an applied migration after it has been applied anywhere —
migrations are append-only.
