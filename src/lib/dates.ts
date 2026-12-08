// ONE formatting strategy for dates (see docs/DECISIONS.md):
// timestamps are stored in SQLite as UTC ISO-8601 strings
// (e.g. "2026-12-04T20:00:00Z") and always DISPLAYED in the user's local
// time zone. All helpers in this file take the stored string and return
// a display string; nothing here ever re-serialises to UTC except the
// datetime-local converters used by the editor.

/**
 * Parse a stored UTC ISO string into a Date (local-time rendering).
 *
 * The backend always writes a trailing `Z`, but a legacy or
 * hand-built row may lack any timezone designator — and `new
 * Date("2026-12-04T20:00:00")` parses that as LOCAL time, which
 * would display the instant shifted by the timezone offset (and
 * could move it to the wrong calendar day). So a string with no
 * `Z` or numeric offset is treated as UTC: a space separator is
 * normalised to `T` and `Z` is appended. Strings that already
 * carry a designator pass through untouched.
 */
export function parseStored(iso: string | null | undefined): Date | null {
  if (!iso) return null;
  const trimmed = iso.trim();
  const noDesignator =
    /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?$/.test(trimmed);
  const normalized = noDesignator
    ? `${trimmed.replace(" ", "T")}Z`
    : trimmed;
  const d = new Date(normalized);
  return Number.isNaN(d.getTime()) ? null : d;
}

/** Short date + time in local time, e.g. "Dec 4, 2026, 12:00 PM". */
export function formatDateTime(iso: string | null | undefined): string {
  const d = parseStored(iso);
  if (!d) return "—";
  return d.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}

/** Time only in local time, e.g. "2:34 PM". */
export function formatTime(iso: string | null | undefined): string {
  const d = parseStored(iso);
  if (!d) return "—";
  return d.toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });
}

/** Date only in local time, e.g. "Dec 4, 2026". */
export function formatDate(iso: string | null | undefined): string {
  const d = parseStored(iso);
  if (!d) return "—";
  return d.toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  });
}

/** The date an entry is sorted/grouped by: occurred_at, else created_at. */
export function entrySortDate(entry: {
  occurred_at: string | null;
  created_at: string;
}): Date | null {
  return parseStored(entry.occurred_at ?? entry.created_at);
}

/**
 * Group label for a date relative to today (local calendar days):
 * Today / Yesterday / Earlier This Week (2–6 days ago) / Earlier (7+).
 */
export function dateGroupLabel(d: Date | null): string {
  if (!d) return "Earlier";
  const startOfToday = new Date();
  startOfToday.setHours(0, 0, 0, 0);
  const startOfDay = new Date(d);
  startOfDay.setHours(0, 0, 0, 0);
  const daysAgo = Math.round(
    (startOfToday.getTime() - startOfDay.getTime()) / 86_400_000,
  );
  if (daysAgo <= 0) return "Today";
  if (daysAgo === 1) return "Yesterday";
  if (daysAgo <= 6) return "Earlier This Week";
  return "Earlier";
}

/** Local "YYYY-MM-DD" key for grouping, from a stored timestamp. */
export function localDayKey(iso: string | null | undefined): string {
  const d = parseStored(iso);
  if (!d) return "unknown";
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

/** Stored UTC ISO string -> value for <input type="datetime-local">. */
export function toDatetimeLocalValue(iso: string | null | undefined): string {
  const d = parseStored(iso);
  if (!d) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return (
    `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}` +
    `T${pad(d.getHours())}:${pad(d.getMinutes())}`
  );
}

/**
 * <input type="datetime-local"> value (local wall time) -> stored UTC
 * ISO string. Empty input returns null.
 */
export function fromDatetimeLocalValue(value: string): string | null {
  if (!value.trim()) return null;
  const d = new Date(value);
  if (Number.isNaN(d.getTime())) return null;
  return d.toISOString().replace(/\.\d{3}Z$/, "Z");
}

/** Human file size, e.g. 1.9 MB / 512 B. */
export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null) return "—";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let v = bytes / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v < 10 ? 1 : 0)} ${units[i]}`;
}
