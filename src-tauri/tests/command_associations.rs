//! Command associations (migration 0009): the two junction tables,
//! bulk link/unlink, and the session's combined direct + inherited
//! command list. All against real SQLite files — no mocks.

mod common;

use common::open_test_db;
use std::io::Write;
use tech_journal::db::{Db, DbError, CURRENT_SCHEMA_VERSION};
use tech_journal::models::{NewExperimentSession, NewJournalEntry, QueuedCommand};

const MIGRATION_0001: &str = include_str!("../migrations/0001_initial.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_journal_editor_fields.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_recovery_instructions.sql");
const MIGRATION_0004: &str = include_str!("../migrations/0004_session_outcome.sql");
const MIGRATION_0005: &str = include_str!("../migrations/0005_command_activity.sql");
const MIGRATION_0006: &str = include_str!("../migrations/0006_command_important.sql");
const MIGRATION_0007: &str = include_str!("../migrations/0007_device_raw_identifier.sql");
const MIGRATION_0008: &str = include_str!("../migrations/0008_command_activity_seq.sql");

fn session(title: &str) -> NewExperimentSession {
    NewExperimentSession {
        device_id: None,
        title: title.to_string(),
        objective: None,
        description: None,
        status: None,
        started_at: None,
        completed_at: None,
        outcome: None,
    }
}

fn entry(title: &str, session_id: Option<String>) -> NewJournalEntry {
    NewJournalEntry {
        device_id: None,
        title: title.to_string(),
        entry_type: "troubleshooting".to_string(),
        description: None,
        reason: None,
        procedure: None,
        outcome: None,
        recovery_instructions: None,
        commands: None,
        file_paths: None,
        session_id,
        source: None,
        status: Some("published".to_string()),
        occurred_at: None,
    }
}

