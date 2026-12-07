import { useEffect, useState, useRef } from "react";
import { api } from "../lib/api";
import type {
  BackupInfo,
  BackupReport,
  CollectionSettings,
  QueueDrainReport,
  RestoreReport,
  ShellIntegrationStatus,
} from "../lib/types";

/** Which stage a backup/restore operation is in. The file dialog is
 * not an operation yet — no data is being read or replaced while the
 * user is still choosing a file — so the app-wide overlay says so
 * instead of claiming work is in progress (dialog-hang fix). */
export type BackupBusyPhase = "picking" | "working";

interface SettingsPageProps {
  settings: CollectionSettings | null;
  queuedCount: number;
  /** Collection-subsystem load failure from App, if any: when set
   * and `settings` is null, the page shows this instead of
   * "Loading settings…" forever (H5). */
  loadError?: string | null;
  onSettingsChanged: () => void;
  /** Reported to App so a backup/restore can block navigation
   * app-wide and its result can survive this page unmounting
   * (M11). Both are optional: the page also shows its own local
   * message while it is mounted. */
  onBackupBusyChange?: (busy: boolean, phase?: BackupBusyPhase) => void;
  onRestoreFinished?: (message: string, kind: "success" | "error") => void;
}

function stateLabel(settings: CollectionSettings): string {
  if (!settings.enabled) return "Off";
  if (settings.paused) return "Paused";
  return "Collecting";
}

/**
 * Settings — command capture only for now. Collection is opt-in:
 * nothing is recorded until it is enabled here AND a shell
 * integration is installed. Pausing/disabling takes effect via the
 * state file the hooks read, even while the app is closed.
 */
