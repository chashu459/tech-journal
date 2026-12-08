//! Migration 0011 (in-progress / ended lifecycle) and the
//! immediate `Db::start_session` API.
//!
//! Migration 0011 recreates `experiment_sessions` with a CHECK that
//! admits only `in_progress` and `ended`, mapping the retired
//! verdicts `successful` / `failed` / `abandoned` to `ended`. The
//! retrospective (`outcome`) is preserved verbatim, and every
//! relationship that pointed at a session — journal entries,
//! direct command links, command groups, active periods — must
//! survive the table recreation untouched.
//!
//! `start_session` is the immediate-start path: it returns the
//! already-active session for the current device instead of
//! creating a duplicate, creates a session with no device when
//! nothing is registered, and never invents a device.

mod common;

use common::open_test_db;
use rusqlite::{params, Connection};
use tech_journal::db::{Db, DbError};
use tech_journal::models::{NewDevice, UpdateExperimentSession};

fn is_validation_error(err: &DbError) -> bool {
    matches!(err, DbError::InvalidInput(_))
}

fn device(name: &str) -> NewDevice {
    NewDevice {
        nickname: name.to_string(),
        platform: "macos".to_string(),
        os_version: None,
        hardware_info: None,
        device_identifier: None,
        raw_identifier: Some(name.to_string()),
        first_observed_at: None,
        last_observed_at: None,
        status: None,
    }
}

