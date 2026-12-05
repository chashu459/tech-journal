import type { Device, EntryFilters, Tag } from "../lib/types";
import { ENTRY_TYPES } from "../lib/types";

interface FilterBarProps {
  filters: EntryFilters;
  onChange: (filters: EntryFilters) => void;
  devices: Device[];
  allTags: Tag[];
}

const STATUSES = [
  { id: "draft", label: "Draft" },
  { id: "published", label: "Published" },
  { id: "archived", label: "Archived" },
];

export default function FilterBar({ filters, onChange, devices, allTags }: FilterBarProps) {
  const set = (patch: Partial<EntryFilters>) => onChange({ ...filters, ...patch });
  const hasActiveFilter =
    filters.device_id || filters.entry_type || filters.status || filters.tag ||
    filters.date_from || filters.date_to;

  return (
    <div className="filter-bar" role="search" aria-label="Filter journal entries">
      <div className="field">
        <label htmlFor="filter-device">Device</label>
        <select
          id="filter-device"
          value={filters.device_id ?? ""}
          onChange={(e) => set({ device_id: e.target.value || null })}
        >
          <option value="">All devices</option>
          {devices.map((d) => (
            <option key={d.id} value={d.id}>
              {d.nickname}
            </option>
          ))}
        </select>
      </div>
      <div className="field">
        <label htmlFor="filter-type">Type</label>
        <select
          id="filter-type"
          value={filters.entry_type ?? ""}
          onChange={(e) => set({ entry_type: e.target.value || null })}
        >
          <option value="">All types</option>
          {ENTRY_TYPES.map((t) => (
            <option key={t.id} value={t.id}>
              {t.label}
            </option>
          ))}
        </select>
      </div>
      <div className="field">
        <label htmlFor="filter-status">Status</label>
        <select
          id="filter-status"
          value={filters.status ?? ""}
          onChange={(e) => set({ status: e.target.value || null })}
        >
          <option value="">All statuses</option>
          {STATUSES.map((s) => (
            <option key={s.id} value={s.id}>
              {s.label}
            </option>
          ))}
        </select>
      </div>
      <div className="field">
        <label htmlFor="filter-tag">Tag</label>
        <select
          id="filter-tag"
          value={filters.tag ?? ""}
          onChange={(e) => set({ tag: e.target.value || null })}
        >
          <option value="">All tags</option>
          {allTags.map((t) => (
            <option key={t.id} value={t.name}>
              {t.name}
            </option>
          ))}
        </select>
      </div>
      <div className="field">
        <label htmlFor="filter-from">From</label>
        <input
          id="filter-from"
          type="date"
          value={filters.date_from ?? ""}
          onChange={(e) => set({ date_from: e.target.value || null })}
        />
      </div>
      <div className="field">
        <label htmlFor="filter-to">To</label>
        <input
          id="filter-to"
          type="date"
          value={filters.date_to ?? ""}
          onChange={(e) => set({ date_to: e.target.value || null })}
        />
      </div>
      {hasActiveFilter && (
        <button
          type="button"
          className="clear-btn"
          onClick={() =>
            onChange({
              ...filters,
              device_id: null,
              entry_type: null,
              status: null,
              tag: null,
              date_from: null,
              date_to: null,
            })
          }
        >
          Clear filters
        </button>
      )}
    </div>
  );
}
