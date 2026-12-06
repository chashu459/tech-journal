//! Shell integrations for terminal command capture.
//!
//! The hooks are small scripts the app installs into the user's shell
//! configuration. They never touch the database: each finished command
//! is appended as one JSON line to the queue file, and the app drains
//! it (see `db::Db::drain_command_queue`). The hooks check a state
//! file before recording anything, so disabling or pausing collection
//! takes effect even while the app is closed.
//!
//! Install is explicit and reversible: the script lives in the app's
//! `config/shell/` directory, and the shell's rc/profile file gains
//! one clearly-marked block that sources it. Uninstall removes the
//! block and the script and leaves the rest of the file untouched.
//!
//! The scripts are embedded at compile time (`include_str!`) and
//! written out with two placeholders substituted at install time:
//! `__TECHJOURNAL_DATA_DIR__` (the real data directory, shell-quoted
//! by the script's own quoting — the placeholder is replaced with the
//! raw path inside the script's single-quoted assignments) and
//! `__TECHJOURNAL_INTEGRATION_VERSION__`.

use crate::models::{CollectionSettings, ShellIntegrationStatus};
use crate::paths;
use std::path::{Path, PathBuf};

/// Version of the integration scripts this build ships. Bumped when a
/// script changes, so the Settings view can tell the user an installed
/// integration is outdated.
/// Bump this when a hook script changes, so Settings can prompt
/// users to reinstall. Version 2: canonical device identity (G3)
/// and the G6 matching fixes (case-sensitive PowerShell matching,
/// directory-boundary semantics, bash leading-space privacy).
pub const BUNDLED_INTEGRATION_VERSION: &str = "2";

const ZSH_SCRIPT: &str = include_str!("../shell/zsh-integration.zsh");
const BASH_SCRIPT: &str = include_str!("../shell/bash-integration.bash");
const POWERSHELL_SCRIPT: &str = include_str!("../shell/powershell-integration.ps1");

/// Start/end markers for the block install appends to an rc/profile
/// file. Everything between (and including) these lines is owned by
/// TechJournal; uninstall removes exactly that block.
pub const BLOCK_START: &str = "# >>> TechJournal command capture >>>";
pub const BLOCK_END: &str = "# <<< TechJournal command capture <<<";

/// Shell ids with an integration, in the order Settings lists them.
pub const INTEGRATION_SHELLS: [&str; 4] = ["zsh", "bash", "powershell", "cmd"];

pub fn shell_label(shell: &str) -> &'static str {
    match shell {
        "zsh" => "Zsh (macOS)",
        "bash" => "Bash (macOS)",
        "powershell" => "PowerShell (Windows)",
        "cmd" => "Command Prompt (Windows)",
        _ => "Unknown shell",
    }
}

fn script_filename(shell: &str) -> Option<&'static str> {
    match shell {
        "zsh" => Some("zsh-integration.zsh"),
        "bash" => Some("bash-integration.bash"),
        "powershell" => Some("powershell-integration.ps1"),
        _ => None,
    }
}

fn script_template(shell: &str) -> Option<&'static str> {
    match shell {
        "zsh" => Some(ZSH_SCRIPT),
        "bash" => Some(BASH_SCRIPT),
        "powershell" => Some(POWERSHELL_SCRIPT),
        _ => None,
    }
}

/// The rc/profile files an integration hooks into, for this OS.
/// * zsh: `~/.zshrc` (a set `$ZDOTDIR` moves it — see the docs).
/// * bash: macOS login shells read `~/.bash_profile`, not
///   `~/.bashrc`; Linux uses `~/.bashrc`.
/// * PowerShell: both the PowerShell 7 (`PowerShell/`) and Windows
///   PowerShell 5.1 (`WindowsPowerShell/`) profile paths, under the
///   user's Documents folder.
pub fn rc_paths_for(shell: &str, home_dir: &Path) -> Vec<PathBuf> {
    match shell {
        "zsh" => vec![home_dir.join(".zshrc")],
        "bash" => {
            if std::env::consts::OS == "macos" {
                vec![home_dir.join(".bash_profile")]
            } else {
                vec![home_dir.join(".bashrc")]
            }
        }
        "powershell" => {
            // Standard location (~/Documents). A relocated Documents
            // folder needs a manual install — see the docs.
            let documents = home_dir.join("Documents");
            vec![
                documents
                    .join("PowerShell")
                    .join("Microsoft.PowerShell_profile.ps1"),
                documents
                    .join("WindowsPowerShell")
                    .join("Microsoft.PowerShell_profile.ps1"),
            ]
        }
        _ => Vec::new(),
    }
}