/// Build a schema-v10 database the way `work_sessions.rs` does:
/// open a connection, apply migrations 0001-0010 in order from the
/// embedded sources, stamp version 10, then let `Db::open` run
/// migration 0011 over it.
fn build_v10_db(path: &std::path::Path) {
    let mut conn = Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    let migrations: [&str; 10] = [
        include_str!("../migrations/0001_initial.sql"),
        include_str!("../migrations/0002_journal_editor_fields.sql"),
        include_str!("../migrations/0003_recovery_instructions.sql"),
        include_str!("../migrations/0004_session_outcome.sql"),
        include_str!("../migrations/0005_command_activity.sql"),
        include_str!("../migrations/0006_command_important.sql"),
        include_str!("../migrations/0007_device_raw_identifier.sql"),
        include_str!("../migrations/0008_command_activity_seq.sql"),
        include_str!("../migrations/0009_command_associations.sql"),
        include_str!("../migrations/0010_work_sessions_and_groups.sql"),
    ];
    {
        let tx = conn.transaction().unwrap();
        for migration in migrations {
            tx.execute_batch(migration).unwrap();
        }
        // Record the applied migrations the way the runner does:
        // it reads `schema_migrations`, not `PRAGMA user_version`,
        // so without these rows `Db::open` would re-apply 0001 and
        // fail on the duplicate `commands` column from 0002.
        tx.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (3, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (4, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (5, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (6, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (7, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (8, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (9, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (10, '2026-12-06T00:00:00Z');",
        )
        .unwrap();
        tx.commit().unwrap();
    }
    // One device, one session in each of the four old statuses, plus
    // an entry, a direct command link, a group, and an active period
    // hanging off them — everything migration 0011 must preserve.
    conn.execute(
        "INSERT INTO devices (id, nickname, platform, raw_identifier, device_identifier, created_at, updated_at)
         VALUES ('00000000-0000-0000-0000-000000000001', 'MacBook', 'macos', 'MacBook', 'macbook',
                 '2026-12-04T09:00:00Z', '2026-12-04T09:00:00Z')",
        [],
    )
    .unwrap();
    for (id, title, status, outcome) in [
        (
            "00000000-0000-0000-0000-000000000010",
            "Working",
            "in_progress",
            None,
        ),
        (
            "00000000-0000-0000-0000-000000000011",
            "Won",
            "successful",
            Some("Pool rebuilt."),
        ),
        (
            "00000000-0000-0000-0000-000000000012",
            "Lost",
            "failed",
            Some("Drive is dead."),
        ),
        (
            "00000000-0000-0000-0000-000000000013",
            "Gave up",
            "abandoned",
            Some("NAS replaced."),
        ),
    ] {
        conn.execute(
            "INSERT INTO experiment_sessions
                (id, device_id, title, objective, description, status, started_at, completed_at, outcome, created_at, updated_at)
             VALUES (?1, '00000000-0000-0000-0000-000000000001', ?2, NULL, NULL, ?3,
                     '2026-12-04T10:00:00Z', CASE WHEN ?3 = 'in_progress' THEN NULL ELSE '2026-12-04T11:00:00Z' END,
                     ?4, '2026-12-04T10:00:00Z', '2026-12-04T11:00:00Z')",
            params![id, title, status, outcome],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO journal_entries (id, device_id, session_id, title, description, entry_type, status, created_at, updated_at)
         VALUES ('00000000-0000-0000-0000-000000000020', '00000000-0000-0000-0000-000000000001',
                 '00000000-0000-0000-0000-000000000011', 'Rebuild notes', NULL, 'general_note', 'published',
                 '2026-12-04T10:30:00Z', '2026-12-04T10:30:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO command_activity (id, device_id, command_text, working_directory, occurred_at, shell, status, source, created_at, updated_at)
         VALUES ('00000000-0000-0000-0000-000000000030', '00000000-0000-0000-0000-000000000001',
                 'zpool status', '/Users/chashu', '2026-12-04T10:15:00Z', 'zsh', 'success', 'hook',
                 '2026-12-04T10:15:00Z', '2026-12-04T10:15:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO experiment_session_commands (session_id, command_id, created_at)
         VALUES ('00000000-0000-0000-0000-000000000011', '00000000-0000-0000-0000-000000000030',
                 '2026-12-04T10:15:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO command_groups (id, session_id, title, description, created_at, updated_at)
         VALUES ('00000000-0000-0000-0000-000000000040', '00000000-0000-0000-0000-000000000011',
                 'Diagnosis', NULL, '2026-12-04T10:20:00Z', '2026-12-04T10:20:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO command_group_commands (group_id, command_id, created_at)
         VALUES ('00000000-0000-0000-0000-000000000040', '00000000-0000-0000-0000-000000000030',
                 '2026-12-04T10:20:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_active_periods (session_id, started_at, ended_at)
         VALUES ('00000000-0000-0000-0000-000000000010',
                 '2026-12-04T10:00:00Z', NULL)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_active_periods (session_id, started_at, ended_at)
         VALUES ('00000000-0000-0000-0000-000000000011',
                 '2026-12-04T10:00:00Z', '2026-12-04T11:00:00Z')",
        [],
    )
    .unwrap();
}

#[test]
fn migration_0011_maps_old_statuses_and_preserves_everything_else() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    build_v10_db(&path);
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), 11);

    let sessions = db.list_experiment_sessions().unwrap();
    assert_eq!(sessions.len(), 4);
    let by_title: std::collections::HashMap<&str, &tech_journal::models::ExperimentSession> =
        sessions.iter().map(|s| (s.title.as_str(), s)).collect();
    assert_eq!(by_title["Working"].status, "in_progress");
    assert_eq!(by_title["Won"].status, "ended");
    assert_eq!(by_title["Lost"].status, "ended");
    assert_eq!(by_title["Gave up"].status, "ended");
    // Retrospectives carry over verbatim; completion times are kept.
    assert_eq!(by_title["Won"].outcome.as_deref(), Some("Pool rebuilt."));
    assert_eq!(by_title["Lost"].outcome.as_deref(), Some("Drive is dead."));
    assert_eq!(
        by_title["Gave up"].outcome.as_deref(),
        Some("NAS replaced.")
    );
    assert_eq!(by_title["Working"].outcome, None);
    assert!(by_title["Working"].completed_at.is_none());
    assert!(by_title["Won"].completed_at.is_some());
    // The open active period of the still-running session survives.
    let active = db
        .active_session_for_device("00000000-0000-0000-0000-000000000001")
        .unwrap();
    assert_eq!(active.as_ref().map(|s| s.title.as_str()), Some("Working"));

    // Relationships survive the table recreation.
    let entry = db
        .get_journal_entry("00000000-0000-0000-0000-000000000020")
        .unwrap()
        .unwrap();
    assert_eq!(
        entry.session_id.as_deref(),
        Some("00000000-0000-0000-0000-000000000011")
    );
    let detail = db
        .get_experiment_session_detail("00000000-0000-0000-0000-000000000011")
        .unwrap()
        .unwrap();
    assert_eq!(detail.commands.len(), 1);
    assert!(detail.commands[0].direct);
    assert_eq!(detail.groups.len(), 1);
    assert_eq!(detail.groups[0].title, "Diagnosis");

    // Foreign keys are intact after the recreation (checked on a
    // second connection to the same file).
    drop(db);
    let conn = Connection::open(&path).unwrap();
    let violations: Vec<(String, String, String)> = conn
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(violations, Vec::<(String, String, String)>::new());
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
}

#[test]
fn migration_0011_check_rejects_retired_statuses_and_accepts_ended() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    build_v10_db(&path);
    let db = Db::open(&path).unwrap();
    // A raw insert of a retired status must fail at the CHECK.
    let conn = Connection::open(&path).unwrap();
    let err = conn
        .execute(
            "INSERT INTO experiment_sessions
                (id, title, status, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000099', 'Sneaky', 'successful',
                     '2026-12-04T12:00:00Z', '2026-12-04T12:00:00Z')",
            [],
        )
        .unwrap_err();
    assert!(err.to_string().contains("CHECK"), "got {err}");
    // And 'ended' inserts cleanly.
    conn.execute(
        "INSERT INTO experiment_sessions
            (id, title, status, created_at, updated_at)
         VALUES ('00000000-0000-0000-0000-000000000098', 'Fine', 'ended',
                 '2026-12-04T12:00:00Z', '2026-12-04T12:00:00Z')",
        [],
    )
    .unwrap();
    assert_eq!(
        db.get_experiment_session("00000000-0000-0000-0000-000000000098")
            .unwrap()
            .unwrap()
            .status,
        "ended"
    );
}

// ---------------------------------------------------------------- start_session

#[test]
fn start_session_creates_an_in_progress_session_on_the_current_device() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook")).unwrap();
    let result = db
        .start_session(Some(mac.id.clone()), "Session — Dec 7, 2026")
        .unwrap();
    assert!(result.created);
    assert_eq!(result.session.status, "in_progress");
    assert_eq!(result.session.device_id.as_deref(), Some(mac.id.as_str()));
    assert_eq!(result.session.title, "Session — Dec 7, 2026");
    assert!(result.session.started_at.is_some());
    assert!(result.session.completed_at.is_none());
    // It is the active session for the device.
    let active = db.active_session_for_device(&mac.id).unwrap().unwrap();
    assert_eq!(active.id, result.session.id);
}

#[test]
fn start_session_returns_the_existing_active_session_instead_of_duplicating() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook")).unwrap();
    let first = db.start_session(Some(mac.id.clone()), "First").unwrap();
    assert!(first.created);
    let second = db
        .start_session(Some(mac.id.clone()), "Second title")
        .unwrap();
    assert!(!second.created);
    assert_eq!(second.session.id, first.session.id);
    assert_eq!(second.session.title, "First");
    assert_eq!(db.list_experiment_sessions().unwrap().len(), 1);
}

#[test]
fn start_session_after_ending_creates_a_fresh_session() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook")).unwrap();
    let first = db.start_session(Some(mac.id.clone()), "First").unwrap();
    db.update_experiment_session(
        &first.session.id,
        &UpdateExperimentSession {
            status: Some("ended".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let second = db.start_session(Some(mac.id.clone()), "Second").unwrap();
    assert!(second.created);
    assert_ne!(second.session.id, first.session.id);
    assert_eq!(db.list_experiment_sessions().unwrap().len(), 2);
}

#[test]
fn start_session_with_no_device_creates_a_device_less_session() {
    let (_dir, db) = open_test_db();
    // No devices registered at all: the session is created without
    // a device rather than inventing one.
    let result = db.start_session(None, "No device yet").unwrap();
    assert!(result.created);
    assert_eq!(result.session.device_id, None);
    assert_eq!(result.session.status, "in_progress");
    assert_eq!(result.session.title, "No device yet");
}

#[test]
fn start_session_with_a_blank_title_falls_back_to_untitled() {
    let (_dir, db) = open_test_db();
    let result = db.start_session(None, "   ").unwrap();
    assert!(result.created);
    assert_eq!(result.session.title, "Untitled session");
    // A second blank start returns the same session, not a new
    // untitled one.
    let again = db.start_session(None, "").unwrap();
    assert!(!again.created);
    assert_eq!(again.session.id, result.session.id);
    assert_eq!(again.session.title, "Untitled session");
}

#[test]
fn start_session_rejects_an_unknown_device_id() {
    let (_dir, db) = open_test_db();
    let err = db
        .start_session(Some("no-such-device".to_string()), "Title")
        .unwrap_err();
    assert!(is_validation_error(&err), "got {err:?}");
}

#[test]
fn start_session_is_scoped_per_device() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook")).unwrap();
    let win = db.create_device(&device("Windows PC")).unwrap();
    let mac_session = db.start_session(Some(mac.id.clone()), "Mac work").unwrap();
    // A different device gets its own session; the Mac one is
    // untouched.
    let win_session = db
        .start_session(Some(win.id.clone()), "Windows work")
        .unwrap();
    assert!(win_session.created);
    assert_ne!(win_session.session.id, mac_session.session.id);
    assert_eq!(
        win_session.session.device_id.as_deref(),
        Some(win.id.as_str())
    );
    // And starting again on the Mac returns the Mac session.
    let again = db.start_session(Some(mac.id.clone()), "Other").unwrap();
    assert!(!again.created);
    assert_eq!(again.session.id, mac_session.session.id);
}
