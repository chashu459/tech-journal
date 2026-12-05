import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import type { Device, EntryFilters, JournalEntry, Tag } from "../lib/types";
import EmptyState from "./EmptyState";
import EntryList from "./EntryList";
import FilterBar from "./FilterBar";

interface JournalPageProps {
  devices: Device[];
  devicesById: Map<string, Device>;
  allTags: Tag[];
  filters: EntryFilters;
  onFiltersChange: (filters: EntryFilters) => void;
  onOpenEntry: (entry: JournalEntry) => void;
  onNewEntry: () => void;
  onSeeded: () => void;
  refreshToken: number;
}

export default function JournalPage({
  devices,
  devicesById,
  allTags,
  filters,
  onFiltersChange,
  onOpenEntry,
  onNewEntry,
  onSeeded,
  refreshToken,
}: JournalPageProps) {
  const [entries, setEntries] = useState<JournalEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState(filters.query ?? "");
  const [seeding, setSeeding] = useState(false);
  const firstRender = useRef(true);

  // Debounce the search box into filters.query (250 ms).
  useEffect(() => {
    if (firstRender.current) {
      firstRender.current = false;
      return;
    }
    const t = window.setTimeout(() => {
      onFiltersChange({ ...filters, query: query.trim() === "" ? null : query });
    }, 250);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query]);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    api
      .listEntriesFiltered(filters)
      .then((rows) => {
        if (!cancelled) setEntries(rows);
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [JSON.stringify(filters), refreshToken]);

  const searching = (filters.query ?? "").trim() !== "";
  const filtering =
    searching ||
    filters.device_id ||
    filters.entry_type ||
    filters.status ||
    filters.tag ||
    filters.date_from ||
    filters.date_to;

  async function seed() {
    setSeeding(true);
    setError(null);
    try {
      await api.seedIcloud();
      onSeeded();
    } catch (e) {
      setError(String(e));
    } finally {
      setSeeding(false);
    }
  }

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>Journal</h2>
          <p>A chronological record of what you changed, tried, and learned.</p>
        </div>
        <div className="btn-row">
          <input
            className="search-input"
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search entries…"
            aria-label="Search journal entries"
          />
          <button type="button" className="btn btn-primary" onClick={onNewEntry}>
            New Entry
          </button>
        </div>
      </div>

      <FilterBar filters={filters} onChange={onFiltersChange} devices={devices} allTags={allTags} />

      {error && (
        <div className="error-box">
          <p>{error}</p>
          <button type="button" className="btn" onClick={() => onFiltersChange({ ...filters })}>
            Retry
          </button>
        </div>
      )}

      {loading ? (
        <p className="status-line">Loading entries…</p>
      ) : entries.length === 0 ? (
        filtering ? (
          <EmptyState title="No entries match" body="Try a different search or clear the filters." />
        ) : (
          <EmptyState
            title="No entries yet — create your first"
            body={
              import.meta.env.DEV
                ? "Or seed the example iCloud Photos scenario to see what a filled-in journal looks like."
                : "Document your first change, fix, or discovery."
            }
          >
            <div className="btn-row" style={{ justifyContent: "center" }}>
              <button type="button" className="btn btn-primary" onClick={onNewEntry}>
                New Entry
              </button>
              {import.meta.env.DEV && (
                <button type="button" className="btn" onClick={seed} disabled={seeding}>
                  {seeding ? "Seeding…" : "Seed example data (dev)"}
                </button>
              )}
            </div>
          </EmptyState>
        )
      ) : (
        <>
          <p className="status-line">
            {entries.length} {entries.length === 1 ? "entry" : "entries"}
            {searching ? ` matching “${filters.query}”` : ""}
          </p>
          <EntryList entries={entries} devicesById={devicesById} onOpen={onOpenEntry} />
        </>
      )}
    </div>
  );
}
