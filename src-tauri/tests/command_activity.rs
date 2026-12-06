//! Terminal command capture: migration 0005, queue drain/ingest,
//! validation, settings, filters, and foreign-key behaviour. All
//! against real SQLite files and real queue files — no mocks.

mod common;

use common::open_test_db;
use std::io::Write;
use tech_journal::db::{
    command_matches_important, validate_queued_command, Db, DbError, CURRENT_SCHEMA_VERSION,
};
use tech_journal::models::{CommandFilters, NewDevice, NewJournalEntry, QueuedCommand};

const MIGRATION_0001: &str = include_str!("../migrations/0001_initial.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_journal_editor_fields.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_recovery_instructions.sql");
const MIGRATION_0004: &str = include_str!("../migrations/0004_session_outcome.sql");
const MIGRATION_0005: &str = include_str!("../migrations/0005_command_activity.sql");

fn queued(id: &str, command_text: &str) -> QueuedCommand {
    QueuedCommand {
        id: id.to_string(),
        device_identifier: Some("test-mac".to_string()),
        command_text: command_text.to_string(),
        occurred_at: "2026-12-05T10:00:00Z".to_string(),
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

fn write_queue(dir: &tempfile::TempDir, lines: &[String]) -> std::path::PathBuf {
    let path = dir.path().join("commands.jsonl");
    let mut f = std::fs::File::create(&path).unwrap();
    for line in lines {
        writeln!(f, "{line}").unwrap();
    }
    path
}

fn queue_line(q: &QueuedCommand) -> String {
    serde_json::to_string(q).unwrap()
}

fn device_with_identifier(identifier: &str) -> NewDevice {
    NewDevice {
        nickname: "Test Mac".to_string(),
        platform: "macos".to_string(),
        os_version: None,
        hardware_info: None,
        device_identifier: Some(identifier.to_string()),
        first_observed_at: None,
        last_observed_at: None,
        status: None,
    }
}

// -------------------------------------------------------------- migration
#[test]
fn migration_0005_applies_to_a_0004_database_and_keeps_old_data() {
    use rusqlite::Connection;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        // Build a 0004-only database by hand, with one device and one
        // session (both predate command capture).
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(MIGRATION_0004).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (3, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (4, '2026-12-05T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO devices (id, nickname, platform, status, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000001', 'Mac', 'macos', 'active', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
            [],
        )
        .unwrap();
    }
    // Opening through Db must migrate 4 -> 5, idempotently, and the
    // new tables must exist and be empty.
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 6);
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        0
    );
    let settings = db.get_collection_settings().unwrap();
    assert!(!settings.enabled);
    assert!(!settings.paused);
    // The old device survived the upgrade.
    assert!(db
        .get_device("00000000-0000-0000-0000-000000000001")
        .unwrap()
        .is_some());
    drop(db);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 6);
}

// ------------------------------------------------------- migration 0006
#[test]
fn migration_0006_applies_to_a_0005_database_and_old_rows_are_unstarred() {
    use rusqlite::Connection;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        // Build a 0005-only database by hand, with one captured
        // command (written against the 0005 column list, which has no
        // `important` column).
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(MIGRATION_0004).unwrap();
        conn.execute_batch(MIGRATION_0005).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (3, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (4, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (5, '2026-12-05T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO command_activity
                (id, device_id, device_identifier, command_text, occurred_at, duration_ms,
                 working_directory, shell, shell_version, exit_code, status,
                 terminal_session_id, source, created_at, updated_at)
             VALUES ('00000000-0000-4000-8000-000000000001', NULL, 'test-mac', 'ls',
                     '2026-12-05T10:00:00Z', 120, '/Users/chashu/projects', 'zsh', '5.9',
                     0, 'success', 'session-1', 'zsh-hook/1',
                     '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z')",
            [],
        )
        .unwrap();
    }
    // Opening through Db must migrate 5 -> 6, and the pre-existing
    // row must read back unstarred (DEFAULT 0).
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 6);
    let rows = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].important);
    let settings = db.get_collection_settings().unwrap();
    assert!(settings.important_commands.is_empty());
    assert!(settings.important_directories.is_empty());
    drop(db);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 6);
}

