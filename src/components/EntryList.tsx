import { dateGroupLabel, entrySortDate, localDayKey } from "../lib/dates";
import type { Device, JournalEntry } from "../lib/types";
import EntryCard from "./EntryCard";

interface EntryListProps {
  entries: JournalEntry[];
  devicesById: Map<string, Device>;
  onOpen: (entry: JournalEntry) => void;
}

/**
 * Chronological list, newest first, grouped by local calendar day:
 * Today / Yesterday / Earlier This Week / Earlier.
 */
export default function EntryList({ entries, devicesById, onOpen }: EntryListProps) {
  const groups = new Map<string, { label: string; entries: JournalEntry[] }>();
  for (const entry of entries) {
    const key = localDayKey(entry.occurred_at ?? entry.created_at);
    const label = dateGroupLabel(entrySortDate(entry));
    const group = groups.get(key) ?? { label, entries: [] };
    group.entries.push(entry);
    groups.set(key, group);
  }

  return (
    <div>
      {[...groups.values()].map((group) => (
        <div key={group.label + group.entries[0].id} className="date-group">
          <h3>{group.label}</h3>
          {group.entries.map((entry) => (
            <EntryCard
              key={entry.id}
              entry={entry}
              device={entry.device_id ? devicesById.get(entry.device_id) : undefined}
              onOpen={onOpen}
            />
          ))}
        </div>
      ))}
    </div>
  );
}
