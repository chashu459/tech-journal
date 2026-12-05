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

/// Ensure the data-directory tree exists. Called at startup before the
/// database is opened.
pub fn ensure_data_dirs() -> std::io::Result<()> {
    for dir in [
        app_data_dir().join("database"),
        attachments_dir(),
        backups_dir(),
        config_dir(),
    ] {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}
