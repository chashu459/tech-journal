//! Filesystem durability for backup and restore.
//!
//! Renaming a file is atomic, but atomicity is not durability: on
//! most filesystems a rename (and the file's contents) can still be
//! lost if the machine loses power before the data reaches stable
//! storage. The helpers here close that gap where it matters — the
//! backup archive, the safety backup, and the installed database —
//! by flushing file contents before a rename and flushing the
//! containing directory after it.
//!
//! Platform behaviour:
//! * Unix: `File::sync_all` is `fsync` (file contents + metadata),
//!   and opening a directory and syncing it flushes the directory
//!   entries, which is what makes a rename durable. Both are used.
//! * Windows: `File::sync_all` maps to `FlushFileBuffers`, which
//!   flushes the file's contents. There is no standard way to flush
//!   a directory from Rust's std library, so `sync_dir` is a no-op
//!   there; NTFS journals metadata, so a completed rename normally
//!   survives a crash, but that is a property of NTFS, not something
//!   this code can guarantee. The limitation is documented, not
//!   hidden: no caller may claim a rename is durable on Windows
//!   merely because it is atomic.
//! * Every helper propagates its error. Callers that back a
//!   durability-critical step (the safety backup, the database
//!   install) treat a failed flush as a failed operation, not as a
//!   warning — a backup whose durability cannot be established must
//!   not be reported as safely stored.

use std::fs::File;
use std::io;
use std::path::Path;

/// Flush a file's contents and metadata to stable storage.
/// On Unix this is `fsync`; on Windows, `FlushFileBuffers`.
/// The file must already be flushed at the `BufWriter` level (if
/// any) before this is called — this only flushes what the OS has.
pub fn sync_file(file: &File) -> io::Result<()> {
    file.sync_all()
}

/// Flush a directory's entries to stable storage, so renames into
/// (or out of) it are durable. On Unix this opens the directory and
/// calls `fsync` on it. On Windows there is no std API for this and
/// the call is a documented no-op (see the module docs).
#[cfg(unix)]
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    let file = File::open(dir)?;
    file.sync_all()
}

/// Flush a directory's entries to stable storage. Windows
/// limitation: no std API exists to flush a directory, so this is
/// a no-op there — see the module docs.
#[cfg(not(unix))]
pub fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Create a file with owner-only permissions (0600) from the moment
/// it exists, rather than creating it with the process default and
/// tightening it afterwards — a backup archive holds plaintext
/// database contents, including captured command text, and must
/// never be briefly world-readable in a shared directory. On
/// non-Unix platforms this is a plain `File::create` (per-user
/// profile directories are the protection there).
pub fn create_private_file(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
    }
    #[cfg(not(unix))]
    {
        File::create(path)
    }
}

/// Rename `src` over `dst`, then flush the destination's parent
/// directory so the rename itself is durable. A failed directory
/// flush is reported as an error: the rename happened, but its
/// durability is unproven.
pub fn rename_and_sync_dir(src: &Path, dst: &Path) -> io::Result<()> {
    std::fs::rename(src, dst)?;
    if let Some(parent) = dst.parent() {
        sync_dir(parent)?;
    }
    Ok(())
}

/// Flush every file under `dir` (recursively) and then every
/// directory in the tree, so a copied tree is durable before it is
/// renamed into place. Used for the installed attachment tree:
/// each file is flushed, then its containing directories, deepest
/// first. Symlinks are skipped, never followed.
pub fn sync_dir_tree(dir: &Path) -> io::Result<()> {
    let mut dirs = vec![dir.to_path_buf()];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                dirs.push(entry.path());
                stack.push(entry.path());
            } else if file_type.is_file() {
                let file = File::open(entry.path())?;
                file.sync_all()?;
            }
        }
    }
    // Deepest directories first, so a parent is only flushed after
    // its children are durable.
    dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for d in dirs {
        sync_dir(&d)?;
    }
    Ok(())
}

/// How old a leftover `.techjournal-backup-tmp-*` file must be
/// before it is treated as stale. A backup write takes seconds, so
/// anything older than an hour cannot belong to a live backup
/// operation — but the age gate is what makes the cleanup safe
/// against deleting a file another process is still writing.
const STALE_TEMP_AGE_SECS: u64 = 3600;

/// Delete stale temporary backup files (`.techjournal-backup-tmp-*`)
/// left in `dir` by an interrupted or killed backup. Only files
/// older than [`STALE_TEMP_AGE_SECS`] are removed, so a concurrent
/// backup's in-progress temp file is never touched. Returns how many
/// files were removed. Best-effort per file: an unreadable or
/// undeletable file is left alone, never fatal.
pub fn cleanup_stale_backup_temps(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(".techjournal-backup-tmp-") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let Ok(age) = modified.elapsed() else {
            continue;
        };
        if age.as_secs() < STALE_TEMP_AGE_SECS {
            continue;
        }
        if entry.file_type().map(|t| t.is_file()).unwrap_or(false)
            && std::fs::remove_file(entry.path()).is_ok()
        {
            removed += 1;
        }
    }
    removed
}
