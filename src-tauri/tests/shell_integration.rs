//! Shell integrations: install/uninstall mechanics, state files,
//! and live capture with real zsh/bash processes. All file work
//! happens in temporary directories; the real home directory and
//! the real app data directory are never touched.
//!
//! PowerShell has no live test here: there is no PowerShell or
//! Windows on this VM. Its script is checked for template
//! substitution only, and must be verified manually on Windows —
//! see docs/COMMAND_CAPTURE.md.

mod common;

use common::open_test_db;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tech_journal::models::{CollectionSettings, QueuedCommand};
use tech_journal::shell_integration::{
    install_shell_integration, installed_script_version, list_shell_integrations, render_script,
    shell_integration_status, uninstall_shell_integration, write_collection_state_files, BLOCK_END,
    BLOCK_START, BUNDLED_INTEGRATION_VERSION,
};

fn settings_enabled() -> CollectionSettings {
    CollectionSettings {
        enabled: true,
        paused: false,
        exclude_commands: vec!["SECRET_TOKEN".to_string()],
        exclude_directories: vec!["/private/secret".to_string()],
        important_commands: vec![],
        important_directories: vec![],
        ignore_commands: vec![],
    }
}

/// A sandbox: temp home (rc files live here), temp data dir (the
/// queue + state files live here), temp shell dir (scripts live here).
struct Sandbox {
    _home: tempfile::TempDir,
    _data: tempfile::TempDir,
    _shell: tempfile::TempDir,
    home: PathBuf,
    data: PathBuf,
    shell_dir: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let shell = tempfile::tempdir().unwrap();
        let home_p = home.path().to_path_buf();
        let data_p = data.path().to_path_buf();
        let shell_p = shell.path().to_path_buf();
        std::fs::create_dir_all(data_p.join("activity-queue")).unwrap();
        std::fs::create_dir_all(data_p.join("config").join("shell")).unwrap();
        Sandbox {
            _home: home,
            _data: data,
            _shell: shell,
            home: home_p,
            data: data_p,
            shell_dir: shell_p,
        }
    }

    fn queue_path(&self) -> PathBuf {
        self.data.join("activity-queue").join("commands.jsonl")
    }

    fn write_script(&self, shell: &str) -> PathBuf {
        let rendered = render_script(shell, &self.data).unwrap();
        let filename = match shell {
            "zsh" => "zsh-integration.zsh",
            "bash" => "bash-integration.bash",
            "powershell" => "powershell-integration.ps1",
            _ => unreachable!(),
        };
        let path = self.shell_dir.join(filename);
        std::fs::write(&path, rendered).unwrap();
        path
    }

    fn write_state(&self, settings: &CollectionSettings) {
        write_collection_state_files(settings, &self.shell_dir).unwrap();
        // The hooks read the state from config/shell/, not from the
        // sandbox shell dir — copy it there.
        for name in ["collection-state.sh", "collection-state.ps1"] {
            std::fs::copy(
                self.shell_dir.join(name),
                self.data.join("config").join("shell").join(name),
            )
            .unwrap();
        }
    }

    fn read_queue(&self) -> Vec<QueuedCommand> {
        let text = std::fs::read_to_string(self.queue_path()).unwrap_or_default();
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("bad queue line {l}: {e}")))
            .collect()
    }
}

// ------------------------------------------------------- install/uninstall
#[test]
fn zsh_install_appends_one_marked_block_and_preserves_the_rc() {
    let sb = Sandbox::new();
    let rc = sb.home.join(".zshrc");
    std::fs::write(&rc, "# my aliases\nalias ll='ls -l'\n").unwrap();

    let status = install_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    assert!(status.installed);
    assert_eq!(
        status.installed_version.as_deref(),
        Some(BUNDLED_INTEGRATION_VERSION)
    );
    let after = std::fs::read_to_string(&rc).unwrap();
    assert!(after.starts_with("# my aliases\nalias ll='ls -l'\n"));
    assert!(after.contains(BLOCK_START));
    assert!(after.contains(BLOCK_END));
    assert!(after.contains("zsh-integration.zsh"));

    // Re-installing is a no-op for the rc file (no duplicate block).
    install_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    assert_eq!(std::fs::read_to_string(&rc).unwrap(), after);

    // Uninstall restores the rc byte-for-byte and removes the script.
    let status = uninstall_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    assert!(!status.installed);
    assert_eq!(
        std::fs::read_to_string(&rc).unwrap(),
        "# my aliases\nalias ll='ls -l'\n"
    );
    assert!(!sb.shell_dir.join("zsh-integration.zsh").exists());
    // Uninstalling again is a no-op.
    uninstall_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    assert_eq!(
        std::fs::read_to_string(&rc).unwrap(),
        "# my aliases\nalias ll='ls -l'\n"
    );
}

