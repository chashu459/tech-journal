//! Terminal command capture: migration 0005, queue drain/ingest,
//! validation, settings, filters, and foreign-key behaviour. All
//! against real SQLite files and real queue files — no mocks.

mod common;

use common::open_test_db;
use std::io::Write;
use tech_journal::db::{
    command_matches_important, matches_directory_pattern, validate_queued_command, Db, DbError,
    CURRENT_SCHEMA_VERSION,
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

/// Count every stored command, paging past the list's 1000-row
/// per-page clamp.
fn count_all_commands(db: &Db) -> usize {
    let mut total = 0;
    let mut offset = 0;
    loop {
        let page = db
            .list_command_activity(&CommandFilters {
                limit: Some(1000),
                offset: Some(offset),
                ..Default::default()
            })
            .unwrap();
        let n = page.len();
        total += n;
        if n < 1000 {
            break;
        }
        offset += 1000;
    }
    total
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
    assert_eq!(CURRENT_SCHEMA_VERSION, 11);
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
    assert_eq!(db2.schema_version().unwrap(), 11);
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
    assert_eq!(CURRENT_SCHEMA_VERSION, 11);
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
    assert_eq!(db2.schema_version().unwrap(), 11);
}

// ------------------------------------------------------- migration 0007
const MIGRATION_0006: &str = include_str!("../migrations/0006_command_important.sql");
const MIGRATION_0007: &str = include_str!("../migrations/0007_device_raw_identifier.sql");

#[test]
fn migration_0007_backfills_raw_identifier_and_keeps_old_rows() {
    use rusqlite::Connection;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        // Build a 0006-only database by hand, with one device
        // registered pre-canonicalisation as `MacBook.local` (no
        // `raw_identifier` column yet).
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(MIGRATION_0004).unwrap();
        conn.execute_batch(MIGRATION_0005).unwrap();
        conn.execute_batch(MIGRATION_0006).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (3, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (4, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (5, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (6, '2026-12-05T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO devices (id, nickname, platform, device_identifier, status, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000001', 'Mac', 'macos', 'MacBook.local', 'active',
                     '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
            [],
        )
        .unwrap();
    }
    // Opening through Db must migrate 6 -> 7: the raw identifier is
    // backfilled from the stored identifier, and the stored
    // identifier itself is left alone (re-registration normalises
    // it, never the migration).
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 11);
    let device = db
        .get_device("00000000-0000-0000-0000-000000000001")
        .unwrap()
        .unwrap();
    assert_eq!(device.device_identifier.as_deref(), Some("MacBook.local"));
    assert_eq!(device.raw_identifier.as_deref(), Some("MacBook.local"));
    // And the pre-canonicalisation row is still findable by its
    // canonical form.
    let found = db.get_device_by_identifier("macbook").unwrap().unwrap();
    assert_eq!(found.id, device.id);
    drop(db);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 11);
}

// ------------------------------------------------------- migration 0008
#[test]
fn migration_0008_backfills_seq_from_rowid_and_keeps_old_rows() {
    use rusqlite::Connection;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        // Build a 0007-only database by hand, with two commands
        // captured at the same second (written against the 0007
        // column list, which has no `seq` column), inserted in order.
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(MIGRATION_0004).unwrap();
        conn.execute_batch(MIGRATION_0005).unwrap();
        conn.execute_batch(MIGRATION_0006).unwrap();
        conn.execute_batch(MIGRATION_0007).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (3, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (4, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (5, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (6, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (7, '2026-12-05T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO command_activity
                (id, device_id, device_identifier, command_text, occurred_at, duration_ms,
                 working_directory, shell, shell_version, exit_code, status,
                 terminal_session_id, source, important, created_at, updated_at)
             VALUES ('00000000-0000-4000-8000-000000000001', NULL, 'test-mac', 'first',
                     '2026-12-05T10:00:00Z', 120, '/Users/chashu/projects', 'zsh', '5.9',
                     0, 'success', 'session-1', 'zsh-hook/1', 0,
                     '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO command_activity
                (id, device_id, device_identifier, command_text, occurred_at, duration_ms,
                 working_directory, shell, shell_version, exit_code, status,
                 terminal_session_id, source, important, created_at, updated_at)
             VALUES ('00000000-0000-4000-8000-000000000002', NULL, 'test-mac', 'second',
                     '2026-12-05T10:00:00Z', 120, '/Users/chashu/projects', 'zsh', '5.9',
                     0, 'success', 'session-1', 'zsh-hook/1', 0,
                     '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z')",
            [],
        )
        .unwrap();
    }
    // Opening through Db must migrate 7 -> 8. Historical rows get
    // seq = rowid (insertion order), so the same-second pair now
    // lists in drain order — second-inserted first — instead of by
    // random UUID.
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 11);
    let rows = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].command_text, "second");
    assert_eq!(rows[0].seq, 2);
    assert_eq!(rows[1].command_text, "first");
    assert_eq!(rows[1].seq, 1);
    drop(db);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 11);
}

#[test]
fn same_second_commands_list_in_drain_order_and_paginate_stably() {
    let (_dir, db) = open_test_db();
    // Three commands in one batch, all with the same timestamp
    // (`queued()` defaults occurred_at to 10:00:00Z). An
    // earlier-timestamp command drained in the same batch must still
    // sort after all three (occurred_at dominates seq).
    let qdir = tempfile::tempdir().unwrap();
    let first = queued(&uuid(1), "first");
    let second = queued(&uuid(2), "second");
    let third = queued(&uuid(3), "third");
    let mut earlier = queued(&uuid(4), "earlier");
    earlier.occurred_at = "2026-12-05T09:00:00Z".to_string();
    let queue = write_queue(
        &qdir,
        &[
            queue_line(&first),
            queue_line(&second),
            queue_line(&third),
            queue_line(&earlier),
        ],
    );
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 4);
    let rows = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| r.command_text.as_str())
            .collect::<Vec<_>>(),
        ["third", "second", "first", "earlier"]
    );
    // Seq increases in drain order.
    assert!(rows[2].seq < rows[1].seq && rows[1].seq < rows[0].seq);
    // Pagination is stable across pages.
    let page1 = db
        .list_command_activity(&CommandFilters {
            limit: Some(2),
            offset: Some(0),
            ..Default::default()
        })
        .unwrap();
    let page2 = db
        .list_command_activity(&CommandFilters {
            limit: Some(2),
            offset: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page1[0].command_text, "third");
    assert_eq!(page1[1].command_text, "second");
    assert_eq!(page2[0].command_text, "first");
    assert_eq!(page2[1].command_text, "earlier");
    // A duplicate re-drain does not renumber anything.
    let qdir2 = tempfile::tempdir().unwrap();
    let queue2 = write_queue(&qdir2, &[queue_line(&first), queue_line(&second)]);
    let report2 = db.drain_command_queue(&queue2).unwrap();
    assert_eq!(report2.duplicates, 2);
    let rows2 = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(
        rows2.iter().map(|r| r.seq).collect::<Vec<_>>(),
        rows.iter().map(|r| r.seq).collect::<Vec<_>>()
    );
}

