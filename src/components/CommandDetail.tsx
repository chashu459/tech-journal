import { useEffect, useState } from "react";
import { api } from "../lib/api";
import {
  commandMatchesIgnore,
  firstCommandToken,
  matchesDirectoryPattern,
  matchesTokenPrefix,
} from "../lib/commandTokens";
import { formatDateTime } from "../lib/dates";
import {
  commandStatusLabel,
  type CommandActivity,
  type Device,
} from "../lib/types";

interface CommandDetailProps {
  commandId: string;
  devicesById: Map<string, Device>;
  /** Loaded Activity rows, so the exclusion previews can count
   * what a pattern would match. Display-only — the backend owns
   * the real matching. */
  previewRows: CommandActivity[];
  /** Current ignore patterns, so the detail can name the pattern
   * hiding this command (if any). */
  ignorePatterns: string[];
  onBack: () => void;
  onDeleted: () => void;
  /** Called after an exclusion rule is saved or removed, so the
   * Activity list reloads and re-badges its rows. */
  onChanged: () => void;
}

/** One captured command, with all its metadata, plus the
 * exclusion actions (Part 1): "Block commands like this", "Block
 * this directory", and "Manage ignore-list behavior". They live
 * here — on the command they act on — instead of the Activity
 * toolbar, where a selection made the target ambiguous. Semantics
 * are unchanged: blocked = never recorded (substring for commands,
 * directory-boundary for directories), ignored = recorded but
 * hidden (token-prefix). Each panel previews what its pattern
 * would match against the loaded rows before anything is saved. */
