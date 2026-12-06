import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/api";
import { formatBytes, fromDatetimeLocalValue, toDatetimeLocalValue } from "../lib/dates";
import {
  ENTRY_TYPES,
  type Attachment,
  type Device,
  type ExperimentSession,
  type JournalEntry,
  type JournalEntryDetail,
  type Tag,
} from "../lib/types";
import TagInput from "./TagInput";

interface EntryEditorProps {
  /** Null for a new entry; a loaded detail for editing. */
  initial: JournalEntryDetail | null;
  /** Pre-link a new entry to this session (set when the editor was
   * opened from a session's detail view). Editing an existing entry
   * never uses this — its stored session wins. */
  presetSessionId?: string | null;
  devices: Device[];
  sessions: ExperimentSession[];
  allTags: Tag[];
  /** Refresh the parent's lists after a successful save. `opts.exit`
   * is true when the save came from Publish / Save Draft (the editor
   * is about to close); false for an autosave, where the editor may
   * stay open. */
  onSaved: (entry: JournalEntry, opts: { exit: boolean }) => void;
  /** Close the editor; `entryId` opens that entry's detail, null goes to the list. */
  onDone: (entryId: string | null) => void;
  onDirtyChange: (dirty: boolean) => void;
  /** The parent stores this so leaving the editor (sidebar, Back,
   * another entry) can autosave first. See `autosave` below. */
  onAutosaveReady: (autosave: () => Promise<{ ok: boolean; toast: string | null }>) => void;
}

const empty = (v: string | null | undefined) => (v == null || v.trim() === "" ? null : v.trim());
const nullIfEmpty = (s: string) => (s.trim() === "" ? null : s.trim());

/** Optional sections of the quick-entry card. The four quick-adds are
 * the ones the design surfaces; "more" holds the remaining fields
 * (procedure, outcome, file paths, tags, session, occurred at). */
type Section = "reason" | "commands" | "attachments" | "recovery" | "more";

const SECTION_LABELS: Record<Section, string> = {
  reason: "Add reason",
  commands: "Add commands",
  attachments: "Add screenshots",
  recovery: "Add recovery instructions",
  more: "More options",
};

/**
 * Quick-entry editor: one card, title + type/device + "What did you
 * do?" up front, everything else behind "+ Add …" links that expand
 * inline. A basic entry needs only title + type + device + description.
 *
 * Behaviour: for a new entry the Device selector defaults to the
 * current computer when it is registered (see the effect below).
 * Publish / Save Draft exits to the Journal list once the backend
 * confirms the save. Leaving any other way (sidebar, Back, another
 * entry) autosaves a draft first via `autosave` — Cancel is the only
 * path that discards. "Saved" is only shown after the backend
 * confirms the write.
 */
