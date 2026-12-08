//! SQLite persistence layer.
//!
//! This module owns *all* database access. The frontend never touches
//! SQLite; it goes through Tauri commands (`commands.rs`), which call
//! these methods. Keeping access behind this one `Db` abstraction is also
//! what will let an encrypted implementation (SQLCipher) replace rusqlite
//! later without touching callers — see docs/ARCHITECTURE.md.
//!
//! Every connection is opened with:
//! * `PRAGMA foreign_keys = ON` — referential integrity is enforced.
//! * `PRAGMA journal_mode = WAL` — readers don't block the writer, and a
//!   crash is less likely to corrupt the database.
//! * `PRAGMA synchronous = NORMAL` — safe with WAL for a single-user app.
//! * `PRAGMA busy_timeout = 5000` — tolerate brief contention.

use crate::models::*;
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
}

pub type Result<T> = std::result::Result<T, DbError>;

/// Current schema version. Bump when a new migration file is added.
pub const CURRENT_SCHEMA_VERSION: i64 = 11;

/// The single embedded migration, applied in order by [`Db::run_migrations`].
const MIGRATION_0001: &str = include_str!("../migrations/0001_initial.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_journal_editor_fields.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_recovery_instructions.sql");
const MIGRATION_0004: &str = include_str!("../migrations/0004_session_outcome.sql");
const MIGRATION_0005: &str = include_str!("../migrations/0005_command_activity.sql");
const MIGRATION_0006: &str = include_str!("../migrations/0006_command_important.sql");
const MIGRATION_0007: &str = include_str!("../migrations/0007_device_raw_identifier.sql");
const MIGRATION_0008: &str = include_str!("../migrations/0008_command_activity_seq.sql");
const MIGRATION_0009: &str = include_str!("../migrations/0009_command_associations.sql");
const MIGRATION_0010: &str = include_str!("../migrations/0010_work_sessions_and_groups.sql");
const MIGRATION_0011: &str = include_str!("../migrations/0011_session_ended_lifecycle.sql");

/// UTC timestamp in ISO-8601 form, e.g. `2026-12-04T20:00:00Z`.
pub fn now_utc() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// A fresh random UUID (v4) as a string.
pub fn new_uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn opt_json(v: &Option<serde_json::Value>) -> Option<String> {
    v.as_ref().map(|j| j.to_string())
}

fn parse_opt_json(s: Option<String>) -> rusqlite::Result<Option<serde_json::Value>> {
    match s {
        None => Ok(None),
        Some(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e))),
    }
}