fn queued(id: &str, text: &str, at: &str, device_identifier: Option<&str>) -> QueuedCommand {
    QueuedCommand {
        id: id.to_string(),
        device_identifier: device_identifier.map(|s| s.to_string()),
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
/// test are exactly what the hooks produce (including seq order).
fn ingest(db: &Db, dir: &tempfile::TempDir, cmds: &[QueuedCommand]) -> i64 {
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
    report.ingested
}

fn ids(cmds: &[tech_journal::models::CommandActivity]) -> Vec<String> {
    cmds.iter().map(|c| c.id.clone()).collect()
}

// -------------------------------------------------------------- migration
#[test]
fn migration_0009_applies_to_a_0008_database_and_keeps_old_data() {
    use rusqlite::Connection;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        // Build a 0008-only database by hand, with one device, one
        // entry in one session, and one unregistered command (NULL
        // device_id) — all predate associations.
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(MIGRATION_0004).unwrap();
        conn.execute_batch(MIGRATION_0005).unwrap();
        conn.execute_batch(MIGRATION_0006).unwrap();
        conn.execute_batch(MIGRATION_0007).unwrap();
        conn.execute_batch(MIGRATION_0008).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (3, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (4, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (5, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (6, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (7, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (8, '2026-12-05T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO devices (id, nickname, platform, status, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000001', 'Mac', 'macos', 'active', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO experiment_sessions (id, title, status, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000002', 'Old session', 'in_progress', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO journal_entries (id, title, entry_type, status, session_id, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000003', 'Old entry', 'troubleshooting', 'published', '00000000-0000-0000-0000-000000000002', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO command_activity (id, device_id, device_identifier, command_text, occurred_at, shell, status, source, important, seq, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000004', NULL, NULL, 'git status', '2026-12-05T10:00:00Z', 'zsh', 'success', 'zsh-hook/1', 0, 1, '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z')",
            [],
        )
        .unwrap();
    }
    // Opening through Db must migrate 8 -> 9, idempotently, and the
    // old rows must survive with the new tables usable.
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 11);
    assert!(db
        .get_device("00000000-0000-0000-0000-000000000001")
        .unwrap()
        .is_some());
    assert!(db
        .get_journal_entry("00000000-0000-0000-0000-000000000003")
        .unwrap()
        .is_some());
    assert!(db
        .get_experiment_session("00000000-0000-0000-0000-000000000002")
        .unwrap()
        .is_some());
    assert!(db
        .get_command_activity("00000000-0000-0000-0000-000000000004")
        .unwrap()
        .is_some());
    // The new tables exist and accept links for the old rows.
    assert_eq!(
        db.link_commands_to_entry(
            "00000000-0000-0000-0000-000000000003",
            &["00000000-0000-0000-0000-000000000004".to_string()],
        )
        .unwrap(),
        1
    );
    drop(db);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 11);
    assert_eq!(
        db2.commands_for_journal_entry("00000000-0000-0000-0000-000000000003")
            .unwrap()
            .len(),
        1
    );
}

// ------------------------------------------------------- duplicate links
#[test]
fn duplicate_associations_are_prevented_by_the_primary_key() {
    let (dir, db) = open_test_db();
    let e = db.create_journal_entry(&entry("Entry", None)).unwrap();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    assert_eq!(
        db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
            .unwrap(),
        1
    );
    // Second link is a harmless no-op, not an error and not a row.
    assert_eq!(
        db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
            .unwrap(),
        0
    );
    assert_eq!(db.commands_for_journal_entry(&e.id).unwrap().len(), 1);
    assert_eq!(
        db.link_commands_to_session(&s.id, std::slice::from_ref(&cmd))
            .unwrap(),
        1
    );
    assert_eq!(
        db.link_commands_to_session(&s.id, std::slice::from_ref(&cmd))
            .unwrap(),
        0
    );
    assert_eq!(db.commands_for_session(&s.id).unwrap().len(), 1);
}

// ------------------------------------------------- foreign-key deletion
#[test]
fn deleting_an_entry_removes_its_association_rows_only() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(s.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
        .unwrap();
    db.link_commands_to_session(&s.id, std::slice::from_ref(&cmd))
        .unwrap();
    assert!(db.delete_journal_entry(&e.id).unwrap());
    // The entry is gone, its link with it — but the command, the
    // session, and the session's direct link all survive.
    assert!(db.get_journal_entry(&e.id).unwrap().is_none());
    assert!(db.get_command_activity(&cmd).unwrap().is_some());
    assert!(db.get_experiment_session(&s.id).unwrap().is_some());
    let combined = db.commands_for_session(&s.id).unwrap();
    assert_eq!(combined.len(), 1);
    assert!(combined[0].direct);
    assert!(combined[0].via_entries.is_empty());
}

#[test]
fn deleting_a_session_removes_its_direct_rows_only() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(s.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
        .unwrap();
    db.link_commands_to_session(&s.id, std::slice::from_ref(&cmd))
        .unwrap();
    assert!(db.delete_experiment_session(&s.id).unwrap());
    // The session and its direct link are gone; the entry is kept
    // (unlinked from the session, per ON DELETE SET NULL) with its
    // command link intact, and the command survives.
    assert!(db.get_experiment_session(&s.id).unwrap().is_none());
    let kept = db.get_journal_entry(&e.id).unwrap().unwrap();
    assert!(kept.session_id.is_none());
    assert_eq!(db.commands_for_journal_entry(&e.id).unwrap().len(), 1);
    assert!(db.get_command_activity(&cmd).unwrap().is_some());
}

#[test]
fn deleting_a_command_removes_its_association_rows() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(s.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
        .unwrap();
    db.link_commands_to_session(&s.id, std::slice::from_ref(&cmd))
        .unwrap();
    assert!(db.delete_command_activity(&cmd).unwrap());
    assert!(db.commands_for_journal_entry(&e.id).unwrap().is_empty());
    assert!(db.commands_for_session(&s.id).unwrap().is_empty());
    assert!(db.get_journal_entry(&e.id).unwrap().is_some());
    assert!(db.get_experiment_session(&s.id).unwrap().is_some());
}

// --------------------------------------------------- entry associations
#[test]
fn link_one_command_to_one_entry() {
    let (dir, db) = open_test_db();
    let e = db.create_journal_entry(&entry("Entry", None)).unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    assert_eq!(
        db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
            .unwrap(),
        1
    );
    let got = db.commands_for_journal_entry(&e.id).unwrap();
    assert_eq!(ids(&got), vec![cmd]);
}

#[test]
fn link_multiple_commands_to_one_entry_in_chronological_order() {
    let (dir, db) = open_test_db();
    let e = db.create_journal_entry(&entry("Entry", None)).unwrap();
    // Ingested newest-first; the entry view must still read oldest-first.
    ingest(
        &db,
        &dir,
        &[
            queued(
                "00000000-0000-4000-8000-000000000003",
                "third",
                "2026-12-05T12:00:00Z",
                Some("test-mac"),
            ),
            queued(
                "00000000-0000-4000-8000-000000000001",
                "first",
                "2026-12-05T10:00:00Z",
                Some("test-mac"),
            ),
            queued(
                "00000000-0000-4000-8000-000000000002",
                "second",
                "2026-12-05T11:00:00Z",
                Some("test-mac"),
            ),
        ],
    );
    let all = vec![
        "00000000-0000-4000-8000-000000000001".to_string(),
        "00000000-0000-4000-8000-000000000002".to_string(),
        "00000000-0000-4000-8000-000000000003".to_string(),
    ];
    assert_eq!(db.link_commands_to_entry(&e.id, &all).unwrap(), 3);
    let got = db.commands_for_journal_entry(&e.id).unwrap();
    assert_eq!(ids(&got), all);
    assert_eq!(got[0].command_text, "first");
    assert_eq!(got[2].command_text, "third");
}

#[test]
fn same_second_commands_order_by_seq() {
    let (dir, db) = open_test_db();
    let e = db.create_journal_entry(&entry("Entry", None)).unwrap();
    ingest(
        &db,
        &dir,
        &[
            queued(
                "00000000-0000-4000-8000-000000000001",
                "drained first",
                "2026-12-05T10:00:00Z",
                Some("test-mac"),
            ),
            queued(
                "00000000-0000-4000-8000-000000000002",
                "drained second",
                "2026-12-05T10:00:00Z",
                Some("test-mac"),
            ),
        ],
    );
    db.link_commands_to_entry(
        &e.id,
        &[
            "00000000-0000-4000-8000-000000000002".to_string(),
            "00000000-0000-4000-8000-000000000001".to_string(),
        ],
    )
    .unwrap();
    let got = db.commands_for_journal_entry(&e.id).unwrap();
    assert_eq!(got[0].command_text, "drained first");
    assert_eq!(got[1].command_text, "drained second");
}

#[test]
fn one_command_links_to_multiple_entries() {
    let (dir, db) = open_test_db();
    let e1 = db.create_journal_entry(&entry("Entry one", None)).unwrap();
    let e2 = db.create_journal_entry(&entry("Entry two", None)).unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_entry(&e1.id, std::slice::from_ref(&cmd))
        .unwrap();
    db.link_commands_to_entry(&e2.id, std::slice::from_ref(&cmd))
        .unwrap();
    assert_eq!(db.commands_for_journal_entry(&e1.id).unwrap().len(), 1);
    assert_eq!(db.commands_for_journal_entry(&e2.id).unwrap().len(), 1);
}

#[test]
fn unlink_removes_only_the_association() {
    let (dir, db) = open_test_db();
    let e = db.create_journal_entry(&entry("Entry", None)).unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
        .unwrap();
    assert!(db.unlink_command_from_entry(&e.id, &cmd).unwrap());
    assert!(db.commands_for_journal_entry(&e.id).unwrap().is_empty());
    // Neither side was deleted, and unlinking again is a no-op.
    assert!(db.get_journal_entry(&e.id).unwrap().is_some());
    assert!(db.get_command_activity(&cmd).unwrap().is_some());
    assert!(!db.unlink_command_from_entry(&e.id, &cmd).unwrap());
}

#[test]
fn link_rejects_unknown_entry_and_command() {
    let (dir, db) = open_test_db();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    assert!(matches!(
        db.link_commands_to_entry("no-such-entry", std::slice::from_ref(&cmd)),
        Err(DbError::NotFound(_))
    ));
    let e = db.create_journal_entry(&entry("Entry", None)).unwrap();
    assert!(matches!(
        db.link_commands_to_entry(&e.id, &["no-such-command".to_string()]),
        Err(DbError::InvalidInput(_))
    ));
}

#[test]
fn failed_bulk_link_to_entry_rolls_back_completely() {
    let (dir, db) = open_test_db();
    let e = db.create_journal_entry(&entry("Entry", None)).unwrap();
    ingest(
        &db,
        &dir,
        &[
            queued(
                "00000000-0000-4000-8000-000000000001",
                "git status",
                "2026-12-05T10:00:00Z",
                Some("test-mac"),
            ),
            queued(
                "00000000-0000-4000-8000-000000000002",
                "cargo test",
                "2026-12-05T10:01:00Z",
                Some("test-mac"),
            ),
        ],
    );
    let err = db.link_commands_to_entry(
        &e.id,
        &[
            "00000000-0000-4000-8000-000000000001".to_string(),
            "00000000-0000-4000-8000-000000000002".to_string(),
            "no-such-command".to_string(),
        ],
    );
    assert!(matches!(err, Err(DbError::InvalidInput(_))));
    // Neither valid command was linked: the bulk link is atomic.
    assert!(db.commands_for_journal_entry(&e.id).unwrap().is_empty());
}

#[test]
fn link_with_empty_list_is_a_noop() {
    let (_dir, db) = open_test_db();
    let e = db.create_journal_entry(&entry("Entry", None)).unwrap();
    assert_eq!(db.link_commands_to_entry(&e.id, &[]).unwrap(), 0);
}

// ------------------------------------------------- session associations
#[test]
fn link_commands_directly_to_a_session() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    ingest(
        &db,
        &dir,
        &[
            queued(
                "00000000-0000-4000-8000-000000000001",
                "git status",
                "2026-12-05T10:00:00Z",
                Some("test-mac"),
            ),
            queued(
                "00000000-0000-4000-8000-000000000002",
                "cargo test",
                "2026-12-05T11:00:00Z",
                Some("test-mac"),
            ),
        ],
    );
    assert_eq!(
        db.link_commands_to_session(
            &s.id,
            &[
                "00000000-0000-4000-8000-000000000001".to_string(),
                "00000000-0000-4000-8000-000000000002".to_string(),
            ],
        )
        .unwrap(),
        2
    );
    let got = db.commands_for_session(&s.id).unwrap();
    assert_eq!(got.len(), 2);
    assert!(got.iter().all(|sc| sc.direct));
    assert!(got.iter().all(|sc| sc.via_entries.is_empty()));
    assert_eq!(got[0].command.command_text, "git status");
}

#[test]
fn unlink_direct_session_link_keeps_the_command() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_session(&s.id, std::slice::from_ref(&cmd))
        .unwrap();
    assert!(db.unlink_command_from_session(&s.id, &cmd).unwrap());
    assert!(db.commands_for_session(&s.id).unwrap().is_empty());
    assert!(db.get_command_activity(&cmd).unwrap().is_some());
    assert!(!db.unlink_command_from_session(&s.id, &cmd).unwrap());
}

#[test]
fn link_to_session_rejects_unknown_session_and_command() {
    let (dir, db) = open_test_db();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    assert!(matches!(
        db.link_commands_to_session("no-such-session", std::slice::from_ref(&cmd)),
        Err(DbError::NotFound(_))
    ));
    let s = db.create_experiment_session(&session("Session")).unwrap();
    assert!(matches!(
        db.link_commands_to_session(&s.id, &["no-such-command".to_string()]),
        Err(DbError::InvalidInput(_))
    ));
}

#[test]
fn failed_bulk_link_to_session_rolls_back_completely() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let err = db.link_commands_to_session(
        &s.id,
        &[
            "00000000-0000-4000-8000-000000000001".to_string(),
            "no-such-command".to_string(),
        ],
    );
    assert!(matches!(err, Err(DbError::InvalidInput(_))));
    assert!(db.commands_for_session(&s.id).unwrap().is_empty());
}

// ------------------------------------------- combined session retrieval
#[test]
fn session_combines_direct_and_inherited_commands_with_sources() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(s.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[
            queued(
                "00000000-0000-4000-8000-000000000001",
                "direct only",
                "2026-12-05T10:00:00Z",
                Some("test-mac"),
            ),
            queued(
                "00000000-0000-4000-8000-000000000002",
                "inherited only",
                "2026-12-05T11:00:00Z",
                Some("test-mac"),
            ),
            queued(
                "00000000-0000-4000-8000-000000000003",
                "both ways",
                "2026-12-05T12:00:00Z",
                Some("test-mac"),
            ),
        ],
    );
    let (a, b, c) = (
        "00000000-0000-4000-8000-000000000001".to_string(),
        "00000000-0000-4000-8000-000000000002".to_string(),
        "00000000-0000-4000-8000-000000000003".to_string(),
    );
    db.link_commands_to_session(&s.id, &[a.clone(), c.clone()])
        .unwrap();
    db.link_commands_to_entry(&e.id, &[b.clone(), c.clone()])
        .unwrap();
    let got = db.commands_for_session(&s.id).unwrap();
    assert_eq!(got.len(), 3);
    // Chronological, oldest first.
    assert_eq!(got[0].command.command_text, "direct only");
    assert!(got[0].direct);
    assert!(got[0].via_entries.is_empty());
    assert_eq!(got[1].command.command_text, "inherited only");
    assert!(!got[1].direct);
    assert_eq!(got[1].via_entries.len(), 1);
    assert_eq!(got[1].via_entries[0].entry_id, e.id);
    assert_eq!(got[1].via_entries[0].title, "Entry");
    // Listed once, with both sources.
    assert_eq!(got[2].command.command_text, "both ways");
    assert!(got[2].direct);
    assert_eq!(got[2].via_entries.len(), 1);
}

#[test]
fn entry_link_does_not_create_a_direct_session_link() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(s.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
        .unwrap();
    let got = db.commands_for_session(&s.id).unwrap();
    assert_eq!(got.len(), 1);
    assert!(!got[0].direct);
    // There is no direct row to remove.
    assert!(!db.unlink_command_from_session(&s.id, &cmd).unwrap());
}

#[test]
fn removing_the_direct_link_preserves_inherited_visibility() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(s.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_session(&s.id, std::slice::from_ref(&cmd))
        .unwrap();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
        .unwrap();
    assert!(db.unlink_command_from_session(&s.id, &cmd).unwrap());
    let got = db.commands_for_session(&s.id).unwrap();
    assert_eq!(got.len(), 1);
    assert!(!got[0].direct);
    assert_eq!(got[0].via_entries.len(), 1);
}

#[test]
fn removing_the_entry_link_preserves_the_direct_link() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(s.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_session(&s.id, std::slice::from_ref(&cmd))
        .unwrap();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
        .unwrap();
    assert!(db.unlink_command_from_entry(&e.id, &cmd).unwrap());
    let got = db.commands_for_session(&s.id).unwrap();
    assert_eq!(got.len(), 1);
    assert!(got[0].direct);
    assert!(got[0].via_entries.is_empty());
}

#[test]
fn command_linked_through_two_entries_in_one_session_is_listed_once() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e1 = db
        .create_journal_entry(&entry("Alpha entry", Some(s.id.clone())))
        .unwrap();
    let e2 = db
        .create_journal_entry(&entry("Beta entry", Some(s.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_entry(&e1.id, std::slice::from_ref(&cmd))
        .unwrap();
    db.link_commands_to_entry(&e2.id, std::slice::from_ref(&cmd))
        .unwrap();
    let got = db.commands_for_session(&s.id).unwrap();
    assert_eq!(got.len(), 1);
    assert!(!got[0].direct);
    assert_eq!(got[0].via_entries.len(), 2);
    assert_eq!(got[0].via_entries[0].title, "Alpha entry");
    assert_eq!(got[0].via_entries[1].title, "Beta entry");
}

#[test]
fn command_with_null_device_id_links_normally() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e = db.create_journal_entry(&entry("Entry", None)).unwrap();
    // No device_identifier at all: the hook ran on an unregistered
    // machine, so the stored row has device_id NULL.
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            None,
        )],
    );
    let stored = db
        .get_command_activity("00000000-0000-4000-8000-000000000001")
        .unwrap()
        .unwrap();
    assert!(stored.device_id.is_none());
    let cmd = stored.id.clone();
    assert_eq!(
        db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
            .unwrap(),
        1
    );
    assert_eq!(
        db.link_commands_to_session(&s.id, std::slice::from_ref(&cmd))
            .unwrap(),
        1
    );
    assert_eq!(db.commands_for_journal_entry(&e.id).unwrap().len(), 1);
    assert_eq!(db.commands_for_session(&s.id).unwrap().len(), 1);
}

