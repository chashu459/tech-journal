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
    /// Canonical identity (lowercase, no trailing `.local`) used to
    /// match captured commands.
    pub device_identifier: Option<String>,
    /// The hostname exactly as the machine reported it at
    /// registration (e.g. `MacBook.local`), for display and
    /// troubleshooting. Backfilled from `device_identifier` for rows
    /// created before migration 0007.
    pub raw_identifier: Option<String>,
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
    pub raw_identifier: Option<String>,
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
    pub raw_identifier: Option<String>,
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

/// Experiment session lifecycle statuses: in progress, or ended.
/// A session is a period of work, not a task that succeeds or
/// fails (migration 0011) — there is no successful/failed/abandoned
/// verdict any more. `ended` covers every way a session can stop.
pub const SESSION_STATUSES: [&str; 2] = ["in_progress", "ended"];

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
    /// Captured commands explicitly linked to this entry, oldest
    /// first. Separate from the entry's free-text `commands` field,
    /// which is manually authored text and is never merged with
    /// these rows.
    pub commands: Vec<CommandActivity>,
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
    /// The retrospective text (migration 0004 added the column as
    /// "outcome", the summary of the final result; migration 0011
    /// redefined it — it is now free-form notes about the work,
    /// editable any time, and never a verdict). NULL while no
    /// retrospective has been written.
    pub outcome: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Result of starting a session immediately: the session, and
/// whether it was just created (`true`) or was already active for
/// the device (`false` — the existing session is returned, never a
/// duplicate).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartSessionResult {
    pub session: ExperimentSession,
    pub created: bool,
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
    /// Normally None on creation — a new session has no
    /// retrospective yet.
    pub outcome: Option<String>,
}

/// All-`Option` patch struct for sessions: `None` means "leave this
/// field unchanged", following the `UpdateJournalEntry` convention.
/// Two exceptions, both documented on
/// [`crate::db::Db::update_experiment_session`]: `clear_device_id`
/// sets the primary device to NULL, and `clear_outcome` sets the
/// retrospective to NULL (sending an empty outcome string does the
/// same). A clear flag wins over a supplied value for the same field,
/// and a value discarded by its clear flag is not validated.
/// `started_at` is deliberately NOT patchable: ending preserves it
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
    /// The session's combined command list: directly linked commands
    /// plus commands inherited through its entries, deduplicated
    /// with their sources attached (see [`SessionCommand`]).
    pub commands: Vec<SessionCommand>,
    /// The session's retrospective command groups, in creation
    /// order. A group is organization, not association: it never
    /// creates a link, and deleting a group never deletes commands.
    pub groups: Vec<CommandGroup>,
}

/// One retrospective command group: a named bucket inside a single
/// session, for organizing that session's commands after the work
/// is done (e.g. "Initial installation", "Failed experiments").
/// Session-scoped — a group never spans sessions — and a command
/// belongs to at most one group per session (move semantics).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandGroup {
    pub id: String,
    pub session_id: String,
    pub title: String,
    pub description: Option<String>,
    pub created_at: String,
    pub updated_at: String,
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

// ------------------------------------------------------- CommandActivity
/// One captured interactive terminal command: an observation that
/// something was executed — not a journal entry, not a change record
/// (see docs/DECISIONS.md, "Command capture"). Terminal output is
/// never stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandActivity {
    pub id: String,
    /// Resolved device row, if the reporting machine is registered.
    /// NULL when it is not (yet) — see `device_identifier`.
    pub device_id: Option<String>,
    /// Raw hostname the hook reported. Kept even when `device_id` is
    /// NULL so the origin is still visible and debuggable.
    pub device_identifier: Option<String>,
    pub command_text: String,
    /// When the command finished, UTC ISO-8601.
    pub occurred_at: String,
    /// Milliseconds the command ran, when the shell can measure it
    /// (zsh only — bash/PowerShell hooks see the finish, not the start).
    pub duration_ms: Option<i64>,
    pub working_directory: Option<String>,
    /// "zsh" | "bash" | "powershell" | "cmd".
    pub shell: String,
    pub shell_version: Option<String>,
    /// Process exit code, when the shell reports one.
    pub exit_code: Option<i64>,
    /// "success" | "failed" | "unknown". "unknown" means the shell
    /// could not determine an outcome (e.g. a PowerShell cmdlet,
    /// which does not set $LASTEXITCODE).
    pub status: String,
    /// Groups commands from one shell process; plain text, no FK.
    pub terminal_session_id: Option<String>,
    /// Which integration wrote the record, e.g. "zsh-hook/1".
    pub source: String,
    /// Starred at ingestion when the command matched the important
    /// list in force then, or starred manually later. Stored, not
    /// computed: changing the important list never changes stars on
    /// already-stored commands.
    pub important: bool,
    /// Monotonic insertion sequence (migration 0008): the list orders
    /// by `occurred_at DESC, seq DESC`, so commands in the same
    /// second appear in the order they were drained. Historical rows
    /// were backfilled with `seq = rowid` (original insertion order).
    pub seq: i64,
    pub created_at: String,
    pub updated_at: String,
}

