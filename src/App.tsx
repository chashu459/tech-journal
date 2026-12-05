import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import DevicesPage from "./components/DevicesPage";
import EntryDetail from "./components/EntryDetail";
import EntryEditor from "./components/EntryEditor";
import JournalPage from "./components/JournalPage";
import PlaceholderPage from "./components/PlaceholderPage";
import Sidebar, { SECTION_LABELS, type Section } from "./components/Sidebar";
import Toast, { type ToastData } from "./components/Toast";
import { api } from "./lib/api";
import type {
  AppInfo,
  Device,
  EntryFilters,
  ExperimentSession,
  JournalEntry,
  JournalEntryDetail,
  Tag,
} from "./lib/types";
import "./styles.css";

type View =
  | { kind: "list" }
  | { kind: "detail"; id: string }
  | { kind: "editor-new" }
  | { kind: "editor-edit"; id: string };

const PLACEHOLDER_COPY: Record<string, string> = {
  experiments:
    "Group related changes into sessions with an objective, attempts, and an outcome.",
  configurations:
    "The settings that resulted from your changes, with verification state and history.",
  software: "The software you use, why you use it, and where it is installed.",
  knowledge: "Reusable notes, commands, and how-tos distilled from journal entries.",
  settings: "App preferences and data management.",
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
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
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
      const [info, devs, sess, tags, countRows] = await Promise.all([
        api.appInfo(),
        api.listDevices(),
        api.listSessions(),
        api.listTags(),
        api.deviceEntryCounts(),
      ]);
      setAppInfo(info);
      setDevices(devs);
      setSessions(sess);
      setAllTags(tags);
      setCounts(new Map(countRows.map((c) => [c.device_id, c.entry_count])));
      setRefreshToken((t) => t + 1);
    } catch (e) {
      setLoadError(String(e));
    }
  }, []);

  useEffect(() => {
    refreshAll();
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
    setSection(next);
    setView({ kind: "list" });
  }

  /** Open an entry from the Journal list: drafts open directly in
   * the editor (so a half-written note is one click from resuming);
   * published/archived entries open the read-only detail view. */
  async function openEntry(entry: JournalEntry) {
    if (entry.status === "draft") {
      await editEntry(entry.id);
      return;
    }
    await openDetail(entry.id);
  }

  async function openDetail(id: string) {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setView({ kind: "detail", id });
  }

  async function newEntry() {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setEditorDetail(null);
    setSection("journal");
    setView({ kind: "editor-new" });
  }

  async function editEntry(id: string) {
    if (!(await leaveEditor())) return;
    setEditorDirty(false);
    editorAutosaveRef.current = null;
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
   * the lists and exit to the Journal view. The toast is the only
   * confirmation shown in the list view. */
  function onSaved(entry: JournalEntry, opts: { exit: boolean }) {
    refreshAll();
    if (opts.exit) {
      setEditorDirty(false);
      editorAutosaveRef.current = null;
      setView({ kind: "list" });
      showToast(entry.status === "published" ? "Published." : "Draft saved.", "success");
    }
  }

  /** Editor closed without an explicit save (Cancel, or Back after
   * an autosave already ran): go to the Journal list. */
  function onEditorDone() {
    setEditorDirty(false);
    editorAutosaveRef.current = null;
    setView({ kind: "list" });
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
            onBack={() => setView({ kind: "list" })}
            onEdit={editEntry}
            onOpenEntry={openDetail}
            onChanged={refreshAll}
          />
        )}
        {section === "journal" && view.kind === "editor-new" && (
          <EntryEditor
            initial={null}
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
        {section !== "journal" && section !== "devices" && (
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