#[test]
fn detail_views_carry_the_associated_commands() {
    let (dir, db) = open_test_db();
    let s = db.create_experiment_session(&session("Session")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(s.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[
            queued(
                "00000000-0000-4000-8000-000000000001",
                "direct only",
                "2026-12-05T10:00:00Z",
                Some("test-mac"),
            ),
            queued(
                "00000000-0000-4000-8000-000000000002",
                "inherited only",
                "2026-12-05T11:00:00Z",
                Some("test-mac"),
            ),
        ],
    );
    let (a, b) = (
        "00000000-0000-4000-8000-000000000001".to_string(),
        "00000000-0000-4000-8000-000000000002".to_string(),
    );
    db.link_commands_to_session(&s.id, std::slice::from_ref(&a))
        .unwrap();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&b))
        .unwrap();
    let entry_detail = db.get_journal_entry_detail(&e.id).unwrap().unwrap();
    assert_eq!(ids(&entry_detail.commands), vec![b.clone()]);
    let session_detail = db.get_experiment_session_detail(&s.id).unwrap().unwrap();
    assert_eq!(session_detail.commands.len(), 2);
    assert_eq!(session_detail.commands[0].command.id, a);
    assert!(session_detail.commands[0].direct);
    assert_eq!(session_detail.commands[1].command.id, b);
    assert!(!session_detail.commands[1].direct);
}