export default function EntryEditor({
  initial,
  presetSessionId,
  devices,
  sessions,
  allTags,
  onSaved,
  onDone,
  onDirtyChange,
  onAutosaveReady,
}: EntryEditorProps) {
  const entry = initial?.entry ?? null;
  const [entryId, setEntryId] = useState<string | null>(entry?.id ?? null);
  const [title, setTitle] = useState(entry?.title ?? "");
  const [deviceId, setDeviceId] = useState(entry?.device_id ?? "");
  const [entryType, setEntryType] = useState(entry?.entry_type ?? "general_note");
  const [description, setDescription] = useState(entry?.description ?? "");
  const [reason, setReason] = useState(entry?.reason ?? "");
  const [procedure, setProcedure] = useState(entry?.procedure ?? "");
  const [outcome, setOutcome] = useState(entry?.outcome ?? "");
  const [recovery, setRecovery] = useState(entry?.recovery_instructions ?? "");
  const [commands, setCommands] = useState(entry?.commands ?? "");
  const [filePathsText, setFilePathsText] = useState((entry?.file_paths ?? []).join("\n"));
  const [tags, setTags] = useState<string[]>((initial?.tags ?? []).map((t) => t.name));
  const [sessionId, setSessionId] = useState(entry?.session_id ?? presetSessionId ?? "");
  /** The session the entry was actually persisted with, as last
   * confirmed by a save. A preset session (a new entry opened from
   * a session) is NOT confirmed until the first save — changing it
   * before then is a first link, not a move, and must not prompt
   * (M8). The ref — not state — is used so the autosave closure
   * always sees the latest confirmed value. */
  const confirmedSessionIdRef = useRef(entry?.session_id ?? "");
  const [occurredAt, setOccurredAt] = useState(toDatetimeLocalValue(entry?.occurred_at));
  const [attachments, setAttachments] = useState<Attachment[]>(initial?.attachments ?? []);
  const [manualPath, setManualPath] = useState("");
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Which optional sections start open: any section that already has
  // content (editing an entry must not hide what it already holds).
  const [openSections, setOpenSections] = useState<Set<Section>>(() => {
    const open = new Set<Section>();
    if (entry?.reason?.trim()) open.add("reason");
    if (entry?.commands?.trim()) open.add("commands");
    if (entry?.recovery_instructions?.trim()) open.add("recovery");
    if ((initial?.attachments ?? []).length > 0) open.add("attachments");
    if (
      entry?.procedure?.trim() ||
      entry?.outcome?.trim() ||
      (entry?.file_paths ?? []).length > 0 ||
      (initial?.tags ?? []).length > 0 ||
      entry?.session_id ||
      entry?.occurred_at ||
      // A pre-linked session (opened from a session's detail view)
      // must be visible, not hidden behind collapsed "More options".
      presetSessionId
    ) {
      open.add("more");
    }
    return open;
  });
  // Snapshot of the last saved state. Until the first save this is
  // null and `snapshot` (the initial entry / blank new entry) is the
  // baseline; after a save, dirty is measured against what was saved,
  // so "Unsaved changes" clears until the user edits again.
  const [savedSnapshot, setSavedSnapshot] = useState<string | null>(null);

  const snapshot = useMemo(
    () =>
      JSON.stringify({
        title: entry?.title ?? "",
        deviceId: entry?.device_id ?? "",
        entryType: entry?.entry_type ?? "general_note",
        description: entry?.description ?? "",
        reason: entry?.reason ?? "",
        procedure: entry?.procedure ?? "",
        outcome: entry?.outcome ?? "",
        recovery: entry?.recovery_instructions ?? "",
        commands: entry?.commands ?? "",
        filePathsText: (entry?.file_paths ?? []).join("\n"),
        tags: (initial?.tags ?? []).map((t) => t.name),
        sessionId: entry?.session_id ?? presetSessionId ?? "",
        occurredAt: toDatetimeLocalValue(entry?.occurred_at),
      }),
    [entry, initial],
  );

  const current = JSON.stringify({
    title,
    deviceId,
    entryType,
    description,
    reason,
    procedure,
    outcome,
    recovery,
    commands,
    filePathsText,
    tags,
    sessionId,
    occurredAt,
  });
  const dirty = current !== (savedSnapshot ?? snapshot);

  useEffect(() => {
    onDirtyChange(dirty);
  }, [dirty, onDirtyChange]);

  // Default device for NEW entries: the current computer, when it is
  // registered. Only for new entries (initial === null) — editing an
  // existing entry never changes its device. Only applies while the
  // user has not picked a device themselves, and only once the device
  // list has loaded (so the resolved device is actually selectable).
  // Unregistered machine → getCurrentDevice returns null → no
  // preselection, no registration, no guessing.
  const deviceIdRef = useRef(deviceId);
  deviceIdRef.current = deviceId;
  const defaultDeviceResolved = useRef(false);
  useEffect(() => {
    if (initial !== null || defaultDeviceResolved.current || devices.length === 0) return;
    let cancelled = false;
    api
      .getCurrentDevice()
      .then((d) => {
        if (cancelled) return;
        defaultDeviceResolved.current = true;
        if (d && deviceIdRef.current === "" && devices.some((dev) => dev.id === d.id)) {
          setDeviceId(d.id);
        }
      })
      .catch(() => {
        defaultDeviceResolved.current = true;
      });
    return () => {
      cancelled = true;
    };
  }, [initial, devices]);

  // beforeunload protection for dirty editors.
  useEffect(() => {
    if (!dirty) return;
    const handler = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", handler);
    return () => window.removeEventListener("beforeunload", handler);
  }, [dirty]);

  function openSection(section: Section) {
    setOpenSections((prev) => new Set(prev).add(section));
  }

  /** Collapse a section, clearing its field. Attachments and "More"
   * only collapse — attachments are already-saved files, and "More"
   * holds several fields, so neither is cleared by collapsing. */
  function closeSection(section: Section) {
    if (section === "reason") setReason("");
    if (section === "commands") setCommands("");
    if (section === "recovery") setRecovery("");
    setOpenSections((prev) => {
      const next = new Set(prev);
      next.delete(section);
      return next;
    });
  }

  function filePaths(): string[] | null {
    const paths = filePathsText
      .split("\n")
      .map((p) => p.trim())
      .filter((p) => p !== "");
    return paths.length > 0 ? paths : null;
  }

  /**
   * The one save path. Returns the saved entry, or null when the save
   * did not happen (validation error or backend failure — the error
   * is shown and the editor stays open).
   *
   * `allowDerivedTitle` is autosave-only: when the user typed a
   * description but no title, the draft is saved with the
   * description's first line as its title (max 80 chars) so the
   * backend's title requirement does not lose the note. Explicit
   * Publish / Save Draft keep the "Title is required" error instead
   * of inventing a title.
   */
  async function saveInternal(
    status: "draft" | "published" | "archived",
    opts: { allowDerivedTitle: boolean; exit: boolean },
  ): Promise<JournalEntry | null> {
    const effectiveTitle =
      title.trim() !== ""
        ? title.trim()
        : opts.allowDerivedTitle
          ? description.trim().split("\n")[0].slice(0, 80)
          : "";
    if (effectiveTitle === "") {
      setError("Title is required.");
      return null;
    }
    /**
     * Reassignment guard: moving an entry from one session to a
     * different one asks first, naming the old session — on explicit
     * save only. Autosave never reaches this prompt: it defers an
     * unconfirmed move instead (see autosave), so no window.confirm
     * can appear mid-navigation (M8). Declining reverts just the
     * session selector; the save continues with the old session so
     * the other field changes are still persisted. First links (no
     * session → a session) and unlinking (session → no session) do
     * not ask.
     */
    const prevSessionId = confirmedSessionIdRef.current;
    let effectiveSessionId = sessionId;
    if (prevSessionId !== "" && sessionId !== "" && sessionId !== prevSessionId) {
      const oldSession = sessions.find((s) => s.id === prevSessionId);
      const newSession = sessions.find((s) => s.id === sessionId);
      const oldName = oldSession ? `“${oldSession.title}”` : "its current session";
      const newName = newSession ? `“${newSession.title}”` : "another session";
      if (!window.confirm(`Move this entry from ${oldName} to ${newName}?`)) {
        effectiveSessionId = prevSessionId;
        setSessionId(prevSessionId);
      }
    }
    setSaving(true);
    setError(null);
    setSaved(false);
    try {
      const occurred = fromDatetimeLocalValue(occurredAt);
      let savedEntry: JournalEntry;
      if (entryId === null) {
        const created = await api.createEntry(
          {
            device_id: deviceId === "" ? null : deviceId,
            title: effectiveTitle,
            entry_type: entryType,
            description: nullIfEmpty(description),
            reason: nullIfEmpty(reason),
            procedure: nullIfEmpty(procedure),
            outcome: nullIfEmpty(outcome),
            recovery_instructions: nullIfEmpty(recovery),
            commands: nullIfEmpty(commands),
            file_paths: filePaths(),
            session_id: effectiveSessionId === "" ? null : effectiveSessionId,
            source: null,
            status,
            occurred_at: occurred,
          },
          tags,
        );
        setEntryId(created.id);
        savedEntry = created;
      } else {
        savedEntry = await api.updateEntry(
          entryId,
          {
            title: effectiveTitle,
            entry_type: entryType,
            description: empty(description) ?? "",
            reason: empty(reason) ?? "",
            procedure: empty(procedure) ?? "",
            outcome: empty(outcome) ?? "",
            recovery_instructions: empty(recovery) ?? "",
            commands: empty(commands) ?? "",
            file_paths: filePaths() ?? [],
            status,
            occurred_at: occurred ?? undefined,
            ...(deviceId === ""
              ? { clear_device_id: true }
              : { device_id: deviceId }),
            ...(effectiveSessionId === ""
              ? { clear_session_id: true }
              : { session_id: effectiveSessionId }),
          },
          tags,
        );
      }
      onSaved(savedEntry, { exit: opts.exit });
      // What was actually persisted becomes the confirmed session,
      // so a later change away from it asks again.
      confirmedSessionIdRef.current = effectiveSessionId;
      // The saved state becomes the new clean baseline (see savedSnapshot).
      // deviceId/sessionId are stored as the raw form strings, matching
      // `current` above, so the comparison is exact.
      setSavedSnapshot(
        JSON.stringify({
          title: effectiveTitle,
          deviceId,
          entryType,
          description,
          reason,
          procedure,
          outcome,
          recovery,
          commands,
          filePathsText,
          tags,
          sessionId: effectiveSessionId,
          occurredAt,
        }),
      );
      setSaved(true);
      return savedEntry;
    } catch (e) {
      setError(String(e));
      return null;
    } finally {
      setSaving(false);
    }
  }

  /** Explicit Publish / Save Draft: save, and on backend confirmation
   * exit back to the Journal list. On error the editor stays open. */
  async function saveExplicit(status: "draft" | "published") {
    const savedEntry = await saveInternal(status, { allowDerivedTitle: false, exit: true });
    if (savedEntry) onDone(savedEntry.id);
  }

  /**
   * Autosave, invoked by the parent when the user leaves the editor
   * without pressing Publish / Save Draft / Cancel. Saves only when
   * there is something to save (dirty, and a title or a description);
   * a new entry becomes a draft, an existing entry keeps its current
   * status (a published entry is NOT silently demoted to draft).
   * Returns whether leaving is safe and, on success, the toast text.
   * Cancel never calls this — it discards deliberately.
   */
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;
  async function autosave(): Promise<{ ok: boolean; toast: string | null }> {
    if (!dirtyRef.current) return { ok: true, toast: null };
    if (title.trim() === "" && description.trim() === "") return { ok: true, toast: null };
    // M8: an unconfirmed session move must not be autosaved, and
    // must not trigger a window.confirm mid-navigation. Decline the
    // leave instead: the user stays in the editor with the selector
    // unchanged, and an explicit save prompts for the move.
    const prevSessionId = confirmedSessionIdRef.current;
    if (prevSessionId !== "" && sessionId !== "" && sessionId !== prevSessionId) {
      return {
        ok: false,
        toast: "Session change needs confirmation — save explicitly to confirm the move.",
      };
    }
    const status: "draft" | "published" | "archived" =
      entry?.status === "published" || entry?.status === "archived" ? entry.status : "draft";
    const savedEntry = await saveInternal(status, { allowDerivedTitle: true, exit: false });
    if (!savedEntry) return { ok: false, toast: null };
    return {
      ok: true,
      toast: status === "draft" ? "Saved as draft" : "Changes saved",
    };
  }

  // Keep the parent's autosave handle fresh after every render, so it
  // always closes over the latest form state.
  useEffect(() => {
    onAutosaveReady(autosave);
  });

  async function refreshAttachments() {
    if (!entryId) return;
    try {
      setAttachments(await api.listAttachments(entryId));
    } catch (e) {
      setError(String(e));
    }
  }

  async function attachPath(path: string) {
    if (!entryId || path.trim() === "") return;
    setSaving(true);
    setError(null);
    try {
      await api.addAttachment(entryId, path.trim());
      await refreshAttachments();
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  async function pickFile() {
    try {
      const picked = await api.pickAttachmentFile();
      if (picked) await attachPath(picked);
    } catch (e) {
      setError(String(e));
    }
  }

  function cancel() {
    if (dirty && !window.confirm("Discard unsaved changes?")) return;
    onDone(entryId);
  }

  const quickSections: Section[] = ["reason", "commands", "attachments", "recovery"];
  const closedQuick = quickSections.filter((s) => !openSections.has(s));

  return (
    <div className="quick-entry-card">
      <form
        className="quick-entry-form"
        onSubmit={(e) => {
          e.preventDefault();
          saveExplicit("published");
        }}
      >
        <h2>{entryId ? "Edit entry" : "New journal entry"}</h2>
        <p className="card-subtitle">
          {entryId
            ? "Changes save to the same entry."
            : "Title, type, device and description are enough to start."}
        </p>

        {error && (
          <div className="error-box">
            <p>{error}</p>
            <button type="button" className="btn" onClick={() => setError(null)}>
              Dismiss
            </button>
          </div>
        )}
        {saved && !error && <p className="status-line">Saved.</p>}
        {saving && <p className="status-line">Saving…</p>}

        <div className="qe-field">
          <label htmlFor="editor-title">Title</label>
          <input
            id="editor-title"
            className="title-input"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder="What did you do or learn?"
            autoFocus
          />
        </div>

        <div className="qe-row">
          <div className="qe-field">
            <label htmlFor="editor-type">Type</label>
            <select id="editor-type" value={entryType} onChange={(e) => setEntryType(e.target.value)}>
              {ENTRY_TYPES.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.label}
                </option>
              ))}
            </select>
          </div>
          <div className="qe-field">
            <label htmlFor="editor-device">Device</label>
            <select id="editor-device" value={deviceId} onChange={(e) => setDeviceId(e.target.value)}>
              <option value="">General knowledge — no device</option>
              {devices.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.nickname} ({d.platform})
                </option>
              ))}
            </select>
          </div>
        </div>

        <div className="qe-field">
          <label htmlFor="editor-description">What did you do?</label>
          <textarea
            id="editor-description"
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            placeholder="What happened, in your own words. Line breaks are kept."
            rows={3}
          />
        </div>

        {openSections.has("reason") && (
          <div className="qe-field">
            <div className="qe-field-head">
              <label htmlFor="editor-reason">Reason</label>
              <button type="button" className="qe-remove" onClick={() => closeSection("reason")}>
                Remove
              </button>
            </div>
            <textarea
              id="editor-reason"
              value={reason}
              onChange={(e) => setReason(e.target.value)}
              placeholder="Why did you do this? What problem were you solving?"
              rows={3}
            />
          </div>
        )}

        {openSections.has("commands") && (
          <div className="qe-field">
            <div className="qe-field-head">
              <label htmlFor="editor-commands">Commands</label>
              <button type="button" className="qe-remove" onClick={() => closeSection("commands")}>
                Remove
              </button>
            </div>
            <textarea
              id="editor-commands"
              className="mono"
              value={commands}
              onChange={(e) => setCommands(e.target.value)}
              placeholder={"mklink /J ...\nIndentation is preserved."}
              spellCheck={false}
              rows={3}
            />
            <span className="field-hint">Stored as text only — the app never runs these commands.</span>
          </div>
        )}

        {openSections.has("attachments") && (
          <div className="qe-field">
            <div className="qe-field-head">
              <span className="qe-label">Screenshots &amp; files</span>
              <button type="button" className="qe-remove" onClick={() => closeSection("attachments")}>
                Collapse
              </button>
            </div>
            {entryId === null ? (
              <span className="field-hint">
                Save the entry first — attachments can be added once it exists.
              </span>
            ) : (
              <>
                {attachments.length > 0 && (
                  <ul className="file-list">
                    {attachments.map((a) => (
                      <li key={a.id}>
                        {a.original_filename} · {formatBytes(a.size_bytes)}
                        <span className="path">{a.relative_path}</span>
                      </li>
                    ))}
                  </ul>
                )}
                <div className="attach-row">
                  <button type="button" className="btn" onClick={pickFile} disabled={saving}>
                    Choose a file…
                  </button>
                  <input
                    type="text"
                    value={manualPath}
                    onChange={(e) => setManualPath(e.target.value)}
                    placeholder="…or paste a file path here"
                    aria-label="File path to attach"
                  />
                  <button
                    type="button"
                    className="btn"
                    disabled={saving || manualPath.trim() === ""}
                    onClick={() => {
                      attachPath(manualPath);
                      setManualPath("");
                    }}
                  >
                    Attach
                  </button>
                </div>
                <span className="field-hint">
                  The file is copied into the app’s attachments folder; the original is untouched.
                </span>
              </>
            )}
          </div>
        )}

        {openSections.has("recovery") && (
          <div className="qe-field">
            <div className="qe-field-head">
              <label htmlFor="editor-recovery">Recovery instructions</label>
              <button type="button" className="qe-remove" onClick={() => closeSection("recovery")}>
                Remove
              </button>
            </div>
            <textarea
              id="editor-recovery"
              value={recovery}
              onChange={(e) => setRecovery(e.target.value)}
              placeholder="How do I undo or repair this? What should I check first, and what must I never do?"
              rows={3}
            />
          </div>
        )}

        {openSections.has("more") && (
          <div className="qe-more">
            <div className="qe-field">
              <label htmlFor="editor-procedure">Procedure</label>
              <textarea
                id="editor-procedure"
                value={procedure}
                onChange={(e) => setProcedure(e.target.value)}
                placeholder="Steps taken, in order. Line breaks are kept."
                rows={3}
              />
            </div>
            <div className="qe-field">
              <label htmlFor="editor-outcome">Outcome</label>
              <textarea
                id="editor-outcome"
                value={outcome}
                onChange={(e) => setOutcome(e.target.value)}
                placeholder="What happened as a result? Did it work?"
                rows={3}
              />
            </div>
            <div className="qe-field">
              <label htmlFor="editor-paths">File paths</label>
              <textarea
                id="editor-paths"
                className="mono"
                value={filePathsText}
                onChange={(e) => setFilePathsText(e.target.value)}
                placeholder={"/Users/you/notes.txt\nOne path per line."}
                spellCheck={false}
                rows={2}
              />
            </div>
            <div className="qe-field">
              <label htmlFor="editor-tags">Tags</label>
              <TagInput tags={tags} onChange={setTags} suggestions={allTags.map((t) => t.name)} />
            </div>
            <div className="qe-field">
              <label htmlFor="editor-session">Experiment session</label>
              <select id="editor-session" value={sessionId} onChange={(e) => setSessionId(e.target.value)}>
                <option value="">No session</option>
                {sessions.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.title} ({s.status})
                    {s.status !== "in_progress" ? " — closed" : ""}
                  </option>
                ))}
              </select>
              <span className="field-hint">
                Link this entry to an existing experiment session, or leave it standalone.
                {(() => {
                  const picked = sessions.find((s) => s.id === sessionId);
                  return picked && picked.status !== "in_progress"
                    ? " This session is closed — the entry will still link to it, but the work is finished."
                    : "";
                })()}
              </span>
            </div>
            <div className="qe-field">
              <label htmlFor="editor-occurred">Occurred at</label>
              <input
                id="editor-occurred"
                type="datetime-local"
                value={occurredAt}
                onChange={(e) => setOccurredAt(e.target.value)}
              />
              <span className="field-hint">When it happened. Blank means “now” (uses the creation time).</span>
            </div>
          </div>
        )}

        {(closedQuick.length > 0 || !openSections.has("more")) && (
          <div className="qe-add-row">
            {[...closedQuick, ...(!openSections.has("more") ? (["more"] as Section[]) : [])].map(
              (s, i) => (
                <span key={s}>
                  {i > 0 && <span className="qe-sep"> · </span>}
                  <button type="button" className="qe-add" onClick={() => openSection(s)}>
                    + {SECTION_LABELS[s]}
                  </button>
                </span>
              ),
            )}
          </div>
        )}

        <div className="qe-actions">
          <div className="btn-row">
            <button type="button" className="btn btn-quiet" onClick={cancel}>
              Cancel
            </button>
            <button
              type="button"
              className="btn btn-quiet"
              onClick={() => saveExplicit("draft")}
              disabled={saving || title.trim() === ""}
            >
              {saving ? "Saving…" : "Save Draft"}
            </button>
            {dirty && <span className="status-line">Unsaved changes</span>}
          </div>
          <button type="submit" className="btn-save-entry" disabled={saving || title.trim() === ""}>
            {saving ? "Saving…" : "Save entry"}
          </button>
        </div>
      </form>
    </div>
  );
}
