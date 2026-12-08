//! Backup and Restore — the portable, self-contained backup archive.
//!
//! Format (version 1, extension `.tjbackup`):
//!
//! ```text
//!   magic            8 bytes  "TJBACKUP"
//!   format_version   u32 LE   (1)
//!   manifest_len     u64 LE   (bytes of the JSON manifest that follows)
//!   manifest         JSON     (see [`BackupManifest`])
//!   entries...       one per manifest entry, in manifest order:
//!     path_len       u32 LE
//!     path           UTF-8 bytes, e.g. "database/techjournal.db"
//!     data_len       u64 LE
//!     data           raw bytes
//! ```
//!
//! No compression and no third-party archive library: the format is
//! deliberately std-only (plus the `sha2` crate the app already
//! depends on for attachment hashes), so a backup can be inspected
//! with nothing more than a hex reader and a JSON parser, and a
//! future reader can still parse version 1 by its version field.
//! The manifest carries a SHA-256 and size for every entry, so
//! validation can prove the archive is complete before anything is
//! restored from it.
//!
//! What an entry path may be (enforced on write and on read — see
//! [`validate_archive_path`]):
//! * `database/techjournal.db` — the database snapshot (exactly one).
//! * `attachments/<relative path>` — one per attachment row in the
//!   database snapshot. The relative path is the `relative_path`
//!   stored in the `attachments` table, so the restored database
//!   and the restored files agree by construction.
//! * `activity-queue/commands.jsonl` — the undrained command queue,
//!   when it exists. Commands already drained live in the database;
//!   commands still waiting in the queue would otherwise be lost
//!   by a restore, so the queue file travels with the backup and is
//!   re-drained by the app after restore (ingestion is idempotent).
//!
//! Deliberately NOT in the archive:
//! * `config/shell/` — installed hook scripts and collection-state
//!   files. They are regenerable: the scripts are bundled with the
//!   app (reinstallable from Settings) and the state files are
//!   rewritten from `app_settings` on startup and on every settings
//!   change.
//! * `backups/` — backups of backups are not backed up.
//! * The theme (browser `localStorage`) and any shell rc-file
//!   edits made by an integration install — neither lives in the
//!   app data directory, so neither can be restored from here.
//! * Orphaned files under `attachments/` that no database row
//!   references. They are counted in the backup report
//!   (`orphaned_attachment_files`) but not included: nothing in
//!   the app can address them, and restoring them would silently
//!   resurrect files the database has forgotten.
//!
//! The archive is NOT encrypted: the database it contains is
//! plaintext SQLite (see docs/ARCHITECTURE.md, "Encryption"), so a
//! backup file must be stored as carefully as the database itself.

use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The only backup format version this build writes or reads.
/// A future reader must keep accepting version 1; a future writer
/// bumps this and the reader below rejects anything newer.
pub const BACKUP_FORMAT_VERSION: u32 = 1;
/// File extension for backup archives (no dot).
pub const BACKUP_FILE_EXTENSION: &str = "tjbackup";
/// Entry path of the database snapshot inside the archive.
pub const DATABASE_ENTRY_PATH: &str = "database/techjournal.db";
/// Entry path of the undrained command queue inside the archive.
pub const QUEUE_ENTRY_PATH: &str = "activity-queue/commands.jsonl";
/// Entry-path prefix for attachment files inside the archive.
pub const ATTACHMENTS_ENTRY_PREFIX: &str = "attachments/";

const MAGIC: &[u8; 8] = b"TJBACKUP";
/// Hard cap on a single entry's declared size, so a corrupt header
/// cannot make the reader try to allocate unbounded memory. Backups
/// are a local journal plus attachments; 1 GiB per entry is far
/// above anything plausible and still fails loudly, not silently.
const MAX_ENTRY_BYTES: u64 = 1 << 30;
/// Hard cap on the manifest size, for the same reason.
const MAX_MANIFEST_BYTES: u64 = 16 << 20;

/// One file inside the archive, with the integrity data the
/// manifest promises about it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupFileEntry {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

/// The manifest: the first thing a reader checks, and the whole
/// inventory a restore is validated against. `record_counts` maps
/// domain-table name to row count in the snapshotted database, so
/// a restore can prove it installed the same data it validated.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupManifest {
    pub format_version: u32,
    pub app_version: String,
    pub schema_version: i64,
    pub created_at: String,
    pub database: BackupFileEntry,
    pub attachments: Vec<BackupFileEntry>,
    pub queue: Option<BackupFileEntry>,
    pub record_counts: BTreeMap<String, i64>,
}

/// What `inspect_backup` returns for the UI preview: the manifest
/// plus the archive's own size, plus a compatibility verdict the
/// preview can show *before* the user is asked to confirm a
/// destructive restore (M9):
/// * `schema_compatible` is false when the staged database reports
///   a schema newer than this build (or no schema at all) — the
///   preview must warn and refuse the restore instead of showing a
///   normal-looking summary.
/// * `staged_database_ok` is false when the staged database fails
///   `integrity_check` / `foreign_key_check` or cannot be opened.
///   The preview is advisory — restore still re-validates fully —
///   but a failed staged check is shown, not hidden.
/// * `compatibility_note` carries the human-readable reason when
///   either of the above is false.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupInfo {
    pub format_version: u32,
    pub app_version: String,
    pub schema_version: i64,
    pub created_at: String,
    pub database_size_bytes: u64,
    pub attachment_count: usize,
    pub attachment_bytes: u64,
    pub queue_included: bool,
    pub queue_size_bytes: u64,
    pub total_size_bytes: u64,
    pub record_counts: BTreeMap<String, i64>,
    pub file_size_bytes: u64,
    pub schema_compatible: bool,
    pub compatibility_note: Option<String>,
    pub staged_database_ok: bool,
}