// ------------------------------------------------------------------ ingest
#[test]
fn drain_ingests_valid_lines_and_resolves_the_device() {
    let (_dir, db) = open_test_db();
    let device = db
        .create_device(&device_with_identifier("test-mac"))
        .unwrap();

    let qdir = tempfile::tempdir().unwrap();
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), "ls -la"))]);
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 1);
    assert_eq!(report.duplicates, 0);
    assert_eq!(report.invalid, 0);
    assert_eq!(report.remaining, 0);

    let rows = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].command_text, "ls -la");
    assert_eq!(rows[0].device_id.as_deref(), Some(device.id.as_str()));
    assert_eq!(rows[0].device_identifier.as_deref(), Some("test-mac"));
    assert_eq!(rows[0].shell, "zsh");
    assert_eq!(rows[0].exit_code, Some(0));
    assert_eq!(rows[0].status, "success");
    assert_eq!(rows[0].duration_ms, Some(120));
    // The queue file is drained, not just read.
    assert_eq!(std::fs::read_to_string(&queue).unwrap(), "");
}

#[test]
fn drain_keeps_unknown_device_identifier_and_null_device_id() {
    let (_dir, db) = open_test_db();
    // No device registered under "test-mac": the command is still
    // stored, with its raw identifier kept for later debugging.
    let qdir = tempfile::tempdir().unwrap();
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), "pwd"))]);
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 1);
    let rows = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(rows[0].device_id, None);
    assert_eq!(rows[0].device_identifier.as_deref(), Some("test-mac"));
}

#[test]
fn drain_counts_duplicates_and_invalid_lines_without_stopping() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let mut bad_shell = queued(&uuid(2), "echo hi");
    bad_shell.shell = "fish".to_string();
    let mut bad_status = queued(&uuid(3), "false");
    bad_status.status = "failed".to_string();
    bad_status.exit_code = Some(0); // failed + exit 0 contradicts itself
    let mut bad_time = queued(&uuid(4), "date");
    bad_time.occurred_at = "yesterday".to_string();
    let mut bad_id = queued("not-a-uuid", "whoami");
    bad_id.id = "not-a-uuid".to_string();
    let queue = write_queue(
        &qdir,
        &[
            queue_line(&queued(&uuid(1), "ls")),
            queue_line(&queued(&uuid(1), "ls")), // duplicate id
            "{not json".to_string(),
            queue_line(&bad_shell),
            queue_line(&bad_status),
            queue_line(&bad_time),
            queue_line(&bad_id),
            queue_line(&queued(&uuid(5), "echo done")),
        ],
    );
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 2);
    assert_eq!(report.duplicates, 1);
    assert_eq!(report.invalid, 5);
    // Invalid lines are consumed, not left to poison the queue.
    assert_eq!(report.remaining, 0);
    assert_eq!(std::fs::read_to_string(&queue).unwrap(), "");
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn drain_on_a_missing_queue_file_is_an_empty_report_not_an_error() {
    let (_dir, db) = open_test_db();
    let missing = std::path::Path::new("/tmp/definitely-not-here-commands.jsonl");
    let report = db.drain_command_queue(missing).unwrap();
    assert_eq!(report.ingested, 0);
    assert_eq!(report.remaining, 0);
}

#[test]
fn drain_leaves_a_partial_final_line_for_the_next_drain() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let path = qdir.path().join("commands.jsonl");
    // One complete line, then a torn line with no trailing newline
    // (a hook mid-append when the drain read the file).
    let mut f = std::fs::File::create(&path).unwrap();
    writeln!(f, "{}", queue_line(&queued(&uuid(1), "ls"))).unwrap();
    write!(f, "{{\"id\":\"{}\"", uuid(2)).unwrap();
    drop(f);
    let report = db.drain_command_queue(&path).unwrap();
    assert_eq!(report.ingested, 1);
    assert_eq!(report.remaining, 1);
    // The torn line is still there, untouched.
    assert!(std::fs::read_to_string(&path).unwrap().contains(&uuid(2)));
    // Completing the line lets the next drain ingest it.
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    let rest = queued(&uuid(2), "pwd");
    let mut line = queue_line(&rest);
    line.drain(..format!("{{\"id\":\"{}\"", uuid(2)).len());
    writeln!(f, "{line}").unwrap();
    drop(f);
    let report = db.drain_command_queue(&path).unwrap();
    assert_eq!(report.ingested, 1);
    assert_eq!(report.remaining, 0);
}

