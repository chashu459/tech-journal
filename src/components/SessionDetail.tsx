import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { formatDate, formatDateTime } from "../lib/dates";
import {
  isSessionClosed,
  sessionStatusLabel,
  type CommandGroup,
  type Device,
  type ExperimentSession,
  type ExperimentSessionDetail,
  type JournalEntry,
  type SessionCommand,
  type UpdateExperimentSession,
} from "../lib/types";
import CommandRow from "./CommandRow";
import EmptyState from "./EmptyState";
import EntryCard from "./EntryCard";

interface SessionDetailProps {
  sessionId: string;
  devicesById: Map<string, Device>;
  /** All sessions, so reassignment can name the entry's other session. */
  sessions: ExperimentSession[];
  onBack: () => void;
  onNewEntry: (sessionId: string) => void;
  onOpenEntry: (entry: JournalEntry) => void;
  /** Called after any mutation so the parent refreshes its lists. */
  onChanged: () => void;
  /** Called after the session is deleted so the parent shows the list. */
  onDeleted: () => void;
  /** Bumped by the parent's refresh (e.g. after a restore) so an
   * open detail reloads instead of showing pre-restore records
   * with actions against the restored database (M11). */
  refreshToken?: number;
}

type LifecyclePanel = { mode: "end" } | { mode: "reopen" } | null;

/**
 * Session detail (migration 0011): a session is a period of work,
 * not a task that succeeds or fails, so it is either In progress or
 * Ended. Ending only records the end time; reopening clears it and
 * opens a fresh active period. The retrospective (title,
 * description, outcome text) is content, not a verdict — it is
 * edited inline here, with Save/Discard when dirty, and ending or
 * reopening never touches it. There is no separate edit mode.
 */