/// The shells a hook can report. "cmd" is listed because the schema
/// allows it; no CMD integration ships in Phase 1 (it has no hook
/// mechanism — see docs/DECISIONS.md).
pub const COMMAND_SHELLS: [&str; 4] = ["zsh", "bash", "powershell", "cmd"];

/// Command outcome statuses.
pub const COMMAND_STATUSES: [&str; 3] = ["success", "failed", "unknown"];

/// One line of the queue file (`activity-queue/commands.jsonl`), as a
/// shell hook writes it. Field names are snake_case in JSON, matching
/// the queue format the hooks produce. `id` is a UUID the hook
/// generates; the drain rejects a line whose id is not a UUID, so a
/// duplicate or malformed line can never create a second row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueuedCommand {
    pub id: String,
    pub device_identifier: Option<String>,
    pub command_text: String,
    pub occurred_at: String,
    pub duration_ms: Option<i64>,
    pub working_directory: Option<String>,
    pub shell: String,
    pub shell_version: Option<String>,
    pub exit_code: Option<i64>,
    pub status: String,
    pub terminal_session_id: Option<String>,
    pub source: String,
}

/// Optional filters for the Activity list. Every field is optional;
/// an absent (or empty) field does not filter. `query` is a
/// case-insensitive substring match on command text and working
/// directory (LIKE, not FTS — the list is small and the query is
/// user-typed). Dates are ISO-8601 strings compared against
/// `occurred_at`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommandFilters {
    pub device_id: Option<String>,
    pub shell: Option<String>,
    pub status: Option<String>,
    /// Only commands starred at ingestion or manually (see
    /// `CommandActivity.important`).
    pub important_only: Option<bool>,
    /// Include commands hidden by the ignore list (see
    /// `command_matches_ignore`). Absent or false: ignored commands
    /// are excluded from the list. True: they are returned like any
    /// other row, so the Activity view can offer a "Show ignored"
    /// toggle.
    pub include_ignored: Option<bool>,
    pub query: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub terminal_session_id: Option<String>,
    /// Max rows returned (default 500). `offset` pages through older rows.
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// One entry a session command is inherited through: the command is
/// linked to this journal entry, and the entry belongs to the
/// session. The title is carried in the read model so the session
/// view can name its sources (and navigate to them) without a second
/// query.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCommandEntry {
    pub entry_id: String,
    pub title: String,
}

/// One command in a session's combined command list, with its
/// association sources attached. A command is listed once even when
/// it has several sources: `direct` is true when the user linked it
/// straight to the session, and `via_entries` names every entry in
/// the session it is linked through (possibly empty). The two kinds
/// of association are stored independently (see the 0009 migration)
/// and only combined at read time, so removing the direct link
/// leaves the inherited visibility intact, and vice versa.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCommand {
    pub command: CommandActivity,
    pub direct: bool,
    pub via_entries: Vec<SessionCommandEntry>,
    /// The id of this session's group the command belongs to, if
    /// any. Group membership is per session: the same command can
    /// be grouped differently (or not at all) in another session.
    pub group_id: Option<String>,
}

/// Collection preferences, stored in `app_settings` as JSON values.
/// Opt-in: `enabled` defaults to false, and the hooks check the
/// state file the app writes from these settings before recording
/// anything — so disabling/pausing works even while the app is closed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CollectionSettings {
    pub enabled: bool,
    pub paused: bool,
    /// Substring patterns: a command containing any of these is not
    /// recorded. Matched by the hook, so excluded text never reaches
    /// the queue file.
    pub exclude_commands: Vec<String>,
    /// Directory prefixes: a command run under any of these is not
    /// recorded.
    pub exclude_directories: Vec<String>,
    /// Substring patterns: a command containing any of these is
    /// starred when it is ingested. Evaluated once, at ingestion —
    /// changing the lists later never changes stars on commands
    /// already stored. Display-only: importance never changes what
    /// is collected.
    pub important_commands: Vec<String>,
    /// Directory prefixes: a command run under any of these is
    /// starred when it is ingested. Same ingestion-time semantics.
    pub important_directories: Vec<String>,
    /// Token-prefix patterns (see `command_matches_ignore` in
    /// db.rs): a command whose tokens start with any of these is
    /// hidden from the normal Activity view. Display-only — the
    /// commands are still captured and stored, and the hooks never
    /// see this list (no state-file delivery).
    pub ignore_commands: Vec<String>,
}

