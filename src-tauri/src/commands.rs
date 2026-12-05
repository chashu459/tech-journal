//! Tauri commands: the only bridge between the React frontend and the
//! database. Commands are thin wrappers over [`Db`]: they validate nothing
//! beyond what the database enforces, and they never contain SQL.
//!
//! All commands return `Result<T, String>` so failures surface to the
//! frontend as plain error strings.

use crate::db::Db;
use crate::models::*;
use crate::paths;
use crate::seed::{seed_icloud_scenario as run_seed_icloud_scenario, SeedReport};
use serde::Serialize;
use tauri::State;

#[derive(Debug, Serialize)]
pub struct AppInfo {
    pub db_path: String,
    pub schema_version: i64,
    pub app_data_dir: String,
}

#[tauri::command]
pub fn app_info(db: State<'_, Db>) -> Result<AppInfo, String> {
    Ok(AppInfo {
        db_path: paths::database_path().to_string_lossy().to_string(),
        schema_version: db.schema_version().map_err(|e| e.to_string())?,
        app_data_dir: paths::app_data_dir().to_string_lossy().to_string(),
    })
}

// ------------------------------------------------------------ devices
#[tauri::command]
pub fn create_device(db: State<'_, Db>, input: NewDevice) -> Result<Device, String> {
    db.create_device(&input).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_devices(db: State<'_, Db>) -> Result<Vec<Device>, String> {
    db.list_devices().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_device(db: State<'_, Db>, id: String) -> Result<Option<Device>, String> {
    db.get_device(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_device(db: State<'_, Db>, id: String, patch: UpdateDevice) -> Result<Device, String> {
    db.update_device(&id, &patch).map_err(|e| e.to_string())
}

// ------------------------------------------------------- journal entries
#[tauri::command]
pub fn create_journal_entry(
    db: State<'_, Db>,
    input: NewJournalEntry,
) -> Result<JournalEntry, String> {
    db.create_journal_entry(&input).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_journal_entries(db: State<'_, Db>) -> Result<Vec<JournalEntry>, String> {
    db.list_journal_entries().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_journal_entry(db: State<'_, Db>, id: String) -> Result<Option<JournalEntry>, String> {
    db.get_journal_entry(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn search_journal_entries(
    db: State<'_, Db>,
    query: String,
) -> Result<Vec<JournalEntry>, String> {
    db.search_journal_entries(&query).map_err(|e| e.to_string())
}

// --------------------------------------------------------------------- seed
/// Development-only helper: seed the iCloud Photos scenario. Refuses to run
/// unless the database is empty (see `seed::seed_icloud_scenario`).
#[tauri::command]
pub fn seed_icloud_scenario(db: State<'_, Db>) -> Result<SeedReport, String> {
    run_seed_icloud_scenario(&db).map_err(|e| e.to_string())
}
