//! TechJournal — local-first personal technology journal.
//!
//! Layers:
//!   React frontend  ->  Tauri commands (`commands`)  ->  `Db` (`db`)
//!     -> SQLite (rusqlite) + filesystem attachments (`paths`).
//! The frontend never touches the database directly.

pub mod commands;
pub mod db;
pub mod device_detect;
pub mod models;
pub mod paths;
// Debug-only: the seed scenario (and its Tauri command) must not ship
// in release builds. Integration tests run in debug, so they still
// see this module; `cargo test --release` would not compile the seed
// tests, by design. See docs/DECISIONS.md.
#[cfg(debug_assertions)]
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
    // The command list is written out twice, once per build profile:
    // `generate_handler!` takes a literal list, so the debug-only seed
    // command cannot be conditionally included in a single list. The
    // two lists differ ONLY by `commands::seed_icloud_scenario` — keep
    // them in sync when adding commands. In release builds the seed
    // command is not registered and cannot be invoked at all.
    #[cfg(debug_assertions)]
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(db)
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::create_device,
            commands::list_devices,
            commands::get_device,
            commands::update_device,
            commands::delete_device,
            commands::retire_device,
            commands::device_entry_counts,
            commands::register_current_device,
            commands::get_current_device,
            commands::create_journal_entry,
            commands::list_journal_entries,
            commands::list_journal_entries_filtered,
            commands::get_journal_entry,
            commands::get_journal_entry_detail,
            commands::update_journal_entry,
            commands::archive_journal_entry,
            commands::delete_journal_entry,
            commands::search_journal_entries,
            commands::list_tags,
            commands::tags_for_entry,
            commands::list_experiment_sessions,
            commands::get_experiment_session,
            commands::create_experiment_session,
            commands::update_experiment_session,
            commands::delete_experiment_session,
            commands::get_experiment_session_detail,
            commands::list_journal_entries_for_session,
            commands::session_entry_counts,
            commands::link_entry_to_session,
            commands::unlink_entry_from_session,
            commands::pick_attachment_file,
            commands::add_attachment,
            commands::list_attachments,
            commands::seed_icloud_scenario,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
    #[cfg(not(debug_assertions))]
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(db)
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::create_device,
            commands::list_devices,
            commands::get_device,
            commands::update_device,
            commands::delete_device,
            commands::retire_device,
            commands::device_entry_counts,
            commands::register_current_device,
            commands::get_current_device,
            commands::create_journal_entry,
            commands::list_journal_entries,
            commands::list_journal_entries_filtered,
            commands::get_journal_entry,
            commands::get_journal_entry_detail,
            commands::update_journal_entry,
            commands::archive_journal_entry,
            commands::delete_journal_entry,
            commands::search_journal_entries,
            commands::list_tags,
            commands::tags_for_entry,
            commands::list_experiment_sessions,
            commands::get_experiment_session,
            commands::create_experiment_session,
            commands::update_experiment_session,
            commands::delete_experiment_session,
            commands::get_experiment_session_detail,
            commands::list_journal_entries_for_session,
            commands::session_entry_counts,
            commands::link_entry_to_session,
            commands::unlink_entry_from_session,
            commands::pick_attachment_file,
            commands::add_attachment,
            commands::list_attachments,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
