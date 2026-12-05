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
    /// Defaults to "manual" when None.
    pub source: Option<String>,
    /// Defaults to "draft" when None.
    pub status: Option<String>,
    pub occurred_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateJournalEntry {
    pub device_id: Option<String>,
    pub title: Option<String>,
    pub entry_type: Option<String>,
    pub description: Option<String>,
    pub reason: Option<String>,
    pub procedure: Option<String>,
    pub outcome: Option<String>,
    pub source: Option<String>,
    pub status: Option<String>,
    pub occurred_at: Option<String>,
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
