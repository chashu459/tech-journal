import { useEffect, useState } from "react";
import { api } from "../lib/api";
import {
  commandMatchesIgnore,
  firstCommandToken,
  matchesTokenPrefix,
} from "../lib/commandTokens";
import { formatDateTime } from "../lib/dates";
import {
  commandStatusLabel,
  type CollectionSettings,
  type CommandActivity,
  type Device,
} from "../lib/types";

interface CommandDetailProps {
  commandId: string;
  devicesById: Map<string, Device>;
  /** Commands currently loaded in the Activity list — the exclusion
   * preview is computed over these, using the same substring /
   * directory-boundary matching the shell hooks use. */
  visibleCommands: CommandActivity[];
  onBack: () => void;
  onDeleted: () => void;
  /** Called after the star changes, so the Activity list reloads. */
  onStarred: () => void;
  /** Called after an exclusion is saved, so App refreshes settings. */
  onSettingsChanged: () => void;
}

type ExclusionKind = "command" | "directory";

/** Directory-boundary match (M7), mirroring
 * `matches_directory_pattern` in the Rust backend: an exact match
 * or a descendant — a sibling sharing a prefix must not match. A
 * trailing slash on the pattern is ignored; "/" matches every
 * absolute path. Case-sensitive, like the hooks. */
function matchesDirectoryPattern(dir: string, pattern: string): boolean {
  if (pattern === "") return false;
  const pat = pattern.endsWith("/") ? pattern.slice(0, -1) : pattern;
  if (pat === "") return dir.startsWith("/");
  return dir === pat || dir.startsWith(`${pat}/`) || dir.startsWith(`${pat}\\`);
}