/// Whether an integration can be installed for this shell on this OS.
/// PowerShell needs Windows; CMD has no hook mechanism at all in
/// Phase 1 (see docs/DECISIONS.md).
pub fn integration_supported(shell: &str) -> (bool, Option<String>) {
    match shell {
        "zsh" | "bash" => (true, None),
        "powershell" => {
            if std::env::consts::OS == "windows" {
                (true, None)
            } else {
                (
                    false,
                    Some("PowerShell integration can only be installed on Windows".to_string()),
                )
            }
        }
        "cmd" => (
            false,
            Some("Command Prompt has no shell-hook mechanism; use PowerShell instead".to_string()),
        ),
        _ => (false, Some(format!("unknown shell '{shell}'"))),
    }
}

fn script_path(shell: &str, shell_dir: &Path) -> Option<PathBuf> {
    script_filename(shell).map(|f| shell_dir.join(f))
}

/// The source line install appends inside the block, for one rc file.
/// Single-quoted, so `$`, backticks, and quotes in the path cannot
/// interpolate when the rc file is sourced.
fn source_line(shell: &str, shell_dir: &Path) -> Option<String> {
    let script = script_path(shell, shell_dir)?;
    match shell {
        "powershell" => Some(format!(". {}", ps_single_quote(&script.to_string_lossy()))),
        _ => Some(format!(
            "source {}",
            shell_single_quote(&script.to_string_lossy())
        )),
    }
}

/// Render the integration script with install-time placeholders
/// substituted: the real data directory and the bundled version.
/// `data_dir` is a parameter (rather than `paths::app_data_dir()`)
/// so tests can render against a temporary directory.
///
/// The data directory is substituted already quoted, because the
/// path is baked into the script text: `__TECHJOURNAL_DATA_DIR_SH__`
/// (single-quoted, POSIX escaping, for the zsh/bash scripts) and
/// `__TECHJOURNAL_DATA_DIR_PS__` (single-quoted, PowerShell
/// escaping, for the PowerShell script).
pub fn render_script(shell: &str, data_dir: &Path) -> Option<String> {
    let template = script_template(shell)?;
    let dir = data_dir.to_string_lossy();
    Some(
        template
            .replace("__TECHJOURNAL_DATA_DIR_SH__", &shell_single_quote(&dir))
            .replace("__TECHJOURNAL_DATA_DIR_PS__", &ps_single_quote(&dir))
            .replace(
                "__TECHJOURNAL_INTEGRATION_VERSION__",
                BUNDLED_INTEGRATION_VERSION,
            ),
    )
}

/// Read the installed version out of a written script file. The
/// zsh/bash scripts declare `TECHJOURNAL_INTEGRATION_VERSION=<n>`;
/// the PowerShell script declares
/// `$TechJournalIntegrationVersion = '<n>'` (M13 — the old parser
/// only recognised the first form, so Settings never reported a
/// PowerShell version). None when the file is missing or has no
/// version line.
pub fn installed_script_version(shell: &str, shell_dir: &Path) -> Option<String> {
    let path = script_path(shell, shell_dir)?;
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("TECHJOURNAL_INTEGRATION_VERSION=") {
            let v = v.trim().trim_matches('"').trim_matches('\'');
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
        if let Some(v) = line.strip_prefix("$TechJournalIntegrationVersion = ") {
            let v = v.trim().trim_matches('"').trim_matches('\'');
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// Full status of one integration, for the Settings view.
/// `shell_dir` is the app's `config/shell/` directory (a parameter
/// so tests can point it at a temporary directory).
pub fn shell_integration_status(
    shell: &str,
    home_dir: &Path,
    shell_dir: &Path,
) -> ShellIntegrationStatus {
    let (supported, support_note) = integration_supported(shell);
    let script = script_path(shell, shell_dir)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let rc_paths: Vec<String> = rc_paths_for(shell, home_dir)
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    let script_exists = script_path(shell, shell_dir)
        .map(|p| p.exists())
        .unwrap_or(false);
    let sourced = rc_paths_for(shell, home_dir)
        .iter()
        .any(|rc| rc_block_present(rc));
    ShellIntegrationStatus {
        shell: shell.to_string(),
        label: shell_label(shell).to_string(),
        installed: script_exists && sourced,
        installed_version: installed_script_version(shell, shell_dir),
        bundled_version: BUNDLED_INTEGRATION_VERSION.to_string(),
        script_path: script,
        rc_paths,
        supported,
        support_note,
    }
}

pub fn list_shell_integrations(home_dir: &Path, shell_dir: &Path) -> Vec<ShellIntegrationStatus> {
    INTEGRATION_SHELLS
        .iter()
        .map(|s| shell_integration_status(s, home_dir, shell_dir))
        .collect()
}

/// A line with its trailing `\n` and `\r` stripped, for marker
/// comparison. Works on raw bytes, so non-UTF-8 content is fine.
fn trim_line_end(line: &[u8]) -> &[u8] {
    let mut end = line.len();
    while end > 0 && (line[end - 1] == b'\n' || line[end - 1] == b'\r') {
        end -= 1;
    }
    &line[..end]
}

fn rc_block_present(rc_path: &Path) -> bool {
    match std::fs::read(rc_path) {
        // Match on the full marker line: a stray copy of the marker
        // text inside a comment must not count as an installed block.
        Ok(bytes) => bytes
            .split(|&b| b == b'\n')
            .any(|line| trim_line_end(line) == BLOCK_START.as_bytes()),
        Err(_) => false,
    }
}

/// Copy `bytes` (the current contents of `path`) to
/// `<path>.techjournal.bak`, with the same permissions as `path`
/// on Unix. Overwrites any previous backup: the backup is the state
/// just before the latest modification, for manual recovery.
fn backup_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let backup = PathBuf::from(format!("{}.techjournal.bak", path.display()));
    crate::atomic_file::write_atomic(&backup, bytes)?;
    #[cfg(unix)]
    if let Ok(meta) = std::fs::metadata(path) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            &backup,
            std::fs::Permissions::from_mode(meta.permissions().mode()),
        );
    }
    Ok(())
}

