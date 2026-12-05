//! TechJournal — local-first personal technology journal.
//!
//! Layers:
//!   React frontend  ->  Tauri commands (`commands`)  ->  `Db` (`db`)
//!     -> SQLite (rusqlite) + filesystem attachments (`paths`).
//! The frontend never touches the database directly.

pub mod commands;
pub mod db;
pub mod models;
pub mod paths;
pub mod seed;

use db::Db;

/// Build and run the Tauri application. Opens (creating if needed) the
/// database under the OS application-data directory and registers the
/// commands the frontend may invoke.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Err(e) = paths::ensure_data_dirs() {
        eprintln!("techjournal: could not create data directories: {e}");
    }
    let db_path = paths::database_path();
    let db = match Db::open(&db_path) {
        Ok(db) => db,
        Err(e) => {
            eprintln!(
                "techjournal: could not open database at {}: {e}",
                db_path.display()
            );
            std::process::exit(1);
        }
    };
    tauri::Builder::default()
        .manage(db)
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::create_device,
            commands::list_devices,
            commands::get_device,
            commands::update_device,
            commands::create_journal_entry,
            commands::list_journal_entries,
            commands::get_journal_entry,
            commands::search_journal_entries,
            commands::seed_icloud_scenario,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
