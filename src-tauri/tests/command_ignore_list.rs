//! Command Ignore list: token-prefix matching, display-time
//! filtering in `list_command_activity`, and Settings persistence.
//! Ignored commands stay stored — they are only hidden from the
//! normal Activity list — and the block list is untouched. All
//! against real SQLite files and real queue files — no mocks.

mod common;

use common::open_test_db;
use std::io::Write;
use tech_journal::db::{
    command_matches_ignore, matches_token_prefix, tokenize_command, validate_ignore_patterns, Db,
    DbError,
};
use tech_journal::models::{CommandFilters, QueuedCommand};

fn queued(id: &str, command_text: &str, occurred_at: &str) -> QueuedCommand {
    QueuedCommand {
        id: id.to_string(),
        device_identifier: Some("test-mac".to_string()),
        command_text: command_text.to_string(),
        occurred_at: occurred_at.to_string(),
        duration_ms: Some(120),
        working_directory: Some("/Users/chashu/projects".to_string()),
        shell: "zsh".to_string(),
        shell_version: Some("5.9".to_string()),
        exit_code: Some(0),
        status: "success".to_string(),
        terminal_session_id: Some("session-1".to_string()),
        source: "zsh-hook/1".to_string(),
    }
}

fn uuid(n: u8) -> String {
    format!("00000000-0000-4000-8000-0000000000{n:02x}")
}

fn drain(db: &Db, dir: &tempfile::TempDir, commands: &[QueuedCommand]) {
    let path = dir.path().join("commands.jsonl");
    let mut f = std::fs::File::create(&path).unwrap();
    for q in commands {
        writeln!(f, "{}", serde_json::to_string(q).unwrap()).unwrap();
    }
    drop(f);
    let report = db.drain_command_queue(&path).unwrap();
    assert_eq!(report.ingested as usize, commands.len());
}

fn list(db: &Db) -> Vec<String> {
    db.list_command_activity(&CommandFilters {
        limit: Some(1000),
        ..Default::default()
    })
    .unwrap()
    .into_iter()
    .map(|c| c.command_text)
    .collect()
}

fn list_including_ignored(db: &Db) -> Vec<String> {
    db.list_command_activity(&CommandFilters {
        limit: Some(1000),
        include_ignored: Some(true),
        ..Default::default()
    })
    .unwrap()
    .into_iter()
    .map(|c| c.command_text)
    .collect()
}

// --- Tokenizer ---

#[test]
fn tokenizer_splits_on_whitespace_and_keeps_quoted_segments_whole() {
    assert_eq!(tokenize_command("ls -la"), vec!["ls", "-la"]);
    assert_eq!(
        tokenize_command("  git   fetch\torigin  "),
        vec!["git", "fetch", "origin"]
    );
    assert_eq!(
        tokenize_command("echo \"hello world\" done"),
        vec!["echo", "hello world", "done"]
    );
    assert_eq!(
        tokenize_command("echo 'it is' done"),
        vec!["echo", "it is", "done"]
    );
    assert_eq!(tokenize_command(""), Vec::<String>::new());
    assert_eq!(tokenize_command("   "), Vec::<String>::new());
    // An unmatched quote runs to the end of the input.
    assert_eq!(
        tokenize_command("echo \"unterminated"),
        vec!["echo", "unterminated"]
    );
    // Backslashes are kept literally.
    assert_eq!(
        tokenize_command("echo foo\\ bar"),
        vec!["echo", "foo\\", "bar"]
    );
}

// --- Token-prefix matching: the examples table ---

#[test]
fn token_prefix_matching_follows_the_examples_table() {
    // Yes cases.
    assert!(matches_token_prefix("ls -la", "ls"));
    assert!(matches_token_prefix("git fetch origin", "git fetch"));
    assert!(matches_token_prefix("git status", "git"));
    assert!(matches_token_prefix("ls", "ls"));
    assert!(matches_token_prefix("git fetch", "git fetch"));
    // No cases: token boundaries, not substrings or prefixes.
    assert!(!matches_token_prefix("gls -la", "ls"));
    assert!(!matches_token_prefix("git pull origin", "git fetch"));
    assert!(!matches_token_prefix("git fetch-all", "git fetch"));
    assert!(!matches_token_prefix("false", "ls"));
    assert!(!matches_token_prefix("git", "git fetch"));
    // An empty pattern never matches.
    assert!(!matches_token_prefix("ls -la", ""));
    assert!(!matches_token_prefix("ls -la", "   "));
}