// ---------------------------------------------------------------- row mapping
fn row_device(row: &Row) -> rusqlite::Result<Device> {
    Ok(Device {
        id: row.get(0)?,
        nickname: row.get(1)?,
        platform: row.get(2)?,
        os_version: row.get(3)?,
        hardware_info: parse_opt_json(row.get(4)?)?,
        device_identifier: row.get(5)?,
        raw_identifier: row.get(6)?,
        first_observed_at: row.get(7)?,
        last_observed_at: row.get(8)?,
        status: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

fn row_journal_entry(row: &Row) -> rusqlite::Result<JournalEntry> {
    // Column order matches JOURNAL_ENTRY_COLUMNS (below) exactly.
    let file_paths_text: Option<String> = row.get(9)?;
    let file_paths = match file_paths_text {
        None => None,
        Some(text) => Some(
            serde_json::from_str(&text)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?,
        ),
    };
    Ok(JournalEntry {
        id: row.get(0)?,
        device_id: row.get(1)?,
        title: row.get(2)?,
        entry_type: row.get(3)?,
        description: row.get(4)?,
        reason: row.get(5)?,
        procedure: row.get(6)?,
        outcome: row.get(7)?,
        commands: row.get(8)?,
        file_paths,
        session_id: row.get(10)?,
        source: row.get(11)?,
        status: row.get(12)?,
        occurred_at: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        // Appended at the end of JOURNAL_ENTRY_COLUMNS (index 16) so the
        // 0001/0002 column order — and every index above — stays untouched.
        recovery_instructions: row.get(16)?,
    })
}

/// SELECT list for journal entries. Every query that maps through
/// [`row_journal_entry`] MUST use this exact list, in this order.
const JOURNAL_ENTRY_COLUMNS: &str = "id, device_id, title, entry_type, description, reason, \
    procedure, outcome, commands, file_paths, session_id, source, status, occurred_at, \
    created_at, updated_at, recovery_instructions";

/// Same list, qualified with the `e` table alias, for queries that join
/// other tables (FTS search, filtered list).
const JOURNAL_ENTRY_COLUMNS_E: &str = "e.id, e.device_id, e.title, e.entry_type, e.description, \
    e.reason, e.procedure, e.outcome, e.commands, e.file_paths, e.session_id, e.source, \
    e.status, e.occurred_at, e.created_at, e.updated_at, e.recovery_instructions";

/// Does a device with this id exist? Used to turn a would-be raw
/// SQLite foreign-key failure into a readable validation error.
fn device_exists(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn
        .query_row("SELECT 1 FROM devices WHERE id = ?1", params![id], |_| {
            Ok(())
        })
        .optional()?
        .is_some())
}

/// Does an experiment session with this id exist? See [`device_exists`].
fn session_exists(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM experiment_sessions WHERE id = ?1",
            params![id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Reject an unknown device id with the same readable error the
/// session-update path already uses, before any database write.
fn check_device_exists(conn: &Connection, device_id: &str) -> Result<()> {
    if device_exists(conn, device_id)? {
        Ok(())
    } else {
        Err(DbError::InvalidInput(format!(
            "unknown device '{device_id}'"
        )))
    }
}

/// Reject an unknown session id, mirroring [`check_device_exists`].
fn check_session_exists(conn: &Connection, session_id: &str) -> Result<()> {
    if session_exists(conn, session_id)? {
        Ok(())
    } else {
        Err(DbError::InvalidInput(format!(
            "unknown session '{session_id}'"
        )))
    }
}

/// Validate a journal entry's type against the six standard ids.
pub fn validate_entry_type(entry_type: &str) -> Result<()> {
    if ENTRY_TYPES.contains(&entry_type) {
        Ok(())
    } else {
        Err(DbError::InvalidInput(format!(
            "invalid entry_type '{entry_type}'; expected one of: {}",
            ENTRY_TYPES.join(", ")
        )))
    }
}

/// Validate a journal entry's status.
pub fn validate_entry_status(status: &str) -> Result<()> {
    if ENTRY_STATUSES.contains(&status) {
        Ok(())
    } else {
        Err(DbError::InvalidInput(format!(
            "invalid status '{status}'; expected one of: {}",
            ENTRY_STATUSES.join(", ")
        )))
    }
}

/// Validate a journal entry title: non-empty after trimming.
pub fn validate_entry_title(title: &str) -> Result<()> {
    if title.trim().is_empty() {
        Err(DbError::InvalidInput("title must not be empty".to_string()))
    } else {
        Ok(())
    }
}

/// Validate an experiment session title: non-empty after trimming.
pub fn validate_session_title(title: &str) -> Result<()> {
    if title.trim().is_empty() {
        Err(DbError::InvalidInput(
            "session title must not be empty".to_string(),
        ))
    } else {
        Ok(())
    }
}

/// Validate an experiment session status against the four lifecycle ids.
pub fn validate_session_status(status: &str) -> Result<()> {
    if SESSION_STATUSES.contains(&status) {
        Ok(())
    } else {
        Err(DbError::InvalidInput(format!(
            "invalid session status '{status}'; expected one of: {}",
            SESSION_STATUSES.join(", ")
        )))
    }
}

/// Validate the fields an experiment session is created with: the title
/// always, the status when one is given (None means "default to
/// in_progress"). Performs no database access, so it runs before any
/// insert is attempted and returns a human-readable error instead of a
/// raw SQLite CHECK failure.
///
/// Written for reuse by the future session-update operation: an update
/// validates only the fields it sets, so it can call
/// `validate_session_title` / `validate_session_status` on the fields
/// present in its patch, while creation uses this combined helper.
pub fn validate_session_input(title: &str, status: Option<&str>) -> Result<()> {
    validate_session_title(title)?;
    if let Some(status) = status {
        validate_session_status(status)?;
    }
    Ok(())
}

/// Validate the fields a journal-entry patch sets. Unset fields are
/// untouched, so only present fields are checked. Shared by the plain
/// update and the update-with-tags path so both reject bad input
/// identically, before any database work.
fn validate_journal_entry_patch(patch: &UpdateJournalEntry) -> Result<()> {
    if let Some(title) = &patch.title {
        validate_entry_title(title)?;
    }
    if let Some(entry_type) = &patch.entry_type {
        validate_entry_type(entry_type)?;
    }
    if let Some(status) = &patch.status {
        validate_entry_status(status)?;
    }
    Ok(())
}

/// SELECT list for experiment sessions. Every query that maps through
/// [`row_session`] MUST use this exact list, in this order.
const SESSION_COLUMNS: &str = "id, device_id, title, objective, description, status, \
    started_at, completed_at, outcome, created_at, updated_at";

fn row_session(row: &Row) -> rusqlite::Result<ExperimentSession> {
    Ok(ExperimentSession {
        id: row.get(0)?,
        device_id: row.get(1)?,
        title: row.get(2)?,
        objective: row.get(3)?,
        description: row.get(4)?,
        status: row.get(5)?,
        started_at: row.get(6)?,
        completed_at: row.get(7)?,
        // `outcome` is migration 0004, appended before created_at so
        // the 0001 column order — and every index above — stays untouched.
        outcome: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn row_change(row: &Row) -> rusqlite::Result<ChangeRecord> {
    Ok(ChangeRecord {
        id: row.get(0)?,
        device_id: row.get(1)?,
        session_id: row.get(2)?,
        journal_entry_id: row.get(3)?,
        target: row.get(4)?,
        action: row.get(5)?,
        outcome: row.get(6)?,
        disposition: row.get(7)?,
        command: row.get(8)?,
        before_state: row.get(9)?,
        after_state: row.get(10)?,
        undo_instructions: row.get(11)?,
        occurred_at: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn row_configuration(row: &Row) -> rusqlite::Result<Configuration> {
    let value_text: String = row.get(5)?;
    Ok(Configuration {
        id: row.get(0)?,
        device_id: row.get(1)?,
        source_change_id: row.get(2)?,
        name: row.get(3)?,
        category: row.get(4)?,
        value: serde_json::from_str(&value_text)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?,
        status: row.get(6)?,
        verification_status: row.get(7)?,
        verified_at: row.get(8)?,
        effective_from: row.get(9)?,
        effective_until: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn row_software(row: &Row) -> rusqlite::Result<Software> {
    Ok(Software {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        purpose: row.get(3)?,
        official_website: row.get(4)?,
        why_useful: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn row_installation(row: &Row) -> rusqlite::Result<SoftwareInstallation> {
    Ok(SoftwareInstallation {
        id: row.get(0)?,
        software_id: row.get(1)?,
        device_id: row.get(2)?,
        version: row.get(3)?,
        status: row.get(4)?,
        installed_at: row.get(5)?,
        removed_at: row.get(6)?,
        last_verified_at: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn row_knowledge_item(row: &Row) -> rusqlite::Result<KnowledgeItem> {
    Ok(KnowledgeItem {
        id: row.get(0)?,
        kind: row.get(1)?,
        title: row.get(2)?,
        content: row.get(3)?,
        platform: row.get(4)?,
        source_url: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn row_attachment(row: &Row) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: row.get(0)?,
        original_filename: row.get(1)?,
        relative_path: row.get(2)?,
        mime_type: row.get(3)?,
        size_bytes: row.get(4)?,
        sha256: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn row_tag(row: &Row) -> rusqlite::Result<Tag> {
    Ok(Tag {
        id: row.get(0)?,
        name: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
    })
}

fn row_relationship(row: &Row) -> rusqlite::Result<EntryRelationship> {
    Ok(EntryRelationship {
        id: row.get(0)?,
        from_entry_id: row.get(1)?,
        to_entry_id: row.get(2)?,
        relationship_type: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

// ------------------------------------------------- command activity
// Terminal command capture (Phase 1). The hooks never write to this
// database: they append JSON lines to the queue file and
// [`Db::drain_command_queue`] ingests them. See docs/DECISIONS.md,
// "Command capture". The `&self` methods live in `impl Db` below;
// these are the module-level pieces they use.

/// Max lines the queue file may hold. The drain drops the oldest
/// lines past this cap and reports how many it dropped, so a runaway
/// queue cannot grow without bound — and the loss is visible, not
/// silent.
pub const MAX_QUEUE_LINES: usize = 5000;

/// Max exclusion patterns of each kind. A cap keeps the state file
/// the hooks source on every command small.
pub const MAX_EXCLUSION_PATTERNS: usize = 100;

const SETTING_COLLECTION_ENABLED: &str = "collection.enabled";
const SETTING_COLLECTION_PAUSED: &str = "collection.paused";
const SETTING_EXCLUDE_COMMANDS: &str = "collection.exclude_commands";
const SETTING_EXCLUDE_DIRECTORIES: &str = "collection.exclude_directories";
const SETTING_IMPORTANT_COMMANDS: &str = "collection.important_commands";
const SETTING_IMPORTANT_DIRECTORIES: &str = "collection.important_directories";
/// Display-only ignore patterns (see [`command_matches_ignore`]).
/// Stored like the other pattern lists, but never delivered to the
/// shell hooks — ignored commands are still captured, so the hooks
/// have nothing to enforce.
const SETTING_IGNORE_COMMANDS: &str = "collection.ignore_commands";

/// SELECT list for command activity. Every query that maps through
/// [`row_command_activity`] MUST use this exact list, in this order.
const COMMAND_ACTIVITY_COLUMNS: &str = "id, device_id, device_identifier, command_text, \
    occurred_at, duration_ms, working_directory, shell, shell_version, exit_code, status, \
    terminal_session_id, source, important, seq, created_at, updated_at";

/// Same list, qualified with the `c` table alias, for queries that
/// join `command_activity` (aliased `c`) to another table — the
/// junction tables also have a `created_at` column, so the bare list
/// is ambiguous there. Keep in the same order as
/// [`COMMAND_ACTIVITY_COLUMNS`]; `row_command_activity` reads by
/// position, so the two lists must select the same columns in the
/// same order.
const COMMAND_ACTIVITY_COLUMNS_C: &str = "c.id, c.device_id, c.device_identifier, c.command_text, \
    c.occurred_at, c.duration_ms, c.working_directory, c.shell, c.shell_version, c.exit_code, c.status, \
    c.terminal_session_id, c.source, c.important, c.seq, c.created_at, c.updated_at";

fn row_command_activity(row: &Row) -> rusqlite::Result<CommandActivity> {
    Ok(CommandActivity {
        id: row.get(0)?,
        device_id: row.get(1)?,
        device_identifier: row.get(2)?,
        command_text: row.get(3)?,
        occurred_at: row.get(4)?,
        duration_ms: row.get(5)?,
        working_directory: row.get(6)?,
        shell: row.get(7)?,
        shell_version: row.get(8)?,
        exit_code: row.get(9)?,
        status: row.get(10)?,
        terminal_session_id: row.get(11)?,
        source: row.get(12)?,
        important: row.get(13)?,
        seq: row.get(14)?,
        created_at: row.get(15)?,
        updated_at: row.get(16)?,
    })
}

/// Validate one queued command before it is stored. Pure (no
/// database access), so the drain can reject a bad line without
/// touching the database. Returns a human-readable error.
pub fn validate_queued_command(q: &QueuedCommand) -> Result<()> {
    if uuid::Uuid::parse_str(&q.id).is_err() {
        return Err(DbError::InvalidInput(format!(
            "invalid command id '{}': not a UUID",
            q.id
        )));
    }
    if q.command_text.trim().is_empty() {
        return Err(DbError::InvalidInput(
            "command_text must not be empty".to_string(),
        ));
    }
    // No length cap: command text is stored in full (see DECISIONS.md,
    // "Command Capture & Session Workflow Improvements"). SQLite TEXT
    // has no practical limit here, and a truncated command would be
    // misleading — the full text is the record.
    if !COMMAND_SHELLS.contains(&q.shell.as_str()) {
        return Err(DbError::InvalidInput(format!(
            "invalid shell '{}'; expected one of: {}",
            q.shell,
            COMMAND_SHELLS.join(", ")
        )));
    }
    if !COMMAND_STATUSES.contains(&q.status.as_str()) {
        return Err(DbError::InvalidInput(format!(
            "invalid status '{}'; expected one of: {}",
            q.status,
            COMMAND_STATUSES.join(", ")
        )));
    }
    if q.source.trim().is_empty() {
        return Err(DbError::InvalidInput(
            "source must not be empty".to_string(),
        ));
    }
    if chrono::DateTime::parse_from_rfc3339(&q.occurred_at).is_err() {
        return Err(DbError::InvalidInput(format!(
            "invalid occurred_at '{}': expected ISO-8601 UTC",
            q.occurred_at
        )));
    }
    if let Some(ms) = q.duration_ms {
        if ms < 0 {
            return Err(DbError::InvalidInput(
                "duration_ms must not be negative".to_string(),
            ));
        }
    }
    // A failed command cannot have exit code 0; anything else is
    // left to the hook (an unknown status with an exit code is fine
    // — the hook reports what the shell gave it).
    if q.status == "failed" && q.exit_code == Some(0) {
        return Err(DbError::InvalidInput(
            "a failed command cannot have exit code 0".to_string(),
        ));
    }
    Ok(())
}

/// Validate exclusion patterns: non-empty, bounded length and count.
/// Patterns are substring matches (commands) and prefixes
/// (directories) — not regexes — so there is nothing to compile and
/// no pattern can break matching.
pub fn validate_exclusion_patterns(patterns: &[String]) -> Result<()> {
    if patterns.len() > MAX_EXCLUSION_PATTERNS {
        return Err(DbError::InvalidInput(format!(
            "at most {MAX_EXCLUSION_PATTERNS} exclusion patterns"
        )));
    }
    for p in patterns {
        if p.trim().is_empty() {
            return Err(DbError::InvalidInput(
                "exclusion patterns must not be empty".to_string(),
            ));
        }
        if p.chars().count() > 500 {
            return Err(DbError::InvalidInput(
                "exclusion patterns must be at most 500 characters".to_string(),
            ));
        }
    }
    Ok(())
}

/// Files in `dir` left by an interrupted drain: `commands.drain-*.jsonl`.
/// A missing or unreadable directory is no leftovers, not an error.
fn leftover_drain_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("commands.drain-") && name.ends_with(".jsonl") {
            out.push(entry.path());
        }
    }
    out
}

/// A unique name for a rotated queue file: process id plus a
/// nanosecond timestamp, so two processes rotating at once never
/// collide.
fn drain_file_name() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("commands.drain-{}-{nanos}.jsonl", std::process::id())
}

/// Non-empty lines in `bytes` (blank and whitespace-only lines
/// ignored). Byte-based, so it never corrupts or miscounts on
/// non-UTF-8 content.
fn count_non_empty_lines(bytes: &[u8]) -> i64 {
    bytes
        .split(|&b| b == b'\n')
        .filter(|l| !l.iter().all(|b| b.is_ascii_whitespace()))
        .count() as i64
}

/// Lines still waiting to be ingested: the live queue file plus any
/// leftover drain files. A partial line counts as one. A missing
/// file counts as zero.
fn count_pending_lines(queue_path: &Path) -> i64 {
    let mut count = match std::fs::read(queue_path) {
        Ok(b) => count_non_empty_lines(&b),
        Err(_) => 0,
    };
    let dir = queue_path.parent().unwrap_or_else(|| Path::new("."));
    for file in leftover_drain_files(dir) {
        if let Ok(b) = std::fs::read(&file) {
            count += count_non_empty_lines(&b);
        }
    }
    count
}

/// Resolve a reported device identifier to a registered device row,
/// comparing canonical (lowercase, no trailing `.local`) forms, so a
/// hook reporting `MacBook.local` matches a device registered as
/// `macbook`. Fetches all devices (a handful of rows) and compares in
/// Rust, because the normalisation is not a plain SQL equality. When
/// two rows normalise to the same identifier (two physical machines
/// sharing a hostname), the oldest registration wins — the stable
/// device UUID design in docs/DECISIONS.md is the long-term fix for
/// that case.
fn resolve_device_id(conn: &Connection, identifier: &str) -> Result<Option<String>> {
    let wanted = crate::device_detect::normalize_device_identifier(identifier);
    let mut stmt = conn
        .prepare("SELECT id, device_identifier FROM devices ORDER BY created_at ASC, rowid ASC")?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    for row in rows {
        let (id, stored) = row?;
        let stored = stored.unwrap_or_default();
        if crate::device_detect::normalize_device_identifier(&stored) == wanted {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// Normalise a validated RFC3339 timestamp to UTC `Z` form, so a
/// line with a numeric offset (`+02:00`) sorts with the `Z`
/// timestamps the hooks emit. Validation has already proven it
/// parses, so an unparseable value is passed through unchanged
/// (defensive only — the drain validates first).
fn normalize_occurred_at(occurred_at: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(occurred_at) {
        Ok(dt) => dt
            .with_timezone(&chrono::Utc)
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string(),
        Err(_) => occurred_at.to_string(),
    }
}

fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, value, now_utc()],
    )?;
    Ok(())
}

fn setting_bool(conn: &Connection, key: &str, default: bool) -> Result<bool> {
    match get_setting(conn, key)? {
        None => Ok(default),
        Some(v) => serde_json::from_str(&v)
            .map_err(|_| DbError::InvalidInput(format!("stored setting '{key}' is not a boolean"))),
    }
}

fn setting_string_list(conn: &Connection, key: &str) -> Result<Vec<String>> {
    match get_setting(conn, key)? {
        None => Ok(Vec::new()),
        Some(v) => serde_json::from_str(&v).map_err(|_| {
            DbError::InvalidInput(format!("stored setting '{key}' is not a string list"))
        }),
    }
}

/// Read the collection settings from a connection (or transaction).
/// Used by `Db::get_collection_settings` and by the atomic
/// `Db::update_collection_settings`, which reads and writes under
/// one lock inside one transaction (M5).
fn get_collection_settings_conn(conn: &Connection) -> Result<CollectionSettings> {
    Ok(CollectionSettings {
        enabled: setting_bool(conn, SETTING_COLLECTION_ENABLED, false)?,
        paused: setting_bool(conn, SETTING_COLLECTION_PAUSED, false)?,
        exclude_commands: setting_string_list(conn, SETTING_EXCLUDE_COMMANDS)?,
        exclude_directories: setting_string_list(conn, SETTING_EXCLUDE_DIRECTORIES)?,
        important_commands: setting_string_list(conn, SETTING_IMPORTANT_COMMANDS)?,
        important_directories: setting_string_list(conn, SETTING_IMPORTANT_DIRECTORIES)?,
        ignore_commands: setting_string_list(conn, SETTING_IGNORE_COMMANDS)?,
    })
}

fn store_collection_settings(conn: &Connection, settings: &CollectionSettings) -> Result<()> {
    set_setting(
        conn,
        SETTING_COLLECTION_ENABLED,
        &serde_json::to_string(&settings.enabled)?,
    )?;
    set_setting(
        conn,
        SETTING_COLLECTION_PAUSED,
        &serde_json::to_string(&settings.paused)?,
    )?;
    set_setting(
        conn,
        SETTING_EXCLUDE_COMMANDS,
        &serde_json::to_string(&settings.exclude_commands)?,
    )?;
    set_setting(
        conn,
        SETTING_EXCLUDE_DIRECTORIES,
        &serde_json::to_string(&settings.exclude_directories)?,
    )?;
    set_setting(
        conn,
        SETTING_IMPORTANT_COMMANDS,
        &serde_json::to_string(&settings.important_commands)?,
    )?;
    set_setting(
        conn,
        SETTING_IMPORTANT_DIRECTORIES,
        &serde_json::to_string(&settings.important_directories)?,
    )?;
    set_setting(
        conn,
        SETTING_IGNORE_COMMANDS,
        &serde_json::to_string(&settings.ignore_commands)?,
    )?;
    Ok(())
}

/// What storing one queued command produced. A duplicate id is not
/// an error: the same line can be drained twice (e.g. after a crash
/// between insert and truncation), and it must not create a second
/// row.
enum IngestOutcome {
    Inserted,
    Duplicate,
}

/// Whether working directory `dir` is inside (or exactly) the
/// directory `pattern` — the one directory-matching rule for the
/// whole app (M7): `dir == pattern`, or `dir` starts with `pattern`
/// plus a path separator. A trailing `/` on the pattern is ignored
/// (except the root pattern `/`, which matches every absolute path).
/// The sibling-prefix trap is exactly what the boundary prevents:
/// `/Users/example/secret` must not match
/// `/Users/example/secret-project`. Both `/` and `\` count as
/// separators, so Windows paths from the PowerShell hook are judged
/// the same way that hook judged them; POSIX shells only ever see
/// `/` (a backslash in a POSIX directory name is a pathological
/// edge case, not a separator). Case-sensitive everywhere (M4) —
/// the same rule the hooks and the Activity preview use.
pub fn matches_directory_pattern(dir: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    let pat = pattern.strip_suffix('/').unwrap_or(pattern);
    if pat.is_empty() {
        // The pattern was exactly "/": root matches every absolute path.
        return dir.starts_with('/');
    }
    if dir == pat {
        return true;
    }
    dir.starts_with(&format!("{pat}/")) || dir.starts_with(&format!("{pat}\\"))
}

/// Whether a queued command matches the important lists, with
/// substring/prefix semantics as the exclusion checks in the hooks.
/// Pure, so it is easy to test and to reuse. Evaluated once, at
/// ingestion — changing the lists later never changes stars on
/// commands already stored.
pub fn command_matches_important(
    q: &QueuedCommand,
    important_commands: &[String],
    important_directories: &[String],
) -> bool {
    if important_commands
        .iter()
        .any(|p| q.command_text.contains(p.as_str()))
    {
        return true;
    }
    if let Some(dir) = &q.working_directory {
        if important_directories
            .iter()
            .any(|p| matches_directory_pattern(dir, p))
        {
            return true;
        }
    }
    false
}

/// Split a command (or pattern) into tokens for token-prefix
/// matching. Tokens are separated by ASCII whitespace; a single- or
/// double-quoted segment is one token with the quotes removed, and
/// an unmatched quote runs to the end of the input. Backslashes are
/// kept literally, and a leading `sudo` or environment assignment
/// is NOT stripped — the tokenizer is deliberately naive (see
/// `docs/COMMAND_CAPTURE.md`, "Ignore list"): `sudo passwd` does
/// not match the pattern `passwd`, and a pattern only ever matches
/// the first command in a pipeline or `&&` chain. Pure, so it is
/// easy to test; the frontend mirrors it in `src/lib/commandTokens.ts`.
pub fn tokenize_command(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    for ch in text.chars() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch == '\'' || ch == '"' {
                    quote = Some(ch);
                    in_token = true;
                } else if ch.is_ascii_whitespace() {
                    if in_token {
                        tokens.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                } else {
                    current.push(ch);
                    in_token = true;
                }
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

/// Whether a command matches one ignore pattern under token-prefix
/// matching: the pattern's tokens must match the beginning of the
/// command's tokens, token for token, case-sensitively. Arguments
/// after the matched prefix do not affect the match, and token
/// boundaries are respected — `git fetch` matches `git fetch
/// origin` but not `git pull` or `git fetch-all`, and `ls` matches
/// `ls -la` but not `gls`. An empty pattern (no tokens) never
/// matches. This is deliberately different from the block list's
/// substring matching (see `docs/COMMAND_CAPTURE.md`, "Pattern
/// matching semantics"): substring `ls` would also hide `gls` and
/// `false`.
pub fn matches_token_prefix(command_text: &str, pattern: &str) -> bool {
    let pattern_tokens = tokenize_command(pattern);
    if pattern_tokens.is_empty() {
        return false;
    }
    let command_tokens = tokenize_command(command_text);
    if command_tokens.len() < pattern_tokens.len() {
        return false;
    }
    command_tokens
        .iter()
        .zip(pattern_tokens.iter())
        .all(|(c, p)| c == p)
}

/// Whether a command is hidden by any ignore pattern. Pure, so it
/// is easy to test and to reuse. Evaluated at read time, in
/// `list_command_activity` — changing the list takes effect on the
/// next list load, and ignored commands stay stored.
pub fn command_matches_ignore(command_text: &str, ignore_commands: &[String]) -> bool {
    ignore_commands
        .iter()
        .any(|p| matches_token_prefix(command_text, p))
}

/// Validate ignore patterns: non-empty, bounded length and count.
/// Same limits as the exclusion lists (see
/// [`validate_exclusion_patterns`]).
pub fn validate_ignore_patterns(patterns: &[String]) -> Result<()> {
    if patterns.len() > MAX_EXCLUSION_PATTERNS {
        return Err(DbError::InvalidInput(format!(
            "at most {MAX_EXCLUSION_PATTERNS} ignore patterns"
        )));
    }
    for p in patterns {
        if p.trim().is_empty() {
            return Err(DbError::InvalidInput(
                "ignore patterns must not be empty".to_string(),
            ));
        }
        if p.chars().count() > 500 {
            return Err(DbError::InvalidInput(
                "ignore patterns must be at most 500 characters".to_string(),
            ));
        }
    }
    Ok(())
}

/// Store one validated queued command. Resolves
/// `device_identifier` to a device row when one is registered under
/// that identifier; otherwise the command is stored with a NULL
/// `device_id` and its raw identifier kept. Must be called with the
/// line already validated — `INSERT OR IGNORE` would otherwise
/// swallow CHECK failures as well as PK conflicts, so validation
/// happens in [`validate_queued_command`] first.
///
/// `important_*` are the lists in force for this drain; a command
/// matching them is starred on insert, and later list changes never
/// touch it.
fn ingest_queued_command_conn(
    conn: &Connection,
    q: &QueuedCommand,
    important_commands: &[String],
    important_directories: &[String],
    next_seq: &mut i64,
) -> Result<IngestOutcome> {
    // Resolve the reported identifier against registered devices by
    // canonical form, so `MacBook.local` from a hook matches a device
    // registered as `macbook`. The raw identifier is still stored on
    // the row for troubleshooting.
    let device_id: Option<String> = match &q.device_identifier {
        Some(identifier) => resolve_device_id(conn, identifier)?,
        None => None,
    };
    let now = now_utc();
    let important = command_matches_important(q, important_commands, important_directories);
    // Store the timestamp normalised to UTC `Z`, so an offset
    // timestamp sorts with the `Z` timestamps the hooks emit.
    let occurred_at = normalize_occurred_at(&q.occurred_at);
    // Monotonic insertion sequence (migration 0008): the caller
    // seeds `next_seq` from `MAX(seq)` once per drain transaction
    // and this function advances it only when a row is actually
    // inserted — duplicates keep the seq of the row already stored.
    let seq = *next_seq;
    let rows = conn.execute(
        "INSERT OR IGNORE INTO command_activity
            (id, device_id, device_identifier, command_text, occurred_at, duration_ms,
             working_directory, shell, shell_version, exit_code, status,
             terminal_session_id, source, important, seq, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            q.id,
            device_id,
            q.device_identifier,
            q.command_text,
            occurred_at,
            q.duration_ms,
            q.working_directory,
            q.shell,
            q.shell_version,
            q.exit_code,
            q.status,
            q.terminal_session_id,
            q.source,
            important,
            seq,
            now,
            now,
        ],
    )?;
    Ok(if rows == 1 {
        *next_seq += 1;
        // Automatic work sessions: if this command's device has an
        // active session whose period covers the command's
        // occurred_at, link it to that session. Only on a fresh
        // insert — a duplicate was already associated (or not) when
        // it was first ingested. Runs inside the drain transaction,
        // so a session close in the same transaction is serialized
        // with this lookup: the link is a pure function of stored
        // timestamps (see DECISIONS.md).
        if let Some(device_id) = &device_id {
            auto_associate_command(conn, &q.id, device_id, &occurred_at, &now)?;
        }
        IngestOutcome::Inserted
    } else {
        IngestOutcome::Duplicate
    })
}

// ------------------------------------------------------------------ Db struct
/// Test-only fault-injection points for restore installation
/// (M2). There is no production UI or Tauri command that sets
/// these — the only caller is `Db::set_install_fault`, used by the
/// backup/restore integration tests to force an install failure
/// after installation has partially progressed. The fault fires on
/// every `install_staged_backup` call (including the rollback
/// reinstall) until cleared, so a test can exercise both the
/// rollback path and the rollback-failure path. Deliberately
/// *not* `#[cfg(test)]`: integration tests build the library
/// without `cfg(test)`, so a test-gated hook would be invisible to
/// them; the hook is inert unless a test arms it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallFault {
    /// Fail after the attachment tree has been swapped, before the
    /// queue is installed.
    AfterAttachments,
    /// Fail after the queue has been installed, before the database
    /// is installed.
    AfterQueue,
    /// Fail after the database file has been installed, before the
    /// install reports success.
    AfterDatabase,
}

pub struct Db {
    conn: Mutex<Connection>,
    /// Filesystem path of the live database file. Needed by backup
    /// and restore: the data directory (attachments, queue, backups)
    /// is derived from it, and restore reopens this exact path.
    /// Stored once at open; the database never moves while the app
    /// runs.
    db_path: PathBuf,
    /// Serialises drain (and clear) operations within this process.
    /// Cross-process safety does not depend on this lock: queue
    /// rotation is an atomic rename and ingestion is idempotent
    /// (`INSERT OR IGNORE`), so two processes draining at once can
    /// only duplicate work, never lose lines. Lock order is always
    /// `drain_lock` first, then `conn` — never the reverse.
    drain_lock: Mutex<()>,
    /// Armed install fault for tests (see [`InstallFault`]):
    /// the fault plus whether it is sticky. A one-shot fault
    /// fires on the next install only — the restore clears it
    /// before the rollback reinstall, so the rollback can succeed
    /// — while a sticky fault fires on every install, including
    /// the rollback, so the rollback-failure path can be exercised.
    install_fault: Mutex<Option<(InstallFault, bool)>>,
    /// Set when a restore failed AND its rollback AND the
    /// best-effort recovery of the live database all failed (H1).
    /// The app is then in an explicitly unrecovered state: the
    /// connection slot holds a dummy in-memory database, and
    /// ordinary database operations must not proceed silently
    /// against it. The stored string is the human-readable
    /// description surfaced by [`Db::database_status`].
    unrecovered: Mutex<Option<String>>,
}

impl Db {
    /// Open (creating if needed) the database at `path`, creating parent
    /// directories, enabling pragmas, and running pending migrations.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        // Owner-only permissions: the database holds command text,
        // which can contain secrets. Best-effort — the 0700 data
        // directory is the primary protection.
        let _ = crate::paths::restrict_file_permissions(path);
        let db = Db {
            conn: Mutex::new(conn),
            db_path: path.to_path_buf(),
            drain_lock: Mutex::new(()),
            install_fault: Mutex::new(None),
            unrecovered: Mutex::new(None),
        };
        db.run_migrations()?;
        Ok(db)
    }

    /// Arm (or clear) the test-only install fault (M2), firing
    /// once: the restore clears a one-shot fault before its
    /// rollback reinstall, so the rollback can succeed. No Tauri
    /// command or UI exposes this; it exists so the integration
    /// tests can force restore-install failures.
    pub fn set_install_fault(&self, fault: Option<InstallFault>) {
        *self
            .install_fault
            .lock()
            .expect("install_fault mutex poisoned") = fault.map(|f| (f, false));
    }

    /// Arm (or clear) the test-only install fault (M2) as sticky:
    /// it fires on every install, including the rollback
    /// reinstall, so a test can force the rollback itself to fail
    /// (the H1 path). No Tauri command or UI exposes this.
    pub fn set_install_fault_sticky(&self, fault: Option<InstallFault>) {
        *self
            .install_fault
            .lock()
            .expect("install_fault mutex poisoned") = fault.map(|f| (f, true));
    }

    /// The state of the live database connection (H1). `usable` is
    /// false only after a restore failed, its rollback failed, and
    /// reopening the on-disk database also failed — in that state
    /// `detail` names the safety backup and what to do, and
    /// ordinary database operations are refused (see
    /// [`Db::ensure_usable`]).
    pub fn database_status(&self) -> DatabaseStatus {
        match self
            .unrecovered
            .lock()
            .expect("unrecovered mutex poisoned")
            .as_ref()
        {
            Some(detail) => DatabaseStatus {
                usable: false,
                detail: Some(detail.clone()),
            },
            None => DatabaseStatus {
                usable: true,
                detail: None,
            },
        }
    }

    /// Refuse database work while the app is in the unrecovered
    /// state (H1). Writes go through [`Db::in_transaction`] and
    /// the named entry points below, so they are all gated here.
    /// Reads through direct `conn` locks are not gated — they can
    /// still return empty results from the dummy in-memory database
    /// until the app is restarted — but the frontend surfaces the
    /// unrecovered banner (see `database_status`), so the state is
    /// explicit rather than silent, and no write can land in the
    /// dummy and vanish on restart.
    fn ensure_usable(&self) -> Result<()> {
        if let Some(detail) = self
            .unrecovered
            .lock()
            .expect("unrecovered mutex poisoned")
            .as_ref()
        {
            return Err(DbError::InvalidInput(format!(
                "the database is in an unrecovered state and ordinary operations are refused: {detail}"
            )));
        }
        Ok(())
    }

    /// Hand-rolled migration runner. A `schema_migrations` table records
    /// each applied version; migrations are applied in order, inside a
    /// transaction, and re-running is a no-op (idempotent).
    ///
    /// We deliberately do not use a migration crate: one table and one
    /// `include_str!` per migration is the entire mechanism, and it keeps
    /// the dependency list minimal. When a new migration is added, append
    /// its SQL constant, extend the list below, and bump
    /// `CURRENT_SCHEMA_VERSION`.
    pub fn run_migrations(&self) -> Result<()> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        Self::run_migrations_conn(&mut conn)
    }

    /// Migration runner on a caller-held connection. Split out of
    /// [`Db::run_migrations`] so restore can run the same migrations
    /// on a freshly opened connection while it already holds the
    /// `Db` lock (calling `run_migrations` there would deadlock).
    fn run_migrations_conn(conn: &mut Connection) -> Result<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version    INTEGER PRIMARY KEY,
                applied_at TEXT NOT NULL
            );",
        )?;
        let applied: Vec<i64> = {
            let mut stmt =
                conn.prepare("SELECT version FROM schema_migrations ORDER BY version")?;
            let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        let migrations: &[(i64, &str)] = &[
            (1, MIGRATION_0001),
            (2, MIGRATION_0002),
            (3, MIGRATION_0003),
            (4, MIGRATION_0004),
            (5, MIGRATION_0005),
            (6, MIGRATION_0006),
            (7, MIGRATION_0007),
            (8, MIGRATION_0008),
            (9, MIGRATION_0009),
            (10, MIGRATION_0010),
            (11, MIGRATION_0011),
        ];
        for (version, sql) in migrations {
            if applied.contains(version) {
                continue;
            }
            // Foreign-key enforcement is disabled for the duration of
            // each migration transaction and restored afterwards.
            // SQLite cannot toggle it inside a transaction, and
            // migration 0011 recreates `experiment_sessions`: with
            // FKs on, DROP TABLE would first delete the session rows,
            // cascading into the association/group/period tables and
            // nulling entry and change links. Migrations never rely
            // on FK enforcement to fail — they only add schema and
            // backfill from existing rows — so disabling it here
            // changes nothing for migrations 0001–0010, and the
            // restore path still verifies foreign keys on the
            // installed database afterwards (see
            // `check_live_integrity`). The restore is in a `let`
            // binding, not a `?` early-return, so FKs are turned
            // back on even when the migration itself fails.
            conn.pragma_update(None, "foreign_keys", "OFF")?;
            let result = (|| -> Result<()> {
                let tx = conn.transaction()?;
                tx.execute_batch(sql)?;
                tx.execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                    params![version, now_utc()],
                )?;
                tx.commit()?;
                Ok(())
            })();
            conn.pragma_update(None, "foreign_keys", "ON")?;
            result?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> Result<i64> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let v: i64 = conn.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |r| r.get(0),
        )?;
        Ok(v)
    }

    /// Raw pragma probe used by tests (journal_mode / foreign_keys).
    pub fn pragma_string(&self, pragma: &str) -> Result<String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let v: String = conn.query_row(&format!("PRAGMA {pragma}"), [], |r| r.get(0))?;
        Ok(v)
    }

    pub fn pragma_int(&self, pragma: &str) -> Result<i64> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let v: i64 = conn.query_row(&format!("PRAGMA {pragma}"), [], |r| r.get(0))?;
        Ok(v)
    }

    /// Run `f` inside a single transaction on the underlying connection.
    /// Used by the seed routine so a multi-record scenario is atomic.
    pub fn in_transaction<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&rusqlite::Transaction) -> Result<T>,
    {
        // All mutations funnel through here: refuse them while the
        // app is in the unrecovered state (H1).
        self.ensure_usable()?;
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    // ------------------------------------------------------------ devices
    pub fn create_device(&self, input: &NewDevice) -> Result<Device> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        insert_device(&conn, input)
    }

    pub fn get_device(&self, id: &str) -> Result<Option<Device>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT id, nickname, platform, os_version, hardware_info, device_identifier,
                    raw_identifier, first_observed_at, last_observed_at, status, created_at, updated_at
             FROM devices WHERE id = ?1",
            params![id],
            row_device,
        )
        .optional()
        .map_err(DbError::from)
    }

    pub fn list_devices(&self) -> Result<Vec<Device>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, nickname, platform, os_version, hardware_info, device_identifier,
                    raw_identifier, first_observed_at, last_observed_at, status, created_at, updated_at
             FROM devices ORDER BY nickname",
        )?;
        let rows = stmt.query_map([], row_device)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn update_device(&self, id: &str, patch: &UpdateDevice) -> Result<Device> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut sets: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(v) = &patch.nickname {
            sets.push("nickname = ?".into());
            values.push(v.clone().into());
        }
        if let Some(v) = &patch.platform {
            sets.push("platform = ?".into());
            values.push(v.clone().into());
        }
        if let Some(v) = &patch.os_version {
            sets.push("os_version = ?".into());
            values.push(v.clone().into());
        }
        if let Some(v) = &patch.hardware_info {
            sets.push("hardware_info = ?".into());
            values.push(v.to_string().into());
        }
        if let Some(v) = &patch.device_identifier {
            sets.push("device_identifier = ?".into());
            values.push(v.clone().into());
        }
        if let Some(v) = &patch.raw_identifier {
            sets.push("raw_identifier = ?".into());
            values.push(v.clone().into());
        }
        if let Some(v) = &patch.first_observed_at {
            sets.push("first_observed_at = ?".into());
            values.push(v.clone().into());
        }
        if let Some(v) = &patch.last_observed_at {
            sets.push("last_observed_at = ?".into());
            values.push(v.clone().into());
        }
        if let Some(v) = &patch.status {
            sets.push("status = ?".into());
            values.push(v.clone().into());
        }
        if sets.is_empty() {
            return self
                .get_device(id)?
                .ok_or_else(|| DbError::NotFound(format!("device {id}")));
        }
        sets.push("updated_at = ?".into());
        values.push(now_utc().into());
        let sql = format!("UPDATE devices SET {} WHERE id = ?", sets.join(", "));
        values.push(id.to_string().into());
        let params_refs: Vec<&dyn rusqlite::types::ToSql> = values
            .iter()
            .map(|v| v as &dyn rusqlite::types::ToSql)
            .collect();
        let changed = conn.execute(&sql, params_refs.as_slice())?;
        if changed == 0 {
            return Err(DbError::NotFound(format!("device {id}")));
        }
        drop(conn);
        self.get_device(id)?
            .ok_or_else(|| DbError::NotFound(format!("device {id}")))
    }

    /// Delete a device. Dependent journal entries / sessions / changes /
    /// configurations keep existing with `device_id` set to NULL by the
    /// schema's `ON DELETE SET NULL`; installations are removed by CASCADE.
    pub fn delete_device(&self, id: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn.execute("DELETE FROM devices WHERE id = ?1", params![id])? > 0)
    }

    // ------------------------------------------------------- journal entries
    pub fn create_journal_entry(&self, input: &NewJournalEntry) -> Result<JournalEntry> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        insert_journal_entry(&conn, input)
    }

    pub fn get_journal_entry(&self, id: &str) -> Result<Option<JournalEntry>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Self::get_journal_entry_conn(&conn, id)
    }

    pub fn list_journal_entries(&self) -> Result<Vec<JournalEntry>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(&format!(
            "SELECT {JOURNAL_ENTRY_COLUMNS} FROM journal_entries \
             ORDER BY COALESCE(occurred_at, created_at) DESC"
        ))?;
        let rows = stmt.query_map([], row_journal_entry)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Filtered journal list. Every filter is optional; an absent (or
    /// empty) filter does not restrict. `query` uses the same safe FTS
    /// tokeniser as [`Db::search_journal_entries`]; an empty query means
    /// no full-text filter. Dates compare against
    /// `COALESCE(occurred_at, created_at)`, i.e. the date the list is
    /// sorted by. Results are newest first.
    pub fn list_journal_entries_filtered(
        &self,
        filters: &EntryFilters,
    ) -> Result<Vec<JournalEntry>> {
        let fts = filters
            .query
            .as_deref()
            .map(fts_query)
            .filter(|s| !s.is_empty());
        let mut sql = format!("SELECT {JOURNAL_ENTRY_COLUMNS_E} FROM journal_entries e");
        let mut wheres: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(fts) = fts {
            sql.push_str(" JOIN journal_entries_fts f ON f.rowid = e.rowid");
            wheres.push("f.journal_entries_fts MATCH ?".to_string());
            values.push(fts.into());
        }
        let tag = filters.tag.as_deref().filter(|t| !t.trim().is_empty());
        if let Some(tag) = tag {
            sql.push_str(
                " JOIN journal_entry_tags jt ON jt.journal_entry_id = e.id \
                 JOIN tags t ON t.id = jt.tag_id",
            );
            wheres.push("t.name = ? COLLATE NOCASE".to_string());
            values.push(tag.trim().to_string().into());
        }
        let eq = |wheres: &mut Vec<String>,
                  values: &mut Vec<rusqlite::types::Value>,
                  col: &str,
                  v: &Option<String>| {
            if let Some(v) = v.as_deref().filter(|s| !s.is_empty()) {
                wheres.push(format!("e.{col} = ?"));
                values.push(v.to_string().into());
            }
        };
        eq(&mut wheres, &mut values, "device_id", &filters.device_id);
        eq(&mut wheres, &mut values, "entry_type", &filters.entry_type);
        eq(&mut wheres, &mut values, "status", &filters.status);
        if let Some(from) = filters.date_from.as_deref().filter(|s| !s.is_empty()) {
            wheres.push("COALESCE(e.occurred_at, e.created_at) >= ?".to_string());
            values.push(from.to_string().into());
        }
        if let Some(to) = filters.date_to.as_deref().filter(|s| !s.is_empty()) {
            wheres.push("COALESCE(e.occurred_at, e.created_at) <= ?".to_string());
            values.push(to.to_string().into());
        }
        if !wheres.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&wheres.join(" AND "));
        }
        sql.push_str(" ORDER BY COALESCE(e.occurred_at, e.created_at) DESC");
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(&sql)?;
        let params_refs: Vec<&dyn rusqlite::types::ToSql> = values
            .iter()
            .map(|v| v as &dyn rusqlite::types::ToSql)
            .collect();
        let rows = stmt.query_map(params_refs.as_slice(), row_journal_entry)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Full detail for one entry: the entry itself, its tags, the linked
    /// experiment session (if any), its attachments, and related entries
    /// in both directions (relationships this entry starts, and ones
    /// that point at it), resolved to titles.
    pub fn get_journal_entry_detail(&self, id: &str) -> Result<Option<JournalEntryDetail>> {
        let entry = match self.get_journal_entry(id)? {
            None => return Ok(None),
            Some(e) => e,
        };
        let tags = self.tags_for_journal_entry(id)?;
        let session = match &entry.session_id {
            Some(session_id) => self.get_experiment_session(session_id)?,
            None => None,
        };
        let attachments = self.attachments_for_journal_entry(id)?;
        let mut related: Vec<RelatedEntry> = Vec::new();
        for rel in self.relationships_from(id)? {
            if let Some(other) = self.get_journal_entry(&rel.to_entry_id)? {
                related.push(RelatedEntry {
                    entry_id: other.id,
                    title: other.title,
                    relationship_type: rel.relationship_type,
                    direction: "from".to_string(),
                });
            }
        }
        for rel in self.relationships_to(id)? {
            if let Some(other) = self.get_journal_entry(&rel.from_entry_id)? {
                related.push(RelatedEntry {
                    entry_id: other.id,
                    title: other.title,
                    relationship_type: rel.relationship_type,
                    direction: "to".to_string(),
                });
            }
        }
        related.sort_by(|a, b| a.title.cmp(&b.title));
        let commands = self.commands_for_journal_entry(id)?;
        Ok(Some(JournalEntryDetail {
            entry,
            tags,
            session,
            attachments,
            related,
            commands,
        }))
    }

    /// Create an entry and link its tags in the same transaction, so a
    /// failure can never leave an entry with half its tags.
    pub fn create_journal_entry_with_tags(
        &self,
        input: &NewJournalEntry,
        tags: &[String],
    ) -> Result<JournalEntry> {
        // Validation happens in insert_journal_entry; this wrapper only
        // adds the atomic tag linking.
        self.in_transaction(|tx| {
            let entry = insert_journal_entry(tx, input)?;
            link_tags_tx(tx, &entry.id, tags)?;
            Ok(entry)
        })
    }

    /// Update an entry; when `tags` is `Some`, the entry's tag links are
    /// replaced wholesale. The entry update and the tag replacement run
    /// in ONE transaction: either both commit or both roll back. (An
    /// earlier version updated the entry first and replaced tags in a
    /// separate transaction, so a tag failure could leave the entry
    /// update committed; see docs/DECISIONS.md.)
    /// `None` leaves the existing tags untouched.
    pub fn update_journal_entry_with_tags(
        &self,
        id: &str,
        patch: &UpdateJournalEntry,
        tags: Option<&[String]>,
    ) -> Result<JournalEntry> {
        validate_journal_entry_patch(patch)?;
        self.in_transaction(|tx| {
            let updated = Self::update_journal_entry_tx(tx, id, patch)?;
            if let Some(tags) = tags {
                tx.execute(
                    "DELETE FROM journal_entry_tags WHERE journal_entry_id = ?1",
                    params![id],
                )?;
                link_tags_tx(tx, id, tags)?;
            }
            Ok(updated)
        })
    }

    pub fn update_journal_entry(
        &self,
        id: &str,
        patch: &UpdateJournalEntry,
    ) -> Result<JournalEntry> {
        validate_journal_entry_patch(patch)?;
        self.in_transaction(|tx| Self::update_journal_entry_tx(tx, id, patch))
    }

    /// Read one journal entry on a caller-owned connection, so code
    /// already inside a transaction can re-read without taking the
    /// database mutex a second time.
    fn get_journal_entry_conn(conn: &Connection, id: &str) -> Result<Option<JournalEntry>> {
        conn.query_row(
            &format!("SELECT {JOURNAL_ENTRY_COLUMNS} FROM journal_entries WHERE id = ?1"),
            params![id],
            row_journal_entry,
        )
        .optional()
        .map_err(DbError::from)
    }

    /// Apply a journal-entry patch on a caller-owned connection (a
    /// transaction, in practice). The caller owns the transaction, so the
    /// entry update can commit or roll back together with other work in
    /// the same transaction — see `update_journal_entry_with_tags`.
    /// Validation is the caller's job (`validate_journal_entry_patch`).
    fn update_journal_entry_tx(
        conn: &Connection,
        id: &str,
        patch: &UpdateJournalEntry,
    ) -> Result<JournalEntry> {
        // A bogus device/session id must be a readable validation
        // error, not a raw SQLite foreign-key failure — same wording
        // as the session-update path. A value discarded by its clear
        // flag is NOT validated: the clear wins, so the bogus value
        // is never written (see the `clear_*` handling below).
        if !patch.clear_device_id {
            if let Some(device_id) = &patch.device_id {
                check_device_exists(conn, device_id)?;
            }
        }
        if !patch.clear_session_id {
            if let Some(session_id) = &patch.session_id {
                check_session_exists(conn, session_id)?;
            }
        }
        let mut sets: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        let push = |sets: &mut Vec<String>,
                    values: &mut Vec<rusqlite::types::Value>,
                    col: &str,
                    v: &String| {
            sets.push(format!("{col} = ?"));
            values.push(v.clone().into());
        };
        // device_id / session_id are the two nullable links a patch must
        // be able to CLEAR: None means "unchanged", so clearing needs
        // the explicit clear_* flag (see UpdateJournalEntry docs).
        if patch.clear_device_id {
            sets.push("device_id = NULL".into());
        } else if let Some(v) = &patch.device_id {
            push(&mut sets, &mut values, "device_id", v);
        }
        if patch.clear_session_id {
            sets.push("session_id = NULL".into());
        } else if let Some(v) = &patch.session_id {
            push(&mut sets, &mut values, "session_id", v);
        }
        if let Some(v) = &patch.title {
            push(&mut sets, &mut values, "title", v);
        }
        if let Some(v) = &patch.entry_type {
            push(&mut sets, &mut values, "entry_type", v);
        }
        if let Some(v) = &patch.description {
            push(&mut sets, &mut values, "description", v);
        }
        if let Some(v) = &patch.reason {
            push(&mut sets, &mut values, "reason", v);
        }
        if let Some(v) = &patch.procedure {
            push(&mut sets, &mut values, "procedure", v);
        }
        if let Some(v) = &patch.outcome {
            push(&mut sets, &mut values, "outcome", v);
        }
        if let Some(v) = &patch.recovery_instructions {
            push(&mut sets, &mut values, "recovery_instructions", v);
        }
        if let Some(v) = &patch.commands {
            push(&mut sets, &mut values, "commands", v);
        }
        if let Some(paths) = &patch.file_paths {
            let json = serde_json::to_string(paths).map_err(DbError::Json)?;
            sets.push("file_paths = ?".into());
            values.push(json.into());
        }
        if let Some(v) = &patch.source {
            push(&mut sets, &mut values, "source", v);
        }
        if let Some(v) = &patch.status {
            push(&mut sets, &mut values, "status", v);
        }
        if let Some(v) = &patch.occurred_at {
            push(&mut sets, &mut values, "occurred_at", v);
        }
        if sets.is_empty() {
            return Self::get_journal_entry_conn(conn, id)?
                .ok_or_else(|| DbError::NotFound(format!("journal entry {id}")));
        }
        sets.push("updated_at = ?".into());
        values.push(now_utc().into());
        let sql = format!(
            "UPDATE journal_entries SET {} WHERE id = ?",
            sets.join(", ")
        );
        values.push(id.to_string().into());
        let params_refs: Vec<&dyn rusqlite::types::ToSql> = values
            .iter()
            .map(|v| v as &dyn rusqlite::types::ToSql)
            .collect();
        let changed = conn.execute(&sql, params_refs.as_slice())?;
        if changed == 0 {
            return Err(DbError::NotFound(format!("journal entry {id}")));
        }
        Self::get_journal_entry_conn(conn, id)?
            .ok_or_else(|| DbError::NotFound(format!("journal entry {id}")))
    }

    pub fn delete_journal_entry(&self, id: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn.execute("DELETE FROM journal_entries WHERE id = ?1", params![id])? > 0)
    }

    // ------------------------------------------------------------ FTS search
    /// Full-text search over journal entries. The query is tokenised into
    /// plain words (anything that is not a letter/digit/underscore is a
    /// separator) and the words are AND-ed as quoted phrases, so user input
    /// can never break FTS5 query syntax or inject operators.
    pub fn search_journal_entries(&self, query: &str) -> Result<Vec<JournalEntry>> {
        let fts = fts_query(query);
        if fts.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(&format!(
            "SELECT {JOURNAL_ENTRY_COLUMNS_E}
             FROM journal_entries e
             JOIN journal_entries_fts f ON f.rowid = e.rowid
             WHERE f.journal_entries_fts MATCH ?1
             ORDER BY rank"
        ))?;
        let rows = stmt.query_map(params![fts], row_journal_entry)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn search_knowledge_items(&self, query: &str) -> Result<Vec<KnowledgeItem>> {
        let fts = fts_query(query);
        if fts.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT k.id, k.kind, k.title, k.content, k.platform, k.source_url, k.created_at, k.updated_at
             FROM knowledge_items k
             JOIN knowledge_items_fts f ON f.rowid = k.rowid
             WHERE f.knowledge_items_fts MATCH ?1
             ORDER BY rank",
        )?;
        let rows = stmt.query_map(params![fts], row_knowledge_item)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // --------------------------------------------------- experiment sessions
    pub fn create_experiment_session(
        &self,
        input: &NewExperimentSession,
    ) -> Result<ExperimentSession> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        // One active session per device (see DECISIONS.md). A
        // session created with an explicit ended status, or with
        // no device, is never active, so it needs no check. The
        // mutex is held for the whole call, so the check and the
        // insert are atomic with respect to other Db calls.
        let status = input.status.clone().unwrap_or_else(|| "in_progress".into());
        if status == "in_progress" {
            if let Some(device_id) = &input.device_id {
                ensure_no_active_session_for_device(&conn, device_id, None)?;
            }
        }
        insert_session(&conn, input)
    }

    pub fn get_experiment_session(&self, id: &str) -> Result<Option<ExperimentSession>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Self::get_experiment_session_conn(&conn, id)
    }

    /// Start a session on a device, immediately: if that device
    /// already has an active (`in_progress`) session, return it
    /// (`created = false`) instead of creating a duplicate; otherwise
    /// create a new `in_progress` session (`created = true`) with the
    /// given title and `started_at` now. A blank title becomes
    /// "Untitled session" — the user fills in a real title later as
    /// part of the retrospective. `device_id` may be `None` (no
    /// registered current device): the session is created without a
    /// primary device and never auto-associates until one is set.
    /// The lookup and the insert run under the single Db mutex, so
    /// two concurrent starts cannot create duplicates. Device
    /// resolution itself (hostname -> registered device) is the
    /// caller's job — see `commands::resolve_current_device` — so
    /// starting a session never registers or invents a device.
    pub fn start_session(
        &self,
        device_id: Option<String>,
        title: &str,
    ) -> Result<StartSessionResult> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let existing = match &device_id {
            Some(d) => Self::active_session_for_device_conn(&conn, d)?,
            // No registered device: the device-less scope is one
            // scope — return the active device-less session instead
            // of stacking up untitled duplicates.
            None => conn
                .query_row(
                    &format!(
                        "SELECT {SESSION_COLUMNS} FROM experiment_sessions \
                         WHERE device_id IS NULL AND status = 'in_progress' \
                         ORDER BY started_at ASC LIMIT 1"
                    ),
                    [],
                    row_session,
                )
                .optional()
                .map_err(DbError::from)?,
        };
        if let Some(existing) = existing {
            return Ok(StartSessionResult {
                session: existing,
                created: false,
            });
        }
        let title = {
            let t = title.trim();
            if t.is_empty() {
                "Untitled session".to_string()
            } else {
                t.to_string()
            }
        };
        let session = insert_session(
            &conn,
            &NewExperimentSession {
                device_id,
                title,
                objective: None,
                description: None,
                status: Some("in_progress".to_string()),
                started_at: None,
                completed_at: None,
                outcome: None,
            },
        )?;
        Ok(StartSessionResult {
            session,
            created: true,
        })
    }

    /// The active (`in_progress`) session for a device, if any.
    /// Public wrapper around [`active_session_for_device_conn`] for
    /// callers (and tests) that do not already hold the connection.
    pub fn active_session_for_device(&self, device_id: &str) -> Result<Option<ExperimentSession>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Self::active_session_for_device_conn(&conn, device_id)
    }

    /// The active (`in_progress`) session for a device, if any.
    /// Oldest start wins if the data is somehow inconsistent —
    /// there should never be two, since creation and updates
    /// enforce one active session per device.
    fn active_session_for_device_conn(
        conn: &Connection,
        device_id: &str,
    ) -> Result<Option<ExperimentSession>> {
        conn.query_row(
            &format!(
                "SELECT {SESSION_COLUMNS} FROM experiment_sessions \
                 WHERE device_id = ?1 AND status = 'in_progress' \
                 ORDER BY started_at ASC LIMIT 1"
            ),
            params![device_id],
            row_session,
        )
        .optional()
        .map_err(DbError::from)
    }

    /// Read one session on a caller-owned connection, so code already
    /// inside a transaction can re-read without taking the database
    /// mutex a second time.
    fn get_experiment_session_conn(
        conn: &Connection,
        id: &str,
    ) -> Result<Option<ExperimentSession>> {
        conn.query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM experiment_sessions WHERE id = ?1"),
            params![id],
            row_session,
        )
        .optional()
        .map_err(DbError::from)
    }

    /// Default list order: in-progress sessions first (the ones still
    /// needing attention), then most recently updated — closed sessions
    /// sink below active work instead of interleaving with it.
    pub fn list_experiment_sessions(&self) -> Result<Vec<ExperimentSession>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS} FROM experiment_sessions \
             ORDER BY CASE WHEN status = 'in_progress' THEN 0 ELSE 1 END, updated_at DESC"
        ))?;
        let rows = stmt.query_map([], row_session)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Full detail for one session: the session itself plus its
    /// entries in timeline order (see
    /// [`Db::list_journal_entries_for_session`]).
    pub fn get_experiment_session_detail(
        &self,
        id: &str,
    ) -> Result<Option<ExperimentSessionDetail>> {
        let session = match self.get_experiment_session(id)? {
            None => return Ok(None),
            Some(s) => s,
        };
        let entries = self.list_journal_entries_for_session(id)?;
        let entry_count = entries.len() as i64;
        let commands = self.commands_for_session(id)?;
        let groups = self.list_command_groups(id)?;
        Ok(Some(ExperimentSessionDetail {
            session,
            entries,
            entry_count,
            commands,
            groups,
        }))
    }

    /// Update a session. Only the fields present in the patch are
    /// validated and changed; `None` leaves a field untouched, with
    /// the lifecycle exceptions in `UpdateExperimentSession`'s docs.
    /// A patch that changes nothing and triggers no lifecycle
    /// transition is a no-op: the current row is returned without
    /// rewriting it or bumping `updated_at`. A `clear_*` flag wins
    /// over a supplied value for the same field, and a value
    /// discarded by its clear flag is not validated.
    ///
    /// Lifecycle rules, applied from the session's *current* status
    /// (not from whatever the caller assumes it is). There are only
    /// two statuses (migration 0011): `in_progress` and `ended`.
    /// Ending (`in_progress` -> `ended`) only stamps `completed_at`
    /// to now and closes the open active period — it requires no
    /// title, description, or retrospective, and it never touches
    /// the outcome: the retrospective is content, not a verdict,
    /// so ending with no outcome supplied leaves whatever text is
    /// already there. Reopening (`ended` -> `in_progress`) clears
    /// `completed_at` and opens a fresh active period, and likewise
    /// preserves the retrospective. There is no terminal-to-terminal
    /// rule any more (there is only one ended status), and no
    /// outcome is ever cleared implicitly. With no status change,
    /// `completed_at` and `started_at` are untouched. Entry
    /// statuses are never touched here: a session's lifecycle and
    /// its entries' editorial states are independent (see
    /// docs/DECISIONS.md).
    pub fn update_experiment_session(
        &self,
        id: &str,
        patch: &UpdateExperimentSession,
    ) -> Result<ExperimentSession> {
        if let Some(title) = &patch.title {
            validate_session_title(title)?;
        }
        if let Some(status) = &patch.status {
            validate_session_status(status)?;
        }
        // A bogus device id must be a readable validation error, not a
        // raw SQLite foreign-key failure. (Checked before the
        // transaction: the device lookup takes the mutex itself.) A
        // value discarded by `clear_device_id` is NOT validated: the
        // clear wins, so the bogus value is never written.
        if !patch.clear_device_id {
            if let Some(device_id) = &patch.device_id {
                if self.get_device(device_id)?.is_none() {
                    return Err(DbError::InvalidInput(format!(
                        "unknown device '{device_id}'"
                    )));
                }
            }
        }
        self.in_transaction(|tx| {
            let current = Self::get_experiment_session_conn(tx, id)?
                .ok_or_else(|| DbError::NotFound(format!("experiment session {id}")))?;
            let now = now_utc();
            let new_status = patch
                .status
                .clone()
                .unwrap_or_else(|| current.status.clone());
            let closing = current.status == "in_progress" && new_status != "in_progress";
            let reopening = current.status != "in_progress" && new_status == "in_progress";
            let completed_at = if closing {
                Some(now.clone())
            } else if reopening {
                None
            } else {
                current.completed_at.clone()
            };
            // Outcome (the retrospective text): `clear_outcome` wins
            // over a supplied value (the supplied value is discarded,
            // not validated or stored); otherwise an explicitly
            // supplied (non-empty) value wins, an empty string
            // clears it, and with neither the current text is kept.
            // Nothing here clears it implicitly: ending a session
            // does not require a retrospective and does not erase
            // one, and reopening preserves it (migration 0011).
            let outcome = if patch.clear_outcome {
                None
            } else {
                match &patch.outcome {
                    Some(s) if !s.trim().is_empty() => Some(s.clone()),
                    Some(_) => None,
                    None => current.outcome.clone(),
                }
            };
            let title = patch.title.clone().unwrap_or_else(|| current.title.clone());
            let objective = match &patch.objective {
                Some(s) => {
                    if s.trim().is_empty() {
                        None
                    } else {
                        Some(s.clone())
                    }
                }
                None => current.objective.clone(),
            };
            let description = match &patch.description {
                Some(s) => {
                    if s.trim().is_empty() {
                        None
                    } else {
                        Some(s.clone())
                    }
                }
                None => current.description.clone(),
            };
            let device_id = if patch.clear_device_id {
                None
            } else {
                patch
                    .device_id
                    .clone()
                    .or_else(|| current.device_id.clone())
            };
            // One active session per device (see DECISIONS.md): a
            // session that ends up `in_progress` with a device must
            // not collide with another active session on that
            // device. This covers reopening (ended -> in_progress)
            // and moving an in_progress session to a device that
            // already has one. The session itself is excluded.
            if new_status == "in_progress" {
                if let Some(d) = &device_id {
                    ensure_no_active_session_for_device(tx, d, Some(id))?;
                }
            }
            // A patch that changes nothing — and triggers no lifecycle
            // transition — is a no-op: return the current row without
            // rewriting it or bumping `updated_at`. This covers the
            // empty patch, a status set to its current value, and
            // redundant clears (e.g. clearing an already-NULL device).
            // A real change or transition (end / reopen) still
            // rewrites the row below.
            if title == current.title
                && objective == current.objective
                && description == current.description
                && device_id == current.device_id
                && new_status == current.status
                && completed_at == current.completed_at
                && outcome == current.outcome
            {
                return Ok(current);
            }
            tx.execute(
                "UPDATE experiment_sessions
                 SET device_id = ?1, title = ?2, objective = ?3, description = ?4,
                     status = ?5, completed_at = ?6, outcome = ?7, updated_at = ?8
                 WHERE id = ?9",
                params![
                    device_id,
                    title,
                    objective,
                    description,
                    new_status,
                    completed_at,
                    outcome,
                    now,
                    id,
                ],
            )?;
            // Active periods follow the lifecycle, in the same
            // transaction as the status change: ending ends the open
            // period at the same instant `completed_at` is stamped
            // (so a command captured just before the end but drained
            // after it still associates — its occurred_at is before
            // the period end), and reopening opens a fresh period
            // (so commands captured during the ended gap, drained
            // after the reopen, do not associate — their occurred_at
            // falls in no open period).
            if closing {
                close_active_periods(tx, id, &now)?;
            } else if reopening {
                open_active_period(tx, id, &now)?;
            }
            Self::get_experiment_session_conn(tx, id)?
                .ok_or_else(|| DbError::NotFound(format!("experiment session {id}")))
        })
    }

    /// Delete a session. Its journal entries are preserved: the schema
    /// gives `journal_entries.session_id` (and
    /// `change_records.session_id`) `ON DELETE SET NULL`, so deleting
    /// the session only unlinks them. Nothing else is cascade-deleted.
    pub fn delete_experiment_session(&self, id: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn.execute("DELETE FROM experiment_sessions WHERE id = ?1", params![id])? > 0)
    }

    /// The session timeline: every entry linked to this session,
    /// oldest first by when it happened (`occurred_at`, falling back
    /// to `created_at`), then by creation time, then by id — so
    /// entries with identical timestamps still come back in a
    /// deterministic order. Drafts and archived entries are included;
    /// their statuses are on the rows for the UI to show. No device
    /// filter is applied: a session may hold entries from different
    /// devices, and each entry keeps its own device association.
    pub fn list_journal_entries_for_session(&self, session_id: &str) -> Result<Vec<JournalEntry>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(&format!(
            "SELECT {JOURNAL_ENTRY_COLUMNS} FROM journal_entries \
             WHERE session_id = ?1 \
             ORDER BY COALESCE(occurred_at, created_at) ASC, created_at ASC, id ASC"
        ))?;
        let rows = stmt.query_map(params![session_id], row_journal_entry)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Journal-entry counts per session, for the Experiments list.
    /// Sessions with no entries are absent; callers treat a missing
    /// session as 0.
    pub fn session_entry_counts(&self) -> Result<Vec<SessionEntryCount>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT session_id, COUNT(*) FROM journal_entries \
             WHERE session_id IS NOT NULL GROUP BY session_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SessionEntryCount {
                session_id: r.get(0)?,
                entry_count: r.get(1)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Link an existing entry to a session — the explicit
    /// reassignment operation. If the entry already belongs to a
    /// different session, this still performs the move, but only
    /// because the caller asked for it by name: the UI confirms
    /// with the user first (naming the other session), and the
    /// backend never moves an entry as a side effect of another
    /// operation. Linking the entry to the session it already has
    /// is a no-op (no rewrite, no `updated_at` bump), so duplicate
    /// associations cannot arise. Nothing about the entry — content,
    /// publication status, device — is changed.
    pub fn link_entry_to_session(&self, entry_id: &str, session_id: &str) -> Result<JournalEntry> {
        let entry = self
            .get_journal_entry(entry_id)?
            .ok_or_else(|| DbError::NotFound(format!("journal entry {entry_id}")))?;
        if self.get_experiment_session(session_id)?.is_none() {
            return Err(DbError::NotFound(format!(
                "experiment session {session_id}"
            )));
        }
        if entry.session_id.as_deref() == Some(session_id) {
            return Ok(entry);
        }
        self.update_journal_entry(
            entry_id,
            &UpdateJournalEntry {
                session_id: Some(session_id.to_string()),
                ..Default::default()
            },
        )
    }

    /// Remove an entry from its session without deleting it. The
    /// entry keeps its content, publication status, and device; only
    /// `session_id` is cleared. Unlinking an already-standalone
    /// entry is a no-op.
    pub fn unlink_entry_from_session(&self, entry_id: &str) -> Result<JournalEntry> {
        let entry = self
            .get_journal_entry(entry_id)?
            .ok_or_else(|| DbError::NotFound(format!("journal entry {entry_id}")))?;
        if entry.session_id.is_none() {
            return Ok(entry);
        }
        self.update_journal_entry(
            entry_id,
            &UpdateJournalEntry {
                clear_session_id: true,
                ..Default::default()
            },
        )
    }

    pub fn list_changes_for_session(&self, session_id: &str) -> Result<Vec<ChangeRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, device_id, session_id, journal_entry_id, target, action, outcome, disposition,
                    command, before_state, after_state, undo_instructions, occurred_at, created_at, updated_at
             FROM change_records WHERE session_id = ?1 ORDER BY COALESCE(occurred_at, created_at)",
        )?;
        let rows = stmt.query_map(params![session_id], row_change)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // ---------------------------------------------------------- change records
    pub fn create_change_record(&self, input: &NewChangeRecord) -> Result<ChangeRecord> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        insert_change(&conn, input)
    }

    pub fn get_change_record(&self, id: &str) -> Result<Option<ChangeRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT id, device_id, session_id, journal_entry_id, target, action, outcome, disposition,
                    command, before_state, after_state, undo_instructions, occurred_at, created_at, updated_at
             FROM change_records WHERE id = ?1",
            params![id],
            row_change,
        )
        .optional()
        .map_err(DbError::from)
    }

    /// Change only the disposition of a change record. The outcome is
    /// deliberately NOT touched here: a succeeded change that is later
    /// reverted keeps `outcome = 'succeeded'`.
    pub fn update_change_disposition(&self, id: &str, disposition: &str) -> Result<ChangeRecord> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let changed = conn.execute(
            "UPDATE change_records SET disposition = ?1, updated_at = ?2 WHERE id = ?3",
            params![disposition, now_utc(), id],
        )?;
        if changed == 0 {
            return Err(DbError::NotFound(format!("change record {id}")));
        }
        drop(conn);
        self.get_change_record(id)?
            .ok_or_else(|| DbError::NotFound(format!("change record {id}")))
    }

    // ---------------------------------------------------------- configurations
    pub fn create_configuration(&self, input: &NewConfiguration) -> Result<Configuration> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        insert_configuration(&conn, input)
    }

    pub fn get_configuration(&self, id: &str) -> Result<Option<Configuration>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT id, device_id, source_change_id, name, category, value, status, verification_status,
                    verified_at, effective_from, effective_until, created_at, updated_at
             FROM configurations WHERE id = ?1",
            params![id],
            row_configuration,
        )
        .optional()
        .map_err(DbError::from)
    }

    pub fn list_configurations_for_device(&self, device_id: &str) -> Result<Vec<Configuration>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, device_id, source_change_id, name, category, value, status, verification_status,
                    verified_at, effective_from, effective_until, created_at, updated_at
             FROM configurations WHERE device_id = ?1 ORDER BY name, created_at",
        )?;
        let rows = stmt.query_map(params![device_id], row_configuration)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Supersede a configuration: insert the replacement row and mark the
    /// old row `superseded` with `effective_until` set — in one
    /// transaction. The old row's `value` is never modified.
    pub fn supersede_configuration(
        &self,
        old_id: &str,
        replacement: &NewConfiguration,
    ) -> Result<Configuration> {
        self.in_transaction(|tx| {
            let now = now_utc();
            let changed = tx.execute(
                "UPDATE configurations SET status = 'superseded', effective_until = ?1, updated_at = ?1 WHERE id = ?2",
                params![now, old_id],
            )?;
            if changed == 0 {
                return Err(DbError::NotFound(format!("configuration {old_id}")));
            }
            insert_configuration(tx, replacement)
        })
    }

    // ---------------------------------------------------------------- software
    pub fn create_software(&self, input: &NewSoftware) -> Result<Software> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        insert_software(&conn, input)
    }

    pub fn get_software(&self, id: &str) -> Result<Option<Software>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT id, name, description, purpose, official_website, why_useful, created_at, updated_at
             FROM software WHERE id = ?1",
            params![id],
            row_software,
        )
        .optional()
        .map_err(DbError::from)
    }

    pub fn create_installation(
        &self,
        input: &NewSoftwareInstallation,
    ) -> Result<SoftwareInstallation> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        insert_installation(&conn, input)
    }

    pub fn list_installations_for_device(
        &self,
        device_id: &str,
    ) -> Result<Vec<SoftwareInstallation>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, software_id, device_id, version, status, installed_at, removed_at, last_verified_at, created_at, updated_at
             FROM software_installations WHERE device_id = ?1 ORDER BY created_at",
        )?;
        let rows = stmt.query_map(params![device_id], row_installation)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // ---------------------------------------------------------- knowledge items
    pub fn create_knowledge_item(&self, input: &NewKnowledgeItem) -> Result<KnowledgeItem> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        insert_knowledge_item(&conn, input)
    }

    pub fn get_knowledge_item(&self, id: &str) -> Result<Option<KnowledgeItem>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT id, kind, title, content, platform, source_url, created_at, updated_at
             FROM knowledge_items WHERE id = ?1",
            params![id],
            row_knowledge_item,
        )
        .optional()
        .map_err(DbError::from)
    }

    // -------------------------------------------------------------- attachments
    pub fn create_attachment(&self, input: &NewAttachment) -> Result<Attachment> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        insert_attachment(&conn, input)
    }

    pub fn link_attachment_to_journal_entry(
        &self,
        entry_id: &str,
        attachment_id: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT OR IGNORE INTO journal_entry_attachments (journal_entry_id, attachment_id) VALUES (?1, ?2)",
            params![entry_id, attachment_id],
        )?;
        Ok(())
    }

    pub fn link_attachment_to_change_record(
        &self,
        change_id: &str,
        attachment_id: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT OR IGNORE INTO change_record_attachments (change_record_id, attachment_id) VALUES (?1, ?2)",
            params![change_id, attachment_id],
        )?;
        Ok(())
    }

    pub fn link_attachment_to_knowledge_item(
        &self,
        item_id: &str,
        attachment_id: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT OR IGNORE INTO knowledge_item_attachments (knowledge_item_id, attachment_id) VALUES (?1, ?2)",
            params![item_id, attachment_id],
        )?;
        Ok(())
    }

    pub fn attachments_for_journal_entry(&self, entry_id: &str) -> Result<Vec<Attachment>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT a.id, a.original_filename, a.relative_path, a.mime_type, a.size_bytes, a.sha256, a.created_at, a.updated_at
             FROM attachments a
             JOIN journal_entry_attachments j ON j.attachment_id = a.id
             WHERE j.journal_entry_id = ?1 ORDER BY a.original_filename",
        )?;
        let rows = stmt.query_map(params![entry_id], row_attachment)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // --------------------------------------------------------------------- tags
    /// Fetch the tag by name, creating it when missing. Names are
    /// case-insensitively unique (UNIQUE COLLATE NOCASE in the schema).
    pub fn get_or_create_tag(&self, name: &str) -> Result<Tag> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        get_or_create_tag_conn(&conn, name)
    }

    pub fn tag_journal_entry(&self, entry_id: &str, tag_id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT OR IGNORE INTO journal_entry_tags (journal_entry_id, tag_id) VALUES (?1, ?2)",
            params![entry_id, tag_id],
        )?;
        Ok(())
    }

    pub fn tag_knowledge_item(&self, item_id: &str, tag_id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT OR IGNORE INTO knowledge_item_tags (knowledge_item_id, tag_id) VALUES (?1, ?2)",
            params![item_id, tag_id],
        )?;
        Ok(())
    }

    pub fn tags_for_journal_entry(&self, entry_id: &str) -> Result<Vec<Tag>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT t.id, t.name, t.created_at, t.updated_at
             FROM tags t JOIN journal_entry_tags j ON j.tag_id = t.id
             WHERE j.journal_entry_id = ?1 ORDER BY t.name",
        )?;
        let rows = stmt.query_map(params![entry_id], row_tag)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_tags(&self) -> Result<Vec<Tag>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt =
            conn.prepare("SELECT id, name, created_at, updated_at FROM tags ORDER BY name")?;
        let rows = stmt.query_map([], row_tag)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Journal-entry counts per device, for the Devices page. Devices
    /// with no entries are absent; callers treat a missing device as 0.
    pub fn device_entry_counts(&self) -> Result<Vec<DeviceEntryCount>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT device_id, COUNT(*) FROM journal_entries \
             WHERE device_id IS NOT NULL GROUP BY device_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DeviceEntryCount {
                device_id: r.get(0)?,
                entry_count: r.get(1)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Look a device up by its `device_identifier`, comparing
    /// canonical (lowercase, no trailing `.local`) forms — used by
    /// `register_current_device` for idempotency and by
    /// `resolve_current_device`. A device registered before
    /// canonicalisation (e.g. as `MacBook.local`) still matches a
    /// lookup for `macbook`. When two rows normalise to the same
    /// identifier (two physical machines sharing a hostname), the
    /// oldest registration wins; see docs/DECISIONS.md for the
    /// stable device UUID that will eventually replace this.
    pub fn get_device_by_identifier(&self, identifier: &str) -> Result<Option<Device>> {
        let wanted = crate::device_detect::normalize_device_identifier(identifier);
        let conn = self.conn.lock().expect("db mutex poisoned");
        // Oldest registration wins; `created_at` has second
        // precision, so `rowid` (true insertion order) breaks
        // same-second ties.
        let mut stmt = conn.prepare(
            "SELECT id, nickname, platform, os_version, hardware_info, device_identifier,
                    raw_identifier, first_observed_at, last_observed_at, status, created_at, updated_at
             FROM devices ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map([], row_device)?;
        for row in rows {
            let device = row?;
            let stored = device.device_identifier.clone().unwrap_or_default();
            if crate::device_detect::normalize_device_identifier(&stored) == wanted {
                return Ok(Some(device));
            }
        }
        Ok(None)
    }

    /// Copy a file from `source_path` into `attachments_dir` under a
    /// unique name, record its metadata (size + real SHA-256) and link
    /// it to the entry — the DB insert and the link happen in one
    /// transaction. The copied file is removed again if the DB write
    /// fails, so a failed attach never leaves an orphaned file.
    /// `sha256` is a genuine SHA-256 of the copied bytes (sha2 crate),
    /// never a placeholder.
    pub fn add_attachment_for_entry(
        &self,
        entry_id: &str,
        source_path: &Path,
        attachments_dir: &Path,
    ) -> Result<Attachment> {
        if self.get_journal_entry(entry_id)?.is_none() {
            return Err(DbError::NotFound(format!("journal entry {entry_id}")));
        }
        let metadata = std::fs::metadata(source_path)?;
        if !metadata.is_file() {
            return Err(DbError::InvalidInput(format!(
                "attachment source is not a file: {}",
                source_path.display()
            )));
        }
        let original_filename = source_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.trim().is_empty())
            .ok_or_else(|| {
                DbError::InvalidInput("attachment source has no file name".to_string())
            })?;
        std::fs::create_dir_all(attachments_dir)?;
        let relative_path = format!("{}_{}", new_uuid(), sanitise_filename(&original_filename));
        let dest = attachments_dir.join(&relative_path);
        std::fs::copy(source_path, &dest)?;
        let size_bytes = metadata.len() as i64;
        let sha256 = match sha256_of_file(&dest) {
            Ok(hash) => Some(hash),
            Err(e) => {
                let _ = std::fs::remove_file(&dest);
                return Err(e);
            }
        };
        let mime_type = guess_mime_type(&original_filename);
        let inserted = self.in_transaction(|tx| {
            let attachment = insert_attachment(
                tx,
                &NewAttachment {
                    original_filename: original_filename.clone(),
                    relative_path: relative_path.clone(),
                    mime_type,
                    size_bytes: Some(size_bytes),
                    sha256,
                },
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO journal_entry_attachments (journal_entry_id, attachment_id) VALUES (?1, ?2)",
                params![entry_id, attachment.id],
            )?;
            Ok(attachment)
        });
        match inserted {
            Ok(attachment) => Ok(attachment),
            Err(e) => {
                let _ = std::fs::remove_file(&dest);
                Err(e)
            }
        }
    }

    // ------------------------------------------------------- entry relationships
    pub fn create_entry_relationship(
        &self,
        input: &NewEntryRelationship,
    ) -> Result<EntryRelationship> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        insert_relationship(&conn, input)
    }

    pub fn relationships_from(&self, entry_id: &str) -> Result<Vec<EntryRelationship>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, from_entry_id, to_entry_id, relationship_type, created_at, updated_at
             FROM entry_relationships WHERE from_entry_id = ?1",
        )?;
        let rows = stmt.query_map(params![entry_id], row_relationship)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Relationships that point AT this entry (the other direction from
    /// [`Db::relationships_from`]); needed for the detail view.
    pub fn relationships_to(&self, entry_id: &str) -> Result<Vec<EntryRelationship>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, from_entry_id, to_entry_id, relationship_type, created_at, updated_at
             FROM entry_relationships WHERE to_entry_id = ?1",
        )?;
        let rows = stmt.query_map(params![entry_id], row_relationship)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // ------------------------------------------------- command activity
    // Terminal command capture (Phase 1). The hooks never write to
    // this database: they append JSON lines to the queue file and
    // [`Db::drain_command_queue`] ingests them. See
    // docs/DECISIONS.md, "Command capture".

    /// Current collection preferences (defaults when nothing is
    /// stored: disabled, not paused, no exclusions).
    pub fn get_collection_settings(&self) -> Result<CollectionSettings> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        get_collection_settings_conn(&conn)
    }

    /// Apply a mutation to the collection settings atomically (M5):
    /// the read, the mutation, and the seven-key write happen under
    /// one connection lock inside one transaction, so concurrent
    /// updates cannot clobber each other and a failure mid-write
    /// rolls back instead of leaving half the keys updated. The
    /// five `set_collection_*` methods below all go through this.
    pub fn update_collection_settings<F>(&self, f: F) -> Result<CollectionSettings>
    where
        F: FnOnce(&mut CollectionSettings),
    {
        self.in_transaction(|tx| {
            let mut settings = get_collection_settings_conn(tx)?;
            f(&mut settings);
            store_collection_settings(tx, &settings)?;
            Ok(settings)
        })
    }

    /// Enable or disable collection. Returns the updated settings.
    /// The caller (a Tauri command) rewrites the hook state files
    /// afterwards; the database alone does not stop the hooks.
    pub fn set_collection_enabled(&self, enabled: bool) -> Result<CollectionSettings> {
        self.update_collection_settings(|s| s.enabled = enabled)
    }

    /// Pause or resume collection. Returns the updated settings.
    pub fn set_collection_paused(&self, paused: bool) -> Result<CollectionSettings> {
        self.update_collection_settings(|s| s.paused = paused)
    }

    /// Replace both exclusion lists. Returns the updated settings.
    pub fn set_collection_exclusions(
        &self,
        exclude_commands: &[String],
        exclude_directories: &[String],
    ) -> Result<CollectionSettings> {
        validate_exclusion_patterns(exclude_commands)?;
        validate_exclusion_patterns(exclude_directories)?;
        let exclude_commands = exclude_commands.to_vec();
        let exclude_directories = exclude_directories.to_vec();
        self.update_collection_settings(|s| {
            s.exclude_commands = exclude_commands;
            s.exclude_directories = exclude_directories;
        })
    }

    /// Replace both important lists. Returns the updated settings.
    /// The lists are evaluated at ingestion only, so this never
    /// changes stars on commands already stored, and the hooks never
    /// see them — no state-file rewrite is needed.
    pub fn set_important_patterns(
        &self,
        important_commands: &[String],
        important_directories: &[String],
    ) -> Result<CollectionSettings> {
        validate_exclusion_patterns(important_commands)?;
        validate_exclusion_patterns(important_directories)?;
        let important_commands = important_commands.to_vec();
        let important_directories = important_directories.to_vec();
        self.update_collection_settings(|s| {
            s.important_commands = important_commands;
            s.important_directories = important_directories;
        })
    }

    /// Replace the ignore list. Returns the updated settings.
    /// Display-only, like the important lists: ignored commands are
    /// still captured and stored, and the hooks never see this list
    /// — no state-file rewrite is needed. The new list takes effect
    /// on the next Activity load, because matching happens at read
    /// time in `list_command_activity`.
    pub fn set_ignore_patterns(&self, ignore_commands: &[String]) -> Result<CollectionSettings> {
        validate_ignore_patterns(ignore_commands)?;
        let ignore_commands = ignore_commands.to_vec();
        self.update_collection_settings(|s| {
            s.ignore_commands = ignore_commands;
        })
    }

    /// Drain the command queue file into the database.
    ///
    /// The drain is rotation-based, so concurrent writers and
    /// concurrent drains cannot lose lines:
    ///
    /// 1. Leftover `commands.drain-*.jsonl` files from an interrupted
    ///    drain are ingested first (crash recovery — ingestion is
    ///    idempotent, so lines already stored are counted as
    ///    duplicates, never stored twice).
    /// 2. The live queue file is renamed aside atomically. Hooks
    ///    append to the queue *path*, so after the rename they create
    ///    a fresh file; a shell that already had the file open keeps
    ///    writing to the rotated file, which step 3 still catches.
    /// 3. The rotated file is ingested, re-checking for late writes
    ///    until it is stable, then deleted (or rewritten to contain
    ///    only a torn partial tail — see `drain_one_file`).
    ///
    /// Drains are serialised in this process by `drain_lock`. Two
    /// processes draining at once are still safe: the rename is
    /// atomic (one of them gets the file, the other finds nothing),
    /// and both ingest idempotently.
    ///
    /// Only complete lines are consumed: a line a hook is still
    /// appending stays for the next drain instead of being read torn.
    /// A missing queue file is an empty drain, not an error.
    ///
    /// Invalid lines (malformed JSON, failed validation, or not valid
    /// UTF-8) are counted and skipped — they are consumed, never left
    /// to poison the queue, and never stored half-corrupted.
    /// Duplicate ids are counted and skipped. Lines past the cap are
    /// dropped oldest-first and counted as overflow. Ingestion does
    /// not depend on collection being enabled: lines in the queue
    /// were captured while it was, and the hooks are the ones that
    /// stop writing when disabled or paused.
    ///
    /// `remaining` counts the lines still waiting after the drain:
    /// the live queue file plus any leftover drain files. A partial
    /// line waiting for completion counts as one.
    pub fn drain_command_queue(&self, queue_path: &Path) -> Result<QueueDrainReport> {
        self.ensure_usable()?;
        let _guard = self.drain_lock.lock().expect("drain mutex poisoned");
        let mut total = QueueDrainReport {
            ingested: 0,
            duplicates: 0,
            invalid: 0,
            dropped_overflow: 0,
            remaining: 0,
        };
        let queue_dir = queue_path.parent().unwrap_or_else(|| Path::new("."));
        // 1. Recover leftovers from interrupted drains, oldest first.
        let mut leftovers = leftover_drain_files(queue_dir);
        leftovers.sort();
        for file in leftovers {
            total.add_assign(self.drain_one_file(&file)?);
        }
        // 2. Rotate the live queue aside.
        let drain_path = queue_dir.join(drain_file_name());
        match std::fs::rename(queue_path, &drain_path) {
            Ok(()) => {
                total.add_assign(self.drain_one_file(&drain_path)?);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        total.remaining = count_pending_lines(queue_path);
        // The queue file may have been recreated by a hook since
        // the rotation (with default permissions): tighten it while
        // we are here. Best-effort; the 0700 queue directory is the
        // primary protection.
        let _ = crate::paths::restrict_file_permissions(queue_path);
        Ok(total)
    }

    /// Ingest one rotated (or leftover) queue file, re-checking for
    /// late writes from a shell that already had the file open when
    /// it was rotated, until the file is stable.
    ///
    /// Complete lines are ingested; a trailing partial line is never
    /// ingested torn. When the file is stable with a partial tail —
    /// the hook was killed mid-write — the file is rewritten to
    /// contain only that tail, so the tail can never corrupt the
    /// following line (a torn prefix glued to the next line would
    /// parse as one invalid line and destroy a valid command). The
    /// tail-only file is picked up again by the next drain: if the
    /// line ever completes, it is ingested then.
    ///
    /// Residual limitation: a shell that opened the queue file
    /// before the rotation and writes after the final stability
    /// check — but before the file is deleted or rewritten — writes
    /// to an unlinked inode and that one command is lost. The window
    /// is the sub-millisecond gap between the last check and the
    /// delete/rewrite, and it needs a command to finish in exactly
    /// that instant; the old truncating write lost every command
    /// appended in a much wider window.
    fn drain_one_file(&self, path: &Path) -> Result<QueueDrainReport> {
        let mut total = QueueDrainReport {
            ingested: 0,
            duplicates: 0,
            invalid: 0,
            dropped_overflow: 0,
            remaining: 0,
        };
        // Bytes of this file already ingested as complete lines.
        let mut consumed = 0usize;
        for _ in 0..4 {
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(total),
                Err(e) => return Err(e.into()),
            };
            if bytes.len() < consumed {
                // The file shrank: another process finished it (its
                // rewrite to tail-only or its delete). What is left
                // is picked up by the next drain.
                return Ok(total);
            }
            if bytes.len() == consumed {
                // Stable and fully consumed.
                let _ = std::fs::remove_file(path);
                return Ok(total);
            }
            let pending = &bytes[consumed..];
            let complete_len = match pending.iter().rposition(|&b| b == b'\n') {
                Some(i) => i + 1,
                None => 0,
            };
            let (complete, tail) = pending.split_at(complete_len);
            total.add_assign(self.ingest_complete_lines(complete)?);
            consumed += complete_len;
            let len_now = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) as usize;
            if len_now != bytes.len() {
                // The file grew while we were ingesting: a shell
                // that already had it open wrote more. Loop and
                // ingest the new bytes too.
                continue;
            }
            if tail.is_empty() {
                let _ = std::fs::remove_file(path);
            } else {
                // Stable with a torn tail: keep only the tail.
                crate::atomic_file::write_atomic(path, tail)?;
            }
            return Ok(total);
        }
        // Still growing after several passes (a very large command
        // written in many chunks): leave the file for the next drain.
        // What was ingested stays ingested; the rest is picked up
        // then, deduplicated by INSERT OR IGNORE.
        Ok(total)
    }

    /// Ingest the complete lines of one byte slice (up to and
    /// including its last newline). Lines are parsed as strict UTF-8:
    /// a line with invalid UTF-8 bytes is counted invalid, never
    /// lossy-converted into a corrupted command. Blank lines are
    /// ignored. The whole batch is one transaction, judged against
    /// the important lists read once at its start.
    fn ingest_complete_lines(&self, complete: &[u8]) -> Result<QueueDrainReport> {
        let mut report = QueueDrainReport {
            ingested: 0,
            duplicates: 0,
            invalid: 0,
            dropped_overflow: 0,
            remaining: 0,
        };
        if complete.is_empty() {
            return Ok(report);
        }
        let mut lines: Vec<&str> = Vec::new();
        for raw in complete.split(|&b| b == b'\n') {
            if raw.iter().all(|b| b.is_ascii_whitespace()) {
                continue;
            }
            match std::str::from_utf8(raw) {
                Ok(line) => lines.push(line),
                Err(_) => report.invalid += 1,
            }
        }
        let total = lines.len() as i64;
        let (kept, dropped_overflow) = if total > MAX_QUEUE_LINES as i64 {
            (
                &lines[(total as usize - MAX_QUEUE_LINES)..],
                total - MAX_QUEUE_LINES as i64,
            )
        } else {
            (&lines[..], 0)
        };
        report.dropped_overflow = dropped_overflow;
        let (ingested, duplicates, invalid) = self.in_transaction(|tx| {
            // Read the important lists once for the whole drain, so
            // every line in this batch is judged against the same
            // lists, and changing the lists mid-drain cannot split
            // the batch.
            let important_commands = setting_string_list(tx, SETTING_IMPORTANT_COMMANDS)?;
            let important_directories = setting_string_list(tx, SETTING_IMPORTANT_DIRECTORIES)?;
            // Monotonic insertion sequence (migration 0008): seed
            // once per batch from the current maximum, then advance
            // per inserted row. The drain lock serialises drains in
            // this process; two processes draining at the same
            // instant can assign the same seq to different rows
            // (the index is not unique, so nothing is lost — see
            // migration 0008).
            let mut next_seq: i64 = tx.query_row(
                "SELECT COALESCE(MAX(seq), 0) FROM command_activity",
                [],
                |r| r.get(0),
            )?;
            let mut ingested = 0i64;
            let mut duplicates = 0i64;
            let mut invalid = 0i64;
            for line in kept {
                let parsed: std::result::Result<QueuedCommand, _> = serde_json::from_str(line);
                match parsed {
                    Err(_) => invalid += 1,
                    Ok(q) => match validate_queued_command(&q) {
                        Err(_) => invalid += 1,
                        Ok(()) => match ingest_queued_command_conn(
                            tx,
                            &q,
                            &important_commands,
                            &important_directories,
                            &mut next_seq,
                        )? {
                            IngestOutcome::Inserted => ingested += 1,
                            IngestOutcome::Duplicate => duplicates += 1,
                        },
                    },
                }
            }
            Ok((ingested, duplicates, invalid))
        })?;
        report.ingested = ingested;
        report.duplicates = duplicates;
        report.invalid += invalid;
        Ok(report)
    }

    /// Chronological Activity list, newest first. All filters are
    /// optional; `query` is a case-insensitive substring match on
    /// command text and working directory. `limit` defaults to 500
    /// and is clamped to 1..=1000; `offset` defaults to 0.
    ///
    /// Ignore filtering happens here, in the list query — not in
    /// the frontend — so pagination and the row count stay coherent:
    /// unless `include_ignored` is true, commands matching the
    /// ignore list are excluded before paging. The filter is
    /// token-prefix matching (`command_matches_ignore`), which SQL
    /// cannot express, so the filtered path pages through the
    /// unfiltered rows in chunks and applies the matcher in Rust;
    /// `offset` and `limit` count matching rows only. Ignored
    /// commands stay stored — they are only hidden from this list.
    pub fn list_command_activity(&self, filters: &CommandFilters) -> Result<Vec<CommandActivity>> {
        let mut conditions: Vec<String> = Vec::new();
        let mut values: Vec<String> = Vec::new();
        if let Some(device_id) = &filters.device_id {
            if !device_id.is_empty() {
                conditions.push("device_id = ?".to_string());
                values.push(device_id.clone());
            }
        }
        if let Some(shell) = &filters.shell {
            if !shell.is_empty() {
                conditions.push("shell = ?".to_string());
                values.push(shell.clone());
            }
        }
        if let Some(status) = &filters.status {
            if !status.is_empty() {
                conditions.push("status = ?".to_string());
                values.push(status.clone());
            }
        }
        if filters.important_only == Some(true) {
            conditions.push("important = 1".to_string());
        }
        if let Some(session) = &filters.terminal_session_id {
            if !session.is_empty() {
                conditions.push("terminal_session_id = ?".to_string());
                values.push(session.clone());
            }
        }
        if let Some(from) = &filters.date_from {
            if !from.is_empty() {
                conditions.push("occurred_at >= ?".to_string());
                values.push(from.clone());
            }
        }
        if let Some(to) = &filters.date_to {
            if !to.is_empty() {
                conditions.push("occurred_at <= ?".to_string());
                values.push(to.clone());
            }
        }
        if let Some(query) = &filters.query {
            if !query.trim().is_empty() {
                conditions.push(
                    "(command_text LIKE ? ESCAPE '\\' OR working_directory LIKE ? ESCAPE '\\')"
                        .to_string(),
                );
                // Escape LIKE wildcards first (backslash, then %
                // and _) so user input can only match literally.
                let escaped = query
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                let pattern = format!("%{escaped}%");
                values.push(pattern.clone());
                values.push(pattern);
            }
        }
        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };
        let limit = filters.limit.unwrap_or(500).clamp(1, 1000);
        let offset = filters.offset.unwrap_or(0).max(0);
        let base_sql = format!(
            "SELECT {COMMAND_ACTIVITY_COLUMNS} FROM command_activity
             {where_clause} ORDER BY occurred_at DESC, seq DESC, id DESC"
        );
        let conn = self.conn.lock().expect("db mutex poisoned");
        // Ignore patterns are read under the same lock as the list
        // query, so a concurrent settings change cannot make one
        // page filter with the old list and the next with the new.
        let ignore_patterns = get_collection_settings_conn(&conn)?.ignore_commands;
        let filter_ignored = filters.include_ignored != Some(true) && !ignore_patterns.is_empty();
        if !filter_ignored {
            let sql = format!("{base_sql} LIMIT ? OFFSET ?");
            values.push(limit.to_string());
            values.push(offset.to_string());
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(
                rusqlite::params_from_iter(values.iter()),
                row_command_activity,
            )?;
            return rows
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(DbError::from);
        }
        // Filtered path: fetch unfiltered rows in chunks and apply
        // the token-prefix matcher in Rust. `offset` counts matching
        // rows only, so Show More pages through the visible list
        // exactly as it does without ignore patterns. Single-user
        // scale: a chunk is 500 rows, and the loop stops as soon as
        // the page is full.
        let mut collected: Vec<CommandActivity> = Vec::new();
        let mut skipped: i64 = 0;
        let mut sql_offset: i64 = 0;
        loop {
            let sql = format!("{base_sql} LIMIT 500 OFFSET ?");
            let mut chunk_values = values.clone();
            chunk_values.push(sql_offset.to_string());
            let mut stmt = conn.prepare(&sql)?;
            let chunk = stmt
                .query_map(
                    rusqlite::params_from_iter(chunk_values.iter()),
                    row_command_activity,
                )?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(DbError::from)?;
            let chunk_len = chunk.len() as i64;
            if chunk_len == 0 {
                break;
            }
            sql_offset += chunk_len;
            for row in chunk {
                if command_matches_ignore(&row.command_text, &ignore_patterns) {
                    continue;
                }
                if skipped < offset {
                    skipped += 1;
                    continue;
                }
                collected.push(row);
                if collected.len() as i64 >= limit {
                    break;
                }
            }
            if collected.len() as i64 >= limit || chunk_len < 500 {
                break;
            }
        }
        Ok(collected)
    }

    pub fn get_command_activity(&self, id: &str) -> Result<Option<CommandActivity>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn
            .query_row(
                &format!("SELECT {COMMAND_ACTIVITY_COLUMNS} FROM command_activity WHERE id = ?1"),
                params![id],
                row_command_activity,
            )
            .optional()?)
    }

    /// Delete one captured command. Returns false when the id does
    /// not exist.
    pub fn delete_command_activity(&self, id: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let rows = conn.execute("DELETE FROM command_activity WHERE id = ?1", params![id])?;
        Ok(rows > 0)
    }

    /// Star or unstar one captured command by hand. Returns false
    /// when the id does not exist. This is the only way to change a
    /// star after ingestion: editing the important lists never
    /// touches stored rows.
    pub fn set_command_activity_important(&self, id: &str, important: bool) -> Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let rows = conn.execute(
            "UPDATE command_activity SET important = ?1, updated_at = ?2 WHERE id = ?3",
            params![important, now_utc(), id],
        )?;
        Ok(rows > 0)
    }

    /// Delete several captured commands in one transaction. Returns
    /// how many rows were removed; unknown ids are ignored. An empty
    /// list deletes nothing. Only command_activity rows are touched —
    /// journal entries, sessions, and everything else are unaffected.
    pub fn delete_command_activity_bulk(&self, ids: &[String]) -> Result<i64> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction()?;
        let mut removed: i64 = 0;
        for id in ids {
            removed +=
                tx.execute("DELETE FROM command_activity WHERE id = ?1", params![id])? as i64;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Delete every persisted command record AND remove pending
    /// queued commands (the live queue file plus any leftover drain
    /// files), so nothing reappears on the next drain. Returns the
    /// number of persisted records removed.
    ///
    /// Holds the drain lock, so it cannot interleave with a drain.
    /// The live queue is renamed aside first, so hooks appending
    /// during the clear write to a fresh file that survives. One
    /// window remains: a shell that opened the queue file just
    /// before the clear and writes after the rename has its command
    /// discarded with the renamed file — the user asked to clear
    /// everything, and the window is a single in-flight write.
    pub fn clear_command_activity(&self, queue_path: &Path) -> Result<i64> {
        self.ensure_usable()?;
        let _guard = self.drain_lock.lock().expect("drain mutex poisoned");
        let queue_dir = queue_path.parent().unwrap_or_else(|| Path::new("."));
        let drain_path = queue_dir.join(drain_file_name());
        match std::fs::rename(queue_path, &drain_path) {
            Ok(()) => {
                let _ = std::fs::remove_file(&drain_path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        for file in leftover_drain_files(queue_dir) {
            let _ = std::fs::remove_file(&file);
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM command_activity", [], |r| r.get(0))?;
        conn.execute("DELETE FROM command_activity", [])?;
        Ok(count)
    }

    // ----------------------------------------- command associations
    // Two independent many-to-many relationships (migration 0009):
    // journal_entry_commands and experiment_session_commands. Links
    // are explicit only — nothing here auto-associates — and use
    // command ids, never device_id, so commands with a NULL
    // device_id link exactly like registered ones.

    /// Link commands to a journal entry, in one transaction. Returns
    /// how many NEW associations were created. The entry must exist
    /// and every command id must exist, or nothing is written and a
    /// readable error is returned; associations that already exist
    /// are harmless no-ops (`INSERT OR IGNORE`). An empty list links
    /// nothing. Linking a command to an entry never creates a
    /// session link, even when the entry belongs to a session — the
    /// session view derives inherited commands at read time.
    pub fn link_commands_to_entry(&self, entry_id: &str, command_ids: &[String]) -> Result<i64> {
        self.in_transaction(|tx| {
            let entry_exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM journal_entries WHERE id = ?1)",
                params![entry_id],
                |r| r.get(0),
            )?;
            if !entry_exists {
                return Err(DbError::NotFound(format!("journal entry {entry_id}")));
            }
            // Validate every id first, so a missing command fails
            // before anything is inserted and the bulk link is
            // all-or-nothing.
            let mut missing: Vec<String> = Vec::new();
            for id in command_ids {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM command_activity WHERE id = ?1)",
                    params![id],
                    |r| r.get(0),
                )?;
                if !exists {
                    missing.push(id.clone());
                }
            }
            if !missing.is_empty() {
                return Err(DbError::InvalidInput(format!(
                    "unknown command{}: {}",
                    if missing.len() == 1 { "" } else { "s" },
                    missing.join(", ")
                )));
            }
            let now = now_utc();
            let mut created = 0i64;
            for id in command_ids {
                created += tx.execute(
                    "INSERT OR IGNORE INTO journal_entry_commands \
                     (journal_entry_id, command_id, created_at) VALUES (?1, ?2, ?3)",
                    params![entry_id, id, now],
                )? as i64;
            }
            Ok(created)
        })
    }

    /// Link commands directly to an experiment session, in one
    /// transaction. Same contract as
    /// [`Db::link_commands_to_entry`]: the session and every command
    /// must exist, existing links are no-ops, and the count returned
    /// is the number of NEW associations. A direct session link is
    /// independent of any entry link — linking here never touches
    /// journal_entry_commands.
    pub fn link_commands_to_session(
        &self,
        session_id: &str,
        command_ids: &[String],
    ) -> Result<i64> {
        self.in_transaction(|tx| {
            let session_exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM experiment_sessions WHERE id = ?1)",
                params![session_id],
                |r| r.get(0),
            )?;
            if !session_exists {
                return Err(DbError::NotFound(format!(
                    "experiment session {session_id}"
                )));
            }
            let mut missing: Vec<String> = Vec::new();
            for id in command_ids {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM command_activity WHERE id = ?1)",
                    params![id],
                    |r| r.get(0),
                )?;
                if !exists {
                    missing.push(id.clone());
                }
            }
            if !missing.is_empty() {
                return Err(DbError::InvalidInput(format!(
                    "unknown command{}: {}",
                    if missing.len() == 1 { "" } else { "s" },
                    missing.join(", ")
                )));
            }
            let now = now_utc();
            let mut created = 0i64;
            for id in command_ids {
                created += tx.execute(
                    "INSERT OR IGNORE INTO experiment_session_commands \
                     (session_id, command_id, created_at) VALUES (?1, ?2, ?3)",
                    params![session_id, id, now],
                )? as i64;
            }
            Ok(created)
        })
    }

    /// Create a new experiment session from selected commands, and
    /// link those commands directly to it — all in one transaction.
    /// The session starts `in_progress` with no outcome and no
    /// `completed_at`, and no journal entry is created. The title
    /// must be non-blank and at least one command id must be
    /// supplied; every command id must exist, or nothing is written
    /// (no orphan session, no partial links) and a readable error
    /// is returned. Duplicate ids in one call are deduplicated, so
    /// a repeated id links once.
    pub fn create_session_with_commands(
        &self,
        title: &str,
        description: Option<&str>,
        command_ids: &[String],
    ) -> Result<ExperimentSession> {
        self.in_transaction(|tx| {
            validate_session_title(title)?;
            if command_ids.is_empty() {
                return Err(DbError::InvalidInput(
                    "at least one command is required to create a session from a selection"
                        .to_string(),
                ));
            }
            // Deduplicate, preserving order, so a repeated id links
            // once instead of being validated and inserted twice.
            let mut seen = std::collections::HashSet::new();
            let mut unique: Vec<&String> = Vec::new();
            for id in command_ids {
                if seen.insert(id.as_str()) {
                    unique.push(id);
                }
            }
            let mut missing: Vec<String> = Vec::new();
            for id in &unique {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM command_activity WHERE id = ?1)",
                    params![id],
                    |r| r.get(0),
                )?;
                if !exists {
                    missing.push((*id).clone());
                }
            }
            if !missing.is_empty() {
                return Err(DbError::InvalidInput(format!(
                    "unknown command{}: {}",
                    if missing.len() == 1 { "" } else { "s" },
                    missing.join(", ")
                )));
            }
            let session = insert_session(
                tx,
                &NewExperimentSession {
                    device_id: None,
                    title: title.trim().to_string(),
                    objective: None,
                    description: description
                        .map(|d| d.trim().to_string())
                        .filter(|d| !d.is_empty()),
                    status: Some("in_progress".to_string()),
                    started_at: None,
                    completed_at: None,
                    outcome: None,
                },
            )?;
            let now = now_utc();
            for id in unique {
                tx.execute(
                    "INSERT OR IGNORE INTO experiment_session_commands \
                     (session_id, command_id, created_at) VALUES (?1, ?2, ?3)",
                    params![session.id, id, now],
                )?;
            }
            Ok(session)
        })
    }

    /// Remove one entry↔command association. Returns false when no
    /// such association exists. Only the link is removed — the entry
    /// and the command are untouched, and a direct session link for
    /// the same command (if any) is unaffected.
    pub fn unlink_command_from_entry(&self, entry_id: &str, command_id: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn.execute(
            "DELETE FROM journal_entry_commands \
             WHERE journal_entry_id = ?1 AND command_id = ?2",
            params![entry_id, command_id],
        )? > 0)
    }

    /// Remove one direct session↔command association. Returns false
    /// when no such association exists. Only the direct link is
    /// removed — the command is untouched, and an inherited link
    /// through an entry in this session (if any) keeps the command
    /// visible in the session view.
    pub fn unlink_command_from_session(&self, session_id: &str, command_id: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn.execute(
            "DELETE FROM experiment_session_commands \
             WHERE session_id = ?1 AND command_id = ?2",
            params![session_id, command_id],
        )? > 0)
    }

    // ------------------------------------------------- command groups
    // Retrospective organization of a session's commands (migration
    // 0010). A group is session-scoped, has a title and an optional
    // description, and holds commands through the
    // command_group_commands junction. Membership is single per
    // session (a command belongs to at most one group in a session),
    // and a command can only be grouped if it is associated with
    // the session — a group never creates an association, and
    // removing a command from a group (or deleting the group)
    // never deletes the command.

    fn row_command_group(row: &Row) -> rusqlite::Result<CommandGroup> {
        Ok(CommandGroup {
            id: row.get(0)?,
            session_id: row.get(1)?,
            title: row.get(2)?,
            description: row.get(3)?,
            created_at: row.get(4)?,
            updated_at: row.get(5)?,
        })
    }

    /// The session's groups, in creation order. `rowid` is the
    /// insertion order: `created_at` is only second-precision, so
    /// two groups created in the same second would otherwise tie
    /// and fall back to random UUID order.
    pub fn list_command_groups(&self, session_id: &str) -> Result<Vec<CommandGroup>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, session_id, title, description, created_at, updated_at
             FROM command_groups WHERE session_id = ?1
             ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map(params![session_id], Self::row_command_group)?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(DbError::from)
    }

    /// Create a group in a session. The session must exist; the
    /// title must be non-empty (a group with no name is not a
    /// bucket anyone can find later).
    pub fn create_command_group(
        &self,
        session_id: &str,
        title: &str,
        description: Option<&str>,
    ) -> Result<CommandGroup> {
        if title.trim().is_empty() {
            return Err(DbError::InvalidInput(
                "group title must not be empty".to_string(),
            ));
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        let session_exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM experiment_sessions WHERE id = ?1)",
            params![session_id],
            |r| r.get(0),
        )?;
        if !session_exists {
            return Err(DbError::NotFound(format!(
                "experiment session {session_id}"
            )));
        }
        let id = new_uuid();
        let now = now_utc();
        let description = description
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty());
        conn.execute(
            "INSERT INTO command_groups (id, session_id, title, description, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, session_id, title.trim(), description, now, now],
        )?;
        Ok(CommandGroup {
            id,
            session_id: session_id.to_string(),
            title: title.trim().to_string(),
            description,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Rename / re-describe a group. The title must be non-empty;
    /// an empty description clears it. The group's session and its
    /// memberships are untouched.
    pub fn update_command_group(
        &self,
        group_id: &str,
        title: &str,
        description: Option<&str>,
    ) -> Result<CommandGroup> {
        if title.trim().is_empty() {
            return Err(DbError::InvalidInput(
                "group title must not be empty".to_string(),
            ));
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        let existing: Option<CommandGroup> = conn
            .query_row(
                "SELECT id, session_id, title, description, created_at, updated_at
                 FROM command_groups WHERE id = ?1",
                params![group_id],
                Self::row_command_group,
            )
            .optional()?;
        let existing =
            existing.ok_or_else(|| DbError::NotFound(format!("command group {group_id}")))?;
        let now = now_utc();
        let description = description
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty());
        conn.execute(
            "UPDATE command_groups SET title = ?1, description = ?2, updated_at = ?3
             WHERE id = ?4",
            params![title.trim(), description, now, group_id],
        )?;
        Ok(CommandGroup {
            title: title.trim().to_string(),
            description,
            updated_at: now,
            ..existing
        })
    }

    /// Delete a group. Its memberships go with it (ON DELETE
    /// CASCADE on the junction) — the commands themselves are
    /// untouched, and stay associated with the session.
    pub fn delete_command_group(&self, group_id: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn.execute(
            "DELETE FROM command_groups WHERE id = ?1",
            params![group_id],
        )? > 0)
    }

    /// Move commands into a group (one transaction). Every command
    /// must exist and be associated with the group's session —
    /// directly or through an entry in the session — or nothing is
    /// written. A command already in another group of the same
    /// session is moved (single-group-per-command-per-session); a
    /// command already in this group is left alone. Returns the
    /// number of commands newly placed in the group.
    pub fn assign_commands_to_group(&self, group_id: &str, command_ids: &[String]) -> Result<i64> {
        self.in_transaction(|tx| {
            let session_id: String = tx
                .query_row(
                    "SELECT session_id FROM command_groups WHERE id = ?1",
                    params![group_id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| DbError::NotFound(format!("command group {group_id}")))?;
            // Deduplicate, preserving order, so a repeated id is
            // validated and moved once.
            let mut seen = std::collections::HashSet::new();
            let mut unique: Vec<&String> = Vec::new();
            for id in command_ids {
                if seen.insert(id.as_str()) {
                    unique.push(id);
                }
            }
            let mut missing: Vec<String> = Vec::new();
            for id in &unique {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM command_activity WHERE id = ?1)",
                    params![id],
                    |r| r.get(0),
                )?;
                if !exists {
                    missing.push((*id).clone());
                }
            }
            if !missing.is_empty() {
                return Err(DbError::InvalidInput(format!(
                    "unknown command{}: {}",
                    if missing.len() == 1 { "" } else { "s" },
                    missing.join(", ")
                )));
            }
            // Membership requires session association: the group's
            // session must contain the command (directly or via one
            // of its entries), or the group would claim a command
            // the session never saw.
            let in_session: std::collections::HashSet<String> =
                Self::commands_for_session_conn(tx, &session_id)?
                    .into_iter()
                    .map(|sc| sc.command.id)
                    .collect();
            let outside: Vec<&String> = unique
                .iter()
                .filter(|id| !in_session.contains(id.as_str()))
                .copied()
                .collect();
            if !outside.is_empty() {
                return Err(DbError::InvalidInput(format!(
                    "command{} not in this session: {}",
                    if outside.len() == 1 { "" } else { "s" },
                    outside
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            let now = now_utc();
            let mut placed = 0i64;
            if !unique.is_empty() {
                // Move semantics: drop any other group of this
                // session the command is in, then place it here.
                // (The group itself is excluded from the delete by
                // the `group_id <> ?` clause — a command already in
                // this group is not re-counted by the INSERT OR
                // IGNORE below.) Parameter order follows the SQL:
                // the command ids first, then the session, then
                // this group.
                let placeholders = vec!["?"; unique.len()].join(",");
                let mut params: Vec<&dyn rusqlite::types::ToSql> = Vec::new();
                for id in &unique {
                    params.push(id);
                }
                params.push(&session_id);
                params.push(&group_id);
                let removed = tx.execute(
                    &format!(
                        "DELETE FROM command_group_commands
                         WHERE command_id IN ({placeholders})
                           AND group_id IN (SELECT id FROM command_groups WHERE session_id = ?)
                           AND group_id <> ?"
                    ),
                    rusqlite::params_from_iter(params.iter().copied()),
                )?;
                let _ = removed;
                for id in unique {
                    placed += tx.execute(
                        "INSERT OR IGNORE INTO command_group_commands \
                         (group_id, command_id, created_at) VALUES (?1, ?2, ?3)",
                        params![group_id, id, now],
                    )? as i64;
                }
            }
            Ok(placed)
        })
    }

    /// Remove commands from a group. Only the memberships are
    /// deleted — the commands stay associated with the session,
    /// ungrouped. Returns the number of memberships removed.
    pub fn remove_commands_from_group(
        &self,
        group_id: &str,
        command_ids: &[String],
    ) -> Result<i64> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM command_groups WHERE id = ?1)",
            params![group_id],
            |r| r.get(0),
        )?;
        if !exists {
            return Err(DbError::NotFound(format!("command group {group_id}")));
        }
        if command_ids.is_empty() {
            return Ok(0);
        }
        let placeholders = vec!["?"; command_ids.len()].join(",");
        let mut params: Vec<&dyn rusqlite::types::ToSql> = vec![&group_id];
        for id in command_ids {
            params.push(id);
        }
        let removed = conn.execute(
            &format!(
                "DELETE FROM command_group_commands
                 WHERE group_id = ? AND command_id IN ({placeholders})"
            ),
            rusqlite::params_from_iter(params.iter().copied()),
        )?;
        Ok(removed as i64)
    }

    /// Commands linked to one journal entry, oldest first
    /// (`occurred_at ASC, seq ASC, id ASC`) — chronological, like
    /// the session timeline, so a reader follows the work in the
    /// order it happened. (The Activity list is newest-first;
    /// association views are oldest-first by design — see
    /// docs/DECISIONS.md.)
    pub fn commands_for_journal_entry(&self, entry_id: &str) -> Result<Vec<CommandActivity>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(&format!(
            "SELECT {COMMAND_ACTIVITY_COLUMNS_C} FROM command_activity c \
             JOIN journal_entry_commands jec ON jec.command_id = c.id \
             WHERE jec.journal_entry_id = ?1 \
             ORDER BY c.occurred_at ASC, c.seq ASC, c.id ASC"
        ))?;
        let rows = stmt.query_map(params![entry_id], row_command_activity)?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(DbError::from)
    }

    /// The combined command list for one session: commands linked
    /// directly to the session, plus commands linked to journal
    /// entries belonging to the session. Each command appears once,
    /// with its sources attached: `direct` when explicitly linked to
    /// the session, `via_entries` naming every entry in the session
    /// it is linked through. The two kinds of association are stored
    /// independently and only combined here, at read time, so
    /// removing one kind never affects the other's visibility. Two
    /// queries, no N+1: one for the commands (with a direct flag),
    /// one for all the entry sources.
    pub fn commands_for_session(&self, session_id: &str) -> Result<Vec<SessionCommand>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Self::commands_for_session_conn(&conn, session_id)
    }

    /// Combined command list on a caller-owned connection, so code
    /// already inside a transaction (group assignment) can reuse
    /// the same definition of "in this session" without taking the
    /// database mutex a second time.
    fn commands_for_session_conn(
        conn: &Connection,
        session_id: &str,
    ) -> Result<Vec<SessionCommand>> {
        let mut stmt = conn.prepare(&format!(
            "SELECT {COMMAND_ACTIVITY_COLUMNS_C}, \
                EXISTS(SELECT 1 FROM experiment_session_commands esc \
                       WHERE esc.session_id = ?1 AND esc.command_id = c.id), \
                g.id \
             FROM command_activity c \
             LEFT JOIN command_group_commands gc \
               ON gc.command_id = c.id \
               AND gc.group_id IN (SELECT id FROM command_groups WHERE session_id = ?1) \
             LEFT JOIN command_groups g ON g.id = gc.group_id \
             WHERE c.id IN ( \
                 SELECT command_id FROM experiment_session_commands WHERE session_id = ?1 \
                 UNION \
                 SELECT jec.command_id FROM journal_entry_commands jec \
                   JOIN journal_entries je ON je.id = jec.journal_entry_id \
                   WHERE je.session_id = ?1 \
             ) \
             ORDER BY c.occurred_at ASC, c.seq ASC, c.id ASC"
        ))?;
        // The EXISTS flag is column 17 and the group id column 18:
        // COMMAND_ACTIVITY_COLUMNS has 17 columns (indices 0..16).
        // The group join is restricted to this session's groups, so
        // a command grouped in another session never shows a
        // group here, and one group per command per session means
        // the join never duplicates a row.
        let rows = stmt.query_map(params![session_id], |row| {
            Ok((
                row_command_activity(row)?,
                row.get::<_, bool>(17)?,
                row.get::<_, Option<String>>(18)?,
            ))
        })?;
        let mut triples: Vec<(CommandActivity, bool, Option<String>)> = Vec::new();
        for row in rows {
            triples.push(row?);
        }
        // All entry sources for this session in one query.
        let mut stmt2 = conn.prepare(
            "SELECT jec.command_id, je.id, je.title \
             FROM journal_entry_commands jec \
             JOIN journal_entries je ON je.id = jec.journal_entry_id \
             WHERE je.session_id = ?1 \
             ORDER BY je.title ASC, jec.command_id ASC",
        )?;
        let source_rows = stmt2.query_map(params![session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                SessionCommandEntry {
                    entry_id: row.get(1)?,
                    title: row.get(2)?,
                },
            ))
        })?;
        let mut by_command: std::collections::HashMap<String, Vec<SessionCommandEntry>> =
            std::collections::HashMap::new();
        for row in source_rows {
            let (command_id, entry) = row?;
            by_command.entry(command_id).or_default().push(entry);
        }
        Ok(triples
            .into_iter()
            .map(|(command, direct, group_id)| {
                let via_entries = by_command.remove(&command.id).unwrap_or_default();
                SessionCommand {
                    command,
                    direct,
                    via_entries,
                    group_id,
                }
            })
            .collect())
    }

    /// How many commands are waiting to be drained: lines in the
    /// queue file plus any leftover drain files. A partial line
    /// counts as one. A missing file counts as zero.
    pub fn queued_command_count(&self, queue_path: &Path) -> Result<i64> {
        Ok(count_pending_lines(queue_path))
    }

    // ------------------------------------------------------- backup & restore
    // See src-tauri/src/backup.rs for the archive format. The methods
    // here orchestrate it against the live database:
    //   create_backup — VACUUM INTO snapshot + attachments + queue,
    //     written to a temp file, independently verified, then
    //     atomically renamed into place.
    //   restore_backup — validate first (never touching live data),
    //     migrate an older staged schema, keep a pre-restore safety
    //     backup, then swap the live connection and install the
    //     staged files, rolling back to the safety backup on failure.

    /// Path of the live database file this `Db` was opened on.
    pub fn database_path(&self) -> PathBuf {
        self.db_path.clone()
    }

    /// The application-data directory (`.../TechJournal`), derived
    /// from the database path (`.../TechJournal/database/...`).
    pub fn data_dir(&self) -> PathBuf {
        self.db_path
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| self.db_path.clone())
    }

    /// Create a backup archive at `dest`.
    ///
    /// Consistency: the connection lock is held for the whole
    /// snapshot phase, so no writer can interleave between the
    /// `VACUUM INTO` snapshot and the attachment copies — the
    /// database and the attachment files are one logical snapshot.
    /// `VACUUM INTO` reads a consistent snapshot of a WAL database
    /// (including uncheckpointed transactions) without copying the
    /// live file and without requiring the app to close.
    ///
    /// Safety: `dest` must not already exist (an existing backup is
    /// never silently overwritten); the archive is written to a
    /// temp file in the same directory, fully re-validated
    /// (checksums, sizes, staged-database integrity), and only then
    /// renamed into place. A missing attachment file, a file that
    /// changes mid-backup, or a failed verification aborts with no
    /// destination file left behind.
    pub fn create_backup(&self, dest: &Path) -> Result<BackupReport> {
        use crate::backup as bk;
        self.ensure_usable()?;
        // Clean up stale temp files from interrupted backups in
        // the destination directory (L7): only files older than an
        // hour are removed, so a concurrent backup's live temp
        // file is never touched.
        if let Some(parent) = dest.parent() {
            crate::durability::cleanup_stale_backup_temps(parent);
        }
        if dest.exists() {
            return Err(DbError::InvalidInput(format!(
                "backup destination already exists: {}; choose a different name instead of overwriting it",
                dest.display()
            )));
        }
        let parent = dest.parent().ok_or_else(|| {
            DbError::InvalidInput(format!(
                "backup destination has no parent directory: {}",
                dest.display()
            ))
        })?;
        if !parent.is_dir() {
            return Err(DbError::InvalidInput(format!(
                "backup destination directory does not exist: {}",
                parent.display()
            )));
        }
        let data_dir = self.data_dir();
        let attachments_dir = data_dir.join("attachments");
        let queue_path = data_dir.join("activity-queue").join("commands.jsonl");
        let staging = tempfile::tempdir().map_err(|e| {
            DbError::InvalidInput(format!("could not create staging directory: {e}"))
        })?;
        let staging_db_dir = staging.path().join("database");
        std::fs::create_dir_all(&staging_db_dir)?;
        let snapshot_path = staging_db_dir.join("techjournal.db");

        // --- snapshot phase (connection lock held throughout) ---
        // The drain lock is taken first and held for the whole
        // snapshot phase (lock order is always drain_lock, then
        // conn — never the reverse): it serialises the queue
        // rotation below against drains, and serialises this
        // backup against a restore's swap, which takes the same
        // two locks in the same order.
        let drain_guard = self.drain_lock.lock().expect("drain mutex poisoned");
        let (manifest, files) = {
            let conn = self.conn.lock().expect("db mutex poisoned");
            // VACUUM INTO produces a self-contained, consistent copy
            // of the live WAL database. It cannot run inside a
            // transaction; no Db method holds one across calls, and
            // the lock guarantees no other call starts one now.
            let snapshot_str = snapshot_path.to_string_lossy().into_owned();
            conn.execute("VACUUM INTO ?1", params![snapshot_str])?;
            // Everything the manifest promises about the snapshot
            // is read from the snapshot file itself (M8), not from
            // the live connection: a writer on another connection
            // can commit between the VACUUM INTO and a live read,
            // so counts or rows read live could disagree with the
            // snapshot. The snapshot is the backup's database; the
            // manifest must describe it, exactly.
            let snapshot_conn = rusqlite::Connection::open(&snapshot_path)?;
            let schema_version: i64 = snapshot_conn.query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |r| r.get(0),
            )?;
            let record_counts = bk::table_counts(&snapshot_conn);
            // Attachment rows, in database order: the snapshot and
            // the file list come from the same snapshot, so a row
            // in the snapshot always has its file list entry and
            // vice versa (see the M5 cross-check on restore).
            let mut stmt = snapshot_conn
                .prepare("SELECT relative_path FROM attachments ORDER BY relative_path")?;
            let rel_paths: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<_, _>>()?;
            drop(stmt);
            drop(snapshot_conn);
            // The connection lock stays held until the attachment
            // and queue copies below are done: the snapshot and the
            // files are one logical snapshot only while no writer
            // can interleave.

            let mut attachments: Vec<bk::BackupFileEntry> = Vec::new();
            let mut files: Vec<(String, PathBuf)> = Vec::new();
            let staging_attachments = staging.path().join("attachments");
            for rel in &rel_paths {
                let entry_path = format!("{}{rel}", bk::ATTACHMENTS_ENTRY_PREFIX);
                bk::validate_archive_path(&entry_path).map_err(|e| {
                    DbError::InvalidInput(format!(
                        "attachment {rel} has an unsafe stored path and cannot be backed up: {e}"
                    ))
                })?;
                let source = attachments_dir.join(rel);
                let staged = staging_attachments.join(rel);
                if !source.is_file() {
                    return Err(DbError::InvalidInput(format!(
                        "attachment file is missing from disk: {}; the backup is aborted rather than written incomplete",
                        source.display()
                    )));
                }
                if let Some(parent) = staged.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&source, &staged)?;
                let size = std::fs::metadata(&staged)?.len();
                let sha256 = bk::sha256_of_file(&staged).map_err(|e| {
                    DbError::InvalidInput(format!("could not hash {entry_path}: {e}"))
                })?;
                attachments.push(bk::BackupFileEntry {
                    path: entry_path.clone(),
                    size_bytes: size,
                    sha256,
                });
                files.push((entry_path, staged));
            }
            // Orphaned files: present on disk, referenced by no row.
            // Counted for the report, never included (see backup.rs).
            let orphaned = count_orphaned_attachment_files(&attachments_dir, &rel_paths);
            let mut queue_entry: Option<bk::BackupFileEntry> = None;
            // Queue (M6, L1): the live queue plus every leftover
            // drain file from interrupted drains, oldest first.
            // Shell hooks append to `commands.jsonl` directly,
            // bypassing the connection lock, so a plain copy could
            // end with a torn final line. Instead the live queue
            // is rotated aside (atomic rename, under the drain
            // lock): the rotated file is stable, hooks recreate
            // the live queue on their next append, and the rotated
            // file stays in place to be drained normally
            // afterwards — nothing is lost if this backup fails.
            // The sources are concatenated into the single queue
            // entry the format allows, with a newline forced
            // between sources: a leftover file can end in a torn
            // partial line, and without the boundary that partial
            // line would glue onto the next file's first line and
            // corrupt a valid command. The torn line itself then
            // parses as one invalid line on drain (counted, not
            // silently merged) — it was never a complete command.
            let queue_dir = data_dir.join("activity-queue");
            let mut queue_sources: Vec<PathBuf> = leftover_drain_files(&queue_dir);
            queue_sources.sort();
            let rotated_queue = queue_dir.join(drain_file_name());
            match std::fs::rename(&queue_path, &rotated_queue) {
                Ok(()) => queue_sources.push(rotated_queue),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            if !queue_sources.is_empty() {
                let staged_queue = staging.path().join("activity-queue").join("commands.jsonl");
                if let Some(parent) = staged_queue.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut out = crate::durability::create_private_file(&staged_queue)?;
                use std::io::Write as _;
                for source in &queue_sources {
                    let bytes = std::fs::read(source)?;
                    out.write_all(&bytes)?;
                    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
                        out.write_all(b"\n")?;
                    }
                }
                out.flush()?;
                crate::durability::sync_file(&out).map_err(|e| {
                    DbError::InvalidInput(format!("could not flush the staged queue: {e}"))
                })?;
                drop(out);
                let size = std::fs::metadata(&staged_queue)?.len();
                let sha256 = bk::sha256_of_file(&staged_queue).map_err(|e| {
                    DbError::InvalidInput(format!("could not hash the command queue: {e}"))
                })?;
                queue_entry = Some(bk::BackupFileEntry {
                    path: bk::QUEUE_ENTRY_PATH.to_string(),
                    size_bytes: size,
                    sha256,
                });
                files.push((bk::QUEUE_ENTRY_PATH.to_string(), staged_queue));
            }
            drop(conn);
            let db_size = std::fs::metadata(&snapshot_path)?.len();
            let db_sha = bk::sha256_of_file(&snapshot_path).map_err(|e| {
                DbError::InvalidInput(format!("could not hash the database snapshot: {e}"))
            })?;
            let created_at = now_utc();
            let manifest = bk::BackupManifest {
                format_version: bk::BACKUP_FORMAT_VERSION,
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                schema_version,
                created_at: created_at.clone(),
                database: bk::BackupFileEntry {
                    path: bk::DATABASE_ENTRY_PATH.to_string(),
                    size_bytes: db_size,
                    sha256: db_sha,
                },
                attachments,
                queue: queue_entry,
                record_counts,
            };
            let mut all_files: Vec<(String, PathBuf)> =
                vec![(bk::DATABASE_ENTRY_PATH.to_string(), snapshot_path.clone())];
            all_files.extend(files);
            let report = BackupReport {
                path: dest.to_string_lossy().to_string(),
                created_at,
                schema_version,
                database_size_bytes: db_size,
                attachment_count: manifest.attachments.len(),
                attachment_bytes: manifest.attachments.iter().map(|a| a.size_bytes).sum(),
                queue_included: manifest.queue.is_some(),
                orphaned_attachment_files: orphaned,
                total_size_bytes: db_size
                    + manifest
                        .attachments
                        .iter()
                        .map(|a| a.size_bytes)
                        .sum::<u64>()
                    + manifest.queue.as_ref().map(|q| q.size_bytes).unwrap_or(0),
            };
            (manifest, (all_files, report))
        };
        let (files, report) = files;
        drop(drain_guard);

        // --- write to a temp file in the destination directory, then
        // verify the archive independently before it may be reported
        // complete. The temp file is removed on any failure.
        let tmp_dest = parent.join(format!(
            ".techjournal-backup-tmp-{}-{}",
            std::process::id(),
            new_uuid()
        ));
        let write_result = (|| -> Result<()> {
            bk::write_archive(&tmp_dest, &manifest, &files).map_err(DbError::InvalidInput)?;
            let verify_dir = tempfile::tempdir().map_err(|e| {
                DbError::InvalidInput(format!("could not create verification directory: {e}"))
            })?;
            let verified = bk::validate_archive_to_dir(&tmp_dest, verify_dir.path())
                .map_err(DbError::InvalidInput)?;
            if verified != manifest {
                return Err(DbError::InvalidInput(
                    "backup verification failed: the written archive does not match its manifest"
                        .to_string(),
                ));
            }
            let (v_schema, v_counts) =
                bk::check_database_file(&verify_dir.path().join(bk::DATABASE_ENTRY_PATH))
                    .map_err(DbError::InvalidInput)?;
            if v_schema != manifest.schema_version {
                return Err(DbError::InvalidInput(format!(
                    "backup verification failed: staged database schema is {v_schema}, manifest says {}",
                    manifest.schema_version
                )));
            }
            if v_counts != manifest.record_counts {
                return Err(DbError::InvalidInput(
                    "backup verification failed: staged database row counts differ from the manifest"
                        .to_string(),
                ));
            }
            Ok(())
        })();
        if let Err(e) = write_result {
            let _ = std::fs::remove_file(&tmp_dest);
            return Err(e);
        }
        // Durable rename (M1): flush the destination directory so
        // the rename itself survives a power loss. A failed flush
        // fails the backup rather than reporting an unproven file
        // as safely stored.
        crate::durability::rename_and_sync_dir(&tmp_dest, dest).map_err(|e| {
            let _ = std::fs::remove_file(&tmp_dest);
            DbError::InvalidInput(format!("could not finalise backup file: {e}"))
        })?;
        let _ = crate::paths::restrict_file_permissions(dest);
        Ok(report)
    }

    /// Read-only preview of a backup file: full structural,
    /// checksum, and size validation, plus a schema-compatibility
    /// verdict from the staged database (M9), without touching live
    /// data. The full preflight (integrity, schema shape,
    /// attachment cross-check) still runs inside
    /// [`Db::restore_backup`].
    pub fn inspect_backup(archive_path: &Path) -> Result<crate::backup::BackupInfo> {
        crate::backup::inspect_archive(archive_path, CURRENT_SCHEMA_VERSION)
            .map_err(DbError::InvalidInput)
    }

    /// Restore a backup archive, replacing the current data.
    ///
    /// Phases, in order — nothing live is touched before phase 1
    /// and 2 have fully succeeded:
    /// 1. Preflight: validate the archive (structure, manifest,
    ///    checksums, sizes) into a staging directory; open the
    ///    staged database and run `integrity_check` +
    ///    `foreign_key_check`; reject a schema newer than this
    ///    build; cross-check the archive's attachment entries
    ///    against the staged database's attachment rows (M5);
    ///    migrate an older staged schema with the normal
    ///    migration runner, then checkpoint it so the single `.db`
    ///    file is self-contained; verify the staged database has
    ///    the expected tables and columns for the current schema
    ///    (M4) and that migration did not change row counts
    ///    (except where a migration legitimately creates rows —
    ///    see below).
    /// 2. Safety copy: write a pre-restore backup of the current
    ///    state into `backups/` (kept after a successful restore,
    ///    so the restore can be undone by restoring it). If the
    ///    current database cannot be backed up — e.g. it is
    ///    corrupt — the restore normally aborts here. With
    ///    `allow_raw_recovery` (only via the explicit-confirmation
    ///    command, M7) the current files are instead preserved as
    ///    a raw, unvalidated recovery copy, which is *not* a valid
    ///    `.tjbackup` and is kept indefinitely.
    /// 3. Swap: drop the live connection (closing the database
    ///    file — required on Windows, where an open file cannot be
    ///    replaced), install the staged files, reopen the live
    ///    database on the new file, run migrations (no-op when
    ///    already current), and verify integrity + foreign keys +
    ///    row counts against the manifest. On any failure in this
    ///    phase the safety backup is installed instead, the
    ///    original connection reopened, and the rolled-back
    ///    database verified the same way (M2). If the rollback
    ///    also fails, the app best-effort reopens the on-disk
    ///    database and verifies it (H1) rather than silently
    ///    serving the dummy in-memory database; only if that too
    ///    fails is the app left in an explicitly unrecovered
    ///    state, with ordinary operations refused.
    ///
    /// The caller (see `commands::restore_backup`) refreshes the
    /// hook state files from the restored settings and the frontend
    /// reloads all lists, so the UI reflects the restored data
    /// without restarting the app. The frontend must also reload
    /// lists after a *failed* restore: the live database may have
    /// been recovered to either the pre-restore or the restored
    /// state, and stale pre-restore data must not keep showing as
    /// though it were current.
    pub fn restore_backup(&self, archive_path: &Path) -> Result<RestoreReport> {
        self.restore_backup_with_options(archive_path, false)
    }

    /// [`Db::restore_backup`] with the raw-recovery option (M7).
    /// `allow_raw_recovery` must only be true when the user has
    /// explicitly confirmed restoring without a validated safety
    /// backup — it is set by the separate
    /// `restore_backup_with_raw_recovery` command, never by the
    /// default restore path.
    pub fn restore_backup_with_options(
        &self,
        archive_path: &Path,
        allow_raw_recovery: bool,
    ) -> Result<RestoreReport> {
        use crate::backup as bk;
        self.ensure_usable()?;
        let data_dir = self.data_dir();
        let staging = tempfile::tempdir().map_err(|e| {
            DbError::InvalidInput(format!("could not create staging directory: {e}"))
        })?;
        // --- phase 1: preflight (live data untouched) ---
        let manifest = bk::validate_archive_to_dir(archive_path, staging.path())
            .map_err(DbError::InvalidInput)?;
        let staged_db = staging.path().join(bk::DATABASE_ENTRY_PATH);
        let (staged_schema, _) =
            bk::check_database_file(&staged_db).map_err(DbError::InvalidInput)?;
        if staged_schema != manifest.schema_version {
            return Err(DbError::InvalidInput(format!(
                "backup manifest says schema version {}, but its database reports {staged_schema}; the backup is inconsistent",
                manifest.schema_version
            )));
        }
        if staged_schema > CURRENT_SCHEMA_VERSION {
            return Err(DbError::InvalidInput(format!(
                "backup was made by a newer TechJournal (schema version {staged_schema}); this app supports up to schema version {CURRENT_SCHEMA_VERSION}. Update the app to restore it"
            )));
        }
        if staged_schema < 1 {
            return Err(DbError::InvalidInput(
                "backup database has no schema version; it is not a TechJournal database"
                    .to_string(),
            ));
        }
        // Attachment entries must match the staged database's rows
        // (M5) — checked before any migration, since migrations do
        // not touch attachment rows.
        bk::validate_attachment_cross_check(staging.path(), &manifest)
            .map_err(DbError::InvalidInput)?;
        let migrated_from = if staged_schema < CURRENT_SCHEMA_VERSION {
            // Run the normal migrations on the staged copy only.
            // Dropping the temporary Db closes its connection.
            let staged_db_handle = Db::open(&staged_db)?;
            drop(staged_db_handle);
            bk::checkpoint_database_file(&staged_db).map_err(DbError::InvalidInput)?;
            let (after_schema, _) =
                bk::check_database_file(&staged_db).map_err(DbError::InvalidInput)?;
            if after_schema != CURRENT_SCHEMA_VERSION {
                return Err(DbError::InvalidInput(format!(
                    "migrating the backup from schema {staged_schema} did not reach schema {CURRENT_SCHEMA_VERSION} (stopped at {after_schema})"
                )));
            }
            Some(staged_schema)
        } else {
            bk::checkpoint_database_file(&staged_db).map_err(DbError::InvalidInput)?;
            None
        };
        // Schema shape (M4): the staged database must have the
        // expected tables and columns for the current schema now
        // that any migration has run. `schema_migrations` alone
        // is not trusted — a database claiming the current version
        // but missing tables or columns is rejected here, before
        // anything is installed.
        bk::validate_schema_shape(&staged_db).map_err(DbError::InvalidInput)?;
        // Migration must not change row counts — except in
        // `schema_migrations` itself, which legitimately grows by
        // one row per applied migration. (A real older backup's
        // manifest counts it at the old version, so comparing it
        // here would reject every migrated restore.) The
        // migration-0010 tables are allowed to be absent from the
        // staged counts when the backup predates them: migration
        // 0010 creates them (and backfills one active period per
        // in-progress session), so an older backup whose manifest
        // never listed them must not be rejected for that. A
        // counted table that is missing for any other reason is a
        // failure (L9), not a skip.
        let staged_counts_after = bk::check_database_file(&staged_db)
            .map_err(DbError::InvalidInput)?
            .1;
        bk::compare_record_counts(
            &manifest.record_counts,
            &staged_counts_after,
            &["schema_migrations"],
            &[
                "session_active_periods",
                "command_groups",
                "command_group_commands",
            ],
        )
        .map_err(DbError::InvalidInput)?;

        // --- phase 2: safety copy of the current state ---
        let backups_dir = data_dir.join("backups");
        std::fs::create_dir_all(&backups_dir)?;
        let safety_name = format!(
            "pre-restore-{}-{}.{}",
            now_utc().replace([':', 'T'], "-").replace('Z', ""),
            &new_uuid()[..8],
            bk::BACKUP_FILE_EXTENSION
        );
        let safety_path = backups_dir.join(safety_name);
        let mut raw_recovery_path: Option<String> = None;
        let mut warnings: Vec<String> = Vec::new();
        if let Err(safety_err) = self.create_backup(&safety_path) {
            if !allow_raw_recovery {
                return Err(DbError::InvalidInput(format!(
                    "could not write the pre-restore safety backup (restore aborted, current data untouched): {safety_err}. If your current database is damaged and cannot be backed up, you can restore anyway with explicit confirmation: the app will first keep a raw, unvalidated copy of your current files (not a valid backup file) — use the restore option that keeps a raw recovery copy."
                )));
            }
            // M7: the live database cannot be backed up normally
            // (typically because it is corrupt), and the user has
            // explicitly confirmed proceeding. Preserve the current
            // files as a raw recovery copy — never a validated
            // `.tjbackup`, never labelled as one — and keep it
            // indefinitely. If even the raw copy cannot be made,
            // abort: there must always be a preserved copy before
            // any destructive step.
            let raw_dir = backups_dir.join(format!(
                "raw-recovery-{}-{}",
                now_utc().replace([':', 'T'], "-").replace('Z', ""),
                &new_uuid()[..8]
            ));
            write_raw_recovery_copy(&data_dir, &self.db_path, &raw_dir).map_err(|raw_err| {
                DbError::InvalidInput(format!(
                    "could not write the pre-restore safety backup ({safety_err}) and could not preserve a raw recovery copy either ({raw_err}); restore aborted, current data untouched"
                ))
            })?;
            warnings.push(format!(
                "The pre-restore safety copy is a raw, unvalidated copy of your previous files at {} (not a valid .tjbackup backup file): your previous database could not be backed up normally. The raw copy is kept indefinitely — do not delete it until you are sure the restored data is correct.",
                raw_dir.display()
            ));
            raw_recovery_path = Some(raw_dir.to_string_lossy().to_string());
        }

        // --- phase 3: swap + install + verify, with rollback ---
        // The drain lock is taken before the connection lock (lock
        // order is always drain_lock, then conn): it serialises
        // the swap against the background drain and against a
        // concurrent backup's queue rotation, so no drain can
        // ingest the old queue into the new database (or vice
        // versa) mid-swap.
        let _drain_guard = self.drain_lock.lock().expect("drain mutex poisoned");
        // The install closure re-reads the armed fault on every
        // call: a one-shot fault is cleared before the rollback
        // reinstall (below), so the rollback sees it as disarmed.
        let install = |staging_dir: &Path| -> Result<()> {
            let fault = self
                .install_fault
                .lock()
                .expect("install_fault mutex poisoned")
                .map(|(f, _)| f);
            install_staged_backup(staging_dir, &data_dir, &self.db_path, fault)
        };
        let reopen = |conn_guard: &mut std::sync::MutexGuard<'_, Connection>| -> Result<()> {
            let mut new_conn = open_connection_at(&self.db_path)?;
            Self::run_migrations_conn(&mut new_conn)?;
            **conn_guard = new_conn;
            Ok(())
        };

        let mut guard = self.conn.lock().expect("db mutex poisoned");
        // Close the live connection first: on Windows the open
        // database file cannot be replaced, and on every platform
        // the old connection must not keep pointing at the replaced
        // file. A dummy in-memory connection holds the slot while
        // files are swapped, so no other thread can use a stale
        // connection in the meantime.
        let old_conn = std::mem::replace(
            &mut *guard,
            Connection::open_in_memory().map_err(DbError::from)?,
        );
        drop(old_conn);
        let swap_result = (|| -> Result<()> {
            install(staging.path())?;
            reopen(&mut guard)?;
            verify_live_database(&guard, &manifest.record_counts)?;
            Ok(())
        })();
        if let Err(swap_err) = swap_result {
            // A one-shot fault has fired on the install above:
            // clear it before the rollback reinstall, so the
            // rollback can succeed. A sticky fault stays armed
            // and fires on the rollback too (the H1 path).
            {
                let mut slot = self
                    .install_fault
                    .lock()
                    .expect("install_fault mutex poisoned");
                if let Some((_, sticky)) = *slot {
                    if !sticky {
                        *slot = None;
                    }
                }
            }
            // Roll back to the pre-restore safety backup: install
            // it from a fresh staging directory, then reopen, then
            // verify the rolled-back database the same way a
            // successful install is verified (M2) — a rollback
            // that reports success must have been checked.
            let rollback = (|| -> Result<()> {
                let rb_staging = tempfile::tempdir().map_err(|e| {
                    DbError::InvalidInput(format!("could not create rollback staging: {e}"))
                })?;
                let rb_manifest = bk::validate_archive_to_dir(&safety_path, rb_staging.path())
                    .map_err(DbError::InvalidInput)?;
                let rb_db = rb_staging.path().join(bk::DATABASE_ENTRY_PATH);
                bk::checkpoint_database_file(&rb_db).map_err(DbError::InvalidInput)?;
                bk::validate_schema_shape(&rb_db).map_err(DbError::InvalidInput)?;
                bk::validate_attachment_cross_check(rb_staging.path(), &rb_manifest)
                    .map_err(DbError::InvalidInput)?;
                install(rb_staging.path())?;
                reopen(&mut guard)?;
                verify_live_database(&guard, &rb_manifest.record_counts)?;
                Ok(())
            })();
            return match rollback {
                Ok(()) => Err(DbError::InvalidInput(format!(
                    "restore failed and the previous data was put back: {swap_err}"
                ))),
                Err(rb_err) => {
                    // H1: the rollback failed too. Never leave the
                    // app silently operating against the dummy
                    // in-memory database. Best-effort reopen the
                    // on-disk database and verify it; the error
                    // says which data is live. Only if the reopen
                    // also fails is the app left in an explicitly
                    // unrecovered state — with the safety backup
                    // path, and ordinary operations refused.
                    match self.recover_live_database(&mut guard, &manifest, &safety_path) {
                        Ok(recovered_state) => Err(DbError::InvalidInput(format!(
                            "restore failed ({swap_err}) and automatic rollback also failed ({rb_err}). The live database was recovered by reopening the database file on disk: {recovered_state}. Check that your data looks right. Your data before the restore is preserved in the safety backup at {}; restore it with the Restore Backup action if anything is wrong",
                            safety_path.display()
                        ))),
                        Err(rec_err) => {
                            let detail = format!(
                                "restore failed ({swap_err}); automatic rollback also failed ({rb_err}); and the live database could not be reopened ({rec_err}). The app is in an unrecovered state: restart it and restore the safety backup at {} with the Restore Backup action. Do not enter new data until then — anything written now would be lost on restart",
                                safety_path.display()
                            );
                            *self
                                .unrecovered
                                .lock()
                                .expect("unrecovered mutex poisoned") = Some(detail.clone());
                            Err(DbError::InvalidInput(detail))
                        }
                    }
                }
            };
        }
        drop(guard);
        drop(_drain_guard);
        let _ = crate::paths::restrict_file_permissions(&self.db_path);
        Ok(RestoreReport {
            schema_version: CURRENT_SCHEMA_VERSION,
            migrated_from,
            restored_from_created_at: manifest.created_at,
            attachment_count: manifest.attachments.len(),
            record_counts: manifest.record_counts,
            pre_restore_backup_path: safety_path.to_string_lossy().to_string(),
            raw_recovery_path,
            warnings,
        })
    }

    /// Best-effort recovery of the live database after a restore
    /// failure whose rollback also failed (H1). Reopens the
    /// on-disk database file — never creating a fresh empty one:
    /// a missing live file is an unrecoverable error, not a
    /// reason to invent an empty database — runs migrations
    /// (no-op when current) and verifies integrity + foreign keys
    /// before the reopened connection replaces the dummy. Returns
    /// a description of which data the reopened database holds
    /// (the restored backup's, the pre-restore safety copy's, or
    /// neither — i.e. possibly mixed), so the error can state the
    /// recovery state honestly instead of claiming the original
    /// installation was restored.
    fn recover_live_database(
        &self,
        guard: &mut std::sync::MutexGuard<'_, Connection>,
        manifest: &crate::backup::BackupManifest,
        safety_path: &Path,
    ) -> Result<String> {
        use crate::backup as bk;
        if !self.db_path.is_file() {
            return Err(DbError::InvalidInput(format!(
                "the live database file {} is missing",
                self.db_path.display()
            )));
        }
        let mut new_conn = open_connection_at(&self.db_path)?;
        Self::run_migrations_conn(&mut new_conn)?;
        check_live_integrity(&new_conn)?;
        let counts = bk::table_counts(&new_conn);
        let state = if bk::compare_record_counts(
            &manifest.record_counts,
            &counts,
            &["schema_migrations"],
            &[],
        )
        .is_ok()
        {
            "the live database holds the restored backup's data".to_string()
        } else if let Ok(safety_manifest) = read_archive_manifest(safety_path) {
            if bk::compare_record_counts(
                &safety_manifest.record_counts,
                &counts,
                &["schema_migrations"],
                &[],
            )
            .is_ok()
            {
                "the live database holds the pre-restore data".to_string()
            } else {
                "the live database holds data matching neither the backup nor the pre-restore safety copy, so it may be mixed — compare it with the safety backup before trusting it"
                    .to_string()
            }
        } else {
            "the live database could be reopened and passes its integrity check, but its contents could not be compared with the safety backup".to_string()
        };
        **guard = new_conn;
        Ok(state)
    }
}

