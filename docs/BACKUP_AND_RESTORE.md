# Backup and Restore

TechJournal keeps everything on your machine. A backup is a single
portable file (`.tjbackup`) you can copy to a USB drive, another
computer, or wherever you keep important files — and restore from
later. There are no automatic or scheduled backups, no cloud copy,
and no backup history inside the app: you create a backup when you
want one, and you restore one when you need to.

## What's in a backup

- Your whole database: journal entries and tags, experiment sessions
  and their outcomes, change records and configuration history,
  devices, software and installations, knowledge items, entry
  relationships, captured commands and their links to entries and
  sessions, and all application settings (collection on/off, pause,
  exclusions, important patterns).
- Every attachment file.
- Any commands still waiting in the queue (not yet drained into
  the database) — the live queue file and any leftover drain
  files from an interrupted drain. After a restore, the app
  drains them normally, and stale drain files from the previous
  installation are removed so old commands cannot reappear.

## What's not in a backup

- The shell-integration scripts and hook state files under
  `config/shell/`. They are regenerable: reinstall an integration
  from Settings, and the state files are rewritten from your
  settings on startup and on every settings change.
- Files in `attachments/` that no database row references. Nothing
  in the app can address them, so they are not included; the backup
  report tells you how many such files were skipped.
- Your theme choice (kept in the browser's local storage) and any
  edits an integration install made to your shell startup files.
- Other backups (`backups/` is never backed up).

## Create a backup

Settings → **Backup and Restore** → **Create Backup**. Pick a
destination in the save dialog. The app refuses to overwrite an
existing file — pick a different name instead.

Before the backup is reported complete, the app verifies it
independently: it re-reads the file it just wrote, checks every
file's size and SHA-256 checksum against the manifest, and opens
the snapshotted database to run an integrity check and compare row
counts. If anything fails, no backup file is left behind and you
get the error instead of a backup that looks fine but isn't.

## Restore a backup

Settings → **Backup and Restore** → **Restore Backup…**. Pick a
`.tjbackup` file. The app first validates it without touching your
current data and shows you a preview — when it was created, which
schema version it holds, and how many entries, sessions, commands,
and attachments it contains.

**Restoring replaces your current data; it never merges.** Anything
created since the backup was made will be lost. You confirm the
replacement in a dialog before anything happens.

Before the swap, the app writes a safety backup of your current
data into the app's `backups/` folder (the report tells you its
path) and keeps it after a successful restore, so a restore can be
undone by restoring that file. If the install fails part-way, the
app puts the safety backup back automatically, verifies it the
same way as a successful install, and tells you what happened.
If even the rollback fails, the app tries to reopen the database
that's actually on disk and verify it; if that also fails, it
says so plainly and blocks further database operations until you
restart and restore the safety backup by hand — it will not
silently carry on with an empty database. The safety backup file
itself is still there for a manual restore either way.

If your current database is damaged, the safety backup itself
cannot be written — and the restore stops there rather than
destroying your only copy. The app then offers an explicit
"Restore anyway — keep a raw copy first" choice: it first copies
your current database file, its sidecar files, your attachments,
and your queue into a separate folder under `backups/` (a raw
copy, not a valid backup file — it can't be restored directly),
and only then replaces your data. That raw copy is kept
indefinitely; the report tells you where it is.

After a successful restore the app reloads all its lists — no
restart is needed — and the shell hooks pick up the restored
collection settings.

A backup from an older TechJournal is migrated with the normal
migration system when it restores. A backup from a *newer*
TechJournal (a schema version this build doesn't know) is refused:
the preview says so and the Restore button is disabled — update
the app first. A backup that is truncated, has a bad checksum,
fails its database integrity check, is missing a table or column
its schema version requires, or whose attachment files don't
match its database records is refused, and your current data is
left exactly as it was.

While a backup or restore is running, the rest of Settings is
disabled and the app shows a blocking "please wait" overlay, so
nothing else can change what the backup contains mid-flight.
While the file dialog is open, the overlay instead says the dialog
is open and nothing has changed yet — picking a file is not an
operation, and closing the dialog without picking is a quiet
cancel: no backup is created and no restore is attempted. If the
dialog itself fails to open, you get a clear error naming what
failed and can retry; the app never invents a backup path for you.
If you pick a different backup file after a failed inspection,
the old preview is cleared — you never see a Restore button for
one backup next to an error about another.

## Privacy

**Backups are not encrypted.** The database is plaintext SQLite,
so a backup file contains your journal and your captured command
text in readable form. Store it somewhere only you can reach —
the same care you'd give the database itself. Backups are never
uploaded or sent anywhere by the app.

## Format (for the curious)

`.tjbackup` is a small std-only format, versioned so future
versions can still read version 1:

```text
magic            8 bytes  "TJBACKUP"
format_version   u32 LE   (1)
manifest_len     u64 LE
manifest         JSON     format/app/schema version, creation time (UTC),
                          database + attachment + queue entries with
                          size and SHA-256, per-table row counts
entries...       one per manifest entry, in order:
  path_len       u32 LE
  path           UTF-8, e.g. "database/techjournal.db"
  data_len       u64 LE
  data           raw bytes
```

No compression, no third-party archive library. The database
snapshot inside is produced with SQLite's `VACUUM INTO`, which
reads a consistent snapshot of the live WAL database (including
uncheckpointed transactions) without copying the live file and
without closing the app; the connection is locked while the
snapshot and the attachment copies are taken, so the two agree.
Entry paths are validated on read — no absolute paths, no `..`,
only `database/techjournal.db`, `attachments/...`, and
`activity-queue/commands.jsonl` — so a crafted archive cannot
write outside the staging directory.

## Limitations

- A backup is a point-in-time copy: anything after it is not in
  it. There is no incremental backup.
- The restore swap is not crash-atomic across the database file
  and the attachment tree: a crash in the middle of the swap
  (between the attachment rename and the database install) can
  leave an inconsistent tree. The pre-restore safety backup in
  `backups/` is the recovery path for that window. Finished files
  are flushed to disk before each rename, which narrows the
  window — on Windows, directory flushes are not guaranteed by
  this code, only file flushes.
- Restore has not been verified live on macOS or Windows (the
  file-replacement steps are written for those platforms — the
  live connection is closed before any file is replaced, which is
  what Windows requires — but only the Linux test suite exercises
  them). Verify on a Mac before relying on restore there.
- A backup made on one machine restores on another, but the
  restored device rows still describe the original machines; the
  shell hooks and "Register this Mac" flow are per-machine and
  are not part of the backup.
