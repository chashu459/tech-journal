import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { formatDate, formatDateTime } from "../lib/dates";
import {
  SESSION_TERMINAL_STATUSES,
  commandStatusLabel,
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
import EmptyState from "./EmptyState";
import EntryCard from "./EntryCard";

interface SessionDetailProps {
  sessionId: string;
  devicesById: Map<string, Device>;
  /** All sessions, so reassignment can name the entry's other session. */
  sessions: ExperimentSession[];
  onBack: () => void;
  onEdit: (session: ExperimentSession) => void;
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

type LifecyclePanel = { mode: "close" } | { mode: "reopen" } | { mode: "edit-outcome" } | null;

/**
 * Session detail: title/status, description, primary device, start
 * and completion times, the final outcome (visually distinct from
 * the entries), the chronological timeline, and the lifecycle
 * actions. Closing picks a terminal status and records the outcome;
 * reopening returns to in-progress and clears the outcome unless a
 * revised one is given. Associating an entry that already belongs
 * to another session asks first, naming that session.
 */
export default function SessionDetail({
  sessionId,
  devicesById,
  sessions,
  onBack,
  onEdit,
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
  const [closeStatus, setCloseStatus] = useState<string>("successful");
  const [closeOutcome, setCloseOutcome] = useState("");
  const [reopenOutcome, setReopenOutcome] = useState("");
  /** Edit-outcome panel: pre-filled from the session when opened. */
  const [editStatus, setEditStatus] = useState<string>("successful");
  const [editOutcome, setEditOutcome] = useState("");
  const [associateId, setAssociateId] = useState("");
  /** Command groups: the new-group form and the group being renamed. */
  const [newGroupTitle, setNewGroupTitle] = useState("");
  const [newGroupDescription, setNewGroupDescription] = useState("");
  const [editingGroupId, setEditingGroupId] = useState<string | null>(null);
  const [editGroupTitle, setEditGroupTitle] = useState("");
  const [editGroupDescription, setEditGroupDescription] = useState("");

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

  async function confirmClose() {
    if (!detail) return;
    const trimmed = closeOutcome.trim();
    // M1: closing an in-progress session with a blank outcome clears
    // any outcome carried over from a reopen, instead of silently
    // attaching the reopen rationale to the new verdict. The user
    // can still close with no outcome.
    const patch: UpdateExperimentSession = { status: closeStatus };
    if (trimmed !== "") {
      patch.outcome = trimmed;
    } else if (detail.session.outcome != null) {
      patch.clear_outcome = true;
    }
    const saved = await mutate(
      () => api.updateSession(detail.session.id, patch),
      `Session closed as ${sessionStatusLabel(closeStatus).toLowerCase()}.`,
    );
    if (saved) {
      setPanel(null);
      setCloseOutcome("");
    }
  }

  async function confirmReopen() {
    if (!detail) return;
    const saved = await mutate(
      () =>
        api.updateSession(detail.session.id, {
          status: "in_progress",
          outcome: reopenOutcome.trim() === "" ? undefined : reopenOutcome.trim(),
        }),
      "Session reopened.",
    );
    if (saved) {
      setPanel(null);
      setReopenOutcome("");
    }
  }

  /** In-place fix for a closed session: change its terminal status
   * and/or outcome WITHOUT reopening, so the backend's
   * terminal→terminal rule applies and completed_at is preserved.
   * Only fields that actually changed are sent; clearing the
   * outcome text uses the explicit clear flag. */
  function openEditOutcome() {
    if (!detail) return;
    if (panel?.mode === "edit-outcome") {
      setPanel(null);
      return;
    }
    setEditStatus(detail.session.status);
    setEditOutcome(detail.session.outcome ?? "");
    setPanel({ mode: "edit-outcome" });
  }

  async function confirmEditOutcome() {
    if (!detail) return;
    const trimmed = editOutcome.trim();
    const stored = detail.session.outcome ?? "";
    const statusChanged = editStatus !== detail.session.status;
    // Changing between terminal statuses requires a new outcome in the
    // same update (backend enforces this too): the old explanation
    // must not silently carry over to a different final verdict.
    // The outcome is sent explicitly in that case, even if the text
    // is unchanged, so the backend sees it as supplied.
    if (statusChanged && detail.session.status !== "in_progress") {
      if (trimmed === "") {
        setError(
          "Changing the final status requires a new retrospective — please explain the new result.",
        );
        return;
      }
    }
    const patch: UpdateExperimentSession = {};
    if (statusChanged) patch.status = editStatus;
    if (statusChanged && detail.session.status !== "in_progress") {
      patch.outcome = trimmed;
    } else if (trimmed !== stored) {
      if (trimmed === "") patch.clear_outcome = true;
      else patch.outcome = trimmed;
    }
    if (Object.keys(patch).length === 0) {
      setPanel(null);
      return;
    }
    const saved = await mutate(
      () => api.updateSession(detail.session.id, patch),
      statusChanged
        ? `Session status changed to ${sessionStatusLabel(editStatus).toLowerCase()}.`
        : "Retrospective updated.",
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

  /** One command row in the session's captured-commands list, with
   * its sources, a group picker (move between groups or back to
   * Ungrouped), and the direct-unlink action for directly linked
   * commands. */
  function renderCommandRow(sc: SessionCommand) {
    const c = sc.command;
    return (
      <li key={c.id} className="assoc-row">
        <code className="assoc-text">{c.command_text}</code>
        <span className="assoc-meta">
          {formatDateTime(c.occurred_at)} · {c.shell}
          {c.exit_code !== null ? ` · exit ${c.exit_code}` : ""} ·{" "}
          {commandStatusLabel(c.status)}
        </span>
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
      </li>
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
          <h2>{session.title}</h2>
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
              <span className="dot-sep">Completed {formatDateTime(session.completed_at)}</span>
            )}
            <span className="dot-sep">
              {entry_count} {entry_count === 1 ? "entry" : "entries"}
            </span>
          </div>
        </div>
        <div className="btn-row">
          <button type="button" className="btn" onClick={() => onEdit(session)} disabled={busy}>
            Edit
          </button>
          {closed ? (
            <>
              <button type="button" className="btn" onClick={openEditOutcome} disabled={busy}>
                Edit retrospective
              </button>
              <button
                type="button"
                className="btn"
                onClick={() => setPanel(panel?.mode === "reopen" ? null : { mode: "reopen" })}
                disabled={busy}
              >
                Reopen
              </button>
            </>
          ) : (
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => setPanel(panel?.mode === "close" ? null : { mode: "close" })}
              disabled={busy}
            >
              Close session
            </button>
          )}
          <button type="button" className="btn btn-danger" onClick={remove} disabled={busy}>
            Delete
          </button>
        </div>
      </div>

      {notice && <p className="status-line">{notice}</p>}
      {error && (
        <div className="error-box">
          <p>{error}</p>
          <button type="button" className="btn" onClick={() => setError(null)}>
            Dismiss
          </button>
        </div>
      )}

      {session.description && (
        <section>
          <h3>What this session is about</h3>
          <p>{session.description}</p>
        </section>
      )}
      {session.objective && session.objective !== session.description && (
        <section>
          <h3>Objective</h3>
          <p>{session.objective}</p>
        </section>
      )}

      {closed && session.outcome && (
        <section className="outcome-box">
          <h3>Retrospective — {sessionStatusLabel(session.status)}</h3>
          <p>{session.outcome}</p>
        </section>
      )}
      {closed && !session.outcome && (
        <section className="outcome-box">
          <h3>Retrospective — {sessionStatusLabel(session.status)}</h3>
          <p className="field-hint">No retrospective was recorded when this session was closed.</p>
        </section>
      )}
      {!closed && session.outcome && (
        <section className="outcome-box">
          <h3>Previous retrospective</h3>
          <p>{session.outcome}</p>
          <p className="field-hint">Recorded before this session was reopened.</p>
        </section>
      )}

      {panel?.mode === "close" && (
        <section className="lifecycle-panel">
          <h3>Close session</h3>
          <p className="field-hint">
            Closing records how the work ended — add a short retrospective blurb describing
            what happened and what was accomplished. Entries keep their own status — closing
            the session does not change them.
          </p>
          <div className="qe-field">
            <label htmlFor="close-status">Final status</label>
            <select
              id="close-status"
              value={closeStatus}
              onChange={(e) => setCloseStatus(e.target.value)}
            >
              {SESSION_TERMINAL_STATUSES.map((s) => (
                <option key={s} value={s}>
                  {sessionStatusLabel(s)}
                </option>
              ))}
            </select>
          </div>
          <div className="qe-field">
            <label htmlFor="close-outcome">Retrospective (optional)</label>
            <textarea
              id="close-outcome"
              value={closeOutcome}
              onChange={(e) => setCloseOutcome(e.target.value)}
              placeholder="What happened and what was accomplished?"
              rows={2}
            />
            <span className="field-hint">
              Leaving the retrospective blank closes the session with none —
              any outcome carried over from reopening is cleared.
            </span>
          </div>
          <div className="btn-row">
            <button type="button" className="btn btn-primary" onClick={confirmClose} disabled={busy}>
              {busy ? "Closing…" : "Close session"}
            </button>
            <button type="button" className="btn btn-quiet" onClick={() => setPanel(null)}>
              Cancel
            </button>
          </div>
        </section>
      )}

      {panel?.mode === "edit-outcome" && (
        <section className="lifecycle-panel">
          <h3>Edit retrospective</h3>
          <p className="field-hint">
            Fix the final status or the recorded retrospective without reopening the session — the
            completion date stays as it is.
          </p>
          <div className="qe-field">
            <label htmlFor="edit-status">Final status</label>
            <select
              id="edit-status"
              value={editStatus}
              onChange={(e) => setEditStatus(e.target.value)}
            >
              {SESSION_TERMINAL_STATUSES.map((s) => (
                <option key={s} value={s}>
                  {sessionStatusLabel(s)}
                </option>
              ))}
            </select>
          </div>
          <div className="qe-field">
            <label htmlFor="edit-outcome">Retrospective</label>
            <textarea
              id="edit-outcome"
              value={editOutcome}
              onChange={(e) => setEditOutcome(e.target.value)}
              placeholder="What happened and what was accomplished?"
              rows={2}
            />
            {editStatus !== session.status && (
              <span className="field-hint">
                Changing the final status requires an updated retrospective — edit the text to explain
                the new result.
              </span>
            )}
          </div>
          <div className="btn-row">
            <button
              type="button"
              className="btn btn-primary"
              onClick={confirmEditOutcome}
              disabled={busy}
            >
              {busy ? "Saving…" : "Save changes"}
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
            Reopening returns the session to in progress and clears the completion date and the
            recorded retrospective, unless you supply a revised one below.
          </p>
          <div className="qe-field">
            <label htmlFor="reopen-outcome">Revised retrospective (optional)</label>
            <textarea
              id="reopen-outcome"
              value={reopenOutcome}
              onChange={(e) => setReopenOutcome(e.target.value)}
              placeholder="Leave blank to clear the previous retrospective."
              rows={2}
            />
          </div>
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
