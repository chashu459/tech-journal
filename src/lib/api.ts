// Centralised Tauri invoke() wrappers. The frontend never calls invoke()
// directly outside this file, so a command rename or signature change
// has exactly one place to fix.

import { invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  StartSessionResult,
  Attachment,
  CollectionSettings,
  CommandActivity,
  CommandFilters,
  CommandGroup,
  DatabaseStatus,
  Device,
  DeviceEntryCount,
  EntryFilters,
  ExperimentSession,
  ExperimentSessionDetail,
  JournalEntry,
  JournalEntryDetail,
  NewDevice,
  NewExperimentSession,
  NewJournalEntry,
  BackupInfo,
  BackupReport,
  QueueDrainReport,
  RestoreReport,
  SeedReport,
  SessionEntryCount,
  ShellIntegrationStatus,
  Tag,
  UpdateDevice,
  UpdateExperimentSession,
  UpdateJournalEntry,
} from "./types";

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),

  // --- devices
  listDevices: () => invoke<Device[]>("list_devices"),
  getDevice: (id: string) => invoke<Device | null>("get_device", { id }),
  createDevice: (input: NewDevice) => invoke<Device>("create_device", { input }),
  updateDevice: (id: string, patch: UpdateDevice) =>
    invoke<Device>("update_device", { id, patch }),
  deleteDevice: (id: string) => invoke<boolean>("delete_device", { id }),
  retireDevice: (id: string) => invoke<Device>("retire_device", { id }),
  deviceEntryCounts: () => invoke<DeviceEntryCount[]>("device_entry_counts"),
  registerCurrentDevice: () => invoke<Device>("register_current_device"),
  getCurrentDevice: () => invoke<Device | null>("get_current_device"),

  // --- journal entries
  listEntries: () => invoke<JournalEntry[]>("list_journal_entries"),
  listEntriesFiltered: (filters: EntryFilters) =>
    invoke<JournalEntry[]>("list_journal_entries_filtered", { filters }),
  getEntry: (id: string) => invoke<JournalEntry | null>("get_journal_entry", { id }),
  getEntryDetail: (id: string) =>
    invoke<JournalEntryDetail | null>("get_journal_entry_detail", { id }),
  createEntry: (input: NewJournalEntry, tags: string[]) =>
    invoke<JournalEntry>("create_journal_entry", { input, tags }),
  updateEntry: (id: string, patch: UpdateJournalEntry, tags: string[] | null) =>
    invoke<JournalEntry>("update_journal_entry", { id, patch, tags }),
  archiveEntry: (id: string) => invoke<JournalEntry>("archive_journal_entry", { id }),
  deleteEntry: (id: string) => invoke<boolean>("delete_journal_entry", { id }),
  searchEntries: (query: string) =>
    invoke<JournalEntry[]>("search_journal_entries", { query }),

  // --- tags
  listTags: () => invoke<Tag[]>("list_tags"),
  tagsForEntry: (entryId: string) =>
    invoke<Tag[]>("tags_for_entry", { entryId }),

  // --- experiment sessions
  listSessions: () => invoke<ExperimentSession[]>("list_experiment_sessions"),
  getSession: (id: string) =>
    invoke<ExperimentSession | null>("get_experiment_session", { id }),
  createSession: (input: NewExperimentSession) =>
    invoke<ExperimentSession>("create_experiment_session", { input }),
  // Immediate start (migration 0011): no form, no required title.
  // The backend returns the already-active session for the current
  // device instead of creating a duplicate, so callers navigate to
  // `result.session` either way and use `result.created` to say
  // which happened. The title is a generated default — the user
  // fills in a real one later as part of the retrospective.
  startSession: (title: string) =>
    invoke<StartSessionResult>("start_session", { title }),
  updateSession: (id: string, patch: UpdateExperimentSession) =>
    invoke<ExperimentSession>("update_experiment_session", { id, patch }),
  deleteSession: (id: string) => invoke<boolean>("delete_experiment_session", { id }),
  getSessionDetail: (id: string) =>
    invoke<ExperimentSessionDetail | null>("get_experiment_session_detail", { id }),
  listEntriesForSession: (sessionId: string) =>
    invoke<JournalEntry[]>("list_journal_entries_for_session", { sessionId }),
  sessionEntryCounts: () => invoke<SessionEntryCount[]>("session_entry_counts"),
  linkEntryToSession: (entryId: string, sessionId: string) =>
    invoke<JournalEntry>("link_entry_to_session", { entryId, sessionId }),
  unlinkEntryFromSession: (entryId: string) =>
    invoke<JournalEntry>("unlink_entry_from_session", { entryId }),

  // --- command capture
  getCollectionSettings: () =>
    invoke<CollectionSettings>("get_collection_settings"),
  setCollectionEnabled: (enabled: boolean) =>
    invoke<CollectionSettings>("set_collection_enabled", { enabled }),
  setCollectionPaused: (paused: boolean) =>
    invoke<CollectionSettings>("set_collection_paused", { paused }),
  setCollectionExclusions: (excludeCommands: string[], excludeDirectories: string[]) =>
    invoke<CollectionSettings>("set_collection_exclusions", {
      excludeCommands,
      excludeDirectories,
    }),
  setImportantPatterns: (importantCommands: string[], importantDirectories: string[]) =>
    invoke<CollectionSettings>("set_important_patterns", {
      importantCommands,
      importantDirectories,
    }),
  setIgnorePatterns: (ignoreCommands: string[]) =>
    invoke<CollectionSettings>("set_ignore_patterns", { ignoreCommands }),
  setCommandActivityImportant: (id: string, important: boolean) =>
    invoke<boolean>("set_command_activity_important", { id, important }),
  drainCommandQueue: () => invoke<QueueDrainReport>("drain_command_queue"),
  queuedCommandCount: () => invoke<number>("queued_command_count"),
  listCommandActivity: (filters: CommandFilters) =>
    invoke<CommandActivity[]>("list_command_activity", { filters }),
  getCommandActivity: (id: string) =>
    invoke<CommandActivity | null>("get_command_activity", { id }),
  deleteCommandActivity: (id: string) =>
    invoke<boolean>("delete_command_activity", { id }),
  deleteCommandActivityBulk: (ids: string[]) =>
    invoke<number>("delete_command_activity_bulk", { ids }),
  clearCommandActivity: () => invoke<number>("clear_command_activity"),

  // --- command associations (migration 0009)
  // Linking is explicit only: these are the only ways a command gets
  // associated with an entry or a session. Returns how many NEW
  // associations were created; already-linked commands are no-ops.
  linkCommandsToEntry: (entryId: string, commandIds: string[]) =>
    invoke<number>("link_commands_to_entry", { entryId, commandIds }),
  linkCommandsToSession: (sessionId: string, commandIds: string[]) =>
    invoke<number>("link_commands_to_session", { sessionId, commandIds }),
  // Create a session from selected commands: one transaction creates
  // the session (in_progress, no outcome) and links the commands
  // directly to it. Returns the created session.
  createSessionWithCommands: (title: string, description: string | null, commandIds: string[]) =>
    invoke<ExperimentSession>("create_session_with_commands", {
      title,
      description,
      commandIds,
    }),
  // Unlinking removes only the association, never the command or entry.
  unlinkCommandFromEntry: (entryId: string, commandId: string) =>
    invoke<boolean>("unlink_command_from_entry", { entryId, commandId }),
  unlinkCommandFromSession: (sessionId: string, commandId: string) =>
    invoke<boolean>("unlink_command_from_session", { sessionId, commandId }),

  // --- command groups (migration 0010)
  // Retrospective organization of a session's commands. Groups
  // never create associations and never delete commands; moving a
  // command between groups or removing it from a group only
  // changes its grouping.
  createCommandGroup: (sessionId: string, title: string, description: string | null) =>
    invoke<CommandGroup>("create_command_group", { sessionId, title, description }),
  updateCommandGroup: (groupId: string, title: string, description: string | null) =>
    invoke<CommandGroup>("update_command_group", { groupId, title, description }),
  deleteCommandGroup: (groupId: string) =>
    invoke<boolean>("delete_command_group", { groupId }),
  assignCommandsToGroup: (groupId: string, commandIds: string[]) =>
    invoke<number>("assign_commands_to_group", { groupId, commandIds }),
  removeCommandsFromGroup: (groupId: string, commandIds: string[]) =>
    invoke<number>("remove_commands_from_group", { groupId, commandIds }),
  listShellIntegrations: () =>
    invoke<ShellIntegrationStatus[]>("list_shell_integrations"),
  installShellIntegration: (shell: string) =>
    invoke<ShellIntegrationStatus>("install_shell_integration", { shell }),
  uninstallShellIntegration: (shell: string) =>
    invoke<ShellIntegrationStatus>("uninstall_shell_integration", { shell }),

  // --- attachments
  pickAttachmentFile: () => invoke<string | null>("pick_attachment_file"),
  addAttachment: (entryId: string, sourcePath: string) =>
    invoke<Attachment>("add_attachment", { entryId, sourcePath }),
  listAttachments: (entryId: string) =>
    invoke<Attachment[]>("list_attachments", { entryId }),

  // --- backup & restore
  // The pick_* calls return null when the user cancels the dialog;
  // create/restore take the path the picker returned. Inspecting a
  // backup validates it without touching live data, so the UI can
  // show a preview before the destructive restore is confirmed.
  pickBackupDestination: () =>
    invoke<string | null>("pick_backup_destination"),
  createBackup: (destination: string) =>
    invoke<BackupReport>("create_backup", { destination }),
  pickBackupFile: () => invoke<string | null>("pick_backup_file"),
  inspectBackup: (path: string) =>
    invoke<BackupInfo>("inspect_backup", { path }),
  restoreBackup: (path: string) =>
    invoke<RestoreReport>("restore_backup", { path }),
  // Explicit-confirmation restore (M7): proceeds without a
  // validated safety backup, preserving the current files as a
  // raw recovery copy first. Only called after the user confirms.
  restoreBackupWithRawRecovery: (path: string) =>
    invoke<RestoreReport>("restore_backup_with_raw_recovery", { path }),
  databaseStatus: () => invoke<DatabaseStatus>("database_status"),

  // --- seed (dev only; refuses unless the database is empty)
  // Gated on import.meta.env.DEV, which Vite replaces with `false`
  // in production builds: the command-name string is then dead code
  // and is eliminated from the release bundle, and calling it in a
  // release build rejects instead of invoking a command the backend
  // does not register. In dev builds this is the live invoke call.
  seedIcloud: import.meta.env.DEV
    ? () => invoke<SeedReport>("seed_icloud_scenario")
    : () =>
        Promise.reject(
          new Error("seeding is only available in development builds"),
        ),
};
