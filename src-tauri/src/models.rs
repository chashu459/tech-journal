//! Domain models for TechJournal.
//!
//! Conventions:
//! * `id` is always a UUID string, generated in Rust when a record is
//!   created — never by the database.
//! * Timestamps are ISO-8601 UTC strings (`2026-12-04T20:00:00Z`).
//! * `New*` structs are what callers (and Tauri commands) accept: no `id`,
//!   no timestamps. `Update*` structs are all-`Option` patch structs.
//! * `hardware_info` / configuration `value` are `serde_json::Value` in
//!   Rust and TEXT with a `json_valid()` CHECK in SQLite.

use serde::{Deserialize, Serialize};

// ------------------------------------------------------------------ Device
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub nickname: String,
    pub platform: String,
    pub os_version: Option<String>,
    pub hardware_info: Option<serde_json::Value>,
    pub device_identifier: Option<String>,
    pub first_observed_at: Option<String>,
    pub last_observed_at: Option<String>,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewDevice {
    pub nickname: String,
    pub platform: String,
    pub os_version: Option<String>,
    pub hardware_info: Option<serde_json::Value>,
    pub device_identifier: Option<String>,
    pub first_observed_at: Option<String>,
    pub last_observed_at: Option<String>,
    /// Defaults to "active" when None.
    pub status: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateDevice {
    pub nickname: Option<String>,
    pub platform: Option<String>,
    pub os_version: Option<String>,
    pub hardware_info: Option<serde_json::Value>,
    pub device_identifier: Option<String>,
    pub first_observed_at: Option<String>,
    pub last_observed_at: Option<String>,
    pub status: Option<String>,
}

// ------------------------------------------------------------ JournalEntry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntry {
    pub id: String,
    pub device_id: Option<String>,
    pub title: String,
    pub entry_type: String,
    pub description: Option<String>,
    pub reason: Option<String>,
    pub procedure: Option<String>,
    pub outcome: Option<String>,
    /// How to undo or repair this change (migration 0003). Entry-level
    /// recovery notes; change_records carry their own undo_instructions
    /// per attempted change.
    pub recovery_instructions: Option<String>,
    /// Multiline text, stored only — the application NEVER executes it.
    pub commands: Option<String>,
    /// File paths the user recorded, as a JSON array of strings.
    pub file_paths: Option<Vec<String>>,
    /// Direct link to an experiment session (migration 0002). Null means
    /// the entry is not tied to any session.
    pub session_id: Option<String>,
    pub source: String,
    pub status: String,
    pub occurred_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewJournalEntry {
    pub device_id: Option<String>,
    pub title: String,
    pub entry_type: String,
    pub description: Option<String>,
    pub reason: Option<String>,
    pub procedure: Option<String>,
    pub outcome: Option<String>,
    pub recovery_instructions: Option<String>,
    pub commands: Option<String>,
    pub file_paths: Option<Vec<String>>,
    pub session_id: Option<String>,
    /// Defaults to "manual" when None.
    pub source: Option<String>,
    /// Defaults to "draft" when None.
    pub status: Option<String>,
    pub occurred_at: Option<String>,
}

/// All-`Option` patch struct: `None` means "leave this field unchanged".
/// That means a patch CANNOT clear a field to NULL by omission. The two
/// exceptions are the explicit clear flags below: setting
/// `clear_device_id` / `clear_session_id` to `true` sets that column to
/// NULL. A clear flag wins over a supplied value for the same field,
/// and a value discarded by its clear flag is not validated. Text fields are cleared by sending an empty string (stored as
/// `""`, which the detail view treats the same as absent); `file_paths`
/// is cleared by sending an empty array. This keeps the patch semantics
/// simple and explicit instead of overloading `null` to mean both
/// "unchanged" and "clear".
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateJournalEntry {
    pub device_id: Option<String>,
    pub title: Option<String>,
    pub entry_type: Option<String>,
    pub description: Option<String>,
    pub reason: Option<String>,
    pub procedure: Option<String>,
    pub outcome: Option<String>,
    pub recovery_instructions: Option<String>,
    pub commands: Option<String>,
    pub file_paths: Option<Vec<String>>,
    pub session_id: Option<String>,
    pub source: Option<String>,
    pub status: Option<String>,
    pub occurred_at: Option<String>,
    #[serde(default)]
    pub clear_device_id: bool,
    #[serde(default)]
    pub clear_session_id: bool,
}

/// The six standard entry types (stable ids; labels live in the frontend).
/// `entry_type` is validated against this list on create/update.
pub const ENTRY_TYPES: [&str; 6] = [
    "system_change",
    "troubleshooting",
    "software_discovery",
    "configuration",
    "technical_knowledge",
    "general_note",
];

pub const ENTRY_STATUSES: [&str; 3] = ["draft", "published", "archived"];

/// Experiment session lifecycle statuses: in progress, or one of the
/// three terminal results a closed session ends in (see
/// docs/DECISIONS.md, "Experiment Session design decisions"). There is
/// no separate "archived" session state.
pub const SESSION_STATUSES: [&str; 4] = ["in_progress", "successful", "failed", "abandoned"];

/// One related entry, as returned by the detail view: the other entry's
/// id and title, the relationship type, and which direction it runs in
/// relative to the entry being viewed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelatedEntry {
    pub entry_id: String,
    pub title: String,
    pub relationship_type: String,
    /// "from" = this entry points at the related entry;
    /// "to" = the related entry points at this entry.
    pub direction: String,
}

