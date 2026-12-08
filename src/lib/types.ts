// Mirror of the Rust structs in src-tauri/src/models.rs. Field names and
// shapes must match exactly — Tauri passes these as JSON. If the Rust
// side changes, change this file in the same commit.

export interface Device {
  id: string;
  nickname: string;
  platform: string; // "windows" | "macos"
  os_version: string | null;
  hardware_info: unknown | null; // JSON value
  device_identifier: string | null;
  // The hostname exactly as the machine reported it at registration
  // (e.g. "MacBook.local"); device_identifier is the canonical form.
  raw_identifier: string | null;
  first_observed_at: string | null;
  last_observed_at: string | null;
  status: string; // "active" | "retired"
  created_at: string;
  updated_at: string;
}

export interface NewDevice {
  nickname: string;
  platform: string;
  os_version: string | null;
  hardware_info: unknown | null;
  device_identifier: string | null;
  raw_identifier: string | null;
  first_observed_at: string | null;
  last_observed_at: string | null;
  status: string | null;
}

export interface UpdateDevice {
  nickname?: string | null;
  platform?: string | null;
  os_version?: string | null;
  hardware_info?: unknown | null;
  device_identifier?: string | null;
  raw_identifier?: string | null;
  first_observed_at?: string | null;
  last_observed_at?: string | null;
  status?: string | null;
}

