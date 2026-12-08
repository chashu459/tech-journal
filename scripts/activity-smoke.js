// GUI smoke test for the compact Activity view (stubbed Tauri backend).
// Serves the production dist/ build via vite preview and drives it with
// Playwright. Run from the repo root: node /tmp/tj-shot/activity-smoke.js
const { chromium } = require("/home/hatch/workspace/tech-journal/node_modules/playwright-core");
const { spawn } = require("child_process");
const fs = require("fs");

const PORT = 4173;
const SHOTS = "/home/hatch/workspace/tech-journal/docs/screenshots-activity-compact";
fs.mkdirSync(SHOTS, { recursive: true });

let passed = 0;
let failed = 0;
const failures = [];
function check(name, ok, extra = "") {
  if (ok) {
    passed++;
    console.log(`  PASS ${name}`);
  } else {
    failed++;
    failures.push(name);
    console.log(`  FAIL ${name}${extra ? " — " + extra : ""}`);
  }
}

function isoMinutesAgo(min) {
  return new Date(Date.now() - min * 60_000).toISOString();
}
function isoDaysAgo(days, minOffset = 0) {
  return new Date(Date.now() - days * 86_400_000 - minOffset * 60_000).toISOString();
}

const LONG_CMD =
  "cargo test --manifest-path src-tauri/Cargo.toml --test command_activity -- --nocapture --test-threads=1 extra-arg-to-make-this-command-very-long-for-truncation-testing";