#[test]
fn install_preserves_non_utf8_rc_file_byte_for_byte() {
    let sb = Sandbox::new();
    let rc = sb.home.join(".zshrc");
    // Latin-1 bytes (0xE9 = é) in a comment: not valid UTF-8. The
    // old implementation read the file as a string, failed, and
    // replaced the whole file with just the block.
    let original: Vec<u8> = b"# caf\xe9 au lait\nalias ll='ls -l'\n".to_vec();
    std::fs::write(&rc, &original).unwrap();

    install_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    let after = std::fs::read(&rc).unwrap();
    assert!(after.starts_with(&original));
    assert!(after
        .windows(BLOCK_START.len())
        .any(|w| w == BLOCK_START.as_bytes()));
    assert!(after
        .windows(BLOCK_END.len())
        .any(|w| w == BLOCK_END.as_bytes()));

    // Uninstall restores the original bytes exactly.
    uninstall_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    assert_eq!(std::fs::read(&rc).unwrap(), original);
}

#[test]
fn install_fails_safely_when_rc_is_unreadable() {
    let sb = Sandbox::new();
    // The rc path is a directory: reading it fails, and install
    // must fail rather than replacing it.
    let rc = sb.home.join(".zshrc");
    std::fs::create_dir(&rc).unwrap();
    let err = install_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap_err();
    assert!(
        err.contains("Is a directory") || err.contains("directory"),
        "{err}"
    );
    assert!(rc.is_dir());
}

#[test]
fn uninstall_with_missing_end_marker_fails_and_preserves_file() {
    let sb = Sandbox::new();
    let rc = sb.home.join(".zshrc");
    // A start marker without its end marker (e.g. from a crashed
    // install): uninstall must refuse, not delete everything after
    // the marker.
    let original = format!(
        "# my config\nexport FOO=1\n{BLOCK_START}\nsource '/tmp/x.sh'\n# my other config\nexport BAR=2\n"
    );
    std::fs::write(&rc, &original).unwrap();
    let err = uninstall_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap_err();
    assert!(err.contains("without its end marker"), "{err}");
    assert_eq!(std::fs::read_to_string(&rc).unwrap(), original);
}

#[test]
fn marker_text_in_a_comment_is_not_an_installed_block() {
    let sb = Sandbox::new();
    let rc = sb.home.join(".zshrc");
    // The marker text inside a longer comment line must not count
    // as an installed block (substring matching would skip the
    // install and leave the shell unhooked).
    std::fs::write(&rc, format!("# note: the marker {BLOCK_START} goes here\n")).unwrap();
    install_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    let after = std::fs::read_to_string(&rc).unwrap();
    assert_eq!(after.matches(BLOCK_START).count(), 2);
}

#[test]
fn install_creates_backup_before_modifying_rc() {
    let sb = Sandbox::new();
    let rc = sb.home.join(".zshrc");
    let original = "# my aliases\nalias ll='ls -l'\n";
    std::fs::write(&rc, original).unwrap();
    install_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    let backup = sb.home.join(".zshrc.techjournal.bak");
    assert!(backup.exists());
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), original);
    // Uninstall also leaves a backup of the pre-uninstall file.
    uninstall_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    assert_eq!(std::fs::read_to_string(&rc).unwrap(), original);
}

#[test]
fn state_files_leave_no_temp_files_behind() {
    let sb = Sandbox::new();
    write_collection_state_files(&settings_enabled(), &sb.shell_dir).unwrap();
    write_collection_state_files(&settings_enabled(), &sb.shell_dir).unwrap();
    let leftovers: Vec<_> = std::fs::read_dir(&sb.shell_dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".techjournal-tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");
}

