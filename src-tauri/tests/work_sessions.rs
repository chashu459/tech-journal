//! Automatic work sessions and retrospective command groups
//! (migration 0010): drain-time auto-association against active
//! periods, one active session per device, the retrospective blurb
//! on `outcome`, and session-scoped command groups. All against real
//! SQLite files and real queue drains — no mocks.

mod common;

use common::open_test_db;
use std::io::Write;
use tech_journal::db::{Db, DbError, CURRENT_SCHEMA_VERSION};
use tech_journal::models::{
    NewDevice, NewExperimentSession, NewJournalEntry, QueuedCommand, UpdateExperimentSession,
};

const MIGRATION_0001: &str = include_str!("../migrations/0001_initial.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_journal_editor_fields.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_recovery_instructions.sql");
const MIGRATION_0004: &str = include_str!("../migrations/0004_session_outcome.sql");
const MIGRATION_0005: &str = include_str!("../migrations/0005_command_activity.sql");
const MIGRATION_0006: &str = include_str!("../migrations/0006_command_important.sql");
const MIGRATION_0007: &str = include_str!("../migrations/0007_device_raw_identifier.sql");
const MIGRATION_0008: &str = include_str!("../migrations/0008_command_activity_seq.sql");
const MIGRATION_0009: &str = include_str!("../migrations/0009_command_associations.sql");

fn uuid(n: u8) -> String {
    format!("00000000-0000-4000-8000-0000000000{n:02x}")
}

fn device_with_identifier(identifier: &str) -> NewDevice {
    NewDevice {
        nickname: "Test Mac".to_string(),
        platform: "macos".to_string(),
        os_version: None,
        hardware_info: None,
        device_identifier: Some(identifier.to_string()),
        raw_identifier: None,
        first_observed_at: None,
        last_observed_at: None,
        status: None,
    }
}

