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

use std::path::PathBuf;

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
pub fn ensure_data_dirs() -> std::io::Result<()> {
    for dir in [
        app_data_dir().join("database"),
        attachments_dir(),
        backups_dir(),
        config_dir(),
        activity_queue_dir(),
        shell_integration_dir(),
    ] {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}