#[test]
fn install_creates_a_missing_rc_file_and_reports_status() {
    let sb = Sandbox::new();
    // No .zshrc at all: install creates it with only the block.
    let status = install_shell_integration("zsh", &sb.home, &sb.shell_dir).unwrap();
    assert!(status.installed);
    let rc = sb.home.join(".zshrc");
    assert!(rc.exists());
    let text = std::fs::read_to_string(&rc).unwrap();
    assert!(text.contains(BLOCK_START));

    // Status of an uninstalled shell, and of unsupported shells.
    let bash = shell_integration_status("bash", &sb.home, &sb.shell_dir);
    assert!(!bash.installed);
    assert!(bash.supported);
    let cmd = shell_integration_status("cmd", &sb.home, &sb.shell_dir);
    assert!(!cmd.supported);
    assert!(cmd.support_note.unwrap().contains("PowerShell"));
    let ps = shell_integration_status("powershell", &sb.home, &sb.shell_dir);
    assert!(!ps.supported); // Linux VM: PowerShell needs Windows.
    assert!(uninstall_shell_integration("cmd", &sb.home, &sb.shell_dir).is_ok());
    assert!(install_shell_integration("cmd", &sb.home, &sb.shell_dir).is_err());
    assert!(install_shell_integration("powershell", &sb.home, &sb.shell_dir).is_err());

    let all = list_shell_integrations(&sb.home, &sb.shell_dir);
    assert_eq!(all.len(), 4);
}

#[test]
fn state_files_carry_settings_in_both_shell_syntaxes() {
    let sb = Sandbox::new();
    let settings = CollectionSettings {
        enabled: true,
        paused: false,
        exclude_commands: vec!["it's secret".to_string(), "a b".to_string()],
        exclude_directories: vec!["/tmp/x".to_string()],
        important_commands: vec![],
        important_directories: vec![],
        ignore_commands: vec![],
    };
    write_collection_state_files(&settings, &sb.shell_dir).unwrap();
    let sh = std::fs::read_to_string(sb.shell_dir.join("collection-state.sh")).unwrap();
    assert!(sh.contains("TECHJOURNAL_COLLECTION_ENABLED=1"));
    assert!(sh.contains("TECHJOURNAL_COLLECTION_PAUSED=0"));
    // Single quotes inside a pattern are shell-escaped, not broken.
    assert!(sh.contains("'it'\\''s secret'"));
    let ps = std::fs::read_to_string(sb.shell_dir.join("collection-state.ps1")).unwrap();
    assert!(ps.contains("$TechJournalCollectionEnabled = $true"));
    assert!(ps.contains("$TechJournalExcludeCommands = @('it''s secret', 'a b')"));
}

#[test]
fn render_substitutes_the_data_dir_and_version() {
    let sb = Sandbox::new();
    for shell in ["zsh", "bash", "powershell"] {
        let rendered = render_script(shell, &sb.data).unwrap();
        assert!(
            !rendered.contains("__TECHJOURNAL_DATA_DIR_"),
            "{shell} has an unsubstituted placeholder"
        );
        assert!(
            !rendered.contains("__TECHJOURNAL_INTEGRATION_VERSION__"),
            "{shell} has an unsubstituted version"
        );
        assert!(
            rendered.contains(&format!(
                "TECHJOURNAL_INTEGRATION_VERSION={BUNDLED_INTEGRATION_VERSION}"
            )) || rendered.contains(&format!(
                "$TechJournalIntegrationVersion = '{BUNDLED_INTEGRATION_VERSION}'"
            )),
            "{shell} missing version line"
        );
        assert!(
            rendered.contains(sb.data.to_string_lossy().as_ref()),
            "{shell} missing data dir"
        );
    }
    assert!(render_script("cmd", &sb.data).is_none());
}