#[test]
fn concurrent_settings_updates_do_not_clobber_each_other() {
    use std::sync::{Arc, Barrier};

    let (_dir, db) = open_test_db();
    let db = Arc::new(db);
    let barrier = Arc::new(Barrier::new(4));
    let mut handles = Vec::new();
    // Four threads hammer four different settings at once. With the
    // old read-modify-write (separate lock acquisitions), one
    // thread's write could clobber another's; the atomic update
    // keeps every field.
    for i in 0..4 {
        let db = Arc::clone(&db);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            for _ in 0..50 {
                match i {
                    0 => {
                        db.set_collection_enabled(true).unwrap();
                    }
                    1 => {
                        db.set_collection_paused(true).unwrap();
                    }
                    2 => {
                        db.set_collection_exclusions(&["SECRET".to_string()], &[])
                            .unwrap();
                    }
                    _ => {
                        db.set_important_patterns(&["deploy".to_string()], &[])
                            .unwrap();
                    }
                }
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let settings = db.get_collection_settings().unwrap();
    assert!(settings.enabled);
    assert!(settings.paused);
    assert_eq!(settings.exclude_commands, vec!["SECRET".to_string()]);
    assert_eq!(settings.important_commands, vec!["deploy".to_string()]);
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
    // The queue file is drained, not just read: rotation moves it
    // aside and deletes it once ingested, so it no longer exists.
    assert!(!queue.exists());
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
fn drain_resolves_macbook_local_and_uppercase_to_canonical_device() {
    let (_dir, db) = open_test_db();
    // The device was registered under its canonical form.
    let device = db
        .create_device(&device_with_identifier("macbook"))
        .unwrap();

    // The hook reports the macOS `hostname` form and the bare
    // uppercase form: both must resolve to the same row.
    let qdir = tempfile::tempdir().unwrap();
    let mut local_form = queued(&uuid(1), "pwd");
    local_form.device_identifier = Some("MacBook.local".to_string());
    let mut upper_form = queued(&uuid(2), "ls");
    upper_form.device_identifier = Some("MACBOOK".to_string());
    let queue = write_queue(&qdir, &[queue_line(&local_form), queue_line(&upper_form)]);
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 2);
    let rows = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(row.device_id.as_deref(), Some(device.id.as_str()));
    }
    // The raw reported identifiers are still stored on the rows.
    assert!(rows
        .iter()
        .any(|r| r.device_identifier.as_deref() == Some("MacBook.local")));
    assert!(rows
        .iter()
        .any(|r| r.device_identifier.as_deref() == Some("MACBOOK")));
}

#[test]
fn drain_resolves_to_oldest_device_when_two_share_a_hostname() {
    let (_dir, db) = open_test_db();
    // Two physical machines sharing a hostname: the pre-canonical
    // row and the canonical row normalise to the same identifier.
    // The oldest registration wins (documented limitation — the
    // stable device UUID is the long-term fix).
    let older = db
        .create_device(&device_with_identifier("MacBook.local"))
        .unwrap();
    let _newer = db
        .create_device(&device_with_identifier("macbook"))
        .unwrap();

    let qdir = tempfile::tempdir().unwrap();
    let mut q = queued(&uuid(1), "pwd");
    q.device_identifier = Some("macbook".to_string());
    let queue = write_queue(&qdir, &[queue_line(&q)]);
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 1);
    let rows = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(rows[0].device_id.as_deref(), Some(older.id.as_str()));
}