async function main() {
  const preview = spawn("npx", ["vite", "preview", "--port", String(PORT), "--strictPort"], {
    cwd: "/home/hatch/workspace/tech-journal",
    stdio: "ignore",
  });
  try {
    const browser = await chromium.launch({
      executablePath:
        "/home/hatch/.cache/ms-playwright/chromium-1243/chrome-linux64/chrome",
      headless: true,
    });
    const context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      // The detail copy button uses navigator.clipboard; grant it
      // so the smoke test can read the clipboard back and verify
      // the FULL command was copied, not the displayed text.
      permissions: ["clipboard-read", "clipboard-write"],
    });
    const page = await context.newPage();
    page.on("pageerror", (e) => console.log("  [pageerror]", String(e).slice(0, 200)));
    page.on("dialog", (d) => d.accept());
    // A second listener records every dialog (the first still
    // auto-accepts): the M8 checks assert a confirm did or did not
    // appear, by message.
    const dialogs = [];
    page.on("dialog", (d) => { dialogs.push(d.message()); });

    const SEED = [
      { id: "cmd-1", text: "git status", at: isoMinutesAgo(5) },
      { id: "cmd-2", text: "cargo test", at: isoMinutesAgo(12), shell: "bash", shell_version: "5.2.21", status: "failed", exit_code: 1, duration_ms: null, star: true },
      { id: "cmd-3", text: "npm run build", at: isoMinutesAgo(30), cwd: "/Users/chashu/tech-journal" },
      { id: "cmd-4", text: "Get-ChildItem", at: isoMinutesAgo(45), shell: "powershell", shell_version: "7.4", cwd: "C:\\Users\\chashu" },
      { id: "cmd-5", text: LONG_CMD, at: isoMinutesAgo(70) },
      { id: "cmd-6", text: "git log --oneline -5", at: isoDaysAgo(1, 10) },
      { id: "cmd-7", text: "ls -la /private/tmp", at: isoDaysAgo(1, 40), cwd: "/Users/chashu/secret-project", star: true },
      { id: "cmd-8", text: "cargo fmt --check", at: isoDaysAgo(1, 90), status: "failed", exit_code: 2 },
      { id: "cmd-9", text: "echo hello", at: isoDaysAgo(1, 130), shell: "bash", duration_ms: null },
      { id: "cmd-10", text: "git pull", at: isoDaysAgo(3, 5) },
      { id: "cmd-11", text: "vim notes.txt", at: isoDaysAgo(3, 50), cwd: "/Users/chashu/secret-project" },
      { id: "cmd-12", text: "python3 -m pytest", at: isoDaysAgo(3, 200), status: "unknown", exit_code: null },
    ];
    // Command-association fixtures: two entries (one in a session,
    // one standalone) and one session. Links live in entryLinks /
    // sessionLinks below, mirroring the 0009 junction tables.
    const STUB_DATA = {
      entries: [
        { id: "entry-1", device_id: "dev-mac", title: "Fix the iCloud junction", entry_type: "troubleshooting", description: "Move iCloud Photos to D: via a junction.", reason: null, procedure: null, outcome: null, recovery_instructions: null, commands: "mklink /J \"%USERPROFILE%\\Pictures\\iCloud Photos\" \"D:\\iCloud Photos\"", file_paths: null, session_id: "session-1", source: "manual", status: "published", occurred_at: isoDaysAgo(1), created_at: isoDaysAgo(1), updated_at: isoDaysAgo(1) },
        { id: "entry-2", device_id: null, title: "Investigate slow boot", entry_type: "system_change", description: null, reason: null, procedure: null, outcome: null, recovery_instructions: null, commands: null, file_paths: null, session_id: null, source: "manual", status: "published", occurred_at: isoDaysAgo(2), created_at: isoDaysAgo(2), updated_at: isoDaysAgo(2) },
        { id: "entry-3", device_id: null, title: "Tune the fan curve", entry_type: "configuration", description: null, reason: null, procedure: null, outcome: null, recovery_instructions: null, commands: null, file_paths: null, session_id: null, source: "manual", status: "published", occurred_at: isoDaysAgo(2), created_at: isoDaysAgo(2), updated_at: isoDaysAgo(2) },
        { id: "entry-4", device_id: null, title: "Draft: NAS rebuild notes", entry_type: "general_note", description: null, reason: null, procedure: null, outcome: null, recovery_instructions: null, commands: null, file_paths: null, session_id: null, source: "manual", status: "draft", occurred_at: isoDaysAgo(2), created_at: isoDaysAgo(2), updated_at: isoDaysAgo(2) },
      ],
      sessions: [
        { id: "session-1", device_id: "dev-mac", title: "Move iCloud Photos to D:", objective: "Free space on C:", description: "Move iCloud Photos to D: via a junction.", status: "in_progress", started_at: isoDaysAgo(1), completed_at: null, outcome: null, created_at: isoDaysAgo(1), updated_at: isoDaysAgo(1) },
        { id: "session-2", device_id: "dev-mac", title: "Rebuild the NAS", objective: null, description: "Rebuild the NAS after the drive failure.", status: "in_progress", started_at: isoDaysAgo(1), completed_at: null, outcome: null, created_at: isoDaysAgo(1), updated_at: isoDaysAgo(1) },
        // In progress WITH a carried-over outcome (reopened with a
        // revised outcome) — the M1 close check uses this session.
        { id: "session-3", device_id: "dev-mac", title: "Reopened drive recovery", objective: null, description: "Retry the recovery with a new drive.", status: "in_progress", started_at: isoDaysAgo(1), completed_at: null, outcome: "Retrying with a new drive", created_at: isoDaysAgo(1), updated_at: isoDaysAgo(1) },
      ],
    };
    await page.addInitScript((data) => {
      const seed = data.seed;
      const stub = data.stub;
      const C = seed.map((s) => ({
        id: s.id,
        device_id: "dev-mac",
        device_identifier: "test-mac",
        command_text: s.text,
        occurred_at: s.at,
        duration_ms: "duration_ms" in s ? s.duration_ms : 120,
        working_directory: s.cwd ?? "/Users/chashu/projects",
        shell: s.shell ?? "zsh",
        shell_version: s.shell_version ?? "5.9",
        exit_code: "exit_code" in s ? s.exit_code : 0,
        status: s.status ?? "success",
        terminal_session_id: "sess-1",
        source: "zsh-hook/1",
        important: !!s.star,
        created_at: s.at,
        updated_at: s.at,
      }));
      window.__tj = {
        commands: C,
        entries: stub.entries,
        sessions: stub.sessions,
        // Association state, mirroring the 0009 junction tables:
        // entry id -> command ids, session id -> command ids.
        entryLinks: {},
        sessionLinks: {},
        // Command groups (migration 0010): session id -> group
        // rows, group id -> set of command ids.
        groups: {},
        groupMembers: {},
        // When set, the next link call throws (failure injection).
        failNextLink: false,
        // When set, the next list call throws (M1 load-failure check).
        failNextList: false,
        // When set, that kind's list call takes ~600ms (M1 race check).
        slowEntryList: false,
        slowSessionList: false,
        // When set, the next create-session call throws (failure injection).
        failNextCreate: false,
        // One-shot slowness injection (ms) for the remediation checks:
        // the next list / detail / link / create call takes this long,
        // then the flag clears itself.
        slowNextListMs: 0,
        slowNextEntryDetailMs: 0,
        slowNextSessionDetailMs: 0,
        slowNextLinkMs: 0,
        slowNextCreateMs: 0,
        // When set, the next detail load throws (M9 refresh-failure check).
        failNextEntryDetail: false,
        failNextSessionDetail: false,
        // The last session patch submitted (M1 close check).
        lastSessionPatch: null,
        // Per-command invocation counts, so the test can tell what a
        // background drain reloaded (H5: the journal list must not
        // reload on the 30s drain tick).
        calls: {},
        settings: {
          enabled: true, paused: false,
          exclude_commands: ["SECRET"],
          exclude_directories: ["/private"],
          important_commands: ["terraform apply"],
          important_directories: ["/Users/chashu/infra"],
          ignore_commands: [],
        },
        queued: 2,
        integrations: [
          { shell: "zsh", label: "Zsh (macOS)", installed: true, installed_version: "1", bundled_version: "1", script_path: "/Users/chashu/Library/Application Support/TechJournal/config/shell/zsh-integration.zsh", rc_paths: ["/Users/chashu/.zshrc"], supported: true, support_note: null },
          { shell: "bash", label: "Bash (macOS)", installed: false, installed_version: null, bundled_version: "1", script_path: "/Users/chashu/Library/Application Support/TechJournal/config/shell/bash-integration.bash", rc_paths: ["/Users/chashu/.bash_profile"], supported: true, support_note: null },
          { shell: "powershell", label: "PowerShell (Windows)", installed: false, installed_version: null, bundled_version: "1", script_path: "/Users/chashu/Library/Application Support/TechJournal/config/shell/powershell-integration.ps1", rc_paths: ["/Users/chashu/Documents/PowerShell/Microsoft.PowerShell_profile.ps1"], supported: false, support_note: "PowerShell integration can only be installed on Windows" },
          { shell: "cmd", label: "Command Prompt (Windows)", installed: false, installed_version: null, bundled_version: "1", script_path: "", rc_paths: [], supported: false, support_note: "Command Prompt has no shell-hook mechanism; use PowerShell instead" },
        ],
      };
      const tj = window.__tj;
      // Related entries, by entry id (titles resolved from tj.entries
      // so the fixtures stay the single source of truth).
      const RELATED = {
        "entry-1": ["entry-2"],
        "entry-2": ["entry-1", "entry-3", "entry-4"],
        "entry-3": ["entry-1"],
        "entry-4": [],
      };
      function slowNext(flag) {
        if (!tj[flag]) return Promise.resolve();
        const ms = tj[flag];
        tj[flag] = 0;
        return new Promise((r) => setTimeout(r, ms));
      }
      // Token-prefix matching for the Ignore list — a small mirror of
      // the Rust matcher (db.rs) and src/lib/commandTokens.ts, so the
      // stubbed list filters like the real backend does. The stub
      // implements the rule, so these checks verify the frontend
      // wiring (toggle, badge, Settings/detail flows); the Rust
      // tests verify the real matching semantics.
      function tokenize(text) {
        const tokens = [];
        let current = "";
        let inToken = false;
        let quote = null;
        for (const ch of text) {
          if (quote !== null) {
            if (ch === quote) quote = null;
            else current += ch;
          } else if (ch === "'" || ch === '"') {
            quote = ch;
            inToken = true;
          } else if (/\s/.test(ch)) {
            if (inToken) { tokens.push(current); current = ""; inToken = false; }
          } else {
            current += ch;
            inToken = true;
          }
        }
        if (inToken) tokens.push(current);
        return tokens;
      }
      function matchesTokenPrefix(commandText, pattern) {
        const p = tokenize(pattern);
        if (p.length === 0) return false;
        const c = tokenize(commandText);
        return p.length <= c.length && p.every((t, i) => c[i] === t);
      }
      function filterCommands(filters) {
        let rows = tj.commands.slice().sort((a, b) => (a.occurred_at < b.occurred_at ? 1 : -1));
        if (filters.device_id) rows = rows.filter((c) => c.device_id === filters.device_id);
        if (filters.shell) rows = rows.filter((c) => c.shell === filters.shell);
        if (filters.status) rows = rows.filter((c) => c.status === filters.status);
        if (filters.important_only) rows = rows.filter((c) => c.important);
        if (!filters.include_ignored && (tj.settings.ignore_commands || []).length) {
          rows = rows.filter((c) => !tj.settings.ignore_commands.some((p) => matchesTokenPrefix(c.command_text, p)));
        }
        if (filters.query) {
          const q = filters.query.toLowerCase();
          rows = rows.filter(
            (c) => c.command_text.toLowerCase().includes(q) ||
              (c.working_directory || "").toLowerCase().includes(q),
          );
        }
        const offset = filters.offset || 0;
        const limit = filters.limit || 500;
        return rows.slice(offset, offset + limit);
      }
      window.__TAURI_INTERNALS__ = {
        invoke: async (cmd, args = {}) => {
          tj.calls[cmd] = (tj.calls[cmd] || 0) + 1;
          switch (cmd) {
            case "app_info": return { name: "TechJournal", version: "0.1.0", data_dir: "/Users/chashu/Library/Application Support/TechJournal", database_path: "/Users/chashu/Library/Application Support/TechJournal/database/techjournal.db", platform: "macos" };
            case "list_devices": return [{ id: "dev-mac", nickname: "MacBook Pro", platform: "macos", os_version: null, hardware_info: null, device_identifier: "test-mac", first_observed_at: null, last_observed_at: null, status: "active" }];
            case "list_journal_entries": {
              if (tj.failNextList) { tj.failNextList = false; throw new Error("list failed (injected failure)"); }
              if (tj.slowEntryList) await new Promise((r) => setTimeout(r, 600));
              return tj.entries;
            }
            case "list_experiment_sessions": {
              if (tj.failNextList) { tj.failNextList = false; throw new Error("list failed (injected failure)"); }
              if (tj.slowSessionList) await new Promise((r) => setTimeout(r, 600));
              return tj.sessions;
            }
            case "list_tags": return [];
            case "tags_for_entry": return [];
            case "get_journal_entry_detail": {
              if (tj.failNextEntryDetail) { tj.failNextEntryDetail = false; throw new Error("entry detail failed (injected failure)"); }
              await slowNext("slowNextEntryDetailMs");
              const e = tj.entries.find((x) => x.id === args.id);
              if (!e) return null;
              const cmds = [...(tj.entryLinks[e.id] || [])]
                .map((id) => tj.commands.find((c) => c.id === id))
                .filter(Boolean)
                .sort((a, b) => (a.occurred_at < b.occurred_at ? -1 : 1));
              return { entry: e, tags: [], session: tj.sessions.find((s) => s.id === e.session_id) || null, attachments: [], related: (RELATED[e.id] || []).map((id) => { const t = tj.entries.find((x) => x.id === id); return t ? { entry_id: t.id, title: t.title, relationship_type: "references", direction: "to" } : null; }).filter(Boolean), commands: cmds };
            }
            case "get_experiment_session_detail": {
              if (tj.failNextSessionDetail) { tj.failNextSessionDetail = false; throw new Error("session detail failed (injected failure)"); }
              await slowNext("slowNextSessionDetailMs");
              const s = tj.sessions.find((x) => x.id === args.id);
              if (!s) return null;
              const entries = tj.entries.filter((e) => e.session_id === s.id);
              const byId = new Map();
              for (const id of tj.sessionLinks[s.id] || []) {
                const c = tj.commands.find((x) => x.id === id);
                if (c) byId.set(id, { command: c, direct: true, via_entries: [], group_id: null });
              }
              for (const e of entries) {
                for (const id of tj.entryLinks[e.id] || []) {
                  const c = tj.commands.find((x) => x.id === id);
                  if (!c) continue;
                  const row = byId.get(id) || { command: c, direct: false, via_entries: [], group_id: null };
                  row.via_entries.push({ entry_id: e.id, title: e.title });
                  byId.set(id, row);
                }
              }
              // Group membership (migration 0010): one group per
              // command per session, from tj.groupMembers.
              for (const row of byId.values()) {
                for (const [gid, members] of Object.entries(tj.groupMembers)) {
                  if (members.has(row.command.id)) {
                    const g = (tj.groups[s.id] || []).find((x) => x.id === gid);
                    if (g) row.group_id = gid;
                  }
                }
              }
              const commands = [...byId.values()].sort((a, b) =>
                (a.command.occurred_at < b.command.occurred_at ? -1 : 1));
              return { session: s, entries, entry_count: entries.length, commands, groups: tj.groups[s.id] || [] };
            }
            case "link_commands_to_entry":
            case "link_commands_to_session": {
              if (tj.failNextLink) { tj.failNextLink = false; throw new Error("link failed (injected failure)"); }
              await slowNext("slowNextLinkMs");
              const isEntry = cmd === "link_commands_to_entry";
              const targetId = isEntry ? args.entryId : args.sessionId;
              const store = isEntry ? tj.entryLinks : tj.sessionLinks;
              const exists = isEntry
                ? tj.entries.some((e) => e.id === targetId)
                : tj.sessions.some((e) => e.id === targetId);
              if (!exists) throw new Error("not found: " + targetId);
              for (const id of args.commandIds) {
                if (!tj.commands.some((c) => c.id === id)) throw new Error("invalid input: unknown command: " + id);
              }
              const set = (store[targetId] = store[targetId] || new Set());
              let created = 0;
              for (const id of args.commandIds) { if (!set.has(id)) { set.add(id); created++; } }
              return created;
            }
            case "unlink_command_from_entry": {
              const set = tj.entryLinks[args.entryId];
              if (!set || !set.has(args.commandId)) return false;
              set.delete(args.commandId);
              return true;
            }
            case "unlink_command_from_session": {
              const set = tj.sessionLinks[args.sessionId];
              if (!set || !set.has(args.commandId)) return false;
              set.delete(args.commandId);
              return true;
            }
            // Command groups (migration 0010): session-scoped
            // groups, one group per command per session.
            case "create_command_group": {
              const title = (args.title || "").trim();
              if (!title) throw new Error("invalid input: group title must not be empty");
              if (!tj.sessions.some((s) => s.id === args.sessionId)) throw new Error("not found: " + args.sessionId);
              const now = new Date().toISOString();
              const g = { id: "group-" + Date.now() + "-" + Math.floor(Math.random() * 1000), session_id: args.sessionId, title, description: args.description ?? null, created_at: now, updated_at: now };
              (tj.groups[args.sessionId] = tj.groups[args.sessionId] || []).push(g);
              tj.groupMembers[g.id] = new Set();
              return g;
            }
            case "update_command_group": {
              const title = (args.title || "").trim();
              if (!title) throw new Error("invalid input: group title must not be empty");
              for (const list of Object.values(tj.groups)) {
                const g = list.find((x) => x.id === args.groupId);
                if (g) {
                  g.title = title;
                  g.description = args.description ?? null;
                  g.updated_at = new Date().toISOString();
                  return g;
                }
              }
              throw new Error("not found: " + args.groupId);
            }
            case "delete_command_group": {
              for (const [sid, list] of Object.entries(tj.groups)) {
                const i = list.findIndex((x) => x.id === args.groupId);
                if (i >= 0) {
                  list.splice(i, 1);
                  delete tj.groupMembers[args.groupId];
                  return true;
                }
              }
              return false;
            }
            case "assign_commands_to_group": {
              const group = Object.values(tj.groups).flat().find((x) => x.id === args.groupId);
              if (!group) throw new Error("not found: " + args.groupId);
              for (const id of args.commandIds) {
                if (!tj.commands.some((c) => c.id === id)) throw new Error("invalid input: unknown command: " + id);
              }
              // Move semantics: drop the command from any other
              // group of this session first.
              const sessionGroups = tj.groups[group.session_id] || [];
              let placed = 0;
              for (const id of new Set(args.commandIds)) {
                for (const g of sessionGroups) {
                  if (g.id !== args.groupId) tj.groupMembers[g.id]?.delete(id);
                }
                const set = (tj.groupMembers[args.groupId] = tj.groupMembers[args.groupId] || new Set());
                if (!set.has(id)) { set.add(id); placed++; }
              }
              return placed;
            }
            case "remove_commands_from_group": {
              const set = tj.groupMembers[args.groupId];
              if (!set) throw new Error("not found: " + args.groupId);
              let removed = 0;
              for (const id of args.commandIds) { if (set.delete(id)) removed++; }
              return removed;
            }
            case "create_session_with_commands": {
              if (tj.failNextCreate) { tj.failNextCreate = false; throw new Error("create failed (injected failure)"); }
              await slowNext("slowNextCreateMs");
              const title = (args.title || "").trim();
              if (!title) throw new Error("invalid input: session title must not be empty");
              if (!args.commandIds || args.commandIds.length === 0) throw new Error("invalid input: at least one command is required");
              for (const id of args.commandIds) {
                if (!tj.commands.some((c) => c.id === id)) throw new Error("invalid input: unknown command: " + id);
              }
              const now = new Date().toISOString();
              const s = { id: "session-created-" + (tj.sessions.length + 1), device_id: null, title, objective: null, description: args.description ?? null, status: "in_progress", started_at: now, completed_at: null, outcome: null, created_at: now, updated_at: now };
              tj.sessions.push(s);
              const set = (tj.sessionLinks[s.id] = tj.sessionLinks[s.id] || new Set());
              for (const id of new Set(args.commandIds)) set.add(id);
              return s;
            }
            // Immediate start (migration 0011): the stub has no
            // registered current device, so starts are device-less
            // — mirroring the real no-device path, including its
            // dedup: a second start returns the active session
            // this case created instead of duplicating it.
            case "start_session": {
              const existing = tj.sessions.find((s) => (tj.startedIds || []).includes(s.id) && s.status === "in_progress");
              if (existing) return { session: { ...existing }, created: false };
              const now = new Date().toISOString();
              const title = (args.title || "").trim() || "Untitled session";
              const s = { id: "session-started-" + (tj.sessions.length + 1), device_id: null, title, objective: null, description: null, status: "in_progress", started_at: now, completed_at: null, outcome: null, created_at: now, updated_at: now };
              tj.sessions.push(s);
              (tj.startedIds = tj.startedIds || []).push(s.id);
              return { session: { ...s }, created: true };
            }
            case "device_entry_counts": return [];
            case "session_entry_counts": return [];
            case "get_collection_settings": return { ...tj.settings };
            case "set_collection_enabled": tj.settings.enabled = args.enabled; return { ...tj.settings };
            case "set_collection_paused": tj.settings.paused = args.paused; return { ...tj.settings };
            case "set_collection_exclusions":
              tj.settings.exclude_commands = args.excludeCommands;
              tj.settings.exclude_directories = args.excludeDirectories;
              return { ...tj.settings };
            case "set_important_patterns":
              tj.settings.important_commands = args.importantCommands;
              tj.settings.important_directories = args.importantDirectories;
              return { ...tj.settings };
            case "set_ignore_patterns":
              tj.settings.ignore_commands = args.ignoreCommands;
              return { ...tj.settings };
            case "set_command_activity_important": {
              const row = tj.commands.find((c) => c.id === args.id);
              if (!row) return false;
              row.important = args.important;
              return true;
            }
            case "queued_command_count": return tj.queued;
            case "drain_command_queue":
              tj.queued = 0;
              return { ingested: 0, duplicates: 0, invalid: 0, dropped_overflow: 0, remaining: 0 };
            case "create_journal_entry": {
              const now = new Date().toISOString();
              const input = args.input || {};
              const e = { id: "entry-" + (tj.entries.length + 1), device_id: input.device_id ?? null, title: input.title ?? "", entry_type: input.entry_type ?? "general_note", description: input.description ?? null, reason: input.reason ?? null, procedure: input.procedure ?? null, outcome: input.outcome ?? null, recovery_instructions: input.recovery_instructions ?? null, commands: input.commands ?? null, file_paths: input.file_paths ?? null, session_id: input.session_id ?? null, source: "manual", status: input.status ?? "draft", occurred_at: input.occurred_at ?? now, created_at: now, updated_at: now };
              tj.entries.push(e);
              return { ...e };
            }
            case "update_journal_entry": {
              const e = tj.entries.find((x) => x.id === args.id);
              if (!e) throw new Error("not found: " + args.id);
              const p = args.patch || {};
              for (const k of ["title", "entry_type", "description", "reason", "procedure", "outcome", "recovery_instructions", "commands", "file_paths", "status", "occurred_at", "device_id", "session_id"]) {
                if (p[k] !== undefined) e[k] = p[k];
              }
              if (p.clear_device_id) e.device_id = null;
              if (p.clear_session_id) e.session_id = null;
              e.updated_at = new Date().toISOString();
              return { ...e };
            }
            case "update_experiment_session": {
              const s = tj.sessions.find((x) => x.id === args.id);
              if (!s) throw new Error("not found: " + args.id);
              tj.lastSessionPatch = args.patch;
              const p = args.patch || {};
              if (p.title !== undefined) s.title = p.title;
              if (p.description !== undefined) s.description = p.description;
              if (p.device_id !== undefined) s.device_id = p.device_id;
              if (p.clear_device_id) s.device_id = null;
              if (p.status !== undefined) {
                const wasTerminal = s.status !== "in_progress";
                const isTerminal = p.status !== "in_progress";
                s.status = p.status;
                if (isTerminal && !wasTerminal) s.completed_at = new Date().toISOString();
                if (!isTerminal) s.completed_at = null;
              }
              if (p.clear_outcome) s.outcome = null;
              else if (p.outcome !== undefined) s.outcome = p.outcome;
              s.updated_at = new Date().toISOString();
              return { ...s };
            }
            case "link_entry_to_session": {
              const e = tj.entries.find((x) => x.id === args.entryId);
              if (!e) throw new Error("not found: " + args.entryId);
              e.session_id = args.sessionId;
              e.updated_at = new Date().toISOString();
              return { ...e };
            }
            case "unlink_entry_from_session": {
              const e = tj.entries.find((x) => x.id === args.entryId);
              if (!e) throw new Error("not found: " + args.entryId);
              e.session_id = null;
              e.updated_at = new Date().toISOString();
              return { ...e };
            }
            case "list_command_activity": {
              await slowNext("slowNextListMs");
              return filterCommands(args.filters || {});
            }
            case "get_command_activity":
              return tj.commands.find((c) => c.id === args.id) || null;
            case "delete_command_activity":
              tj.commands = tj.commands.filter((c) => c.id !== args.id);
              return true;
            case "delete_command_activity_bulk": {
              const before = tj.commands.length;
              const ids = new Set(args.ids);
              tj.commands = tj.commands.filter((c) => !ids.has(c.id));
              return before - tj.commands.length;
            }
            case "clear_command_activity": { const n = tj.commands.length; tj.commands = []; return n; }
            // --- backup & restore (stubbed: no real files involved)
            // slowNextPickMs holds the "dialog" open so the picking
            // phase is observable; cancelNextPick makes the next
            // pick return null once, like a user cancelling it.
            case "pick_backup_destination": {
              await slowNext("slowNextPickMs");
              if (tj.cancelNextPick) { tj.cancelNextPick = false; return null; }
              return "/Users/chashu/backups/techjournal-backup-2026-12-06.tjbackup";
            }
            case "create_backup": return { path: args.destination, created_at: "2026-12-06T10:00:00Z", schema_version: 9, database_size_bytes: 123456, attachment_count: 2, attachment_bytes: 7890, queue_included: true, orphaned_attachment_files: 0, total_size_bytes: 131346 };
            case "pick_backup_file": {
              await slowNext("slowNextPickMs");
              if (tj.cancelNextPick) { tj.cancelNextPick = false; return null; }
              return "/Users/chashu/backups/techjournal-backup-2026-12-06.tjbackup";
            }
            case "inspect_backup": return { format_version: 1, app_version: "0.1.0", schema_version: 9, created_at: "2026-12-06T10:00:00Z", database_size_bytes: 123456, attachment_count: 2, attachment_bytes: 7890, queue_included: true, queue_size_bytes: 120, total_size_bytes: 131346, record_counts: { journal_entries: 4, experiment_sessions: 3, command_activity: 110 }, file_size_bytes: 132000, schema_compatible: true, compatibility_note: null, staged_database_ok: true };
            case "restore_backup": tj.restored = true; return { schema_version: 9, migrated_from: null, restored_from_created_at: "2026-12-06T10:00:00Z", attachment_count: 2, record_counts: { journal_entries: 4 }, pre_restore_backup_path: "/Users/chashu/Library/Application Support/TechJournal/backups/pre-restore-backup.tjbackup", warnings: [] };
            case "list_journal_entries_filtered": return tj.entries;
            case "list_shell_integrations": return tj.integrations;
            case "install_shell_integration": return tj.integrations.find((i) => i.shell === args.shell);
            case "uninstall_shell_integration": return tj.integrations.find((i) => i.shell === args.shell);
            default: throw new Error("unstubbed command: " + cmd);
          }
        },
      };
    }, { seed: SEED, stub: STUB_DATA });

    // Wait for vite preview to answer.
    for (let i = 0; i < 30; i++) {
      try {
        await page.goto(`http://localhost:${PORT}/`, { waitUntil: "domcontentloaded", timeout: 2000 });
        break;
      } catch {
        await new Promise((r) => setTimeout(r, 500));
      }
    }

    // --- H5: the 30s background drain must not reload the journal list.
    // (Checked first, while the Journal tab is still the mounted one:
    // the drain tick fires ~30s after App mounts, so wait it out and
    // compare invocation counts. The tick must still refresh the
    // collection data, proving it actually fired.)
    await page.waitForFunction(
      () => (window.__tj.calls.list_journal_entries_filtered || 0) >= 1,
      { timeout: 10000 },
    );
    const callsBefore = await page.evaluate(() => ({ ...window.__tj.calls }));
    await page.waitForTimeout(32000);
    const callsAfter = await page.evaluate(() => ({ ...window.__tj.calls }));
    check(
      "background drain does not reload the journal list",
      (callsAfter.list_journal_entries_filtered || 0) ===
        (callsBefore.list_journal_entries_filtered || 0),
      `before ${JSON.stringify(callsBefore)} after ${JSON.stringify(callsAfter)}`,
    );
    check(
      "background drain still refreshes collection data",
      (callsAfter.get_collection_settings || 0) >
        (callsBefore.get_collection_settings || 0),
      `before ${JSON.stringify(callsBefore)} after ${JSON.stringify(callsAfter)}`,
    );

    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 10000 });

    const rowCount = await page.locator(".command-row").count();
    check("activity shows 12 commands", rowCount === 12, `got ${rowCount}`);

    const headings = await page.locator(".activity-group > h3").allTextContents();
    check("group headings Today/Yesterday/date", headings.includes("Today") && headings.includes("Yesterday") && headings.some((h) => /\w+ \d+, \d{4}/.test(h)), headings.join("|"));

    const rowH = await page.locator(".command-row").first().boundingBox().then((b) => b.height);
    check("rows are compact (<= 40px)", rowH <= 40, `height ${rowH}`);

    const visibleRows = await page.evaluate(() => {
      const rows = [...document.querySelectorAll(".command-row")];
      return rows.filter((r) => {
        const b = r.getBoundingClientRect();
        return b.top >= 0 && b.bottom <= window.innerHeight;
      }).length;
    });
    check("many rows fit on screen (>= 10 visible)", visibleRows >= 10, `${visibleRows} visible`);

    const trunc = await page.evaluate(() => {
      const rows = [...document.querySelectorAll(".command-row")];
      const longRow = rows.find((r) => r.textContent.includes("nocapture"));
      if (!longRow) return { found: false };
      const text = longRow.querySelector(".command-text");
      const list = longRow.closest(".command-list");
      const rowH = longRow.getBoundingClientRect().height;
      return {
        found: true,
        // The full text is in the DOM (nothing truncated away)…
        fullText: text.textContent.includes("extra-arg-to-make-this-command-very-long-for-truncation-testing"),
        // …and the row scrolls horizontally inside itself instead
        // of wrapping or growing: the row stays compact and the
        // metadata columns stay visible.
        scrollable: text.scrollWidth > text.clientWidth,
        noEllipsis: getComputedStyle(text).textOverflow !== "ellipsis",
        noWrap: getComputedStyle(text).whiteSpace === "nowrap",
        rowCompact: rowH <= 40,
        withinList: text.getBoundingClientRect().right <= list.getBoundingClientRect().right + 1,
        noPageHScroll: document.documentElement.scrollWidth <= window.innerWidth,
      };
    });
    check("long command scrolls horizontally, full text kept, row stays compact", trunc.found && trunc.fullText && trunc.scrollable && trunc.noEllipsis && trunc.noWrap && trunc.rowCompact && trunc.withinList && trunc.noPageHScroll, JSON.stringify(trunc));

    const failedStatus = await page.locator(".command-row", { hasText: "cargo test" }).locator(".command-status").first().textContent();
    check("failed row shows exit code", failedStatus.trim() === "✕ 1", JSON.stringify(failedStatus));
    await page.screenshot({ path: `${SHOTS}/activity-list.png` });

    // --- stars: row toggle markers, Important-only filter, row star
    const starCount = await page.locator(".row-star[aria-pressed=\"true\"]").count();
    check("starred rows show a pressed star toggle", starCount === 2, `got ${starCount}`);
    await page.getByRole("button", { name: "★ Important" }).click();
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 2, null, { timeout: 5000 });
    check("Important filter narrows to starred rows", true);
    await page.getByRole("button", { name: "★ Important" }).click();
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 12, null, { timeout: 5000 });
    check("Important filter off restores all rows", true);
    // Star from the row itself: clicking the star must not open the
    // detail view or change the selection.
    await page.locator(".command-row", { hasText: "git pull" }).locator(".row-star").click();
    await page.waitForFunction(() => document.querySelectorAll(".row-star[aria-pressed=\"true\"]").length === 3, null, { timeout: 5000 });
    check("row star toggle stars without opening the detail", (await page.locator(".detail h2").count()) === 0);
    const starCountAfter = await page.locator(".row-star[aria-pressed=\"true\"]").count();
    check("starred row shows pressed toggle after row star", starCountAfter === 3, `got ${starCountAfter}`);
    // Unstar it again from the row, back to 2.
    await page.locator(".command-row", { hasText: "git pull" }).locator(".row-star").click();
    await page.waitForFunction(() => document.querySelectorAll(".row-star[aria-pressed=\"true\"]").length === 2, null, { timeout: 5000 });
    check("row star toggle unstars", true);

    // --- selection: single, shift-range, select all, clear
    const boxes = page.locator(".row-checkbox");
    await boxes.nth(0).click();
    let toolbar = await page.locator(".toolbar-count").textContent();
    check("single select shows count", /1 of 12 selected/.test(toolbar), toolbar);
    await boxes.nth(2).click({ modifiers: ["Shift"] });
    toolbar = await page.locator(".toolbar-count").textContent();
    check("shift-click selects range of 3", /3 of 12 selected/.test(toolbar), toolbar);
    await page.locator(".list-toolbar").getByRole("button", { name: "Select all" }).click();
    toolbar = await page.locator(".toolbar-count").textContent();
    check("select all selects all loaded rows", /12 of 12 selected/.test(toolbar), toolbar);
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();
    toolbar = await page.locator(".toolbar-count").textContent();
    check("clear selection works", /12 commands/.test(toolbar), toolbar);

    // --- selection is preserved across detail open/close
    await boxes.nth(1).click();
    await page.locator(".command-main", { hasText: "cargo test" }).first().click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    check("detail shows command text", (await page.locator(".command-text-block").textContent()).includes("cargo test"));
    check("detail shows exit code 1", (await page.locator(".meta-table").textContent()).includes("exit code 1"));
    check("detail shows bash version", (await page.locator(".meta-table").textContent()).includes("bash 5.2.21"));
    check("detail shows duration not measured", (await page.locator(".meta-table").textContent()).includes("Not measured"));
    // Copy copies the COMPLETE command, not the displayed text.
    await page.getByRole("button", { name: "Copy full command" }).click();
    await page.getByRole("button", { name: "Copied ✓" }).waitFor({ timeout: 5000 });
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    check("copy retrieves the full command", copied === "cargo test", JSON.stringify(copied));
    // The long command copies in full too (its row scrolls, so the
    // visible text is only a window onto it).
    await page.getByRole("button", { name: "← Back to Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await page.locator(".command-main", { hasText: "nocapture" }).first().click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    await page.getByRole("button", { name: "Copy full command" }).click();
    await page.getByRole("button", { name: "Copied ✓" }).waitFor({ timeout: 5000 });
    const copiedLong = await page.evaluate(() => navigator.clipboard.readText());
    check("copy retrieves the full long command", copiedLong.includes("extra-arg-to-make-this-command-very-long-for-truncation-testing") && copiedLong.length > 100, `len ${copiedLong.length}`);
    await page.screenshot({ path: `${SHOTS}/activity-detail.png` });
    await page.getByRole("button", { name: "← Back to Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    toolbar = await page.locator(".toolbar-count").textContent();
    check("selection survives detail open/close", /1 of 12 selected/.test(toolbar), toolbar);
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();

    // --- filters scope selection: shell filter narrows, select-all only takes visible
    await page.locator('select[aria-label="Filter by shell"]').selectOption("bash");
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    let n = await page.locator(".command-row").count();
    check("shell filter narrows to bash rows", n === 2, `got ${n}`);
    await page.locator(".list-toolbar").getByRole("button", { name: "Select all" }).click();
    toolbar = await page.locator(".toolbar-count").textContent();
    check("select all under filter selects only visible", /2 of 2 selected/.test(toolbar), toolbar);
    await page.locator('select[aria-label="Filter by shell"]').selectOption("powershell");
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    toolbar = await page.locator(".toolbar-count").textContent();
    check("selection pruned when filter hides selected rows", /1 command/.test(toolbar), toolbar);
    await page.locator('select[aria-label="Filter by shell"]').selectOption("");
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });

    // --- search + selection (H2: the search box is debounced ~250ms)
    await page.locator('input[aria-label="Search commands"]').fill("git");
    await page.waitForTimeout(100);
    n = await page.locator(".command-row").count();
    check("search waits for the debounce before filtering", n === 12, `got ${n}`);
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 3, null, { timeout: 5000 });
    check("search narrows to git commands", true);
    // --- H2: a stale list response must not overwrite the newer one.
    // Clear the search (debounced back to 12 rows), select row 0,
    // then start a slow bash-filter load and immediately supersede
    // it with a fast all-rows load. The slow response must be
    // discarded: 12 rows and the selection survive.
    await page.locator('input[aria-label="Search commands"]').fill("");
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 12, null, { timeout: 5000 });
    await boxes.nth(0).click();
    await page.evaluate(() => { window.__tj.slowNextListMs = 600; });
    await page.locator('select[aria-label="Filter by shell"]').selectOption("bash");
    await page.locator('select[aria-label="Filter by shell"]').selectOption("");
    await page.waitForTimeout(900);
    n = await page.locator(".command-row").count();
    toolbar = await page.locator(".toolbar-count").textContent();
    check(
      "stale list response does not overwrite the newer filter result",
      n === 12 && /1 of 12 selected/.test(toolbar),
      `rows ${n}, toolbar ${toolbar}`,
    );
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();

    // --- H4: shift-click anchor resets when the rows are replaced.
    // Select row 0 (sets the anchor), then change the filter: the old
    // anchor must be gone, so shift-clicking the second bash row
    // toggles only that row (1 of 2), not a range from the old row 0
    // (which would be 2 of 2).
    await boxes.nth(0).click();
    await page.locator('select[aria-label="Filter by shell"]').selectOption("bash");
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await boxes.nth(1).click({ modifiers: ["Shift"] });
    toolbar = await page.locator(".toolbar-count").textContent();
    check("shift-click after filter change selects only that row", /1 of 2 selected/.test(toolbar), toolbar);
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();
    await page.locator('select[aria-label="Filter by shell"]').selectOption("");
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    // Same for a manual Refresh: select row 0, refresh (fresh load,
    // anchor reset), then shift-click row 2. Row 0 stays selected, so
    // the correct result is 2 of 12; a stale anchor would select the
    // range 0..2, i.e. 3 of 12.
    await boxes.nth(0).click();
    await page.getByRole("button", { name: "Refresh" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await boxes.nth(2).click({ modifiers: ["Shift"] });
    toolbar = await page.locator(".toolbar-count").textContent();
    check("shift-click after refresh does not span the old anchor", /2 of 12 selected/.test(toolbar), toolbar);
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();

    // --- bulk delete (confirm accepted by the dialog handler)
    // H4: the confirmation must name the commands being deleted.
    let deleteDialog = "";
    page.on("dialog", (d) => {
      deleteDialog = d.message();
    });
    await boxes.nth(0).click();
    await boxes.nth(1).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Delete selected" }).click();
    check(
      "delete confirmation names the selected commands",
      deleteDialog.includes("Delete 2 selected") &&
        deleteDialog.includes("git status") &&
        deleteDialog.includes("cargo test"),
      deleteDialog,
    );
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    n = await page.locator(".command-row").count();
    toolbar = await page.locator(".toolbar-count").textContent();
    check("bulk delete removes only selected", n === 10 && /10 commands/.test(toolbar), `rows ${n}, toolbar ${toolbar}`);

    // --- detail-view block (Part 1): the toolbar actions moved
    // into the command detail, where the target is unambiguous.
    // At this point 10 commands remain (cmd-1/cmd-2 bulk-deleted).
    // Open the npm row's detail: the block section is prefilled
    // with the full command text.
    await page.locator(".command-row", { hasText: "npm run build" }).locator(".command-main").click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    const blockDraft = await page.locator("#block-command-draft").inputValue();
    check("detail block prefilled with the command", blockDraft === "npm run build", JSON.stringify(blockDraft));
    const blockPreview = await page.locator("section", { hasText: "Block commands like this" }).locator(".field-hint", { hasText: "Would block" }).textContent();
    check("detail block preview shows exact match count", /Would block 1 of 10 commands/.test(blockPreview), blockPreview);
    await page.locator("section", { hasText: "Block commands like this" }).getByRole("button", { name: "Add to blocklist" }).click();
    await page.waitForFunction(
      () => document.querySelector(".status-line")?.textContent.includes("Added to the blocklist"),
      null, { timeout: 5000 },
    );
    const blockNote = await page.locator(".status-line").textContent();
    check("detail block save confirms, future-only", /Added to the blocklist/.test(blockNote) && /already captured are unchanged/.test(blockNote), blockNote);
    await page.getByRole("button", { name: "← Back to Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });

    // --- detail-view block: directory, prefilled from the command.
    await page.locator(".command-row", { hasText: "ls -la /private/tmp" }).locator(".command-main").click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    const dirDraft = await page.locator("#block-directory-draft").inputValue();
    check("detail directory prefilled with the command's directory", dirDraft === "/Users/chashu/secret-project", JSON.stringify(dirDraft));
    const dirPreview = await page.locator("section", { hasText: "Block this directory" }).locator(".field-hint", { hasText: "Would block" }).textContent();
    check("detail directory preview counts prefix matches", /Would block 2 of 10 commands/.test(dirPreview), dirPreview);
    await page.locator("section", { hasText: "Block this directory" }).getByRole("button", { name: "Add to blocklist" }).click();
    await page.waitForFunction(
      () => document.querySelector(".status-line")?.textContent.includes("Added to the blocklist"),
      null, { timeout: 5000 },
    );
    check("detail directory block confirms", true);
    await page.getByRole("button", { name: "← Back to Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });

    // --- detail-view block: a custom pattern with no matches.
    await page.locator(".command-row", { hasText: "npm run build" }).locator(".command-main").click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    await page.locator("#block-command-draft").fill("zzzz-no-match");
    const noMatchPreview = await page.locator("section", { hasText: "Block commands like this" }).locator(".field-hint", { hasText: "Would block" }).textContent();
    check("detail block preview with no matches", /Would block 0 of 10 commands/.test(noMatchPreview), noMatchPreview);
    await page.getByRole("button", { name: "← Back to Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });

    // --- settings shows both new rules, removable
    await page.locator(".nav-item", { hasText: "Settings" }).click();
    await page.locator(".settings-section h3", { hasText: "Exclusions" }).waitFor({ timeout: 5000 });
    const settingsText = await page.locator("main").textContent();
    check("settings lists new command exclusion", settingsText.includes("npm run build"));
    check("settings lists new directory exclusion", settingsText.includes("/Users/chashu/secret-project"));
    check("settings explains future-only", /future collection only/.test(settingsText));
    check("settings lists important patterns", settingsText.includes("terraform apply") && settingsText.includes("/Users/chashu/infra"));
    check("settings explains ingestion-time stars", /never changes stars on commands already captured/.test(settingsText));
    const importantSection = page.locator(".settings-section", { hasText: "Important" });
    await importantSection.locator("#important-command").fill("rm -rf");
    await importantSection.getByRole("button", { name: "Add" }).first().click();
    await page.waitForFunction(() => document.querySelector("main").textContent.includes("rm -rf"), null, { timeout: 5000 });
    check("settings add important pattern", true);
    await page.getByRole("button", { name: "Remove important pattern rm -rf" }).click();
    await page.waitForFunction(() => !document.querySelector("main").textContent.includes("rm -rf"), null, { timeout: 5000 });
    check("settings remove important pattern", true);

    // --- ignore list: Settings add, Activity hides, Show ignored
    // reveals with a badge, detail action + remove-from-detail.
    // At this point 10 commands remain (cmd-1/cmd-2 bulk-deleted).
    const ignoreSection = page.locator(".settings-section", { hasText: "Ignore" });
    const ignoreText = await ignoreSection.textContent();
    check("ignore section explains hidden-not-deleted", /still captured and stored/.test(ignoreText) && /Show ignored/.test(ignoreText), ignoreText.slice(0, 200));
    await ignoreSection.locator("#ignore-command").fill("ls");
    await ignoreSection.getByRole("button", { name: "Add" }).click();
    await page.getByRole("button", { name: "Remove ignore pattern ls" }).waitFor({ timeout: 5000 });
    check("settings add ignore pattern", true);
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    n = await page.locator(".command-row").count();
    check("ignored command hidden from Activity", n === 9, `rows ${n}`);
    check("hidden row is the ls one", (await page.locator(".command-row").allTextContents()).every((t) => !t.includes("ls -la")));
    // Show ignored reveals it again, badged.
    await page.getByRole("button", { name: "Show ignored" }).click();
    await page.locator(".command-row", { hasText: "ls -la" }).first().waitFor({ timeout: 5000 });
    n = await page.locator(".command-row").count();
    check("show ignored reveals the row", n === 10, `rows ${n}`);
    check("ignored row carries the badge", (await page.locator(".command-ignored").count()) === 1);
    await page.getByRole("button", { name: "Show ignored" }).click();
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 9, null, { timeout: 5000 });
    check("hiding again removes the row", true);
    // Detail-view ignore: prefill is the first token, preview
    // counts token-prefix matches over the loaded rows.
    await page.locator(".command-row", { hasText: "git pull" }).locator(".command-main").click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    const ignoreDraft = await page.locator("#ignore-draft").inputValue();
    check("detail ignore prefilled with first token", ignoreDraft === "git", JSON.stringify(ignoreDraft));
    const ignorePreview = await page.locator("section", { hasText: "Manage ignore-list behavior" }).locator(".field-hint", { hasText: "Would hide" }).textContent();
    check("detail ignore preview counts token-prefix matches", /Would hide 2 of 9 commands/.test(ignorePreview), ignorePreview);
    await page.locator("section", { hasText: "Manage ignore-list behavior" }).getByRole("button", { name: "Add to ignore list" }).click();
    await page.waitForFunction(
      () => document.querySelector(".status-line")?.textContent.includes("Added to the ignore list"),
      null, { timeout: 5000 },
    );
    const ignoreNote = await page.locator(".status-line").textContent();
    check("detail ignore save confirms, stored-not-deleted", /Added to the ignore list/.test(ignoreNote) && /stay stored/.test(ignoreNote), ignoreNote);
    await page.getByRole("button", { name: "← Back to Activity" }).click();
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 7, null, { timeout: 5000 });
    check("git commands hidden after detail ignore", true);
    // Show ignored reveals them again, badged (ls + the two git rows).
    await page.getByRole("button", { name: "Show ignored" }).click();
    await page.locator(".command-row", { hasText: "git pull" }).first().waitFor({ timeout: 5000 });
    n = await page.locator(".command-row").count();
    check("show ignored reveals the rows", n === 10, `rows ${n}`);
    check("ignored rows carry badges", (await page.locator(".command-ignored").count()) === 3);
    // The detail names the pattern hiding the command, and the
    // detail can remove it.
    await page.locator(".command-row", { hasText: "git pull" }).locator(".command-main").click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    const hidingText = await page.locator("section", { hasText: "Manage ignore-list behavior" }).textContent();
    check("detail names the hiding pattern", hidingText.includes("hidden by the ignore pattern “git”"), hidingText.slice(0, 200));
    await page.getByRole("button", { name: "Remove that pattern" }).click();
    await page.waitForFunction(
      () => document.querySelector(".status-line")?.textContent.includes("Removed “git” from the ignore list"),
      null, { timeout: 5000 },
    );
    check("detail removes the hiding pattern", true);
    await page.getByRole("button", { name: "← Back to Activity" }).click();
    // "Show ignored" is still on, so all 10 rows show; turning it
    // off hides the ls row again (its pattern is still active).
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 10, null, { timeout: 5000 });
    check("removing git pattern restores the git rows", true);
    await page.getByRole("button", { name: "Show ignored" }).click();
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 9, null, { timeout: 5000 });
    check("hiding again removes the rows", true);
    // Clean up: remove the ls pattern in Settings (git was
    // already removed from the command detail); all 10 return.
    await page.locator(".nav-item", { hasText: "Settings" }).click();
    await page.getByRole("button", { name: "Remove ignore pattern ls" }).click();
    await page.waitForFunction(() => !document.querySelector("main").textContent.includes("Remove ignore pattern ls"), null, { timeout: 5000 });
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    n = await page.locator(".command-row").count();
    check("removing ignore patterns restores the rows", n === 10, `rows ${n}`);
    check("no ignored badges after cleanup", (await page.locator(".command-ignored").count()) === 0);

    await page.screenshot({ path: `${SHOTS}/settings.png` });

    // --- collecting dot + disable still work
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    check("collecting dot shown while enabled", await page.locator(".collecting-dot").count() === 1);
    await page.locator(".nav-item", { hasText: "Settings" }).click();
    await page.getByRole("button", { name: "Disable collection" }).click();
    const stateLabel = await page.locator(".settings-section h3").first().textContent();
    check("disable flips state label to Off", /Off/.test(stateLabel), stateLabel);

    // --- command associations: link from Activity, entry + session detail
    // At this point 10 commands remain (cmd-1/cmd-2 were bulk-deleted):
    // cmd-3 "npm run build" is row 0, cmd-4 "Get-ChildItem" row 1,
    // cmd-5 (the long cargo command) row 2.
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await boxes.nth(0).click();
    await boxes.nth(1).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Link to entry…" }).click();
    const linkPanel = page.locator(".lifecycle-panel");
    await linkPanel.waitFor({ timeout: 5000 });
    check(
      "link panel names the entry target and count",
      (await linkPanel.textContent()).includes("Link 2 commands to a journal entry"),
      await linkPanel.textContent(),
    );
    await page.locator("#link-target").selectOption("entry-1");
    let confirmText = await linkPanel.textContent();
    check(
      "confirmation names the target and count",
      confirmText.includes("Link 2 commands to “Fix the iCloud junction”?"),
      confirmText,
    );
    await linkPanel.getByRole("button", { name: "Link 2 commands", exact: true }).click();
    await page.waitForFunction(
      () => document.querySelector(".status-line")?.textContent.includes("Linked 2 commands"),
      null, { timeout: 5000 },
    );
    toolbar = await page.locator(".toolbar-count").textContent();
    check("link success clears the selection", /10 commands/.test(toolbar), toolbar);

    // --- link failure preserves the selection
    await page.evaluate(() => { window.__tj.failNextLink = true; });
    await boxes.nth(2).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Link to session…" }).click();
    await linkPanel.waitFor({ timeout: 5000 });
    await page.locator("#link-target").selectOption("session-1");
    await linkPanel.getByRole("button", { name: "Link 1 command", exact: true }).click();
    await page.locator(".error-box").waitFor({ timeout: 5000 });
    const linkError = await page.locator(".error-box").first().textContent();
    check("link failure shows the error", /link failed/.test(linkError), linkError);
    toolbar = await page.locator(".toolbar-count").textContent();
    check("selection preserved after failed link", /1 of 10 selected/.test(toolbar), toolbar);
    await linkPanel.getByRole("button", { name: "Cancel" }).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();

    // --- M4/M5: selection added mid-link is preserved; Cancel is
    // disabled while the link is in flight.
    await boxes.nth(0).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Link to entry…" }).click();
    await linkPanel.waitFor({ timeout: 5000 });
    await page.locator("#link-target").selectOption("entry-1");
    await page.evaluate(() => { window.__tj.slowNextLinkMs = 600; });
    await linkPanel.getByRole("button", { name: "Link 1 command", exact: true }).click();
    await page.waitForFunction(
      () => [...document.querySelectorAll("button")].some((b) => b.textContent.trim() === "Linking…"),
      null, { timeout: 5000 },
    );
    check(
      "link Cancel is disabled while the request is in flight",
      await linkPanel.getByRole("button", { name: "Cancel" }).isDisabled(),
    );
    // Select another row while the link is in flight: it must
    // survive the success — only the linked row leaves the selection.
    await boxes.nth(1).click();
    await page.waitForFunction(
      () => document.querySelector(".status-line")?.textContent.includes("Linked 1 command"),
      null, { timeout: 5000 },
    );
    toolbar = await page.locator(".toolbar-count").textContent();
    check("selection added mid-link survives the success", /1 of 10 selected/.test(toolbar), toolbar);
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();
    // Slow the entry list so the panel sits in its loading state.
    await page.evaluate(() => { window.__tj.slowEntryList = true; });
    await boxes.nth(0).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Link to entry…" }).click();
    await linkPanel.waitFor({ timeout: 5000 });
    let m1Panel = await linkPanel.textContent();
    check("link panel shows a loading state while candidates load", m1Panel.includes("Loading"), m1Panel);
    check(
      "link panel does not claim no entries while loading",
      !m1Panel.includes("No journal entries yet"),
      m1Panel,
    );
    // Switch kinds mid-load: the slow entry load must not overwrite
    // the session candidates when it finally resolves.
    await page.locator(".list-toolbar").getByRole("button", { name: "Link to session…" }).click();
    await page.waitForFunction(
      () => [...document.querySelectorAll("#link-target option")].some((o) => o.textContent.includes("Move iCloud Photos to D:")),
      null, { timeout: 5000 },
    );
    await page.waitForTimeout(800);
    const m1Options = await page.locator("#link-target option").allTextContents().then((a) => a.join("|"));
    check(
      "switching link kind mid-load keeps the session candidates",
      m1Options.includes("Move iCloud Photos to D:") && !m1Options.includes("Fix the iCloud junction"),
      m1Options,
    );
    await page.evaluate(() => { window.__tj.slowEntryList = false; });
    await linkPanel.getByRole("button", { name: "Cancel" }).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();
    // Load failure shows the failure copy, not the false empty copy.
    await page.evaluate(() => { window.__tj.failNextList = true; });
    await boxes.nth(0).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Link to entry…" }).click();
    await linkPanel.waitFor({ timeout: 5000 });
    await page.waitForFunction(
      () => document.querySelector(".lifecycle-panel")?.textContent.includes("Couldn't load"),
      null, { timeout: 5000 },
    );
    m1Panel = await linkPanel.textContent();
    check(
      "link load failure shows failure copy, not false empty state",
      m1Panel.includes("Couldn't load journal entries") && !m1Panel.includes("No journal entries yet"),
      m1Panel,
    );
    await linkPanel.getByRole("button", { name: "Cancel" }).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();

    // --- entry detail shows linked commands and unlinks one
    await page.locator(".nav-item", { hasText: "Journal" }).click();
    await page.locator(".entry-card", { hasText: "Fix the iCloud junction" }).click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    const entryAssoc = page.locator(".assoc-list");
    check(
      "entry detail lists linked commands",
      (await entryAssoc.textContent()).includes("npm run build") &&
        (await entryAssoc.textContent()).includes("Get-ChildItem"),
      await entryAssoc.textContent(),
    );
    await page.locator(".assoc-row", { hasText: "Get-ChildItem" }).getByRole("button", { name: "Unlink" }).click();
    await page.waitForFunction(
      () => [...document.querySelectorAll(".assoc-row")].every((r) => !r.textContent.includes("Get-ChildItem")),
      null, { timeout: 5000 },
    );
    check(
      "unlink removes only that command from the entry",
      (await entryAssoc.textContent()).includes("npm run build"),
      await entryAssoc.textContent(),
    );

    // --- H1: a stale entry-detail response must not overwrite the
    // entry a faster hop already opened. From entry-1, hop to
    // entry-2 (fast), then start a slow load of entry-3 and
    // immediately hop back to entry-1 (fast). The slow entry-3
    // response must be discarded.
    await page.getByRole("button", { name: /Investigate slow boot/ }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail h2")?.textContent === "Investigate slow boot",
      null, { timeout: 5000 },
    );
    await page.evaluate(() => { window.__tj.slowNextEntryDetailMs = 600; });
    await page.getByRole("button", { name: /Tune the fan curve/ }).click();
    await page.getByRole("button", { name: /Fix the iCloud junction/ }).click();
    await page.waitForTimeout(900);
    check(
      "stale entry detail does not overwrite the newer entry",
      (await page.locator(".detail h2").textContent()) === "Fix the iCloud junction",
      await page.locator(".detail h2").textContent(),
    );

    // --- H1: a stale editor-detail fetch must not open the wrong
    // entry in the editor. Start a slow edit of entry-1, leave for
    // the Journal list, then edit entry-2 (fast). The slow fetch
    // must be discarded: the title input stays entry-2's.
    await page.evaluate(() => { window.__tj.slowNextEntryDetailMs = 600; });
    await page.getByRole("button", { name: "Edit", exact: true }).click();
    await page.locator(".nav-item", { hasText: "Journal" }).click();
    await page.locator(".entry-card", { hasText: "Investigate slow boot" }).click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    await page.getByRole("button", { name: "Edit", exact: true }).click();
    await page.locator("#editor-title").waitFor({ timeout: 5000 });
    await page.waitForTimeout(900);
    check(
      "stale editor fetch does not overwrite the newer entry",
      (await page.locator("#editor-title").inputValue()) === "Investigate slow boot",
      await page.locator("#editor-title").inputValue(),
    );
    await page.getByRole("button", { name: "Cancel", exact: true }).click();
    await page.locator(".entry-card").first().waitFor({ timeout: 5000 });

    // --- link directly to the session from Activity
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await boxes.nth(0).click();
    await boxes.nth(2).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Link to session…" }).click();
    await linkPanel.waitFor({ timeout: 5000 });
    await page.locator("#link-target").selectOption("session-1");
    await linkPanel.getByRole("button", { name: "Link 2 commands", exact: true }).click();
    await page.waitForFunction(
      () => document.querySelector(".status-line")?.textContent.includes("Linked 2 commands"),
      null, { timeout: 5000 },
    );

    // --- immediate start (Part 2): Start session creates and
    // opens a session with a generated title; starting again while
    // it is active returns to it instead of duplicating.
    await page.locator(".nav-item", { hasText: "Experiments" }).click();
    await page.getByRole("button", { name: "Start session" }).first().click();
    await page.waitForFunction(
      () => (document.querySelector(".detail input.title-input")?.value ?? "") !== "",
      null, { timeout: 5000 },
    );
    const startedTitle = await page.locator(".detail input.title-input").inputValue();
    check(
      "start session opens a session with a generated title",
      /^Session — /.test(startedTitle),
      startedTitle,
    );
    check(
      "started session is in progress",
      (await page.locator(".detail").textContent()).includes("In progress"),
      (await page.locator(".detail").textContent()).slice(0, 300),
    );
    await page.getByRole("button", { name: "← Back to Experiments" }).click();
    await page.getByRole("button", { name: "Start session" }).first().click();
    await page.waitForFunction(
      () => (document.querySelector(".detail input.title-input")?.value ?? "") !== "",
      null, { timeout: 5000 },
    );
    const returnedTitle = await page.locator(".detail input.title-input").inputValue();
    check("starting again returns to the active session", returnedTitle === startedTitle, returnedTitle);
    await page.getByRole("button", { name: "← Back to Experiments" }).click();
    await page.waitForFunction(
      () => [...document.querySelectorAll(".session-main")].some((el) => el.textContent.includes("Session — ")),
      null, { timeout: 5000 },
    );
    const startedCount = await page.evaluate((title) => [...document.querySelectorAll(".session-main")].filter((el) => el.textContent.includes(title)).length, startedTitle);
    check("no duplicate started session", startedCount === 1, `got ${startedCount}`);

    // --- session detail shows direct + inherited, deduplicated
    await page.locator(".nav-item", { hasText: "Experiments" }).click();
    await page.locator(".session-main", { hasText: "Move iCloud Photos to D:" }).click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    const npmRow = page.locator(".command-row", { hasText: "npm run build" });
    check("session lists the directly linked command once", (await npmRow.count()) === 1, `got ${await npmRow.count()}`);
    const npmText = await npmRow.textContent();
    check(
      "command linked both ways shows direct + via-entry sources",
      npmText.includes("Direct link") && npmText.includes("Via entry:") && npmText.includes("Fix the iCloud junction"),
      npmText,
    );
    const longRow = page.locator(".command-row", { hasText: "nocapture" });
    const longText = await longRow.textContent();
    check(
      "direct-only command shows no via-entry source",
      longText.includes("Direct link") && !longText.includes("Via entry:"),
      longText,
    );
    check(
      "command unlinked from the entry is gone from the session",
      (await page.locator(".command-row", { hasText: "Get-ChildItem" }).count()) === 0,
    );
    // Unlinking the direct link leaves the inherited one.
    await npmRow.getByRole("button", { name: "Unlink direct link" }).click();
    await page.waitForFunction(
      () => {
        const row = [...document.querySelectorAll(".command-row")].find((r) => r.textContent.includes("npm run build"));
        return row && !row.textContent.includes("Direct link") && row.textContent.includes("Via entry:");
      },
      null, { timeout: 5000 },
    );
    check("unlinking direct keeps the inherited association", true);
    // --- command groups: create, assign via the row picker, move,
    // remove, delete — none of it deletes the command.
    await page.locator('input[aria-label="New group title"]').fill("Initial installation");
    await page.locator('input[aria-label="New group description"]').fill("Getting the junction set up");
    await page.getByRole("button", { name: "Add group" }).click();
    await page.waitForFunction(
      () => [...document.querySelectorAll(".command-group h4")].some((h) => h.textContent === "Initial installation"),
      null, { timeout: 5000 },
    );
    check("group created and listed", true);
    // Assign the npm row to the group with its picker.
    const npmGroupSelect = npmRow.locator(".group-select");
    await npmGroupSelect.selectOption({ label: "Initial installation" });
    await page.waitForFunction(
      () => {
        const g = [...document.querySelectorAll(".command-group")].find((el) => el.querySelector("h4")?.textContent === "Initial installation");
        return g && g.textContent.includes("npm run build");
      },
      null, { timeout: 5000 },
    );
    check("command assigned to the group shows under it", true);
    // The group header counts its members.
    const groupHeader = await page.locator(".command-group", { hasText: "Initial installation" }).locator(".command-group-header").textContent();
    check("group header counts members", /1 command/.test(groupHeader), groupHeader);
    // Move it back to Ungrouped with the same picker.
    await page.locator(".command-group", { hasText: "Initial installation" }).locator(".command-row", { hasText: "npm run build" }).locator(".group-select").selectOption("");
    await page.waitForFunction(
      () => {
        const g = [...document.querySelectorAll(".command-group")].find((el) => el.querySelector("h4")?.textContent === "Ungrouped");
        return g && g.textContent.includes("npm run build");
      },
      null, { timeout: 5000 },
    );
    check("command moved back to Ungrouped", true);
    // Rename the group, then delete it: the command stays.
    await page.locator(".command-group", { hasText: "Initial installation" }).getByRole("button", { name: "Rename" }).click();
    await page.locator('input[aria-label="Group title"]').fill("Setup");
    await page.locator(".command-group-header").getByRole("button", { name: "Save" }).click();
    await page.waitForFunction(
      () => [...document.querySelectorAll(".command-group h4")].some((h) => h.textContent === "Setup"),
      null, { timeout: 5000 },
    );
    check("group renamed", true);
    await page.locator(".command-group", { hasText: "Setup" }).getByRole("button", { name: "Delete group" }).click();
    await page.waitForFunction(
      () => ![...document.querySelectorAll(".command-group h4")].some((h) => h.textContent === "Setup"),
      null, { timeout: 5000 },
    );
    check(
      "deleting the group keeps the command in the session",
      (await page.locator(".command-row", { hasText: "npm run build" }).count()) === 1,
    );
    // The via-entry title navigates to the entry, and Back returns
    // to this session.
    await npmRow.getByRole("button", { name: "Fix the iCloud junction" }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail h2")?.textContent === "Fix the iCloud junction",
      null, { timeout: 5000 },
    );
    check("via-entry link opens the entry", true);
    // M2: a related-entry hop from the entry detail keeps the
    // session return context — Back must return to the session,
    // not the Journal list.
    await page.getByRole("button", { name: /Investigate slow boot/ }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail h2")?.textContent === "Investigate slow boot",
      null, { timeout: 5000 },
    );
    check("related entry opens from the entry detail", true);
    await page.getByRole("button", { name: "← Back to Journal" }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail input.title-input")?.value === "Move iCloud Photos to D:",
      null, { timeout: 5000 },
    );
    check("back from a related entry returns to the session", true);
    // Back from the entry itself (re-opened via its via-entry link)
    // also returns to the session.
    await npmRow.getByRole("button", { name: "Fix the iCloud junction" }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail h2")?.textContent === "Fix the iCloud junction",
      null, { timeout: 5000 },
    );
    await page.getByRole("button", { name: "← Back to Journal" }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail input.title-input")?.value === "Move iCloud Photos to D:",
      null, { timeout: 5000 },
    );
    check("back from the entry returns to the session", true);

    // --- M7: a related DRAFT entry opens in the editor, not
    // read-only detail, and Cancel returns to the session.
    await npmRow.getByRole("button", { name: "Fix the iCloud junction" }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail h2")?.textContent === "Fix the iCloud junction",
      null, { timeout: 5000 },
    );
    await page.getByRole("button", { name: /Investigate slow boot/ }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail h2")?.textContent === "Investigate slow boot",
      null, { timeout: 5000 },
    );
    await page.getByRole("button", { name: /Draft: NAS rebuild notes/ }).click();
    await page.locator("#editor-title").waitFor({ timeout: 5000 });
    check(
      "related draft entry opens in the editor",
      (await page.locator("#editor-title").inputValue()) === "Draft: NAS rebuild notes",
      await page.locator("#editor-title").inputValue(),
    );
    await page.getByRole("button", { name: "Cancel", exact: true }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail input.title-input")?.value === "Move iCloud Photos to D:",
      null, { timeout: 5000 },
    );
    check("cancel from a related draft returns to the session", true);

    // --- create session from selection: failure preserves selection
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await page.evaluate(() => { window.__tj.failNextCreate = true; });
    await boxes.nth(0).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Create session…" }).click();
    const createPanel = page.locator(".lifecycle-panel", { hasText: "Create session from" });
    await createPanel.waitFor({ timeout: 5000 });
    await page.locator("#create-title").fill("Doomed session");
    await createPanel.getByRole("button", { name: "Create session", exact: true }).click();
    await page.locator(".error-box").waitFor({ timeout: 5000 });
    const createError = await page.locator(".error-box").first().textContent();
    check("create failure shows the error", /create failed/.test(createError), createError);
    toolbar = await page.locator(".toolbar-count").textContent();
    check("selection preserved after failed create", /1 of 10 selected/.test(toolbar), toolbar);
    await createPanel.getByRole("button", { name: "Cancel" }).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Clear", exact: true }).click();

    // --- M5/L12: a double create in one task submits once, and
    // Cancel is disabled while the create is in flight.
    await boxes.nth(0).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Create session…" }).click();
    await createPanel.waitFor({ timeout: 5000 });
    await page.locator("#create-title").fill("Guard session");
    const createsBefore = await page.evaluate(() => window.__tj.calls.create_session_with_commands || 0);
    await page.evaluate(() => { window.__tj.slowNextCreateMs = 600; });
    await page.evaluate(() => {
      const btn = [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === "Create session");
      btn.click();
      btn.click();
    });
    await page.waitForFunction(
      () => [...document.querySelectorAll("button")].some((b) => b.textContent.trim() === "Creating…"),
      null, { timeout: 5000 },
    );
    check(
      "create Cancel is disabled while the request is in flight",
      await createPanel.getByRole("button", { name: "Cancel" }).isDisabled(),
    );
    await page.waitForFunction(
      () => document.querySelector(".detail input.title-input")?.value === "Guard session",
      null, { timeout: 5000 },
    );
    const createsAfter = await page.evaluate(() => window.__tj.calls.create_session_with_commands || 0);
    check("double create submits only once", createsAfter === createsBefore + 1, `before ${createsBefore} after ${createsAfter}`);
    await page.getByRole("button", { name: "← Back to Experiments" }).click();
    await page.waitForFunction(
      () => [...document.querySelectorAll(".session-main")].some((el) => el.textContent.includes("Guard session")),
      null, { timeout: 5000 },
    );
    const guardCount = await page.locator(".session-main", { hasText: "Guard session" }).count();
    check("exactly one Guard session exists", guardCount === 1, `got ${guardCount}`);

    // --- create session from selection: success opens the new session
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await boxes.nth(0).click();
    await boxes.nth(1).click();
    await page.locator(".list-toolbar").getByRole("button", { name: "Create session…" }).click();
    await createPanel.waitFor({ timeout: 5000 });
    check(
      "create panel names the count",
      (await createPanel.textContent()).includes("Create session from 2 commands"),
      await createPanel.textContent(),
    );
    await page.locator("#create-title").fill("Smoke session");
    await page.locator("#create-description").fill("Built from the smoke test");
    check(
      "create confirmation names the title and count",
      (await createPanel.textContent()).includes("Create session “Smoke session” with 2 commands?"),
      await createPanel.textContent(),
    );
    await createPanel.getByRole("button", { name: "Create session", exact: true }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail input.title-input")?.value === "Smoke session",
      null, { timeout: 5000 },
    );
    const createdText = await page.locator(".detail").textContent();
    check(
      "new session starts in progress with the commands linked",
      createdText.includes("In progress") &&
        createdText.includes("npm run build") &&
        createdText.includes("Get-ChildItem"),
      createdText.slice(0, 400),
    );
    // Back to the Experiments list: the new session is there, and
    // returning to Activity shows the selection was cleared.
    await page.getByRole("button", { name: "← Back to Experiments" }).click();
    await page.waitForFunction(
      () => [...document.querySelectorAll(".session-main")].some((el) => el.textContent.includes("Smoke session")),
      null, { timeout: 5000 },
    );
    check("new session appears in the Experiments list", true);
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    toolbar = await page.locator(".toolbar-count").textContent();
    check("create success clears the selection", /10 commands/.test(toolbar), toolbar);

    // --- M8(a): a new entry opened from a session must NOT prompt
    // to move away from a session it was never saved into. Create
    // from session-2, switch the picker to session-1, save — no
    // confirm dialog, and the entry lands in session-1's timeline.
    await page.locator(".nav-item", { hasText: "Experiments" }).click();
    await page.locator(".session-main", { hasText: "Rebuild the NAS" }).click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    await page.getByRole("button", { name: "New entry in this session" }).click();
    await page.locator("#editor-title").waitFor({ timeout: 5000 });
    await page.locator("#editor-session").selectOption("session-1");
    await page.locator("#editor-title").fill("M8 moved entry");
    const dialogsBeforeM8a = dialogs.length;
    await page.getByRole("button", { name: "Save Draft", exact: true }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail input.title-input")?.value === "Rebuild the NAS",
      null, { timeout: 5000 },
    );
    check(
      "new entry from a session saves without a move prompt",
      dialogs.length === dialogsBeforeM8a,
      `dialogs: ${JSON.stringify(dialogs.slice(dialogsBeforeM8a))}`,
    );
    await page.locator(".nav-item", { hasText: "Experiments" }).click();
    await page.locator(".session-main", { hasText: "Move iCloud Photos to D:" }).click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    check(
      "new entry switched to the other session appears in its timeline",
      (await page.locator(".timeline").textContent()).includes("M8 moved entry"),
      await page.locator(".timeline").textContent(),
    );

    // --- M8(b): autosave-on-leave must NOT confirm a session move
    // mid-navigation. Edit entry-1, switch it to session-2, then
    // try to leave via the sidebar: navigation is blocked with a
    // toast and no dialog. An explicit Save Draft then prompts, and
    // the move lands in session-2.
    await page.locator(".nav-item", { hasText: "Journal" }).click();
    await page.locator(".entry-card", { hasText: "Fix the iCloud junction" }).click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    await page.getByRole("button", { name: "Edit", exact: true }).click();
    await page.locator("#editor-title").waitFor({ timeout: 5000 });
    await page.locator("#editor-session").selectOption("session-2");
    const dialogsBeforeM8b = dialogs.length;
    await page.locator(".nav-item", { hasText: "Experiments" }).click();
    await page.waitForTimeout(300);
    check(
      "leaving with an unconfirmed session move is blocked",
      (await page.locator("#editor-title").count()) === 1,
      "editor is gone",
    );
    const m8Toast = await page.locator(".toast").textContent().catch(() => "");
    check(
      "blocked leave explains the move needs an explicit save",
      /Session change needs confirmation/.test(m8Toast || ""),
      m8Toast,
    );
    check(
      "blocked leave shows no confirm dialog",
      dialogs.length === dialogsBeforeM8b,
      `dialogs: ${JSON.stringify(dialogs.slice(dialogsBeforeM8b))}`,
    );
    // Save with "Save entry" (publish) so entry-1 stays published
    // for the M9 entry check below — "Save Draft" would demote it
    // to a draft, and the Journal list would open it in the editor
    // instead of the detail view.
    await page.getByRole("button", { name: "Save entry", exact: true }).click();
    await page.locator(".entry-card").first().waitFor({ timeout: 5000 });
    check(
      "explicit save prompts for the session move",
      dialogs.slice(dialogsBeforeM8b).some((m) => m.includes("Move this entry from") && m.includes("Rebuild the NAS")),
      JSON.stringify(dialogs.slice(dialogsBeforeM8b)),
    );
    await page.locator(".nav-item", { hasText: "Experiments" }).click();
    await page.locator(".session-main", { hasText: "Rebuild the NAS" }).click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    check(
      "moved entry appears in the new session timeline",
      (await page.locator(".timeline").textContent()).includes("Fix the iCloud junction"),
      await page.locator(".timeline").textContent(),
    );

    // --- M9 (session): a failed refresh after a successful unlink
    // keeps the detail on screen with an inline error + Retry.
    await page.locator(".nav-item", { hasText: "Experiments" }).click();
    await page.locator(".session-main", { hasText: "Move iCloud Photos to D:" }).click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    await page.evaluate(() => { window.__tj.failNextSessionDetail = true; });
    await page.locator(".timeline-row", { hasText: "M8 moved entry" }).locator(".timeline-unlink").click();
    await page.waitForFunction(
      () => document.querySelector(".detail .error-box")?.textContent.includes("session detail failed"),
      null, { timeout: 5000 },
    );
    await page.waitForFunction(
      () => document.querySelector(".detail input.title-input")?.value === "Move iCloud Photos to D:",
      null, { timeout: 5000 },
    );
    check("failed refresh keeps the session detail on screen", true);
    await page.locator(".detail .error-box").getByRole("button", { name: "Retry" }).click();
    await page.waitForFunction(
      () => ![...document.querySelectorAll(".timeline-row")].some((r) => r.textContent.includes("M8 moved entry")),
      null, { timeout: 5000 },
    );
    check("retry after failed refresh shows the unlinked entry is gone", true);

    // --- M9 (entry): same for the entry detail after unlinking a
    // command — the detail stays, with an inline error + Retry.
    await page.locator(".nav-item", { hasText: "Journal" }).click();
    await page.locator(".entry-card", { hasText: "Fix the iCloud junction" }).click();
    await page.locator(".detail input.title-input, .detail h2").waitFor({ timeout: 5000 });
    await page.evaluate(() => { window.__tj.failNextEntryDetail = true; });
    await page.locator(".assoc-row", { hasText: "npm run build" }).getByRole("button", { name: "Unlink" }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail .error-box")?.textContent.includes("entry detail failed"),
      null, { timeout: 5000 },
    );
    check(
      "failed refresh keeps the entry detail on screen",
      (await page.locator(".detail h2").textContent()) === "Fix the iCloud junction",
      await page.locator(".detail h2").textContent(),
    );
    await page.locator(".detail .error-box").getByRole("button", { name: "Retry" }).click();
    await page.waitForFunction(
      () => ![...document.querySelectorAll(".assoc-row")].some((r) => r.textContent.includes("npm run build")),
      null, { timeout: 5000 },
    );
    check("retry after failed refresh shows the unlinked command is gone", true);

    // --- M1 (UI, migration 0011): ending a reopened session
    // keeps the retrospective — ending only records the end time,
    // and there is no verdict to pick anymore. Reopening keeps it
    // too.
    await page.locator(".nav-item", { hasText: "Experiments" }).click();
    await page.locator(".session-main", { hasText: "Reopened drive recovery" }).click();
    await page.waitForFunction(
      () => document.querySelector("#session-outcome")?.value === "Retrying with a new drive",
      null, { timeout: 5000 },
    );
    check("reopened session shows its previous retrospective", true);
    await page.getByRole("button", { name: "End session", exact: true }).click();
    const endPanel = page.locator(".lifecycle-panel", { hasText: "End session" });
    await endPanel.waitFor({ timeout: 5000 });
    await endPanel.getByRole("button", { name: "End session", exact: true }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail")?.textContent.includes("Ended"),
      null, { timeout: 5000 },
    );
    const lastPatch = await page.evaluate(() => window.__tj.lastSessionPatch);
    check(
      "ending sends only the ended status, no outcome clearing",
      lastPatch && lastPatch.status === "ended" && lastPatch.clear_outcome !== true,
      JSON.stringify(lastPatch),
    );
    await page.waitForFunction(
      () => document.querySelector("#session-outcome")?.value === "Retrying with a new drive",
      null, { timeout: 5000 },
    );
    check("ending keeps the retrospective", true);
    // Reopening keeps it too.
    await page.getByRole("button", { name: "Reopen", exact: true }).click();
    const reopenPanel = page.locator(".lifecycle-panel", { hasText: "Reopen session" });
    await reopenPanel.waitFor({ timeout: 5000 });
    await reopenPanel.getByRole("button", { name: "Reopen session", exact: true }).click();
    await page.waitForFunction(
      () => document.querySelector(".detail")?.textContent.includes("In progress"),
      null, { timeout: 5000 },
    );
    await page.waitForFunction(
      () => document.querySelector("#session-outcome")?.value === "Retrying with a new drive",
      null, { timeout: 5000 },
    );
    check("reopening keeps the retrospective", true);

    // --- M3: concurrent Show More requests cannot append the same
    // page twice. Push 100 older stub commands, refresh to a full
    // 100-row page, then double-click Show More in one task.
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await page.evaluate(() => {
      const base = new Date(Date.now() - 4 * 86_400_000).toISOString();
      for (let i = 0; i < 100; i++) {
        window.__tj.commands.push({
          id: "cmd-extra-" + i,
          device_id: "dev-mac",
          device_identifier: "test-mac",
          command_text: "extra command " + i,
          occurred_at: base,
          duration_ms: 10,
          working_directory: "/Users/chashu/projects",
          shell: "zsh",
          shell_version: "5.9",
          exit_code: 0,
          status: "success",
          terminal_session_id: "sess-1",
          source: "zsh-hook/1",
          important: false,
          created_at: base,
          updated_at: base,
        });
      }
    });
    await page.getByRole("button", { name: "Refresh" }).click();
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 100, null, { timeout: 5000 });
    await page.evaluate(() => {
      const btn = [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === "Show more");
      btn.click();
      btn.click();
    });
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 110, null, { timeout: 5000 });
    const m3Rows = await page.locator(".command-row").count();
    check("double Show More appends the page once", m3Rows === 110, `got ${m3Rows}`);

    // --- backup & restore section (stubbed backend)
    await page.locator(".nav-item", { hasText: "Settings" }).click();
    await page.locator(".settings-section h3", { hasText: "Backup and Restore" }).waitFor({ timeout: 5000 });
    const backupSection = page.locator(".settings-section", { hasText: "Backup and Restore" });
    check("backup section explains what is included", (await backupSection.textContent()).includes("journal entries and tags"));
    check("backup section warns backups are not encrypted", /not encrypted/.test(await backupSection.textContent()));
    // Picking phase (dialog-hang fix): hold the stubbed dialog open
    // and check the overlay names the phase instead of claiming
    // work is in progress — then that one click opens one dialog.
    await page.evaluate(() => { window.__tj.slowNextPickMs = 800; });
    const picksBefore = await page.evaluate(() => window.__tj.calls.pick_backup_destination || 0);
    await backupSection.getByRole("button", { name: "Create Backup" }).click();
    await page.waitForFunction(
      () => document.body.textContent.includes("Choose a file in the dialog."),
      null, { timeout: 5000 },
    );
    check("picking overlay names the dialog phase", true);
    check("picking button says waiting for dialog", (await backupSection.getByRole("button", { name: "Waiting for dialog…" }).count()) === 1);
    // A second click dispatched while the dialog is open must not
    // open another dialog (the in-flight ref guard).
    await page.evaluate(() => {
      const btn = [...document.querySelectorAll("button")].find((b) => b.textContent.includes("Waiting for dialog"));
      if (btn) btn.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });
    await page.waitForFunction(
      () => document.querySelector("main").textContent.includes("Backup created and verified"),
      null, { timeout: 5000 },
    );
    check("create backup reports the verified file", true);
    check(
      "one click opens one backup dialog",
      (await page.evaluate(() => window.__tj.calls.pick_backup_destination || 0)) === picksBefore + 1,
      `picks ${await page.evaluate(() => window.__tj.calls.pick_backup_destination || 0)}`,
    );
    // Cancelling the dialog is a quiet no-op: no error, busy state
    // cleared, button usable again.
    await page.evaluate(() => { window.__tj.cancelNextPick = true; });
    await backupSection.getByRole("button", { name: "Create Backup" }).click();
    await page.waitForFunction(
      () => !document.querySelector(".backup-busy-overlay"),
      null, { timeout: 5000 },
    );
    check(
      "cancelled backup dialog is a quiet no-op",
      (await backupSection.locator(".error-box").count()) === 0 &&
        await backupSection.getByRole("button", { name: "Create Backup" }).isEnabled(),
    );
    await backupSection.getByRole("button", { name: "Restore Backup…" }).click();
    await page.waitForFunction(
      () => document.querySelector("main").textContent.includes("4 journal entries"),
      null, { timeout: 5000 },
    );
    check("restore shows a preview before confirming", true);
    // Cancel first: the preview goes away and nothing is restored.
    await backupSection.getByRole("button", { name: "Cancel" }).click();
    await page.waitForFunction(
      () => !document.querySelector("main").textContent.includes("4 journal entries"),
      null, { timeout: 5000 },
    );
    check("restore preview cancel leaves data alone", (await page.evaluate(() => !window.__tj.restored)));
    await backupSection.getByRole("button", { name: "Restore Backup…" }).click();
    await page.waitForFunction(
      () => document.querySelector("main").textContent.includes("4 journal entries"),
      null, { timeout: 5000 },
    );
    // The native confirm is auto-accepted by the smoke harness.
    await backupSection.getByRole("button", { name: "Restore this backup" }).click();
    await page.waitForFunction(
      () => document.querySelector("main").textContent.includes("Restore complete"),
      null, { timeout: 5000 },
    );
    check("restore completes and reports the safety copy", (await page.evaluate(() => !!window.__tj.restored)) && (await page.locator("main").textContent()).includes("pre-restore-backup.tjbackup"));
    check("restore confirm dialog appeared", dialogs.some((m) => /REPLACED/.test(m)), JSON.stringify(dialogs.slice(-3)));

    // --- clear all (last, destructive to the stub)
    await page.locator(".nav-item", { hasText: "Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await page.getByRole("button", { name: "Clear all" }).click();
    await page.locator(".empty-state").waitFor({ timeout: 5000 });
    check("clear all shows empty state", await page.locator(".empty-state").count() === 1);

    await browser.close();
  } finally {
    preview.kill();
  }

  console.log(`\n${passed} passed, ${failed} failed`);
  if (failed > 0) {
    console.log("failures:", failures.join(", "));
    process.exit(1);
  }
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