/// SHA-256 of a file's bytes, hex-encoded, streamed in 8 KiB
/// chunks so large attachments never have to fit in memory.
/// (Same streaming shape as `db::sha256_of_file`; kept here so
/// this module does not reach into `db`'s private helpers.)
pub fn sha256_of_file(path: &Path) -> std::io::Result<String> {
    let file = std::fs::File::open(path)?;
    sha256_of_reader(file)
}

pub fn sha256_of_reader(mut reader: impl Read) -> std::io::Result<String> {
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let hash = hasher.finalize();
    Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = sha2::Sha256::new();
    hasher.update(bytes);
    let hash = hasher.finalize();
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// Validate one archive entry path. Rejects absolute paths, any
/// `..` component, backslashes, empty components, and anything
/// outside the three expected locations — so a crafted archive can
/// never make extraction write outside the staging directory, and
/// a database row with a hostile `relative_path` can never make
/// backup include (or restore install) a file outside
/// `attachments/`.
pub fn validate_archive_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("backup entry path is empty".to_string());
    }
    if path.starts_with('/') || path.contains('\\') || path.contains('\0') {
        return Err(format!(
            "backup entry path is not a safe relative path: {path}"
        ));
    }
    if path == DATABASE_ENTRY_PATH || path == QUEUE_ENTRY_PATH {
        return Ok(());
    }
    let Some(rel) = path.strip_prefix(ATTACHMENTS_ENTRY_PREFIX) else {
        return Err(format!("unexpected backup entry path: {path}"));
    };
    if rel.is_empty() {
        return Err("backup entry path is the attachments directory itself".to_string());
    }
    for component in rel.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(format!("unsafe component in backup entry path: {path}"));
        }
    }
    Ok(())
}

