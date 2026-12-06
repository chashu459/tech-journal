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
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    page.on("pageerror", (e) => console.log("  [pageerror]", String(e).slice(0, 200)));
    page.on("dialog", (d) => d.accept());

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
      ],
      sessions: [
        { id: "session-1", device_id: "dev-mac", title: "Move iCloud Photos to D:", objective: "Free space on C:", description: "Move iCloud Photos to D: via a junction.", status: "in_progress", started_at: isoDaysAgo(1), completed_at: null, outcome: null, created_at: isoDaysAgo(1), updated_at: isoDaysAgo(1) },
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
        // When set, the next link call throws (failure injection).
        failNextLink: false,
        // When set, the next list call throws (M1 load-failure check).
        failNextList: false,
        // When set, that kind's list call takes ~600ms (M1 race check).
        slowEntryList: false,
        slowSessionList: false,
        // When set, the next create-session call throws (failure injection).
        failNextCreate: false,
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
      function filterCommands(filters) {
        let rows = tj.commands.slice().sort((a, b) => (a.occurred_at < b.occurred_at ? 1 : -1));
        if (filters.device_id) rows = rows.filter((c) => c.device_id === filters.device_id);
        if (filters.shell) rows = rows.filter((c) => c.shell === filters.shell);
        if (filters.status) rows = rows.filter((c) => c.status === filters.status);
        if (filters.important_only) rows = rows.filter((c) => c.important);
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
              const e = tj.entries.find((x) => x.id === args.id);
              if (!e) return null;
              const cmds = [...(tj.entryLinks[e.id] || [])]
                .map((id) => tj.commands.find((c) => c.id === id))
                .filter(Boolean)
                .sort((a, b) => (a.occurred_at < b.occurred_at ? -1 : 1));
              return { entry: e, tags: [], session: tj.sessions.find((s) => s.id === e.session_id) || null, attachments: [], related: e.id === "entry-1" ? [{ entry_id: "entry-2", title: "Investigate slow boot", relationship_type: "references", direction: "to" }] : [], commands: cmds };
            }
            case "get_experiment_session_detail": {
              const s = tj.sessions.find((x) => x.id === args.id);
              if (!s) return null;
              const entries = tj.entries.filter((e) => e.session_id === s.id);
              const byId = new Map();
              for (const id of tj.sessionLinks[s.id] || []) {
                const c = tj.commands.find((x) => x.id === id);
                if (c) byId.set(id, { command: c, direct: true, via_entries: [] });
              }
              for (const e of entries) {
                for (const id of tj.entryLinks[e.id] || []) {
                  const c = tj.commands.find((x) => x.id === id);
                  if (!c) continue;
                  const row = byId.get(id) || { command: c, direct: false, via_entries: [] };
                  row.via_entries.push({ entry_id: e.id, title: e.title });
                  byId.set(id, row);
                }
              }
              const commands = [...byId.values()].sort((a, b) =>
                (a.command.occurred_at < b.command.occurred_at ? -1 : 1));
              return { session: s, entries, entry_count: entries.length, commands };
            }
            case "link_commands_to_entry":
            case "link_commands_to_session": {
              if (tj.failNextLink) { tj.failNextLink = false; throw new Error("link failed (injected failure)"); }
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
            case "create_session_with_commands": {
              if (tj.failNextCreate) { tj.failNextCreate = false; throw new Error("create failed (injected failure)"); }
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
            case "list_command_activity": return filterCommands(args.filters || {});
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
      return {
        found: true,
        ellipsis: getComputedStyle(text).textOverflow === "ellipsis",
        truncated: text.scrollWidth > text.clientWidth,
        withinList: text.getBoundingClientRect().right <= list.getBoundingClientRect().right + 1,
        noPageHScroll: document.documentElement.scrollWidth <= window.innerWidth,
      };
    });
    check("long command truncates without breaking layout", trunc.found && trunc.ellipsis && trunc.truncated && trunc.withinList && trunc.noPageHScroll, JSON.stringify(trunc));

    const failedStatus = await page.locator(".command-row", { hasText: "cargo test" }).locator(".command-status").first().textContent();
    check("failed row shows exit code", failedStatus.trim() === "✕ 1", JSON.stringify(failedStatus));
    await page.screenshot({ path: `${SHOTS}/activity-list.png` });

    // --- stars: markers, Important-only filter, manual star from detail
    const starCount = await page.locator(".command-star", { hasText: "★" }).count();
    check("starred rows show a star marker", starCount === 2, `got ${starCount}`);
    await page.locator(".filter-toggle").click();
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 2, null, { timeout: 5000 });
    check("Important filter narrows to starred rows", true);
    await page.locator(".filter-toggle").click();
    await page.waitForFunction(() => document.querySelectorAll(".command-row").length === 12, null, { timeout: 5000 });
    check("Important filter off restores all rows", true);
    await page.locator(".command-main", { hasText: "git pull" }).first().click();
    await page.locator(".detail h2").waitFor({ timeout: 5000 });
    await page.getByRole("button", { name: "☆ Star this command" }).click();
    await page.getByRole("button", { name: "★ Unstar this command" }).waitFor({ timeout: 5000 });
    check("detail star toggle flips to starred", true);
    await page.getByRole("button", { name: "← Back to Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    const starCountAfter = await page.locator(".command-star", { hasText: "★" }).count();
    check("starred row shows marker after manual star", starCountAfter === 3, `got ${starCountAfter}`);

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
    await page.locator(".detail h2").waitFor({ timeout: 5000 });
    check("detail shows command text", (await page.locator(".command-text-block").textContent()).includes("cargo test"));
    check("detail shows exit code 1", (await page.locator(".meta-table").textContent()).includes("exit code 1"));
    check("detail shows bash version", (await page.locator(".meta-table").textContent()).includes("bash 5.2.21"));
    check("detail shows duration not measured", (await page.locator(".meta-table").textContent()).includes("Not measured"));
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

    // --- search + selection
    await page.locator('input[aria-label="Search commands"]').fill("git");
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    n = await page.locator(".command-row").count();
    check("search narrows to git commands", n === 3, `got ${n}`);
    await page.locator('input[aria-label="Search commands"]').fill("");
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });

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

    // --- exclusion from detail: command pattern
    await page.locator(".command-main", { hasText: "npm run build" }).first().click();
    await page.locator(".detail h2").waitFor({ timeout: 5000 });
    await page.getByRole("button", { name: "Block commands like this" }).click();
    const draftVal = await page.locator("#exclusion-draft").inputValue();
    check("exclusion editor prefilled with command", draftVal === "npm run build", JSON.stringify(draftVal));
    const preview = await page.locator(".exclusion-editor .field-hint").first().textContent();
    check("exclusion preview shows match count", /Would match 1 of 10 commands/.test(preview), preview);
    await page.getByRole("button", { name: "Add to blocklist" }).click();
    const note = await page.locator(".detail .status-line").last().textContent();
    check("exclusion save confirms, future-only", /Added to the blocklist/.test(note) && /already captured are unchanged/.test(note), note);

    // --- exclusion from detail: directory (broad warning)
    await page.getByRole("button", { name: "← Back to Activity" }).click();
    await page.locator(".command-row").first().waitFor({ timeout: 5000 });
    await page.locator(".command-main", { hasText: "ls -la /private/tmp" }).first().click();
    await page.locator(".detail h2").waitFor({ timeout: 5000 });
    await page.getByRole("button", { name: "Block this directory" }).click();
    const dirDraft = await page.locator("#exclusion-draft").inputValue();
    check("directory editor prefilled with cwd", dirDraft === "/Users/chashu/secret-project", JSON.stringify(dirDraft));
    const dirPreview = await page.locator(".exclusion-editor .field-hint").first().textContent();
    check("directory preview counts prefix matches", /Would match 2 of 10 commands/.test(dirPreview), dirPreview);
    await page.getByRole("button", { name: "Add to blocklist" }).click();
    const dirNote = await page.locator(".detail .status-line").last().textContent();
    check("directory exclusion confirms", /Added to the blocklist/.test(dirNote), dirNote);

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

    // --- M1: link-panel candidate race + loading / false-empty states.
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
    await page.locator(".detail h2").waitFor({ timeout: 5000 });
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

    // --- session detail shows direct + inherited, deduplicated
    await page.locator(".nav-item", { hasText: "Experiments" }).click();
    await page.locator(".session-main", { hasText: "Move iCloud Photos to D:" }).click();
    await page.locator(".detail h2").waitFor({ timeout: 5000 });
    const npmRow = page.locator(".assoc-row", { hasText: "npm run build" });
    check("session lists the directly linked command once", (await npmRow.count()) === 1, `got ${await npmRow.count()}`);
    const npmText = await npmRow.textContent();
    check(
      "command linked both ways shows direct + via-entry sources",
      npmText.includes("Direct link") && npmText.includes("Via entry:") && npmText.includes("Fix the iCloud junction"),
      npmText,
    );
    const longRow = page.locator(".assoc-row", { hasText: "nocapture" });
    const longText = await longRow.textContent();
    check(
      "direct-only command shows no via-entry source",
      longText.includes("Direct link") && !longText.includes("Via entry:"),
      longText,
    );
    check(
      "command unlinked from the entry is gone from the session",
      (await page.locator(".assoc-row", { hasText: "Get-ChildItem" }).count()) === 0,
    );
    // Unlinking the direct link leaves the inherited one.
    await npmRow.getByRole("button", { name: "Unlink direct link" }).click();
    await page.waitForFunction(
      () => {
        const row = [...document.querySelectorAll(".assoc-row")].find((r) => r.textContent.includes("npm run build"));
        return row && !row.textContent.includes("Direct link") && row.textContent.includes("Via entry:");
      },
      null, { timeout: 5000 },
    );
    check("unlinking direct keeps the inherited association", true);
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
      () => document.querySelector(".detail h2")?.textContent === "Move iCloud Photos to D:",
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
      () => document.querySelector(".detail h2")?.textContent === "Move iCloud Photos to D:",
      null, { timeout: 5000 },
    );
    check("back from the entry returns to the session", true);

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

    // --- create session from selection: success opens the new session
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
      () => document.querySelector(".detail h2")?.textContent === "Smoke session",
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
