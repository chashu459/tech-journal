import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { formatDateTime } from "../lib/dates";
import {
  commandStatusLabel,
  type CommandActivity,
  type Device,
} from "../lib/types";

interface CommandDetailProps {
  commandId: string;
  devicesById: Map<string, Device>;
  onBack: () => void;
  onDeleted: () => void;
}

/** One captured command, with all its metadata. Read-only, except
 * Delete. Star / block / ignore actions live on the Activity list
 * (row star toggle, toolbar for selected commands) — the detail
 * view keeps only the full command text, a copy button, and its
 * metadata. */
export default function CommandDetail({
  commandId,
  devicesById,
  onBack,
  onDeleted,
}: CommandDetailProps) {
  const [command, setCommand] = useState<CommandActivity | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    let cancelled = false;
    api
      .getCommandActivity(commandId)
      .then((c) => {
        if (!cancelled) setCommand(c);
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      });
    return () => {
      cancelled = true;
    };
  }, [commandId]);

  /** Copy the COMPLETE command text — never the displayed text.
   * The detail <pre> shows the full text, and the Activity row
   * scrolls horizontally, but a copy must not depend on what fits
   * on screen: it copies `command_text` straight from the record. */
  async function copyCommand() {
    if (!command) return;
    try {
      await navigator.clipboard.writeText(command.command_text);
    } catch {
      // Clipboard API unavailable (permissions or non-secure
      // context): fall back to the legacy execCommand path.
      const ta = document.createElement("textarea");
      ta.value = command.command_text;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
    }
    setCopied(true);
    window.setTimeout(() => setCopied(false), 2000);
  }

  async function remove() {
    if (!command) return;
    if (!window.confirm("Delete this captured command? This cannot be undone.")) {
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.deleteCommandActivity(command.id);
      onDeleted();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  if (error) {
    return (
      <div className="error-box">
        <p>{error}</p>
        <button type="button" className="btn" onClick={onBack}>
          Back to Activity
        </button>
      </div>
    );
  }
  if (!command) return <p className="status-line">Loading command…</p>;

  const device = command.device_id ? devicesById.get(command.device_id) : undefined;

  return (
    <div className="detail">
      <button type="button" className="back-link" onClick={onBack}>
        ← Back to Activity
      </button>
      <h2>Captured command</h2>
      <pre className="command-text command-text-block">{command.command_text}</pre>
      <div className="btn-row">
        <button type="button" className="btn" onClick={copyCommand}>
          {copied ? "Copied ✓" : "Copy full command"}
        </button>
      </div>
      {copied && (
        <p className="status-line">The complete command is on the clipboard.</p>
      )}

      <section>
        <h3>Details</h3>
        <dl className="meta-table">
          <dt>Finished</dt>
          <dd>{formatDateTime(command.occurred_at)}</dd>
          <dt>Outcome</dt>
          <dd>
            {commandStatusLabel(command.status)}
            {command.exit_code !== null && ` (exit code ${command.exit_code})`}
            {command.status === "unknown" &&
              " — the shell could not report an outcome for this command"}
          </dd>
          <dt>Duration</dt>
          <dd>
            {command.duration_ms !== null
              ? `${command.duration_ms} ms`
              : "Not measured by this shell"}
          </dd>
          <dt>Working directory</dt>
          <dd>{command.working_directory ?? "—"}</dd>
          <dt>Shell</dt>
          <dd>
            {command.shell}
            {command.shell_version ? ` ${command.shell_version}` : ""}
          </dd>
          <dt>Device</dt>
          <dd>
            {device ? device.nickname : "Not registered"}
            {command.device_identifier ? ` (${command.device_identifier})` : ""}
          </dd>
          <dt>Terminal session</dt>
          <dd>{command.terminal_session_id ?? "—"}</dd>
          <dt>Collected by</dt>
          <dd>{command.source}</dd>
          <dt>Record id</dt>
          <dd>{command.id}</dd>
        </dl>
      </section>

      <section>
        <div className="btn-row">
          <button
            type="button"
            className="btn btn-danger"
            onClick={remove}
            disabled={busy}
          >
            Delete this command
          </button>
        </div>
        <p className="field-hint">
          A captured command is an observation, not a journal entry — deleting it removes
          only this record.
        </p>
      </section>
    </div>
  );
}