/// Everything the entry-detail view needs in one call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntryDetail {
    pub entry: JournalEntry,
    pub tags: Vec<Tag>,
    pub session: Option<ExperimentSession>,
    pub attachments: Vec<Attachment>,
    pub related: Vec<RelatedEntry>,
}

/// Optional filters for the journal list. Every field is optional; an
/// absent (or empty) field does not filter. `query` is full-text search
/// (same tokeniser as `search_journal_entries`); an empty query means no
/// FTS filter. Dates are ISO-8601 strings compared against
/// `COALESCE(occurred_at, created_at)`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntryFilters {
    pub device_id: Option<String>,
    pub entry_type: Option<String>,
    pub status: Option<String>,
    pub tag: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub query: Option<String>,
}

/// Journal-entry count for one device, for the Devices page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceEntryCount {
    pub device_id: String,
    pub entry_count: i64,
}

// --------------------------------------------------------- ExperimentSession
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentSession {
    pub id: String,
    pub device_id: Option<String>,
    pub title: String,
    pub objective: Option<String>,
    pub description: Option<String>,
    pub status: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    /// Summary of the final result (migration 0004). NULL while a
    /// session is in progress; set when it closes, cleared on reopen
    /// unless a revised outcome is supplied with the reopen.
    pub outcome: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewExperimentSession {
    pub device_id: Option<String>,
    pub title: String,
    pub objective: Option<String>,
    pub description: Option<String>,
    /// Defaults to "in_progress" when None.
    pub status: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    /// Normally None on creation — a new session has no outcome yet.
    pub outcome: Option<String>,
}

/// All-`Option` patch struct for sessions: `None` means "leave this
/// field unchanged", following the `UpdateJournalEntry` convention.
/// Two exceptions, both lifecycle-driven and documented on
/// [`crate::db::Db::update_experiment_session`]: `clear_device_id`
/// sets the primary device to NULL, and `clear_outcome` sets the
/// outcome to NULL (sending an empty outcome string does the same).
/// A clear flag wins over a supplied value for the same field, and a
/// value discarded by its clear flag is not validated.
/// `started_at` is deliberately NOT patchable: closing preserves it
/// and reopening never touches it. `completed_at` is derived from
/// the status transition, never set directly by the caller.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateExperimentSession {
    pub device_id: Option<String>,
    pub title: Option<String>,
    pub objective: Option<String>,
    pub description: Option<String>,
    pub status: Option<String>,
    pub outcome: Option<String>,
    #[serde(default)]
    pub clear_device_id: bool,
    #[serde(default)]
    pub clear_outcome: bool,
}

/// Everything the session-detail view needs in one call: the session
/// plus its entries in timeline order (see
/// [`crate::db::Db::list_journal_entries_for_session`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentSessionDetail {
    pub session: ExperimentSession,
    pub entries: Vec<JournalEntry>,
    pub entry_count: i64,
}