#[test]
fn device_lookup_by_identifier_is_canonical() {
    let (_dir, db) = open_test_db();
    let device = db
        .create_device(&device_with_identifier("MacBook.local"))
        .unwrap();
    assert_eq!(
        db.get_device_by_identifier("macbook").unwrap().unwrap().id,
        device.id
    );
    assert_eq!(
        db.get_device_by_identifier("MACBOOK.local")
            .unwrap()
            .unwrap()
            .id,
        device.id
    );
    assert!(db.get_device_by_identifier("other-mac").unwrap().is_none());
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
    assert!(!queue.exists());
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
    // A queue path in a fresh tempdir (no leftover drain files in
    // its parent, which would count towards `remaining`).
    let qdir = tempfile::tempdir().unwrap();
    let missing = qdir.path().join("commands.jsonl");
    let report = db.drain_command_queue(&missing).unwrap();
    assert_eq!(report.ingested, 0);
    assert_eq!(report.remaining, 0);
}

#[test]
fn drain_leaves_a_partial_final_line_for_the_next_drain() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let path = qdir.path().join("commands.jsonl");
    // One complete line, then a torn line with no trailing newline
    // (a hook mid-append when the drain rotated the file).
    let mut f = std::fs::File::create(&path).unwrap();
    writeln!(f, "{}", queue_line(&queued(&uuid(1), "ls"))).unwrap();
    write!(f, "{{\"id\":\"{}\"", uuid(2)).unwrap();
    drop(f);
    let report = db.drain_command_queue(&path).unwrap();
    assert_eq!(report.ingested, 1);
    assert_eq!(report.remaining, 1);
    // The torn line is no longer in the live queue file: it was
    // rotated aside into a leftover drain file, kept on its own so
    // it can never corrupt the next line.
    assert!(!path.exists());
    let leftovers: Vec<_> = std::fs::read_dir(qdir.path())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("commands.drain-")
        })
        .collect();
    assert_eq!(leftovers.len(), 1);
    assert!(std::fs::read_to_string(&leftovers[0])
        .unwrap()
        .contains(&uuid(2)));
    // Completing the line (in the leftover file, where the hook's
    // writes would have landed) lets the next drain ingest it.
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&leftovers[0])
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
fn drain_appends_during_drain_are_not_lost() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    // A large queue, so the drain takes long enough for a hook to
    // append while it runs.
    let mut lines = Vec::new();
    for i in 0..2000u32 {
        let id = format!("00000000-0000-4000-8000-{i:012x}");
        lines.push(queue_line(&queued(&id, &format!("echo {i}"))));
    }
    let queue = write_queue(&qdir, &lines);
    // A hook appending while the drain runs: wait for the live file
    // to be rotated away, then append — exactly the window the old
    // truncating write lost.
    let queue_for_appender = queue.clone();
    let appender = std::thread::spawn(move || {
        for _ in 0..100 {
            if !queue_for_appender.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_micros(100));
        }
        let mut appended = Vec::new();
        for i in 2000..2100u32 {
            let id = format!("00000000-0000-4000-8000-{i:012x}");
            let line = queue_line(&queued(&id, &format!("echo {i}")));
            appended.push(line.clone());
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&queue_for_appender)
                .unwrap();
            writeln!(f, "{line}").unwrap();
        }
        appended.len()
    });
    let report = db.drain_command_queue(&queue).unwrap();
    let appended = appender.join().unwrap();
    assert_eq!(appended, 100);
    assert_eq!(report.ingested, 2000);
    // The appended lines were never ingested by this drain — they
    // are still queued, not lost.
    assert_eq!(report.remaining, 100);
    let report2 = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report2.ingested, 100);
    assert_eq!(count_all_commands(&db), 2100);
}