#[test]
fn drain_drops_oldest_lines_past_the_cap_and_reports_it() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let mut lines = Vec::new();
    for i in 0..5002u32 {
        // Valid UUIDs: 00000000-0000-4000-8000-<12 hex of i>.
        let id = format!("00000000-0000-4000-8000-{i:012x}");
        let mut q = queued(&id, &format!("echo {i}"));
        q.occurred_at = "2026-12-05T10:00:00Z".to_string();
        lines.push(queue_line(&q));
    }
    let queue = write_queue(&qdir, &lines);
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.dropped_overflow, 2);
    assert_eq!(report.ingested, 5000);
    assert_eq!(
        db.list_command_activity(&CommandFilters {
            limit: Some(1),
            ..Default::default()
        })
        .unwrap()
        .len(),
        1
    );
}

#[test]
fn draining_twice_is_idempotent() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), "ls"))]);
    assert_eq!(db.drain_command_queue(&queue).unwrap().ingested, 1);
    // Re-appending the same line (e.g. after a crash between insert
    // and truncation) must not create a second row.
    std::fs::write(&queue, format!("{}\n", queue_line(&queued(&uuid(1), "ls")))).unwrap();
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 0);
    assert_eq!(report.duplicates, 1);
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        1
    );
}

// --------------------------------------------------------------- validation
#[test]
fn validation_rejects_bad_records_with_readable_errors() {
    let mut q = queued(&uuid(1), "ls");
    q.command_text = "   ".to_string();
    assert!(matches!(
        validate_queued_command(&q),
        Err(DbError::InvalidInput(_))
    ));
    let mut q = queued(&uuid(1), "ls");
    q.command_text = "x".repeat(8001);
    assert!(matches!(
        validate_queued_command(&q),
        Err(DbError::InvalidInput(_))
    ));
    let mut q = queued(&uuid(1), "ls");
    q.duration_ms = Some(-5);
    assert!(matches!(
        validate_queued_command(&q),
        Err(DbError::InvalidInput(_))
    ));
    let mut q = queued(&uuid(1), "ls");
    q.source = "".to_string();
    assert!(matches!(
        validate_queued_command(&q),
        Err(DbError::InvalidInput(_))
    ));
    // An unknown status with an exit code is fine — the hook reports
    // what the shell gave it.
    let mut q = queued(&uuid(1), "Get-Date");
    q.shell = "powershell".to_string();
    q.status = "unknown".to_string();
    q.exit_code = None;
    assert!(validate_queued_command(&q).is_ok());
}

// ----------------------------------------------------------------- settings
#[test]
fn collection_settings_default_to_disabled_and_round_trip() {
    let (_dir, db) = open_test_db();
    let settings = db.get_collection_settings().unwrap();
    assert!(!settings.enabled);
    assert!(!settings.paused);
    assert!(settings.exclude_commands.is_empty());
    assert!(settings.exclude_directories.is_empty());

    let enabled = db.set_collection_enabled(true).unwrap();
    assert!(enabled.enabled);
    let paused = db.set_collection_paused(true).unwrap();
    assert!(paused.paused);
    assert!(paused.enabled);
    let excl = db
        .set_collection_exclusions(&["SECRET".to_string()], &["/private".to_string()])
        .unwrap();
    assert_eq!(excl.exclude_commands, vec!["SECRET".to_string()]);
    assert_eq!(excl.exclude_directories, vec!["/private".to_string()]);
    // Disabling keeps the exclusions (they are configuration, not state).
    let off = db.set_collection_enabled(false).unwrap();
    assert!(!off.enabled);
    assert_eq!(off.exclude_commands, vec!["SECRET".to_string()]);
}