/// The entry paths a manifest is allowed to promise: exactly one
/// database entry, then attachment entries, then optionally the
/// queue — no duplicates, no extras, in that order (the writer
/// always emits them in that order; the reader requires it, so a
/// reordered or duplicated manifest is rejected rather than
/// silently tolerated).
fn validate_manifest_shape(manifest: &BackupManifest) -> Result<(), String> {
    if manifest.format_version != BACKUP_FORMAT_VERSION {
        return Err(format!(
            "unsupported backup format version {} (this app reads version {BACKUP_FORMAT_VERSION})",
            manifest.format_version
        ));
    }
    validate_archive_path(&manifest.database.path)?;
    if manifest.database.path != DATABASE_ENTRY_PATH {
        return Err(format!(
            "backup manifest database path must be {DATABASE_ENTRY_PATH}, got {}",
            manifest.database.path
        ));
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    seen.insert(manifest.database.path.as_str());
    for attachment in &manifest.attachments {
        validate_archive_path(&attachment.path)?;
        if !seen.insert(attachment.path.as_str()) {
            return Err(format!("duplicate backup entry path: {}", attachment.path));
        }
    }
    if let Some(queue) = &manifest.queue {
        validate_archive_path(&queue.path)?;
        if queue.path != QUEUE_ENTRY_PATH {
            return Err(format!(
                "backup manifest queue path must be {QUEUE_ENTRY_PATH}, got {}",
                queue.path
            ));
        }
        if !seen.insert(queue.path.as_str()) {
            return Err(format!("duplicate backup entry path: {}", queue.path));
        }
    }
    Ok(())
}

/// Write an archive: header + manifest + one framed entry per
/// file in `files` (in order). `manifest` must already describe
/// exactly those files (same paths, sizes, and SHA-256 hashes);
/// the writer re-checks each file's size as it streams it, so a
/// file that changed under the writer fails the write instead of
/// producing an archive whose manifest lies about it. The caller
/// writes to a temporary path and renames into place only after
/// this returns Ok — a failed write never leaves a file that
/// looks like a backup.
pub fn write_archive(
    dest: &Path,
    manifest: &BackupManifest,
    files: &[(String, PathBuf)],
) -> Result<(), String> {
    validate_manifest_shape(manifest)
        .map_err(|e| format!("refusing to write invalid backup: {e}"))?;
    let expected: Vec<&str> = std::iter::once(manifest.database.path.as_str())
        .chain(manifest.attachments.iter().map(|a| a.path.as_str()))
        .chain(manifest.queue.iter().map(|q| q.path.as_str()))
        .collect();
    let actual: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    if expected != actual {
        return Err(format!(
            "backup manifest and file list disagree: manifest lists {expected:?}, files are {actual:?}"
        ));
    }
    let manifest_bytes = serde_json::to_vec(manifest)
        .map_err(|e| format!("could not serialise backup manifest: {e}"))?;
    // Owner-only from the moment it exists (L2): the archive holds
    // plaintext database contents, so it must never sit at the
    // process default (0644) in a user-chosen directory, even
    // briefly, before the rename into place.
    let mut out = std::io::BufWriter::new(
        crate::durability::create_private_file(dest)
            .map_err(|e| format!("could not create backup file: {e}"))?,
    );
    let write_all = |out: &mut std::io::BufWriter<std::fs::File>, bytes: &[u8]| {
        out.write_all(bytes)
            .map_err(|e| format!("could not write backup file: {e}"))
    };
    write_all(&mut out, MAGIC)?;
    write_all(&mut out, &BACKUP_FORMAT_VERSION.to_le_bytes())?;
    write_all(&mut out, &(manifest_bytes.len() as u64).to_le_bytes())?;
    write_all(&mut out, &manifest_bytes)?;
    for (entry_path, file_path) in files {
        let mut file = std::fs::File::open(file_path)
            .map_err(|e| format!("could not open {entry_path} for backup: {e}"))?;
        let size = file
            .metadata()
            .map_err(|e| format!("could not stat {entry_path}: {e}"))?
            .len();
        let expected_size = expected_size(manifest, entry_path);
        if Some(size) != expected_size {
            return Err(format!(
                "{entry_path} changed size during backup (was {expected_size:?}, now {size}); backup aborted"
            ));
        }
        write_all(&mut out, &(entry_path.len() as u32).to_le_bytes())?;
        write_all(&mut out, entry_path.as_bytes())?;
        write_all(&mut out, &size.to_le_bytes())?;
        let mut buf = [0u8; 8192];
        let mut written: u64 = 0;
        loop {
            let n = file
                .read(&mut buf)
                .map_err(|e| format!("could not read {entry_path}: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("could not write backup file: {e}"))?;
            written += n as u64;
        }
        if written != size {
            return Err(format!(
                "{entry_path} changed during backup (wrote {written} of {size} bytes); backup aborted"
            ));
        }
    }
    out.flush()
        .map_err(|e| format!("could not finish writing backup file: {e}"))?;
    // Durability (M1): flush the completed contents to stable
    // storage before the caller renames the file into place. A
    // rename is atomic, not durable — without this, a power loss
    // could leave a just-renamed backup missing or truncated.
    // A failed flush fails the write: the backup must not be
    // reported as safely stored when its durability is unproven.
    crate::durability::sync_file(out.get_ref())
        .map_err(|e| format!("could not flush backup file to disk: {e}"))?;
    Ok(())
}

fn expected_size(manifest: &BackupManifest, path: &str) -> Option<u64> {
    if manifest.database.path == path {
        return Some(manifest.database.size_bytes);
    }
    if let Some(a) = manifest.attachments.iter().find(|a| a.path == path) {
        return Some(a.size_bytes);
    }
    if let Some(q) = &manifest.queue {
        if q.path == path {
            return Some(q.size_bytes);
        }
    }
    None
}

/// Read and fully validate an archive, extracting it into
/// `staging_dir` (created if needed). Nothing is trusted: the
/// magic, format version, manifest JSON, entry order, paths,
/// sizes, and SHA-256 of every entry are all checked, and the
/// archive must end exactly after the last entry — trailing bytes
/// are a rejection, not ignored. Returns the manifest on success.
/// On any failure the staging directory may hold a partial
/// extraction; callers must treat it as untrusted and discard it.
pub fn validate_archive_to_dir(
    archive_path: &Path,
    staging_dir: &Path,
) -> Result<BackupManifest, String> {
    let mut reader = std::io::BufReader::new(
        std::fs::File::open(archive_path)
            .map_err(|e| format!("could not open backup file {}: {e}", archive_path.display()))?,
    );
    let mut magic = [0u8; 8];
    reader
        .read_exact(&mut magic)
        .map_err(|_| "backup file is too short to be a TechJournal backup".to_string())?;
    if &magic != MAGIC {
        return Err("not a TechJournal backup file (bad magic)".to_string());
    }
    let mut version_bytes = [0u8; 4];
    let mut len_bytes = [0u8; 8];
    reader
        .read_exact(&mut version_bytes)
        .map_err(|_| "backup file is truncated (missing format version)".to_string())?;
    let format_version = u32::from_le_bytes(version_bytes);
    if format_version != BACKUP_FORMAT_VERSION {
        return Err(format!(
            "unsupported backup format version {format_version} (this app reads version {BACKUP_FORMAT_VERSION}); the backup was made by a newer TechJournal"
        ));
    }
    reader
        .read_exact(&mut len_bytes)
        .map_err(|_| "backup file is truncated (missing manifest length)".to_string())?;
    let manifest_len = u64::from_le_bytes(len_bytes);
    if manifest_len == 0 || manifest_len > MAX_MANIFEST_BYTES {
        return Err(format!(
            "backup manifest length is implausible: {manifest_len}"
        ));
    }
    let mut manifest_bytes = vec![0u8; manifest_len as usize];
    reader
        .read_exact(&mut manifest_bytes)
        .map_err(|_| "backup file is truncated (incomplete manifest)".to_string())?;
    let manifest: BackupManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("backup manifest is not valid JSON: {e}"))?;
    if manifest.format_version != BACKUP_FORMAT_VERSION {
        return Err(format!(
            "backup manifest claims format version {} but the header says {BACKUP_FORMAT_VERSION}",
            manifest.format_version
        ));
    }
    validate_manifest_shape(&manifest)?;
    std::fs::create_dir_all(staging_dir)
        .map_err(|e| format!("could not create staging directory: {e}"))?;
    let expected: Vec<&BackupFileEntry> = std::iter::once(&manifest.database)
        .chain(manifest.attachments.iter())
        .chain(manifest.queue.iter())
        .collect();
    for expected_entry in &expected {
        let mut path_len_bytes = [0u8; 4];
        reader.read_exact(&mut path_len_bytes).map_err(|_| {
            format!(
                "backup file is truncated (missing entry header for {})",
                expected_entry.path
            )
        })?;
        let path_len = u32::from_le_bytes(path_len_bytes) as usize;
        if path_len == 0 || path_len > 4096 {
            return Err(format!("implausible entry path length: {path_len}"));
        }
        let mut path_bytes = vec![0u8; path_len];
        reader
            .read_exact(&mut path_bytes)
            .map_err(|_| "backup file is truncated (incomplete entry path)".to_string())?;
        let entry_path = String::from_utf8(path_bytes)
            .map_err(|_| "backup entry path is not valid UTF-8".to_string())?;
        if entry_path != expected_entry.path {
            return Err(format!(
                "backup entries are out of order or unexpected: manifest expects {}, archive has {entry_path}",
                expected_entry.path
            ));
        }
        validate_archive_path(&entry_path)?;
        let mut data_len_bytes = [0u8; 8];
        reader.read_exact(&mut data_len_bytes).map_err(|_| {
            format!("backup file is truncated (missing data length for {entry_path})")
        })?;
        let data_len = u64::from_le_bytes(data_len_bytes);
        if data_len != expected_entry.size_bytes {
            return Err(format!(
                "backup entry {entry_path} declares {data_len} bytes but the manifest says {}",
                expected_entry.size_bytes
            ));
        }
        if data_len > MAX_ENTRY_BYTES {
            return Err(format!(
                "backup entry {entry_path} is implausibly large: {data_len}"
            ));
        }
        let dest = staging_dir.join(&entry_path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("could not create staging directory: {e}"))?;
        }
        let mut out = std::fs::File::create(&dest)
            .map_err(|e| format!("could not stage {entry_path}: {e}"))?;
        let mut hasher = sha2::Sha256::new();
        let mut remaining = data_len;
        let mut buf = [0u8; 8192];
        while remaining > 0 {
            let want = remaining.min(buf.len() as u64) as usize;
            let n = reader
                .read(&mut buf[..want])
                .map_err(|e| format!("could not read backup entry {entry_path}: {e}"))?;
            if n == 0 {
                return Err(format!("backup file is truncated inside {entry_path}"));
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])
                .map_err(|e| format!("could not stage {entry_path}: {e}"))?;
            remaining -= n as u64;
        }
        drop(out);
        let actual_hash = hasher.finalize();
        let actual_hex: String = actual_hash.iter().map(|b| format!("{b:02x}")).collect();
        if actual_hex != expected_entry.sha256 {
            return Err(format!(
                "backup entry {entry_path} fails its checksum (expected {}, got {actual_hex}); the backup is corrupted",
                expected_entry.sha256
            ));
        }
    }
    // Nothing may follow the last entry.
    let mut trailing = [0u8; 1];
    match reader.read(&mut trailing) {
        Ok(0) => {}
        Ok(_) => {
            return Err("backup file has trailing bytes after the last entry".to_string());
        }
        Err(e) => {
            return Err(format!("could not finish reading backup file: {e}"));
        }
    }
    Ok(manifest)
}