/// Journal-entry count for one session, for the Experiments list.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionEntryCount {
    pub session_id: String,
    pub entry_count: i64,
}

// -------------------------------------------------------------- ChangeRecord
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeRecord {
    pub id: String,
    pub device_id: Option<String>,
    pub session_id: Option<String>,
    pub journal_entry_id: Option<String>,
    pub target: String,
    pub action: String,
    /// What happened when attempted: attempted / succeeded / failed.
    pub outcome: String,
    /// What is true now: unknown / active / reverted / superseded.
    /// Independent of `outcome` — see the schema comment in 0001_initial.sql.
    pub disposition: String,
    pub command: Option<String>,
    pub before_state: Option<String>,
    pub after_state: Option<String>,
    pub undo_instructions: Option<String>,
    pub occurred_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewChangeRecord {
    pub device_id: Option<String>,
    pub session_id: Option<String>,
    pub journal_entry_id: Option<String>,
    pub target: String,
    pub action: String,
    pub outcome: String,
    /// Defaults to "unknown" when None.
    pub disposition: Option<String>,
    pub command: Option<String>,
    pub before_state: Option<String>,
    pub after_state: Option<String>,
    pub undo_instructions: Option<String>,
    pub occurred_at: Option<String>,
}

// -------------------------------------------------------------- Configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Configuration {
    pub id: String,
    pub device_id: Option<String>,
    pub source_change_id: Option<String>,
    pub name: String,
    pub category: Option<String>,
    pub value: serde_json::Value,
    pub status: String,
    pub verification_status: String,
    pub verified_at: Option<String>,
    pub effective_from: Option<String>,
    pub effective_until: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewConfiguration {
    pub device_id: Option<String>,
    pub source_change_id: Option<String>,
    pub name: String,
    pub category: Option<String>,
    pub value: serde_json::Value,
    /// Defaults to "unknown" when None.
    pub status: Option<String>,
    /// Defaults to "unverified" when None. A configuration is NEVER
    /// verified merely because a command ran.
    pub verification_status: Option<String>,
    pub verified_at: Option<String>,
    pub effective_from: Option<String>,
    pub effective_until: Option<String>,
}

// ------------------------------------------------------------------ Software
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Software {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub purpose: Option<String>,
    pub official_website: Option<String>,
    pub why_useful: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewSoftware {
    pub name: String,
    pub description: Option<String>,
    pub purpose: Option<String>,
    pub official_website: Option<String>,
    pub why_useful: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoftwareInstallation {
    pub id: String,
    pub software_id: String,
    pub device_id: String,
    pub version: Option<String>,
    pub status: String,
    pub installed_at: Option<String>,
    pub removed_at: Option<String>,
    pub last_verified_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewSoftwareInstallation {
    pub software_id: String,
    pub device_id: String,
    pub version: Option<String>,
    /// Defaults to "unknown" when None.
    pub status: Option<String>,
    pub installed_at: Option<String>,
    pub removed_at: Option<String>,
    pub last_verified_at: Option<String>,
}

// -------------------------------------------------------------- KnowledgeItem
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub content: String,
    pub platform: Option<String>,
    pub source_url: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewKnowledgeItem {
    pub kind: String,
    pub title: String,
    pub content: String,
    pub platform: Option<String>,
    pub source_url: Option<String>,
}

// ---------------------------------------------------------------- Attachment
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub original_filename: String,
    /// Path relative to the attachments/ directory. Never absolute.
    pub relative_path: String,
    pub mime_type: Option<String>,
    pub size_bytes: Option<i64>,
    pub sha256: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewAttachment {
    pub original_filename: String,
    pub relative_path: String,
    pub mime_type: Option<String>,
    pub size_bytes: Option<i64>,
    pub sha256: Option<String>,
}

// ------------------------------------------------------------------------ Tag
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
}

// ---------------------------------------------------------- EntryRelationship
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryRelationship {
    pub id: String,
    pub from_entry_id: String,
    pub to_entry_id: String,
    pub relationship_type: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewEntryRelationship {
    pub from_entry_id: String,
    pub to_entry_id: String,
    pub relationship_type: String,
}