#[test]
fn collection_settings_survive_close_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        let db = Db::open(&path).unwrap();
        db.set_collection_enabled(true).unwrap();
        db.set_collection_exclusions(&["token".to_string()], &[])
            .unwrap();
    }
    let db2 = Db::open(&path).unwrap();
    let settings = db2.get_collection_settings().unwrap();
    assert!(settings.enabled);
    assert_eq!(settings.exclude_commands, vec!["token".to_string()]);
}

#[test]
fn exclusion_validation_rejects_empty_and_excessive_patterns() {
    let (_dir, db) = open_test_db();
    assert!(matches!(
        db.set_collection_exclusions(&["".to_string()], &[]),
        Err(DbError::InvalidInput(_))
    ));
    assert!(matches!(
        db.set_collection_exclusions(&["x".repeat(501)], &[]),
        Err(DbError::InvalidInput(_))
    ));
    let many: Vec<String> = (0..101).map(|i| format!("p{i}")).collect();
    assert!(matches!(
        db.set_collection_exclusions(&many, &[]),
        Err(DbError::InvalidInput(_))
    ));
    // And a failed update leaves the stored settings untouched.
    let settings = db.get_collection_settings().unwrap();
    assert!(settings.exclude_commands.is_empty());
}

// ------------------------------------------------------------------ listing
fn seed_commands(db: &Db) {
    let qdir = tempfile::tempdir().unwrap();
    let mut a = queued(&uuid(1), "git status");
    a.occurred_at = "2026-12-05T09:00:00Z".to_string();
    a.working_directory = Some("/Users/chashu/repo".to_string());
    let mut b = queued(&uuid(2), "cargo test");
    b.occurred_at = "2026-12-05T10:00:00Z".to_string();
    b.shell = "bash".to_string();
    b.status = "failed".to_string();
    b.exit_code = Some(1);
    let mut c = queued(&uuid(3), "echo 100%_done");
    c.occurred_at = "2026-12-05T11:00:00Z".to_string();
    let queue = write_queue(&qdir, &[queue_line(&a), queue_line(&b), queue_line(&c)]);
    db.drain_command_queue(&queue).unwrap();
}

#[test]
fn list_filters_and_orders_newest_first() {
    let (_dir, db) = open_test_db();
    seed_commands(&db);
    let all = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(all.len(), 3);
    // Newest first.
    assert_eq!(all[0].command_text, "echo 100%_done");
    assert_eq!(all[2].command_text, "git status");

    let bash = db
        .list_command_activity(&CommandFilters {
            shell: Some("bash".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(bash.len(), 1);
    assert_eq!(bash[0].command_text, "cargo test");

    let failed = db
        .list_command_activity(&CommandFilters {
            status: Some("failed".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(failed.len(), 1);

    // Query is a substring match; % and _ in the query are literal,
    // not wildcards — "100%_done" must match, "100Xdone" must not.
    let hit = db
        .list_command_activity(&CommandFilters {
            query: Some("100%_done".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(hit.len(), 1);
    let miss = db
        .list_command_activity(&CommandFilters {
            query: Some("100Xdone".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(miss.len(), 0);

    // Date range on occurred_at.
    let ranged = db
        .list_command_activity(&CommandFilters {
            date_from: Some("2026-12-05T09:30:00Z".to_string()),
            date_to: Some("2026-12-05T10:30:00Z".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(ranged.len(), 1);
    assert_eq!(ranged[0].command_text, "cargo test");

    // Limit + offset page through the list.
    let page1 = db
        .list_command_activity(&CommandFilters {
            limit: Some(2),
            offset: Some(0),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page1.len(), 2);
    let page2 = db
        .list_command_activity(&CommandFilters {
            limit: Some(2),
            offset: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page2.len(), 1);
    assert_eq!(page2[0].command_text, "git status");
}

#[test]
fn get_delete_and_clear_commands() {
    let (_dir, db) = open_test_db();
    seed_commands(&db);
    let one = db.get_command_activity(&uuid(2)).unwrap().unwrap();
    assert_eq!(one.command_text, "cargo test");
    assert!(db.get_command_activity(&uuid(9)).unwrap().is_none());
    assert!(db.delete_command_activity(&uuid(2)).unwrap());
    assert!(!db.delete_command_activity(&uuid(2)).unwrap());
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        2
    );
    assert_eq!(db.clear_command_activity().unwrap(), 2);
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        0
    );
    assert_eq!(db.clear_command_activity().unwrap(), 0);
}

#[test]
fn bulk_delete_removes_only_the_given_commands() {
    let (_dir, db) = open_test_db();
    seed_commands(&db);
    // A journal entry that must survive the bulk delete untouched.
    let kept = db
        .create_journal_entry(&NewJournalEntry {
            device_id: None,
            title: "Keep me".to_string(),
            entry_type: "general_note".to_string(),
            description: None,
            reason: None,
            procedure: None,
            outcome: None,
            recovery_instructions: None,
            commands: None,
            file_paths: None,
            session_id: None,
            source: None,
            status: None,
            occurred_at: None,
        })
        .unwrap();
    // seed_commands inserts uuid(1), uuid(2), uuid(3).
    assert_eq!(
        db.delete_command_activity_bulk(&[uuid(1), uuid(3), uuid(9)])
            .unwrap(),
        2,
        "unknown ids are ignored, not errors"
    );
    let remaining = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, uuid(2));
    assert!(
        db.get_journal_entry(&kept.id).unwrap().is_some(),
        "bulk delete must not touch journal entries"
    );
    // Empty list is a no-op.
    assert_eq!(db.delete_command_activity_bulk(&[]).unwrap(), 0);
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn deleting_a_device_nulls_its_commands_device_id() {
    let (_dir, db) = open_test_db();
    let device = db
        .create_device(&device_with_identifier("test-mac"))
        .unwrap();
    let qdir = tempfile::tempdir().unwrap();
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), "ls"))]);
    db.drain_command_queue(&queue).unwrap();
    assert!(db.delete_device(&device.id).unwrap());
    let rows = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].device_id, None);
    // The command itself survives the device deletion.
    assert_eq!(rows[0].command_text, "ls");
    assert_eq!(rows[0].device_identifier.as_deref(), Some("test-mac"));
}

#[test]
fn commands_persist_after_close_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        let db = Db::open(&path).unwrap();
        let qdir = tempfile::tempdir().unwrap();
        let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), "ls"))]);
        db.drain_command_queue(&queue).unwrap();
    }
    let db2 = Db::open(&path).unwrap();
    let rows = db2
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].command_text, "ls");
}

