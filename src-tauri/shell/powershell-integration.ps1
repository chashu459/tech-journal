# TechJournal command capture — PowerShell integration
# Managed by TechJournal (Settings > Activity). Reinstalling from the
# app rewrites this file; uninstalling removes it and the line that
# dot-sources it from the PowerShell profile(s). Do not edit the paths
# below by hand.
#
# What it does: the prompt function runs after each command finishes,
# so it reads the last history entry and appends one JSON line
# (command text, finish time, working directory, exit code) to the
# queue file. The app drains the queue into its database. Terminal
# output, keystrokes, and clipboard contents are never recorded.
# Collection is opt-in: the hook checks the state file first, and
# records nothing while collection is disabled or paused.
#
# Known limits: PowerShell cannot see when a command started, so
# duration is always null. Exit codes are approximate — $LASTEXITCODE
# is only set by native commands and can be stale after a cmdlet, so
# a cmdlet's outcome is recorded from $? with no exit code, and a
# native failure keeps its exit code. Commands typed with a leading
# space are never recorded.

$TechJournalIntegrationVersion = '__TECHJOURNAL_INTEGRATION_VERSION__'
$__TjDataDir = __TECHJOURNAL_DATA_DIR_PS__
$__TjQueueFile = Join-Path $__TjDataDir 'activity-queue\commands.jsonl'
$__TjStateFile = Join-Path $__TjDataDir 'config\shell\collection-state.ps1'

# One id per shell process, so commands from one terminal group together.
if (-not $global:TechJournalTerminalSessionId) {
    $global:TechJournalTerminalSessionId = [guid]::NewGuid().ToString()
}

function __Tj-RecordLastCommand {
    param($Code, $Ok)

    # Collection state: defaults are off (fail closed — no state file,
    # no capture). The app rewrites the state file whenever settings
    # change, so pausing/disabling works even while the app is closed.
    $TechJournalCollectionEnabled = $false
    $TechJournalCollectionPaused = $false
    $TechJournalExcludeCommands = @()
    $TechJournalExcludeDirectories = @()
    if (Test-Path $__TjStateFile) { . $__TjStateFile }
    if (-not $TechJournalCollectionEnabled -or $TechJournalCollectionPaused) { return }

    $hist = Get-History -Count 1
    if (-not $hist) { return }
    # The history id only changes when a new command was run, so
    # pressing Enter on an empty line records nothing.
    if ($hist.Id -eq $global:__TjLastHistoryId) { return }
    $global:__TjLastHistoryId = $hist.Id

    $cmd = $hist.CommandLine
    if ([string]::IsNullOrWhiteSpace($cmd)) { return }

    # A command typed with a leading space is private: never record it.
    if ($cmd.StartsWith(' ')) { return }

    # Don't record the line that dot-sources this integration itself.
    if ($cmd -match '^\.\s+.*powershell-integration\.ps1') { return }

    # Built-in denylist: credential-entry utilities whose arguments or
    # prompts routinely contain secrets. Best-effort only — it cannot
    # guarantee every secret is caught (see the docs).
    if ($cmd -match '^(passwd|security)(\s|$)' -or
        $cmd -match '^aws\s+configure(\s|$)' -or
        $cmd -match '^gcloud\s+auth(\s|$)' -or
        $cmd -match '^az\s+login(\s|$)' -or
        $cmd -match '^vault\s+login(\s|$)' -or
        $cmd -match '^gh\s+auth(\s|$)' -or
        $cmd -match '^npm\s+login(\s|$)' -or
        $cmd -match '^docker\s+login(\s|$)') { return }

    # User exclusions: substring match on the command, prefix match on
    # the working directory. Excluded text never reaches the queue file.
    foreach ($pat in $TechJournalExcludeCommands) {
        if ($cmd.Contains($pat)) { return }
    }
    foreach ($dir in $TechJournalExcludeDirectories) {
        if ($PWD.Path.StartsWith($dir, [System.StringComparison]::OrdinalIgnoreCase)) { return }
    }

    # Exit code is approximate (see the header comment): only trust
    # $LASTEXITCODE when it agrees with $?. Otherwise record the
    # outcome with no exit code.
    $status = 'unknown'
    $exitCode = $null
    if ($Ok) {
        $status = 'success'
        if ($Code -eq 0) { $exitCode = 0 }
    } else {
        $status = 'failed'
        if ($null -ne $Code -and $Code -ne 0) { $exitCode = $Code }
    }

    $record = [ordered]@{
        id = [guid]::NewGuid().ToString()
        device_identifier = [System.Environment]::MachineName
        command_text = $cmd
        occurred_at = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
        duration_ms = $null
        working_directory = $PWD.Path
        shell = 'powershell'
        shell_version = $PSVersionTable.PSVersion.ToString()
        exit_code = $exitCode
        status = $status
        terminal_session_id = $global:TechJournalTerminalSessionId
        source = "powershell-hook/$TechJournalIntegrationVersion"
    }
    $line = ($record | ConvertTo-Json -Compress)
    $queueDir = Split-Path $__TjQueueFile -Parent
    if (-not (Test-Path $queueDir)) {
        New-Item -ItemType Directory -Path $queueDir -Force | Out-Null
    }
    # AppendAllText with UTF-8 no-BOM: Add-Content -Encoding utf8
    # writes a BOM on Windows PowerShell 5.1.
    [System.IO.File]::AppendAllText(
        $__TjQueueFile, $line + "`n",
        [System.Text.UTF8Encoding]::new($false))
}

# Wrap the existing prompt function (if any) so the user's prompt is
# preserved. The hook runs first and never breaks the prompt: any
# failure is swallowed, and the original prompt is always returned.
if ((Test-Path Function:\prompt) -and -not (Test-Path Function:\__TjOriginalPrompt)) {
    Rename-Item Function:\prompt __TjOriginalPrompt -Force
}

function global:prompt {
    # Capture the finished command's outcome FIRST — anything before
    # this would clobber $? and $LASTEXITCODE.
    $tjCode = $global:LASTEXITCODE
    $tjOk = $?
    try { __Tj-RecordLastCommand -Code $tjCode -Ok $tjOk } catch { }
    if (Test-Path Function:\__TjOriginalPrompt) {
        return __TjOriginalPrompt
    }
    return "PS $($executionContext.SessionState.Path.CurrentLocation)$('>' * ($nestedPromptLevel + 1)) "
}