// ---------------------------------------------------------- live shells
#[test]
fn powershell_script_uses_case_sensitive_matching() {
    // No pwsh on this VM, so the script is checked at the source
    // level: -cmatch (case-sensitive), never bare -match (M4), and
    // Ordinal directory matching, never OrdinalIgnoreCase.
    let sb = Sandbox::new();
    let rendered = render_script("powershell", &sb.data).unwrap();
    assert!(
        rendered.contains("$cmd -cmatch"),
        "powershell denylist should use -cmatch"
    );
    assert!(
        !rendered.contains("$cmd -match"),
        "powershell still has a case-insensitive -match"
    );
    assert!(
        !rendered.contains("OrdinalIgnoreCase"),
        "powershell still matches directories case-insensitively"
    );
    assert!(
        rendered.contains("[System.StringComparison]::Ordinal)"),
        "powershell directory match should be Ordinal"
    );
}

#[test]
fn installed_script_version_detects_all_three_shells() {
    let sb = Sandbox::new();
    // Rendered scripts carry the current bundled version.
    for shell in ["zsh", "bash", "powershell"] {
        let _ = sb.write_script(shell);
        assert_eq!(
            installed_script_version(shell, &sb.shell_dir).as_deref(),
            Some(BUNDLED_INTEGRATION_VERSION),
            "{shell} version not detected"
        );
    }
    // Older PowerShell version, double-quoted, and unquoted.
    let ps = sb.shell_dir.join("powershell-integration.ps1");
    std::fs::write(&ps, "$TechJournalIntegrationVersion = '0'\n").unwrap();
    assert_eq!(
        installed_script_version("powershell", &sb.shell_dir).as_deref(),
        Some("0")
    );
    std::fs::write(&ps, "$TechJournalIntegrationVersion = \"2\"\n").unwrap();
    assert_eq!(
        installed_script_version("powershell", &sb.shell_dir).as_deref(),
        Some("2")
    );
    std::fs::write(&ps, "$TechJournalIntegrationVersion = 3\n").unwrap();
    assert_eq!(
        installed_script_version("powershell", &sb.shell_dir).as_deref(),
        Some("3")
    );
    // Missing version line, empty version, missing file.
    std::fs::write(&ps, "# no version here\n").unwrap();
    assert_eq!(installed_script_version("powershell", &sb.shell_dir), None);
    std::fs::write(&ps, "$TechJournalIntegrationVersion = ''\n").unwrap();
    assert_eq!(installed_script_version("powershell", &sb.shell_dir), None);
    std::fs::remove_file(&ps).unwrap();
    assert_eq!(installed_script_version("powershell", &sb.shell_dir), None);
    // zsh/bash detection still works with a hand-written file.
    let zsh = sb.shell_dir.join("zsh-integration.zsh");
    std::fs::write(&zsh, "TECHJOURNAL_INTEGRATION_VERSION=1\n").unwrap();
    assert_eq!(
        installed_script_version("zsh", &sb.shell_dir).as_deref(),
        Some("1")
    );
}

/// Run a real interactive shell with the integration sourced, feeding
/// it `commands` on stdin. Returns the queue rows it recorded.
fn run_live_shell(sb: &Sandbox, shell: &str, commands: &[&str]) -> (Vec<QueuedCommand>, String) {
    run_live_shell_with_settings(sb, shell, commands, &settings_enabled())
}

fn run_live_shell_with_settings(
    sb: &Sandbox,
    shell: &str,
    commands: &[&str],
    settings: &CollectionSettings,
) -> (Vec<QueuedCommand>, String) {
    let script = sb.write_script(shell);
    sb.write_state(settings);
    let workdir = sb.data.join("work");
    std::fs::create_dir_all(&workdir).unwrap();

    let mut driver = String::new();
    driver.push_str(&format!("source \"{}\"\n", script.to_string_lossy()));
    driver.push_str(&format!("cd \"{}\"\n", workdir.to_string_lossy()));
    for cmd in commands {
        driver.push_str(cmd);
        driver.push('\n');
    }
    let driver_path = sb.data.join(format!("driver-{shell}.txt"));
    std::fs::write(&driver_path, &driver).unwrap();

    let (prog, args): (&str, Vec<&str>) = match shell {
        "zsh" => ("zsh", vec!["--no-rcs", "-i"]),
        "bash" => ("bash", vec!["--noprofile", "--norc", "-i"]),
        _ => unreachable!(),
    };
    let stdin_file = std::fs::File::open(&driver_path).unwrap();
    let stderr_file = std::fs::File::create(sb.data.join(format!("stderr-{shell}.txt"))).unwrap();
    let status = Command::new(prog)
        .args(&args)
        .env("HOME", &sb.home)
        .env("ZDOTDIR", &sb.home)
        .env("TERM", "dumb")
        .stdin(Stdio::from(stdin_file))
        .stderr(Stdio::from(stderr_file))
        .stdout(Stdio::null())
        .status()
        .unwrap();
    // The shell exits with the last command's status (a driver ending
    // in `false` exits 1) — that is the shell behaving normally, not
    // a hook failure. Only require that it terminated.
    assert!(
        status.code().is_some(),
        "{shell} did not terminate: {status}"
    );
    let stderr = std::fs::read_to_string(sb.data.join(format!("stderr-{shell}.txt"))).unwrap();
    (sb.read_queue(), stderr)
}