#[test]
fn concurrent_drains_do_not_lose_commands() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let mut lines = Vec::new();
    for i in 0..2000u32 {
        let id = format!("00000000-0000-4000-8000-{i:012x}");
        lines.push(queue_line(&queued(&id, &format!("echo {i}"))));
    }
    let queue = write_queue(&qdir, &lines);
    // Two drains and a hook appending, all at once: the old
    // truncating write could delete lines one drain had never
    // ingested. Every line must end up stored, or still queued.
    std::thread::scope(|s| {
        let q1 = queue.clone();
        let q2 = queue.clone();
        let q3 = queue.clone();
        let db = &db;
        s.spawn(move || db.drain_command_queue(&q1).unwrap());
        s.spawn(move || db.drain_command_queue(&q2).unwrap());
        s.spawn(move || {
            for i in 2000..2100u32 {
                let id = format!("00000000-0000-4000-8000-{i:012x}");
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&q3)
                    .unwrap();
                writeln!(f, "{}", queue_line(&queued(&id, &format!("echo {i}")))).unwrap();
            }
        });
    });
    // A final drain collects anything still queued.
    let report = db.drain_command_queue(&queue).unwrap();
    let _ = report;
    assert_eq!(count_all_commands(&db), 2100);
    assert_eq!(db.queued_command_count(&queue).unwrap(), 0);
}

#[test]
fn interrupted_drain_recovers_leftover_file() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let queue = qdir.path().join("commands.jsonl");
    // Simulate a crash between the rotation and the delete: a
    // leftover drain file with lines that were never ingested.
    let leftover = qdir.path().join("commands.drain-12345-67890.jsonl");
    let mut f = std::fs::File::create(&leftover).unwrap();
    for i in 1..=3u8 {
        writeln!(f, "{}", queue_line(&queued(&uuid(i), &format!("echo {i}")))).unwrap();
    }
    drop(f);
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 3);
    assert_eq!(report.remaining, 0);
    assert!(!leftover.exists());
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn leftover_file_with_already_ingested_lines_counts_duplicates() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let queue = qdir.path().join("commands.jsonl");
    // Simulate a crash after the commit but before the delete: the
    // leftover holds lines that are already stored.
    let leftover = qdir.path().join("commands.drain-12345-67890.jsonl");
    std::fs::write(
        &leftover,
        format!("{}\n", queue_line(&queued(&uuid(1), "ls"))),
    )
    .unwrap();
    let first = db.drain_command_queue(&queue).unwrap();
    assert_eq!(first.ingested, 1);
    // Put the same line back in a leftover file, as if the first
    // drain had crashed before deleting it.
    std::fs::write(
        &leftover,
        format!("{}\n", queue_line(&queued(&uuid(1), "ls"))),
    )
    .unwrap();
    let second = db.drain_command_queue(&queue).unwrap();
    assert_eq!(second.ingested, 0);
    assert_eq!(second.duplicates, 1);
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn clear_all_removes_queued_commands_too() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let queue = write_queue(
        &qdir,
        &[
            queue_line(&queued(&uuid(1), "ls")),
            queue_line(&queued(&uuid(2), "pwd")),
        ],
    );
    assert_eq!(db.drain_command_queue(&queue).unwrap().ingested, 2);
    // Queue two more lines, then clear: both the stored rows and
    // the pending lines must go, so nothing reappears.
    std::fs::write(
        &queue,
        format!(
            "{}\n{}\n",
            queue_line(&queued(&uuid(3), "echo hi")),
            queue_line(&queued(&uuid(4), "echo bye"))
        ),
    )
    .unwrap();
    assert_eq!(db.clear_command_activity(&queue).unwrap(), 2);
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        0
    );
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 0);
    assert_eq!(report.remaining, 0);
}

