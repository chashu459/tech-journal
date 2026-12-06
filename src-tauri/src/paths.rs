//! Filesystem paths for TechJournal data.
//!
//! Layout (macOS):
//! ```text
//! ~/Library/Application Support/TechJournal/
//!   database/techjournal.db
//!   attachments/
//!   backups/
//!   config/
//! ```
//! No username or absolute path is ever hardcoded. The base directory comes
//! from the OS application-data directory (`dirs::data_dir()`), which on
//! macOS is `~/Library/Application Support` and on Linux is
//! `~/.local/share`. Tests and development on other machines can override
//! the whole tree with the `TECHJOURNAL_DATA_DIR` environment variable.
//! The database stores attachment paths *relative* to `attachments/`, so
//! the data directory can move without breaking links.

use std::path::{Path, PathBuf};

/// Base application-data directory, e.g.
/// `~/Library/Application Support/TechJournal` on macOS.
pub fn app_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("TECHJOURNAL_DATA_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    let base = dirs::data_dir().unwrap_or_else(|| {
        // Last-resort fallback: a directory next to the user's home dir.
        dirs::home_dir()
            .map(|h| h.join(".local").join("share"))
            .unwrap_or_else(|| PathBuf::from("."))
    });
    base.join("TechJournal")
}

/// `.../TechJournal/database/techjournal.db`
pub fn database_path() -> PathBuf {
    app_data_dir().join("database").join("techjournal.db")
}

/// `.../TechJournal/attachments/`
pub fn attachments_dir() -> PathBuf {
    app_data_dir().join("attachments")
}

/// `.../TechJournal/backups/`
pub fn backups_dir() -> PathBuf {
    app_data_dir().join("backups")
}

/// `.../TechJournal/config/`
pub fn config_dir() -> PathBuf {
    app_data_dir().join("config")
}

/// `.../TechJournal/activity-queue/` — the spool directory for the
/// command-capture queue. Shell hooks append one JSON line per
/// finished command to `commands.jsonl` here; the app drains it.
/// The hooks never touch the database directly (see
/// docs/DECISIONS.md, "Command capture").
pub fn activity_queue_dir() -> PathBuf {
    app_data_dir().join("activity-queue")
}

/// `.../TechJournal/activity-queue/commands.jsonl`
pub fn command_queue_path() -> PathBuf {
    activity_queue_dir().join("commands.jsonl")
}

/// `.../TechJournal/config/shell/` — installed shell-integration
/// scripts and the collection-state files the hooks read.
pub fn shell_integration_dir() -> PathBuf {
    config_dir().join("shell")
}

/// `.../TechJournal/config/shell/collection-state.sh` — collection
/// state for the zsh/bash hooks (sourced before each command).
pub fn collection_state_sh_path() -> PathBuf {
    shell_integration_dir().join("collection-state.sh")
}

/// `.../TechJournal/config/shell/collection-state.ps1` — collection
/// state for the PowerShell hook.
pub fn collection_state_ps1_path() -> PathBuf {
    shell_integration_dir().join("collection-state.ps1")
}

/// Ensure the data-directory tree exists. Called at startup before the
/// database is opened.
/// Restrict a file to owner-only access (0600) on Unix; a no-op
/// elsewhere. On Windows the data directory lives under the
/// per-user profile, whose ACLs already restrict it — no explicit
/// ACL manipulation is implemented (see docs/DECISIONS.md).
#[cfg(unix)]
pub fn restrict_file_permissions(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

/// Restrict a directory to owner-only access (0700) on Unix; a
/// no-op elsewhere. The directory permission is the primary
/// protection for everything inside it: other local users cannot
/// even list the directory, whatever the files inside allow.
#[cfg(unix)]
pub fn restrict_dir_permissions(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
pub fn restrict_file_permissions(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(not(unix))]
pub fn restrict_dir_permissions(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

pub fn ensure_data_dirs() -> std::io::Result<()> {
    ensure_data_dirs_at(&app_data_dir())
}

/// Create the data directories under `base` (0700 on Unix), and
/// tighten the permissions of any that already exist — so trees
/// created by older versions are fixed on the next launch. `base`
/// is a parameter so tests can point it at a temporary directory.
pub fn ensure_data_dirs_at(base: &Path) -> std::io::Result<()> {
    for dir in [
        base.join("database"),
        base.join("attachments"),
        base.join("backups"),
        base.join("config"),
        base.join("activity-queue"),
        base.join("config").join("shell"),
    ] {
        std::fs::create_dir_all(&dir)?;
        restrict_dir_permissions(&dir)?;
    }
    Ok(())
}

/// Tighten permissions on the existing data tree: every directory
/// to 0700, every file under `database/`, `activity-queue/`,
/// `config/`, and `backups/` to 0600. Files under `attachments/`
/// keep their permissions (they are the user's own files; the 0700
/// directory shields them). Best-effort: errors are ignored, since
/// the directory permissions are the primary protection. Called at
/// startup so trees created by older versions are tightened too.
pub fn restrict_data_tree_permissions() {
    restrict_data_tree_permissions_at(&app_data_dir())
}

pub fn restrict_data_tree_permissions_at(base: &Path) {
    let attachments = base.join("attachments");
    let mut stack = vec![base.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let _ = restrict_dir_permissions(&dir);
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let file_type = match entry.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() && !path.starts_with(&attachments) {
                // Symlinks are skipped (file_type is not is_file
                // for them): never chmod through a link.
                let _ = restrict_file_permissions(&path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn ensure_data_dirs_creates_private_directories() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("TechJournal");
        ensure_data_dirs_at(&base).unwrap();
        for sub in [
            "database",
            "attachments",
            "backups",
            "config",
            "activity-queue",
            "config/shell",
        ] {
            let p = base.join(sub);
            assert!(p.is_dir(), "{p:?} missing");
            #[cfg(unix)]
            assert_eq!(mode(&p), 0o700, "{p:?} is not 0700");
        }
        // Re-running over existing (loosely-permissioned) dirs
        // tightens them too.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let loose = base.join("database");
            std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o755)).unwrap();
            ensure_data_dirs_at(&base).unwrap();
            assert_eq!(mode(&loose), 0o700);
        }
    }

    #[test]
    fn restrict_data_tree_tightens_app_files_but_not_attachments() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("TechJournal");
        ensure_data_dirs_at(&base).unwrap();
        let db = base.join("database").join("techjournal.db");
        let queue = base.join("activity-queue").join("commands.jsonl");
        let state = base
            .join("config")
            .join("shell")
            .join("collection-state.sh");
        let attachment = base.join("attachments").join("photo.png");
        for p in [&db, &queue, &state, &attachment] {
            std::fs::write(p, b"x").unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&db, &queue, &state, &attachment] {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
            restrict_data_tree_permissions_at(&base);
            assert_eq!(mode(&db), 0o600);
            assert_eq!(mode(&queue), 0o600);
            assert_eq!(mode(&state), 0o600);
            // The attachment keeps its own permissions.
            assert_eq!(mode(&attachment), 0o644);
            assert_eq!(mode(&base), 0o700);
        }
        #[cfg(not(unix))]
        {
            restrict_data_tree_permissions_at(&base);
        }
    }
}