// ------------------------------------------- backup & restore helpers
/// Open a connection on `path` with the same pragmas as
/// [`Db::open`]. Used by restore to reopen the live database after
/// its file has been replaced.
fn open_connection_at(path: &Path) -> Result<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    let _ = crate::paths::restrict_file_permissions(path);
    Ok(conn)
}

/// Check a live database connection's integrity and foreign keys
/// (no row-count comparison). Used wherever a database must be
/// proven usable before it is trusted — after a restore install,
/// after a rollback, and after the best-effort reopen of the
/// on-disk database (H1).
fn check_live_integrity(conn: &Connection) -> Result<()> {
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integrity != "ok" {
        return Err(DbError::InvalidInput(format!(
            "database fails integrity_check: {integrity}"
        )));
    }
    let violations: i64 =
        conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })?;
    if violations > 0 {
        return Err(DbError::InvalidInput(format!(
            "database has {violations} foreign-key violation(s)"
        )));
    }
    Ok(())
}

/// Verify a live database connection against the expected
/// (manifest) row counts: integrity + foreign keys + counts. A
/// counted table missing from the live database is a failure
/// (L9); only `schema_migrations` is exempt (it grows by one row
/// per applied migration).
fn verify_live_database(
    conn: &Connection,
    expected: &std::collections::BTreeMap<String, i64>,
) -> Result<()> {
    use crate::backup as bk;
    check_live_integrity(conn)?;
    let counts = bk::table_counts(conn);
    bk::compare_record_counts(expected, &counts, &["schema_migrations"], &[])
        .map_err(DbError::InvalidInput)?;
    Ok(())
}