#[test]
fn non_utf8_line_is_invalid_not_corrupted() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let path = qdir.path().join("commands.jsonl");
    // One valid line, then a line with invalid UTF-8 bytes inside
    // what would otherwise be JSON. It must be counted invalid and
    // never stored half-corrupted.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(queue_line(&queued(&uuid(1), "ls")).as_bytes());
    bytes.push(b'\n');
    bytes.extend_from_slice(b"{\"id\":\"");
    bytes.extend_from_slice(uuid(2).as_bytes());
    bytes.extend_from_slice(b"\",\"command_text\":\"caf\xff\"}\n");
    std::fs::write(&path, bytes).unwrap();
    let report = db.drain_command_queue(&path).unwrap();
    assert_eq!(report.ingested, 1);
    assert_eq!(report.invalid, 1);
    let rows = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].command_text, "ls");
    assert!(!rows[0].command_text.contains('\u{fffd}'));
}

#[test]
fn occurred_at_with_offset_is_normalized_to_utc() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let mut q = queued(&uuid(1), "ls");
    q.occurred_at = "2026-12-05T12:00:00+02:00".to_string();
    let queue = write_queue(&qdir, &[queue_line(&q)]);
    assert_eq!(db.drain_command_queue(&queue).unwrap().ingested, 1);
    let row = db.get_command_activity(&uuid(1)).unwrap().unwrap();
    assert_eq!(row.occurred_at, "2026-12-05T10:00:00Z");
}

#[test]
fn manual_star_survives_duplicate_ingestion() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), "ls"))]);
    assert_eq!(db.drain_command_queue(&queue).unwrap().ingested, 1);
    assert!(db.set_command_activity_important(&uuid(1), true).unwrap());
    // Re-ingest the same line (a crash between insert and delete
    // leaves it in the queue): the duplicate must not clear the star.
    std::fs::write(&queue, format!("{}\n", queue_line(&queued(&uuid(1), "ls")))).unwrap();
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 0);
    assert_eq!(report.duplicates, 1);
    let row = db.get_command_activity(&uuid(1)).unwrap().unwrap();
    assert!(row.important, "manual star must survive re-drain");
}

