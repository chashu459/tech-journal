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
import SettingsPage from "./components/SettingsPage";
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
  const [toast, setToast] = useState<ToastData | null>(null);
  const toastTimer = useRef<number | null>(null);
  /** The open editor's autosave, registered by EntryEditor after
   * every render. Null when no editor is open. */
  const editorAutosaveRef = useRef<(() => Promise<{ ok: boolean; toast: string | null }>) | null>(
    null,
  );

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    window.localStorage.setItem("techjournal-theme", theme);
  }, [theme]);

  const refreshAll = useCallback(async () => {
    try {
      setLoadError(null);
      const [info, devs, sess, tags, countRows, sessionCountRows, settings, queued] =
        await Promise.all([
          api.appInfo(),
          api.listDevices(),
          api.listSessions(),
          api.listTags(),
          api.deviceEntryCounts(),
          api.sessionEntryCounts(),
          api.getCollectionSettings(),
          api.queuedCommandCount(),
        ]);
      setAppInfo(info);
      setDevices(devs);
      setSessions(sess);
      setAllTags(tags);
      setCounts(new Map(countRows.map((c) => [c.device_id, c.entry_count])));
      setSessionCounts(
        new Map(sessionCountRows.map((c: SessionEntryCount) => [c.session_id, c.entry_count])),
      );
      setCollectionSettings(settings);
      setQueuedCount(queued);
      setRefreshToken((t) => t + 1);
    } catch (e) {
      setLoadError(String(e));
    }
  }, []);

  useEffect(() => {
    refreshAll();
  }, [refreshAll]);

  // Drain the command queue on launch and every 30s while the app
  // is open, so commands captured while the app was closed (or since
  // the last drain) show up without a manual refresh. A failed drain
  // is silent here — the Activity view's Refresh button surfaces
  // errors, and the queue file keeps the lines for the next attempt.
  useEffect(() => {
    let cancelled = false;
    const drain = async () => {
      try {
        await api.drainCommandQueue();
        if (!cancelled) refreshAll();
      } catch {
        // Keep the queued lines for the next drain attempt.
      }
    };
    drain();
    const timer = window.setInterval(drain, 30_000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [refreshAll]);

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
        showToast("Could not save draft — your changes are still in the editor.", "error");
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

  async function openDetail(id: string, fromSessionId: string | null = null) {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setDetailReturn(
      fromSessionId ? { kind: "session", id: fromSessionId } : { kind: "journal" },
    );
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
    try {
      setEditorDetail(await api.getEntryDetail(id));
    } catch (e) {
      setLoadError(String(e));
      setEditorDetail(null);
    } finally {
      setEditorLoading(false);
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
        {loadError && (
          <div className="error-box">
            <p>{loadError}</p>
            <button type="button" className="btn" onClick={refreshAll}>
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
            onBack={onDetailBack}
            onEdit={(id) =>
              editEntry(id, detailReturn.kind === "session" ? detailReturn.id : null)
            }
            onOpenEntry={openDetail}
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
            refreshToken={refreshToken}
            onChanged={refreshAll}
          />
        )}
        {section === "settings" && (
          <SettingsPage
            settings={collectionSettings}
            queuedCount={queuedCount}
            onSettingsChanged={refreshAll}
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