fn find<'a>(rows: &'a [QueuedCommand], text: &str) -> &'a QueuedCommand {
    rows.iter()
        .find(|r| r.command_text == text)
        .unwrap_or_else(|| {
            panic!(
                "command {text:?} not in queue: {:?}",
                rows.iter().map(|r| &r.command_text).collect::<Vec<_>>()
            )
        })
}

fn assert_common_shape(rows: &[QueuedCommand], shell: &str) {
    assert!(!rows.is_empty(), "no commands recorded for {shell}");
    // All rows share one terminal session id, and every id is a UUID
    // (the drain rejects anything else).
    let session = rows[0].terminal_session_id.clone().unwrap();
    for r in rows {
        assert_eq!(r.terminal_session_id.as_deref(), Some(session.as_str()));
        assert!(
            uuid::Uuid::parse_str(&r.id).is_ok(),
            "id not a UUID: {}",
            r.id
        );
        assert_eq!(r.shell, shell);
        assert!(!r.source.is_empty());
        assert!(r.occurred_at.ends_with('Z'));
    }
}

#[test]
fn zsh_records_commands_with_exit_codes_cwd_and_duration() {
    let sb = Sandbox::new();
    let (rows, stderr) = run_live_shell(
        &sb,
        "zsh",
        &[
            "echo hello",
            "false",
            "echo \"a b\" 'c d'",
            "echo 'a\"b\\c'",
            "echo multi; echo parts",
            " aws configure",
            " echo leading-space-secret",
            "echo SECRET_TOKEN leaked",
            "echo in-secret-dir",
            "false",
            "",
        ],
    );
    assert!(
        !stderr.contains("command not found: __tj"),
        "hook error in stderr: {stderr}"
    );
    assert_common_shape(&rows, "zsh");
    // The source line itself is not recorded.
    assert!(!rows
        .iter()
        .any(|r| r.command_text.contains("zsh-integration.zsh")));
    // cd is recorded (it is a real command).
    assert!(rows.iter().any(|r| r.command_text.starts_with("cd ")));

    let hello = find(&rows, "echo hello");
    assert_eq!(hello.status, "success");
    assert_eq!(hello.exit_code, Some(0));
    assert!(hello.duration_ms.is_some(), "zsh measures duration");
    assert_eq!(
        hello.working_directory.as_deref(),
        Some(sb.data.join("work").to_string_lossy().as_ref())
    );

    let failed = find(&rows, "false");
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.exit_code, Some(1));

    // Quotes and backslashes survive the JSON round-trip.
    let quoted = find(&rows, "echo \"a b\" 'c d'");
    assert_eq!(quoted.command_text, "echo \"a b\" 'c d'");
    let backslash = find(&rows, "echo 'a\"b\\c'");
    assert_eq!(backslash.command_text, "echo 'a\"b\\c'");

    // Semicolons stay in one recorded line (preexec gets the whole line).
    assert!(rows
        .iter()
        .any(|r| r.command_text == "echo multi; echo parts"));

    // Leading-space, denylist, and exclusion patterns are never recorded.
    assert!(!rows
        .iter()
        .any(|r| r.command_text.contains("aws configure")));
    // A leading-space command that is NOT on the denylist is still
    // private (M10): this is the case the old bash check missed, and
    // it also verifies zsh preexec's $1 keeps the leading space.
    assert!(!rows
        .iter()
        .any(|r| r.command_text.contains("leading-space-secret")));
    assert!(!rows.iter().any(|r| r.command_text.contains("SECRET_TOKEN")));
    // The empty line records nothing extra (no duplicate of "false").
    assert_eq!(rows.iter().filter(|r| r.command_text == "false").count(), 2);

    // End to end: the hook's lines pass the real drain validation.
    let (_dir, db) = open_test_db();
    let report = db.drain_command_queue(&sb.queue_path()).unwrap();
    assert_eq!(report.ingested, rows.len() as i64);
    assert_eq!(report.invalid, 0);
    assert_eq!(report.duplicates, 0);
}