/// Result of draining the command queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueDrainReport {
    /// Lines successfully stored as new rows.
    pub ingested: i64,
    /// Lines whose id already existed — skipped, not an error.
    pub duplicates: i64,
    /// Lines rejected (malformed JSON, failed validation, or not
    /// valid UTF-8) — skipped and counted, never left to poison
    /// the queue.
    pub invalid: i64,
    /// Oldest lines dropped because the queue exceeded its cap.
    pub dropped_overflow: i64,
    /// Lines still waiting after the drain: the live queue file
    /// plus any leftover drain files. A partial line counts as one.
    pub remaining: i64,
}

impl QueueDrainReport {
    /// Add another report's counts into this one. `remaining` is
    /// not accumulated: the caller recomputes it from the files at
    /// the end of the drain.
    pub fn add_assign(&mut self, other: QueueDrainReport) {
        self.ingested += other.ingested;
        self.duplicates += other.duplicates;
        self.invalid += other.invalid;
        self.dropped_overflow += other.dropped_overflow;
    }
}

/// Status of one shell integration, for the Settings view.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellIntegrationStatus {
    /// "zsh" | "bash" | "powershell" | "cmd".
    pub shell: String,
    /// Human label, e.g. "Zsh (macOS)".
    pub label: String,
    /// Whether the integration is installed (script present AND the
    /// shell's rc/profile sources it).
    pub installed: bool,
    /// Version of the installed script, when installed.
    pub installed_version: Option<String>,
    /// Version this build of the app ships.
    pub bundled_version: String,
    /// Where the integration script lives.
    pub script_path: String,
    /// rc/profile files the integration hooks into.
    pub rc_paths: Vec<String>,
    /// False when this shell cannot be integrated on this OS
    /// (PowerShell on non-Windows, CMD everywhere in Phase 1).
    pub supported: bool,
    /// Why it is unsupported, when `supported` is false.
    pub support_note: Option<String>,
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

// ---------------------------------------------------------- Backup & Restore
/// Result of a successful `create_backup`: what was written, where,
/// and what it contains. `path` is the destination the user chose.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupReport {
    pub path: String,
    pub created_at: String,
    pub schema_version: i64,
    pub database_size_bytes: u64,
    pub attachment_count: usize,
    pub attachment_bytes: u64,
    pub queue_included: bool,
    pub orphaned_attachment_files: usize,
    pub total_size_bytes: u64,
}

/// Result of a successful `restore_backup`. `migrated_from` is set
/// when the backup's schema was older than this build's and the
/// normal migrations ran on the staged copy. The pre-restore
/// safety backup is kept at `pre_restore_backup_path` (inside the
/// app's `backups/` directory) — it is the state the restore
/// replaced, kept so a bad restore can be undone by restoring it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreReport {
    pub schema_version: i64,
    pub migrated_from: Option<i64>,
    pub restored_from_created_at: String,
    pub attachment_count: usize,
    pub record_counts: std::collections::BTreeMap<String, i64>,
    pub pre_restore_backup_path: String,
    /// Set only when the restore proceeded with a raw recovery
    /// copy instead of a validated safety backup (M7): the
    /// directory holding the raw, unvalidated copy of the previous
    /// files. It is *not* a `.tjbackup` file and cannot be restored
    /// with the Restore Backup action.
    pub raw_recovery_path: Option<String>,
    /// Non-fatal problems found after the restore itself succeeded
    /// (e.g. the hook state files could not be rewritten).
    pub warnings: Vec<String>,
}

/// The state of the live database connection (H1). `usable` is
/// false only after a restore failed, its rollback failed, and
/// reopening the on-disk database also failed; `detail` then
/// names the safety backup and what to do next.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseStatus {
    pub usable: bool,
    pub detail: Option<String>,
}