#[test]
fn drain_report_remaining_counts_partial_line() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let path = qdir.path().join("commands.jsonl");
    // Only a partial line is waiting: nothing ingested, but the
    // report must say one line is still pending.
    std::fs::write(&path, b"{\"id\":\"").unwrap();
    let report = db.drain_command_queue(&path).unwrap();
    assert_eq!(report.ingested, 0);
    assert_eq!(report.remaining, 1);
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
    // No length cap (see DECISIONS.md, "Command Capture & Session
    // Workflow Improvements"): a very long command is stored in
    // full, not rejected — the old 8,000-char rejection is gone.
    let mut q = queued(&uuid(1), "ls");
    q.command_text = "x".repeat(8001);
    assert!(validate_queued_command(&q).is_ok());
    let mut q = queued(&uuid(1), "ls");
    q.command_text = "x".repeat(200_000);
    assert!(validate_queued_command(&q).is_ok());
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
    let qdir = tempfile::tempdir().unwrap();
    let queue = qdir.path().join("commands.jsonl");
    assert_eq!(db.clear_command_activity(&queue).unwrap(), 2);
    assert_eq!(
        db.list_command_activity(&CommandFilters::default())
            .unwrap()
            .len(),
        0
    );
    assert_eq!(db.clear_command_activity(&queue).unwrap(), 0);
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
    // A sibling sharing a prefix is NOT important (M7).
    q.working_directory = Some("/Users/chashu/infra-project".to_string());
    assert!(!command_matches_important(
        &q,
        &[],
        &["/Users/chashu/infra".to_string()]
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
fn directory_pattern_matching_has_segment_boundaries() {
    // Exact match and descendants match.
    assert!(matches_directory_pattern(
        "/Users/chashu/secret",
        "/Users/chashu/secret"
    ));
    assert!(matches_directory_pattern(
        "/Users/chashu/secret/sub",
        "/Users/chashu/secret"
    ));
    assert!(matches_directory_pattern(
        "/Users/chashu/secret/sub/deep",
        "/Users/chashu/secret"
    ));
    // A sibling sharing a prefix does NOT match — the M7 trap.
    assert!(!matches_directory_pattern(
        "/Users/chashu/secret-project",
        "/Users/chashu/secret"
    ));
    assert!(!matches_directory_pattern(
        "/Users/chashu/secrets",
        "/Users/chashu/secret"
    ));
    // A trailing slash on the pattern is ignored.
    assert!(matches_directory_pattern(
        "/Users/chashu/secret/sub",
        "/Users/chashu/secret/"
    ));
    assert!(!matches_directory_pattern(
        "/Users/chashu/secret-project",
        "/Users/chashu/secret/"
    ));
    // Root matches every absolute path, and nothing relative.
    assert!(matches_directory_pattern("/Users/chashu", "/"));
    assert!(matches_directory_pattern("/", "/"));
    assert!(!matches_directory_pattern("relative/path", "/"));
    // Case-sensitive (M4).
    assert!(!matches_directory_pattern(
        "/users/chashu/secret",
        "/Users/chashu/secret"
    ));
    assert!(!matches_directory_pattern(
        "/Users/chashu/Secret",
        "/Users/chashu/secret"
    ));
    // Windows separators: a backslash is a boundary too.
    assert!(matches_directory_pattern(
        "C:\\Users\\secret\\sub",
        "C:\\Users\\secret"
    ));
    assert!(!matches_directory_pattern(
        "C:\\Users\\secret-project",
        "C:\\Users\\secret"
    ));
    // An empty pattern never matches.
    assert!(!matches_directory_pattern("/Users/chashu", ""));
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

// ------------------------------------------- full command preservation
// (Command Capture & Session Workflow Improvements, Part 1): no stage
// of the pipeline may truncate a command — queue serialization,
// ingestion, storage, and retrieval must all carry the full text.

#[test]
fn long_command_survives_queue_ingest_storage_and_retrieval_unchanged() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    // 20,000 characters: far past the old 8,000-char rejection cap.
    let long = format!("echo {} end", "x".repeat(19_991));
    assert_eq!(long.chars().count(), 20_000);
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), &long))]);
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 1);
    assert_eq!(report.invalid, 0);
    let row = db.get_command_activity(&uuid(1)).unwrap().unwrap();
    assert_eq!(row.command_text, long);
    // Re-listing and re-draining do not change it.
    let listed = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].command_text, long);
    // Re-appending the same line (crash between insert and
    // truncation) is a duplicate, not a rewrite — the queue file
    // was renamed away by the first drain, so re-write it first.
    std::fs::write(
        &queue,
        format!("{}\n", queue_line(&queued(&uuid(1), &long))),
    )
    .unwrap();
    assert_eq!(db.drain_command_queue(&queue).unwrap().duplicates, 1);
    let again = db.get_command_activity(&uuid(1)).unwrap().unwrap();
    assert_eq!(again.command_text, long);
}

#[test]
fn special_characters_quotes_spaces_unicode_and_multiline_are_preserved() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let text = "echo \"it's a 'test'\" && printf 'a  b\\tc\\nd' | grep -E 'foo|bar' # ünïcödé → λ \\$HOME \"`whoami`\" $(date) ;\nsecond line with 'quotes' and \"double quotes\"";
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), text))]);
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 1, "report: {report:?}");
    assert_eq!(report.invalid, 0);
    let row = db.get_command_activity(&uuid(1)).unwrap().unwrap();
    assert_eq!(row.command_text, text);
}

#[test]
fn existing_commands_are_unchanged_by_re_drain() {
    let (_dir, db) = open_test_db();
    let qdir = tempfile::tempdir().unwrap();
    let text = "git commit -m \"don't truncate me\"";
    let queue = write_queue(&qdir, &[queue_line(&queued(&uuid(1), text))]);
    assert_eq!(db.drain_command_queue(&queue).unwrap().ingested, 1);
    let before = db.get_command_activity(&uuid(1)).unwrap().unwrap();
    // Re-appending the same line (crash between insert and
    // truncation) is a duplicate, not a rewrite.
    std::fs::write(&queue, format!("{}\n", queue_line(&queued(&uuid(1), text)))).unwrap();
    let report = db.drain_command_queue(&queue).unwrap();
    assert_eq!(report.ingested, 0);
    assert_eq!(report.duplicates, 1);
    let after = db.get_command_activity(&uuid(1)).unwrap().unwrap();
    assert_eq!(after.command_text, before.command_text);
    assert_eq!(after.seq, before.seq);
    assert_eq!(after.created_at, before.created_at);
}