/// Read an archive's manifest (fully validating it, including
/// checksums) without keeping the extraction. Used to compare a
/// recovered live database against the safety backup's counts.
fn read_archive_manifest(archive_path: &Path) -> Result<crate::backup::BackupManifest> {
    use crate::backup as bk;
    let staging = tempfile::tempdir()
        .map_err(|e| DbError::InvalidInput(format!("could not create staging directory: {e}")))?;
    bk::validate_archive_to_dir(archive_path, staging.path()).map_err(DbError::InvalidInput)
}

/// Preserve the current data as a raw recovery copy (M7) when a
/// validated safety backup cannot be written — typically because
/// the live database is corrupt. The live database file and its
/// `-wal`/`-shm` sidecars, the attachment tree, the queue file and
/// any leftover drain files are copied byte-for-byte into
/// `raw_dir`, with a README explaining what the copy is and how to
/// recover from it manually. Nothing here validates SQLite: the
/// copy is explicitly *not* a `.tjbackup` and is never labelled
/// as one. It is kept indefinitely and never deleted
/// automatically. Symlinks in the attachment tree are skipped and
/// recorded in the README, never followed. A failure to copy the
/// database file itself aborts the whole copy — proceeding
/// without any preserved copy is never acceptable.
fn write_raw_recovery_copy(data_dir: &Path, db_path: &Path, raw_dir: &Path) -> Result<()> {
    if !db_path.is_file() {
        return Err(DbError::InvalidInput(format!(
            "live database file {} is missing; nothing to preserve",
            db_path.display()
        )));
    }
    std::fs::create_dir_all(raw_dir)?;
    let _ = crate::paths::restrict_dir_permissions(raw_dir);
    let mut copied: Vec<String> = Vec::new();
    let mut skipped_symlinks: Vec<String> = Vec::new();
    for suffix in ["", "-wal", "-shm"] {
        let src = PathBuf::from(format!("{}{suffix}", db_path.display()));
        if src.is_file() {
            std::fs::copy(&src, raw_dir.join(format!("techjournal.db{suffix}")))?;
            copied.push(format!("database/techjournal.db{suffix}"));
        }
    }
    let attachments_dir = data_dir.join("attachments");
    if attachments_dir.is_dir() {
        copy_dir_raw(
            &attachments_dir,
            &raw_dir.join("attachments"),
            &mut skipped_symlinks,
        )?;
        copied.push("attachments/ (whole tree)".to_string());
    }
    let queue_dir = data_dir.join("activity-queue");
    if queue_dir.is_dir() {
        let dst_queue = raw_dir.join("activity-queue");
        std::fs::create_dir_all(&dst_queue)?;
        for entry in std::fs::read_dir(&queue_dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if (name == "commands.jsonl"
                || (name.starts_with("commands.drain-") && name.ends_with(".jsonl")))
                && entry.file_type()?.is_file()
            {
                std::fs::copy(entry.path(), dst_queue.join(name.as_ref()))?;
                copied.push(format!("activity-queue/{name}"));
            }
        }
    }
    let readme = format!(
        "RAW RECOVERY COPY — not a TechJournal backup file.\n\
         \n\
         This directory is a byte-for-byte copy of TechJournal's live data files, made at {} because the\n\
         live database could not be backed up normally (it is probably damaged). It is NOT a .tjbackup\n\
         file and cannot be restored with the Restore Backup action.\n\
         \n\
         Contents preserved:\n{}\n\
         \n\
         Symlinks skipped (never followed):\n{}\n\
         \n\
         How to recover manually: quit TechJournal completely, then copy the files back into the\n\
         app data directory (database/techjournal.db, database/techjournal.db-wal and\n\
         -shm if present, the attachments/ tree, and the activity-queue/ files), replacing the\n\
         damaged files, and reopen the app. If the database itself is damaged beyond use, the\n\
         attachments and queued commands here are still recoverable individually.\n\
         \n\
         This copy is kept indefinitely and is never deleted automatically. Do not delete it until\n\
         you are sure the restored data is correct.\n",
        now_utc(),
        copied
            .iter()
            .map(|c| format!("  - {c}"))
            .collect::<Vec<_>>()
            .join("\n"),
        if skipped_symlinks.is_empty() {
            "  (none)".to_string()
        } else {
            skipped_symlinks
                .iter()
                .map(|s| format!("  - {s}"))
                .collect::<Vec<_>>()
                .join("\n")
        },
    );
    let readme_path = raw_dir.join("RECOVERY-README.txt");
    std::fs::write(&readme_path, readme)?;
    let readme_file = std::fs::File::open(&readme_path)?;
    crate::durability::sync_file(&readme_file)?;
    crate::durability::sync_dir_tree(raw_dir)?;
    Ok(())
}