/// Validate an archive without keeping the extraction: extracts
/// into a temporary directory that is discarded on return, and
/// returns the manifest plus the archive's own size, plus a
/// compatibility verdict (M9). This is the read-only preview path —
/// it never touches live user data.
///
/// The staged database is also opened for an integrity +
/// foreign-key check and its schema version is compared with
/// `current_schema_version`, so the preview can warn about a
/// newer-schema backup (or a database that fails its checks)
/// *before* the user is asked to confirm a destructive restore.
/// A staged database that cannot be checked at all does not fail
/// the preview — it is reported via `staged_database_ok: false`
/// and `schema_compatible: false`, and restore re-validates fully
/// before installing anything.
pub fn inspect_archive(
    archive_path: &Path,
    current_schema_version: i64,
) -> Result<BackupInfo, String> {
    let file_size = std::fs::metadata(archive_path)
        .map_err(|e| format!("could not stat backup file {}: {e}", archive_path.display()))?
        .len();
    let staging =
        tempfile::tempdir().map_err(|e| format!("could not create staging directory: {e}"))?;
    let manifest = validate_archive_to_dir(archive_path, staging.path())?;
    let (staged_database_ok, staged_schema) =
        match check_database_file(&staging.path().join(DATABASE_ENTRY_PATH)) {
            Ok((schema, _)) => (true, Some(schema)),
            Err(_) => (false, None),
        };
    let (schema_compatible, compatibility_note) = match staged_schema {
        Some(schema) if schema > current_schema_version => (
            false,
            Some(format!(
                "This backup was made by a newer TechJournal (schema version {schema}); this app supports up to schema version {current_schema_version}. Update the app to restore it."
            )),
        ),
        Some(schema) if schema < 1 => (
            false,
            Some(
                "This backup's database reports no schema version; it is not a TechJournal backup."
                    .to_string(),
            ),
        ),
        Some(_) if !staged_database_ok => (
            false,
            Some(
                "This backup's database failed its integrity check; restoring it will be refused."
                    .to_string(),
            ),
        ),
        Some(_) => (true, None),
        None => (
            false,
            Some(
                "This backup's database could not be checked; restoring it will be refused unless it passes validation."
                    .to_string(),
            ),
        ),
    };
    Ok(BackupInfo {
        format_version: manifest.format_version,
        app_version: manifest.app_version.clone(),
        schema_version: manifest.schema_version,
        created_at: manifest.created_at.clone(),
        database_size_bytes: manifest.database.size_bytes,
        attachment_count: manifest.attachments.len(),
        attachment_bytes: manifest.attachments.iter().map(|a| a.size_bytes).sum(),
        queue_included: manifest.queue.is_some(),
        queue_size_bytes: manifest.queue.as_ref().map(|q| q.size_bytes).unwrap_or(0),
        total_size_bytes: manifest.database.size_bytes
            + manifest
                .attachments
                .iter()
                .map(|a| a.size_bytes)
                .sum::<u64>()
            + manifest.queue.as_ref().map(|q| q.size_bytes).unwrap_or(0),
        record_counts: manifest.record_counts.clone(),
        file_size_bytes: file_size,
        schema_compatible,
        compatibility_note,
        staged_database_ok,
    })
}