fn session_on_device(
    title: &str,
    device_id: Option<String>,
    started_at: &str,
) -> NewExperimentSession {
    NewExperimentSession {
        device_id,
        title: title.to_string(),
        objective: None,
        description: None,
        status: None,
        started_at: Some(started_at.to_string()),
        completed_at: None,
        outcome: None,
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

fn close_with_outcome(db: &Db, id: &str, outcome: &str) -> tech_journal::models::ExperimentSession {
    db.update_experiment_session(
        id,
        &UpdateExperimentSession {
            status: Some("ended".to_string()),
            outcome: Some(outcome.to_string()),
            ..Default::default()
        },
    )
    .unwrap()
}

// -------------------------------------------------------------- migration
#[test]
fn migration_0010_applies_to_a_0009_database_and_backfills_open_periods() {
    use rusqlite::Connection;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        // Build a 0009-only database by hand: one device, one
        // in_progress session (started 2026-12-05 10:00) and one
        // closed session — both predate automatic association.
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(MIGRATION_0004).unwrap();
        conn.execute_batch(MIGRATION_0005).unwrap();
        conn.execute_batch(MIGRATION_0006).unwrap();
        conn.execute_batch(MIGRATION_0007).unwrap();
        conn.execute_batch(MIGRATION_0008).unwrap();
        conn.execute_batch(MIGRATION_0009).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (3, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (4, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (5, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (6, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (7, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (8, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (9, '2026-12-05T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO devices (id, nickname, platform, device_identifier, status, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000001', 'Mac', 'macos', 'test-mac', 'active',
                     '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO experiment_sessions
                (id, device_id, title, objective, description, status, started_at, completed_at, outcome, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000001', 'Still open', NULL, NULL, 'in_progress',
                     '2026-12-05T10:00:00Z', NULL, NULL, '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO experiment_sessions
                (id, device_id, title, objective, description, status, started_at, completed_at, outcome, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000003', '00000000-0000-0000-0000-000000000001', 'Already closed', NULL, NULL, 'successful',
                     '2026-12-04T10:00:00Z', '2026-12-04T11:00:00Z', 'Done.', '2026-12-04T10:00:00Z', '2026-12-04T11:00:00Z')",
            [],
        )
        .unwrap();
    }
    // Opening through Db must migrate 9 -> 11.
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 11);
    // The new tables exist.
    let conn = Connection::open(&path).unwrap();
    let periods: i64 = conn
        .query_row("SELECT COUNT(*) FROM session_active_periods", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        periods, 1,
        "only the in_progress session gets an open period"
    );
    let period: (String, String, Option<String>) = conn
        .query_row(
            "SELECT session_id, started_at, ended_at FROM session_active_periods",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(period.0, "00000000-0000-0000-0000-000000000002");
    assert_eq!(period.1, "2026-12-05T10:00:00Z");
    assert_eq!(period.2, None);
    let groups: i64 = conn
        .query_row("SELECT COUNT(*) FROM command_groups", [], |r| r.get(0))
        .unwrap();
    assert_eq!(groups, 0);
    // Old data is intact, and the v9 'successful' session is now
    // 'ended' with its retrospective preserved (migration 0011).
    assert_eq!(db.list_experiment_sessions().unwrap().len(), 2);
    let already_closed = db
        .get_experiment_session("00000000-0000-0000-0000-000000000003")
        .unwrap()
        .unwrap();
    assert_eq!(already_closed.status, "ended");
    assert_eq!(already_closed.outcome.as_deref(), Some("Done."));
    drop(db);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 11);
}

// ------------------------------------------------- automatic association
#[test]
fn commands_captured_during_an_active_session_associate_automatically() {
    let (_dir, db) = open_test_db();
    let device = db
        .create_device(&device_with_identifier("test-mac"))
        .unwrap();
    let session = db
        .create_experiment_session(&session_on_device(
            "Move the NAS",
            Some(device.id.clone()),
            "2026-12-05T10:00:00Z",
        ))
        .unwrap();
    let qdir = tempfile::tempdir().unwrap();
    let n = ingest(
        &db,
        &qdir,
        &[
            // During the session, on its device: associates.
            queued(
                &uuid(1),
                "ls /srv",
                "2026-12-05T10:00:01Z",
                Some("test-mac"),
            ),
            queued(&uuid(2), "df -h", "2026-12-05T10:05:00Z", Some("test-mac")),
            // Before the session started: does not associate.
            queued(&uuid(3), "uptime", "2026-12-05T09:59:59Z", Some("test-mac")),
            // Another device: does not associate.
            queued(&uuid(4), "ls", "2026-12-05T10:01:00Z", Some("other-mac")),
            // No device identifier at all: does not associate.
            queued(&uuid(5), "pwd", "2026-12-05T10:02:00Z", None),
        ],
    );
    assert_eq!(n, 5);
    let linked = db.commands_for_session(&session.id).unwrap();
    let texts: Vec<&str> = linked
        .iter()
        .map(|sc| sc.command.command_text.as_str())
        .collect();
    assert_eq!(texts, vec!["ls /srv", "df -h"]);
    assert!(linked.iter().all(|sc| sc.direct));
    assert!(linked.iter().all(|sc| sc.group_id.is_none()));
}

#[test]
fn pre_existing_in_progress_session_auto_associates_after_migration() {
    // A session that was in_progress before migration 0010 gets its
    // open period backfilled, so commands captured on its device
    // after the upgrade associate under the same rule.
    use rusqlite::Connection;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(MIGRATION_0004).unwrap();
        conn.execute_batch(MIGRATION_0005).unwrap();
        conn.execute_batch(MIGRATION_0006).unwrap();
        conn.execute_batch(MIGRATION_0007).unwrap();
        conn.execute_batch(MIGRATION_0008).unwrap();
        conn.execute_batch(MIGRATION_0009).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (3, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (4, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (5, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (6, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (7, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (8, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (9, '2026-12-05T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO devices (id, nickname, platform, device_identifier, status, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000001', 'Mac', 'macos', 'test-mac', 'active',
                     '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO experiment_sessions
                (id, device_id, title, objective, description, status, started_at, completed_at, outcome, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000001', 'Old open session', NULL, NULL, 'in_progress',
                     '2026-12-05T10:00:00Z', NULL, NULL, '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z')",
            [],
        )
        .unwrap();
    }
    let db = Db::open(&path).unwrap();
    let qdir = tempfile::tempdir().unwrap();
    ingest(
        &db,
        &qdir,
        &[queued(
            &uuid(1),
            "ls",
            "2026-12-05T10:30:00Z",
            Some("test-mac"),
        )],
    );
    let linked = db
        .commands_for_session("00000000-0000-0000-0000-000000000002")
        .unwrap();
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].command.command_text, "ls");
}

#[test]
fn closing_stops_association_but_drain_after_close_still_links_earlier_commands() {
    let (_dir, db) = open_test_db();
    let device = db
        .create_device(&device_with_identifier("test-mac"))
        .unwrap();
    let session = db
        .create_experiment_session(&session_on_device(
            "Rebuild the NAS",
            Some(device.id.clone()),
            "2026-12-05T10:00:00Z",
        ))
        .unwrap();
    let qdir = tempfile::tempdir().unwrap();
    // A command captured during the session.
    ingest(
        &db,
        &qdir,
        &[queued(
            &uuid(1),
            "ls",
            "2026-12-05T10:00:30Z",
            Some("test-mac"),
        )],
    );
    assert_eq!(db.commands_for_session(&session.id).unwrap().len(), 1);
    // Close with a retrospective blurb.
    let closed = close_with_outcome(&db, &session.id, "NAS rebuilt; two drives replaced.");
    assert_eq!(closed.status, "ended");
    assert_eq!(
        closed.outcome.as_deref(),
        Some("NAS rebuilt; two drives replaced.")
    );
    assert!(closed.completed_at.is_some());
    // A command captured during the session but drained only after
    // the close still associates: its occurred_at is inside the
    // (now ended) active period.
    ingest(
        &db,
        &qdir,
        &[queued(
            &uuid(2),
            "df -h",
            "2026-12-05T10:00:45Z",
            Some("test-mac"),
        )],
    );
    let linked = db.commands_for_session(&session.id).unwrap();
    assert_eq!(linked.len(), 2);
    // A command captured after the close does not associate.
    let after_close = format!(
        "{}",
        chrono::DateTime::parse_from_rfc3339(closed.completed_at.as_ref().unwrap())
            .unwrap()
            .checked_add_signed(chrono::Duration::minutes(5))
            .unwrap()
            .format("%Y-%m-%dT%H:%M:%SZ")
    );
    ingest(
        &db,
        &qdir,
        &[queued(&uuid(3), "uptime", &after_close, Some("test-mac"))],
    );
    let linked = db.commands_for_session(&session.id).unwrap();
    assert_eq!(linked.len(), 2);
    // The blurb persists on the stored session.
    let detail = db
        .get_experiment_session_detail(&session.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        detail.session.outcome.as_deref(),
        Some("NAS rebuilt; two drives replaced.")
    );
    assert!(detail.groups.is_empty());
}

#[test]
fn commands_captured_in_the_closed_gap_do_not_associate_after_reopen() {
    let (_dir, db) = open_test_db();
    let device = db
        .create_device(&device_with_identifier("test-mac"))
        .unwrap();
    let session = db
        .create_experiment_session(&session_on_device(
            "Flaky drain",
            Some(device.id.clone()),
            "2026-12-05T10:00:00Z",
        ))
        .unwrap();
    let qdir = tempfile::tempdir().unwrap();
    let closed = close_with_outcome(&db, &session.id, "First attempt stalled.");
    let closed_at =
        chrono::DateTime::parse_from_rfc3339(closed.completed_at.as_ref().unwrap()).unwrap();
    // The close and the reopen are both stamped with second
    // precision from the wall clock, so a gap command needs a real
    // gap between them: sleep two seconds, so a command stamped
    // one second after the close is strictly between close and
    // reopen, not inside the new period.
    std::thread::sleep(std::time::Duration::from_secs(2));
    // Reopen: the retrospective is preserved (migration 0011 — it
    // is content, not a verdict tied to the ended status).
    let reopened = db
        .update_experiment_session(
            &session.id,
            &UpdateExperimentSession {
                status: Some("in_progress".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(reopened.status, "in_progress");
    assert_eq!(reopened.outcome.as_deref(), Some("First attempt stalled."));
    // A command captured while the session was closed (between
    // close and reopen), drained after the reopen, does NOT
    // associate — its occurred_at falls in no open period.
    let gap_at = closed_at
        .checked_add_signed(chrono::Duration::seconds(1))
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    ingest(
        &db,
        &qdir,
        &[queued(&uuid(1), "ls", &gap_at, Some("test-mac"))],
    );
    assert_eq!(db.commands_for_session(&session.id).unwrap().len(), 0);
    // A command captured after the reopen does associate.
    let after_reopen = closed_at
        .checked_add_signed(chrono::Duration::minutes(10))
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    ingest(
        &db,
        &qdir,
        &[queued(&uuid(2), "df -h", &after_reopen, Some("test-mac"))],
    );
    let linked = db.commands_for_session(&session.id).unwrap();
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].command.command_text, "df -h");
}

#[test]
fn retrospective_blurb_survives_reopen_and_reclose() {
    let (_dir, db) = open_test_db();
    let session = db
        .create_experiment_session(&session_on_device("Blurb", None, "2026-12-05T10:00:00Z"))
        .unwrap();
    let closed = close_with_outcome(&db, &session.id, "First try worked.");
    assert_eq!(closed.outcome.as_deref(), Some("First try worked."));
    // Reopen without a revised outcome keeps the retrospective
    // (migration 0011 — reopening never discards content).
    let reopened = db
        .update_experiment_session(
            &session.id,
            &UpdateExperimentSession {
                status: Some("in_progress".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(reopened.outcome.as_deref(), Some("First try worked."));
    // Close again with a new blurb: it replaces the old one.
    let closed2 = close_with_outcome(&db, &session.id, "Second try, properly this time.");
    assert_eq!(
        closed2.outcome.as_deref(),
        Some("Second try, properly this time.")
    );
    let detail = db
        .get_experiment_session_detail(&session.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        detail.session.outcome.as_deref(),
        Some("Second try, properly this time.")
    );
}

// -------------------------------------------- one active session per device
#[test]
fn only_one_active_session_per_device() {
    let (_dir, db) = open_test_db();
    let mac = db
        .create_device(&device_with_identifier("test-mac"))
        .unwrap();
    let win = db
        .create_device(&device_with_identifier("test-win"))
        .unwrap();
    let a = db
        .create_experiment_session(&session_on_device(
            "A",
            Some(mac.id.clone()),
            "2026-12-05T10:00:00Z",
        ))
        .unwrap();
    // A second active session on the same device is rejected, and
    // names the session in the way.
    let err = db
        .create_experiment_session(&session_on_device(
            "B",
            Some(mac.id.clone()),
            "2026-12-05T11:00:00Z",
        ))
        .unwrap_err();
    assert!(
        matches!(err, DbError::InvalidInput(_)),
        "expected InvalidInput, got {err:?}"
    );
    assert!(
        err.to_string().contains('A'),
        "error names the conflict: {err}"
    );
    // A different device is fine, and so is a session with no device.
    let _b = db
        .create_experiment_session(&session_on_device(
            "B",
            Some(win.id.clone()),
            "2026-12-05T11:00:00Z",
        ))
        .unwrap();
    let _c = db
        .create_experiment_session(&session_on_device("C", None, "2026-12-05T11:00:00Z"))
        .unwrap();
    // A session created already closed is fine on the same device.
    let _d = db
        .create_experiment_session(&NewExperimentSession {
            device_id: Some(mac.id.clone()),
            title: "D".to_string(),
            objective: None,
            description: None,
            status: Some("ended".to_string()),
            started_at: Some("2026-12-05T09:00:00Z".to_string()),
            completed_at: Some("2026-12-05T09:30:00Z".to_string()),
            outcome: Some("Done.".to_string()),
        })
        .unwrap();
    // After closing A, a new active session on the Mac is allowed.
    close_with_outcome(&db, &a.id, "A done.");
    let _e = db
        .create_experiment_session(&session_on_device(
            "E",
            Some(mac.id.clone()),
            "2026-12-05T12:00:00Z",
        ))
        .unwrap();
    // Reopening A while E is active is rejected too.
    let err = db
        .update_experiment_session(
            &a.id,
            &UpdateExperimentSession {
                status: Some("in_progress".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, DbError::InvalidInput(_)), "got {err:?}");
}

// --------------------------------------------------------- command groups
fn session_with_commands(db: &Db, qdir: &tempfile::TempDir) -> (String, Vec<String>) {
    let session = db
        .create_experiment_session(&session_on_device(
            "Grouped work",
            None,
            "2026-12-05T10:00:00Z",
        ))
        .unwrap();
    let qdir2 = qdir;
    let ids: Vec<String> = (1u8..=4).map(uuid).collect();
    ingest(
        db,
        qdir2,
        &[
            queued(&ids[0], "brew install foo", "2026-12-05T10:01:00Z", None),
            queued(&ids[1], "foo --init", "2026-12-05T10:02:00Z", None),
            queued(&ids[2], "foo --bad-flag", "2026-12-05T10:03:00Z", None),
            queued(&ids[3], "foo --good-flag", "2026-12-05T10:04:00Z", None),
        ],
    );
    db.link_commands_to_session(&session.id, &ids).unwrap();
    (session.id, ids)
}

#[test]
fn groups_create_assign_move_remove_and_delete_without_deleting_commands() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let (session_id, ids) = session_with_commands(&db, &qdir);

    let install = db
        .create_command_group(
            &session_id,
            "Initial installation",
            Some("Getting foo set up"),
        )
        .unwrap();
    assert_eq!(install.title, "Initial installation");
    assert_eq!(install.description.as_deref(), Some("Getting foo set up"));
    let failed = db
        .create_command_group(&session_id, "Failed experiments", None)
        .unwrap();

    // Assign two commands to Installation.
    let placed = db
        .assign_commands_to_group(&install.id, &[ids[0].clone(), ids[1].clone()])
        .unwrap();
    assert_eq!(placed, 2);
    // Assigning again is a no-op (already in this group).
    assert_eq!(
        db.assign_commands_to_group(&install.id, &[ids[0].clone()])
            .unwrap(),
        0
    );
    // Move one command to Failed experiments: single-group
    // semantics — it leaves Installation.
    assert_eq!(
        db.assign_commands_to_group(&failed.id, &[ids[1].clone()])
            .unwrap(),
        1
    );
    let detail = db
        .get_experiment_session_detail(&session_id)
        .unwrap()
        .unwrap();
    let by_id: std::collections::HashMap<&str, &tech_journal::models::SessionCommand> = detail
        .commands
        .iter()
        .map(|sc| (sc.command.id.as_str(), sc))
        .collect();
    assert_eq!(
        by_id[ids[0].as_str()].group_id.as_deref(),
        Some(install.id.as_str())
    );
    assert_eq!(
        by_id[ids[1].as_str()].group_id.as_deref(),
        Some(failed.id.as_str())
    );
    assert_eq!(by_id[ids[2].as_str()].group_id, None);
    assert_eq!(by_id[ids[3].as_str()].group_id, None);
    assert_eq!(detail.groups.len(), 2);
    assert_eq!(detail.groups[0].title, "Initial installation");
    assert_eq!(detail.groups[1].title, "Failed experiments");

    // Rename + re-describe the group.
    let renamed = db
        .update_command_group(&install.id, "Setup", Some("First steps"))
        .unwrap();
    assert_eq!(renamed.title, "Setup");
    assert_eq!(renamed.description.as_deref(), Some("First steps"));

    // Remove a command from its group: it stays in the session,
    // ungrouped.
    assert_eq!(
        db.remove_commands_from_group(&install.id, &[ids[0].clone()])
            .unwrap(),
        1
    );
    let detail = db
        .get_experiment_session_detail(&session_id)
        .unwrap()
        .unwrap();
    let by_id: std::collections::HashMap<&str, &tech_journal::models::SessionCommand> = detail
        .commands
        .iter()
        .map(|sc| (sc.command.id.as_str(), sc))
        .collect();
    assert_eq!(by_id[ids[0].as_str()].group_id, None);
    assert_eq!(
        detail.commands.len(),
        4,
        "removing from a group never drops the command"
    );

    // Delete a group: its memberships go, the commands stay.
    assert!(db.delete_command_group(&failed.id).unwrap());
    let detail = db
        .get_experiment_session_detail(&session_id)
        .unwrap()
        .unwrap();
    assert_eq!(detail.groups.len(), 1);
    assert_eq!(detail.commands.len(), 4);
    let by_id: std::collections::HashMap<&str, &tech_journal::models::SessionCommand> = detail
        .commands
        .iter()
        .map(|sc| (sc.command.id.as_str(), sc))
        .collect();
    assert_eq!(by_id[ids[1].as_str()].group_id, None);
    // The commands themselves still exist in Activity.
    assert_eq!(
        db.get_command_activity(&ids[1])
            .unwrap()
            .unwrap()
            .command_text,
        "foo --init"
    );
}

#[test]
fn group_assignment_requires_session_membership_and_valid_inputs() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let (session_id, ids) = session_with_commands(&db, &qdir);
    let group = db.create_command_group(&session_id, "Setup", None).unwrap();

    // A command that exists but is not in this session is rejected,
    // and nothing is written.
    let outsider = uuid(9);
    ingest(
        &db,
        &qdir,
        &[queued(&outsider, "unrelated", "2026-12-05T10:05:00Z", None)],
    );
    let err = db
        .assign_commands_to_group(&group.id, std::slice::from_ref(&outsider))
        .unwrap_err();
    assert!(matches!(err, DbError::InvalidInput(_)), "got {err:?}");
    let detail = db
        .get_experiment_session_detail(&session_id)
        .unwrap()
        .unwrap();
    assert!(detail.commands.iter().all(|sc| sc.group_id.is_none()));

    // An unknown command id is rejected too.
    let err = db
        .assign_commands_to_group(
            &group.id,
            &["00000000-0000-4000-8000-0000000000ff".to_string()],
        )
        .unwrap_err();
    assert!(matches!(err, DbError::InvalidInput(_)), "got {err:?}");

    // A command linked through an entry in the session CAN be
    // grouped (inherited association counts).
    let entry = db
        .create_journal_entry(&NewJournalEntry {
            device_id: None,
            title: "Via entry".to_string(),
            entry_type: "troubleshooting".to_string(),
            description: None,
            reason: None,
            procedure: None,
            outcome: None,
            recovery_instructions: None,
            commands: None,
            file_paths: None,
            session_id: Some(session_id.clone()),
            source: None,
            status: Some("published".to_string()),
            occurred_at: None,
        })
        .unwrap();
    db.link_commands_to_entry(&entry.id, std::slice::from_ref(&outsider))
        .unwrap();
    assert_eq!(
        db.assign_commands_to_group(&group.id, std::slice::from_ref(&outsider))
            .unwrap(),
        1
    );

    // Empty title, unknown session, unknown group.
    assert!(matches!(
        db.create_command_group(&session_id, "   ", None),
        Err(DbError::InvalidInput(_))
    ));
    assert!(matches!(
        db.create_command_group("00000000-0000-4000-8000-0000000000ff", "X", None),
        Err(DbError::NotFound(_))
    ));
    assert!(matches!(
        db.assign_commands_to_group("00000000-0000-4000-8000-0000000000ff", &[ids[0].clone()]),
        Err(DbError::NotFound(_))
    ));
    assert!(matches!(
        db.remove_commands_from_group("00000000-0000-4000-8000-0000000000ff", &[ids[0].clone()]),
        Err(DbError::NotFound(_))
    ));
    assert!(matches!(
        db.update_command_group(&group.id, "", None),
        Err(DbError::InvalidInput(_))
    ));
    assert!(!db
        .delete_command_group("00000000-0000-4000-8000-0000000000ff")
        .unwrap());
}