/// Copy a directory tree recursively (files only), skipping
/// symlinks — recording them in `skipped_symlinks` — rather than
/// following them. Used for the raw recovery copy (M7), where
/// following a link out of the data directory would be wrong and
/// failing the whole copy over one link would be worse.
fn copy_dir_raw(src: &Path, dst: &Path, skipped_symlinks: &mut Vec<String>) -> Result<()> {
    std::fs::create_dir_all(dst)
        .map_err(|e| DbError::InvalidInput(format!("could not create {}: {e}", dst.display())))?;
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rel = dir.strip_prefix(src).unwrap_or(Path::new(""));
        let target_dir = dst.join(rel);
        std::fs::create_dir_all(&target_dir).map_err(|e| {
            DbError::InvalidInput(format!("could not create {}: {e}", target_dir.display()))
        })?;
        for entry in std::fs::read_dir(&dir)
            .map_err(|e| DbError::InvalidInput(format!("could not list {}: {e}", dir.display())))?
        {
            let entry = entry.map_err(|e| {
                DbError::InvalidInput(format!("could not list {}: {e}", dir.display()))
            })?;
            let file_type = entry.file_type().map_err(|e| {
                DbError::InvalidInput(format!("could not stat {}: {e}", entry.path().display()))
            })?;
            if file_type.is_symlink() {
                skipped_symlinks.push(entry.path().display().to_string());
                continue;
            }
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                let target = target_dir.join(entry.file_name());
                std::fs::copy(entry.path(), &target).map_err(|e| {
                    DbError::InvalidInput(format!(
                        "could not copy {} to {}: {e}",
                        entry.path().display(),
                        target.display()
                    ))
                })?;
            }
        }
    }
    Ok(())
}