// -------------------------------------------------------------- important
fn starred(db: &Db, id: &str) -> bool {
    db.get_command_activity(id)
        .unwrap()
        .expect("command should exist")
        .important
}

#[test]
fn important_matching_is_substring_on_text_and_prefix_on_directory() {
    let mut q = queued(&uuid(1), "terraform apply -auto-approve");
    assert!(command_matches_important(
        &q,
        &["terraform apply".to_string()],
        &[]
    ));
    assert!(!command_matches_important(
        &q,
        &["terraform plan".to_string()],
        &[]
    ));
    // Directory prefix: the command itself matches nothing, but its
    // working directory is under the important directory.
    q.command_text = "ls".to_string();
    q.working_directory = Some("/Users/chashu/infra/modules".to_string());
    assert!(command_matches_important(
        &q,
        &[],
        &["/Users/chashu/infra".to_string()]
    ));
    assert!(!command_matches_important(
        &q,
        &[],
        &["/Users/chashu/other".to_string()]
    ));
    // No working directory: directory patterns cannot match.
    q.working_directory = None;
    assert!(!command_matches_important(
        &q,
        &[],
        &["/Users/chashu".to_string()]
    ));
}

#[test]
fn drain_stars_commands_matching_the_important_list_at_ingestion() {
    let (_dir, db) = open_test_db();
    db.set_important_patterns(
        &["terraform apply".to_string()],
        &["/Users/chashu/infra".to_string()],
    )
    .unwrap();

    let qdir = tempfile::tempdir().unwrap();
    let matching_text = queued(&uuid(1), "terraform apply -auto-approve");
    let mut matching_dir = queued(&uuid(2), "ls");
    matching_dir.working_directory = Some("/Users/chashu/infra".to_string());
    let plain = queued(&uuid(3), "git status");
    let queue = write_queue(
        &qdir,
        &[
            queue_line(&matching_text),
            queue_line(&matching_dir),
            queue_line(&plain),
        ],
    );
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 3);
    assert!(starred(&db, &uuid(1)));
    assert!(starred(&db, &uuid(2)));
    assert!(!starred(&db, &uuid(3)));
}