export default function SessionDetail({
  sessionId,
  devicesById,
  sessions,
  onBack,
  onNewEntry,
  onOpenEntry,
  onChanged,
  onDeleted,
  refreshToken,
}: SessionDetailProps) {
  const [detail, setDetail] = useState<ExperimentSessionDetail | null>(null);
  const [allEntries, setAllEntries] = useState<JournalEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [panel, setPanel] = useState<LifecyclePanel>(null);
  const [associateId, setAssociateId] = useState("");
  /** Command groups: the new-group form and the group being renamed. */
  const [newGroupTitle, setNewGroupTitle] = useState("");
  const [newGroupDescription, setNewGroupDescription] = useState("");
  const [editingGroupId, setEditingGroupId] = useState<string | null>(null);
  const [editGroupTitle, setEditGroupTitle] = useState("");
  const [editGroupDescription, setEditGroupDescription] = useState("");
  /** Inline retrospective drafts: title, description, outcome
   * text, and primary device. Reset from the loaded session
   * whenever it changes (initial load, after a save, after a
   * restore); typing never triggers a reset, so drafts survive
   * while the user edits. */
  const [draftTitle, setDraftTitle] = useState("");
  const [draftDescription, setDraftDescription] = useState("");
  const [draftOutcome, setDraftOutcome] = useState("");
  const [draftDeviceId, setDraftDeviceId] = useState("");
  const [draftsFor, setDraftsFor] = useState<string | null>(null);

  // Monotonic id for the latest load() call. Loads can race when
  // the user hops between sessions or a post-mutation refresh
  // overlaps a new navigation — only the latest response may touch
  // state (H1). It also guards the entries list loaded alongside.
  const loadRequestRef = useRef(0);

  const load = useCallback(async () => {
    const requestId = ++loadRequestRef.current;
    setLoading(true);
    setError(null);
    try {
      const [d, entries] = await Promise.all([
        api.getSessionDetail(sessionId),
        api.listEntries(),
      ]);
      if (loadRequestRef.current !== requestId) return;
      if (!d) {
        setError("This session no longer exists.");
        setDetail(null);
      } else {
        setDetail(d);
      }
      setAllEntries(entries);
    } catch (e) {
      if (loadRequestRef.current !== requestId) return;
      setError(String(e));
    } finally {
      if (loadRequestRef.current === requestId) setLoading(false);
    }
  }, [sessionId, refreshToken]);

  useEffect(() => {
    load();
  }, [load]);

  // Reset the inline drafts whenever a (new or reloaded) session
  // arrives. Keyed on id + updated_at: a save bumps updated_at, so
  // the drafts reset to the saved values; typing does not change
  // either key, so drafts are untouched while editing.
  useEffect(() => {
    if (!detail) return;
    const key = `${detail.session.id}@${detail.session.updated_at}`;
    if (draftsFor === key) return;
    setDraftsFor(key);
    setDraftTitle(detail.session.title);
    setDraftDescription(detail.session.description ?? "");
    setDraftOutcome(detail.session.outcome ?? "");
    setDraftDeviceId(detail.session.device_id ?? "");
  }, [detail, draftsFor]);

  // Esc goes back to the sessions list.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onBack();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onBack]);

  async function mutate<T>(fn: () => Promise<T>, okNotice: string | null): Promise<T | null> {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const out = await fn();
      setNotice(okNotice);
      onChanged();
      await load();
      return out;
    } catch (e) {
      setError(String(e));
      return null;
    } finally {
      setBusy(false);
    }
  }

  /** End the session: only the end time is recorded. The
   * retrospective stays exactly as it is — add or edit it above,
   * any time. */
  async function confirmEnd() {
    if (!detail) return;
    const saved = await mutate(
      () => api.updateSession(detail.session.id, { status: "ended" }),
      "Session ended.",
    );
    if (saved) setPanel(null);
  }

  /** Reopen the session: clears the end time, opens a fresh active
   * period, and keeps the retrospective. */
  async function confirmReopen() {
    if (!detail) return;
    const saved = await mutate(
      () => api.updateSession(detail.session.id, { status: "in_progress" }),
      "Session reopened.",
    );
    if (saved) setPanel(null);
  }

  async function remove() {
    if (!detail) return;
    const count = detail.entry_count;
    if (
      !window.confirm(
        `Delete session “${detail.session.title}”? Its ${count} ${count === 1 ? "entry" : "entries"} will be kept, just unlinked from the session.`,
      )
    ) {
      return;
    }
    setBusy(true);
    try {
      await api.deleteSession(detail.session.id);
      onChanged();
      onDeleted();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  async function associate() {
    if (!detail || associateId === "") return;
    const entry = allEntries.find((e) => e.id === associateId);
    if (!entry) return;
    if (entry.session_id && entry.session_id !== detail.session.id) {
      const other = sessions.find((s) => s.id === entry.session_id);
      const otherTitle = other ? `“${other.title}”` : "another session";
      if (
        !window.confirm(
          `“${entry.title}” already belongs to ${otherTitle}. Move it to “${detail.session.title}” instead?`,
        )
      ) {
        return;
      }
    }
    const linked = await mutate(
      () => api.linkEntryToSession(entry.id, detail.session.id),
      `“${entry.title}” added to this session.`,
    );
    if (linked) setAssociateId("");
  }

  async function unlink(entry: JournalEntry) {
    if (
      !window.confirm(
        `Remove “${entry.title}” from this session? The entry itself will be kept.`,
      )
    ) {
      return;
    }
    await mutate(() => api.unlinkEntryFromSession(entry.id), `“${entry.title}” removed from this session.`);
  }

  /** Remove the DIRECT link between a command and this session.
   * Only offered for directly linked commands: a command that is
   * here only through an entry has no direct link to remove, and
   * removing the direct link never touches the entry link — the
   * command stays visible through its entry. */
  async function unlinkDirectCommand(sc: SessionCommand) {
    if (!detail) return;
    const c = sc.command;
    const via = sc.via_entries.map((v) => `“${v.title}”`).join(", ");
    if (
      !window.confirm(
        `Remove the direct link between “${c.command_text}” and this session?${
          via ? ` It stays visible through ${via}.` : " The command itself is kept."
        }`,
      )
    ) {
      return;
    }
    await mutate(
      () => api.unlinkCommandFromSession(detail.session.id, c.id),
      via
        ? `Direct link for “${c.command_text}” removed — still visible through its entry.`
        : `Direct link for “${c.command_text}” removed.`,
    );
  }

  // ------------------------------------------------------- command groups
  // Retrospective organization: groups never create associations and
  // never delete commands — moving a command between groups or
  // removing it from a group only changes its grouping.

  async function createGroup() {
    if (!detail) return;
    const title = newGroupTitle.trim();
    if (title === "") return;
    const created = await mutate(
      () =>
        api.createCommandGroup(
          detail.session.id,
          title,
          newGroupDescription.trim() === "" ? null : newGroupDescription.trim(),
        ),
      `Group “${title}” created.`,
    );
    if (created) {
      setNewGroupTitle("");
      setNewGroupDescription("");
    }
  }

  async function saveGroupEdit(groupId: string) {
    const title = editGroupTitle.trim();
    if (title === "") return;
    const saved = await mutate(
      () =>
        api.updateCommandGroup(
          groupId,
          title,
          editGroupDescription.trim() === "" ? null : editGroupDescription.trim(),
        ),
      "Group updated.",
    );
    if (saved) setEditingGroupId(null);
  }

  async function deleteGroup(group: CommandGroup) {
    if (!detail) return;
    const count = detail.commands.filter((sc) => sc.group_id === group.id).length;
    if (
      !window.confirm(
        `Delete group “${group.title}”? Its ${count} ${count === 1 ? "command" : "commands"} stay in the session, ungrouped.`,
      )
    ) {
      return;
    }
    await mutate(() => api.deleteCommandGroup(group.id), `Group “${group.title}” deleted.`);
  }

  /** Move a command to a group, or back to Ungrouped (null). The
   * select's value is the group's id, or "" for Ungrouped. */
  async function moveCommand(sc: SessionCommand, groupId: string | null) {
    if (!detail) return;
    const c = sc.command;
    if (groupId === null) {
      if (!sc.group_id) return;
      await mutate(
        () => api.removeCommandsFromGroup(sc.group_id as string, [c.id]),
        `“${c.command_text}” removed from its group.`,
      );
    } else {
      if (sc.group_id === groupId) return;
      await mutate(
        () => api.assignCommandsToGroup(groupId, [c.id]),
        `“${c.command_text}” moved to its group.`,
      );
    }
  }

  // A refresh that fails after the detail already loaded keeps the
  // detail (and any open panel) on screen with a recoverable inline
  // error (M9) — the full error screen is only for when nothing has
  // ever loaded, so a successful mutation followed by a failed
  // refetch does not look like a failed mutation.
  if (loading && !detail) return <p className="status-line">Loading session…</p>;
  if (!detail) {
    return (
      <div>
        <button type="button" className="back-link" onClick={onBack}>
          ← Back to Experiments
        </button>
        <div className="error-box">
          <p>{error ?? "Session not found."}</p>
          <button type="button" className="btn" onClick={load}>
            Retry
          </button>
        </div>
      </div>
    );
  }

  const { session, entries, entry_count } = detail;
  const closed = isSessionClosed(session.status);
  const device = session.device_id ? devicesById.get(session.device_id) : undefined;
  const candidates = allEntries.filter((e) => e.session_id !== session.id);
  // Captured here (not read off `detail` inside the row renderer):
  // `detail` is non-null past the early return above, but a nested
  // function cannot rely on that narrowing.
  const groups = detail.groups;

  // --- inline retrospective editing (Part 4) ---
  const draftsDirty =
    draftTitle !== session.title ||
    draftDescription !== (session.description ?? "") ||
    draftOutcome !== (session.outcome ?? "") ||
    draftDeviceId !== (session.device_id ?? "");

  function discardDrafts() {
    setDraftTitle(session.title);
    setDraftDescription(session.description ?? "");
    setDraftOutcome(session.outcome ?? "");
    setDraftDeviceId(session.device_id ?? "");
  }

  /** Save only the fields that changed, in a single patch. An
   * empty title is rejected (the backend requires one); empty
   * description/outcome clear the field; clearing the device uses
   * the explicit clear flag. */
  async function saveDrafts() {
    if (!detail) return;
    const title = draftTitle.trim();
    if (title === "") {
      setError("Title is required.");
      return;
    }
    const patch: UpdateExperimentSession = {};
    if (title !== session.title) patch.title = title;
    if (draftDescription !== (session.description ?? "")) {
      patch.description = draftDescription.trim();
    }
    if (draftOutcome !== (session.outcome ?? "")) {
      const trimmed = draftOutcome.trim();
      if (trimmed === "") patch.clear_outcome = true;
      else patch.outcome = trimmed;
    }
    if (draftDeviceId !== (session.device_id ?? "")) {
      if (draftDeviceId === "") patch.clear_device_id = true;
      else patch.device_id = draftDeviceId;
    }
    if (Object.keys(patch).length === 0) return;
    await mutate(() => api.updateSession(session.id, patch), "Session updated.");
  }

  /** One command row in the session's captured-commands list: the
   * shared compact row (command text, local time, exit status,
   * static star) plus a meta line with its sources, a group
   * picker, and the direct-unlink action for directly linked
   * commands. */
  function renderCommandRow(sc: SessionCommand) {
    const c = sc.command;
    return (
      <CommandRow
        key={c.id}
        command={c}
        star="static"
        meta={
          <>
            <span className="assoc-source">
              {sc.direct && <span className="chip chip-accent">Direct link</span>}
              {sc.via_entries.length > 0 && (
                <span>
                  Via {sc.via_entries.length === 1 ? "entry" : "entries"}:{" "}
                  {sc.via_entries.map((v, i) => {
                    const entry = entries.find((e) => e.id === v.entry_id);
                    return (
                      <span key={v.entry_id}>
                        {i > 0 && ", "}
                        {entry ? (
                          <button
                            type="button"
                            className="qe-add"
                            onClick={() => onOpenEntry(entry)}
                          >
                            {v.title}
                          </button>
                        ) : (
                          v.title
                        )}
                      </span>
                    );
                  })}
                </span>
              )}
            </span>
            <select
              className="group-select"
              value={sc.group_id ?? ""}
              onChange={(e) =>
                void moveCommand(sc, e.target.value === "" ? null : e.target.value)
              }
              disabled={busy}
              aria-label={`Group for command: ${c.command_text}`}
              title="Move this command to a group, or back to Ungrouped"
            >
              <option value="">Ungrouped</option>
              {groups.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.title}
                </option>
              ))}
            </select>
            {sc.direct && (
              <button
                type="button"
                className="btn btn-quiet btn-small"
                onClick={() => unlinkDirectCommand(sc)}
                disabled={busy}
                title="Remove the direct link to this session (an entry link, if any, is kept)"
              >
                Unlink direct link
              </button>
            )}
          </>
        }
      />
    );
  }

  return (
    <div className="detail">
      <button type="button" className="back-link" onClick={onBack}>
        ← Back to Experiments
      </button>
      {error && (
        <div className="error-box">
          <p>{error}</p>
          <div className="btn-row">
            <button type="button" className="btn" onClick={() => void load()}>
              Retry
            </button>
            <button type="button" className="btn btn-quiet" onClick={() => setError(null)}>
              Dismiss
            </button>
          </div>
        </div>
      )}
      <div className="page-header">
        <div>
          <input
            className="title-input"
            value={draftTitle}
            onChange={(e) => setDraftTitle(e.target.value)}
            aria-label="Session title"
            placeholder="Untitled session"
          />
          <div className="meta-row">
            <span className={`chip${closed ? "" : " chip-accent"}`}>
              {sessionStatusLabel(session.status)}
            </span>
            <span>{device ? device.nickname : "No primary device"}</span>
            {!closed && device && (
              <span className="dot-sep">
                Capturing commands on {device.nickname} — new commands on this device are
                linked automatically
              </span>
            )}
            {!closed && !device && (
              <span className="dot-sep">
                No primary device — automatic capture needs one
              </span>
            )}
            <span className="dot-sep">Started {formatDateTime(session.started_at)}</span>
            {session.completed_at && (
              <span className="dot-sep">Ended {formatDateTime(session.completed_at)}</span>
            )}
            <span className="dot-sep">
              {entry_count} {entry_count === 1 ? "entry" : "entries"}
            </span>
          </div>
        </div>
        <div className="btn-row">
          {closed ? (
            <button
              type="button"
              className="btn"
              onClick={() => setPanel(panel?.mode === "reopen" ? null : { mode: "reopen" })}
              disabled={busy}
            >
              Reopen
            </button>
          ) : (
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => setPanel(panel?.mode === "end" ? null : { mode: "end" })}
              disabled={busy}
            >
              End session
            </button>
          )}
          <button type="button" className="btn btn-danger" onClick={remove} disabled={busy}>
            Delete
          </button>
        </div>
      </div>

      {notice && <p className="status-line">{notice}</p>}

      <section>
        <h3>About this session</h3>
        <div className="qe-field">
          <label htmlFor="session-description">Description</label>
          <textarea
            id="session-description"
            value={draftDescription}
            onChange={(e) => setDraftDescription(e.target.value)}
            placeholder="What are you trying to accomplish?"
            rows={2}
          />
        </div>
        <div className="qe-field">
          <label htmlFor="session-device">Primary device</label>
          <select
            id="session-device"
            value={draftDeviceId}
            onChange={(e) => setDraftDeviceId(e.target.value)}
          >
            <option value="">No primary device</option>
            {[...devicesById.values()].map((d) => (
              <option key={d.id} value={d.id}>
                {d.nickname} ({d.platform})
              </option>
            ))}
          </select>
          <span className="field-hint">
            The primary device is the main machine for this work — entries in the session can
            still belong to other devices. Automatic command capture needs one.
          </span>
        </div>
        <div className="qe-field">
          <label htmlFor="session-outcome">Retrospective</label>
          <textarea
            id="session-outcome"
            value={draftOutcome}
            onChange={(e) => setDraftOutcome(e.target.value)}
            placeholder="What happened and what was accomplished? Fill this in whenever — ending or reopening the session never clears it."
            rows={3}
          />
          <span className="field-hint">
            Free-form notes about the work — not a verdict. There is no summary or label
            here; write what you want to remember.
          </span>
        </div>
        {draftsDirty && (
          <div className="btn-row">
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => void saveDrafts()}
              disabled={busy}
            >
              {busy ? "Saving…" : "Save changes"}
            </button>
            <button type="button" className="btn btn-quiet" onClick={discardDrafts} disabled={busy}>
              Discard
            </button>
          </div>
        )}
      </section>

      {session.objective && session.objective !== session.description && (
        <section>
          <h3>Objective</h3>
          <p>{session.objective}</p>
        </section>
      )}

      {panel?.mode === "end" && (
        <section className="lifecycle-panel">
          <h3>End session</h3>
          <p className="field-hint">
            Ending records the end time and closes the open active period. The retrospective
            above stays exactly as it is — add or edit it any time. Entries keep their own
            status — ending the session does not change them.
          </p>
          <div className="btn-row">
            <button type="button" className="btn btn-primary" onClick={confirmEnd} disabled={busy}>
              {busy ? "Ending…" : "End session"}
            </button>
            <button type="button" className="btn btn-quiet" onClick={() => setPanel(null)}>
              Cancel
            </button>
          </div>
        </section>
      )}

      {panel?.mode === "reopen" && (
        <section className="lifecycle-panel">
          <h3>Reopen session</h3>
          <p className="field-hint">
            Reopening clears the end time and opens a fresh active period, so new commands on
            the primary device are captured again. The retrospective is kept.
          </p>
          <div className="btn-row">
            <button type="button" className="btn btn-primary" onClick={confirmReopen} disabled={busy}>
              {busy ? "Reopening…" : "Reopen session"}
            </button>
            <button type="button" className="btn btn-quiet" onClick={() => setPanel(null)}>
              Cancel
            </button>
          </div>
        </section>
      )}

      <section>
        <div className="page-header">
          <h3>Timeline</h3>
          <div className="btn-row">
            <button type="button" className="btn" onClick={() => onNewEntry(session.id)}>
              New entry in this session
            </button>
          </div>
        </div>
        {entries.length === 0 ? (
          <EmptyState
            title="No entries in this session yet"
            body="Create an entry from here, or link an existing one below. Entries stay readable on their own — the session just groups them."
          />
        ) : (
          <div className="timeline">
            {entries.map((entry) => (
              <div key={entry.id} className="timeline-row">
                <span className="timeline-date">{formatDate(entry.occurred_at ?? entry.created_at)}</span>
                <div className="timeline-entry">
                  <EntryCard
                    entry={entry}
                    device={entry.device_id ? devicesById.get(entry.device_id) : undefined}
                    onOpen={onOpenEntry}
                  />
                </div>
                <button
                  type="button"
                  className="btn btn-quiet timeline-unlink"
                  onClick={() => unlink(entry)}
                  disabled={busy}
                  title="Remove this entry from the session (the entry itself is kept)"
                >
                  Remove
                </button>
              </div>
            ))}
          </div>
        )}
      </section>

      <section>
        <h3>Captured commands</h3>
        <p className="field-hint">
          Commands linked to this session — automatically while it was active on its primary
          device, or linked by hand from Activity. Organize them into groups to tell the story
          of the work afterwards; grouping never changes the commands themselves.
        </p>
        <div className="attach-row">
          <input
            type="text"
            value={newGroupTitle}
            onChange={(e) => setNewGroupTitle(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void createGroup();
              }
            }}
            placeholder="New group, e.g. Initial installation"
            aria-label="New group title"
          />
          <input
            type="text"
            value={newGroupDescription}
            onChange={(e) => setNewGroupDescription(e.target.value)}
            placeholder="Description (optional)"
            aria-label="New group description"
          />
          <button
            type="button"
            className="btn"
            onClick={() => void createGroup()}
            disabled={busy || newGroupTitle.trim() === ""}
          >
            Add group
          </button>
        </div>
        {detail.commands.length === 0 ? (
          <p className="field-hint">
            No captured commands linked yet — link commands to this session directly, or to one
            of its entries, from Activity.
          </p>
        ) : (
          <>
            {detail.groups.map((group) => {
              const members = detail.commands.filter((sc) => sc.group_id === group.id);
              return (
                <div key={group.id} className="command-group">
                  <div className="command-group-header">
                    {editingGroupId === group.id ? (
                      <>
                        <input
                          type="text"
                          value={editGroupTitle}
                          onChange={(e) => setEditGroupTitle(e.target.value)}
                          aria-label="Group title"
                        />
                        <input
                          type="text"
                          value={editGroupDescription}
                          onChange={(e) => setEditGroupDescription(e.target.value)}
                          placeholder="Description (optional)"
                          aria-label="Group description"
                        />
                        <button
                          type="button"
                          className="btn btn-small"
                          onClick={() => void saveGroupEdit(group.id)}
                          disabled={busy || editGroupTitle.trim() === ""}
                        >
                          Save
                        </button>
                        <button
                          type="button"
                          className="btn btn-quiet btn-small"
                          onClick={() => setEditingGroupId(null)}
                          disabled={busy}
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      <>
                        <h4>{group.title}</h4>
                        {group.description && (
                          <span className="field-hint">{group.description}</span>
                        )}
                        <span className="field-hint">
                          {members.length} {members.length === 1 ? "command" : "commands"}
                        </span>
                        <button
                          type="button"
                          className="btn btn-quiet btn-small"
                          onClick={() => {
                            setEditingGroupId(group.id);
                            setEditGroupTitle(group.title);
                            setEditGroupDescription(group.description ?? "");
                          }}
                          disabled={busy}
                        >
                          Rename
                        </button>
                        <button
                          type="button"
                          className="btn btn-quiet btn-small"
                          onClick={() => void deleteGroup(group)}
                          disabled={busy}
                        >
                          Delete group
                        </button>
                      </>
                    )}
                  </div>
                  {members.length === 0 ? (
                    <p className="field-hint">No commands in this group yet.</p>
                  ) : (
                    <ul className="assoc-list">
                      {members.map((sc) => renderCommandRow(sc))}
                    </ul>
                  )}
                </div>
              );
            })}
            {detail.commands.some((sc) => sc.group_id === null) && (
              <div className="command-group">
                <h4>Ungrouped</h4>
                <ul className="assoc-list">
                  {detail.commands
                    .filter((sc) => sc.group_id === null)
                    .map((sc) => renderCommandRow(sc))}
                </ul>
              </div>
            )}
          </>
        )}
      </section>

      <section>
        <h3>Add an existing entry</h3>
        {candidates.length === 0 ? (
          <p className="field-hint">
            Every journal entry already belongs to this session. Create a new one above to add
            more.
          </p>
        ) : (
          <div className="attach-row">
            <select
              value={associateId}
              onChange={(e) => setAssociateId(e.target.value)}
              aria-label="Entry to add to this session"
            >
              <option value="">Choose an entry…</option>
              {candidates.map((e) => (
                <option key={e.id} value={e.id}>
                  {e.title}
                  {e.session_id ? " (in another session)" : " (standalone)"}
                </option>
              ))}
            </select>
            <button type="button" className="btn" onClick={associate} disabled={busy || associateId === ""}>
              Add to session
            </button>
          </div>
        )}
        <span className="field-hint">
          Linking does not change the entry itself — its text, status, and device stay as they
          are. Moving an entry from another session asks first.
        </span>
      </section>

      <section>
        <h3>Metadata</h3>
        <dl className="meta-table">
          <dt>Created</dt>
          <dd>{formatDateTime(session.created_at)}</dd>
          <dt>Updated</dt>
          <dd>{formatDateTime(session.updated_at)}</dd>
          <dt>Started</dt>
          <dd>{formatDateTime(session.started_at)}</dd>
          <dt>Completed</dt>
          <dd>{formatDateTime(session.completed_at)}</dd>
        </dl>
      </section>
    </div>
  );
}
