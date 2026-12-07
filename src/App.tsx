import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import ActivityPage from "./components/ActivityPage";
import DevicesPage from "./components/DevicesPage";
import EntryDetail from "./components/EntryDetail";
import EntryEditor from "./components/EntryEditor";
import JournalPage from "./components/JournalPage";
import PlaceholderPage from "./components/PlaceholderPage";
import SessionDetail from "./components/SessionDetail";
import SessionEditor from "./components/SessionEditor";
import SessionsPage from "./components/SessionsPage";
import SettingsPage, { type BackupBusyPhase } from "./components/SettingsPage";
import Sidebar, { SECTION_LABELS, type Section } from "./components/Sidebar";
import Toast, { type ToastData } from "./components/Toast";
import { api } from "./lib/api";
import type {
  AppInfo,
  CollectionSettings,
  Device,
  EntryFilters,
  ExperimentSession,
  JournalEntry,
  JournalEntryDetail,
  QueueDrainReport,
  SessionEntryCount,
  Tag,
} from "./lib/types";
import "./styles.css";

type View =
  | { kind: "list" }
  | { kind: "detail"; id: string }
  | { kind: "editor-new" }
  | { kind: "editor-edit"; id: string };

type SessionView =
  | { kind: "list" }
  | { kind: "detail"; id: string }
  | { kind: "editor-new" }
  | { kind: "editor-edit"; id: string };

/** Where the entry editor returns to after an explicit save / Cancel. */
type EditorReturn = { kind: "journal" } | { kind: "session"; id: string };

const PLACEHOLDER_COPY: Record<string, string> = {
  configurations:
    "The settings that resulted from your changes, with verification state and history.",
  software: "The software you use, why you use it, and where it is installed.",
  knowledge: "Reusable notes, commands, and how-tos distilled from journal entries.",
};