export interface JournalEntry {
  id: string;
  device_id: string | null;
  title: string;
  entry_type: string;
  description: string | null;
  reason: string | null;
  procedure: string | null;
  outcome: string | null;
  /** How to undo or repair this change (migration 0003). */
  recovery_instructions: string | null;
  /** Multiline text, stored only — never executed. */
  commands: string | null;
  /** File paths as a JSON array of strings. */
  file_paths: string[] | null;
  session_id: string | null;
  source: string;
  status: string; // "draft" | "published" | "archived"
  occurred_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface NewJournalEntry {
  device_id: string | null;
  title: string;
  entry_type: string;
  description: string | null;
  reason: string | null;
  procedure: string | null;
  outcome: string | null;
  recovery_instructions: string | null;
  commands: string | null;
  file_paths: string[] | null;
  session_id: string | null;
  source: string | null;
  status: string | null;
  occurred_at: string | null;
}

/**
 * Patch struct. `undefined` means "leave unchanged" — a patch cannot
 * clear a field by omission. Use `clear_device_id` / `clear_session_id`
 * to set those links to null; send an empty string to clear a text
 * field, an empty array to clear file_paths.
 */
export interface UpdateJournalEntry {
  device_id?: string | null;
  title?: string | null;
  entry_type?: string | null;
  description?: string | null;
  reason?: string | null;
  procedure?: string | null;
  outcome?: string | null;
  recovery_instructions?: string | null;
  commands?: string | null;
  file_paths?: string[] | null;
  session_id?: string | null;
  source?: string | null;
  status?: string | null;
  occurred_at?: string | null;
  clear_device_id?: boolean;
  clear_session_id?: boolean;
}

export interface Tag {
  id: string;
  name: string;
  created_at: string;
  updated_at: string;
}

export interface ExperimentSession {
  id: string;
  device_id: string | null;
  title: string;
  objective: string | null;
  description: string | null;
  /** "in_progress" | "ended" (migration 0011: a session is a
   * period of work, not a task that succeeds or fails). */
  status: string;
  started_at: string | null;
  completed_at: string | null;
  /** The session's retrospective text (migration 0004, repurposed
   * by 0011): free-form notes about the work, editable any time —
   * not a verdict, and never cleared by ending or reopening. */
  outcome: string | null;
  created_at: string;
  updated_at: string;
}

export interface NewExperimentSession {
  device_id: string | null;
  title: string;
  objective: string | null;
  description: string | null;
  status: string | null;
  started_at: string | null;
  completed_at: string | null;
  outcome: string | null;
}

/**
 * Patch struct. `undefined` means "leave unchanged". Use
 * `clear_device_id` / `clear_outcome` to set those to null; an empty
 * outcome string also clears it. Ending/reopening side effects
 * (completed_at, active periods) are computed by the backend from
 * the session's current status — the frontend never sets
 * completed_at itself, and ending never touches the retrospective.
 */
export interface UpdateExperimentSession {
  device_id?: string | null;
  title?: string | null;
  objective?: string | null;
  description?: string | null;
  status?: string | null;
  outcome?: string | null;
  clear_device_id?: boolean;
  clear_outcome?: boolean;
}

export interface ExperimentSessionDetail {
  session: ExperimentSession;
  /** Timeline entries, chronological and deterministic. */
  entries: JournalEntry[];
  entry_count: number;
  /** Combined command list: direct links plus commands inherited
   * through the session's entries, deduplicated with sources. */
  commands: SessionCommand[];
  /** The session's retrospective command groups, in creation order. */
  groups: CommandGroup[];
}

/** One retrospective command group: a named bucket inside a single
 * session, for organizing that session's commands after the work is
 * done. Session-scoped — a group never spans sessions — and a
 * command belongs to at most one group per session. */
export interface CommandGroup {
  id: string;
  session_id: string;
  title: string;
  description: string | null;
  created_at: string;
  updated_at: string;
}

export interface SessionEntryCount {
  session_id: string;
  entry_count: number;
}

export interface Attachment {
  id: string;
  original_filename: string;
  /** Path relative to the attachments/ directory. Never absolute. */
  relative_path: string;
  mime_type: string | null;
  size_bytes: number | null;
  sha256: string | null;
  created_at: string;
  updated_at: string;
}

export interface RelatedEntry {
  entry_id: string;
  title: string;
  relationship_type: string;
  /** "from" = this entry points at the related entry; "to" = reverse. */
  direction: string;
}

export interface JournalEntryDetail {
  entry: JournalEntry;
  tags: Tag[];
  session: ExperimentSession | null;
  attachments: Attachment[];
  related: RelatedEntry[];
  /** Captured commands explicitly linked to this entry, oldest first.
   * Separate from the entry's free-text `commands` field. */
  commands: CommandActivity[];
}

export interface EntryFilters {
  device_id?: string | null;
  entry_type?: string | null;
  status?: string | null;
  tag?: string | null;
  date_from?: string | null;
  date_to?: string | null;
  query?: string | null;
}

export interface DeviceEntryCount {
  device_id: string;
  entry_count: number;
}

export interface AppInfo {
  db_path: string;
  schema_version: number;
  app_data_dir: string;
}

export interface SeedReport {
  device_id: string;
  software_id: string;
  installation_id: string;
  journal_entry_id: string;
  follow_up_entry_id: string;
  session_id: string;
  change_ids: string[];
  configuration_id: string;
  knowledge_item_id: string;
  tag_ids: string[];
  relationship_id: string;
}

/** The six standard entry types (stable ids; labels are frontend-only). */
export const ENTRY_TYPES: { id: string; label: string }[] = [
  { id: "system_change", label: "System Change" },
  { id: "troubleshooting", label: "Troubleshooting" },
  { id: "software_discovery", label: "Software Discovery" },
  { id: "configuration", label: "Configuration" },
  { id: "technical_knowledge", label: "Technical Knowledge" },
  { id: "general_note", label: "General Note" },
];

export const ENTRY_TYPE_LABELS: Record<string, string> = Object.fromEntries(
  ENTRY_TYPES.map((t) => [t.id, t.label]),
);

export function entryTypeLabel(id: string): string {
  return ENTRY_TYPE_LABELS[id] ?? id;
}

/**
 * One captured interactive terminal command: an observation that
 * something was executed — not a journal entry, not a change record.
 * Terminal output is never stored.
 */
export interface CommandActivity {
  id: string;
  /** Resolved device row, if the reporting machine is registered. */
  device_id: string | null;
  /** Raw hostname the hook reported. */
  device_identifier: string | null;
  command_text: string;
  /** When the command finished, UTC ISO-8601. */
  occurred_at: string;
  /** Milliseconds the command ran, when the shell can measure it (zsh only). */
  duration_ms: number | null;
  working_directory: string | null;
  /** "zsh" | "bash" | "powershell" | "cmd". */
  shell: string;
  shell_version: string | null;
  /** Process exit code, when the shell reports one. */
  exit_code: number | null;
  /** "success" | "failed" | "unknown". */
  status: string;
  /** Groups commands from one shell process; plain text, no FK. */
  terminal_session_id: string | null;
  /** Starred at ingestion (matched the important list then) or by hand. */
  important: boolean;
  /** Monotonic insertion sequence: the list orders by occurred_at DESC, seq DESC. */
  seq: number;
  /** Which integration wrote the record, e.g. "zsh-hook/1". */
  source: string;
  created_at: string;
  updated_at: string;
}

export interface CommandFilters {
  device_id?: string | null;
  shell?: string | null;
  status?: string | null;
  /** Only starred commands. */
  important_only?: boolean | null;
  /** Include commands hidden by the ignore list. Absent/false:
   * ignored commands are excluded from the list. */
  include_ignored?: boolean | null;
  query?: string | null;
  date_from?: string | null;
  date_to?: string | null;
  terminal_session_id?: string | null;
  limit?: number | null;
  offset?: number | null;
}

/** One entry a session command is inherited through. */
export interface SessionCommandEntry {
  entry_id: string;
  title: string;
}

/**
 * One command in a session's combined command list, with its
 * association sources. `direct` is true when the user linked it
 * straight to the session; `via_entries` names every entry in the
 * session it is linked through (possibly empty). A command appears
 * once even with several sources.
 */
export interface SessionCommand {
  command: CommandActivity;
  direct: boolean;
  via_entries: SessionCommandEntry[];
  /** The id of this session's group the command belongs to, if any. */
  group_id: string | null;
}

/** Collection preferences (stored in app_settings). Opt-in: disabled by default. */
export interface CollectionSettings {
  enabled: boolean;
  paused: boolean;
  /** Substring patterns: a command containing any of these is not recorded. */
  exclude_commands: string[];
  /** Directory prefixes: a command run under any of these is not recorded. */
  exclude_directories: string[];
  /** Substring patterns: a command containing any of these is starred at ingestion. */
  important_commands: string[];
  /** Directory prefixes: a command run under any of these is starred at ingestion. */
  important_directories: string[];
  /** Token-prefix patterns: a command whose tokens start with any of
   * these is hidden from the normal Activity view. Display-only —
   * the commands are still captured and stored. */
  ignore_commands: string[];
}

export interface QueueDrainReport {
  ingested: number;
  duplicates: number;
  invalid: number;
  dropped_overflow: number;
  remaining: number;
}

export interface ShellIntegrationStatus {
  /** "zsh" | "bash" | "powershell" | "cmd". */
  shell: string;
  label: string;
  installed: boolean;
  installed_version: string | null;
  bundled_version: string;
  script_path: string;
  rc_paths: string[];
  supported: boolean;
  support_note: string | null;
}

/** Shells with an integration (stable ids; labels are frontend-only). */
export const COMMAND_SHELLS: { id: string; label: string }[] = [
  { id: "zsh", label: "Zsh" },
  { id: "bash", label: "Bash" },
  { id: "powershell", label: "PowerShell" },
  { id: "cmd", label: "Command Prompt" },
];

export const COMMAND_STATUS_LABELS: Record<string, string> = {
  success: "Success",
  failed: "Failed",
  unknown: "Unknown",
};

export function commandStatusLabel(status: string): string {
  return COMMAND_STATUS_LABELS[status] ?? status;
}

/** The two session lifecycle statuses (stable ids; labels are
 * frontend-only). Migration 0011: a session is a period of work,
 * not a task that succeeds or fails. */
export const SESSION_STATUSES: { id: string; label: string }[] = [
  { id: "in_progress", label: "In progress" },
  { id: "ended", label: "Ended" },
];

export const SESSION_STATUS_LABELS: Record<string, string> = Object.fromEntries(
  SESSION_STATUSES.map((s) => [s.id, s.label]),
);

export function sessionStatusLabel(id: string): string {
  return SESSION_STATUS_LABELS[id] ?? id;
}

/** Terminal statuses — a session in one of these is ended. */
export const SESSION_TERMINAL_STATUSES = ["ended"];

export function isSessionClosed(status: string): boolean {
  return status !== "in_progress";
}

/** Result of `start_session` (migration 0011): the session to
 * open, and whether it was just created (`created`) or was already
 * the active session for the current device (`created: false`). */
export interface StartSessionResult {
  session: ExperimentSession;
  created: boolean;
}

/** Read-only preview of a backup file (from `inspect_backup`). */
export interface BackupInfo {
  format_version: number;
  app_version: string;
  schema_version: number;
  created_at: string;
  database_size_bytes: number;
  attachment_count: number;
  attachment_bytes: number;
  queue_included: boolean;
  queue_size_bytes: number;
  total_size_bytes: number;
  record_counts: Record<string, number>;
  file_size_bytes: number;
  /** False when the staged database reports a schema newer than
   * this build (or no schema at all): the preview must warn and
   * refuse the restore instead of showing a normal summary (M9). */
  schema_compatible: boolean;
  /** Human-readable reason when `schema_compatible` is false. */
  compatibility_note: string | null;
  /** False when the staged database fails its integrity /
   * foreign-key check or cannot be opened. */
  staged_database_ok: boolean;
}

/** Result of a successful `create_backup`. */
export interface BackupReport {
  path: string;
  created_at: string;
  schema_version: number;
  database_size_bytes: number;
  attachment_count: number;
  attachment_bytes: number;
  queue_included: boolean;
  orphaned_attachment_files: number;
  total_size_bytes: number;
}

/** Result of a successful `restore_backup`. */
export interface RestoreReport {
  schema_version: number;
  migrated_from: number | null;
  restored_from_created_at: string;
  attachment_count: number;
  record_counts: Record<string, number>;
  pre_restore_backup_path: string;
  /** Set only when the restore proceeded with a raw recovery copy
   * instead of a validated safety backup (M7): the directory
   * holding the raw, unvalidated copy of the previous files. */
  raw_recovery_path: string | null;
  warnings: string[];
}

/** State of the live database connection (H1). `usable` is false
 * only after a restore failed, its rollback failed, and reopening
 * the on-disk database also failed. */
export interface DatabaseStatus {
  usable: boolean;
  detail: string | null;
}