#[test]
fn bash_records_commands_with_exit_codes_and_cwd() {
    let sb = Sandbox::new();
    let (rows, stderr) = run_live_shell(
        &sb,
        "bash",
        &[
            "echo hello",
            "false",
            "echo \"a b\" 'c d'",
            "for i in 1 2; do",
            "echo $i",
            "done",
            " aws configure",
            " echo leading-space-secret",
            "echo SECRET_TOKEN leaked",
            "",
        ],
    );
    assert!(
        !stderr.contains("__tj_prompt_command: command not found"),
        "hook error in stderr: {stderr}"
    );
    assert_common_shape(&rows, "bash");
    assert!(!rows
        .iter()
        .any(|r| r.command_text.contains("bash-integration.bash")));

    let hello = find(&rows, "echo hello");
    assert_eq!(hello.status, "success");
    assert_eq!(hello.exit_code, Some(0));
    assert_eq!(hello.duration_ms, None, "bash cannot measure duration");
    assert_eq!(
        hello.working_directory.as_deref(),
        Some(sb.data.join("work").to_string_lossy().as_ref())
    );

    let failed = find(&rows, "false");
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.exit_code, Some(1));

    let quoted = find(&rows, "echo \"a b\" 'c d'");
    assert_eq!(quoted.command_text, "echo \"a b\" 'c d'");

    // The multiline for-loop is one history entry.
    let looped = rows
        .iter()
        .find(|r| r.command_text.contains("for i in 1 2"))
        .expect("multiline for-loop not recorded");
    assert!(looped.command_text.contains("echo $i"));

    assert!(!rows
        .iter()
        .any(|r| r.command_text.contains("aws configure")));
    // A leading-space command that is NOT on the denylist is still
    // private (M10): the old check ran after the whitespace strip,
    // so it could never fire and this command was recorded.
    assert!(!rows
        .iter()
        .any(|r| r.command_text.contains("leading-space-secret")));
    assert!(!rows.iter().any(|r| r.command_text.contains("SECRET_TOKEN")));
    assert_eq!(rows.iter().filter(|r| r.command_text == "false").count(), 1);

    // End to end: the hook's lines pass the real drain validation.
    let (_dir, db) = open_test_db();
    let report = db.drain_command_queue(&sb.queue_path()).unwrap();
    assert_eq!(report.ingested, rows.len() as i64);
    assert_eq!(report.invalid, 0);
    assert_eq!(report.duplicates, 0);
}