/// Domain tables whose row counts go in the manifest. FTS5 shadow
/// tables and `sqlite_sequence` are excluded: they are derived
/// from the domain tables (the FTS index is rebuilt by its
/// triggers on restore) or are SQLite internals.
pub const COUNTED_TABLES: &[&str] = &[
    "devices",
    "journal_entries",
    "experiment_sessions",
    "change_records",
    "configurations",
    "software",
    "software_installations",
    "knowledge_items",
    "attachments",
    "journal_entry_attachments",
    "change_record_attachments",
    "knowledge_item_attachments",
    "tags",
    "journal_entry_tags",
    "knowledge_item_tags",
    "entry_relationships",
    "app_settings",
    "command_activity",
    "journal_entry_commands",
    "experiment_session_commands",
    "session_active_periods",
    "command_groups",
    "command_group_commands",
    "schema_migrations",
];

/// Row counts for every counted table that exists on `conn`.
/// Tables from a newer schema (or an older one, on a staged
/// pre-migration database) are simply absent from the map.
pub fn table_counts(conn: &rusqlite::Connection) -> BTreeMap<String, i64> {
    let mut counts = BTreeMap::new();
    for table in COUNTED_TABLES {
        if let Ok(n) = conn.query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |r| {
            r.get::<_, i64>(0)
        }) {
            counts.insert(table.to_string(), n);
        }
    }
    counts
}

/// Open a database file read-write, run `PRAGMA integrity_check`
/// and `PRAGMA foreign_key_check`, and return its schema version
/// plus row counts. Used to validate a staged backup database
/// before it is installed. The connection is closed on return.
pub fn check_database_file(path: &Path) -> Result<(i64, BTreeMap<String, i64>), String> {
    let conn = rusqlite::Connection::open(path)
        .map_err(|e| format!("could not open staged database {}: {e}", path.display()))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| format!("could not enable foreign keys on staged database: {e}"))?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(|e| format!("could not run integrity_check on staged database: {e}"))?;
    if integrity != "ok" {
        return Err(format!(
            "staged database fails integrity_check: {integrity}"
        ));
    }
    let mut fk_stmt = conn
        .prepare("PRAGMA foreign_key_check")
        .map_err(|e| format!("could not run foreign_key_check on staged database: {e}"))?;
    let violations = fk_stmt
        .query_map([], |_| Ok(()))
        .map_err(|e| format!("could not run foreign_key_check on staged database: {e}"))?
        .count();
    if violations > 0 {
        return Err(format!(
            "staged database has {violations} foreign-key violation(s)"
        ));
    }
    let schema_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |r| r.get(0),
        )
        .map_err(|e| {
            format!("staged database has no schema_migrations table ({e}); it is not a TechJournal database")
        })?;
    Ok((schema_version, table_counts(&conn)))
}