fn append_block(rc_path: &Path, block: &str) -> std::io::Result<()> {
    if let Some(parent) = rc_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if rc_block_present(rc_path) {
        return Ok(());
    }
    // A read failure is an error, never an empty file: a
    // non-UTF-8 rc file (or an unreadable one) must not be
    // replaced with just the TechJournal block.
    let existing = match std::fs::read(rc_path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    if !existing.is_empty() {
        backup_file(rc_path, &existing)?;
    }
    let mut out = existing;
    if !out.is_empty() && !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    out.extend_from_slice(block.as_bytes());
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    crate::atomic_file::write_atomic_preserving_permissions(rc_path, &out)
}

/// Remove the TechJournal block from an rc/profile file, leaving
/// everything else byte-for-byte identical. A missing file, or a
/// file without the block, is a no-op. A start marker without its
/// end marker is an error, not a deletion to end-of-file: the file
/// is left untouched so the user can fix the stray marker by hand.
fn remove_block(rc_path: &Path) -> std::io::Result<()> {
    let bytes = match std::fs::read(rc_path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut out: Vec<u8> = Vec::new();
    let mut in_block = false;
    let mut changed = false;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        let trimmed = trim_line_end(line);
        if trimmed == BLOCK_START.as_bytes() {
            in_block = true;
            changed = true;
            continue;
        }
        if in_block {
            if trimmed == BLOCK_END.as_bytes() {
                in_block = false;
            }
            continue;
        }
        out.extend_from_slice(line);
    }
    if in_block {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "{} contains a TechJournal block start marker without its end marker; refusing to modify it — remove the stray marker by hand, then uninstall again",
                rc_path.display()
            ),
        ));
    }
    if changed {
        backup_file(rc_path, &bytes)?;
        crate::atomic_file::write_atomic_preserving_permissions(rc_path, &out)?;
    }
    Ok(())
}

/// Install (or re-install, updating the script) one integration.
/// Writes the script, then appends the source block to each rc file
/// that does not already have it. Never touches anything outside the
/// block. Returns the post-install status.
pub fn install_shell_integration(
    shell: &str,
    home_dir: &Path,
    shell_dir: &Path,
) -> Result<ShellIntegrationStatus, String> {
    let (supported, note) = integration_supported(shell);
    if !supported {
        return Err(note.unwrap_or_else(|| format!("shell '{shell}' is not supported")));
    }
    let script = render_script(shell, &paths::app_data_dir())
        .ok_or_else(|| format!("no integration script for shell '{shell}'"))?;
    let script_file = script_path(shell, shell_dir)
        .ok_or_else(|| format!("no integration script for shell '{shell}'"))?;
    if let Some(parent) = script_file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Atomic write: a crash mid-install must not leave a truncated
    // script. Owner-only permissions: the script contains the data
    // directory path and is sourced by the user's shell.
    crate::atomic_file::write_atomic(&script_file, script.as_bytes()).map_err(|e| e.to_string())?;
    let _ = crate::paths::restrict_file_permissions(&script_file);
    let line = source_line(shell, shell_dir)
        .ok_or_else(|| format!("no integration script for shell '{shell}'"))?;
    let block = format!("{BLOCK_START}\n{line}\n{BLOCK_END}\n");
    for rc in rc_paths_for(shell, home_dir) {
        append_block(&rc, &block).map_err(|e| e.to_string())?;
    }
    Ok(shell_integration_status(shell, home_dir, shell_dir))
}

