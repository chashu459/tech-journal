import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { formatBytes, formatDateTime } from "../lib/dates";
import {
  commandStatusLabel,
  entryTypeLabel,
  type CommandActivity,
  type Device,
  type JournalEntryDetail,
} from "../lib/types";

interface EntryDetailProps {
  entryId: string;
  devicesById: Map<string, Device>;
  onBack: () => void;
  onEdit: (id: string) => void;
  onOpenEntry: (id: string) => void;
  /** Navigate back to the entry's session, when it has one. */
  onOpenSession: (sessionId: string) => void;
  /** Called after archive/delete so the parent can refresh + navigate. */
  onChanged: () => void;
  /** Bumped by the parent's refresh (e.g. after a restore) so an
   * open detail reloads instead of showing pre-restore records
   * with actions against the restored database (M11). */
  refreshToken?: number;
}

/**
 * Read-only detail view. A section is only rendered when it has content.
 * Description / procedure / outcome render as plain text with preserved
 * line breaks (white-space: pre-wrap) — there is no Markdown rendering
 * in Milestone 2, by design (see docs/DECISIONS.md).
 */
export default function EntryDetail({
  entryId,
  devicesById,
  onBack,
  onEdit,
  onOpenEntry,
  onOpenSession,
  onChanged,
  refreshToken,
}: EntryDetailProps) {
  const [detail, setDetail] = useState<JournalEntryDetail | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Monotonic id for the latest load() call. A related-entry hop
  // reuses this mounted instance with a new entryId, so two loads
  // can race — only the latest one's results may touch state, or a
  // slower response for the earlier entry would overwrite the
  // currently displayed one while actions target the new id (H1).
  const loadRequestRef = useRef(0);

  const load = useCallback(async () => {
    const requestId = ++loadRequestRef.current;
    setLoading(true);
    setError(null);
    try {
      const d = await api.getEntryDetail(entryId);
      if (loadRequestRef.current !== requestId) return;
      if (!d) {
        setError("This entry no longer exists.");
        setDetail(null);
      } else {
        setDetail(d);
      }
    } catch (e) {
      if (loadRequestRef.current !== requestId) return;
      setError(String(e));
    } finally {
      if (loadRequestRef.current === requestId) setLoading(false);
    }
  }, [entryId, refreshToken]);

  useEffect(() => {
    load();
  }, [load]);

  // Esc goes back to the journal list.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onBack();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onBack]);

  async function archive() {
    setBusy(true);
    try {
      await api.archiveEntry(entryId);
      onChanged();
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    // The one allowed confirmation dialog: deletion is deliberate.
    if (!window.confirm("Delete this entry permanently? This cannot be undone.")) return;
    setBusy(true);
    try {
      await api.deleteEntry(entryId);
      onChanged();
      onBack();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  /** Unlink one captured command from this entry. Only the link is
   * removed — the command itself is kept, and a direct session link
   * for the same command (if any) is unaffected. */
  async function unlinkCommand(c: CommandActivity) {
    if (
      !window.confirm(`Unlink “${c.command_text}” from this entry? The command itself is kept.`)
    ) {
      return;
    }
    setBusy(true);
    try {
      await api.unlinkCommandFromEntry(entryId, c.id);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  // A refresh that fails after the detail already loaded keeps the
  // detail on screen with an inline, recoverable error (M9) — the
  // full error screen is only for when nothing has ever loaded, so
  // a successful unlink followed by a failed refetch does not look
  // like a failed unlink.
  if (loading && !detail) return <p className="status-line">Loading entry…</p>;
  if (!detail) {
    return (
      <div>
        <button type="button" className="back-link" onClick={onBack}>
          ← Back to Journal
        </button>
        <div className="error-box">
          <p>{error ?? "Entry not found."}</p>
          <button type="button" className="btn" onClick={load}>
            Retry
          </button>
        </div>
      </div>
    );
  }

  const { entry, tags, session, attachments, related } = detail;
  const device = entry.device_id ? devicesById.get(entry.device_id) : undefined;
  const has = (v: string | null | undefined) => v != null && v.trim() !== "";

  return (
    <div className="detail">
      <button type="button" className="back-link" onClick={onBack}>
        ← Back to Journal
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
          <h2>{entry.title}</h2>
          <div className="meta-row">
            <span className="chip chip-type">{entryTypeLabel(entry.entry_type)}</span>
            <span>{device ? device.nickname : "General knowledge"}</span>
            <span className="dot-sep">{formatDateTime(entry.occurred_at ?? entry.created_at)}</span>
            <span className="chip dot-sep">{entry.status}</span>
            {tags.map((t) => (
              <span key={t.id} className="chip">
                #{t.name}
              </span>
            ))}
          </div>
        </div>
        <div className="btn-row">
          <button type="button" className="btn" onClick={() => onEdit(entry.id)} disabled={busy}>
            Edit
          </button>
          {entry.status !== "archived" && (
            <button type="button" className="btn" onClick={archive} disabled={busy}>
              Archive
            </button>
          )}
          <button type="button" className="btn btn-danger" onClick={remove} disabled={busy}>
            Delete
          </button>
        </div>
      </div>

      {has(entry.description) && (
        <section>
          <h3>Description</h3>
          <p>{entry.description}</p>
        </section>
      )}
      {has(entry.reason) && (
        <section>
          <h3>Why</h3>
          <p>{entry.reason}</p>
        </section>
      )}
      {has(entry.procedure) && (
        <section>
          <h3>Procedure</h3>
          <p>{entry.procedure}</p>
        </section>
      )}
      {has(entry.outcome) && (
        <section>
          <h3>Outcome</h3>
          <p>{entry.outcome}</p>
        </section>
      )}
      {has(entry.recovery_instructions) && (
        <section>
          <h3>Recovery instructions</h3>
          <p>{entry.recovery_instructions}</p>
        </section>
      )}
      {has(entry.commands) && (
        <section>
          <h3>Commands</h3>
          <p className="field-hint">Stored as text only — never executed by the app.</p>
          <pre>
            <code>{entry.commands}</code>
          </pre>
        </section>
      )}
      <section>
        <h3>Captured commands</h3>
        {detail.commands.length === 0 ? (
          <p className="field-hint">
            No captured commands linked yet — select commands in Activity to link them here.
            This is separate from the Commands text above: unlinking removes only the link,
            never the command.
          </p>
        ) : (
          <ul className="assoc-list">
            {detail.commands.map((c) => (
              <li key={c.id} className="assoc-row">
                <code className="assoc-text">{c.command_text}</code>
                <span className="assoc-meta">
                  {formatDateTime(c.occurred_at)} · {c.shell}
                  {c.exit_code !== null ? ` · exit ${c.exit_code}` : ""} ·{" "}
                  {commandStatusLabel(c.status)}
                </span>
                <button
                  type="button"
                  className="btn btn-quiet btn-small"
                  onClick={() => unlinkCommand(c)}
                  disabled={busy}
                  title="Remove the link to this entry (the command itself is kept)"
                >
                  Unlink
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
      {entry.file_paths && entry.file_paths.length > 0 && (
        <section>
          <h3>File paths</h3>
          <ul className="file-list">
            {entry.file_paths.map((p) => (
              <li key={p}>
                <code>{p}</code>
              </li>
            ))}
          </ul>
        </section>
      )}
      {attachments.length > 0 && (
        <section>
          <h3>Attachments</h3>
          <ul className="file-list">
            {attachments.map((a) => (
              <li key={a.id}>
                {a.original_filename} · {formatBytes(a.size_bytes)}
                <span className="path">{a.relative_path}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {session && (
        <section>
          <h3>Related experiment</h3>
          <p>
            <button
              type="button"
              className="qe-add"
              onClick={() => onOpenSession(session.id)}
            >
              {session.title}
            </button>
            {" · "}
            {session.status}
            {session.objective ? ` — ${session.objective}` : ""}
          </p>
        </section>
      )}
      {related.length > 0 && (
        <section>
          <h3>Related entries</h3>
          <ul className="related-list">
            {related.map((r) => (
              <li key={r.entry_id + r.relationship_type + r.direction}>
                <button type="button" onClick={() => onOpenEntry(r.entry_id)}>
                  {r.title} ({r.relationship_type}
                  {r.direction === "to" ? ", links here" : ""})
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <section>
        <h3>Metadata</h3>
        <dl className="meta-table">
          <dt>Created</dt>
          <dd>{formatDateTime(entry.created_at)}</dd>
          <dt>Updated</dt>
          <dd>{formatDateTime(entry.updated_at)}</dd>
          <dt>Occurred</dt>
          <dd>{formatDateTime(entry.occurred_at)}</dd>
          <dt>Source</dt>
          <dd>{entry.source}</dd>
          <dt>Status</dt>
          <dd>{entry.status}</dd>
        </dl>
      </section>
    </div>
  );
}
