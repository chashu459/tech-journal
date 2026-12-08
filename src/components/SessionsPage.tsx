import { useState } from "react";
import { api } from "../lib/api";
import { formatDate } from "../lib/dates";
import {
  isSessionClosed,
  sessionStatusLabel,
  type Device,
  type ExperimentSession,
} from "../lib/types";
import EmptyState from "./EmptyState";

interface SessionsPageProps {
  sessions: ExperimentSession[];
  devicesById: Map<string, Device>;
  counts: Map<string, number>;
  onOpen: (id: string) => void;
  /** Immediate start (migration 0011): no creation form — the
   * session starts now, on the current device, with a generated
   * title the user can change later. */
  onNew: () => void;
  onChanged: () => void;
}

/**
 * Experiments list: in-progress sessions first (backend order),
 * ended sessions visually distinct. No search/filter in this
 * milestone, by design. Delete confirms first and never touches
 * the session's entries — the backend unlinks them via
 * `ON DELETE SET NULL`.
 */
export default function SessionsPage({
  sessions,
  devicesById,
  counts,
  onOpen,
  onNew,
  onChanged,
}: SessionsPageProps) {
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  async function remove(session: ExperimentSession) {
    const count = counts.get(session.id) ?? 0;
    if (
      !window.confirm(
        `Delete session “${session.title}”? Its ${count} ${count === 1 ? "entry" : "entries"} will be kept, just unlinked from the session.`,
      )
    ) {
      return;
    }
    setBusyId(session.id);
    setError(null);
    try {
      await api.deleteSession(session.id);
      onChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyId(null);
    }
  }

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>Experiments</h2>
          <p>
            Group related work into sessions — start one when the work starts, write up what
            happened afterwards.
          </p>
        </div>
        <div className="btn-row">
          <button type="button" className="btn btn-primary" onClick={onNew}>
            Start session
          </button>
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

      {sessions.length === 0 ? (
        <EmptyState
          title="No sessions yet — create your first"
          body="A session groups the journal entries for one piece of work — troubleshooting, a migration, setting up a new machine. Starting one takes a single click; the title and retrospective can wait until the work is done."
        >
          <div className="btn-row" style={{ justifyContent: "center" }}>
            <button type="button" className="btn btn-primary" onClick={onNew}>
              Start session
            </button>
          </div>
        </EmptyState>
      ) : (
        <ul className="session-list">
          {sessions.map((s) => {
            const closed = isSessionClosed(s.status);
            const device = s.device_id ? devicesById.get(s.device_id) : undefined;
            const count = counts.get(s.id) ?? 0;
            return (
              <li key={s.id} className={`session-row${closed ? " session-closed" : ""}`}>
                <button type="button" className="session-main" onClick={() => onOpen(s.id)}>
                  <span className="session-title">{s.title}</span>
                  <span className="meta-row">
                    <span className={`chip${closed ? "" : " chip-accent"}`}>
                      {sessionStatusLabel(s.status)}
                    </span>
                    <span>{device ? device.nickname : "No primary device"}</span>
                    {!closed && device && (
                      <span className="dot-sep">
                        Capturing commands on {device.nickname}
                      </span>
                    )}
                    <span className="dot-sep">Started {formatDate(s.started_at)}</span>
                    {s.completed_at && (
                      <span className="dot-sep">Ended {formatDate(s.completed_at)}</span>
                    )}
                    <span className="dot-sep">
                      {count} {count === 1 ? "entry" : "entries"}
                    </span>
                  </span>
                  {s.description && <span className="preview">{s.description}</span>}
                </button>
                <span className="btn-row session-actions">
                  <button
                    type="button"
                    className="btn btn-quiet btn-danger"
                    onClick={() => remove(s)}
                    disabled={busyId === s.id}
                  >
                    Delete
                  </button>
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
