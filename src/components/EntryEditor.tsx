import { useEffect, useMemo, useState } from "react";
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
  devices: Device[];
  sessions: ExperimentSession[];
  allTags: Tag[];
  /** Refresh the parent's lists after a successful save. */
  onSaved: (entry: JournalEntry) => void;
  /** Close the editor; `entryId` opens that entry's detail, null goes to the list. */
  onDone: (entryId: string | null) => void;
  onDirtyChange: (dirty: boolean) => void;
}

const empty = (v: string | null | undefined) => (v == null || v.trim() === "" ? null : v.trim());
const nullIfEmpty = (s: string) => (s.trim() === "" ? null : s.trim());

/**
 * The journal editor. A basic entry needs only title + type + device +
 * description; everything else lives under "More details".
 *
 * After the first save the editor stays open in edit mode (same entry id),
 * so attachments can be added to a just-created entry. "Saved" is only
 * shown after the backend confirms the write.
 */
export default function EntryEditor({
  initial,
  devices,
  sessions,
  allTags,
  onSaved,
  onDone,
  onDirtyChange,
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
  const [commands, setCommands] = useState(entry?.commands ?? "");
  const [filePathsText, setFilePathsText] = useState((entry?.file_paths ?? []).join("\n"));
  const [tags, setTags] = useState<string[]>((initial?.tags ?? []).map((t) => t.name));
  const [sessionId, setSessionId] = useState(entry?.session_id ?? "");
  const [occurredAt, setOccurredAt] = useState(toDatetimeLocalValue(entry?.occurred_at));
  const [attachments, setAttachments] = useState<Attachment[]>(initial?.attachments ?? []);
  const [manualPath, setManualPath] = useState("");
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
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
        commands: entry?.commands ?? "",
        filePathsText: (entry?.file_paths ?? []).join("\n"),
        tags: (initial?.tags ?? []).map((t) => t.name),
        sessionId: entry?.session_id ?? "",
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

  // beforeunload protection for dirty editors.
  useEffect(() => {
    if (!dirty) return;
    const handler = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", handler);
    return () => window.removeEventListener("beforeunload", handler);
  }, [dirty]);

  function filePaths(): string[] | null {
    const paths = filePathsText
      .split("\n")
      .map((p) => p.trim())
      .filter((p) => p !== "");
    return paths.length > 0 ? paths : null;
  }

  async function save(status: "draft" | "published") {
    if (title.trim() === "") {
      setError("Title is required.");
      return;
    }
    setSaving(true);
    setError(null);
    setSaved(false);
    try {
      const occurred = fromDatetimeLocalValue(occurredAt);
      if (entryId === null) {
        const created = await api.createEntry(
          {
            device_id: deviceId === "" ? null : deviceId,
            title: title.trim(),
            entry_type: entryType,
            description: nullIfEmpty(description),
            reason: nullIfEmpty(reason),
            procedure: nullIfEmpty(procedure),
            outcome: nullIfEmpty(outcome),
            commands: nullIfEmpty(commands),
            file_paths: filePaths(),
            session_id: sessionId === "" ? null : sessionId,
            source: null,
            status,
            occurred_at: occurred,
          },
          tags,
        );
        setEntryId(created.id);
        onSaved(created);
      } else {
        const updated = await api.updateEntry(
          entryId,
          {
            title: title.trim(),
            entry_type: entryType,
            description: empty(description) ?? "",
            reason: empty(reason) ?? "",
            procedure: empty(procedure) ?? "",
            outcome: empty(outcome) ?? "",
            commands: empty(commands) ?? "",
            file_paths: filePaths() ?? [],
            status,
            occurred_at: occurred ?? undefined,
            ...(deviceId === ""
              ? { clear_device_id: true }
              : { device_id: deviceId }),
            ...(sessionId === ""
              ? { clear_session_id: true }
              : { session_id: sessionId }),
          },
          tags,
        );
        onSaved(updated);
      }
      // The saved state becomes the new clean baseline (see savedSnapshot).
      // deviceId/sessionId are stored as the raw form strings, matching
      // `current` above, so the comparison is exact.
      setSavedSnapshot(
        JSON.stringify({
          title: title.trim(),
          deviceId,
          entryType,
          description,
          reason,
          procedure,
          outcome,
          commands,
          filePathsText,
          tags,
          sessionId,
          occurredAt,
        }),
      );
      setSaved(true);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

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

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>{entryId ? "Edit entry" : "New entry"}</h2>
          <p>{entryId ? "Changes save to the same entry." : "Title, type, device and description are enough to start."}</p>
        </div>
        <button type="button" className="btn" onClick={cancel}>
          {saved || entryId ? "View entry" : "Cancel"}
        </button>
      </div>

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

      <form
        className="editor-form"
        onSubmit={(e) => {
          e.preventDefault();
          save("published");
        }}
      >
        <div className="field">
          <label htmlFor="editor-title">Title *</label>
          <input
            id="editor-title"
            className="title-input"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder="What did you do or learn?"
            autoFocus
          />
        </div>

        <div className="form-row">
          <div className="field">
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
          <div className="field">
            <label htmlFor="editor-type">Type</label>
            <select id="editor-type" value={entryType} onChange={(e) => setEntryType(e.target.value)}>
              {ENTRY_TYPES.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.label}
                </option>
              ))}
            </select>
          </div>
        </div>

        <div className="field">
          <label htmlFor="editor-description">Description</label>
          <textarea
            id="editor-description"
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            placeholder="What happened, in your own words. Line breaks are kept."
          />
        </div>

        <details className="more-details">
          <summary>More details</summary>
          <div className="inner">
            <div className="field">
              <label htmlFor="editor-reason">Why</label>
              <textarea
                id="editor-reason"
                value={reason}
                onChange={(e) => setReason(e.target.value)}
                placeholder="Why did you do this? What problem were you solving?"
              />
            </div>
            <div className="field">
              <label htmlFor="editor-procedure">Procedure</label>
              <textarea
                id="editor-procedure"
                value={procedure}
                onChange={(e) => setProcedure(e.target.value)}
                placeholder="Steps taken, in order. Line breaks are kept."
              />
            </div>
            <div className="field">
              <label htmlFor="editor-outcome">Outcome</label>
              <textarea
                id="editor-outcome"
                value={outcome}
                onChange={(e) => setOutcome(e.target.value)}
                placeholder="What happened as a result? Did it work?"
              />
            </div>
            <div className="field">
              <label htmlFor="editor-commands">Commands</label>
              <textarea
                id="editor-commands"
                className="mono"
                value={commands}
                onChange={(e) => setCommands(e.target.value)}
                placeholder={"mklink /J ...\nIndentation is preserved."}
                spellCheck={false}
              />
              <span className="field-hint">
                Stored as text only — the app never runs these commands.
              </span>
            </div>
            <div className="field">
              <label htmlFor="editor-paths">File paths</label>
              <textarea
                id="editor-paths"
                className="mono"
                value={filePathsText}
                onChange={(e) => setFilePathsText(e.target.value)}
                placeholder={"/Users/you/notes.txt\nOne path per line."}
                spellCheck={false}
              />
            </div>
            <div className="field">
              <label htmlFor="editor-tags">Tags</label>
              <TagInput tags={tags} onChange={setTags} suggestions={allTags.map((t) => t.name)} />
            </div>
            <div className="field">
              <label htmlFor="editor-session">Experiment session</label>
              <select id="editor-session" value={sessionId} onChange={(e) => setSessionId(e.target.value)}>
                <option value="">No session</option>
                {sessions.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.title} ({s.status})
                  </option>
                ))}
              </select>
              <span className="field-hint">
                Link this entry to an existing experiment session. Sessions themselves are
                managed in a later milestone.
              </span>
            </div>
            <div className="field">
              <label htmlFor="editor-occurred">Occurred at</label>
              <input
                id="editor-occurred"
                type="datetime-local"
                value={occurredAt}
                onChange={(e) => setOccurredAt(e.target.value)}
              />
              <span className="field-hint">When it happened. Blank means “now” (uses the creation time).</span>
            </div>
            <div className="field">
              <label>Attachments</label>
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
          </div>
        </details>

        <div className="btn-row">
          <button type="button" className="btn" onClick={() => save("draft")} disabled={saving || title.trim() === ""}>
            {saving ? "Saving…" : "Save Draft"}
          </button>
          <button type="submit" className="btn btn-primary" disabled={saving || title.trim() === ""}>
            {saving ? "Saving…" : "Publish"}
          </button>
          <button type="button" className="btn" onClick={cancel}>
            Cancel
          </button>
          {dirty && <span className="status-line">Unsaved changes</span>}
        </div>
      </form>
    </div>
  );
}