#[test]
fn changing_the_important_list_never_changes_old_stars() {
    let (_dir, db) = open_test_db();
    db.set_important_patterns(&["terraform apply".to_string()], &[])
        .unwrap();

    let qdir = tempfile::tempdir().unwrap();
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), "terraform apply"))]);
    db.drain_command_queue(&queue).unwrap();
    assert!(starred(&db, &uuid(1)));

    // Swap the list: "terraform apply" is no longer important, and a
    // new pattern appears.
    db.set_important_patterns(&["kubectl delete".to_string()], &[])
        .unwrap();
    let queue = write_queue(
        &qdir,
        &[
            queue_line(&queued(&uuid(2), "kubectl delete pod/x")),
            queue_line(&queued(&uuid(3), "terraform apply")),
        ],
    );
    db.drain_command_queue(&queue).unwrap();
    // The old star survives the list change; the new command matching
    // the new list is starred; the new command matching only the old
    // list is not.
    assert!(starred(&db, &uuid(1)));
    assert!(starred(&db, &uuid(2)));
    assert!(!starred(&db, &uuid(3)));
}

#[test]
fn set_command_activity_important_toggles_and_returns_false_for_unknown() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), "ls"))]);
    db.drain_command_queue(&queue).unwrap();
    assert!(!starred(&db, &uuid(1)));

    assert!(db.set_command_activity_important(&uuid(1), true).unwrap());
    assert!(starred(&db, &uuid(1)));
    assert!(db.set_command_activity_important(&uuid(1), false).unwrap());
    assert!(!starred(&db, &uuid(1)));
    assert!(!db.set_command_activity_important(&uuid(9), true).unwrap());
}

#[test]
fn list_important_only_returns_only_starred_commands() {
    let (_dir, db) = open_test_db();
    db.set_important_patterns(&["terraform apply".to_string()], &[])
        .unwrap();
    let qdir = tempfile::tempdir().unwrap();
    let queue = write_queue(
        &qdir,
        &[
            queue_line(&queued(&uuid(1), "terraform apply")),
            queue_line(&queued(&uuid(2), "ls")),
        ],
    );
    db.drain_command_queue(&queue).unwrap();
    // One more star added by hand, after ingestion.
    db.set_command_activity_important(&uuid(2), true).unwrap();

    let starred_rows = db
        .list_command_activity(&CommandFilters {
            important_only: Some(true),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(starred_rows.len(), 2);
    let all = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(all.len(), 2);
    // important_only absent (None) does not filter either.
    let unfiltered = db
        .list_command_activity(&CommandFilters {
            important_only: None,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(unfiltered.len(), 2);
}

#[test]
fn important_patterns_round_trip_and_validate_like_exclusions() {
    let (_dir, db) = open_test_db();
    let settings = db.get_collection_settings().unwrap();
    assert!(settings.important_commands.is_empty());
    assert!(settings.important_directories.is_empty());

    let saved = db
        .set_important_patterns(&["rm -rf".to_string()], &["/srv".to_string()])
        .unwrap();
    assert_eq!(saved.important_commands, vec!["rm -rf".to_string()]);
    assert_eq!(saved.important_directories, vec!["/srv".to_string()]);
    // Other settings are untouched.
    assert!(!saved.enabled);
    assert!(saved.exclude_commands.is_empty());

    assert!(matches!(
        db.set_important_patterns(&["".to_string()], &[]),
        Err(DbError::InvalidInput(_))
    ));
    assert!(matches!(
        db.set_important_patterns(&["x".repeat(501)], &[]),
        Err(DbError::InvalidInput(_))
    ));
    let many: Vec<String> = (0..101).map(|i| format!("p{i}")).collect();
    assert!(matches!(
        db.set_important_patterns(&many, &[]),
        Err(DbError::InvalidInput(_))
    ));
    // A failed update leaves the stored lists untouched.
    let settings = db.get_collection_settings().unwrap();
    assert_eq!(settings.important_commands, vec!["rm -rf".to_string()]);
}
