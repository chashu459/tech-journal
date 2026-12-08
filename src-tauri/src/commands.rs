//! Tauri commands: the only bridge between the React frontend and the
//! database. Commands are thin wrappers over [`Db`]: they validate
//! through the database layer (see `db::validate_entry_*`), and they
//! never contain SQL.
//!
//! All commands return `Result<T, String>` so failures surface to the
//! frontend as plain error strings. A command only reports success
//! after the database confirms the write.

use crate::db::{now_utc, Db};
use crate::device_detect::detect_current_device;
use crate::models::*;
use crate::paths;
#[cfg(debug_assertions)]
use crate::seed::{seed_icloud_scenario as run_seed_icloud_scenario, SeedReport};
use crate::shell_integration;
use serde::Serialize;
use std::path::PathBuf;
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

#[tauri::command]
pub fn delete_device(db: State<'_, Db>, id: String) -> Result<bool, String> {
    db.delete_device(&id).map_err(|e| e.to_string())
}

/// Retire a device: status becomes `retired`, the device and its history
/// stay in the database. Implemented via `update_device` so there is
/// exactly one status-update path.
#[tauri::command]
pub fn retire_device(db: State<'_, Db>, id: String) -> Result<Device, String> {
    db.update_device(
        &id,
        &UpdateDevice {
            status: Some("retired".to_string()),
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())
}

/// Journal-entry counts per device, for the Devices page.
#[tauri::command]
pub fn device_entry_counts(db: State<'_, Db>) -> Result<Vec<DeviceEntryCount>, String> {
    db.device_entry_counts().map_err(|e| e.to_string())
}

/// Detect this machine and register it as a device. Idempotent: a device
/// whose canonical identifier (lowercase, no trailing `.local`) matches
/// this machine's hostname is returned as-is (with `last_observed_at`
/// refreshed) instead of creating a duplicate row, and a row registered
/// before canonicalisation has its identifier normalised in place.
/// On macOS this registers the Mac; on Windows the PC. On any other OS
/// (including this Linux VM) it fails with a clear message and registers
/// nothing — see `device_detect::detect_current_device`.
#[tauri::command]
pub fn register_current_device(db: State<'_, Db>) -> Result<Device, String> {
    let info = detect_current_device()?;
    if let Some(existing) = db
        .get_device_by_identifier(&info.hostname)
        .map_err(|e| e.to_string())?
    {
        let now = now_utc();
        // Re-registration also normalises the stored identifier in
        // place: a row registered before canonicalisation (e.g. as
        // `MacBook.local`) adopts the canonical form, keeping the
        // old value as its raw identifier. Its commands stay linked
        // — the row id never changes.
        let mut patch = UpdateDevice {
            last_observed_at: Some(now),
            ..Default::default()
        };
        if existing.device_identifier.as_deref() != Some(info.hostname.as_str()) {
            // Only canonicalise when no *other* row already holds the
            // canonical form (two physical machines sharing a
            // hostname): otherwise the UNIQUE constraint on
            // device_identifier would fail the update. In that case
            // the stored identifier is left alone — the raw
            // identifier still distinguishes the two machines, and
            // ingestion resolves to the oldest registration.
            let canonical_taken = db
                .list_devices()
                .map_err(|e| e.to_string())?
                .iter()
                .any(|d| {
                    d.id != existing.id
                        && d.device_identifier.as_deref() == Some(info.hostname.as_str())
                });
            if !canonical_taken {
                patch.device_identifier = Some(info.hostname.clone());
                if existing.raw_identifier.is_none() {
                    patch.raw_identifier = existing.device_identifier.clone();
                }
            }
        }
        return db
            .update_device(&existing.id, &patch)
            .map_err(|e| e.to_string());
    }
    db.create_device(&NewDevice {
        nickname: info.raw_hostname.clone(),
        platform: info.platform.clone(),
        os_version: info.os_version.clone(),
        hardware_info: None,
        device_identifier: Some(info.hostname),
        raw_identifier: Some(info.raw_hostname),
        first_observed_at: Some(now_utc()),
        last_observed_at: Some(now_utc()),
        status: Some("active".to_string()),
    })
    .map_err(|e| e.to_string())
}

/// Resolve the device for *this* machine, if it is registered.
/// Pure lookup — it never registers anything and never guesses:
/// detection failure (unsupported OS, no hostname) and "no device
/// with this hostname as its identifier" both return `Ok(None)`, so
/// the frontend falls back to no preselection. The editor uses this
/// to default the Device selector to the current computer for new
/// entries; editing an existing entry never calls it.
pub fn resolve_current_device(db: &Db) -> Result<Option<Device>, String> {
    let info = match detect_current_device() {
        Ok(info) => info,
        Err(_) => return Ok(None),
    };
    db.get_device_by_identifier(&info.hostname)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_current_device(db: State<'_, Db>) -> Result<Option<Device>, String> {
    resolve_current_device(&db)
}

// ------------------------------------------------------- journal entries
/// Create an entry and link its tags atomically (see
/// `Db::create_journal_entry_with_tags`). `tags` may be empty.
#[tauri::command]
pub fn create_journal_entry(
    db: State<'_, Db>,
    input: NewJournalEntry,
    tags: Vec<String>,
) -> Result<JournalEntry, String> {
    db.create_journal_entry_with_tags(&input, &tags)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_journal_entries(db: State<'_, Db>) -> Result<Vec<JournalEntry>, String> {
    db.list_journal_entries().map_err(|e| e.to_string())
}

/// Filtered list for the Journal view. All filters are optional; see
/// `EntryFilters` in models.rs.
#[tauri::command]
pub fn list_journal_entries_filtered(
    db: State<'_, Db>,
    filters: EntryFilters,
) -> Result<Vec<JournalEntry>, String> {
    db.list_journal_entries_filtered(&filters)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_journal_entry(db: State<'_, Db>, id: String) -> Result<Option<JournalEntry>, String> {
    db.get_journal_entry(&id).map_err(|e| e.to_string())
}

/// Full detail for the entry-detail view: entry + tags + linked session
/// + attachments + related entries.
#[tauri::command]
pub fn get_journal_entry_detail(
    db: State<'_, Db>,
    id: String,
) -> Result<Option<JournalEntryDetail>, String> {
    db.get_journal_entry_detail(&id).map_err(|e| e.to_string())
}

/// Update an entry. When `tags` is `Some`, the entry's tag links are
/// replaced with exactly those tags; `None` leaves tags untouched.
#[tauri::command]
pub fn update_journal_entry(
    db: State<'_, Db>,
    id: String,
    patch: UpdateJournalEntry,
    tags: Option<Vec<String>>,
) -> Result<JournalEntry, String> {
    db.update_journal_entry_with_tags(&id, &patch, tags.as_deref())
        .map_err(|e| e.to_string())
}

/// Archive an entry: status becomes `archived`. Archiving is reversible
/// by updating the status back; deleting is not.
#[tauri::command]
pub fn archive_journal_entry(db: State<'_, Db>, id: String) -> Result<JournalEntry, String> {
    db.update_journal_entry(
        &id,
        &UpdateJournalEntry {
            status: Some("archived".to_string()),
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_journal_entry(db: State<'_, Db>, id: String) -> Result<bool, String> {
    db.delete_journal_entry(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn search_journal_entries(
    db: State<'_, Db>,
    query: String,
) -> Result<Vec<JournalEntry>, String> {
    db.search_journal_entries(&query).map_err(|e| e.to_string())
}

// --------------------------------------------------------------------- tags
#[tauri::command]
pub fn list_tags(db: State<'_, Db>) -> Result<Vec<Tag>, String> {
    db.list_tags().map_err(|e| e.to_string())
}

/// Tags linked to one entry, for the journal list rows.
#[tauri::command]
pub fn tags_for_entry(db: State<'_, Db>, entry_id: String) -> Result<Vec<Tag>, String> {
    db.tags_for_journal_entry(&entry_id)
        .map_err(|e| e.to_string())
}

// --------------------------------------------------- experiment sessions
#[tauri::command]
pub fn list_experiment_sessions(db: State<'_, Db>) -> Result<Vec<ExperimentSession>, String> {
    db.list_experiment_sessions().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_experiment_session(
    db: State<'_, Db>,
    id: String,
) -> Result<Option<ExperimentSession>, String> {
    db.get_experiment_session(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_experiment_session(
    db: State<'_, Db>,
    input: NewExperimentSession,
) -> Result<ExperimentSession, String> {
    db.create_experiment_session(&input)
        .map_err(|e| e.to_string())
}

/// Start a session immediately, on the current registered device:
/// no form, no required title — the frontend passes a generated
/// default title (local start time) and this command resolves the
/// device, returns the already-active session for it instead of
/// creating a duplicate, or creates a new `in_progress` session.
/// The device is a pure lookup: if this machine is not registered,
/// the session is created without a primary device (never
/// auto-associating until one is set) — starting a session never
/// registers or invents a device identity.
#[tauri::command]
pub fn start_session(db: State<'_, Db>, title: String) -> Result<StartSessionResult, String> {
    let device_id = resolve_current_device(&db)
        .map_err(|e| e.to_string())?
        .map(|d| d.id);
    db.start_session(device_id, &title)
        .map_err(|e| e.to_string())
}

/// Update a session: title, description, primary device, status, and
/// outcome. Validation and the close/reopen lifecycle rules live in
/// `Db::update_experiment_session` — the frontend never computes
/// `completed_at` itself.
#[tauri::command]
pub fn update_experiment_session(
    db: State<'_, Db>,
    id: String,
    patch: UpdateExperimentSession,
) -> Result<ExperimentSession, String> {
    db.update_experiment_session(&id, &patch)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_experiment_session(db: State<'_, Db>, id: String) -> Result<bool, String> {
    db.delete_experiment_session(&id).map_err(|e| e.to_string())
}

/// Full detail for the session view: session + timeline entries.
#[tauri::command]
pub fn get_experiment_session_detail(
    db: State<'_, Db>,
    id: String,
) -> Result<Option<ExperimentSessionDetail>, String> {
    db.get_experiment_session_detail(&id)
        .map_err(|e| e.to_string())
}

/// Timeline entries for one session, chronological and deterministic.
#[tauri::command]
pub fn list_journal_entries_for_session(
    db: State<'_, Db>,
    session_id: String,
) -> Result<Vec<JournalEntry>, String> {
    db.list_journal_entries_for_session(&session_id)
        .map_err(|e| e.to_string())
}

/// Entry counts per session, for the Experiments list.
#[tauri::command]
pub fn session_entry_counts(db: State<'_, Db>) -> Result<Vec<SessionEntryCount>, String> {
    db.session_entry_counts().map_err(|e| e.to_string())
}

/// Link an existing entry to a session (explicit reassignment — see
/// `Db::link_entry_to_session`). The frontend confirms with the user
/// first when the entry already belongs to another session.
#[tauri::command]
pub fn link_entry_to_session(
    db: State<'_, Db>,
    entry_id: String,
    session_id: String,
) -> Result<JournalEntry, String> {
    db.link_entry_to_session(&entry_id, &session_id)
        .map_err(|e| e.to_string())
}

/// Remove an entry from its session without deleting it.
#[tauri::command]
pub fn unlink_entry_from_session(
    db: State<'_, Db>,
    entry_id: String,
) -> Result<JournalEntry, String> {
    db.unlink_entry_from_session(&entry_id)
        .map_err(|e| e.to_string())
}

// -------------------------------------------------------------- attachments
/// Bridge tauri-plugin-dialog's callback API into an awaitable future.
///
/// The dialog must run on the main thread (the plugin posts it there
/// itself); this future only resolves when the dialog answers, and no
/// thread ever blocks waiting for it. That is the whole point: the
/// old `blocking_*` calls ran on the main thread — Tauri executes
/// synchronous commands there — and blocked the event loop while
/// waiting for a callback the event loop itself had to deliver, a
/// deadlock that froze the entire UI (see docs/DECISIONS.md).
/// `None` means the user cancelled (or dismissed) the dialog; a
/// genuine dialog failure is indistinguishable from a cancel through
/// this API, so it is treated the same way — a quiet no-op, never a
/// silently chosen path. The `Err` arm only fires if the callback
/// was dropped without ever answering, which the plugin does not do
/// in normal operation.
async fn await_dialog<F>(start: F) -> Result<Option<tauri_plugin_dialog::FilePath>, String>
where
    F: FnOnce(tokio::sync::oneshot::Sender<Option<tauri_plugin_dialog::FilePath>>),
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    start(tx);
    rx.await.map_err(|_| {
        "the file dialog closed without returning a choice — please try again".to_string()
    })
}

/// Open the OS file picker and return the chosen file's path, or `None`
/// when the user cancels. The path is handed to `add_attachment` — the
/// file itself is only copied into `attachments/` by that command.
/// Uses tauri-plugin-dialog (see docs/DECISIONS.md). Async: the
/// dialog answers through a callback, so the UI stays responsive
/// while it is open.
#[tauri::command]
pub async fn pick_attachment_file<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = await_dialog(|tx| {
        app.dialog().file().pick_file(move |p| {
            let _ = tx.send(p);
        });
    })
    .await?;
    Ok(picked.and_then(|p| p.as_path().map(|path| path.to_string_lossy().to_string())))
}

/// Copy a file into `attachments/` and link it to the entry. Returns the
/// created attachment (with its relative path, size, and SHA-256).
#[tauri::command]
pub fn add_attachment(
    db: State<'_, Db>,
    entry_id: String,
    source_path: String,
) -> Result<Attachment, String> {
    db.add_attachment_for_entry(
        &entry_id,
        PathBuf::from(source_path).as_path(),
        &paths::attachments_dir(),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_attachments(db: State<'_, Db>, entry_id: String) -> Result<Vec<Attachment>, String> {
    db.attachments_for_journal_entry(&entry_id)
        .map_err(|e| e.to_string())
}

// ------------------------------------------------------- command capture
/// Rewrite the hook state files from the current settings, so the
/// shell hooks see the latest enabled/paused/exclusion state. Called
/// after every settings change (and on app startup, in `lib::run`).
fn sync_collection_state_files(settings: &CollectionSettings) -> Result<(), String> {
    shell_integration::write_collection_state_files(settings, &paths::shell_integration_dir())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_collection_settings(db: State<'_, Db>) -> Result<CollectionSettings, String> {
    db.get_collection_settings().map_err(|e| e.to_string())
}

/// Enable or disable collection. Disabling stops the hooks (via the
/// state file) — it does not delete already-captured commands.
#[tauri::command]
pub fn set_collection_enabled(
    db: State<'_, Db>,
    enabled: bool,
) -> Result<CollectionSettings, String> {
    let settings = db
        .set_collection_enabled(enabled)
        .map_err(|e| e.to_string())?;
    sync_collection_state_files(&settings)?;
    Ok(settings)
}

/// Pause or resume collection. Pausing stops the hooks temporarily;
/// unlike disabling, it is meant to be flipped back on.
#[tauri::command]
pub fn set_collection_paused(
    db: State<'_, Db>,
    paused: bool,
) -> Result<CollectionSettings, String> {
    let settings = db
        .set_collection_paused(paused)
        .map_err(|e| e.to_string())?;
    sync_collection_state_files(&settings)?;
    Ok(settings)
}

/// Replace both exclusion lists (substring patterns for commands,
/// directory prefixes). Validated in the database layer.
#[tauri::command]
pub fn set_collection_exclusions(
    db: State<'_, Db>,
    exclude_commands: Vec<String>,
    exclude_directories: Vec<String>,
) -> Result<CollectionSettings, String> {
    let settings = db
        .set_collection_exclusions(&exclude_commands, &exclude_directories)
        .map_err(|e| e.to_string())?;
    sync_collection_state_files(&settings)?;
    Ok(settings)
}

/// Replace both important lists. The lists are evaluated at
/// ingestion only, so this never changes stars on commands already
/// stored, and the hooks never see them — no state-file rewrite.
#[tauri::command]
pub fn set_important_patterns(
    db: State<'_, Db>,
    important_commands: Vec<String>,
    important_directories: Vec<String>,
) -> Result<CollectionSettings, String> {
    db.set_important_patterns(&important_commands, &important_directories)
        .map_err(|e| e.to_string())
}

/// Replace the ignore list. Display-only — ignored commands are
/// still captured and stored, and the hooks never see this list, so
/// no state-file rewrite is needed (unlike exclusions).
#[tauri::command]
pub fn set_ignore_patterns(
    db: State<'_, Db>,
    ignore_commands: Vec<String>,
) -> Result<CollectionSettings, String> {
    db.set_ignore_patterns(&ignore_commands)
        .map_err(|e| e.to_string())
}

/// Star or unstar one captured command by hand. Returns false when
/// the id does not exist.
#[tauri::command]
pub fn set_command_activity_important(
    db: State<'_, Db>,
    id: String,
    important: bool,
) -> Result<bool, String> {
    db.set_command_activity_important(&id, important)
        .map_err(|e| e.to_string())
}

/// Drain the command queue file into the database. Called on app
/// start and periodically by the frontend; also backing the Activity
/// view's refresh.
#[tauri::command]
pub fn drain_command_queue(db: State<'_, Db>) -> Result<QueueDrainReport, String> {
    db.drain_command_queue(&paths::command_queue_path())
        .map_err(|e| e.to_string())
}

/// How many commands are waiting in the queue file.
#[tauri::command]
pub fn queued_command_count(db: State<'_, Db>) -> Result<i64, String> {
    db.queued_command_count(&paths::command_queue_path())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_command_activity(
    db: State<'_, Db>,
    filters: CommandFilters,
) -> Result<Vec<CommandActivity>, String> {
    db.list_command_activity(&filters)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_command_activity(
    db: State<'_, Db>,
    id: String,
) -> Result<Option<CommandActivity>, String> {
    db.get_command_activity(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_command_activity(db: State<'_, Db>, id: String) -> Result<bool, String> {
    db.delete_command_activity(&id).map_err(|e| e.to_string())
}

/// Delete several captured commands at once (multi-select delete).
/// Returns how many rows were removed.
#[tauri::command]
pub fn delete_command_activity_bulk(db: State<'_, Db>, ids: Vec<String>) -> Result<i64, String> {
    db.delete_command_activity_bulk(&ids)
        .map_err(|e| e.to_string())
}

/// Delete all captured commands, including commands still waiting
/// in the queue file (and any leftover drain files), so nothing
/// reappears on the next drain.
#[tauri::command]
pub fn clear_command_activity(db: State<'_, Db>) -> Result<i64, String> {
    db.clear_command_activity(&paths::command_queue_path())
        .map_err(|e| e.to_string())
}

// ------------------------------------------------------- command links
/// Link captured commands to a journal entry (see
/// `Db::link_commands_to_entry`). Returns how many NEW associations
/// were created; commands already linked to the entry are not
/// errors. Linking to an entry never creates a session link.
#[tauri::command]
pub fn link_commands_to_entry(
    db: State<'_, Db>,
    entry_id: String,
    command_ids: Vec<String>,
) -> Result<i64, String> {
    db.link_commands_to_entry(&entry_id, &command_ids)
        .map_err(|e| e.to_string())
}

/// Link captured commands directly to an experiment session (see
/// `Db::link_commands_to_session`). Returns how many NEW associations
/// were created. A direct session link is independent of any entry
/// link for the same command.
#[tauri::command]
pub fn link_commands_to_session(
    db: State<'_, Db>,
    session_id: String,
    command_ids: Vec<String>,
) -> Result<i64, String> {
    db.link_commands_to_session(&session_id, &command_ids)
        .map_err(|e| e.to_string())
}

/// Create a new experiment session from selected commands (see
/// `Db::create_session_with_commands`): one transaction creates the
/// session (in_progress, no outcome) and links every command
/// directly to it. Returns the created session.
#[tauri::command]
pub fn create_session_with_commands(
    db: State<'_, Db>,
    title: String,
    description: Option<String>,
    command_ids: Vec<String>,
) -> Result<ExperimentSession, String> {
    db.create_session_with_commands(&title, description.as_deref(), &command_ids)
        .map_err(|e| e.to_string())
}

/// Remove one entry↔command association. Returns false when no such
/// association exists. Only the link is removed — the entry and the
/// command are untouched.
#[tauri::command]
pub fn unlink_command_from_entry(
    db: State<'_, Db>,
    entry_id: String,
    command_id: String,
) -> Result<bool, String> {
    db.unlink_command_from_entry(&entry_id, &command_id)
        .map_err(|e| e.to_string())
}

/// Remove one direct session↔command association. Returns false when
/// no such association exists. Only the direct link is removed — the
/// command is untouched, and an inherited link through an entry in
/// this session keeps the command visible in the session view.
#[tauri::command]
pub fn unlink_command_from_session(
    db: State<'_, Db>,
    session_id: String,
    command_id: String,
) -> Result<bool, String> {
    db.unlink_command_from_session(&session_id, &command_id)
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------- command groups
// Retrospective organization of a session's commands (see
// `Db::create_command_group` and friends). Groups never create
// associations and never delete commands.

/// Create a retrospective command group in a session.
#[tauri::command]
pub fn create_command_group(
    db: State<'_, Db>,
    session_id: String,
    title: String,
    description: Option<String>,
) -> Result<CommandGroup, String> {
    db.create_command_group(&session_id, &title, description.as_deref())
        .map_err(|e| e.to_string())
}

/// Rename / re-describe a command group.
#[tauri::command]
pub fn update_command_group(
    db: State<'_, Db>,
    group_id: String,
    title: String,
    description: Option<String>,
) -> Result<CommandGroup, String> {
    db.update_command_group(&group_id, &title, description.as_deref())
        .map_err(|e| e.to_string())
}

/// Delete a command group. Its memberships go with it; the commands
/// themselves are untouched.
#[tauri::command]
pub fn delete_command_group(db: State<'_, Db>, group_id: String) -> Result<bool, String> {
    db.delete_command_group(&group_id)
        .map_err(|e| e.to_string())
}

/// Move commands into a group (one transaction). Returns how many
/// commands were newly placed in the group.
#[tauri::command]
pub fn assign_commands_to_group(
    db: State<'_, Db>,
    group_id: String,
    command_ids: Vec<String>,
) -> Result<i64, String> {
    db.assign_commands_to_group(&group_id, &command_ids)
        .map_err(|e| e.to_string())
}

/// Remove commands from a group. Returns how many memberships were
/// removed. The commands stay associated with the session.
#[tauri::command]
pub fn remove_commands_from_group(
    db: State<'_, Db>,
    group_id: String,
    command_ids: Vec<String>,
) -> Result<i64, String> {
    db.remove_commands_from_group(&group_id, &command_ids)
        .map_err(|e| e.to_string())
}

fn home_dir_or_err() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "could not determine the home directory".to_string())
}

// ---------------------------------------------------------- backup & restore
/// Open the OS save dialog for a new backup and return the chosen
/// destination path, or `None` when the user cancels. The suggested
/// name is date-stamped; the backend refuses to overwrite an
/// existing file, so picking an existing name must be followed by
/// choosing a new one (the native dialog may also ask first).
/// Async: the dialog answers through a callback, so the UI stays
/// responsive while it is open (see `await_dialog`).
#[tauri::command]
pub async fn pick_backup_destination<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let date = crate::db::now_utc();
    let default_name = format!(
        "techjournal-backup-{}.{}",
        &date[..10],
        crate::backup::BACKUP_FILE_EXTENSION
    );
    let picked = await_dialog(|tx| {
        app.dialog()
            .file()
            .set_title("Create TechJournal backup")
            .set_file_name(default_name)
            .set_directory(paths::backups_dir())
            .add_filter(
                "TechJournal backup",
                &[crate::backup::BACKUP_FILE_EXTENSION],
            )
            .save_file(move |p| {
                let _ = tx.send(p);
            });
    })
    .await?;
    Ok(picked.and_then(|p| p.as_path().map(|path| path.to_string_lossy().to_string())))
}

/// Open the OS file picker for an existing backup and return the
/// chosen path, or `None` when the user cancels. Async: see
/// `await_dialog` — the UI stays responsive while the dialog is open.
#[tauri::command]
pub async fn pick_backup_file<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = await_dialog(|tx| {
        app.dialog()
            .file()
            .set_title("Restore TechJournal backup")
            .add_filter(
                "TechJournal backup",
                &[crate::backup::BACKUP_FILE_EXTENSION],
            )
            .pick_file(move |p| {
                let _ = tx.send(p);
            });
    })
    .await?;
    Ok(picked.and_then(|p| p.as_path().map(|path| path.to_string_lossy().to_string())))
}

/// Create a backup archive at `destination` (chosen with
/// `pick_backup_destination`). Refuses when the destination already
/// exists. The archive is verified before success is reported —
/// see `Db::create_backup`.
#[tauri::command]
pub fn create_backup(db: State<'_, Db>, destination: String) -> Result<BackupReport, String> {
    db.create_backup(PathBuf::from(destination).as_path())
        .map_err(|e| e.to_string())
}

/// Read-only preview of a backup file: validates the archive
/// (structure, checksums, sizes) without touching live data, so
/// the UI can show what a restore would install before the user
/// confirms it. Does not open the staged database — the full
/// preflight (integrity, schema version) runs inside
/// `restore_backup`.
#[tauri::command]
pub fn inspect_backup(path: String) -> Result<crate::backup::BackupInfo, String> {
    Db::inspect_backup(PathBuf::from(path).as_path()).map_err(|e| e.to_string())
}

/// Restore a backup, replacing the current data (see
/// `Db::restore_backup`). After a successful restore the shell
/// hook state files are rewritten from the restored collection
/// settings, so the hooks see the restored enabled/paused state
/// even though the app never restarted. A state-file failure is
/// reported as a warning on the report, not as a restore failure
/// — the data itself was already restored and verified.
#[tauri::command]
pub fn restore_backup(db: State<'_, Db>, path: String) -> Result<RestoreReport, String> {
    let report = db
        .restore_backup(PathBuf::from(path).as_path())
        .map_err(|e| e.to_string())?;
    Ok(finish_restore(&db, report))
}

/// Restore a backup with the raw-recovery option (M7): when the
/// current database cannot be backed up normally (typically
/// because it is damaged), the current files are first preserved
/// as a raw, unvalidated recovery copy instead of a validated
/// safety backup. This command is only invoked from the Settings
/// UI after the user has explicitly confirmed that — the default
/// `restore_backup` refuses to proceed without a validated safety
/// backup. See `Db::restore_backup_with_options`.
#[tauri::command]
pub fn restore_backup_with_raw_recovery(
    db: State<'_, Db>,
    path: String,
) -> Result<RestoreReport, String> {
    let report = db
        .restore_backup_with_options(PathBuf::from(path).as_path(), true)
        .map_err(|e| e.to_string())?;
    Ok(finish_restore(&db, report))
}

/// Whether the live database is usable (H1). Only false after a
/// restore failed, its rollback failed, and reopening the on-disk
/// database also failed; `detail` then names the safety backup and
/// what to do next. The frontend checks this on launch and after a
/// failed restore, and shows the unrecovered state instead of
/// letting stale data stand as though it were current.
#[tauri::command]
pub fn database_status(db: State<'_, Db>) -> DatabaseStatus {
    db.database_status()
}

/// Shared tail of both restore commands: rewrite the shell hook
/// state files from the restored collection settings.
fn finish_restore(db: &State<'_, Db>, mut report: RestoreReport) -> RestoreReport {
    match db.get_collection_settings() {
        Ok(settings) => {
            if let Err(e) = sync_collection_state_files(&settings) {
                report.warnings.push(format!(
                    "Restore succeeded, but the shell hook state files could not be rewritten ({e}); they will be rewritten on the next settings change or app restart."
                ));
            }
        }
        Err(e) => {
            report.warnings.push(format!(
                "Restore succeeded, but the restored collection settings could not be read ({e}); the shell hooks may use stale state until the next settings change."
            ));
        }
    }
    report
}

/// Status of every shell integration, for the Settings view.
#[tauri::command]
pub fn list_shell_integrations() -> Result<Vec<ShellIntegrationStatus>, String> {
    let home = home_dir_or_err()?;
    Ok(shell_integration::list_shell_integrations(
        &home,
        &paths::shell_integration_dir(),
    ))
}

/// Install (or re-install, updating the script) one integration.
/// Install does not enable collection — that is a separate setting.
#[tauri::command]
pub fn install_shell_integration(shell: String) -> Result<ShellIntegrationStatus, String> {
    let home = home_dir_or_err()?;
    shell_integration::install_shell_integration(&shell, &home, &paths::shell_integration_dir())
}

/// Uninstall one integration: the rc/profile block and the script
/// are removed; the rest of the user's shell configuration is left
/// untouched.
#[tauri::command]
pub fn uninstall_shell_integration(shell: String) -> Result<ShellIntegrationStatus, String> {
    let home = home_dir_or_err()?;
    shell_integration::uninstall_shell_integration(&shell, &home, &paths::shell_integration_dir())
}

// --------------------------------------------------------------------- seed
/// Development-only helper: seed the iCloud Photos scenario. Refuses to run
/// unless the database is empty (see `seed::seed_icloud_scenario`).
///
/// Compile-time gated to debug builds (`#[cfg(debug_assertions)]`): in
/// release builds this command does not exist at all — it is not
/// registered (see `lib.rs`) and cannot be invoked. The `seed` module
/// itself is likewise debug-only, so no seed code ships in release.
/// See docs/DECISIONS.md, "Seed command restricted to dev builds".
#[cfg(debug_assertions)]
#[tauri::command]
pub fn seed_icloud_scenario(db: State<'_, Db>) -> Result<SeedReport, String> {
    run_seed_icloud_scenario(&db).map_err(|e| e.to_string())
}
