import { useCallback, useEffect, useState } from "react";
import { api } from "../lib/api";
import { formatDateTime } from "../lib/dates";
import {
  commandStatusLabel,
  type CommandActivity,
  type CommandFilters,
  type Device,
  type QueueDrainReport,
} from "../lib/types";
import CommandDetail from "./CommandDetail";
import EmptyState from "./EmptyState";

const PAGE_SIZE = 100;

interface ActivityPageProps {
  devices: Device[];
  devicesById: Map<string, Device>;
  /** Bumped by App when a refresh happens elsewhere. */
  refreshToken: number;
  /** Called after a drain or a delete so App refreshes its counts. */
  onChanged: () => void;
}

function deviceLabel(c: CommandActivity, devicesById: Map<string, Device>): string {
  if (c.device_id) {
    const d = devicesById.get(c.device_id);
    if (d) return d.nickname;
  }
  return c.device_identifier ?? "Unknown device";
}

function statusChip(status: string): string {
  if (status === "success") return "chip chip-accent";
  if (status === "failed") return "chip chip-failed";
  return "chip";
}

/**
 * Chronological list of captured terminal commands, newest first.
 * Filters are device / shell / status / substring search. Rows open
 * the detail view; delete is per-command, and Clear all removes
 * every captured command (the queue file is untouched — lines still
 * queued are ingested by the next drain).
 */
export default function ActivityPage({
  devices,
  devicesById,
  refreshToken,
  onChanged,
}: ActivityPageProps) {
  const [filters, setFilters] = useState<CommandFilters>({});
  const [rows, setRows] = useState<CommandActivity[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [queued, setQueued] = useState(0);
  const [drainInfo, setDrainInfo] = useState<QueueDrainReport | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(
    async (offset: number, append: boolean) => {
      setError(null);
      try {
        const [list, pending] = await Promise.all([
          api.listCommandActivity({ ...filters, limit: PAGE_SIZE, offset }),
          api.queuedCommandCount(),
        ]);
        setRows((prev) => (append ? [...prev, ...list] : list));
        setHasMore(list.length === PAGE_SIZE);
        setQueued(pending);
      } catch (e) {
        setError(String(e));
      } finally {
        setLoading(false);
      }
    },
    [filters],
  );

  useEffect(() => {
    setLoading(true);
    setRows([]);
    load(0, false);
  }, [load, refreshToken]);

  async function refresh() {
    setBusy(true);
    setDrainInfo(null);
    try {
      const report = await api.drainCommandQueue();
      setDrainInfo(report);
      await load(0, false);
      onChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function clearAll() {
    if (
      !window.confirm(
        "Delete all captured commands? This cannot be undone. Commands still waiting in the queue file will be ingested by the next drain.",
      )
    ) {
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.clearCommandActivity();
      await load(0, false);
      onChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  if (selectedId) {
    return (
      <CommandDetail
        commandId={selectedId}
        devicesById={devicesById}
        onBack={() => setSelectedId(null)}
        onDeleted={() => {
          setSelectedId(null);
          load(0, false);
          onChanged();
        }}
      />
    );
  }

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>Activity</h2>
          <p>Commands captured from your interactive terminal sessions.</p>
        </div>
        <div className="btn-row">
          <button type="button" className="btn" onClick={refresh} disabled={busy}>
            Refresh
          </button>
          <button
            type="button"
            className="btn btn-danger"
            onClick={clearAll}
            disabled={busy || rows.length === 0}
          >
            Clear all
          </button>
        </div>
      </div>

      {queued > 0 && (
        <p className="status-line">
          {queued} {queued === 1 ? "command" : "commands"} waiting in the queue — Refresh
          drains them into the list.
        </p>
      )}
      {drainInfo && (
        <p className="status-line">
          Drained: {drainInfo.ingested} new
          {drainInfo.duplicates > 0 && `, ${drainInfo.duplicates} duplicates skipped`}
          {drainInfo.invalid > 0 && `, ${drainInfo.invalid} invalid lines skipped`}
          {drainInfo.dropped_overflow > 0 &&
            `, ${drainInfo.dropped_overflow} dropped (queue was over its cap)`}
          {drainInfo.remaining > 0 && `, ${drainInfo.remaining} still queued`}.
        </p>
      )}

      <div className="filter-bar">
        <input
          type="search"
          className="search-input"
          placeholder="Search commands or directories…"
          value={filters.query ?? ""}
          onChange={(e) =>
            setFilters((f) => ({ ...f, query: e.target.value || null }))
          }
          aria-label="Search commands"
        />
        <select
          value={filters.device_id ?? ""}
          onChange={(e) =>
            setFilters((f) => ({ ...f, device_id: e.target.value || null }))
          }
          aria-label="Filter by device"
        >
          <option value="">All devices</option>
          {devices.map((d) => (
            <option key={d.id} value={d.id}>
              {d.nickname}
            </option>
          ))}
        </select>
        <select
          value={filters.shell ?? ""}
          onChange={(e) => setFilters((f) => ({ ...f, shell: e.target.value || null }))}
          aria-label="Filter by shell"
        >
          <option value="">All shells</option>
          <option value="zsh">Zsh</option>
          <option value="bash">Bash</option>
          <option value="powershell">PowerShell</option>
        </select>
        <select
          value={filters.status ?? ""}
          onChange={(e) => setFilters((f) => ({ ...f, status: e.target.value || null }))}
          aria-label="Filter by outcome"
        >
          <option value="">Any outcome</option>
          <option value="success">Success</option>
          <option value="failed">Failed</option>
          <option value="unknown">Unknown</option>
        </select>
      </div>

      {error && (
        <div className="error-box">
          <p>{error}</p>
          <button type="button" className="btn" onClick={() => setError(null)}>
            Dismiss
          </button>
        </div>
      )}

      {loading ? (
        <p className="status-line">Loading commands…</p>
      ) : rows.length === 0 ? (
        <EmptyState
          title="No commands captured yet"
          body="Enable collection in Settings, install a shell integration, and run a command in your terminal. Captured commands appear here — nothing is turned into a journal entry automatically."
        />
      ) : (
        <>
          <ul className="command-list">
            {rows.map((c) => (
              <li key={c.id} className="command-row">
                <button type="button" className="command-main" onClick={() => setSelectedId(c.id)}>
                  <span className="command-text">{c.command_text}</span>
                  <span className="meta-row">
                    <span className={statusChip(c.status)}>{commandStatusLabel(c.status)}</span>
                    <span>{formatDateTime(c.occurred_at)}</span>
                    <span className="dot-sep">{deviceLabel(c, devicesById)}</span>
                    <span className="dot-sep">{c.shell}</span>
                    {c.working_directory && (
                      <span className="dot-sep command-cwd">{c.working_directory}</span>
                    )}
                    {c.exit_code !== null && (
                      <span className="dot-sep">exit {c.exit_code}</span>
                    )}
                  </span>
                </button>
              </li>
            ))}
          </ul>
          {hasMore && (
            <div className="page-footer">
              <button
                type="button"
                className="btn"
                onClick={() => load(rows.length, true)}
                disabled={busy}
              >
                Show more
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
}