export default function SettingsPage({
  settings,
  queuedCount,
  loadError,
  onSettingsChanged,
  onBackupBusyChange,
  onRestoreFinished,
}: SettingsPageProps) {
  const [integrations, setIntegrations] = useState<ShellIntegrationStatus[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busyShell, setBusyShell] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [newCommandPattern, setNewCommandPattern] = useState("");
  const [newDirectoryPattern, setNewDirectoryPattern] = useState("");
  const [newImportantCommand, setNewImportantCommand] = useState("");
  const [newImportantDirectory, setNewImportantDirectory] = useState("");
  const [newIgnorePattern, setNewIgnorePattern] = useState("");
  const [drainInfo, setDrainInfo] = useState<QueueDrainReport | null>(null);
  const [backupBusy, setBackupBusy] = useState(false);
  const [backupPhase, setBackupPhase] = useState<BackupBusyPhase>("working");
  /** Synchronous in-flight guard (dialog-hang fix): the buttons are
   * disabled while `backupBusy`, but React re-renders after the first
   * click — a second click landing before that re-render could open
   * a second dialog. This ref is set synchronously at handler entry,
   * so at most one backup/restore operation can ever be in flight. */
  const backupOpRef = useRef(false);
  const [backupMessage, setBackupMessage] = useState<string | null>(null);
  const [backupPreview, setBackupPreview] = useState<BackupInfo | null>(null);
  const [backupPreviewPath, setBackupPreviewPath] = useState<string | null>(null);
  /** Shown when a restore was refused because the pre-restore
   * safety backup could not be written (M7): offers the explicit-
   * confirmation restore that keeps a raw recovery copy first. */
  const [rawRecoveryOffer, setRawRecoveryOffer] = useState<string | null>(null);

  /** While a backup or restore is running, every other Settings
   * mutation is disabled too (M12): draining, deletion,
   * collection changes, and exclusion/important/ignore-pattern
   * changes must not overlap a backup and produce confusing or
   * inconsistent contents. */
  const settingsMutationsDisabled = busy || backupBusy;

  function reportBackupBusy(next: boolean, phase: BackupBusyPhase = "working") {
    setBackupPhase(phase);
    setBackupBusy(next);
    onBackupBusyChange?.(next, phase);
  }

  /** Claim the single backup/restore slot. Returns false when an
   * operation is already in flight — the caller must return at once
   * without touching any state. Released in the handler's `finally`. */
  function beginBackupOp(): boolean {
    if (backupOpRef.current) return false;
    backupOpRef.current = true;
    return true;
  }

  useEffect(() => {
    let cancelled = false;
    api
      .listShellIntegrations()
      .then((rows) => {
        if (!cancelled) setIntegrations(rows);
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function refreshIntegrations() {
    try {
      setIntegrations(await api.listShellIntegrations());
    } catch (e) {
      setError(String(e));
    }
  }

  async function toggleEnabled() {
    if (!settings) return;
    setBusy(true);
    setError(null);
    try {
      await api.setCollectionEnabled(!settings.enabled);
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function togglePaused() {
    if (!settings) return;
    setBusy(true);
    setError(null);
    try {
      await api.setCollectionPaused(!settings.paused);
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function install(shell: string) {
    setBusyShell(shell);
    setError(null);
    try {
      await api.installShellIntegration(shell);
      await refreshIntegrations();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyShell(null);
    }
  }

  async function uninstall(shell: string) {
    setBusyShell(shell);
    setError(null);
    try {
      await api.uninstallShellIntegration(shell);
      await refreshIntegrations();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyShell(null);
    }
  }

  async function saveExclusions(
    excludeCommands: string[],
    excludeDirectories: string[],
  ) {
    setBusy(true);
    setError(null);
    try {
      await api.setCollectionExclusions(excludeCommands, excludeDirectories);
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  function addPattern(kind: "command" | "directory") {
    if (!settings) return;
    const value =
      kind === "command" ? newCommandPattern.trim() : newDirectoryPattern.trim();
    if (!value) return;
    if (kind === "command") {
      if (settings.exclude_commands.includes(value)) return;
      saveExclusions([...settings.exclude_commands, value], settings.exclude_directories);
      setNewCommandPattern("");
    } else {
      if (settings.exclude_directories.includes(value)) return;
      saveExclusions(settings.exclude_commands, [...settings.exclude_directories, value]);
      setNewDirectoryPattern("");
    }
  }

  function removePattern(kind: "command" | "directory", value: string) {
    if (!settings) return;
    if (kind === "command") {
      saveExclusions(
        settings.exclude_commands.filter((p) => p !== value),
        settings.exclude_directories,
      );
    } else {
      saveExclusions(
        settings.exclude_commands,
        settings.exclude_directories.filter((p) => p !== value),
      );
    }
  }

  async function saveImportantPatterns(
    importantCommands: string[],
    importantDirectories: string[],
  ) {
    setBusy(true);
    setError(null);
    try {
      await api.setImportantPatterns(importantCommands, importantDirectories);
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  function addImportantPattern(kind: "command" | "directory") {
    if (!settings) return;
    const value =
      kind === "command" ? newImportantCommand.trim() : newImportantDirectory.trim();
    if (!value) return;
    if (kind === "command") {
      if (settings.important_commands.includes(value)) return;
      saveImportantPatterns(
        [...settings.important_commands, value],
        settings.important_directories,
      );
      setNewImportantCommand("");
    } else {
      if (settings.important_directories.includes(value)) return;
      saveImportantPatterns(settings.important_commands, [
        ...settings.important_directories,
        value,
      ]);
      setNewImportantDirectory("");
    }
  }

  function removeImportantPattern(kind: "command" | "directory", value: string) {
    if (!settings) return;
    if (kind === "command") {
      saveImportantPatterns(
        settings.important_commands.filter((p) => p !== value),
        settings.important_directories,
      );
    } else {
      saveImportantPatterns(
        settings.important_commands,
        settings.important_directories.filter((p) => p !== value),
      );
    }
  }

  async function saveIgnorePatterns(ignoreCommands: string[]) {
    setBusy(true);
    setError(null);
    try {
      await api.setIgnorePatterns(ignoreCommands);
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  function addIgnorePattern() {
    if (!settings) return;
    const value = newIgnorePattern.trim();
    if (!value) return;
    if (settings.ignore_commands.includes(value)) return;
    saveIgnorePatterns([...settings.ignore_commands, value]);
    setNewIgnorePattern("");
  }

  function removeIgnorePattern(value: string) {
    if (!settings) return;
    saveIgnorePatterns(settings.ignore_commands.filter((p) => p !== value));
  }

  async function drainNow() {
    setBusy(true);
    setError(null);
    try {
      setDrainInfo(await api.drainCommandQueue());
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  function formatBytes(n: number): string {
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
    return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  }

  function backupSummary(info: {
    created_at: string;
    schema_version: number;
    record_counts: Record<string, number>;
    attachment_count: number;
    queue_included: boolean;
  }): string {
    const counts = info.record_counts;
    const entries = counts["journal_entries"] ?? 0;
    const sessions = counts["experiment_sessions"] ?? 0;
    const commands = counts["command_activity"] ?? 0;
    return `Created ${info.created_at} (schema v${info.schema_version}): ${entries} journal ${entries === 1 ? "entry" : "entries"}, ${sessions} experiment ${sessions === 1 ? "session" : "sessions"}, ${commands} captured ${commands === 1 ? "command" : "commands"}, ${info.attachment_count} ${info.attachment_count === 1 ? "attachment" : "attachments"}${info.queue_included ? ", plus commands still waiting in the queue" : ""}.`;
  }

  function restoreSuccessMessage(report: RestoreReport): string {
    return `Restore complete: data from ${report.restored_from_created_at} is now live${report.migrated_from !== null ? ` (backup schema v${report.migrated_from} migrated to v${report.schema_version})` : ""}. A safety copy of your previous data was kept at ${report.pre_restore_backup_path}.${report.raw_recovery_path ? ` Note: the pre-restore copy is a raw, unvalidated copy at ${report.raw_recovery_path} (not a valid backup file) — keep it until you are sure the restored data is correct.` : ""}${report.warnings.length > 0 ? ` Warning: ${report.warnings.join(" ")}` : ""}`;
  }

  async function createBackup() {
    if (!beginBackupOp()) return;
    // The dialog is async now: the UI stays responsive while it is
    // open, so the phase is "picking" until a path is chosen — no
    // data operation is running yet.
    reportBackupBusy(true, "picking");
    setBackupMessage(null);
    setError(null);
    try {
      const destination = await api.pickBackupDestination();
      if (!destination) return; // User cancelled the dialog.
      reportBackupBusy(true, "working");
      const report: BackupReport = await api.createBackup(destination);
      setBackupMessage(
        `Backup created and verified: ${report.path} — ${report.attachment_count} ${report.attachment_count === 1 ? "attachment" : "attachments"}, ${formatBytes(report.total_size_bytes)} total${report.queue_included ? ", including commands still waiting in the queue" : ""}${report.orphaned_attachment_files > 0 ? `. Note: ${report.orphaned_attachment_files} unreferenced file(s) in the attachments folder were not included` : ""}. Store it somewhere safe — it is not encrypted.`,
      );
    } catch (e) {
      setError(String(e));
    } finally {
      backupOpRef.current = false;
      reportBackupBusy(false);
    }
  }

  async function pickBackupToRestore() {
    if (!beginBackupOp()) return;
    // A new pick replaces whatever was previewed before (M10):
    // a failed inspect must never leave a previous backup's
    // preview and Restore button on screen next to an error
    // about a different file.
    setBackupPreview(null);
    setBackupPreviewPath(null);
    setRawRecoveryOffer(null);
    reportBackupBusy(true, "picking");
    setBackupMessage(null);
    setError(null);
    try {
      const path = await api.pickBackupFile();
      if (!path) return; // User cancelled the dialog.
      reportBackupBusy(true, "working");
      const info = await api.inspectBackup(path);
      setBackupPreview(info);
      setBackupPreviewPath(path);
    } catch (e) {
      setBackupPreview(null);
      setBackupPreviewPath(null);
      setRawRecoveryOffer(null);
      setError(String(e));
    } finally {
      backupOpRef.current = false;
      reportBackupBusy(false);
    }
  }

  async function confirmRestore() {
    if (!backupPreview || !backupPreviewPath) return;
    if (
      !window.confirm(
        `Restore this backup? Your current journal entries, sessions, captured commands, settings, and attachments will be REPLACED with the backup's contents (created ${backupPreview.created_at}). Anything created since the backup was made will be lost. A safety copy of your current data is kept in the app's backups folder first.`,
      )
    ) {
      return;
    }
    if (!beginBackupOp()) return;
    reportBackupBusy(true, "working");
    setBackupMessage(null);
    setError(null);
    try {
      const report: RestoreReport = await api.restoreBackup(backupPreviewPath);
      setBackupPreview(null);
      setBackupPreviewPath(null);
      const message = restoreSuccessMessage(report);
      setBackupMessage(message);
      onRestoreFinished?.(message, "success");
      onSettingsChanged();
    } catch (e) {
      const message = String(e);
      setError(message);
      onRestoreFinished?.(message, "error");
      // Reload the lists from the live database (H1): the restore
      // may have failed after the live database was recovered to
      // either the pre-restore or the restored state, and stale
      // pre-restore data must not keep showing as current.
      onSettingsChanged();
      // A safety-backup failure is the one case with a way
      // forward: the current database is probably damaged, and
      // the user can explicitly confirm restoring anyway, with a
      // raw recovery copy kept first (M7).
      if (message.includes("could not write the pre-restore safety backup")) {
        setRawRecoveryOffer(backupPreviewPath);
      }
    } finally {
      backupOpRef.current = false;
      reportBackupBusy(false);
    }
  }

  async function confirmRawRecoveryRestore() {
    if (!rawRecoveryOffer) return;
    if (
      !window.confirm(
        "Restore without a verified safety backup? Your current data could not be backed up (its database is probably damaged). The app will first keep a raw, unvalidated copy of your current files — this copy is NOT a valid backup file and cannot be restored directly — and then replace your data with the backup. Only continue if you accept that the raw copy is your only record of the current data.",
      )
    ) {
      return;
    }
    if (!beginBackupOp()) return;
    const path = rawRecoveryOffer;
    setRawRecoveryOffer(null);
    reportBackupBusy(true, "working");
    setBackupMessage(null);
    setError(null);
    try {
      const report: RestoreReport = await api.restoreBackupWithRawRecovery(path);
      setBackupPreview(null);
      setBackupPreviewPath(null);
      const message = restoreSuccessMessage(report);
      setBackupMessage(message);
      onRestoreFinished?.(message, "success");
      onSettingsChanged();
    } catch (e) {
      const message = String(e);
      setError(message);
      onRestoreFinished?.(message, "error");
      onSettingsChanged();
    } finally {
      backupOpRef.current = false;
      reportBackupBusy(false);
    }
  }

  async function clearAll() {
    if (
      !window.confirm(
        "Delete all captured commands? This cannot be undone. Commands still waiting in the queue file are removed too, so nothing reappears on the next drain.",
      )
    ) {
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.clearCommandActivity();
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  if (!settings) {
    return loadError ? (
      <div className="error-box">
        <p>Could not load collection settings: {loadError}</p>
        <p>Other parts of the app are unaffected — journal entries and sessions still work.</p>
      </div>
    ) : (
      <p className="status-line">Loading settings…</p>
    );
  }

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>Settings</h2>
          <p>Command capture and app preferences.</p>
        </div>
      </div>

      {error && (
        <div className="error-box">
          <p>{error}</p>
          <button type="button" className="btn" onClick={() => setError(null)}>
            Dismiss
          </button>
        </div>
      )}

      <section className="settings-section">
        <h3>Command capture — {stateLabel(settings)}</h3>
        <p>
          When enabled, finished commands from your interactive terminal sessions are
          recorded locally. Nothing is sent anywhere, and terminal output is never
          collected.
        </p>
        <div className="btn-row">
          <button
            type="button"
            className={`btn ${settings.enabled ? "" : "btn-primary"}`}
            onClick={toggleEnabled}
            disabled={settingsMutationsDisabled}
          >
            {settings.enabled ? "Disable collection" : "Enable collection"}
          </button>
          {settings.enabled && (
            <button type="button" className="btn" onClick={togglePaused} disabled={settingsMutationsDisabled}>
              {settings.paused ? "Resume collection" : "Pause collection"}
            </button>
          )}
        </div>
        {settings.paused && (
          <p className="field-hint">
            Collection is paused — the shell hooks are recording nothing until you resume.
          </p>
        )}
      </section>

      <section className="settings-section">
        <h3>Shell integrations</h3>
        <p>
          An integration is a small hook in your shell configuration. Installing one
          appends a marked block to the shell&apos;s startup file and never touches the
          rest of it; removing one takes the block back out.
        </p>
        <ul className="integration-list">
          {integrations.map((it) => (
            <li key={it.shell} className="integration-row">
              <div>
                <strong>{it.label}</strong>
                <span className="meta-row">
                  {it.installed ? (
                    <span className="chip chip-accent">Installed</span>
                  ) : (
                    <span className="chip">Not installed</span>
                  )}
                  {it.installed && it.installed_version !== it.bundled_version && (
                    <span className="chip">Update available (v{it.bundled_version})</span>
                  )}
                  {it.installed && it.installed_version === it.bundled_version && (
                    <span>v{it.installed_version}</span>
                  )}
                </span>
                {!it.supported && it.support_note && (
                  <p className="field-hint">{it.support_note}</p>
                )}
                {it.supported && (
                  <p className="field-hint">
                    Script: {it.script_path}
                    <br />
                    Hooks into: {it.rc_paths.join(", ")}
                  </p>
                )}
              </div>
              {it.supported && (
                <span className="btn-row">
                  {it.installed ? (
                    <>
                      {it.installed_version !== it.bundled_version && (
                        <button
                          type="button"
                          className="btn"
                          onClick={() => install(it.shell)}
                          disabled={busyShell === it.shell || backupBusy}
                        >
                          Update
                        </button>
                      )}
                      <button
                        type="button"
                        className="btn btn-danger"
                        onClick={() => uninstall(it.shell)}
                        disabled={busyShell === it.shell || backupBusy}
                      >
                        Remove
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={() => install(it.shell)}
                      disabled={busyShell === it.shell || backupBusy}
                    >
                      Install
                    </button>
                  )}
                </span>
              )}
            </li>
          ))}
        </ul>
      </section>

      <section className="settings-section">
        <h3>Exclusions</h3>
        <p>
          Commands containing one of these patterns, or run under one of these
          directories, are never recorded — the hook skips them before anything is
          written. Patterns are plain substrings, not regular expressions. Rules
          apply to future collection only; they do not delete commands already
          captured.
        </p>
        <div className="form-row">
          <label htmlFor="exclude-command">Command contains</label>
          <div className="tag-input-row">
            <input
              id="exclude-command"
              type="text"
              value={newCommandPattern}
              onChange={(e) => setNewCommandPattern(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  addPattern("command");
                }
              }}
              placeholder="e.g. SECRET"
            />
            <button
              type="button"
              className="btn"
              onClick={() => addPattern("command")}
              disabled={settingsMutationsDisabled || !newCommandPattern.trim()}
            >
              Add
            </button>
          </div>
        </div>
        <div className="exclusion-list">
          {settings.exclude_commands.map((p) => (
            <span key={p} className="tag-pill">
              {p}
              <button
                type="button"
                onClick={() => removePattern("command", p)}
                aria-label={`Remove exclusion ${p}`}
              >
                ×
              </button>
            </span>
          ))}
          {settings.exclude_commands.length === 0 && (
            <span className="field-hint">No command exclusions.</span>
          )}
        </div>
        <div className="form-row">
          <label htmlFor="exclude-directory">Directory prefix</label>
          <div className="tag-input-row">
            <input
              id="exclude-directory"
              type="text"
              value={newDirectoryPattern}
              onChange={(e) => setNewDirectoryPattern(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  addPattern("directory");
                }
              }}
              placeholder="e.g. /Users/you/secret-project"
            />
            <button
              type="button"
              className="btn"
              onClick={() => addPattern("directory")}
              disabled={settingsMutationsDisabled || !newDirectoryPattern.trim()}
            >
              Add
            </button>
          </div>
        </div>
        <div className="exclusion-list">
          {settings.exclude_directories.map((p) => (
            <span key={p} className="tag-pill">
              {p}
              <button
                type="button"
                onClick={() => removePattern("directory", p)}
                aria-label={`Remove exclusion ${p}`}
              >
                ×
              </button>
            </span>
          ))}
          {settings.exclude_directories.length === 0 && (
            <span className="field-hint">No directory exclusions.</span>
          )}
        </div>
      </section>

      <section className="settings-section">
        <h3>Ignore</h3>
        <p>
          Commands starting with one of these patterns are still captured and
          stored, but hidden from the normal Activity view — use the “Show
          ignored” toggle in Activity to see them again. Patterns match the
          start of the command, token by token: <code>git fetch</code> hides{" "}
          <code>git fetch origin</code> but not <code>git pull</code> or{" "}
          <code>git fetch-all</code>. This is different from the block list
          above: blocked commands are never recorded at all. Removing a
          pattern makes matching commands visible again immediately.
        </p>
        <div className="form-row">
          <label htmlFor="ignore-command">Command starts with</label>
          <div className="tag-input-row">
            <input
              id="ignore-command"
              type="text"
              value={newIgnorePattern}
              onChange={(e) => setNewIgnorePattern(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  addIgnorePattern();
                }
              }}
              placeholder="e.g. ls"
            />
            <button
              type="button"
              className="btn"
              onClick={addIgnorePattern}
              disabled={settingsMutationsDisabled || !newIgnorePattern.trim()}
            >
              Add
            </button>
          </div>
        </div>
        <div className="exclusion-list">
          {settings.ignore_commands.map((p) => (
            <span key={p} className="tag-pill">
              {p}
              <button
                type="button"
                onClick={() => removeIgnorePattern(p)}
                aria-label={`Remove ignore pattern ${p}`}
              >
                ×
              </button>
            </span>
          ))}
          {settings.ignore_commands.length === 0 && (
            <span className="field-hint">No ignore patterns.</span>
          )}
        </div>
      </section>

      <section className="settings-section">
        <h3>Important</h3>
        <p>
          Commands containing one of these patterns, or run under one of these
          directories, are starred when they are captured — use the “Important”
          filter in Activity to show only starred commands. Patterns are plain
          substrings, not regular expressions. Stars are set at capture time:
          changing this list never changes stars on commands already captured —
          star or unstar those from their detail view. Importance never changes
          what is collected.
        </p>
        <div className="form-row">
          <label htmlFor="important-command">Command contains</label>
          <div className="tag-input-row">
            <input
              id="important-command"
              type="text"
              value={newImportantCommand}
              onChange={(e) => setNewImportantCommand(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  addImportantPattern("command");
                }
              }}
              placeholder="e.g. terraform apply"
            />
            <button
              type="button"
              className="btn"
              onClick={() => addImportantPattern("command")}
              disabled={settingsMutationsDisabled || !newImportantCommand.trim()}
            >
              Add
            </button>
          </div>
        </div>
        <div className="exclusion-list">
          {settings.important_commands.map((p) => (
            <span key={p} className="tag-pill">
              {p}
              <button
                type="button"
                onClick={() => removeImportantPattern("command", p)}
                aria-label={`Remove important pattern ${p}`}
              >
                ×
              </button>
            </span>
          ))}
          {settings.important_commands.length === 0 && (
            <span className="field-hint">No important command patterns.</span>
          )}
        </div>
        <div className="form-row">
          <label htmlFor="important-directory">Directory prefix</label>
          <div className="tag-input-row">
            <input
              id="important-directory"
              type="text"
              value={newImportantDirectory}
              onChange={(e) => setNewImportantDirectory(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  addImportantPattern("directory");
                }
              }}
              placeholder="e.g. /Users/you/infra"
            />
            <button
              type="button"
              className="btn"
              onClick={() => addImportantPattern("directory")}
              disabled={settingsMutationsDisabled || !newImportantDirectory.trim()}
            >
              Add
            </button>
          </div>
        </div>
        <div className="exclusion-list">
          {settings.important_directories.map((p) => (
            <span key={p} className="tag-pill">
              {p}
              <button
                type="button"
                onClick={() => removeImportantPattern("directory", p)}
                aria-label={`Remove important directory ${p}`}
              >
                ×
              </button>
            </span>
          ))}
          {settings.important_directories.length === 0 && (
            <span className="field-hint">No important directories.</span>
          )}
        </div>
      </section>

      <section className="settings-section">
        <h3>Privacy — what is and isn&apos;t collected</h3>
        <p>
          Collected per command: the command text, when it finished, the working
          directory, the shell and its version, the exit code and outcome, and the
          device. Not collected: terminal output, keystrokes, clipboard contents, or
          screen contents.
        </p>
        <p>
          Sensitive-command handling is best-effort, not a guarantee: the hooks skip
          a small list of credential-entry utilities (for example{" "}
          <code>aws configure</code>, <code>gh auth</code>, <code>npm login</code>),
          and a command typed with a leading space is never recorded. A secret typed
          as part of any other command is stored like any other command text — use
          exclusions above, pause collection, or delete the record afterwards.
        </p>
      </section>

      <section className="settings-section">
        <h3>Backup and Restore</h3>
        <p>
          A backup is a single portable file holding a verified copy of your
          database — journal entries and tags, experiment sessions and
          outcomes, change records and configuration history, devices,
          captured commands and their links to entries and sessions,
          application settings and exclusions, and every attachment file —
          plus any commands still waiting in the queue. Restoring replaces
          your current data with the backup; it never merges.
        </p>
        <p>
          <strong>
            Backups contain private data, including captured command text,
            and are not encrypted. Store them somewhere only you can reach.
          </strong>
        </p>
        <div className="btn-row">
          <button
            type="button"
            className="btn btn-primary"
            onClick={createBackup}
            disabled={backupBusy}
          >
            {backupBusy
              ? backupPhase === "picking"
                ? "Waiting for dialog…"
                : "Working…"
              : "Create Backup"}
          </button>
          <button
            type="button"
            className="btn"
            onClick={pickBackupToRestore}
            disabled={backupBusy}
          >
            Restore Backup…
          </button>
        </div>
        {backupPreview && backupPreviewPath && (
          <div>
            <p className="status-line">{backupSummary(backupPreview)}</p>
            <p className="field-hint">
              File: {backupPreviewPath} ({formatBytes(backupPreview.file_size_bytes)})
            </p>
            {!backupPreview.schema_compatible && backupPreview.compatibility_note && (
              <p className="error-box" style={{ marginTop: "8px" }}>
                {backupPreview.compatibility_note} This backup cannot be restored by this
                version of the app.
              </p>
            )}
            {backupPreview.schema_compatible && !backupPreview.staged_database_ok && (
              <p className="error-box" style={{ marginTop: "8px" }}>
                This backup&apos;s database failed its integrity check. Restoring it will
                be refused — pick a different backup.
              </p>
            )}
            <div className="btn-row">
              <button
                type="button"
                className="btn btn-danger"
                onClick={confirmRestore}
                disabled={
                  backupBusy ||
                  !backupPreview.schema_compatible ||
                  !backupPreview.staged_database_ok
                }
              >
                Restore this backup
              </button>
              <button
                type="button"
                className="btn"
                onClick={() => {
                  setBackupPreview(null);
                  setBackupPreviewPath(null);
                }}
                disabled={backupBusy}
              >
                Cancel
              </button>
            </div>
          </div>
        )}
        {rawRecoveryOffer && (
          <div className="error-box" style={{ marginTop: "8px" }}>
            <p>
              Your current data could not be backed up, so this restore was stopped and
              your data is untouched. If your current database is damaged, you can restore
              anyway: the app will first keep a raw, unvalidated copy of your current files
              (not a valid backup file) and then replace your data with the backup.
            </p>
            <div className="btn-row">
              <button
                type="button"
                className="btn btn-danger"
                onClick={confirmRawRecoveryRestore}
                disabled={backupBusy}
              >
                Restore anyway — keep a raw copy first
              </button>
              <button
                type="button"
                className="btn"
                onClick={() => setRawRecoveryOffer(null)}
                disabled={backupBusy}
              >
                Cancel
              </button>
            </div>
          </div>
        )}
        {backupMessage && <p className="status-line">{backupMessage}</p>}
      </section>

      <section className="settings-section">
        <h3>Queue</h3>
        <p>
          Shell hooks append finished commands to a local queue file; the app drains
          it into the database. The queue also holds commands from while the app was
          closed.
        </p>
        <p className="status-line">
          {queuedCount} {queuedCount === 1 ? "command" : "commands"} waiting in the
          queue.
        </p>
        {drainInfo && (
          <p className="status-line">
            Last drain: {drainInfo.ingested} new
            {drainInfo.invalid > 0 && `, ${drainInfo.invalid} invalid lines skipped`}
            {drainInfo.dropped_overflow > 0 &&
              `, ${drainInfo.dropped_overflow} dropped (queue was over its cap)`}
            {drainInfo.remaining > 0 && `, ${drainInfo.remaining} still queued`}.
          </p>
        )}
        <div className="btn-row">
          <button type="button" className="btn" onClick={drainNow} disabled={settingsMutationsDisabled}>
            Drain now
          </button>
          <button type="button" className="btn btn-danger" onClick={clearAll} disabled={settingsMutationsDisabled}>
            Delete all captured commands
          </button>
        </div>
      </section>
    </div>
  );
}
