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
  registered, otherwise the raw hostname)
- Which integration wrote the record (e.g. `zsh-hook/1`)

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
  closed. Disabling does not delete already-captured commands.
- **Nothing leaves the machine.** No network, no telemetry, no
  analytics. Everything is local.
- **Leading space = private.** A command typed with a leading space
  is never recorded.
- **Built-in denylist.** The hooks skip a small list of
  credential-entry utilities (`passwd`, `aws configure`,
  `gcloud auth`, `az login`, `vault login`, `gh auth`, `npm login`,
  `docker login`, `security`). This is best-effort only.
- **Your exclusions.** In Settings you can add command substring
  patterns ("don't record any command containing `SECRET`") and
  directory prefixes ("don't record anything run under
  `/Users/you/secret-project`"). Excluded text never reaches the
  queue file.
- **Delete.** Any single command can be deleted from its detail
  view, and **Clear all** in the Activity view or Settings removes
  every captured command.

### Privacy limitations — read this

The denylist and exclusions cannot guarantee that no secret is ever
stored. A password or token typed as part of any other command — a
`curl` with an inline key, an environment variable on the command
line — is stored like any other command text. If you type a secret
into a terminal with collection on, assume it is in the database
until you delete that record. The queue file (`commands.jsonl`) and
the database are plaintext files in your application-data directory,
protected only by your disk encryption and OS account, like the rest
of TechJournal's data.

## Managing exclusions from a command

From any command's detail view (Activity → click a command):

- **Block commands like this** — opens an editor prefilled with the
  command's text. You can trim it before saving, and the view shows
  how many of the loaded commands the pattern would match, using the
  same substring matching the hooks use. A warning appears when the
  pattern is broad.
- **Block this directory** — same, prefilled with the command's
  working directory (prefix match), with a warning for shallow
  directories that would exclude a lot.

Rules apply to future collection only — they never delete commands
already captured. Review or remove them in Settings → Exclusions.
There is no allowlist; see `docs/DECISIONS.md` for the design
considered and why it was not built.

## Important commands (stars)

From **Settings → Important**, add command patterns (substring) or
directory prefixes. A command matching the lists is starred when it
is captured — starred rows show a ★ in Activity, and the "★ Important"
filter shows only starred commands. Stars are set at capture time:
changing the lists never changes stars on commands already captured.
To star or unstar a captured command, open its detail view and use
"Star this command" / "Unstar this command". Stars never change what
is collected, and they never delete anything.

## Installing and removing integrations

From **Settings → Shell integrations**, per shell:

- **Install** — writes the hook script and appends the marked block
  to the shell's startup file. Installing does not enable collection.
- **Remove** — deletes the block and the script. The rest of your
  startup file is left exactly as it was.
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
- **Queue cap.** The queue holds 5,000 lines. Past that, the oldest
  lines are dropped when the app drains, and the drain report says
  how many were dropped.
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
