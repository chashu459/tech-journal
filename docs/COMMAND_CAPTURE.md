# Terminal Command Capture

TechJournal can record the commands you run in interactive terminal
sessions, so you don't have to manually document every command. This
is Phase 1 of automated activity collection: terminal commands only.
No filesystem, registry, service, or system monitoring exists yet,
and none is planned in this milestone.

## Supported shells

| Shell | OS | Status |
|---|---|---|
| Zsh | macOS | Implemented and tested (see below) |
| Bash | macOS | Implemented and tested (see below) |
| PowerShell | Windows | Implemented, **not yet verified live** — see "Manual verification" |
| Command Prompt (CMD) | Windows | **Not supported** — CMD has no shell-hook mechanism short of a console-hook binary. Use PowerShell. |

Zsh and Bash were verified with real interactive shell processes on
a Linux VM running the same scripts that ship on macOS (zsh 5.9,
bash 5.2). The macOS install paths (`~/.zshrc`,
`~/.bash_profile`) and the macOS hostname lookup (`scutil --get
LocalHostName`) have not been run on a Mac yet — see "Manual
verification".

## How collection works

1. You enable collection in **Settings** (off by default) and install
   a shell integration for each shell you use.
2. Installing writes a small hook script to
   `TechJournal/config/shell/` and appends a short marked block to
   your shell's startup file (`~/.zshrc`, `~/.bash_profile` on macOS,
   `~/.bashrc` on Linux, your PowerShell profile on Windows). The
   rest of your configuration is untouched.
3. After each command finishes, the hook appends one JSON line to
   `TechJournal/activity-queue/commands.jsonl` — the queue file.
   The hook never touches the database.
4. The app drains the queue into its database when it starts and
   every 30 seconds while it is open. Commands run while the app was
   closed are picked up on the next launch.

The sidebar shows a teal dot next to **Activity** while collection
is active.

## Exactly what is collected

Per finished command:

- Command text (as typed)
- When it finished (UTC)
- Working directory
- Shell name and version
- Exit code and outcome (success / failed / unknown)
- Duration, when the shell can measure it (zsh only)
- The device (resolved to your registered device when the machine is
  registered, otherwise the raw hostname — see "Device identity"
  below)
- Which integration wrote the record (e.g. `zsh-hook/2`)

Commands list newest first; commands that finished in the same
second appear in the order they were drained (see "Known
limitations" for what historical ordering can and cannot
reconstruct).

## Device identity

A device is identified for matching by its **canonical hostname**:
lowercase, with one trailing `.local` stripped (`MacBook.local` and
`MACBOOK` are both `macbook`). The app and the hooks use the same
rule and the same precedence — on macOS `scutil --get LocalHostName`
first, `hostname` only as a fallback — so the identifier a hook
reports matches the identifier the app registered.

- **Registration.** "Register this Mac" (Devices page) stores the
  canonical hostname as `device_identifier` and the hostname exactly
  as reported as `raw_identifier` (for display and troubleshooting).
  Re-registering finds the existing row by canonical form and
  refreshes it instead of creating a duplicate; a row registered
  before canonicalisation has its identifier normalised in place,
  keeping the old value as its raw identifier. Historical commands
  are never reassigned — the device row id never changes.
- **Two machines, one hostname.** If two physical machines share a
  hostname, their commands merge under the oldest registration.
  A stable per-installation device UUID is the planned long-term fix
  (designed, not yet implemented — see `docs/DECISIONS.md`).
- **Linux.** Device registration only works on macOS and Windows;
  on Linux it fails with a clear message and registers nothing.
  Commands captured on an unregistered machine are still stored,
  with the raw hostname and no device link, and registering later
  does not retroactively link them.

## What captured commands are (and are not)

A captured command is a record that the command ran — nothing more.
It is **not** a verified configuration change, a journal entry, or
proof that anything worked: a command can fail, be a dry run, or
have no lasting effect, and the capture cannot tell the difference.
Commands you type into a journal entry yourself are your own notes,
not captured activity, and they are never executed. When you later
associate commands with entries or sessions, the association is
your claim that the command belongs to that work — the capture
alone does not make it so.

## What is deliberately not collected

- Terminal output (stdout/stderr)
- Keystrokes or partially typed commands
- Clipboard contents
- Terminal screen contents
- Commands from non-interactive scripts or background processes

A command is recorded when it finishes, never while you type it.

## Privacy and control

- **Opt-in.** Collection is off until you enable it in Settings.
- **Pause / disable.** Pausing stops recording temporarily;
  disabling stops it until you re-enable. Both take effect via a
  state file the hooks read, so they work even while the app is
  closed. Disabling does not delete already-captured commands — and
  it does not discard commands already waiting in the queue file:
  lines captured while collection was on are still drained into the
  database on the next launch. (Ingestion does not check whether
  collection is currently enabled; the hooks are the ones that stop
  writing.)