/// M2 (sessions audit): inherited visibility follows the entry's
/// current session membership, because `commands_for_session`
/// derives it at read time from `journal_entries.session_id`.
/// Reassigning the entry moves the command between sessions, and
/// unlinking the entry drops the inherited visibility — while the
/// entry↔command link itself is never touched.
#[test]
fn entry_reassignment_moves_inherited_visibility_between_sessions() {
    let (dir, db) = open_test_db();
    let a = db.create_experiment_session(&session("Session A")).unwrap();
    let b = db.create_experiment_session(&session("Session B")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(a.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
        .unwrap();
    // Visible in A through the entry only — no direct link.
    let in_a = db.commands_for_session(&a.id).unwrap();
    assert_eq!(in_a.len(), 1);
    assert_eq!(in_a[0].command.id, cmd);
    assert!(!in_a[0].direct);
    assert_eq!(in_a[0].via_entries.len(), 1);
    assert_eq!(in_a[0].via_entries[0].entry_id, e.id);
    assert!(db.commands_for_session(&b.id).unwrap().is_empty());
    // Reassign the entry to B: the command follows it.
    let moved = db.link_entry_to_session(&e.id, &b.id).unwrap();
    assert_eq!(moved.session_id.as_deref(), Some(b.id.as_str()));
    assert!(db.commands_for_session(&a.id).unwrap().is_empty());
    let in_b = db.commands_for_session(&b.id).unwrap();
    assert_eq!(in_b.len(), 1);
    assert_eq!(in_b[0].command.id, cmd);
    assert!(!in_b[0].direct);
    // The entry↔command link itself is intact.
    assert_eq!(
        ids(&db.commands_for_journal_entry(&e.id).unwrap()),
        vec![cmd.clone()]
    );
    // Unlink the entry from B: inherited visibility ends, the entry
    // link survives.
    let unlinked = db.unlink_entry_from_session(&e.id).unwrap();
    assert!(unlinked.session_id.is_none());
    assert!(db.commands_for_session(&b.id).unwrap().is_empty());
    assert_eq!(
        ids(&db.commands_for_journal_entry(&e.id).unwrap()),
        vec![cmd.clone()]
    );
}

/// M2: reassigning or unlinking an entry must not create, remove,
/// or modify the session's DIRECT command associations.
#[test]
fn entry_reassignment_leaves_direct_session_links_untouched() {
    let (dir, db) = open_test_db();
    let a = db.create_experiment_session(&session("Session A")).unwrap();
    let b = db.create_experiment_session(&session("Session B")).unwrap();
    let e = db
        .create_journal_entry(&entry("Entry", Some(a.id.clone())))
        .unwrap();
    ingest(
        &db,
        &dir,
        &[queued(
            "00000000-0000-4000-8000-000000000001",
            "git status",
            "2026-12-05T10:00:00Z",
            Some("test-mac"),
        )],
    );
    let cmd = "00000000-0000-4000-8000-000000000001".to_string();
    db.link_commands_to_session(&a.id, std::slice::from_ref(&cmd))
        .unwrap();
    db.link_commands_to_entry(&e.id, std::slice::from_ref(&cmd))
        .unwrap();
    // Both sources in A.
    let in_a = db.commands_for_session(&a.id).unwrap();
    assert_eq!(in_a.len(), 1);
    assert!(in_a[0].direct);
    assert_eq!(in_a[0].via_entries.len(), 1);
    // Move the entry to B: A keeps the direct link only, B gains
    // the inherited one.
    db.link_entry_to_session(&e.id, &b.id).unwrap();
    let in_a = db.commands_for_session(&a.id).unwrap();
    assert_eq!(in_a.len(), 1);
    assert_eq!(in_a[0].command.id, cmd);
    assert!(in_a[0].direct);
    assert!(in_a[0].via_entries.is_empty());
    let in_b = db.commands_for_session(&b.id).unwrap();
    assert_eq!(in_b.len(), 1);
    assert!(!in_b[0].direct);
    // Unlinking the entry from B drops B's inherited row; A is
    // untouched, and the entry↔command link survives.
    db.unlink_entry_from_session(&e.id).unwrap();
    assert!(db.commands_for_session(&b.id).unwrap().is_empty());
    let in_a = db.commands_for_session(&a.id).unwrap();
    assert_eq!(in_a.len(), 1);
    assert!(in_a[0].direct);
    assert_eq!(
        ids(&db.commands_for_journal_entry(&e.id).unwrap()),
        vec![cmd.clone()]
    );
}
