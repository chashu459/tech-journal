import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/api";
import { commandMatchesIgnore, firstCommandToken, matchesTokenPrefix } from "../lib/commandTokens";
import { formatDate, formatTime, localDayKey } from "../lib/dates";
import {
  entryTypeLabel,
  sessionStatusLabel,
  type CommandActivity,
  type CommandFilters,
  type Device,
  type QueueDrainReport,
} from "../lib/types";
import CommandDetail from "./CommandDetail";
import EmptyState from "./EmptyState";

const PAGE_SIZE = 100;

/** One candidate target for the link panel, with enough detail to
 * tell apart entries or sessions with similar titles. */
interface LinkCandidate {
  id: string;
  title: string;
  detail: string;
}

type LinkKind = "entry" | "session";

interface ActivityPageProps {
  devices: Device[];
  devicesById: Map<string, Device>;
  /** Bumped by App when a background drain happens. Journal refreshes
   * do not bump this, and Activity refreshes do not bump the journal
   * token — see App.tsx (H5). */
  refreshToken: number;
  /** Latest background-drain report from App, if any. Shown when the
   * user has not just drained manually (see `drainInfo`). */
  drainReport?: QueueDrainReport | null;
  /** Latest background-drain failure from App, if any. Cleared by
   * the next successful drain. */
  drainError?: string | null;
  /** Called after a drain or a delete so App refreshes its collection
   * counts and clears a stale drain error. Does NOT reload Activity
   * (this page loads itself after its own mutations). */
  onChanged: () => void;
  /** Open a session's detail view — used after creating a session
   * from the selection. App refreshes its lists first, so the new
   * session is present when the user navigates back. */
  onOpenSession: (id: string) => void;
}

interface CommandGroup {
  key: string;
  label: string;
  rows: { command: CommandActivity; index: number }[];
}

/** Heading for a local-day group: Today / Yesterday / the date itself. */
function groupLabel(dayKey: string, first: CommandActivity): string {
  const today = localDayKey(new Date().toISOString());
  const yesterdayDate = new Date();
  yesterdayDate.setDate(yesterdayDate.getDate() - 1);
  const yesterday = localDayKey(yesterdayDate.toISOString());
  if (dayKey === today) return "Today";
  if (dayKey === yesterday) return "Yesterday";
  return formatDate(first.occurred_at);
}

/**
 * Compact command history: one row per command (checkbox, command text,
 * time, exit status), grouped by local day, newest first. Multi-select
 * feeds bulk delete and the command-linking workflow below: selected
 * commands can be linked to a journal entry or directly to an
 * experiment session. Selection is always a subset of the loaded
 * visible rows — changing the filters prunes it, and Select all covers
 * loaded rows only.
 */