#[test]
fn token_prefix_matching_is_case_sensitive() {
    assert!(!matches_token_prefix("ls -la", "LS"));
    assert!(!matches_token_prefix("LS -la", "ls"));
    assert!(!matches_token_prefix("Git fetch origin", "git fetch"));
}

#[test]
fn token_prefix_matching_does_not_strip_sudo_or_env_prefixes() {
    // Deliberately naive: a leading `sudo` or environment assignment
    // is just another token. `sudo passwd` needs the pattern
    // `sudo passwd`, not `passwd`.
    assert!(!matches_token_prefix("sudo passwd", "passwd"));
    assert!(matches_token_prefix("sudo passwd", "sudo passwd"));
    assert!(!matches_token_prefix("TOKEN=abc npm run deploy", "npm"));
    assert!(matches_token_prefix(
        "TOKEN=abc npm run deploy",
        "TOKEN=abc npm"
    ));
}

#[test]
fn token_prefix_matching_only_ever_matches_the_first_command() {
    // Pipes and `&&` chains are not split: a pattern matches the
    // first command's tokens only.
    assert!(matches_token_prefix("git fetch | grep origin", "git fetch"));
    assert!(!matches_token_prefix("git fetch | grep origin", "grep"));
    assert!(matches_token_prefix("ls && pwd", "ls"));
    assert!(!matches_token_prefix("ls && pwd", "pwd"));
}

#[test]
fn token_prefix_matching_respects_quotes() {
    assert!(matches_token_prefix("echo \"hello world\"", "echo"));
    assert!(matches_token_prefix(
        "echo \"hello world\"",
        "echo \"hello world\""
    ));
    assert!(!matches_token_prefix(
        "echo hello world",
        "echo \"hello world\""
    ));
}

#[test]
fn command_matches_ignore_checks_any_pattern() {
    let patterns = vec!["ls".to_string(), "git fetch".to_string()];
    assert!(command_matches_ignore("ls -la", &patterns));
    assert!(command_matches_ignore("git fetch origin", &patterns));
    assert!(!command_matches_ignore("git pull", &patterns));
    assert!(!command_matches_ignore("cargo test", &patterns));
    let empty: Vec<String> = vec![];
    assert!(!command_matches_ignore("ls", &empty));
}

#[test]
fn validate_ignore_patterns_rejects_bad_lists() {
    assert!(validate_ignore_patterns(&["ls".to_string()]).is_ok());
    assert!(validate_ignore_patterns(&[]).is_ok());
    let err = validate_ignore_patterns(&["   ".to_string()]).unwrap_err();
    assert!(matches!(err, DbError::InvalidInput(_)));
    let err = validate_ignore_patterns(&["x".repeat(501)]).unwrap_err();
    assert!(matches!(err, DbError::InvalidInput(_)));
    let many = vec!["ls".to_string(); 101];
    let err = validate_ignore_patterns(&many).unwrap_err();
    assert!(matches!(err, DbError::InvalidInput(_)));
}

// --- Display-time filtering ---

fn seed_six_commands() -> (tempfile::TempDir, Db) {
    let (dir, db) = open_test_db();
    let commands = vec![
        queued(&uuid(1), "git status", "2026-12-06T10:06:00Z"),
        queued(&uuid(2), "ls -la", "2026-12-06T10:05:00Z"),
        queued(&uuid(3), "cargo test", "2026-12-06T10:04:00Z"),
        queued(&uuid(4), "git fetch origin", "2026-12-06T10:03:00Z"),
        queued(&uuid(5), "pwd", "2026-12-06T10:02:00Z"),
        queued(&uuid(6), "git pull", "2026-12-06T10:01:00Z"),
    ];
    drain(&db, &dir, &commands);
    (dir, db)
}

#[test]
fn ignored_commands_stay_stored_but_leave_the_normal_list() {
    let (_dir, db) = seed_six_commands();
    db.set_ignore_patterns(&["ls".to_string(), "git fetch".to_string()])
        .unwrap();
    // Newest first: git status, cargo test, pwd, git pull.
    assert_eq!(
        list(&db),
        vec!["git status", "cargo test", "pwd", "git pull"]
    );
    // The rows are still stored: fetchable by id, and visible when
    // the caller asks for ignored rows too.
    let row = db.get_command_activity(&uuid(2)).unwrap().unwrap();
    assert_eq!(row.command_text, "ls -la");
    assert_eq!(
        list_including_ignored(&db),
        vec![
            "git status",
            "ls -la",
            "cargo test",
            "git fetch origin",
            "pwd",
            "git pull"
        ]
    );
}