/// Count files under `attachments_dir` that no attachment row
/// references (relative path, `/`-separated, not in `rel_paths`).
/// A missing directory counts as zero orphans.
fn count_orphaned_attachment_files(attachments_dir: &Path, rel_paths: &[String]) -> usize {
    use std::collections::HashSet;
    let known: HashSet<&str> = rel_paths.iter().map(|s| s.as_str()).collect();
    if !attachments_dir.is_dir() {
        return 0;
    }
    let mut count = 0;
    let mut stack = vec![attachments_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                let rel = entry
                    .path()
                    .strip_prefix(attachments_dir)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                if !known.contains(rel.as_str()) {
                    count += 1;
                }
            }
        }
    }
    count
}

/// Install a staged backup (a directory produced by
/// `backup::validate_archive_to_dir`) as the live data:
///
/// * `database/techjournal.db` is copied to a temp file in the
///   database directory and renamed over the live file (the old
///   file and its `-wal`/`-shm` sidecars are removed first — the
///   live connection has already been closed by the caller, which
///   is what makes this safe on Windows, where an open file cannot
///   be replaced). The temp copy is flushed to disk before the
///   rename, and the database directory is flushed after it (M1).
/// * `attachments/` is swapped by rename: the staged tree is
///   copied to a fresh directory, flushed, the current tree is
///   renamed aside, the fresh tree is renamed into place, and the
///   old tree is deleted. The rename swap is the commit point for
///   the attachment tree; a failure before it leaves the old tree
///   in place, a failure after it is repaired by the caller's
///   rollback (which reinstalls the safety backup the same way).
/// * the queue file is installed the same way as the database
///   (temp + rename), or removed when the backup has none — a
///   restore replaces the queue, it never merges with it.
///   Leftover drain files (`commands.drain-*.jsonl`) from the
///   previous installation are removed too (M6): they hold
///   pre-restore commands that must not reappear in the restored
///   database on the next drain.
///
/// The database is installed LAST: it is the source of truth for
/// which attachment files and queue lines exist. A crash between
/// the attachment swap and the database install can still leave
/// an inconsistent tree; that window is small, and the safety
/// backup in `backups/` (written before the swap) is the recovery
/// path — see `Db::restore_backup` and docs/BACKUP_AND_RESTORE.md.
///
/// `fault` is the test-only injection point (M2): when set, the
/// install fails at the named point after that phase has completed,
/// so the caller's rollback path can be exercised end to end.
fn install_staged_backup(
    staging_dir: &Path,
    data_dir: &Path,
    db_path: &Path,
    fault: Option<InstallFault>,
) -> Result<()> {
    use crate::backup as bk;
    let staged_db = staging_dir.join(bk::DATABASE_ENTRY_PATH);
    if !staged_db.is_file() {
        return Err(DbError::InvalidInput(format!(
            "staged backup has no database file: {}",
            staged_db.display()
        )));
    }
    let attachments_dir = data_dir.join("attachments");
    let staged_attachments = staging_dir.join("attachments");
    let queue_path = data_dir.join("activity-queue").join("commands.jsonl");
    let staged_queue = staging_dir.join(bk::QUEUE_ENTRY_PATH);

    // Attachments first: copy the staged tree to a fresh directory
    // in the data directory, then swap by rename.
    let fresh_attachments = data_dir.join(format!("attachments.new-{}", new_uuid()));
    let old_attachments = data_dir.join(format!("attachments.old-{}", new_uuid()));
    if staged_attachments.is_dir() {
        bk::copy_dir_recursive(&staged_attachments, &fresh_attachments)
            .map_err(DbError::InvalidInput)?;
        // Durability (M1): flush the fresh tree before it is
        // renamed into place.
        crate::durability::sync_dir_tree(&fresh_attachments).map_err(|e| {
            let _ = std::fs::remove_dir_all(&fresh_attachments);
            DbError::InvalidInput(format!("could not flush the staged attachment tree: {e}"))
        })?;
    } else {
        std::fs::create_dir_all(&fresh_attachments)?;
    }
    let attachments_swapped = (|| -> Result<()> {
        if attachments_dir.exists() {
            std::fs::rename(&attachments_dir, &old_attachments)?;
        }
        match std::fs::rename(&fresh_attachments, &attachments_dir) {
            Ok(()) => Ok(()),
            Err(e) => {
                // Put the old tree back if it was moved aside.
                if old_attachments.exists() {
                    let _ = std::fs::rename(&old_attachments, &attachments_dir);
                }
                Err(e.into())
            }
        }
    })();
    if let Err(e) = attachments_swapped {
        let _ = std::fs::remove_dir_all(&fresh_attachments);
        return Err(e);
    }
    if old_attachments.exists() {
        let _ = std::fs::remove_dir_all(&old_attachments);
    }
    // Flush the data directory so both attachment renames are
    // durable (M1). A failed flush fails the install — the caller
    // rolls back — rather than leaving an unproven tree in place.
    crate::durability::sync_dir(data_dir)?;
    let _ = crate::paths::restrict_dir_permissions(&attachments_dir);
    if fault == Some(InstallFault::AfterAttachments) {
        return Err(DbError::InvalidInput(
            "injected install failure after the attachment swap (test fault)".to_string(),
        ));
    }

    // Queue: install, or remove when the backup has none.
    let queue_dir = data_dir.join("activity-queue");
    std::fs::create_dir_all(&queue_dir)?;
    if staged_queue.is_file() {
        let tmp_queue = queue_dir.join(format!(".commands.jsonl.tmp-{}", new_uuid()));
        std::fs::copy(&staged_queue, &tmp_queue)?;
        // Owner-only from creation (L2) and flushed before the
        // rename (M1).
        let _ = crate::paths::restrict_file_permissions(&tmp_queue);
        {
            let tmp_file = std::fs::File::open(&tmp_queue)?;
            crate::durability::sync_file(&tmp_file)?;
        }
        let _ = std::fs::remove_file(&queue_path);
        if let Err(e) = crate::durability::rename_and_sync_dir(&tmp_queue, &queue_path) {
            let _ = std::fs::remove_file(&tmp_queue);
            return Err(DbError::InvalidInput(format!(
                "could not install the restored queue: {e}"
            )));
        }
        let _ = crate::paths::restrict_file_permissions(&queue_path);
    } else {
        let _ = std::fs::remove_file(&queue_path);
    }
    // A restore replaces the queue, never merges with it (M6):
    // leftover drain files from the previous installation hold
    // pre-restore commands — remove them, and any stale queue
    // temp files, so the next drain cannot resurrect them into
    // the restored database.
    for file in leftover_drain_files(&queue_dir) {
        let _ = std::fs::remove_file(&file);
    }
    if let Ok(entries) = std::fs::read_dir(&queue_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(".commands.jsonl.tmp-") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if fault == Some(InstallFault::AfterQueue) {
        return Err(DbError::InvalidInput(
            "injected install failure after the queue install (test fault)".to_string(),
        ));
    }

    // Database last (see the doc comment above).
    let db_dir = db_path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(db_dir)?;
    let tmp_db = db_dir.join(format!(".techjournal.db.tmp-{}", new_uuid()));
    std::fs::copy(&staged_db, &tmp_db)?;
    // Owner-only from creation (L2) and flushed before the rename
    // (M1): the installed database must be durable, not merely
    // renamed into place.
    let _ = crate::paths::restrict_file_permissions(&tmp_db);
    {
        let tmp_file = std::fs::File::open(&tmp_db)?;
        crate::durability::sync_file(&tmp_file)?;
    }
    for suffix in ["", "-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{suffix}", db_path.display()));
        let _ = std::fs::remove_file(sidecar);
    }
    if let Err(e) = crate::durability::rename_and_sync_dir(&tmp_db, db_path) {
        let _ = std::fs::remove_file(&tmp_db);
        return Err(DbError::InvalidInput(format!(
            "could not install the restored database: {e}"
        )));
    }
    if fault == Some(InstallFault::AfterDatabase) {
        return Err(DbError::InvalidInput(
            "injected install failure after the database install (test fault)".to_string(),
        ));
    }
    let _ = crate::paths::restrict_file_permissions(db_path);
    Ok(())
}

