//! TechJournal — local-first personal technology journal.
//!
//! Layers:
//!   React frontend  ->  Tauri commands (`commands`)  ->  `Db` (`db`)
//!     -> SQLite (rusqlite) + filesystem attachments (`paths`).
//! The frontend never touches the database directly.

pub mod atomic_file;
pub mod backup;
pub mod commands;
pub mod db;
pub mod device_detect;
pub mod durability;
pub mod models;
pub mod paths;
pub mod shell_integration;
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
    // Tighten permissions on the existing tree (dirs 0700, app
    // files 0600), including trees created by older versions.
    paths::restrict_data_tree_permissions();
    // Remove stale temporary backup files (`.techjournal-backup-tmp-*`)
    // left in the app's backups directory by an interrupted or
    // killed backup (L7). Only files older than an hour are removed,
    // so a concurrent backup's live temp file is never touched.
    let _ = durability::cleanup_stale_backup_temps(&paths::backups_dir());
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
    // Sync the hook state files from the stored collection settings,
    // so the shell integrations see the latest enabled/paused state
    // even if settings changed while the app was closed. A failure
    // here is not fatal: the hooks fail closed (no state file means
    // no capture), and the files are rewritten on the next settings
    // change.
    match db.get_collection_settings() {
        Ok(settings) => {
            if let Err(e) = shell_integration::write_collection_state_files(
                &settings,
                &paths::shell_integration_dir(),
            ) {
                eprintln!("techjournal: could not write collection state files: {e}");
            }
        }
        Err(e) => eprintln!("techjournal: could not read collection settings: {e}"),
    }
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
            commands::start_session,
            commands::create_session_with_commands,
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
            commands::get_collection_settings,
            commands::set_collection_enabled,
            commands::set_collection_paused,
            commands::set_collection_exclusions,
            commands::set_important_patterns,
            commands::set_ignore_patterns,
            commands::set_command_activity_important,
            commands::drain_command_queue,
            commands::queued_command_count,
            commands::list_command_activity,
            commands::get_command_activity,
            commands::delete_command_activity,
            commands::delete_command_activity_bulk,
            commands::clear_command_activity,
            commands::link_commands_to_entry,
            commands::link_commands_to_session,
            commands::unlink_command_from_entry,
            commands::unlink_command_from_session,
            commands::create_command_group,
            commands::update_command_group,
            commands::delete_command_group,
            commands::assign_commands_to_group,
            commands::remove_commands_from_group,
            commands::list_shell_integrations,
            commands::install_shell_integration,
            commands::uninstall_shell_integration,
            commands::pick_backup_destination,
            commands::pick_backup_file,
            commands::create_backup,
            commands::inspect_backup,
            commands::restore_backup,
            commands::restore_backup_with_raw_recovery,
            commands::database_status,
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
            commands::start_session,
            commands::create_session_with_commands,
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
            commands::get_collection_settings,
            commands::set_collection_enabled,
            commands::set_collection_paused,
            commands::set_collection_exclusions,
            commands::set_important_patterns,
            commands::set_ignore_patterns,
            commands::set_command_activity_important,
            commands::drain_command_queue,
            commands::queued_command_count,
            commands::list_command_activity,
            commands::get_command_activity,
            commands::delete_command_activity,
            commands::delete_command_activity_bulk,
            commands::clear_command_activity,
            commands::link_commands_to_entry,
            commands::link_commands_to_session,
            commands::unlink_command_from_entry,
            commands::unlink_command_from_session,
            commands::create_command_group,
            commands::update_command_group,
            commands::delete_command_group,
            commands::assign_commands_to_group,
            commands::remove_commands_from_group,
            commands::list_shell_integrations,
            commands::install_shell_integration,
            commands::uninstall_shell_integration,
            commands::pick_backup_destination,
            commands::pick_backup_file,
            commands::create_backup,
            commands::inspect_backup,
            commands::restore_backup,
            commands::restore_backup_with_raw_recovery,
            commands::database_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
