import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { formatDate, formatDateTime } from "../lib/dates";
import {
  SESSION_TERMINAL_STATUSES,
  commandStatusLabel,
  isSessionClosed,
  sessionStatusLabel,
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
  }, [sessionId]);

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
          "Changing the final status requires a new outcome — please explain the new result.",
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
        : "Outcome updated.",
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
                Edit outcome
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
          <h3>Outcome — {sessionStatusLabel(session.status)}</h3>
          <p>{session.outcome}</p>
        </section>
      )}
      {closed && !session.outcome && (
        <section className="outcome-box">
          <h3>Outcome — {sessionStatusLabel(session.status)}</h3>
          <p className="field-hint">No outcome was recorded when this session was closed.</p>
        </section>
      )}
      {!closed && session.outcome && (
        <section className="outcome-box">
          <h3>Previous outcome</h3>
          <p>{session.outcome}</p>
          <p className="field-hint">Recorded before this session was reopened.</p>
        </section>
      )}

      {panel?.mode === "close" && (
        <section className="lifecycle-panel">
          <h3>Close session</h3>
          <p className="field-hint">
            Closing records how the work ended. Entries keep their own status — closing the
            session does not change them.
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
            <label htmlFor="close-outcome">Outcome (optional)</label>
            <textarea
              id="close-outcome"
              value={closeOutcome}
              onChange={(e) => setCloseOutcome(e.target.value)}
              placeholder="What was the final result?"
              rows={2}
            />
            <span className="field-hint">
              Leaving the outcome blank closes the session with no outcome —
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
          <h3>Edit outcome</h3>
          <p className="field-hint">
            Fix the final status or the recorded outcome without reopening the session — the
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
            <label htmlFor="edit-outcome">Outcome</label>
            <textarea
              id="edit-outcome"
              value={editOutcome}
              onChange={(e) => setEditOutcome(e.target.value)}
              placeholder="What was the final result?"
              rows={2}
            />
            {editStatus !== session.status && (
              <span className="field-hint">
                Changing the final status requires an updated outcome — edit the text to explain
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
            recorded outcome, unless you supply a revised one below.
          </p>
          <div className="qe-field">
            <label htmlFor="reopen-outcome">Revised outcome (optional)</label>
            <textarea
              id="reopen-outcome"
              value={reopenOutcome}
              onChange={(e) => setReopenOutcome(e.target.value)}
              placeholder="Leave blank to clear the previous outcome."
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
        {detail.commands.length === 0 ? (
          <p className="field-hint">
            No captured commands linked yet — link commands to this session directly, or to one
            of its entries, from Activity.
          </p>
        ) : (
          <ul className="assoc-list">
            {detail.commands.map((sc) => {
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
            })}
          </ul>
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