/// Expected tables and required columns for the current schema
/// version, derived from migrations 0001–0011. Migration 0011 only
/// changes the session status CHECK (`in_progress`/`ended`) and maps
/// old terminal statuses — the tables and columns are the same as
/// v10, so this list is unchanged from it. FTS5 shadow tables
/// are excluded (derived from the domain tables by triggers).
/// `schema_migrations` itself is listed: a database that claims a
/// schema version must have the table that records it.
///
/// This is a *subset* check: a staged database may carry extra
/// columns (a future build's additions, say), but it must have at
/// least these. The check runs on the staged database *after* any
/// migration (M4): an older backup legitimately lacks the newest
/// tables until the migration runner has created them, so checking
/// before migration would reject every older backup.
pub const EXPECTED_SCHEMA_V11: &[(&str, &[&str])] = &[
    (
        "devices",
        &[
            "id",
            "nickname",
            "platform",
            "os_version",
            "hardware_info",
            "device_identifier",
            "raw_identifier",
            "first_observed_at",
            "last_observed_at",
            "status",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "journal_entries",
        &[
            "id",
            "device_id",
            "title",
            "entry_type",
            "description",
            "reason",
            "procedure",
            "outcome",
            "commands",
            "file_paths",
            "recovery_instructions",
            "session_id",
            "source",
            "status",
            "occurred_at",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "experiment_sessions",
        &[
            "id",
            "device_id",
            "title",
            "objective",
            "description",
            "status",
            "started_at",
            "completed_at",
            "outcome",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "change_records",
        &[
            "id",
            "device_id",
            "session_id",
            "journal_entry_id",
            "target",
            "action",
            "outcome",
            "disposition",
            "command",
            "before_state",
            "after_state",
            "undo_instructions",
            "occurred_at",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "configurations",
        &[
            "id",
            "device_id",
            "source_change_id",
            "name",
            "category",
            "value",
            "status",
            "verification_status",
            "verified_at",
            "effective_from",
            "effective_until",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "software",
        &[
            "id",
            "name",
            "description",
            "purpose",
            "official_website",
            "why_useful",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "software_installations",
        &[
            "id",
            "software_id",
            "device_id",
            "version",
            "status",
            "installed_at",
            "removed_at",
            "last_verified_at",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "knowledge_items",
        &[
            "id",
            "kind",
            "title",
            "content",
            "platform",
            "source_url",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "attachments",
        &[
            "id",
            "original_filename",
            "relative_path",
            "mime_type",
            "size_bytes",
            "sha256",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "journal_entry_attachments",
        &["journal_entry_id", "attachment_id"],
    ),
    (
        "change_record_attachments",
        &["change_record_id", "attachment_id"],
    ),
    (
        "knowledge_item_attachments",
        &["knowledge_item_id", "attachment_id"],
    ),
    ("tags", &["id", "name", "created_at", "updated_at"]),
    ("journal_entry_tags", &["journal_entry_id", "tag_id"]),
    ("knowledge_item_tags", &["knowledge_item_id", "tag_id"]),
    (
        "entry_relationships",
        &[
            "id",
            "from_entry_id",
            "to_entry_id",
            "relationship_type",
            "created_at",
            "updated_at",
        ],
    ),
    ("app_settings", &["key", "value", "updated_at"]),
    (
        "command_activity",
        &[
            "id",
            "device_id",
            "device_identifier",
            "command_text",
            "occurred_at",
            "duration_ms",
            "working_directory",
            "shell",
            "shell_version",
            "exit_code",
            "status",
            "terminal_session_id",
            "source",
            "important",
            "seq",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "journal_entry_commands",
        &["journal_entry_id", "command_id", "created_at"],
    ),
    (
        "experiment_session_commands",
        &["session_id", "command_id", "created_at"],
    ),
    (
        "session_active_periods",
        &["id", "session_id", "started_at", "ended_at"],
    ),
    (
        "command_groups",
        &[
            "id",
            "session_id",
            "title",
            "description",
            "created_at",
            "updated_at",
        ],
    ),
    (
        "command_group_commands",
        &["group_id", "command_id", "created_at"],
    ),
    ("schema_migrations", &["version", "applied_at"]),
];

/// Verify a database file contains the expected tables and
/// required columns for the current schema version (M4). The
/// `schema_migrations` version alone is not trusted: a database
/// claiming the current version but missing tables or columns is
/// rejected here, before anything is installed from it. Call this
/// after any migration of the staged copy, never before it.
pub fn validate_schema_shape(path: &Path) -> Result<(), String> {
    let conn = rusqlite::Connection::open(path)
        .map_err(|e| format!("could not open staged database {}: {e}", path.display()))?;
    validate_schema_shape_conn(&conn)
}

/// The connection form of [`validate_schema_shape`], for callers
/// that already hold an open connection.
pub fn validate_schema_shape_conn(conn: &rusqlite::Connection) -> Result<(), String> {
    let mut missing_tables: Vec<&str> = Vec::new();
    let mut missing_columns: Vec<String> = Vec::new();
    for (table, columns) in EXPECTED_SCHEMA_V11 {
        let mut stmt = conn
            .prepare("SELECT name FROM pragma_table_info(?1)")
            .map_err(|e| format!("could not inspect staged database schema: {e}"))?;
        let present: std::collections::HashSet<String> = stmt
            .query_map([*table], |r| r.get::<_, String>(0))
            .map_err(|e| format!("could not inspect staged table {table}: {e}"))?
            .collect::<std::result::Result<_, _>>()
            .map_err(|e| format!("could not inspect staged table {table}: {e}"))?;
        if present.is_empty() {
            missing_tables.push(table);
            continue;
        }
        for column in *columns {
            if !present.contains(*column) {
                missing_columns.push(format!("{table}.{column}"));
            }
        }
    }
    if !missing_tables.is_empty() || !missing_columns.is_empty() {
        let mut parts: Vec<String> = Vec::new();
        if !missing_tables.is_empty() {
            parts.push(format!("missing tables: {}", missing_tables.join(", ")));
        }
        if !missing_columns.is_empty() {
            parts.push(format!("missing columns: {}", missing_columns.join(", ")));
        }
        return Err(format!(
            "staged database fails schema-shape validation (it claims the current schema version but is incomplete): {}",
            parts.join("; ")
        ));
    }
    Ok(())
}

/// Cross-check the archive's attachment entries against the
/// staged database's `attachments` rows (M5). Every row's
/// `relative_path` must have a corresponding archive entry, and
/// every archive entry must correspond to a row — an archive that
/// omits a file its database references (or smuggles in an
/// unreferenced file) is rejected, even when its manifest counts
/// and checksums are self-consistent. Paths are compared as sets
/// after the same normalisation `validate_archive_path` enforces,
/// so a hostile stored path is rejected rather than compared
/// loosely. Duplicate rows pointing at one file are tolerated
/// (the set comparison deduplicates both sides); case-insensitive
/// collisions are *not* handled here — see L11, deferred.
pub fn validate_attachment_cross_check(
    staged_dir: &Path,
    manifest: &BackupManifest,
) -> Result<(), String> {
    let db_path = staged_dir.join(DATABASE_ENTRY_PATH);
    let conn = rusqlite::Connection::open(&db_path)
        .map_err(|e| format!("could not open staged database {}: {e}", db_path.display()))?;
    let mut stmt = conn
        .prepare("SELECT relative_path FROM attachments")
        .map_err(|e| format!("could not read staged attachment rows: {e}"))?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| format!("could not read staged attachment rows: {e}"))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| format!("could not read staged attachment rows: {e}"))?;
    let mut db_paths: BTreeSet<String> = BTreeSet::new();
    for rel in rows {
        let entry_path = format!("{ATTACHMENTS_ENTRY_PREFIX}{rel}");
        validate_archive_path(&entry_path).map_err(|e| {
            format!("staged database references an unsafe attachment path {rel}: {e}")
        })?;
        db_paths.insert(entry_path);
    }
    let manifest_paths: BTreeSet<String> = manifest
        .attachments
        .iter()
        .map(|a| a.path.clone())
        .collect();
    let missing: Vec<&String> = db_paths.difference(&manifest_paths).collect();
    let extra: Vec<&String> = manifest_paths.difference(&db_paths).collect();
    if !missing.is_empty() || !extra.is_empty() {
        let mut parts: Vec<String> = Vec::new();
        if !missing.is_empty() {
            parts.push(format!(
                "database references attachments missing from the backup: {}",
                missing
                    .iter()
                    .map(|p| p.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !extra.is_empty() {
            parts.push(format!(
                "backup contains attachments no database row references: {}",
                extra
                    .iter()
                    .map(|p| p.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        return Err(parts.join("; "));
    }
    Ok(())
}

/// Compare expected (manifest) row counts against actual counts
/// (L9). A counted table that is *missing* from the actual counts
/// is a failure, not a skip — a dropped table must never pass
/// silently. `skip_tables` are exempt from the comparison
/// entirely (today only `schema_migrations`, which legitimately
/// grows by one row per applied migration); `missing_allowed` are
/// tables that may legitimately be absent from the actual counts
/// (the migration-0010 tables on a staged database that has not
/// been migrated yet — the migration itself creates them).
pub fn compare_record_counts(
    expected: &BTreeMap<String, i64>,
    actual: &BTreeMap<String, i64>,
    skip_tables: &[&str],
    missing_allowed: &[&str],
) -> Result<(), String> {
    for (table, count) in expected {
        if skip_tables.contains(&table.as_str()) {
            continue;
        }
        match actual.get(table) {
            None => {
                if missing_allowed.contains(&table.as_str()) {
                    continue;
                }
                return Err(format!(
                    "row count mismatch: counted table {table} is missing from the database (backup says {count} rows)"
                ));
            }
            Some(actual_count) => {
                if actual_count != count {
                    return Err(format!(
                        "row count mismatch: {table} has {actual_count} rows, backup says {count}"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Checkpoint a staged database's WAL into the main file and
/// switch it back to rollback-journal mode, so the single `.db`
/// file is self-contained and can be installed without its
/// `-wal`/`-shm` sidecars. Any leftover sidecars are removed.
pub fn checkpoint_database_file(path: &Path) -> Result<(), String> {
    {
        let conn = rusqlite::Connection::open(path)
            .map_err(|e| format!("could not open staged database {}: {e}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("could not set WAL mode on staged database: {e}"))?;
        let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            r.get::<_, i64>(0)
        });
        conn.pragma_update(None, "journal_mode", "DELETE")
            .map_err(|e| format!("could not switch staged database out of WAL mode: {e}"))?;
    }
    for suffix in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{suffix}", path.display()));
        let _ = std::fs::remove_file(sidecar);
    }
    Ok(())
}

/// Copy a directory tree recursively (files only; symlinks are
/// refused rather than followed — an attachment tree must never
/// smuggle a link out of the data directory).
pub fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("could not create {}: {e}", dst.display()))?;
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rel = dir.strip_prefix(src).unwrap_or(Path::new(""));
        let target_dir = dst.join(rel);
        std::fs::create_dir_all(&target_dir)
            .map_err(|e| format!("could not create {}: {e}", target_dir.display()))?;
        for entry in
            std::fs::read_dir(&dir).map_err(|e| format!("could not list {}: {e}", dir.display()))?
        {
            let entry = entry.map_err(|e| format!("could not list {}: {e}", dir.display()))?;
            let file_type = entry
                .file_type()
                .map_err(|e| format!("could not stat {}: {e}", entry.path().display()))?;
            if file_type.is_symlink() {
                return Err(format!(
                    "refusing to copy symlink {}: backup trees must not contain symlinks",
                    entry.path().display()
                ));
            }
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                let target = target_dir.join(entry.file_name());
                std::fs::copy(entry.path(), &target).map_err(|e| {
                    format!(
                        "could not copy {} to {}: {e}",
                        entry.path().display(),
                        target.display()
                    )
                })?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_path_validation() {
        assert!(validate_archive_path(DATABASE_ENTRY_PATH).is_ok());
        assert!(validate_archive_path(QUEUE_ENTRY_PATH).is_ok());
        assert!(validate_archive_path("attachments/abc123_photo.png").is_ok());
        assert!(validate_archive_path("attachments/sub/dir/file.txt").is_ok());
        for bad in [
            "",
            "/absolute/path",
            "../escape",
            "attachments/../escape",
            "attachments/./dot",
            "attachments//empty",
            "attachments/",
            "database/other.db",
            "backups/x.tjbackup",
            "attachments/a\\b",
            "other/file.txt",
        ] {
            assert!(
                validate_archive_path(bad).is_err(),
                "{bad} should be rejected"
            );
        }
    }

    #[test]
    fn write_then_validate_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let db_file = dir.path().join("db.sqlite");
        std::fs::write(&db_file, b"fake-db-bytes").unwrap();
        let att_file = dir.path().join("att.bin");
        std::fs::write(&att_file, b"attachment-bytes").unwrap();
        let manifest = BackupManifest {
            format_version: BACKUP_FORMAT_VERSION,
            app_version: "0.1.0".to_string(),
            schema_version: 9,
            created_at: "2026-12-06T00:00:00Z".to_string(),
            database: BackupFileEntry {
                path: DATABASE_ENTRY_PATH.to_string(),
                size_bytes: 13,
                sha256: sha256_hex(b"fake-db-bytes"),
            },
            attachments: vec![BackupFileEntry {
                path: "attachments/att.bin".to_string(),
                size_bytes: 16,
                sha256: sha256_hex(b"attachment-bytes"),
            }],
            queue: None,
            record_counts: BTreeMap::new(),
        };
        let archive = dir.path().join("b.tjbackup");
        write_archive(
            &archive,
            &manifest,
            &[
                (DATABASE_ENTRY_PATH.to_string(), db_file),
                ("attachments/att.bin".to_string(), att_file),
            ],
        )
        .unwrap();
        let staging = dir.path().join("staged");
        let back = validate_archive_to_dir(&archive, &staging).unwrap();
        assert_eq!(back, manifest);
        assert_eq!(
            std::fs::read(staging.join(DATABASE_ENTRY_PATH)).unwrap(),
            b"fake-db-bytes"
        );
        assert_eq!(
            std::fs::read(staging.join("attachments/att.bin")).unwrap(),
            b"attachment-bytes"
        );
    }

    #[test]
    fn validate_rejects_corrupt_payload_and_trailing_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let db_file = dir.path().join("db.sqlite");
        std::fs::write(&db_file, b"fake-db-bytes").unwrap();
        let manifest = BackupManifest {
            format_version: BACKUP_FORMAT_VERSION,
            app_version: "0.1.0".to_string(),
            schema_version: 9,
            created_at: "2026-12-06T00:00:00Z".to_string(),
            database: BackupFileEntry {
                path: DATABASE_ENTRY_PATH.to_string(),
                size_bytes: 13,
                sha256: sha256_hex(b"fake-db-bytes"),
            },
            attachments: vec![],
            queue: None,
            record_counts: BTreeMap::new(),
        };
        let archive = dir.path().join("b.tjbackup");
        write_archive(
            &archive,
            &manifest,
            &[(DATABASE_ENTRY_PATH.to_string(), db_file)],
        )
        .unwrap();
        // Corrupt one payload byte.
        let mut bytes = std::fs::read(&archive).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        std::fs::write(&archive, &bytes).unwrap();
        let err = validate_archive_to_dir(&archive, &dir.path().join("s1")).unwrap_err();
        assert!(
            err.contains("checksum"),
            "expected checksum error, got: {err}"
        );
        // Trailing bytes.
        let mut bytes = std::fs::read(&archive).unwrap();
        // Restore the payload byte first so only the trailing-bytes
        // rule fires.
        bytes[last] ^= 0xff;
        bytes.push(0);
        std::fs::write(&archive, &bytes).unwrap();
        let err = validate_archive_to_dir(&archive, &dir.path().join("s2")).unwrap_err();
        assert!(
            err.contains("trailing"),
            "expected trailing error, got: {err}"
        );
    }

    #[test]
    fn validate_rejects_bad_magic_and_future_format() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("b.tjbackup");
        std::fs::write(&archive, b"not a backup at all, just text........").unwrap();
        let err = validate_archive_to_dir(&archive, &dir.path().join("s")).unwrap_err();
        assert!(err.contains("magic"), "got: {err}");
        // Future format version in the header.
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&99u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        std::fs::write(&archive, &out).unwrap();
        let err = validate_archive_to_dir(&archive, &dir.path().join("s")).unwrap_err();
        assert!(
            err.contains("unsupported backup format version 99"),
            "got: {err}"
        );
    }
}