export default function CommandDetail({
  commandId,
  devicesById,
  previewRows,
  ignorePatterns,
  onBack,
  onDeleted,
  onChanged,
}: CommandDetailProps) {
  const [command, setCommand] = useState<CommandActivity | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  // Exclusion drafts, prefilled from this command when it loads.
  const [blockCommandDraft, setBlockCommandDraft] = useState("");
  const [blockDirectoryDraft, setBlockDirectoryDraft] = useState("");
  const [ignoreDraft, setIgnoreDraft] = useState("");
  const [actionBusy, setActionBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    api
      .getCommandActivity(commandId)
      .then((c) => {
        if (cancelled || !c) return;
        setCommand(c);
        setBlockCommandDraft(c.command_text);
        setBlockDirectoryDraft(c.working_directory ?? "");
        setIgnoreDraft(firstCommandToken(c.command_text));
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

  /** How many of the loaded rows a draft pattern would match, and
   * one example beyond this command — the same preview the old
   * toolbar panel showed, computed here against the rows passed in. */
  function preview(
    kind: "block-command" | "block-directory" | "ignore-command",
    pattern: string,
  ): { count: number; example: string | null } {
    if (!pattern || !command) return { count: 0, example: null };
    const matched = previewRows.filter((c) =>
      kind === "block-command"
        ? c.command_text.includes(pattern)
        : kind === "block-directory"
          ? matchesDirectoryPattern(c.working_directory ?? "", pattern)
          : matchesTokenPrefix(c.command_text, pattern),
    );
    const other = matched.find((c) => c.id !== command.id);
    return { count: matched.length, example: other?.command_text ?? null };
  }

  /** Persist one exclusion rule. Settings are re-read first, so a
   * pattern added elsewhere is not overwritten and an already-listed
   * pattern is reported instead of duplicated. */
  async function saveRule(
    kind: "block-command" | "block-directory" | "ignore-command",
    value: string,
  ) {
    const trimmed = value.trim();
    if (!trimmed) return;
    setActionBusy(true);
    setError(null);
    setNotice(null);
    try {
      const settings = await api.getCollectionSettings();
      if (kind === "ignore-command") {
        if (settings.ignore_commands.includes(trimmed)) {
          setNotice(`“${trimmed}” is already in the ignore list.`);
          return;
        }
        await api.setIgnorePatterns([...settings.ignore_commands, trimmed]);
        setNotice(
          `Added to the ignore list — commands starting with “${trimmed}” stay stored but are hidden from the normal Activity view. Use “Show ignored” in Activity to see them again.`,
        );
      } else {
        const isCommand = kind === "block-command";
        const existing = isCommand
          ? settings.exclude_commands
          : settings.exclude_directories;
        if (existing.includes(trimmed)) {
          setNotice(`“${trimmed}” is already in the blocklist.`);
          return;
        }
        await api.setCollectionExclusions(
          isCommand ? [...settings.exclude_commands, trimmed] : settings.exclude_commands,
          isCommand ? settings.exclude_directories : [...settings.exclude_directories, trimmed],
        );
        setNotice(
          `Added to the blocklist — future commands ${
            isCommand ? `containing “${trimmed}”` : `under “${trimmed}”`
          } won't be collected. Commands already captured are unchanged.`,
        );
      }
      onChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setActionBusy(false);
    }
  }

  /** Remove the ignore pattern currently hiding this command. */
  async function removeHidingPattern(pattern: string) {
    setActionBusy(true);
    setError(null);
    setNotice(null);
    try {
      const settings = await api.getCollectionSettings();
      await api.setIgnorePatterns(
        settings.ignore_commands.filter((p) => p !== pattern),
      );
      setNotice(`Removed “${pattern}” from the ignore list — matching commands show again.`);
      onChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setActionBusy(false);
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
  // The ignore pattern hiding this command, if any — the first
  // matching pattern, in list order.
  const hidingPattern =
    ignorePatterns.find((p) => matchesTokenPrefix(command.command_text, p)) ?? null;
  const blockCommandPreview = preview("block-command", blockCommandDraft.trim());
  const blockDirectoryPreview = preview("block-directory", blockDirectoryDraft.trim());
  const ignorePreview = preview("ignore-command", ignoreDraft.trim());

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
      {notice && <p className="status-line">{notice}</p>}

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

      <section aria-label="Block commands like this">
        <h3>Block commands like this</h3>
        <p className="field-hint">
          Blocked commands are never recorded. Substring matching: the pattern blocks any
          future command containing it. This never deletes commands already captured.
        </p>
        <div className="qe-field">
          <label htmlFor="block-command-draft">Block future commands containing</label>
          <input
            id="block-command-draft"
            type="text"
            value={blockCommandDraft}
            onChange={(e) => setBlockCommandDraft(e.target.value)}
          />
        </div>
        {blockCommandDraft.trim() && (
          <>
            <p className="field-hint">
              Would block {blockCommandPreview.count} of {previewRows.length} commands shown
              in Activity
              {blockCommandPreview.example
                ? `, e.g. “${blockCommandPreview.example}”`
                : ""}
            </p>
            {blockCommandPreview.count >= 5 && (
              <p className="warning-line">
                Broad pattern — this would also block{" "}
                {blockCommandPreview.count - 1} other{" "}
                {blockCommandPreview.count - 1 === 1 ? "command" : "commands"} shown in
                Activity. Narrow it down if that is not what you want.
              </p>
            )}
          </>
        )}
        <div className="btn-row">
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => void saveRule("block-command", blockCommandDraft)}
            disabled={actionBusy || !blockCommandDraft.trim()}
          >
            {actionBusy ? "Saving…" : "Add to blocklist"}
          </button>
        </div>
      </section>

      {command.working_directory && (
        <section aria-label="Block this directory">
          <h3>Block this directory</h3>
          <p className="field-hint">
            Blocked directories are never recorded: any future command run under this
            directory (or a subdirectory) is skipped. This never deletes commands already
            captured.
          </p>
          <div className="qe-field">
            <label htmlFor="block-directory-draft">Block future commands run under</label>
            <input
              id="block-directory-draft"
              type="text"
              value={blockDirectoryDraft}
              onChange={(e) => setBlockDirectoryDraft(e.target.value)}
            />
          </div>
          {blockDirectoryDraft.trim() && (
            <>
              <p className="field-hint">
                Would block {blockDirectoryPreview.count} of {previewRows.length} commands
                shown in Activity
                {blockDirectoryPreview.example
                  ? `, e.g. “${blockDirectoryPreview.example}”`
                  : ""}
              </p>
              {blockDirectoryPreview.count >= 5 && (
                <p className="warning-line">
                  Broad pattern — this would also block{" "}
                  {blockDirectoryPreview.count - 1} other{" "}
                  {blockDirectoryPreview.count - 1 === 1 ? "command" : "commands"} shown
                  in Activity. Narrow it down if that is not what you want.
                </p>
              )}
              {blockDirectoryDraft.trim().split("/").filter(Boolean).length <= 2 && (
                <p className="warning-line">
                  Broad directory — this excludes everything under “
                  {blockDirectoryDraft.trim()}”.
                </p>
              )}
            </>
          )}
          <div className="btn-row">
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => void saveRule("block-directory", blockDirectoryDraft)}
              disabled={actionBusy || !blockDirectoryDraft.trim()}
            >
              {actionBusy ? "Saving…" : "Add to blocklist"}
            </button>
          </div>
        </section>
      )}

      <section aria-label="Manage ignore-list behavior">
        <h3>Manage ignore-list behavior</h3>
        <p className="field-hint">
          Ignored commands are still recorded, but hidden from the normal Activity view —
          use “Show ignored” to see them again. Token-prefix matching: “git fetch” hides
          “git fetch origin” but not “git pull” or “git fetch-all”.
        </p>
        {hidingPattern ? (
          <p>
            This command is hidden by the ignore pattern “{hidingPattern}”.{" "}
            <button
              type="button"
              className="btn btn-small"
              onClick={() => void removeHidingPattern(hidingPattern)}
              disabled={actionBusy}
            >
              Remove that pattern
            </button>
          </p>
        ) : (
          <p className="field-hint">
            No ignore pattern hides this command
            {commandMatchesIgnore(command.command_text, ignorePatterns)
              ? " — it is shown because “Show ignored” is on."
              : "."}
          </p>
        )}
        <div className="qe-field">
          <label htmlFor="ignore-draft">Ignore future commands starting with</label>
          <input
            id="ignore-draft"
            type="text"
            value={ignoreDraft}
            onChange={(e) => setIgnoreDraft(e.target.value)}
          />
        </div>
        {ignoreDraft.trim() && (
          <>
            <p className="field-hint">
              Would hide {ignorePreview.count} of {previewRows.length} commands shown in
              Activity
              {ignorePreview.example ? `, e.g. “${ignorePreview.example}”` : ""}
            </p>
            {ignorePreview.count >= 5 && (
              <p className="warning-line">
                Broad pattern — this would also hide {ignorePreview.count - 1} other{" "}
                {ignorePreview.count - 1 === 1 ? "command" : "commands"} shown in
                Activity. Narrow it down if that is not what you want.
              </p>
            )}
          </>
        )}
        <div className="btn-row">
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => void saveRule("ignore-command", ignoreDraft)}
            disabled={actionBusy || !ignoreDraft.trim()}
          >
            {actionBusy ? "Saving…" : "Add to ignore list"}
          </button>
        </div>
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