/** One captured command, with all its metadata. Read-only. */
export default function CommandDetail({
  commandId,
  devicesById,
  visibleCommands,
  onBack,
  onDeleted,
  onStarred,
  onSettingsChanged,
}: CommandDetailProps) {
  const [command, setCommand] = useState<CommandActivity | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [starred, setStarred] = useState(false);
  const [starBusy, setStarBusy] = useState(false);
  const [settings, setSettings] = useState<CollectionSettings | null>(null);
  const [editor, setEditor] = useState<ExclusionKind | null>(null);
  const [draft, setDraft] = useState("");
  const [savedNote, setSavedNote] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  // Ignore editor: parallel to the blocklist editor above, but for
  // the display-only Ignore list. The prefill is the command's
  // first token (the executable) — the full command text would be
  // too specific under token-prefix matching, and the first token
  // is the "routine command" the user means to hide. The preview
  // uses token-prefix matching, so the user can extend it (e.g. to
  // `git fetch`) and see the effect before saving.
  const [ignoreEditor, setIgnoreEditor] = useState(false);
  const [ignoreDraft, setIgnoreDraft] = useState("");
  const [ignoreNote, setIgnoreNote] = useState<string | null>(null);
  const [ignoreSaving, setIgnoreSaving] = useState(false);

  useEffect(() => {
    let cancelled = false;
    api
      .getCommandActivity(commandId)
      .then((c) => {
        if (!cancelled) {
          setCommand(c);
          setStarred(c?.important ?? false);
        }
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      });
    api
      .getCollectionSettings()
      .then((s) => {
        if (!cancelled) setSettings(s);
      })
      .catch(() => {
        // Exclusions are secondary — the detail view still works
        // without them; the section shows a note instead.
      });
    return () => {
      cancelled = true;
    };
  }, [commandId]);

  /** Star or unstar this one command by hand. The only way to
   * change a star after ingestion — editing the important lists
   * never touches stored commands. */
  async function toggleStar() {
    if (!command) return;
    const next = !starred;
    setStarBusy(true);
    setError(null);
    try {
      await api.setCommandActivityImportant(command.id, next);
      setStarred(next);
      setCommand({ ...command, important: next });
      onStarred();
    } catch (e) {
      setError(String(e));
    } finally {
      setStarBusy(false);
    }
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

  function openEditor(kind: ExclusionKind) {
    if (!command) return;
    setSavedNote(null);
    setEditor(kind);
    setDraft(
      kind === "command"
        ? command.command_text
        : (command.working_directory ?? ""),
    );
  }

  function openIgnoreEditor() {
    if (!command) return;
    setIgnoreNote(null);
    setIgnoreEditor(true);
    setIgnoreDraft(firstCommandToken(command.command_text));
  }

  /** How many of the loaded commands this ignore draft would hide,
   * under token-prefix matching — mirroring `matches_token_prefix`
   * in the Rust backend. Unlike the block preview, the current
   * command is counted too: it is the example the user is looking
   * at, and hiding it is the point. */
  function ignorePreview(pattern: string) {
    if (!pattern) return { count: 0, example: null as string | null };
    const matched = visibleCommands.filter((c) =>
      matchesTokenPrefix(c.command_text, pattern),
    );
    const other = matched.find((c) => c.id !== command?.id);
    return { count: matched.length, example: other?.command_text ?? null };
  }

  async function saveIgnore() {
    if (!settings) return;
    const value = ignoreDraft.trim();
    if (!value) return;
    if (settings.ignore_commands.includes(value)) {
      setIgnoreNote(`“${value}” is already in the ignore list.`);
      setIgnoreEditor(false);
      return;
    }
    setIgnoreSaving(true);
    setError(null);
    try {
      const next = [...settings.ignore_commands, value];
      await api.setIgnorePatterns(next);
      setSettings({ ...settings, ignore_commands: next });
      setIgnoreNote(
        `Added to the ignore list — commands starting with “${value}” stay stored but are hidden from the normal Activity view. Use “Show ignored” in Activity to see them again.`,
      );
      setIgnoreEditor(false);
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setIgnoreSaving(false);
    }
  }

  /** Remove one pattern from the ignore list (used when this very
   * command is currently hidden by it). */
  async function removeIgnorePattern(value: string) {
    if (!settings) return;
    setIgnoreSaving(true);
    setError(null);
    try {
      const next = settings.ignore_commands.filter((p) => p !== value);
      await api.setIgnorePatterns(next);
      setSettings({ ...settings, ignore_commands: next });
      setIgnoreNote(`Removed “${value}” from the ignore list — matching commands are visible in Activity again.`);
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setIgnoreSaving(false);
    }
  }

  /** How many of the loaded commands this draft would exclude,
   * under the hooks' matching: substring on the command text,
   * directory-boundary match on the working directory (M7) —
   * mirroring `matches_directory_pattern` in the Rust backend. */
  function matchPreview(kind: ExclusionKind, pattern: string) {
    if (!pattern) return { count: 0, example: null as string | null };
    const matched = visibleCommands.filter((c) =>
      kind === "command"
        ? c.command_text.includes(pattern)
        : matchesDirectoryPattern(c.working_directory ?? "", pattern),
    );
    const other = matched.find((c) => c.id !== command?.id);
    return { count: matched.length, example: other?.command_text ?? null };
  }

  async function saveExclusion(kind: ExclusionKind) {
    if (!settings) return;
    const value = draft.trim();
    if (!value) return;
    const existing =
      kind === "command" ? settings.exclude_commands : settings.exclude_directories;
    if (existing.includes(value)) {
      setSavedNote(`“${value}” is already in the blocklist.`);
      setEditor(null);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const nextCommands =
        kind === "command"
          ? [...settings.exclude_commands, value]
          : settings.exclude_commands;
      const nextDirectories =
        kind === "directory"
          ? [...settings.exclude_directories, value]
          : settings.exclude_directories;
      await api.setCollectionExclusions(nextCommands, nextDirectories);
      setSettings({
        ...settings,
        exclude_commands: nextCommands,
        exclude_directories: nextDirectories,
      });
      setSavedNote(
        `Added to the blocklist — future commands ${
          kind === "command" ? `containing “${value}”` : `under “${value}”`
        } won't be collected. Commands already captured are unchanged.`,
      );
      setEditor(null);
      onSettingsChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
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
  const preview = editor ? matchPreview(editor, draft.trim()) : null;
  // A directory only a couple of segments deep excludes a lot.
  const shallowDirectory =
    editor === "directory" &&
    draft.trim().split("/").filter(Boolean).length <= 2;

  return (
    <div className="detail">
      <button type="button" className="back-link" onClick={onBack}>
        ← Back to Activity
      </button>
      <h2>Captured command</h2>
      <pre className="command-text command-text-block">{command.command_text}</pre>

      <section>
        <h3>Star</h3>
        <p className="field-hint">
          Stars mark commands worth finding later — use the “Important” filter
          in Activity to show only starred commands. A star never changes the
          command itself.
        </p>
        <button
          type="button"
          className="btn"
          onClick={toggleStar}
          disabled={starBusy}
          aria-pressed={starred}
        >
          {starred ? "★ Unstar this command" : "☆ Star this command"}
        </button>
      </section>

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
        <h3>Collection exclusions</h3>
        <p className="field-hint">
          Block similar commands or this directory from future collection. Rules
          apply to future commands only — they never delete commands already
          captured. Review or remove rules in Settings → Exclusions.
        </p>
        {!settings ? (
          <p className="field-hint">Collection settings could not be loaded.</p>
        ) : editor ? (
          <div className="exclusion-editor">
            <label htmlFor="exclusion-draft">
              {editor === "command"
                ? "Block future commands containing"
                : "Block future commands run under"}
            </label>
            <input
              id="exclusion-draft"
              type="text"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  saveExclusion(editor);
                }
                if (e.key === "Escape") setEditor(null);
              }}
            />
            {preview && draft.trim() && (
              <p className="field-hint">
                Would match {preview.count} of {visibleCommands.length} commands
                shown here
                {preview.example ? `, e.g. “${preview.example}”` : ""}.
              </p>
            )}
            {preview && preview.count >= 5 && (
              <p className="warning-line">
                Broad pattern — this would also block {preview.count - 1} other
                {preview.count - 1 === 1 ? " command" : " commands"} shown here.
                Narrow it down if that is not what you want.
              </p>
            )}
            {shallowDirectory && (
              <p className="warning-line">
                Broad directory — this excludes everything under “{draft.trim()}”.
              </p>
            )}
            <div className="btn-row">
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => saveExclusion(editor)}
                disabled={saving || !draft.trim()}
              >
                Add to blocklist
              </button>
              <button
                type="button"
                className="btn"
                onClick={() => setEditor(null)}
                disabled={saving}
              >
                Cancel
              </button>
            </div>
          </div>
        ) : (
          <div className="btn-row">
            <button
              type="button"
              className="btn"
              onClick={() => openEditor("command")}
            >
              Block commands like this
            </button>
            {command.working_directory && (
              <button
                type="button"
                className="btn"
                onClick={() => openEditor("directory")}
              >
                Block this directory
              </button>
            )}
          </div>
        )}
        {savedNote && <p className="status-line">{savedNote}</p>}
      </section>

      <section>
        <h3>Ignore list</h3>
        <p className="field-hint">
          Hide similar commands from the normal Activity view without
          deleting them or stopping collection. Ignored commands stay
          stored — use “Show ignored” in Activity to see them again.
          This is different from blocking above: blocked commands are
          never recorded at all.
        </p>
        {!settings ? (
          <p className="field-hint">Collection settings could not be loaded.</p>
        ) : (
          <>
            {(() => {
              const ignoredBy =
                settings.ignore_commands.find((p) =>
                  commandMatchesIgnore(command.command_text, [p]),
                ) ?? null;
              return ignoredBy ? (
                <p className="field-hint">
                  This command is currently hidden from Activity by ignore
                  pattern “{ignoredBy}”.{" "}
                  <button
                    type="button"
                    className="btn btn-small"
                    onClick={() => removeIgnorePattern(ignoredBy)}
                    disabled={ignoreSaving}
                  >
                    Remove that pattern
                  </button>
                </p>
              ) : null;
            })()}
            {ignoreEditor ? (
              <div className="exclusion-editor">
                <label htmlFor="ignore-draft">
                  Ignore future commands starting with
                </label>
                <input
                  id="ignore-draft"
                  type="text"
                  value={ignoreDraft}
                  onChange={(e) => setIgnoreDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      saveIgnore();
                    }
                    if (e.key === "Escape") setIgnoreEditor(false);
                  }}
                />
                {(() => {
                  const preview = ignorePreview(ignoreDraft.trim());
                  if (!ignoreDraft.trim()) return null;
                  return (
                    <>
                      <p className="field-hint">
                        Would hide {preview.count} of {visibleCommands.length} commands
                        shown here
                        {preview.example ? `, e.g. “${preview.example}”` : ""}.
                      </p>
                      {preview.count >= 5 && (
                        <p className="warning-line">
                          Broad pattern — this would also hide {preview.count - 1} other
                          {preview.count - 1 === 1 ? " command" : " commands"} shown here.
                          Narrow it down if that is not what you want.
                        </p>
                      )}
                    </>
                  );
                })()}
                <p className="field-hint">
                  Token-prefix matching: “git fetch” hides “git fetch origin” but
                  not “git pull” or “git fetch-all”.
                </p>
                <div className="btn-row">
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => saveIgnore()}
                    disabled={ignoreSaving || !ignoreDraft.trim()}
                  >
                    Add to ignore list
                  </button>
                  <button
                    type="button"
                    className="btn"
                    onClick={() => setIgnoreEditor(false)}
                    disabled={ignoreSaving}
                  >
                    Cancel
                  </button>
                </div>
              </div>
            ) : (
              <div className="btn-row">
                <button type="button" className="btn" onClick={openIgnoreEditor}>
                  Ignore similar commands
                </button>
              </div>
            )}
            {ignoreNote && <p className="status-line">{ignoreNote}</p>}
          </>
        )}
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