#[test]
fn removing_an_ignore_pattern_makes_commands_visible_again() {
    let (_dir, db) = seed_six_commands();
    db.set_ignore_patterns(&["ls".to_string()]).unwrap();
    assert!(!list(&db).contains(&"ls -la".to_string()));
    db.set_ignore_patterns(&[]).unwrap();
    assert!(list(&db).contains(&"ls -la".to_string()));
    assert_eq!(list(&db).len(), 6);
}

#[test]
fn ignore_matching_does_not_hide_unrelated_commands() {
    let (_dir, db) = seed_six_commands();
    db.set_ignore_patterns(&["git fetch".to_string()]).unwrap();
    let visible = list(&db);
    // `git fetch origin` is hidden, but `git status` and `git pull`
    // survive — token boundaries, not substrings.
    assert!(!visible.contains(&"git fetch origin".to_string()));
    assert!(visible.contains(&"git status".to_string()));
    assert!(visible.contains(&"git pull".to_string()));
    // And `ls` as a pattern hides `ls -la` but nothing else.
    db.set_ignore_patterns(&["ls".to_string()]).unwrap();
    let visible = list(&db);
    assert!(!visible.contains(&"ls -la".to_string()));
    assert_eq!(visible.len(), 5);
}

#[test]
fn ignore_filtering_keeps_pagination_coherent() {
    let (_dir, db) = seed_six_commands();
    db.set_ignore_patterns(&["ls".to_string(), "pwd".to_string()])
        .unwrap();
    // Visible, newest first: git status, cargo test, git fetch origin, git pull.
    let page = |limit: i64, offset: i64| {
        db.list_command_activity(&CommandFilters {
            limit: Some(limit),
            offset: Some(offset),
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|c| c.command_text)
        .collect::<Vec<_>>()
    };
    assert_eq!(page(2, 0), vec!["git status", "cargo test"]);
    assert_eq!(page(2, 2), vec!["git fetch origin", "git pull"]);
    assert!(page(2, 4).is_empty());
    assert_eq!(page(10, 0).len(), 4);
}

#[test]
fn ignore_patterns_compose_with_other_filters() {
    let (_dir, db) = seed_six_commands();
    db.set_ignore_patterns(&["git".to_string()]).unwrap();
    // The search query still applies, over the non-ignored rows.
    let found = db
        .list_command_activity(&CommandFilters {
            query: Some("cargo".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].command_text, "cargo test");
    // With include_ignored, the search sees ignored rows again.
    let found = db
        .list_command_activity(&CommandFilters {
            query: Some("git".to_string()),
            include_ignored: Some(true),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(found.len(), 3);
}

#[test]
fn block_list_settings_are_unchanged_by_ignore_patterns() {
    let (_dir, db) = open_test_db();
    db.set_collection_exclusions(&["SECRET".to_string()], &[])
        .unwrap();
    db.set_ignore_patterns(&["ls".to_string()]).unwrap();
    let settings = db.get_collection_settings().unwrap();
    assert_eq!(settings.exclude_commands, vec!["SECRET".to_string()]);
    assert_eq!(settings.ignore_commands, vec!["ls".to_string()]);
    // Changing the ignore list never touches the block list, and
    // vice versa.
    db.set_collection_exclusions(&["TOKEN".to_string()], &[])
        .unwrap();
    let settings = db.get_collection_settings().unwrap();
    assert_eq!(settings.exclude_commands, vec!["TOKEN".to_string()]);
    assert_eq!(settings.ignore_commands, vec!["ls".to_string()]);
}

#[test]
fn ignore_patterns_persist_with_the_rest_of_settings() {
    let (_dir, db) = open_test_db();
    db.set_ignore_patterns(&["ls".to_string(), "git fetch".to_string()])
        .unwrap();
    let settings = db.get_collection_settings().unwrap();
    assert_eq!(
        settings.ignore_commands,
        vec!["ls".to_string(), "git fetch".to_string()]
    );
    // Defaults for a fresh database: no ignore patterns.
    let (_dir2, db2) = open_test_db();
    assert!(db2
        .get_collection_settings()
        .unwrap()
        .ignore_commands
        .is_empty());
}
