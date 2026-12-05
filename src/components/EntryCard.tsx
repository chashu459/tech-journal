import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { formatDateTime } from "../lib/dates";
import { entryTypeLabel, type Device, type JournalEntry, type Tag } from "../lib/types";

interface EntryCardProps {
  entry: JournalEntry;
  device: Device | undefined;
  onOpen: (entry: JournalEntry) => void;
}

export default function EntryCard({ entry, device, onOpen }: EntryCardProps) {
  const [tags, setTags] = useState<Tag[]>([]);

  useEffect(() => {
    let cancelled = false;
    api.tagsForEntry(entry.id).then((t) => {
      if (!cancelled) setTags(t);
    });
    return () => {
      cancelled = true;
    };
  }, [entry.id]);

  return (
    <button type="button" className="entry-card" onClick={() => onOpen(entry)}>
      <h4>{entry.title}</h4>
      {entry.description && <p className="preview">{entry.description}</p>}
      <div className="meta-row">
        <span className="chip chip-type">{entryTypeLabel(entry.entry_type)}</span>
        <span>{device ? device.nickname : "General knowledge"}</span>
        <span className="dot-sep">{formatDateTime(entry.occurred_at ?? entry.created_at)}</span>
        {entry.session_id && <span className="chip chip-accent dot-sep">Experiment</span>}
        {entry.status !== "published" && <span className="chip">{entry.status}</span>}
        {tags.map((t) => (
          <span key={t.id} className="chip">
            #{t.name}
          </span>
        ))}
      </div>
    </button>
  );
}