function initialTheme(): "light" | "dark" {
  const stored = window.localStorage.getItem("techjournal-theme");
  if (stored === "light" || stored === "dark") return stored;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

export default function App() {
  const [theme, setTheme] = useState<"light" | "dark">(initialTheme);
  const [section, setSection] = useState<Section>("journal");
  const [view, setView] = useState<View>({ kind: "list" });
  const [devices, setDevices] = useState<Device[]>([]);
  const [sessions, setSessions] = useState<ExperimentSession[]>([]);
  const [allTags, setAllTags] = useState<Tag[]>([]);
  const [counts, setCounts] = useState<Map<string, number>>(new Map());
  const [sessionCounts, setSessionCounts] = useState<Map<string, number>>(new Map());
  const [sessionView, setSessionView] = useState<SessionView>({ kind: "list" });
  const [editingSession, setEditingSession] = useState<ExperimentSession | null>(null);
  const [presetSessionId, setPresetSessionId] = useState<string | null>(null);
  const [editorReturn, setEditorReturn] = useState<EditorReturn>({ kind: "journal" });
  /** Where the entry detail view returns to (Back / Esc / after
   * delete): the Journal list, or the session it was opened from. */
  const [detailReturn, setDetailReturn] = useState<EditorReturn>({ kind: "journal" });
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [collectionSettings, setCollectionSettings] = useState<CollectionSettings | null>(
    null,
  );
  const [queuedCount, setQueuedCount] = useState(0);
  const [filters, setFilters] = useState<EntryFilters>({});
  const [loadError, setLoadError] = useState<string | null>(null);
  const [editorDetail, setEditorDetail] = useState<JournalEntryDetail | null>(null);
  const [editorLoading, setEditorLoading] = useState(false);
  const [editorDirty, setEditorDirty] = useState(false);
  const [refreshToken, setRefreshToken] = useState(0);
  /** Bumped only by the background command drain — the journal list
   * must not reload every 30 seconds (H5). */
  const [activityRefreshToken, setActivityRefreshToken] = useState(0);
  /** Collection-subsystem load failure (settings / queued count).
   * Shown without blanking the journal views (H5). */
  const [collectionError, setCollectionError] = useState<string | null>(null);
  /** Latest background-drain report and failure, passed to the
   * Activity view so drain problems are surfaced, not swallowed. */
  const [lastDrainReport, setLastDrainReport] = useState<QueueDrainReport | null>(null);
  const [drainError, setDrainError] = useState<string | null>(null);
  /** A backup or restore is running in Settings (M11). While set,
   * navigation is blocked app-wide by an overlay, so the user
   * cannot wander mid-restore and lose the result — and the
   * result notice below survives Settings unmounting. */
  const [backupBusy, setBackupBusy] = useState(false);
  /** Which stage the backup/restore is in (dialog-hang fix): while
   * the file dialog is open no data operation is running yet, so
   * the overlay says so instead of claiming work is in progress. */
  const [backupBusyPhase, setBackupBusyPhase] =
    useState<BackupBusyPhase>("working");

  function handleBackupBusyChange(busy: boolean, phase?: BackupBusyPhase) {
    setBackupBusy(busy);
    if (phase !== undefined) setBackupBusyPhase(phase);
  }
  /** Bumped only when a restore finishes (success or failure):
   * the live database may have changed underneath an open detail
   * view, so details reload from it (M11). Kept separate from
   * `refreshToken` on purpose — ordinary list refreshes must not
   * reload open details, or a failed in-detail refresh would be
   * immediately overwritten by a second load (M9). */
  const [restoreToken, setRestoreToken] = useState(0);
  /** Restore result, kept at App level so it survives navigating
   * away from Settings mid-operation (M11). Dismissible. */
  const [restoreNotice, setRestoreNotice] = useState<{
    message: string;
    kind: "success" | "error";
  } | null>(null);
  /** Unrecovered-database state (H1): shown persistently until
   * dismissed, with the safety-backup path and what to do. */
  const [dbNotice, setDbNotice] = useState<string | null>(null);
  const [toast, setToast] = useState<ToastData | null>(null);
  const toastTimer = useRef<number | null>(null);
  // Monotonic guard (H1) for the editor-detail fetch in editEntry:
  // rapid clicks between entries can leave two getEntryDetail calls
  // in flight; only the latest may attach its detail, or the editor
  // would open the wrong entry.
  const editorLoadRef = useRef(0);
  /** The open editor's autosave, registered by EntryEditor after
   * every render. Null when no editor is open. */
  const editorAutosaveRef = useRef<(() => Promise<{ ok: boolean; toast: string | null }>) | null>(
    null,
  );

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    window.localStorage.setItem("techjournal-theme", theme);
  }, [theme]);

  // Refresh is split by subsystem (H5): the old `refreshAll` ran one
  // `Promise.all` over every call, so a single failing call — e.g.
  // collection settings — blanked the whole app with one error and
  // left every section stale. Now each section loads independently:
  // a failure keeps the last good value for that section and records
  // a per-section error, and the journal token only bumps when the
  // journal data was (re)loaded.
  const refreshJournalData = useCallback(async () => {
    const results = await Promise.allSettled([
      api.appInfo(),
      api.listDevices(),
      api.listSessions(),
      api.listTags(),
      api.deviceEntryCounts(),
      api.sessionEntryCounts(),
    ]);
    const [info, devs, sess, tags, countRows, sessionCountRows] = results;
    if (info.status === "fulfilled") setAppInfo(info.value);
    if (devs.status === "fulfilled") setDevices(devs.value);
    if (sess.status === "fulfilled") setSessions(sess.value);
    if (tags.status === "fulfilled") setAllTags(tags.value);
    if (countRows.status === "fulfilled") {
      setCounts(new Map(countRows.value.map((c) => [c.device_id, c.entry_count])));
    }
    if (sessionCountRows.status === "fulfilled") {
      setSessionCounts(
        new Map(
          sessionCountRows.value.map((c: SessionEntryCount) => [c.session_id, c.entry_count]),
        ),
      );
    }
    const failed = results.find((r) => r.status === "rejected") as
      | PromiseRejectedResult
      | undefined;
    setLoadError(failed ? String(failed.reason) : null);
    setRefreshToken((t) => t + 1);
  }, []);

  const refreshCollectionData = useCallback(async () => {
    const [settings, queued] = await Promise.allSettled([
      api.getCollectionSettings(),
      api.queuedCommandCount(),
    ]);
    if (settings.status === "fulfilled") setCollectionSettings(settings.value);
    if (queued.status === "fulfilled") setQueuedCount(queued.value);
    const failed = [settings, queued].find((r) => r.status === "rejected") as
      | PromiseRejectedResult
      | undefined;
    setCollectionError(failed ? String(failed.reason) : null);
  }, []);

  const refreshAll = useCallback(async () => {
    await Promise.all([refreshJournalData(), refreshCollectionData()]);
  }, [refreshJournalData, refreshCollectionData]);

  /** Check whether the live database is usable (H1). Called on
   * launch and after a failed restore: an unrecovered database
   * shows a persistent banner instead of letting stale data
   * stand as though it were current. */
  const checkDatabaseStatus = useCallback(async () => {
    try {
      const status = await api.databaseStatus();
      if (!status.usable) {
        setDbNotice(
          status.detail ??
            "The database is in an unrecovered state. Restart the app and restore a backup.",
        );
      }
    } catch {
      // The status command failing is not itself a database
      // failure; leave any existing notice alone.
    }
  }, []);

  useEffect(() => {
    refreshAll();
  }, [refreshAll]);

  useEffect(() => {
    void checkDatabaseStatus();
  }, [checkDatabaseStatus]);

  /** A restore finished in Settings: keep the result at App level
   * (M11) and, on failure, re-check whether the database is still
   * usable — a failed restore plus a failed rollback can leave it
   * unrecovered (H1). */
  const handleRestoreFinished = useCallback(
    (message: string, kind: "success" | "error") => {
      setRestoreNotice({ message, kind });
      // The live database may have changed: reload any open detail
      // view from it (M11), and on failure re-check usability (H1).
      setRestoreToken((t) => t + 1);
      if (kind === "error") void checkDatabaseStatus();
    },
    [checkDatabaseStatus],
  );

  // Drain the command queue on launch and every 30s while the app
  // is open, so commands captured while the app was closed (or since
  // the last drain) show up without a manual refresh. The drain
  // bumps ONLY the activity token — the journal list no longer
  // reloads every 30 seconds (H5) — and refreshes the collection
  // counts for the sidebar dot. A drain failure is recorded in
  // state and surfaced by the Activity view; the queue file keeps
  // the lines for the next attempt.
  useEffect(() => {
    let cancelled = false;
    const drain = async () => {
      try {
        const report = await api.drainCommandQueue();
        if (cancelled) return;
        setLastDrainReport(report);
        setDrainError(null);
        setActivityRefreshToken((t) => t + 1);
        await refreshCollectionData();
      } catch (e) {
        if (!cancelled) setDrainError(String(e));
      }
    };
    drain();
    const timer = window.setInterval(drain, 30_000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [refreshCollectionData]);

  /** What the Activity view calls after its own drain/delete: clear
   * a stale background-drain error and refresh the collection counts.
   * It does NOT bump the activity token — the page already reloaded
   * itself after its own mutation, and a second reload would be
   * wasted work (the old `refreshAll` here caused exactly that). */
  const handleActivityChanged = useCallback(() => {
    setDrainError(null);
    void refreshCollectionData();
  }, [refreshCollectionData]);

  const devicesById = useMemo(() => new Map(devices.map((d) => [d.id, d])), [devices]);

  const showToast = useCallback((message: string, kind: ToastData["kind"]) => {
    if (toastTimer.current !== null) window.clearTimeout(toastTimer.current);
    setToast({ id: Date.now(), message, kind });
    toastTimer.current = window.setTimeout(() => setToast(null), 4000);
  }, []);

  /**
   * Leaving the editor. When the editor is open and dirty, autosave
   * first: on success the navigation proceeds (with a "Saved as
   * draft" / "Changes saved" toast); on autosave failure the error
   * toast shows and the user STAYS in the editor so nothing is lost.
   * Returns whether it is safe to leave. Cancel does not go through
   * here — it discards deliberately via the editor's own onDone.
   */
  async function leaveEditor(): Promise<boolean> {
    const autosave = editorAutosaveRef.current;
    if (!autosave || !editorDirty) return true;
    try {
      const result = await autosave();
      if (!result.ok) {
        // Autosave declined the navigation (M8: an unconfirmed
        // session move). Stay in the editor and show the reason —
        // never silently discard the change or prompt mid-leave.
        showToast(
          result.toast ?? "Could not save draft — your changes are still in the editor.",
          "error",
        );
        return false;
      }
      if (result.toast) showToast(result.toast, "success");
      setEditorDirty(false);
      return true;
    } catch {
      showToast("Could not save draft — your changes are still in the editor.", "error");
      return false;
    }
  }

  async function navigate(next: Section) {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setDetailReturn({ kind: "journal" });
    setSection(next);
    setView({ kind: "list" });
    if (next === "experiments") setSessionView({ kind: "list" });
  }

  /** Open a session's detail view (from the list, or back from an entry). */
  async function openSession(id: string) {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setSection("experiments");
    setSessionView({ kind: "detail", id });
  }

  /** New journal entry inside a session: pre-linked, and returns to
   * the session when the editor closes. */
  async function newEntryInSession(sessionId: string) {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setEditorDetail(null);
    setPresetSessionId(sessionId);
    setEditorReturn({ kind: "session", id: sessionId });
    setSection("journal");
    setView({ kind: "editor-new" });
  }

  /** Open an entry from the Journal list: drafts open directly in
   * the editor (so a half-written note is one click from resuming);
   * published/archived entries open the read-only detail view.
   * `fromSessionId` threads the session return context through when
   * the entry was opened from a session timeline, so save / cancel /
   * back returns to that session instead of the Journal list. */
  async function openEntry(entry: JournalEntry, fromSessionId: string | null = null) {
    if (entry.status === "draft") {
      await editEntry(entry.id, fromSessionId);
      return;
    }
    await openDetail(entry.id, fromSessionId);
  }

  /** Draft-aware related-entry hop (M7): EntryDetail hands us an
   * id, but the draft rule lives in openEntry, which needs the
   * entry's status. Resolve it first, then route through openEntry
   * so a related draft opens in the editor, not read-only detail.
   * The session return context from the current detail view is
   * threaded through untouched. The monotonic guard (H1) covers
   * this fetch too: a slow hop must not navigate away from the
   * entry a faster second hop already opened. */
  const relatedEntryLoadRef = useRef(0);
  async function openRelatedEntry(id: string) {
    const requestId = ++relatedEntryLoadRef.current;
    setLoadError(null);
    try {
      const d = await api.getEntryDetail(id);
      if (relatedEntryLoadRef.current !== requestId) return;
      if (!d) {
        setLoadError("This entry no longer exists.");
        return;
      }
      openEntry(d.entry, detailReturn.kind === "session" ? detailReturn.id : null);
    } catch (e) {
      if (relatedEntryLoadRef.current !== requestId) return;
      setLoadError(String(e));
    }
  }

  async function openDetail(id: string, fromSessionId: string | null = null) {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setDetailReturn(
      fromSessionId ? { kind: "session", id: fromSessionId } : { kind: "journal" },
    );
    // The detail view only renders in the journal section: without
    // this, opening a published entry from a session timeline (or
    // from a session's captured-commands list) changed the view but
    // left the Experiments section mounted, so nothing visibly
    // happened. The return trip (Back / Esc) already restores the
    // session via detailReturn.
    setSection("journal");
    setView({ kind: "detail", id });
  }

  async function newEntry() {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setEditorDetail(null);
    setPresetSessionId(null);
    setEditorReturn({ kind: "journal" });
    setSection("journal");
    setView({ kind: "editor-new" });
  }

  async function editEntry(id: string, fromSessionId: string | null = null) {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setPresetSessionId(null);
    setEditorReturn(
      fromSessionId ? { kind: "session", id: fromSessionId } : { kind: "journal" },
    );
    setEditorLoading(true);
    setSection("journal");
    setView({ kind: "editor-edit", id });
    const requestId = ++editorLoadRef.current;
    try {
      const d = await api.getEntryDetail(id);
      if (editorLoadRef.current !== requestId) return;
      setEditorDetail(d);
    } catch (e) {
      if (editorLoadRef.current !== requestId) return;
      setLoadError(String(e));
      setEditorDetail(null);
    } finally {
      if (editorLoadRef.current === requestId) setEditorLoading(false);
    }
  }

  async function showDeviceEntries(deviceId: string) {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setFilters((f) => ({ ...f, device_id: deviceId }));
    setSection("journal");
    setView({ kind: "list" });
  }

  /** Explicit Publish / Save Draft confirmed by the backend: refresh
   * the lists and exit — to the Journal list, or back to the session
   * the entry was created in. The toast is the only confirmation
   * shown in the list view. */
  function onSaved(entry: JournalEntry, opts: { exit: boolean }) {
    refreshAll();
    if (opts.exit) {
      setEditorDirty(false);
      editorAutosaveRef.current = null;
      if (editorReturn.kind === "session") {
        setSection("experiments");
        setSessionView({ kind: "detail", id: editorReturn.id });
      } else {
        setView({ kind: "list" });
      }
      showToast(entry.status === "published" ? "Published." : "Draft saved.", "success");
    }
  }

  /** Editor closed without an explicit save (Cancel, or Back after
   * an autosave already ran): back to the Journal list, or to the
   * session the editor was opened from. */
  function onEditorDone() {
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    if (editorReturn.kind === "session") {
      setSection("experiments");
      setSessionView({ kind: "detail", id: editorReturn.id });
    } else {
      setView({ kind: "list" });
    }
  }

  /** Detail view closed (Back / Esc / after delete): back to the
   * Journal list, or to the session the entry was opened from. */
  function onDetailBack() {
    if (detailReturn.kind === "session") {
      setSection("experiments");
      setSessionView({ kind: "detail", id: detailReturn.id });
    } else {
      setView({ kind: "list" });
    }
  }

  return (
    <div className="app">
      {backupBusy && (
        <div
          className="backup-busy-overlay"
          role="alert"
          aria-live="assertive"
          style={{
            position: "fixed",
            inset: 0,
            background: "rgba(0, 0, 0, 0.55)",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
            zIndex: 100,
          }}
        >
          <div
            className="card"
            style={{ padding: "24px", maxWidth: "420px", textAlign: "center" }}
          >
            <strong>
              {backupBusyPhase === "picking"
                ? "Choose a file in the dialog."
                : "Backup or restore in progress — please wait."}
            </strong>
            <p style={{ marginTop: "8px" }}>
              {backupBusyPhase === "picking"
                ? "The file dialog is open — pick a location to continue, or close it to cancel. Nothing has changed yet."
                : "Do not close the app until it finishes. Your data is being replaced or verified."}
            </p>
          </div>
        </div>
      )}
      <Sidebar
        section={section}
        onNavigate={navigate}
        onNewEntry={newEntry}
        devices={devices}
        deviceFilter={filters.device_id ?? ""}
        onDeviceFilter={(deviceId) => {
          setFilters((f) => ({ ...f, device_id: deviceId || null }));
          if (section !== "journal") navigate("journal");
        }}
        theme={theme}
        onToggleTheme={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
        dbPath={appInfo?.db_path ?? ""}
        collectionActive={!!collectionSettings?.enabled && !collectionSettings.paused}
      />
      <main className="main">
        {dbNotice && (
          <div className="error-box">
            <p>
              <strong>Database unrecovered.</strong> {dbNotice}
            </p>
            <button type="button" className="btn" onClick={() => setDbNotice(null)}>
              Dismiss
            </button>
          </div>
        )}
        {restoreNotice && (
          <div className={restoreNotice.kind === "error" ? "error-box" : "status-line"}>
            <p>{restoreNotice.message}</p>
            <button
              type="button"
              className="btn"
              onClick={() => setRestoreNotice(null)}
            >
              Dismiss
            </button>
          </div>
        )}
        {loadError && (
          <div className="error-box">
            <p>{loadError}</p>
            <button type="button" className="btn" onClick={refreshAll}>
              Retry
            </button>
          </div>
        )}
        {collectionError && section !== "settings" && (
          <div className="error-box">
            <p>Could not load collection settings: {collectionError}</p>
            <button
              type="button"
              className="btn"
              onClick={() => void refreshCollectionData()}
            >
              Retry
            </button>
          </div>
        )}
        {section === "journal" && view.kind === "list" && (
          <JournalPage
            devices={devices}
            devicesById={devicesById}
            allTags={allTags}
            filters={filters}
            onFiltersChange={setFilters}
            onOpenEntry={openEntry}
            onNewEntry={newEntry}
            onSeeded={refreshAll}
            refreshToken={refreshToken}
          />
        )}
        {section === "journal" && view.kind === "detail" && (
          <EntryDetail
            entryId={view.id}
            devicesById={devicesById}
            refreshToken={restoreToken}
            onBack={onDetailBack}
            onEdit={(id) =>
              editEntry(id, detailReturn.kind === "session" ? detailReturn.id : null)
            }
            // Related entries keep the session return context and
            // route through openEntry's draft rule (M7): a related
            // draft opens in the editor, not read-only detail.
            onOpenEntry={(id) => void openRelatedEntry(id)}
            onOpenSession={openSession}
            onChanged={refreshAll}
          />
        )}
        {section === "journal" && view.kind === "editor-new" && (
          <EntryEditor
            initial={null}
            presetSessionId={presetSessionId}
            devices={devices}
            sessions={sessions}
            allTags={allTags}
            onSaved={onSaved}
            onDone={onEditorDone}
            onDirtyChange={setEditorDirty}
            onAutosaveReady={(fn) => {
              editorAutosaveRef.current = fn;
            }}
          />
        )}
        {section === "journal" && view.kind === "editor-edit" && (
          <>
            {editorLoading ? (
              <p className="status-line">Loading entry…</p>
            ) : editorDetail ? (
              <EntryEditor
                initial={editorDetail}
                devices={devices}
                sessions={sessions}
                allTags={allTags}
                onSaved={onSaved}
                onDone={onEditorDone}
                onDirtyChange={setEditorDirty}
                onAutosaveReady={(fn) => {
                  editorAutosaveRef.current = fn;
                }}
              />
            ) : (
              <div className="error-box">
                <p>Could not load this entry for editing.</p>
                <button type="button" className="btn" onClick={() => setView({ kind: "list" })}>
                  Back to Journal
                </button>
              </div>
            )}
          </>
        )}
        {section === "devices" && (
          <DevicesPage
            devices={devices}
            counts={counts}
            onShowEntries={showDeviceEntries}
            onChanged={refreshAll}
            onSeeded={refreshAll}
          />
        )}
        {section === "experiments" && sessionView.kind === "list" && (
          <SessionsPage
            sessions={sessions}
            devicesById={devicesById}
            counts={sessionCounts}
            onOpen={openSession}
            onEdit={(s) => {
              setEditingSession(s);
              setSessionView({ kind: "editor-edit", id: s.id });
            }}
            onNew={() => {
              setEditingSession(null);
              setSessionView({ kind: "editor-new" });
            }}
            onChanged={refreshAll}
          />
        )}
        {section === "experiments" && sessionView.kind === "detail" && (
          <SessionDetail
            sessionId={sessionView.id}
            devicesById={devicesById}
            sessions={sessions}
            refreshToken={restoreToken}
            onBack={() => setSessionView({ kind: "list" })}
            onEdit={(s) => {
              setEditingSession(s);
              setSessionView({ kind: "editor-edit", id: s.id });
            }}
            onNewEntry={newEntryInSession}
            onOpenEntry={(entry) =>
              openEntry(entry, sessionView.kind === "detail" ? sessionView.id : null)
            }
            onChanged={refreshAll}
            onDeleted={() => setSessionView({ kind: "list" })}
          />
        )}
        {section === "experiments" &&
          (sessionView.kind === "editor-new" || sessionView.kind === "editor-edit") && (
            <SessionEditor
              initial={sessionView.kind === "editor-edit" ? editingSession : null}
              devices={devices}
              onSaved={(saved) => {
                refreshAll();
                setEditingSession(null);
                setSessionView({ kind: "detail", id: saved.id });
                showToast(
                  sessionView.kind === "editor-edit" ? "Session updated." : "Session created.",
                  "success",
                );
              }}
              onCancel={() => {
                setEditingSession(null);
                setSessionView(
                  sessionView.kind === "editor-edit"
                    ? { kind: "detail", id: sessionView.id }
                    : { kind: "list" },
                );
              }}
            />
          )}
        {section === "activity" && (
          <ActivityPage
            devices={devices}
            devicesById={devicesById}
            refreshToken={activityRefreshToken}
            drainReport={lastDrainReport}
            drainError={drainError}
            onChanged={handleActivityChanged}
            // Creating a session from the selection: refresh the
            // lists first so the new session is present when the
            // user navigates back from its detail view.
            onOpenSession={async (id) => {
              await refreshAll();
              await openSession(id);
            }}
          />
        )}
        {section === "settings" && (
          <SettingsPage
            settings={collectionSettings}
            queuedCount={queuedCount}
            loadError={collectionError}
            onSettingsChanged={refreshAll}
            onBackupBusyChange={handleBackupBusyChange}
            onRestoreFinished={handleRestoreFinished}
          />
        )}
        {section !== "journal" &&
          section !== "devices" &&
          section !== "experiments" &&
          section !== "activity" &&
          section !== "settings" && (
            <PlaceholderPage
              title={SECTION_LABELS[section]}
              description={PLACEHOLDER_COPY[section]}
            />
          )}
      </main>
      <Toast toast={toast} />
    </div>
  );
}