/// Uninstall one integration: remove the block from every rc file
/// and delete the script. Idempotent — uninstalling something that
/// is not installed succeeds and changes nothing.
pub fn uninstall_shell_integration(
    shell: &str,
    home_dir: &Path,
    shell_dir: &Path,
) -> Result<ShellIntegrationStatus, String> {
    for rc in rc_paths_for(shell, home_dir) {
        remove_block(&rc).map_err(|e| e.to_string())?;
    }
    if let Some(script_file) = script_path(shell, shell_dir) {
        if script_file.exists() {
            std::fs::remove_file(&script_file).map_err(|e| e.to_string())?;
        }
    }
    Ok(shell_integration_status(shell, home_dir, shell_dir))
}

// ---------------------------------------------------------- state files
/// Single-quote a value for POSIX shell: wrap in single quotes,
/// escaping embedded single quotes. Used for the state file the
/// zsh/bash hooks source.
pub fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Single-quote a value for PowerShell: wrap in single quotes,
/// doubling embedded single quotes.
pub fn ps_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Content of `collection-state.sh`, sourced by the zsh/bash hooks
/// before each command. Deliberately plain assignments (no logic)
/// so both shells parse it identically.
pub fn collection_state_sh_content(settings: &CollectionSettings) -> String {
    let commands: Vec<String> = settings
        .exclude_commands
        .iter()
        .map(|p| shell_single_quote(p))
        .collect();
    let directories: Vec<String> = settings
        .exclude_directories
        .iter()
        .map(|p| shell_single_quote(p))
        .collect();
    format!(
        "# Managed by TechJournal — rewritten whenever collection settings change.\n\
         # Sourced by the zsh/bash integrations before each command. Do not edit by hand.\n\
         TECHJOURNAL_COLLECTION_ENABLED={}\n\
         TECHJOURNAL_COLLECTION_PAUSED={}\n\
         TECHJOURNAL_EXCLUDE_COMMANDS=({})\n\
         TECHJOURNAL_EXCLUDE_DIRECTORIES=({})\n",
        if settings.enabled { 1 } else { 0 },
        if settings.paused { 1 } else { 0 },
        commands.join(" "),
        directories.join(" "),
    )
}

/// Content of `collection-state.ps1`, dot-sourced by the PowerShell
/// hook before each command.
pub fn collection_state_ps1_content(settings: &CollectionSettings) -> String {
    let commands: Vec<String> = settings
        .exclude_commands
        .iter()
        .map(|p| ps_single_quote(p))
        .collect();
    let directories: Vec<String> = settings
        .exclude_directories
        .iter()
        .map(|p| ps_single_quote(p))
        .collect();
    format!(
        "# Managed by TechJournal — rewritten whenever collection settings change.\r\n\
         # Dot-sourced by the PowerShell integration before each command. Do not edit by hand.\r\n\
         $TechJournalCollectionEnabled = ${}\r\n\
         $TechJournalCollectionPaused = ${}\r\n\
         $TechJournalExcludeCommands = @({})\r\n\
         $TechJournalExcludeDirectories = @({})\r\n",
        if settings.enabled { "true" } else { "false" },
        if settings.paused { "true" } else { "false" },
        commands.join(", "),
        directories.join(", "),
    )
}

/// (Re)write both hook state files from the current settings.
/// Called on app startup and after every settings change, so the
/// hooks always see the latest enabled/paused/exclusion state —
/// even when the app itself is not running.
pub fn write_collection_state_files(
    settings: &CollectionSettings,
    shell_dir: &Path,
) -> std::io::Result<()> {
    std::fs::create_dir_all(shell_dir)?;
    // Atomic writes: a hook sources these files before every
    // command, so a torn write could be read mid-rewrite (a hook
    // seeing `ENABLED=1` before the exclusion arrays are written
    // would record commands that should have been excluded). Owner-
    // only permissions: exclusion patterns can themselves contain
    // secrets (e.g. a token substring).
    let sh = shell_dir.join("collection-state.sh");
    crate::atomic_file::write_atomic(&sh, collection_state_sh_content(settings).as_bytes())?;
    let _ = crate::paths::restrict_file_permissions(&sh);
    let ps = shell_dir.join("collection-state.ps1");
    crate::atomic_file::write_atomic(&ps, collection_state_ps1_content(settings).as_bytes())?;
    let _ = crate::paths::restrict_file_permissions(&ps);
    Ok(())
}
