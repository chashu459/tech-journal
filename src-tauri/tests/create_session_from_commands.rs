//! Create a session from selected commands: one transaction creates
//! the session and links the commands directly to it. All against
//! real SQLite files — no mocks.

mod common;

use common::open_test_db;
use std::io::Write;
use tech_journal::db::Db;
use tech_journal::models::QueuedCommand;

fn queued(id: &str, text: &str, at: &str) -> QueuedCommand {
    QueuedCommand {
        id: id.to_string(),
        device_identifier: None,
        command_text: text.to_string(),
        occurred_at: at.to_string(),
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

/// Ingest commands through the real queue drain, so the rows under
/// test are exactly what the hooks produce.
fn ingest(db: &Db, dir: &tempfile::TempDir, cmds: &[QueuedCommand]) {
    let path = dir.path().join("commands.jsonl");
    {
        let mut f = std::fs::File::create(&path).unwrap();
        for q in cmds {
            writeln!(f, "{}", serde_json::to_string(q).unwrap()).unwrap();
        }
    }
    let report = db.drain_command_queue(&path).unwrap();
    assert_eq!(
        report.invalid, 0,
        "test fixture commands must ingest cleanly"
    );
}

fn two_commands(dir: &tempfile::TempDir, db: &Db) -> (String, String) {
    ingest(
        db,
        dir,
        &[
            queued(
                "00000000-0000-4000-8000-000000000001",
                "git status",
                "2026-12-05T10:00:00Z",
            ),
            queued(
                "00000000-0000-4000-8000-000000000002",
                "cargo test",
                "2026-12-05T10:01:00Z",
            ),
        ],
    );
    (
        "00000000-0000-4000-8000-000000000001".to_string(),
        "00000000-0000-4000-8000-000000000002".to_string(),
    )
}

#[test]
fn creates_session_in_progress_with_direct_links() {
    let (dir, db) = open_test_db();
    let (c1, c2) = two_commands(&dir, &db);
    let session = db
        .create_session_with_commands("Debug the drain", Some("Flaky drain test"), &[c1, c2])
        .unwrap();
    assert_eq!(session.status, "in_progress");
    assert_eq!(session.outcome, None);
    assert_eq!(session.completed_at, None);
    assert!(session.started_at.is_some());
    assert_eq!(session.title, "Debug the drain");
    assert_eq!(session.description.as_deref(), Some("Flaky drain test"));
    assert_eq!(session.device_id, None);
    // The session is listed, and its combined command view shows
    // both commands as direct links with no entry sources.
    assert!(db
        .list_experiment_sessions()
        .unwrap()
        .iter()
        .any(|s| s.id == session.id));
    let commands = db.commands_for_session(&session.id).unwrap();
    assert_eq!(commands.len(), 2);
    assert!(commands.iter().all(|c| c.direct));
    assert!(commands.iter().all(|c| c.via_entries.is_empty()));
    assert_eq!(commands[0].command.command_text, "git status");
    assert_eq!(commands[1].command.command_text, "cargo test");
}

#[test]
fn unknown_command_id_rolls_back_with_no_session_left_behind() {
    let (dir, db) = open_test_db();
    let (c1, _) = two_commands(&dir, &db);
    let before = db.list_experiment_sessions().unwrap().len();
    let err = db
        .create_session_with_commands(
            "Doomed session",
            None,
            &[c1, "00000000-0000-4000-8000-000000000099".to_string()],
        )
        .unwrap_err();
    assert!(err.to_string().contains("unknown command"), "{err}");
    // The failed call must not leave an orphan session behind.
    assert_eq!(db.list_experiment_sessions().unwrap().len(), before);
}

#[test]
fn duplicate_command_ids_link_once() {
    let (dir, db) = open_test_db();
    let (c1, _) = two_commands(&dir, &db);
    let session = db
        .create_session_with_commands("Dupes", None, &[c1.clone(), c1])
        .unwrap();
    assert_eq!(db.commands_for_session(&session.id).unwrap().len(), 1);
}

#[test]
fn blank_title_is_rejected_with_no_session() {
    let (dir, db) = open_test_db();
    let (c1, _) = two_commands(&dir, &db);
    for title in ["", "   "] {
        let before = db.list_experiment_sessions().unwrap().len();
        let err = db
            .create_session_with_commands(title, None, std::slice::from_ref(&c1))
            .unwrap_err();
        assert!(err.to_string().contains("title"), "{err}");
        assert_eq!(db.list_experiment_sessions().unwrap().len(), before);
    }
}

#[test]
fn empty_selection_is_rejected_with_no_session() {
    let (_dir, db) = open_test_db();
    let before = db.list_experiment_sessions().unwrap().len();
    let err = db
        .create_session_with_commands("No commands", None, &[])
        .unwrap_err();
    assert!(err.to_string().contains("at least one command"), "{err}");
    assert_eq!(db.list_experiment_sessions().unwrap().len(), before);
}

#[test]
fn creates_no_journal_entry() {
    let (dir, db) = open_test_db();
    let (c1, c2) = two_commands(&dir, &db);
    let before = db.list_journal_entries().unwrap().len();
    db.create_session_with_commands("Entry-free", None, &[c1, c2])
        .unwrap();
    assert_eq!(db.list_journal_entries().unwrap().len(), before);
}

#[test]
fn blank_description_is_stored_as_none() {
    let (dir, db) = open_test_db();
    let (c1, _) = two_commands(&dir, &db);
    let session = db
        .create_session_with_commands("Titled", Some("   "), std::slice::from_ref(&c1))
        .unwrap();
    assert_eq!(session.description, None);
    // A padded title is stored trimmed, like SessionEditor sends it.
    let session = db
        .create_session_with_commands("  Padded title  ", None, std::slice::from_ref(&c1))
        .unwrap();
    assert_eq!(session.title, "Padded title");
}