- **Nothing leaves the machine.** No network, no telemetry, no
  analytics. Everything is local.
- **Leading space = private.** A command typed with a leading space
  is never recorded. Zsh checks the line `preexec` receives (which
  keeps the space); bash checks the raw history line before
  stripping whitespace; PowerShell checks the history entry. With
  `HISTCONTROL=ignorespace` (bash) the shell itself drops the line
  from history, so the hook never sees it — same outcome. Note the
  converse: `HISTCONTROL=ignoredups` / `erasedups` can also hide
  commands from history, so a repeated command may not be recorded.
- **Built-in denylist.** The hooks skip a small list of
  credential-entry utilities (`passwd`, `aws configure`,
  `gcloud auth`, `az login`, `vault login`, `gh auth`, `npm login`,
  `docker login`, `security`). This is best-effort only — see
  "Privacy limitations" for the bypasses.
- **Your exclusions.** In Settings you can add command substring
  patterns ("don't record any command containing `SECRET`") and
  directory patterns ("don't record anything run under
  `/Users/you/secret-project`"). A directory pattern matches the
  exact directory and its descendants — `/Users/you/secret` does
  **not** match `/Users/you/secret-project` (a sibling sharing a
  prefix). Matching is case-sensitive everywhere: `SECRET` does not
  match `secret`, and `Passwd` does not match the `passwd` denylist
  entry. Excluded text never reaches the queue file.
- **Delete.** Any single command can be deleted from its detail
  view, and **Clear all** in the Activity view or Settings removes
  every captured command **and** every command still waiting in the
  queue file, so nothing reappears on the next drain.

### Privacy limitations — read this

The denylist and exclusions cannot guarantee that no secret is ever
stored. A password or token typed as part of any other command — a
`curl` with an inline key, an environment variable on the command
line — is stored like any other command text. If you type a secret
into a terminal with collection on, assume it is in the database
until you delete that record. The queue file (`commands.jsonl`) and
the database are plaintext files in your application-data directory
— TechJournal does not encrypt them. On macOS/Linux they are
protected from other local users by restrictive Unix permissions:
directories 0700, files 0600. The app tightens the whole data tree
at every launch, so files created by an older version — or by a hook
before the app first ran — are fixed on next launch; the database
file is set 0600 when opened, the queue file after each drain, and
the hook state files and installed scripts after they are written.
Attachments you add keep their own permissions and are outside this
hardening. On Windows the app does not manage ACLs itself and relies
on your Windows profile permissions; that has not been verified.
None of this is encryption: anyone who can read your disk (or your
unlocked account) can read the files, so disk encryption and your OS
account remain the real protection against that.

Concrete denylist bypasses (the list matches the command as typed,
from the start of the line):

- `sudo passwd` / `sudo aws configure` — the denylist matches the
  first word(s), so a `sudo` prefix slips past it.
- `env TOKEN=… curl …` / `TOKEN=… npm run deploy` — a secret passed
  as an environment assignment on the command line is not a denylisted
  utility at all.
- `xargs passwd`, `echo hunter2 | passwd --stdin` — the credential
  utility is not the first word.
- `AWS_CONFIGURE=1 aws configure` — same idea: the denylisted words
  are present, but not at the start.

If a command contains a secret, the reliable protections are the
leading-space convention, a command exclusion for the secret's
name, or deleting the record afterwards — not the denylist.

## Managing exclusions from Activity

Select one or more commands in Activity and use the toolbar:

- **Block command…** — opens a panel prefilled with the command's
  text for a single selection (blank for several — one pattern
  cannot be the prefill of several different commands). You can
  edit it before saving, and the panel shows how many of the loaded
  commands the pattern would match, using the same substring
  matching the hooks use, with a warning when the pattern is broad.
- **Block directory…** — same, prefilled with the selection's
  common working directory (prefix match), with a warning for
  shallow directories that would exclude a lot. It is only offered
  when every selected command shares the same non-empty working
  directory — a missing directory, or two different ones, disables
  it.
- **Ignore command…** — same, prefilled with the command's first
  token for a single selection (blank for several), using
  token-prefix matching (see the Ignore list section).

Rules apply to future collection only — they never delete commands
already captured. Review or remove them in Settings → Exclusions.
There is no allowlist; see `docs/DECISIONS.md` for the design
considered and why it was not built. The preview counts use the same
matching the hooks use (substring on command text, directory-boundary
match on working directory, case-sensitive), over the commands
currently loaded in the Activity list.

## Pattern matching semantics

Three different rules, depending on the list. All matching is
case-sensitive everywhere — `SECRET` never matches `secret`, and
`Passwd` never matches the `passwd` denylist entry.

- **Built-in denylist — anchored at the start of the command.**
  It matches the first word (or first two words) of the command as
  typed: `passwd`, `aws configure`, `gcloud auth`, `az login`,
  `vault login`, `gh auth`, `npm login`, `docker login`,
  `security`. The shells implement the anchor slightly differently:
  zsh/bash use shell `case` globs (`passwd*`, `aws\ configure*`),
  which match anything starting with those characters — `passwdfoo`
  matches, because there is no token boundary. PowerShell uses
  `-cmatch` regexes requiring whitespace or end-of-line after the
  matched words (`^(passwd|security)(\s|$)`), so `passwdfoo` does
  **not** match there. That is a known minor inconsistency between
  shells; the denylist is best-effort either way, and the bypasses
  above apply to both.
- **Your command exclusions (the block list) — unanchored
  substring.** A pattern matches if it appears anywhere in the
  command text, with no token boundaries: `secret` matches
  `topsecret` and `echo $SECRET_KEY`. The rule is identical in
  every layer — zsh/bash `case *"$pat"*`, PowerShell
  `$cmd.Contains(...)` (ordinal), the Rust backend's `str::contains`
  (used for the important lists too), and the Activity preview's
  `.includes`. Note the asymmetry with the denylist: a block pattern
  `passwd` also matches `sudo passwd`, because the substring can
  start anywhere — which is why a block pattern is the reliable
  tool for a secret the denylist misses.
- **Your directory exclusions — exact directory or descendant.**
  A pattern matches the directory itself or anything under it;
  `/Users/you/secret` does **not** match the sibling
  `/Users/you/secret-project`. Identical in every layer (hooks,
  Rust `matches_directory_pattern`, Activity preview).
- **Important lists — same as the exclusions.** Command patterns
  are substring matches, directory patterns use the boundary rule,
  evaluated once at ingestion; changing the lists never changes
  stars on commands already captured.

The Ignore list (below) deliberately uses a fourth rule —
command-token prefix matching — because substring matching is too
blunt for hiding routine commands: ignoring `ls` by substring
would also hide `gls` and `false`. See the Ignore list section.

## Ignore list

From **Settings → Ignore**, add command patterns for routine
commands you do not want cluttering the Activity view (`ls`, `cd`,
`pwd`, `git fetch`). Ignored commands are **still captured and
stored** — they are only hidden from the normal Activity view, and
you can see them again with the "Show ignored" toggle in Activity.
This is the difference from the block list: blocked commands are
never recorded at all, ignored commands are recorded but hidden.

Matching is **command-token prefix matching**, not substring:

- The command and the pattern are both split into tokens on
  whitespace, respecting single and double quotes (a quoted segment
  is one token; the quotes themselves are not part of the token).
- A pattern matches when its tokens match the beginning of the
  command's tokens, token for token, case-sensitively.
- Arguments after the matched prefix do not affect the match.

| Pattern | Command | Match |
|---|---|---|
| `ls` | `ls -la` | Yes |
| `ls` | `gls -la` | No |
| `git fetch` | `git fetch origin` | Yes |
| `git fetch` | `git pull origin` | No |
| `git fetch` | `git fetch-all` | No |
| `git` | `git status` | Yes |

So you can ignore `git fetch` without hiding `git pull`. Two
limits of the tokenizer, by design: it does not strip a leading
`sudo` or an environment assignment, so `sudo passwd` does not
match the pattern `passwd` (use `sudo passwd` as the pattern); and
it does not split pipelines or `&&` chains, so a pattern only ever
matches the first command in the line. The toolbar's "Ignore
command…" action prefills the command's first token — the
executable — and its live preview shows exactly which loaded
commands the pattern would hide, so you can extend it (e.g. to
`git fetch`) before saving.

Ignore patterns live in the same Settings store as the block and
important lists. The shell hooks never see them: nothing is
excluded at capture time, so the hooks need no ignore state, and a
backup restores them with the rest of the settings.

## Important commands (stars)

From **Settings → Important**, add command patterns (substring) or
directory prefixes. A command matching the lists is starred when it
is captured — starred rows show a ★ in Activity, and the "★ Important"
filter shows only starred commands. Stars are set at capture time:
changing the lists never changes stars on commands already captured.
To star or unstar a captured command, click the star button on its
Activity row (★/☆). Stars never change what is collected, and they
never delete anything.

## Installing and removing integrations

From **Settings → Shell integrations**, per shell:

- **Install** — writes the hook script and appends the marked block
  to the shell's startup file. Installing does not enable collection.
- **Remove** — deletes the block and the script. The rest of your
  startup file is left exactly as it was. Removing does **not**
  clear the queue file: commands already captured wait there and
  are drained on the next launch. And a shell that is already
  running keeps the old hook loaded in memory — it keeps recording
  until that shell exits. Start a new session (or exit the old
  ones) for the removal to take full effect.
- **Update** — appears when the installed script is older than the
  version the app ships. Re-installing updates the script without
  duplicating the block.

Start a new terminal session (or re-source your startup file) after
installing; existing sessions don't pick up the hook.

## Known limitations

- **Bash has no duration.** Bash cannot see when a command started,
  so `duration_ms` is always empty for bash. Zsh measures it;
  PowerShell does not.
- **PowerShell exit codes are approximate.** `$LASTEXITCODE` is only
  set by native commands and can be stale after a cmdlet, so a
  cmdlet's outcome is recorded from `$?` with no exit code.
- **Bash multiline commands** are stored as one history entry; the
  recorded text contains the embedded newlines.
- **Bash with `HISTCONTROL` set** may hide commands from history
  (e.g. `ignorespace` hides leading-space commands — consistent with
  the privacy convention — but `ignoredups`/`erasedups` can also
  affect what is recorded).
- **Zsh with `$ZDOTDIR` set** reads its startup file from that
  directory, not `~/.zshrc` — install there manually if you use
  `ZDOTDIR`.
- **macOS Bash** reads `~/.bash_profile` for login shells, not
  `~/.bashrc`. The installer targets `~/.bash_profile` on macOS.
  If your Terminal runs non-login shells, source `~/.bash_profile`
  from `~/.bashrc` yourself, or install the block in `~/.bashrc`
  manually.
- **A command containing a raw control character** (other than
  newline, tab, CR) is written as-is and the app rejects that line
  (counted invalid on drain). This is vanishingly rare in typed
  commands.
- **No command length cap.** Commands are stored in full — the old
  8,000-character rejection was removed in the Command Capture &
  Session Workflow Improvements milestone (see `docs/DECISIONS.md`):
  the hooks never truncate, the queue has no per-line length cap,
  and SQLite TEXT has no practical limit here. A truncated command
  would be a misleading record.
- **Queue cap, overflow, and invalid lines.** The queue holds 5,000
  lines. Past that, the oldest lines are dropped when the app
  drains, and the drain report says how many were dropped. Invalid
  lines (malformed JSON, failed validation, non-UTF-8) are counted
  and consumed — never stored, never left to poison the queue. A
  partial line (a hook still writing it when the drain runs) is
  left for the next drain. The Activity view shows the latest drain
  report when anything was ingested, skipped, or dropped, and shows
  a warning when a background drain fails outright.
- **Same-second ordering.** Commands that finished in the same
  second list in drain order (newest drain first). For commands
  captured before this fix, the order was reconstructed from
  insertion order (`rowid`) — drain order, not true execution order
  within one batch. Commands from different seconds always sort by
  time.
- **Unregistered devices.** Commands from a machine that isn't
  registered yet are stored with the raw hostname and no device link.
  Registering the machine later does not retroactively link them.

## Manual verification

### macOS (zsh / bash) — run on your Mac

1. Open TechJournal, go to **Settings**, enable collection, install
   the Zsh integration.
2. Open a new Terminal window and run:
   `echo hello-capture-test` then `false` then `cd /tmp && pwd`.
3. Wait up to 30 seconds (or click **Refresh** in the Activity view).
4. The Activity list should show all three commands, with `false`
   marked Failed (exit 1) and the right working directories.
5. Run `echo SECRET-test` after adding `SECRET` to the command
   exclusions — it must not appear.
6. Run ` aws configure` (leading space) — it must not appear.
7. In Settings, pause collection, run another command — it must not
   appear. Resume, run another — it appears.
8. Uninstall the integration, then check `~/.zshrc`: the marked
   block is gone and the rest of the file is unchanged.

### Windows (PowerShell) — run on a Windows machine

1. In Settings, install the PowerShell integration. Check that both
   profile files (PowerShell 7 and Windows PowerShell 5.1 under
   Documents) gained the dot-source line, and that no other content
   changed.
2. Open a new PowerShell window and run a native command
   (`ping -n 1 127.0.0.1`) and a cmdlet (`Get-Date`), plus a failing
   native command.
3. Wait up to 30 seconds (or Refresh). All three should appear; the
   cmdlet should show outcome Success/Failed with no exit code.
4. Test pause, exclusions, and uninstall as on macOS. Note any
   execution-policy prompt: the profile may need
   `Set-ExecutionPolicy RemoteSigned -Scope CurrentUser` once.
