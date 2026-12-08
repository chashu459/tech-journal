import type { ReactNode } from "react";
import { formatTime } from "../lib/dates";
import type { CommandActivity } from "../lib/types";

interface CommandRowProps {
  command: CommandActivity;
  /** Selected (checkbox ticked) — only meaningful with onToggleSelect. */
  selected?: boolean;
  /** When set, a checkbox is rendered and calls this on click
   * (Activity). Absent in the session view, which has no selection. */
  onToggleSelect?: (e: React.MouseEvent) => void;
  /** "toggle": a ★/☆ button calling onToggleStar (Activity).
   * "static": a ★ shown only when the command is starred, no
   * button (session view — starring stays an Activity action).
   * "none": no star at all. */
  star?: "toggle" | "static" | "none";
  onToggleStar?: () => void;
  starDisabled?: boolean;
  /** When set, the main area is a button that opens the detail
   * (Activity). Absent in the session view, where the main area is
   * a plain div — there is no per-command detail navigation from a
   * session. */
  onOpen?: () => void;
  /** "Ignored" badge, shown only when the caller says so
   * (Activity with "Show ignored" on and a matching pattern). */
  showIgnoredBadge?: boolean;
  /** Extra line beneath the row — the session view's source chips,
   * group picker, and unlink action. */
  meta?: ReactNode;
}

/**
 * The compact one-row-per-command presentation, shared by the
 * Activity list and the session detail's captured-commands list
 * (Part 3): command text (scrolls horizontally when long), local
 * time, exit status (✓ / ✕ + code / ?), and the star. The two
 * views differ only in the chrome around the row — checkbox and
 * clickable main area in Activity, static star plus a meta line in
 * a session — so the row itself lives here once instead of
 * drifting into two implementations.
 */
export default function CommandRow({
  command: c,
  selected = false,
  onToggleSelect,
  star = "none",
  onToggleStar,
  starDisabled = false,
  onOpen,
  showIgnoredBadge = false,
  meta,
}: CommandRowProps) {
  const statusText =
    c.status === "failed"
      ? `✕${c.exit_code !== null ? ` ${c.exit_code}` : ""}`
      : c.status === "success"
        ? "✓"
        : "?";
  const statusTitle =
    c.status === "failed"
      ? `Failed${c.exit_code !== null ? ` (exit code ${c.exit_code})` : ""}`
      : c.status === "success"
        ? "Succeeded"
        : "Outcome unknown";

  const main = (
    <>
      <span className="command-text">{c.command_text}</span>
      {showIgnoredBadge && (
        <span
          className="command-ignored"
          title="Hidden from the normal Activity view by an ignore pattern"
        >
          Ignored
        </span>
      )}
      <span className="command-time">{formatTime(c.occurred_at)}</span>
      <span
        className={`command-status${c.status === "failed" ? " is-failed" : ""}`}
        title={statusTitle}
      >
        {statusText}
      </span>
    </>
  );

  return (
    <li className={`command-row${selected ? " is-selected" : ""}`}>
      {onToggleSelect && (
        <button
          type="button"
          className="row-checkbox"
          role="checkbox"
          aria-checked={selected}
          aria-label={`Select command: ${c.command_text}`}
          onClick={(e) => {
            e.stopPropagation();
            onToggleSelect(e);
          }}
        >
          <span aria-hidden="true">{selected ? "✓" : ""}</span>
        </button>
      )}
      {star === "toggle" && (
        <button
          type="button"
          className="row-star"
          aria-pressed={c.important}
          aria-label={c.important ? "Unstar this command" : "Star this command"}
          title={c.important ? "Starred — click to unstar" : "Click to star this command"}
          disabled={starDisabled}
          onClick={(e) => {
            e.stopPropagation();
            onToggleStar?.();
          }}
        >
          {c.important ? "★" : "☆"}
        </button>
      )}
      {star === "static" && c.important && (
        <span
          className="row-star"
          aria-label="Starred command"
          title="Starred — starring is an Activity-list action"
        >
          ★
        </span>
      )}
      {onOpen ? (
        <button
          type="button"
          className="command-main"
          onClick={onOpen}
          aria-label={`Show details for: ${c.command_text}`}
        >
          {main}
        </button>
      ) : (
        <div className="command-main">{main}</div>
      )}
      {meta && <div className="command-row-meta">{meta}</div>}
    </li>
  );
}