export default function ActivityPage({
  devices,
  devicesById,
  refreshToken,
  drainReport,
  drainError,
  onChanged,
  onOpenSession,
}: ActivityPageProps) {
  const [filters, setFilters] = useState<CommandFilters>({});
  // The search box is debounced (H2): typing updates this local
  // state immediately, and the filter (which triggers a reload)
  // follows ~250 ms after the last keystroke, mirroring
  // JournalPage. Every other filter applies immediately.
  const [query, setQuery] = useState("");
  const [rows, setRows] = useState<CommandActivity[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<ReadonlySet<string>>(new Set());
  const lastIndexRef = useRef<number | null>(null);
  // Monotonic id for the latest load() call (H2): a slow load for
  // an older filter must not overwrite the rows, hasMore, selection
  // pruning, anchor, error, loading, or queued count of a newer
  // one — e.g. a slow "git" search followed by clearing the box.
  const loadRequestRef = useRef(0);
  // Dedicated append guard (M3): two Show More clicks before React
  // re-renders would otherwise fetch and append the same offset
  // twice. The ref is checked synchronously; the state drives the
  // button's disabled attribute.
  const [loadingMore, setLoadingMore] = useState(false);
  const loadingMoreRef = useRef(false);
  const [queued, setQueued] = useState(0);
  const [drainInfo, setDrainInfo] = useState<QueueDrainReport | null>(null);
  const [busy, setBusy] = useState(false);
  // Ignore patterns, for marking ignored rows when "Show ignored"
  // is on. The backend does the actual filtering (in
  // `list_command_activity`), so this state is display-only: it
  // only decides which loaded rows get the Ignored badge. It is
  // refreshed with every list load and after a toolbar ignore
  // action, so a saved rule is reflected as soon as the list
  // reloads.
  const [ignorePatterns, setIgnorePatterns] = useState<string[]>([]);
  const refreshIgnorePatterns = useCallback(async () => {
    try {
      const s = await api.getCollectionSettings();
      setIgnorePatterns(s.ignore_commands);
    } catch {
      // The list still loads without them — ignored rows just
      // won't be badged until the next successful load.
    }
  }, []);
  // Link panel: which kind of target the selection is being linked
  // to, the loaded candidates, and the chosen target. The panel is
  // also the confirmation step — it names the target and the number
  // of selected commands before anything is persisted.
  const [linkKind, setLinkKind] = useState<LinkKind | null>(null);
  const [linkCandidates, setLinkCandidates] = useState<LinkCandidate[]>([]);
  // While candidates are loading the panel shows a loading state,
  // not the empty-list copy — the list is empty until the load
  // finishes, and "no entries yet" would be a lie (M1). A separate
  // load error is shown in the panel instead of the empty copy.
  const [linkLoading, setLinkLoading] = useState(false);
  const [linkLoadError, setLinkLoadError] = useState<string | null>(null);
  // Monotonic id for the latest openLinkPanel call. Only that call's
  // results are applied: switching kinds mid-load must not let the
  // slower first load overwrite the second kind's candidates (M1).
  const linkRequestRef = useRef(0);
  const [linkSearch, setLinkSearch] = useState("");
  const [linkTargetId, setLinkTargetId] = useState("");
  const [linkBusy, setLinkBusy] = useState(false);
  const [linkNotice, setLinkNotice] = useState<string | null>(null);
  // Create-session panel (Part 2): title + optional description for
  // a new session built from the current selection. Shares the
  // panel conventions of the link flow — required field, confirm
  // step naming the count, selection cleared only on success.
  const [createOpen, setCreateOpen] = useState(false);
  const [createTitle, setCreateTitle] = useState("");
  const [createDescription, setCreateDescription] = useState("");
  const [createBusy, setCreateBusy] = useState(false);
  // Synchronous in-flight guard (L12): state-based disabling is
  // not enough — two confirmCreate calls in the same task (before
  // React re-renders) would each create a session. The ref is set
  // synchronously before the first await and released in finally.
  const createInFlightRef = useRef(false);

  // Block / ignore panel for the current selection: which action
  // the toolbar opened, the draft pattern, and the save state.
  // The panel is the confirmation step — it names the exact
  // pattern and shows what it would match before anything is
  // persisted. Mutually exclusive with the link/create panels.
  type ActionKind = "block-command" | "block-directory" | "ignore-command";
  const [actionKind, setActionKind] = useState<ActionKind | null>(null);
  const [actionDraft, setActionDraft] = useState("");
  const [actionBusy, setActionBusy] = useState(false);
  const [actionNotice, setActionNotice] = useState<string | null>(null);
  const [starBusyId, setStarBusyId] = useState<string | null>(null);

  // Debounce the search box: the filter — and therefore the reload
  // — follows ~250 ms after the last keystroke. The first render
  // skips the timeout so the initial (empty) query does not fire an
  // extra load.
  const firstQueryRenderRef = useRef(true);
  useEffect(() => {
    if (firstQueryRenderRef.current) {
      firstQueryRenderRef.current = false;
      return;
    }
    const timer = window.setTimeout(() => {
      setFilters((f) => ({ ...f, query: query === "" ? null : query }));
    }, 250);
    return () => window.clearTimeout(timer);
  }, [query]);

  const load = useCallback(
    async (offset: number, append: boolean) => {
      const requestId = ++loadRequestRef.current;
      setError(null);
      try {
        const [list, pending] = await Promise.all([
          api.listCommandActivity({ ...filters, limit: PAGE_SIZE, offset }),
          api.queuedCommandCount(),
        ]);
        if (loadRequestRef.current !== requestId) return;
        setRows((prev) => {
          if (!append) return list;
          // Extra safeguard (M3): never append a row already shown,
          // even if two appends somehow fetched the same offset.
          const seen = new Set(prev.map((c) => c.id));
          return [...prev, ...list.filter((c) => !seen.has(c.id))];
        });
        setHasMore(list.length === PAGE_SIZE);
        setQueued(pending);
        if (!append) {
          // A fresh load replaces the visible rows, so the
          // shift-click anchor from the old rows is meaningless —
          // reset it, or a later shift-click would select a range
          // over commands the user never saw together (H4). This
          // covers refreshes, filter/search changes, and new
          // commands arriving via a background drain. "Show more"
          // appends, so it keeps the anchor.
          lastIndexRef.current = null;
          // A fresh load can only select what is visible now — drop
          // ids that are no longer loaded.
          setSelectedIds((prev) => {
            const visible = new Set(list.map((c) => c.id));
            const next = new Set([...prev].filter((id) => visible.has(id)));
            return next.size === prev.size ? prev : next;
          });
        }
      } catch (e) {
        if (loadRequestRef.current !== requestId) return;
        setError(String(e));
      } finally {
        if (loadRequestRef.current === requestId) setLoading(false);
      }
    },
    [filters],
  );

  useEffect(() => {
    setLoading(true);
    setRows([]);
    // A background drain's report (via the `drainReport` prop)
    // replaces the manual one — otherwise the manual report would
    // stay on screen while newer background drains happened.
    setDrainInfo(null);
    setLinkNotice(null);
    load(0, false);
    refreshIgnorePatterns();
  }, [load, refreshToken, refreshIgnorePatterns]);

  const groups = useMemo<CommandGroup[]>(() => {
    const byDay = new Map<string, CommandGroup>();
    rows.forEach((command, index) => {
      const key = localDayKey(command.occurred_at);
      const group = byDay.get(key) ?? {
        key,
        label: groupLabel(key, command),
        rows: [],
      };
      group.rows.push({ command, index });
      byDay.set(key, group);
    });
    return [...byDay.values()];
  }, [rows]);

  /** Append the next page (M3): the ref guard makes a second call
   * before React re-renders a no-op, so two rapid Show More clicks
   * cannot fetch and append the same offset twice. Selection and
   * the shift-click anchor are untouched by an append. */
  async function loadMore() {
    if (loadingMoreRef.current) return;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    try {
      await load(rows.length, true);
    } finally {
      loadingMoreRef.current = false;
      setLoadingMore(false);
    }
  }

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
        "Delete all captured commands? This cannot be undone. Commands still waiting in the queue file are removed too, so nothing reappears on the next drain.",
      )
    ) {
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.clearCommandActivity();
      setSelectedIds(new Set());
      lastIndexRef.current = null;
      await load(0, false);
      onChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  /** Checkbox click: plain toggle, or a contiguous range with Shift.
   * Event state (shiftKey, last index) is read synchronously in the
   * handler, not inside the state updater, which may run later. */
  function toggleSelect(index: number, e: React.MouseEvent) {
    const id = rows[index]?.id;
    if (!id) return;
    const shift = e.shiftKey;
    const last = lastIndexRef.current;
    lastIndexRef.current = index;
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (shift && last !== null) {
        const [a, b] = [last, index].sort((x, y) => x - y);
        const turningOn = !prev.has(id);
        for (let i = a; i <= b; i++) {
          const rowId = rows[i]?.id;
          if (!rowId) continue;
          if (turningOn) next.add(rowId);
          else next.delete(rowId);
        }
      } else if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  }

  function selectAll() {
    setSelectedIds(new Set(rows.map((c) => c.id)));
    lastIndexRef.current = null;
  }

  function clearSelection() {
    setSelectedIds(new Set());
    lastIndexRef.current = null;
  }

  async function deleteSelected() {
    const ids = [...selectedIds];
    if (ids.length === 0) return;
    // Name what will be deleted, so a stale selection cannot wipe
    // commands the user did not mean to pick (H4): up to three
    // command texts from the loaded rows, plus the total count.
    const selected = rows.filter((r) => selectedIds.has(r.id));
    const preview = selected
      .slice(0, 3)
      .map((r) => `  ${r.command_text}`)
      .join("\n");
    const extra =
      selected.length > 3 ? `\n  …and ${selected.length - 3} more` : "";
    if (
      !window.confirm(
        `Delete ${ids.length} selected ${ids.length === 1 ? "command" : "commands"}?\n${preview}${extra}\n\nThis cannot be undone. It does not affect journal entries, experiment sessions, or other records.`,
      )
    ) {
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.deleteCommandActivityBulk(ids);
      // M4: remove only the deleted ids — commands selected while
      // the request was in flight stay selected (the fresh load
      // below prunes only ids that are no longer visible).
      setSelectedIds((prev) => {
        const next = new Set(prev);
        ids.forEach((id) => next.delete(id));
        return next;
      });
      lastIndexRef.current = null;
      await load(0, false);
      onChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  /** Open the link panel for one target kind, loading the candidates
   * on demand (entries and sessions are App-level data, but Activity
   * loads its own lists only when the user asks to link — the same
   * pattern SessionDetail uses for its entries). The candidates are
   * cleared and a loading state is shown immediately, so the panel
   * never shows stale targets from the other kind or a false "no
   * entries yet" while loading (M1); a request id guards the async
   * load, so only the latest open's results are applied. */
  async function openLinkPanel(kind: LinkKind) {
    const requestId = ++linkRequestRef.current;
    setCreateOpen(false);
    setActionKind(null);
    setLinkKind(kind);
    setLinkSearch("");
    setLinkTargetId("");
    setLinkNotice(null);
    setLinkCandidates([]);
    setLinkLoading(true);
    setLinkLoadError(null);
    setError(null);
    try {
      const candidates =
        kind === "entry"
          ? (await api.listEntries()).map((e) => ({
              id: e.id,
              title: e.title,
              detail: `${entryTypeLabel(e.entry_type)} · ${formatDate(e.occurred_at ?? e.created_at)} · ${e.status}`,
            }))
          : (await api.listSessions()).map((s) => ({
              id: s.id,
              title: s.title,
              detail: `${sessionStatusLabel(s.status)} · Started ${formatDate(s.started_at)}`,
            }));
      // A newer open superseded this one — its results own the panel.
      if (linkRequestRef.current !== requestId) return;
      setLinkCandidates(candidates);
    } catch (e) {
      if (linkRequestRef.current !== requestId) return;
      setLinkLoadError(String(e));
    } finally {
      if (linkRequestRef.current === requestId) setLinkLoading(false);
    }
  }

  /** Open the create-session panel for the current selection. The
   * link panel closes — the two panels are mutually exclusive. */
  function openCreatePanel() {
    setLinkKind(null);
    setActionKind(null);
    setCreateOpen(true);
    setCreateTitle("");
    setCreateDescription("");
    setLinkNotice(null);
    setActionNotice(null);
    setError(null);
  }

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

  /** Star or unstar one command from its row. The toggle is a
   * separate button from the row itself, so clicking it neither
   * opens the detail view nor changes the selection. The list
   * reloads after the toggle — the same as the old detail-view
   * star — so an Important-only filter reflects the change. */
  async function toggleStar(command: CommandActivity) {
    if (starBusyId !== null) return;
    setStarBusyId(command.id);
    setError(null);
    try {
      await api.setCommandActivityImportant(command.id, !command.important);
      await load(0, false);
    } catch (e) {
      setError(String(e));
    } finally {
      setStarBusyId(null);
    }
  }

  /** The selected rows, and their common working directory.
   * "Meaningful common working directory" means: every selected
   * command has a working directory, and they are all the same
   * non-empty value. Anything else — a missing directory, or two
   * different ones — is not meaningful, and directory blocking is
   * not offered for that selection. */
  const selectedRows = useMemo(
    () => rows.filter((r) => selectedIds.has(r.id)),
    [rows, selectedIds],
  );
  const commonDirectory = useMemo(() => {
    if (selectedRows.length === 0) return null;
    const first = selectedRows[0].working_directory;
    if (first === null || first === "") return null;
    return selectedRows.every((r) => r.working_directory === first) ? first : null;
  }, [selectedRows]);

  /** Open the block / ignore panel for the current selection, with
   * a prefill that matches the action. Block command prefills the
   * full text for a single selection (substring matching makes it
   * the precise pattern) and is blank for several — concatenating
   * several commands into one pattern would be nonsense. Ignore
   * prefills the first token (the executable), because under
   * token-prefix matching the full text would hide only that exact
   * invocation. Block directory prefills the common working
   * directory. The link/create panels close. */
  function openActionPanel(kind: ActionKind) {
    setLinkKind(null);
    setCreateOpen(false);
    setActionKind(kind);
    setActionNotice(null);
    setError(null);
    if (kind === "block-command") {
      setActionDraft(
        selectedRows.length === 1 ? selectedRows[0].command_text : "",
      );
    } else if (kind === "block-directory") {
      setActionDraft(commonDirectory ?? "");
    } else {
      setActionDraft(
        selectedRows.length === 1
          ? firstCommandToken(selectedRows[0].command_text)
          : "",
      );
    }
  }

  /** How many of the loaded commands this draft would affect,
   * under the matching that action actually uses — substring for
   * block command, directory-boundary for block directory,
   * token-prefix for ignore. The current selection is counted too:
   * it is the example the user is looking at. */
  function actionPreview(kind: ActionKind, pattern: string) {
    if (!pattern) return { count: 0, example: null as string | null };
    const matched = rows.filter((c) =>
      kind === "block-command"
        ? c.command_text.includes(pattern)
        : kind === "block-directory"
          ? matchesDirectoryPattern(c.working_directory ?? "", pattern)
          : matchesTokenPrefix(c.command_text, pattern),
    );
    const other = matched.find((c) => !selectedIds.has(c.id));
    return { count: matched.length, example: other?.command_text ?? null };
  }

  /** Persist the block / ignore rule the panel drafts. Settings
   * are re-read first, so a pattern added elsewhere is not
   * overwritten and an already-listed pattern is reported instead
   * of duplicated. The selection is kept — the rule affects
   * future collection (block) or the list filter (ignore), not the
   * selected rows themselves. */
  async function confirmAction() {
    if (!actionKind) return;
    const value = actionDraft.trim();
    if (!value) return;
    setActionBusy(true);
    setError(null);
    try {
      const settings = await api.getCollectionSettings();
      if (actionKind === "block-command" || actionKind === "block-directory") {
        const isCommand = actionKind === "block-command";
        const existing = isCommand
          ? settings.exclude_commands
          : settings.exclude_directories;
        if (existing.includes(value)) {
          setActionNotice(`“${value}” is already in the blocklist.`);
          setActionKind(null);
          return;
        }
        await api.setCollectionExclusions(
          isCommand ? [...settings.exclude_commands, value] : settings.exclude_commands,
          isCommand ? settings.exclude_directories : [...settings.exclude_directories, value],
        );
        setActionNotice(
          `Added to the blocklist — future commands ${
            isCommand ? `containing “${value}”` : `under “${value}”`
          } won't be collected. Commands already captured are unchanged.`,
        );
        onChanged();
      } else {
        if (settings.ignore_commands.includes(value)) {
          setActionNotice(`“${value}” is already in the ignore list.`);
          setActionKind(null);
          return;
        }
        await api.setIgnorePatterns([...settings.ignore_commands, value]);
        setActionNotice(
          `Added to the ignore list — commands starting with “${value}” stay stored but are hidden from the normal Activity view. Use “Show ignored” in Activity to see them again.`,
        );
        await refreshIgnorePatterns();
        await load(0, false);
        onChanged();
      }
      setActionKind(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setActionBusy(false);
    }
  }

  /** Create the session and link the selection to it. The selection
   * is cleared ONLY on success — on failure it is preserved so the
   * user can retry without re-selecting. On success the new session
   * opens (via the App-level navigation prop). */
  async function confirmCreate() {
    const title = createTitle.trim();
    if (title === "") return;
    // L12: synchronous guard — a second invocation while creation
    // is in flight returns without submitting another request.
    if (createInFlightRef.current) return;
    createInFlightRef.current = true;
    const ids = [...selectedIds];
    setCreateBusy(true);
    setError(null);
    try {
      const session = await api.createSessionWithCommands(
        title,
        createDescription.trim() === "" ? null : createDescription.trim(),
        ids,
      );
      // M4: remove only the linked ids — commands selected while
      // the request was in flight stay selected.
      setSelectedIds((prev) => {
        const next = new Set(prev);
        ids.forEach((id) => next.delete(id));
        return next;
      });
      setCreateOpen(false);
      onOpenSession(session.id);
    } catch (e) {
      // Keep the selection and the panel open: the failure is shown
      // above and the user can retry or fix the title.
      setError(String(e));
    } finally {
      createInFlightRef.current = false;
      setCreateBusy(false);
    }
  }

  /** Persist the link. The selection is cleared ONLY on success —
   * on failure it is preserved so the user can retry without
   * re-selecting. */
  async function confirmLink() {
    const target = linkCandidates.find((c) => c.id === linkTargetId);
    if (!linkKind || !target) return;
    const ids = [...selectedIds];
    setLinkBusy(true);
    setError(null);
    try {
      const created =
        linkKind === "entry"
          ? await api.linkCommandsToEntry(target.id, ids)
          : await api.linkCommandsToSession(target.id, ids);
      const already = ids.length - created;
      setLinkNotice(
        `Linked ${ids.length} ${ids.length === 1 ? "command" : "commands"} to “${target.title}”${
          already > 0
            ? ` (${already} ${already === 1 ? "was" : "were"} already linked)`
            : ""
        }.`,
      );
      // M4: remove only the linked ids — commands selected while
      // the request was in flight stay selected. The rows are
      // unchanged by a link, so the shift-click anchor stays too.
      setSelectedIds((prev) => {
        const next = new Set(prev);
        ids.forEach((id) => next.delete(id));
        return next;
      });
      setLinkKind(null);
    } catch (e) {
      // Keep the selection and the panel open: the failure is shown
      // above and the user can retry or pick another target.
      setError(String(e));
    } finally {
      setLinkBusy(false);
    }
  }

  if (selectedId) {
    return (
      <CommandDetail
        commandId={selectedId}
        devicesById={devicesById}
        onBack={() => {
          setSelectedId(null);
        }}
        onDeleted={() => {
          setSelectedId(null);
          load(0, false);
          onChanged();
        }}
      />
    );
  }

  const selectedCount = selectedIds.size;
  const allSelected = rows.length > 0 && selectedCount === rows.length;
  const linkTarget = linkCandidates.find((c) => c.id === linkTargetId) ?? null;
  const linkQuery = linkSearch.trim().toLowerCase();
  const filteredCandidates =
    linkQuery === ""
      ? linkCandidates
      : linkCandidates.filter((c) => c.title.toLowerCase().includes(linkQuery));

  return (
    <div>
      <div className="page-header">
        <h2>Activity</h2>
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
      {drainError && !error && (
        <div className="error-box">
          <p>
            Background drain failed: {drainError} Queued commands are kept for the next
            attempt — nothing was lost.
          </p>
        </div>
      )}
      {(() => {
        // The latest drain report: the manual one right after a
        // manual Refresh, otherwise the background one from App. An
        // all-zero background report (nothing drained) stays hidden
        // so the line does not repeat every 30 seconds.
        const report = drainInfo ?? drainReport ?? null;
        const noteworthy =
          report !== null &&
          (report.ingested > 0 ||
            report.duplicates > 0 ||
            report.invalid > 0 ||
            report.dropped_overflow > 0 ||
            report.remaining > 0);
        if (!noteworthy || report === null) return null;
        return (
          <p className="status-line">
            Drained: {report.ingested} new
            {report.duplicates > 0 && `, ${report.duplicates} duplicates skipped`}
            {report.invalid > 0 && `, ${report.invalid} invalid lines skipped`}
            {report.dropped_overflow > 0 &&
              `, ${report.dropped_overflow} dropped (queue was over its cap)`}
            {report.remaining > 0 && `, ${report.remaining} still queued`}.
          </p>
        );
      })()}

      {linkNotice && <p className="status-line">{linkNotice}</p>}
      {actionNotice && <p className="status-line">{actionNotice}</p>}

      <div className="filter-bar">
        <input
          type="search"
          className="search-input"
          placeholder="Search commands or directories…"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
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
        <button
          type="button"
          className={`filter-toggle${filters.important_only ? " is-active" : ""}`}
          aria-pressed={filters.important_only ?? false}
          onClick={() =>
            setFilters((f) => ({
              ...f,
              important_only: f.important_only ? null : true,
            }))
          }
          title="Show only starred commands"
        >
          ★ Important
        </button>
        <button
          type="button"
          className={`filter-toggle${filters.include_ignored ? " is-active" : ""}`}
          aria-pressed={filters.include_ignored ?? false}
          onClick={() =>
            setFilters((f) => ({
              ...f,
              include_ignored: f.include_ignored ? null : true,
            }))
          }
          title="Show commands hidden by the Ignore list"
        >
          Show ignored
        </button>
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
        <>
          {ignorePatterns.length > 0 && !filters.include_ignored && (
            <p className="status-line">
              Ignore patterns are active — matching commands are hidden from
              this list, not deleted.{" "}
              <button
                type="button"
                className="btn btn-small"
                onClick={() => setFilters((f) => ({ ...f, include_ignored: true }))}
              >
                Show ignored
              </button>
            </p>
          )}
          <EmptyState
            title="No commands captured yet"
            body="Enable collection in Settings, install a shell integration, and run a command in your terminal. Captured commands appear here — nothing is turned into a journal entry automatically."
          />
        </>
      ) : (
        <>
          <div className="list-toolbar">
            <button
              type="button"
              className="btn btn-small"
              onClick={allSelected ? clearSelection : selectAll}
              disabled={busy}
            >
              {allSelected ? "Deselect all" : "Select all"}
            </button>
            <span className="toolbar-count">
              {selectedCount > 0
                ? `${selectedCount} of ${rows.length} selected`
                : `${rows.length} ${rows.length === 1 ? "command" : "commands"}`}
            </span>
            {selectedCount > 0 && (
              <>
                <button
                  type="button"
                  className="btn btn-small"
                  onClick={clearSelection}
                >
                  Clear
                </button>
                <button
                  type="button"
                  className="btn btn-small btn-danger"
                  onClick={deleteSelected}
                  disabled={busy}
                >
                  Delete selected
                </button>
                <button
                  type="button"
                  className="btn btn-small"
                  onClick={() => openLinkPanel("entry")}
                  disabled={busy}
                >
                  Link to entry…
                </button>
                <button
                  type="button"
                  className="btn btn-small"
                  onClick={() => openLinkPanel("session")}
                  disabled={busy}
                >
                  Link to session…
                </button>
                <button
                  type="button"
                  className="btn btn-small"
                  onClick={openCreatePanel}
                  disabled={busy}
                >
                  Create session…
                </button>
                <button
                  type="button"
                  className="btn btn-small"
                  onClick={() => openActionPanel("block-command")}
                  disabled={busy}
                >
                  Block command…
                </button>
                <button
                  type="button"
                  className="btn btn-small"
                  onClick={() => openActionPanel("block-directory")}
                  disabled={busy || commonDirectory === null}
                  title={
                    commonDirectory === null
                      ? "Directory blocking needs all selected commands to share one working directory"
                      : undefined
                  }
                >
                  Block directory…
                </button>
                <button
                  type="button"
                  className="btn btn-small"
                  onClick={() => openActionPanel("ignore-command")}
                  disabled={busy}
                >
                  Ignore command…
                </button>
                {hasMore && (
                  <span className="field-hint">
                    Only loaded commands are selected — Show more loads the rest.
                  </span>
                )}
              </>
            )}
          </div>

          {linkKind && selectedCount > 0 && (
            <section className="lifecycle-panel" aria-label="Link selected commands">
              <h3>
                {linkKind === "entry"
                  ? `Link ${selectedCount} ${selectedCount === 1 ? "command" : "commands"} to a journal entry`
                  : `Link ${selectedCount} ${selectedCount === 1 ? "command" : "commands"} directly to an experiment session`}
              </h3>
              <p className="field-hint">
                {linkKind === "entry"
                  ? "The commands link to the entry only — they are not linked to the entry's session."
                  : "This is a direct session link — the commands are not linked to any journal entry."}
              </p>
              {linkLoading ? (
                <p className="field-hint">Loading…</p>
              ) : linkLoadError ? (
                <p className="field-hint">
                  Couldn't load{" "}
                  {linkKind === "entry" ? "journal entries" : "experiment sessions"}:{" "}
                  {linkLoadError} Try closing and reopening this panel.
                </p>
              ) : linkCandidates.length === 0 ? (
                <p className="field-hint">
                  {linkKind === "entry"
                    ? "No journal entries yet — create one from the Journal tab first."
                    : "No experiment sessions yet — create one from the Experiments tab first."}
                </p>
              ) : (
                <>
                  <div className="qe-field">
                    <label htmlFor="link-search">Filter by title</label>
                    <input
                      id="link-search"
                      type="search"
                      value={linkSearch}
                      onChange={(e) => setLinkSearch(e.target.value)}
                      placeholder="Type to filter…"
                    />
                  </div>
                  <div className="qe-field">
                    <label htmlFor="link-target">
                      {linkKind === "entry" ? "Journal entry" : "Experiment session"}
                    </label>
                    <select
                      id="link-target"
                      value={linkTargetId}
                      onChange={(e) => setLinkTargetId(e.target.value)}
                    >
                      <option value="">Choose…</option>
                      {filteredCandidates.map((c) => (
                        <option key={c.id} value={c.id}>
                          {c.title} — {c.detail}
                        </option>
                      ))}
                    </select>
                  </div>
                  {linkTarget && (
                    <p>
                      Link {selectedCount} {selectedCount === 1 ? "command" : "commands"} to “
                      {linkTarget.title}”?
                    </p>
                  )}
                </>
              )}
              <div className="btn-row">
                {linkTarget && (
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => confirmLink()}
                    disabled={linkBusy || linkTargetId === ""}
                  >
                    {linkBusy
                      ? "Linking…"
                      : `Link ${selectedCount} ${selectedCount === 1 ? "command" : "commands"}`}
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-quiet"
                  onClick={() => setLinkKind(null)}
                  disabled={linkBusy}
                >
                  Cancel
                </button>
              </div>
            </section>
          )}

          {createOpen && selectedCount > 0 && (
            <section className="lifecycle-panel" aria-label="Create session from selected commands">
              <h3>
                Create session from {selectedCount}{" "}
                {selectedCount === 1 ? "command" : "commands"}
              </h3>
              <p className="field-hint">
                The new session starts in progress, and the commands link directly to it — no
                journal entry is created.
              </p>
              <div className="qe-field">
                <label htmlFor="create-title">Session title</label>
                <input
                  id="create-title"
                  className="title-input"
                  value={createTitle}
                  onChange={(e) => setCreateTitle(e.target.value)}
                  placeholder="e.g. Troubleshoot the flaky drain test"
                  autoFocus
                />
              </div>
              <div className="qe-field">
                <label htmlFor="create-description">Description (optional)</label>
                <textarea
                  id="create-description"
                  value={createDescription}
                  onChange={(e) => setCreateDescription(e.target.value)}
                  placeholder="What are you trying to accomplish?"
                  rows={3}
                />
              </div>
              {createTitle.trim() !== "" && (
                <p>
                  Create session “{createTitle.trim()}” with {selectedCount}{" "}
                  {selectedCount === 1 ? "command" : "commands"}?
                </p>
              )}
              <div className="btn-row">
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => confirmCreate()}
                  disabled={createBusy || createTitle.trim() === ""}
                >
                  {createBusy ? "Creating…" : "Create session"}
                </button>
                <button
                  type="button"
                  className="btn btn-quiet"
                  onClick={() => setCreateOpen(false)}
                  disabled={createBusy}
                >
                  Cancel
                </button>
              </div>
            </section>
          )}

          {actionKind && selectedCount > 0 && (
            <section
              className="lifecycle-panel"
              aria-label={
                actionKind === "ignore-command"
                  ? "Ignore selected commands"
                  : "Block selected commands"
              }
            >
              <h3>
                {actionKind === "block-command"
                  ? `Block ${selectedCount} ${selectedCount === 1 ? "command" : "commands"} from future collection`
                  : actionKind === "block-directory"
                    ? `Block directory “${commonDirectory}” from future collection`
                    : `Ignore ${selectedCount} ${selectedCount === 1 ? "command" : "commands"}`}
              </h3>
              <p className="field-hint">
                {actionKind === "block-command"
                  ? "Blocked commands are never recorded. Substring matching: the pattern blocks any future command containing it. This never deletes commands already captured."
                  : actionKind === "block-directory"
                    ? "Blocked directories are never recorded: any future command run under this directory (or a subdirectory) is skipped. This never deletes commands already captured."
                    : "Ignored commands are still recorded, but hidden from the normal Activity view — use “Show ignored” to see them again. Token-prefix matching: “git fetch” hides “git fetch origin” but not “git pull” or “git fetch-all”."}
              </p>
              <div className="qe-field">
                <label htmlFor="action-draft">
                  {actionKind === "block-command"
                    ? "Block future commands containing"
                    : actionKind === "block-directory"
                      ? "Block future commands run under"
                      : "Ignore future commands starting with"}
                </label>
                <input
                  id="action-draft"
                  type="text"
                  value={actionDraft}
                  onChange={(e) => setActionDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void confirmAction();
                    }
                    if (e.key === "Escape") setActionKind(null);
                  }}
                />
              </div>
              {actionDraft.trim() && (
                <>
                  <p className="field-hint">
                    Would{" "}
                    {actionKind === "ignore-command" ? "hide" : "block"}{" "}
                    {actionPreview(actionKind, actionDraft.trim()).count} of{" "}
                    {rows.length} commands shown here
                    {actionPreview(actionKind, actionDraft.trim()).example
                      ? `, e.g. “${actionPreview(actionKind, actionDraft.trim()).example}”`
                      : ""}
                    {selectedCount > 1 &&
                      actionKind !== "block-directory" &&
                      " — the pattern applies to every command it matches, not just the selected ones."}
                  </p>
                  {actionPreview(actionKind, actionDraft.trim()).count >= 5 && (
                    <p className="warning-line">
                      Broad pattern — this would also{" "}
                      {actionKind === "ignore-command" ? "hide" : "block"}{" "}
                      {actionPreview(actionKind, actionDraft.trim()).count -
                        selectedCount}{" "}
                      other{" "}
                      {actionPreview(actionKind, actionDraft.trim()).count -
                            selectedCount ===
                          1
                        ? "command"
                        : "commands"}{" "}
                      shown here. Narrow it down if that is not what you want.
                    </p>
                  )}
                </>
              )}
              {actionKind === "block-directory" &&
                actionDraft.trim().split("/").filter(Boolean).length <= 2 && (
                  <p className="warning-line">
                    Broad directory — this excludes everything under “
                    {actionDraft.trim()}”.
                  </p>
                )}
              <div className="btn-row">
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => void confirmAction()}
                  disabled={actionBusy || !actionDraft.trim()}
                >
                  {actionBusy
                    ? "Saving…"
                    : actionKind === "ignore-command"
                      ? "Add to ignore list"
                      : "Add to blocklist"}
                </button>
                <button
                  type="button"
                  className="btn btn-quiet"
                  onClick={() => setActionKind(null)}
                  disabled={actionBusy}
                >
                  Cancel
                </button>
              </div>
            </section>
          )}

          {groups.map((group) => (
            <div key={group.key} className="activity-group">
              <h3>{group.label}</h3>
              <ul className="command-list">
                {group.rows.map(({ command: c, index }) => {
                  const selected = selectedIds.has(c.id);
                  const statusText =
                    c.status === "failed"
                      ? `✕${c.exit_code !== null ? ` ${c.exit_code}` : ""}`
                      : c.status === "success"
                        ? "✓"
                        : "?";
                  return (
                    <li
                      key={c.id}
                      className={`command-row${selected ? " is-selected" : ""}`}
                    >
                      <button
                        type="button"
                        className="row-checkbox"
                        role="checkbox"
                        aria-checked={selected}
                        aria-label={`Select command: ${c.command_text}`}
                        onClick={(e) => {
                          e.stopPropagation();
                          toggleSelect(index, e);
                        }}
                      >
                        <span aria-hidden="true">{selected ? "✓" : ""}</span>
                      </button>
                      <button
                        type="button"
                        className="row-star"
                        aria-pressed={c.important}
                        aria-label={c.important ? "Unstar this command" : "Star this command"}
                        title={
                          c.important
                            ? "Starred — click to unstar"
                            : "Click to star this command"
                        }
                        disabled={starBusyId === c.id}
                        onClick={(e) => {
                          e.stopPropagation();
                          void toggleStar(c);
                        }}
                      >
                        {c.important ? "★" : "☆"}
                      </button>
                      <button
                        type="button"
                        className="command-main"
                        onClick={() => setSelectedId(c.id)}
                        aria-label={`Show details for: ${c.command_text}`}
                      >
                        <span className="command-text">{c.command_text}</span>
                        {filters.include_ignored &&
                          commandMatchesIgnore(c.command_text, ignorePatterns) && (
                            <span className="command-ignored" title="Hidden from the normal Activity view by an ignore pattern">
                              Ignored
                            </span>
                          )}
                        <span className="command-time">{formatTime(c.occurred_at)}</span>
                        <span
                          className={`command-status${
                            c.status === "failed" ? " is-failed" : ""
                          }`}
                          title={
                            c.status === "failed"
                              ? `Failed${c.exit_code !== null ? ` (exit code ${c.exit_code})` : ""}`
                              : c.status === "success"
                                ? "Succeeded"
                                : "Outcome unknown"
                          }
                        >
                          {statusText}
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          ))}
          {hasMore && (
            <div className="page-footer">
              <button
                type="button"
                className="btn"
                onClick={() => void loadMore()}
                disabled={busy || loadingMore}
              >
                {loadingMore ? "Loading…" : "Show more"}
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
}