// ------------------------------------------- insert helpers (take &Connection)
// These take a Connection (or Transaction, which derefs to it) so the seed
// routine can call them inside a single transaction.
pub(crate) fn insert_device(conn: &Connection, input: &NewDevice) -> Result<Device> {
    let id = new_uuid();
    let now = now_utc();
    let status = input.status.clone().unwrap_or_else(|| "active".into());
    conn.execute(
        "INSERT INTO devices (id, nickname, platform, os_version, hardware_info, device_identifier,
                              raw_identifier, first_observed_at, last_observed_at, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            id,
            input.nickname,
            input.platform,
            input.os_version,
            opt_json(&input.hardware_info),
            input.device_identifier,
            input.raw_identifier,
            input.first_observed_at,
            input.last_observed_at,
            status,
            now,
            now,
        ],
    )?;
    Ok(Device {
        id,
        nickname: input.nickname.clone(),
        platform: input.platform.clone(),
        os_version: input.os_version.clone(),
        hardware_info: input.hardware_info.clone(),
        device_identifier: input.device_identifier.clone(),
        raw_identifier: input.raw_identifier.clone(),
        first_observed_at: input.first_observed_at.clone(),
        last_observed_at: input.last_observed_at.clone(),
        status,
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn insert_journal_entry(
    conn: &Connection,
    input: &NewJournalEntry,
) -> Result<JournalEntry> {
    validate_entry_title(&input.title)?;
    validate_entry_type(&input.entry_type)?;
    if let Some(status) = &input.status {
        validate_entry_status(status)?;
    }
    // A bogus device/session id must be a readable validation error,
    // not a raw SQLite foreign-key failure — same wording as the
    // session-update path. Checked before any database write.
    if let Some(device_id) = &input.device_id {
        check_device_exists(conn, device_id)?;
    }
    if let Some(session_id) = &input.session_id {
        check_session_exists(conn, session_id)?;
    }
    let id = new_uuid();
    let now = now_utc();
    let source = input.source.clone().unwrap_or_else(|| "manual".into());
    let status = input.status.clone().unwrap_or_else(|| "draft".into());
    let file_paths_json = match &input.file_paths {
        None => None,
        Some(paths) => Some(serde_json::to_string(paths).map_err(DbError::Json)?),
    };
    conn.execute(
        "INSERT INTO journal_entries (id, device_id, title, entry_type, description, reason, procedure,
                                     outcome, commands, file_paths, session_id, source, status, occurred_at,
                                     created_at, updated_at, recovery_instructions)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            id,
            input.device_id,
            input.title,
            input.entry_type,
            input.description,
            input.reason,
            input.procedure,
            input.outcome,
            input.commands,
            file_paths_json,
            input.session_id,
            source,
            status,
            input.occurred_at,
            now,
            now,
            input.recovery_instructions,
        ],
    )?;
    Ok(JournalEntry {
        id,
        device_id: input.device_id.clone(),
        title: input.title.clone(),
        entry_type: input.entry_type.clone(),
        description: input.description.clone(),
        reason: input.reason.clone(),
        procedure: input.procedure.clone(),
        outcome: input.outcome.clone(),
        recovery_instructions: input.recovery_instructions.clone(),
        commands: input.commands.clone(),
        file_paths: input.file_paths.clone(),
        session_id: input.session_id.clone(),
        source,
        status,
        occurred_at: input.occurred_at.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

/// Enforce "one active session per device": if another session with
/// the given device is currently `in_progress`, return an error
/// naming it. `exclude_id` skips the session being updated — a
/// session never conflicts with itself. Sessions with no device
/// are never active, so they are never checked.
fn ensure_no_active_session_for_device(
    conn: &Connection,
    device_id: &str,
    exclude_id: Option<&str>,
) -> Result<()> {
    let conflict: Option<(String, String)> = conn
        .query_row(
            "SELECT id, title FROM experiment_sessions
             WHERE device_id = ?1 AND status = 'in_progress'
               AND (?2 IS NULL OR id <> ?2)
             ORDER BY started_at ASC LIMIT 1",
            params![device_id, exclude_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((id, title)) = conflict {
        return Err(DbError::InvalidInput(format!(
            "device already has an active session: \"{title}\" ({id}) — close it before starting another"
        )));
    }
    Ok(())
}

/// Open a new active period for a session, starting at
/// `started_at`. Called when a session is created `in_progress` or
/// reopened. A session has at most one open period at a time:
/// closing ends the open one before a reopen opens a new one.
fn open_active_period(conn: &Connection, session_id: &str, started_at: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO session_active_periods (session_id, started_at, ended_at)
         VALUES (?1, ?2, NULL)",
        params![session_id, started_at],
    )?;
    Ok(())
}

/// Close every open active period for a session, ending them at
/// `ended_at`. A no-op when the session has no open period (a
/// pre-migration session closed before the backfill, or a session
/// created through a path that never opened one).
fn close_active_periods(conn: &Connection, session_id: &str, ended_at: &str) -> Result<()> {
    conn.execute(
        "UPDATE session_active_periods SET ended_at = ?2
         WHERE session_id = ?1 AND ended_at IS NULL",
        params![session_id, ended_at],
    )?;
    Ok(())
}

/// Automatically link a newly ingested command to the active
/// session for its device, if any. The rule is a pure function of
/// stored timestamps: the command's device must be the session's
/// primary device, and `occurred_at` must fall inside one of the
/// session's active periods (`started_at <= occurred_at < ended_at`,
/// or `ended_at` NULL while the session is active). Because the
/// decision uses `occurred_at` (when the command ran) and not the
/// drain time, a command captured during a session but drained
/// after it closed still links, and a command captured while the
/// session was closed but drained after a reopen does not. At most
/// one session can match (one active session per device, and a
/// session's periods never overlap), so `LIMIT 1` is a safety net,
/// not a tie-break.
fn auto_associate_command(
    conn: &Connection,
    command_id: &str,
    device_id: &str,
    occurred_at: &str,
    now: &str,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO experiment_session_commands (session_id, command_id, created_at)
         SELECT s.id, ?2, ?4 FROM experiment_sessions s
         JOIN session_active_periods p ON p.session_id = s.id
         WHERE s.device_id = ?1
           AND p.started_at <= ?3
           AND (p.ended_at IS NULL OR ?3 < p.ended_at)
         ORDER BY p.started_at ASC LIMIT 1",
        params![device_id, command_id, occurred_at, now],
    )?;
    Ok(())
}

pub(crate) fn insert_session(
    conn: &Connection,
    input: &NewExperimentSession,
) -> Result<ExperimentSession> {
    // Validate before any database work, so a bad title/status is a
    // readable validation error and no row is inserted.
    validate_session_input(&input.title, input.status.as_deref())?;
    // A bogus device id must be a readable validation error, not a
    // raw SQLite foreign-key failure — same wording as the
    // session-update path.
    if let Some(device_id) = &input.device_id {
        check_device_exists(conn, device_id)?;
    }
    let id = new_uuid();
    let now = now_utc();
    let status = input.status.clone().unwrap_or_else(|| "in_progress".into());
    // A new session starts now unless the caller says otherwise (the
    // seed backfills a historical start). `started_at` is never left
    // NULL for a session created through this path.
    let started_at = input.started_at.clone().unwrap_or_else(|| now.clone());
    conn.execute(
        "INSERT INTO experiment_sessions (id, device_id, title, objective, description, status,
                                         started_at, completed_at, outcome, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            id,
            input.device_id,
            input.title,
            input.objective,
            input.description,
            status,
            started_at,
            input.completed_at,
            input.outcome,
            now,
            now,
        ],
    )?;
    // An in_progress session is active from its start: open its
    // first active period, so commands captured on its device from
    // now on are automatically associated. A session created ended
    // gets no period — it never auto-associates.
    // (The dev seed creates its one session as `ended`, so it
    // opens no period.)
    if status == "in_progress" {
        open_active_period(conn, &id, &started_at)?;
    }
    Ok(ExperimentSession {
        id,
        device_id: input.device_id.clone(),
        title: input.title.clone(),
        objective: input.objective.clone(),
        description: input.description.clone(),
        status,
        started_at: Some(started_at),
        completed_at: input.completed_at.clone(),
        outcome: input.outcome.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn insert_change(conn: &Connection, input: &NewChangeRecord) -> Result<ChangeRecord> {
    let id = new_uuid();
    let now = now_utc();
    let disposition = input
        .disposition
        .clone()
        .unwrap_or_else(|| "unknown".into());
    conn.execute(
        "INSERT INTO change_records (id, device_id, session_id, journal_entry_id, target, action, outcome,
                                    disposition, command, before_state, after_state, undo_instructions,
                                    occurred_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            id,
            input.device_id,
            input.session_id,
            input.journal_entry_id,
            input.target,
            input.action,
            input.outcome,
            disposition,
            input.command,
            input.before_state,
            input.after_state,
            input.undo_instructions,
            input.occurred_at,
            now,
            now,
        ],
    )?;
    Ok(ChangeRecord {
        id,
        device_id: input.device_id.clone(),
        session_id: input.session_id.clone(),
        journal_entry_id: input.journal_entry_id.clone(),
        target: input.target.clone(),
        action: input.action.clone(),
        outcome: input.outcome.clone(),
        disposition,
        command: input.command.clone(),
        before_state: input.before_state.clone(),
        after_state: input.after_state.clone(),
        undo_instructions: input.undo_instructions.clone(),
        occurred_at: input.occurred_at.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn insert_configuration(
    conn: &Connection,
    input: &NewConfiguration,
) -> Result<Configuration> {
    let id = new_uuid();
    let now = now_utc();
    let status = input.status.clone().unwrap_or_else(|| "unknown".into());
    let verification_status = input
        .verification_status
        .clone()
        .unwrap_or_else(|| "unverified".into());
    let value_text = input.value.to_string();
    conn.execute(
        "INSERT INTO configurations (id, device_id, source_change_id, name, category, value, status,
                                    verification_status, verified_at, effective_from, effective_until,
                                    created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            id,
            input.device_id,
            input.source_change_id,
            input.name,
            input.category,
            value_text,
            status,
            verification_status,
            input.verified_at,
            input.effective_from,
            input.effective_until,
            now,
            now,
        ],
    )?;
    Ok(Configuration {
        id,
        device_id: input.device_id.clone(),
        source_change_id: input.source_change_id.clone(),
        name: input.name.clone(),
        category: input.category.clone(),
        value: input.value.clone(),
        status,
        verification_status,
        verified_at: input.verified_at.clone(),
        effective_from: input.effective_from.clone(),
        effective_until: input.effective_until.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn insert_software(conn: &Connection, input: &NewSoftware) -> Result<Software> {
    let id = new_uuid();
    let now = now_utc();
    conn.execute(
        "INSERT INTO software (id, name, description, purpose, official_website, why_useful, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            input.name,
            input.description,
            input.purpose,
            input.official_website,
            input.why_useful,
            now,
            now,
        ],
    )?;
    Ok(Software {
        id,
        name: input.name.clone(),
        description: input.description.clone(),
        purpose: input.purpose.clone(),
        official_website: input.official_website.clone(),
        why_useful: input.why_useful.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn insert_installation(
    conn: &Connection,
    input: &NewSoftwareInstallation,
) -> Result<SoftwareInstallation> {
    let id = new_uuid();
    let now = now_utc();
    let status = input.status.clone().unwrap_or_else(|| "unknown".into());
    conn.execute(
        "INSERT INTO software_installations (id, software_id, device_id, version, status, installed_at,
                                            removed_at, last_verified_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id,
            input.software_id,
            input.device_id,
            input.version,
            status,
            input.installed_at,
            input.removed_at,
            input.last_verified_at,
            now,
            now,
        ],
    )?;
    Ok(SoftwareInstallation {
        id,
        software_id: input.software_id.clone(),
        device_id: input.device_id.clone(),
        version: input.version.clone(),
        status,
        installed_at: input.installed_at.clone(),
        removed_at: input.removed_at.clone(),
        last_verified_at: input.last_verified_at.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn insert_knowledge_item(
    conn: &Connection,
    input: &NewKnowledgeItem,
) -> Result<KnowledgeItem> {
    let id = new_uuid();
    let now = now_utc();
    conn.execute(
        "INSERT INTO knowledge_items (id, kind, title, content, platform, source_url, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            input.kind,
            input.title,
            input.content,
            input.platform,
            input.source_url,
            now,
            now,
        ],
    )?;
    Ok(KnowledgeItem {
        id,
        kind: input.kind.clone(),
        title: input.title.clone(),
        content: input.content.clone(),
        platform: input.platform.clone(),
        source_url: input.source_url.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn insert_attachment(conn: &Connection, input: &NewAttachment) -> Result<Attachment> {
    let id = new_uuid();
    let now = now_utc();
    conn.execute(
        "INSERT INTO attachments (id, original_filename, relative_path, mime_type, size_bytes, sha256, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            input.original_filename,
            input.relative_path,
            input.mime_type,
            input.size_bytes,
            input.sha256,
            now,
            now,
        ],
    )?;
    Ok(Attachment {
        id,
        original_filename: input.original_filename.clone(),
        relative_path: input.relative_path.clone(),
        mime_type: input.mime_type.clone(),
        size_bytes: input.size_bytes,
        sha256: input.sha256.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn get_or_create_tag_conn(conn: &Connection, name: &str) -> Result<Tag> {
    let existing: Option<Tag> = conn
        .query_row(
            "SELECT id, name, created_at, updated_at FROM tags WHERE name = ?1 COLLATE NOCASE",
            params![name],
            row_tag,
        )
        .optional()?;
    if let Some(tag) = existing {
        return Ok(tag);
    }
    let id = new_uuid();
    let now = now_utc();
    conn.execute(
        "INSERT INTO tags (id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, name, now, now],
    )?;
    Ok(Tag {
        id,
        name: name.to_string(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn insert_relationship(
    conn: &Connection,
    input: &NewEntryRelationship,
) -> Result<EntryRelationship> {
    let id = new_uuid();
    let now = now_utc();
    conn.execute(
        "INSERT INTO entry_relationships (id, from_entry_id, to_entry_id, relationship_type, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, input.from_entry_id, input.to_entry_id, input.relationship_type, now, now],
    )?;
    Ok(EntryRelationship {
        id,
        from_entry_id: input.from_entry_id.clone(),
        to_entry_id: input.to_entry_id.clone(),
        relationship_type: input.relationship_type.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

/// Link an entry to each named tag (creating tags that do not exist
/// yet). Names are trimmed; empty names are skipped; duplicates are
/// harmless (`INSERT OR IGNORE` on the link, case-insensitive lookup on
/// the tag). Takes a `Connection` so callers can run it inside a
/// transaction with the entry insert/update.
///
/// A tag name longer than 100 characters is rejected instead of stored:
/// tag names are UI chips, and an unbounded name is either a paste
/// accident or a pathological input. The rejection happens here, inside
/// the caller's transaction, so a bad tag rolls back the whole
/// entry/tag operation rather than leaving a half-applied update.
fn link_tags_tx(conn: &Connection, entry_id: &str, tags: &[String]) -> Result<()> {
    for name in tags {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        if name.chars().count() > 100 {
            return Err(DbError::InvalidInput(format!(
                "tag name is longer than 100 characters ({} characters)",
                name.chars().count()
            )));
        }
        let tag = get_or_create_tag_conn(conn, name)?;
        conn.execute(
            "INSERT OR IGNORE INTO journal_entry_tags (journal_entry_id, tag_id) VALUES (?1, ?2)",
            params![entry_id, tag.id],
        )?;
    }
    Ok(())
}

/// Make a user-supplied file name safe to use as one path component:
/// keep letters, digits, `.`, `-`, `_`; replace anything else with `_`.
/// The stored name is always prefixed with a UUID (see
/// [`Db::add_attachment_for_entry`]), so collisions are impossible even
/// if two different originals sanitise to the same string.
fn sanitise_filename(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Avoid hidden files / dot-only names and overlong components.
    while out.starts_with('.') {
        out.remove(0);
    }
    if out.is_empty() {
        out.push_str("file");
    }
    if out.len() > 100 {
        out.truncate(100);
    }
    out
}

/// Real SHA-256 of a file's bytes, hex-encoded, streamed so large
/// attachments do not have to fit in memory.
fn sha256_of_file(path: &Path) -> Result<String> {
    use sha2::Digest;
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let hash = hasher.finalize();
    Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
}

/// Best-effort MIME type from a file extension. Unknown extensions get
/// `None` rather than a guessed `application/octet-stream`, so the UI
/// never claims to know more than it does.
fn guess_mime_type(filename: &str) -> Option<String> {
    let ext = filename.rsplit('.').next()?.to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "md" => "text/markdown",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        _ => return None,
    };
    Some(mime.to_string())
}

/// Build a safe FTS5 MATCH expression: split the query into word tokens and
/// AND them as quoted phrases. Returns an empty string when there is nothing
/// searchable, so callers can skip the query entirely.
fn fts_query(query: &str) -> String {
    query
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\""))
        .collect::<Vec<_>>()
        .join(" AND ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_utc_is_iso8601_utc() {
        let ts = now_utc();
        assert!(ts.ends_with('Z'), "expected trailing Z: {ts}");
        assert_eq!(ts.len(), 20, "expected YYYY-MM-DDTHH:MM:SSZ: {ts}");
        assert!(chrono::DateTime::parse_from_rfc3339(&ts.replace('Z', "+00:00")).is_ok());
    }

    #[test]
    fn new_uuid_is_v4_and_unique() {
        let a = new_uuid();
        let b = new_uuid();
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(
            a.chars().nth(14),
            Some('4'),
            "version nibble must be 4: {a}"
        );
        assert!(uuid::Uuid::parse_str(&a).is_ok());
    }

    #[test]
    fn fts_query_quotes_and_ands_terms() {
        assert_eq!(fts_query("iCloud junction"), "\"iCloud\" AND \"junction\"");
        assert_eq!(fts_query("mklink /J"), "\"mklink\" AND \"J\"");
        // Operators and quotes in user input are neutralised into separators.
        assert_eq!(fts_query("a OR b"), "\"a\" AND \"OR\" AND \"b\"");
        assert_eq!(fts_query("   "), "");
    }
}