#[test]
fn hooks_record_nothing_when_disabled_or_paused() {
    for (shell, settings) in [
        (
            "zsh",
            CollectionSettings {
                enabled: false,
                paused: false,
                exclude_commands: vec![],
                exclude_directories: vec![],
                important_commands: vec![],
                important_directories: vec![],
                ignore_commands: vec![],
            },
        ),
        (
            "bash",
            CollectionSettings {
                enabled: true,
                paused: true,
                exclude_commands: vec![],
                exclude_directories: vec![],
                important_commands: vec![],
                important_directories: vec![],
                ignore_commands: vec![],
            },
        ),
    ] {
        let sb = Sandbox::new();
        let script = sb.write_script(shell);
        sb.write_state(&settings);
        let driver_path = sb.data.join(format!("driver-{shell}.txt"));
        std::fs::write(
            &driver_path,
            format!("source \"{}\"\necho hello\n", script.to_string_lossy()),
        )
        .unwrap();
        let (prog, args): (&str, Vec<&str>) = match shell {
            "zsh" => ("zsh", vec!["--no-rcs", "-i"]),
            "bash" => ("bash", vec!["--noprofile", "--norc", "-i"]),
            _ => unreachable!(),
        };
        let status = Command::new(prog)
            .args(&args)
            .env("HOME", &sb.home)
            .env("ZDOTDIR", &sb.home)
            .env("TERM", "dumb")
            .stdin(Stdio::from(std::fs::File::open(&driver_path).unwrap()))
            .stderr(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        assert!(
            sb.read_queue().is_empty(),
            "{shell} recorded commands while disabled/paused: {:?}",
            sb.read_queue()
        );
    }
}

#[test]
fn hooks_record_nothing_without_a_state_file() {
    // Fail closed: no state file at all means no capture.
    let sb = Sandbox::new();
    let script = sb.write_script("zsh");
    let driver_path = sb.data.join("driver-zsh.txt");
    std::fs::write(
        &driver_path,
        format!("source \"{}\"\necho hello\n", script.to_string_lossy()),
    )
    .unwrap();
    let status = Command::new("zsh")
        .args(["--no-rcs", "-i"])
        .env("HOME", &sb.home)
        .env("ZDOTDIR", &sb.home)
        .env("TERM", "dumb")
        .stdin(Stdio::from(std::fs::File::open(&driver_path).unwrap()))
        .stderr(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(sb.read_queue().is_empty());
}

#[test]
fn directory_exclusion_respects_segment_boundaries_in_live_shells() {
    // M7, verified against real shells: excluding `<work>/secret`
    // must exclude the exact directory and its descendants, but NOT
    // the sibling `<work>/secret-project`.
    for shell in ["zsh", "bash"] {
        let sb = Sandbox::new();
        let work = sb.data.join("work");
        let secret = work.join("secret");
        let settings = CollectionSettings {
            enabled: true,
            paused: false,
            exclude_commands: vec![],
            exclude_directories: vec![secret.to_string_lossy().to_string()],
            important_commands: vec![],
            important_directories: vec![],
            ignore_commands: vec![],
        };
        let (rows, stderr) = run_live_shell_with_settings(
            &sb,
            shell,
            &[
                "mkdir -p secret secret-project secret/sub",
                "cd secret",
                "echo in-secret",
                "cd ../secret-project",
                "echo in-secret-project",
                "cd ../secret/sub",
                "echo in-secret-sub",
                "cd ../..",
            ],
            &settings,
        );
        assert!(
            !stderr.contains("command not found: __tj"),
            "{shell} hook error: {stderr}"
        );
        assert!(
            !rows.iter().any(|r| r.command_text == "echo in-secret"),
            "{shell}: command in the excluded directory was recorded"
        );
        assert!(
            !rows.iter().any(|r| r.command_text == "echo in-secret-sub"),
            "{shell}: command in a descendant of the excluded directory was recorded"
        );
        assert!(
            rows.iter()
                .any(|r| r.command_text == "echo in-secret-project"),
            "{shell}: command in the sibling directory is missing — the boundary is too greedy"
        );
    }
}

#[test]
fn bash_leading_space_with_ignorespace_is_never_in_history() {
    // With HISTCONTROL=ignorespace the shell itself drops a
    // leading-space line from history, so the hook never sees it —
    // privacy holds even though the hook's own check cannot run.
    // (The hook's check covers the default HISTCONTROL, where the
    // line IS in history — see the M10 assertions in
    // `bash_records_commands_with_exit_codes_and_cwd`.)
    let sb = Sandbox::new();
    let (rows, _stderr) = run_live_shell_with_settings(
        &sb,
        "bash",
        &[
            "export HISTCONTROL=ignorespace",
            " echo hidden",
            "echo visible",
        ],
        &settings_enabled(),
    );
    assert!(rows.iter().any(|r| r.command_text == "echo visible"));
    assert!(
        !rows.iter().any(|r| r.command_text.contains("hidden")),
        "leading-space command leaked despite HISTCONTROL=ignorespace: {:?}",
        rows.iter().map(|r| &r.command_text).collect::<Vec<_>>()
    );
}
