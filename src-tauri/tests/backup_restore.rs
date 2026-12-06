//! Backup and Restore: round trips, failure modes, and compatibility.
//! All against real SQLite files in fresh temp dirs — no mocks, and
//! never the real application-data directory.

mod common;

use common::open_test_db;
use std::io::Write;
use tech_journal::backup;
use tech_journal::db::{Db, CURRENT_SCHEMA_VERSION};
use tech_journal::models::*;

const MIGRATION_0001: &str = include_str!("../migrations/0001_initial.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_journal_editor_fields.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_recovery_instructions.sql");
const MIGRATION_0004: &str = include_str!("../migrations/0004_session_outcome.sql");
const MIGRATION_0005: &str = include_str!("../migrations/0005_command_activity.sql");
const MIGRATION_0006: &str = include_str!("../migrations/0006_command_important.sql");
const MIGRATION_0007: &str = include_str!("../migrations/0007_device_raw_identifier.sql");
const MIGRATION_0008: &str = include_str!("../migrations/0008_command_activity_seq.sql");

fn uuid(n: u8) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn queued(id: &str, text: &str) -> QueuedCommand {
    QueuedCommand {
        id: id.to_string(),
        device_identifier: Some("test-mac".to_string()),
        command_text: text.to_string(),
        occurred_at: "2026-12-06T10:00:00Z".to_string(),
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

fn queue_line(q: &QueuedCommand) -> String {
    serde_json::to_string(q).unwrap()
}

/// Everything the assertions need to recognise the fixture again
/// after a restore.
struct Fixture {
    device_id: String,
    entry_id: String,
    entry2_id: String,
    session_id: String,
    active_session_id: String,
    group_id: String,
    attachment_bytes: Vec<u8>,
    queued_text: String,
}

fn queue_path(dir: &tempfile::TempDir) -> std::path::PathBuf {
    dir.path().join("activity-queue").join("commands.jsonl")
}

/// Build a representative database: one device, two entries (one in
/// a closed session with an outcome, one linked by a relationship),
/// tags, a change record + superseded configuration, software +
/// installation, a knowledge item, one attachment, two drained
/// commands (one linked to the entry, one directly to the session),
/// collection settings, one undrained queued command, and one
/// orphaned file in the attachments directory.
fn build_rich_db(dir: &tempfile::TempDir, db: &Db) -> Fixture {
    let device = db
        .create_device(&NewDevice {
            nickname: "Test Mac".to_string(),
            platform: "macos".to_string(),
            os_version: Some("15.0".to_string()),
            hardware_info: None,
            device_identifier: Some("test-mac".to_string()),
            raw_identifier: Some("Test-Mac.local".to_string()),
            first_observed_at: None,
            last_observed_at: None,
            status: None,
        })
        .unwrap();
    let session = db
        .create_experiment_session(&NewExperimentSession {
            device_id: Some(device.id.clone()),
            title: "Move photos off C:".to_string(),
            objective: Some("Free space".to_string()),
            description: None,
            status: None,
            started_at: None,
            completed_at: None,
            outcome: None,
        })
        .unwrap();
    let entry = db
        .create_journal_entry_with_tags(
            &NewJournalEntry {
                device_id: Some(device.id.clone()),
                title: "Junction the photo library".to_string(),
                entry_type: "troubleshooting".to_string(),
                description: Some("Moved the library with a junction.".to_string()),
                reason: None,
                procedure: Some("mklink /J ...".to_string()),
                outcome: Some("Library opens from D:.".to_string()),
                recovery_instructions: Some("rmdir the junction.".to_string()),
                commands: Some("mklink /J".to_string()),
                file_paths: Some(vec!["D:\\Photos".to_string()]),
                session_id: Some(session.id.clone()),
                source: None,
                status: Some("published".to_string()),
                occurred_at: None,
            },
            &["backup".to_string(), "photos".to_string()],
        )
        .unwrap();
    let entry2 = db
        .create_journal_entry_with_tags(
            &NewJournalEntry {
                device_id: None,
                title: "Follow-up: verify the backup".to_string(),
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
                status: Some("published".to_string()),
                occurred_at: None,
            },
            &[],
        )
        .unwrap();
    db.create_entry_relationship(&NewEntryRelationship {
        from_entry_id: entry.id.clone(),
        to_entry_id: entry2.id.clone(),
        relationship_type: "relates_to".to_string(),
    })
    .unwrap();
    // Close the session with an outcome (the M1 lifecycle rule).
    let session = db
        .update_experiment_session(
            &session.id,
            &UpdateExperimentSession {
                status: Some("successful".to_string()),
                outcome: Some("Library moved, Photos opens.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(session.status, "successful");
    assert_eq!(
        session.outcome.as_deref(),
        Some("Library moved, Photos opens.")
    );
    assert!(session.completed_at.is_some());

    let change = db
        .create_change_record(&NewChangeRecord {
            device_id: Some(device.id.clone()),
            session_id: Some(session.id.clone()),
            journal_entry_id: Some(entry.id.clone()),
            target: "D:\\Photos".to_string(),
            action: "create junction".to_string(),
            outcome: "succeeded".to_string(),
            disposition: None,
            command: Some("mklink /J".to_string()),
            before_state: None,
            after_state: None,
            undo_instructions: Some("rmdir the junction".to_string()),
            occurred_at: None,
        })
        .unwrap();
    let config = db
        .create_configuration(&NewConfiguration {
            device_id: Some(device.id.clone()),
            source_change_id: Some(change.id.clone()),
            name: "photos.location".to_string(),
            category: Some("storage".to_string()),
            value: serde_json::json!({"path": "D:\\Photos"}),
            status: None,
            verification_status: None,
            verified_at: None,
            effective_from: None,
            effective_until: None,
        })
        .unwrap();
    let superseding = db
        .supersede_configuration(
            &config.id,
            &NewConfiguration {
                device_id: Some(device.id.clone()),
                source_change_id: Some(change.id.clone()),
                name: "photos.location".to_string(),
                category: Some("storage".to_string()),
                value: serde_json::json!({"path": "E:\\Photos"}),
                status: None,
                verification_status: None,
                verified_at: None,
                effective_from: None,
                effective_until: None,
            },
        )
        .unwrap();
    assert_ne!(superseding.id, config.id);
    let software = db
        .create_software(&NewSoftware {
            name: "Photos".to_string(),
            description: None,
            purpose: None,
            official_website: None,
            why_useful: None,
        })
        .unwrap();
    db.create_installation(&NewSoftwareInstallation {
        software_id: software.id.clone(),
        device_id: device.id.clone(),
        version: Some("15.0".to_string()),
        status: Some("installed".to_string()),
        installed_at: None,
        removed_at: None,
        last_verified_at: None,
    })
    .unwrap();
    db.create_knowledge_item(&NewKnowledgeItem {
        kind: "howto".to_string(),
        title: "Junctions on Windows".to_string(),
        content: "mklink /J makes a directory junction.".to_string(),
        platform: Some("windows".to_string()),
        source_url: None,
    })
    .unwrap();

    // One real attachment file.
    let attachments_dir = dir.path().join("attachments");
    std::fs::create_dir_all(&attachments_dir).unwrap();
    let source = dir.path().join("source-note.txt");
    let attachment_bytes = b"attachment contents, not a placeholder\n".to_vec();
    std::fs::write(&source, &attachment_bytes).unwrap();
    let attachment = db
        .add_attachment_for_entry(&entry.id, &source, &attachments_dir)
        .unwrap();
    assert!(attachments_dir.join(&attachment.relative_path).is_file());
    // One orphaned file: on disk, referenced by no row.
    std::fs::write(attachments_dir.join("orphan.txt"), b"nobody references me").unwrap();

    // Two drained commands, linked to the entry and the session.
    let qpath = queue_path(dir);
    std::fs::create_dir_all(qpath.parent().unwrap()).unwrap();
    {
        let mut f = std::fs::File::create(&qpath).unwrap();
        writeln!(f, "{}", queue_line(&queued(&uuid(1), "ls -la"))).unwrap();
        writeln!(f, "{}", queue_line(&queued(&uuid(2), "mklink /J"))).unwrap();
    }
    let drain = db.drain_command_queue(&qpath).unwrap();
    assert_eq!(drain.ingested, 2);
    assert!(!qpath.exists(), "drain consumes the queue file");
    db.link_commands_to_entry(&entry.id, &[uuid(1)]).unwrap();
    db.link_commands_to_session(&session.id, &[uuid(2)])
        .unwrap();
    // An in-progress session on the same device (M3): creating it
    // opens one active period, and a retrospective command group
    // holding one of the drained commands gives the
    // migration-0010 tables representative rows to round-trip.
    let active_session = db
        .create_experiment_session(&NewExperimentSession {
            device_id: Some(device.id.clone()),
            title: "Active work session".to_string(),
            objective: None,
            description: None,
            status: None,
            started_at: None,
            completed_at: None,
            outcome: None,
        })
        .unwrap();
    db.link_commands_to_session(&active_session.id, &[uuid(1)])
        .unwrap();
    let group = db
        .create_command_group(&active_session.id, "Setup", Some("setup commands"))
        .unwrap();
    db.assign_commands_to_group(&group.id, &[uuid(1)]).unwrap();
    // One command still waiting in the queue: it must survive the
    // backup and be drainable after the restore.
    let queued_text = "echo undrained".to_string();
    {
        let mut f = std::fs::File::create(&qpath).unwrap();
        writeln!(f, "{}", queue_line(&queued(&uuid(3), &queued_text))).unwrap();
    }
    db.set_collection_enabled(true).unwrap();
    db.set_collection_exclusions(&["SECRET".to_string()], &["/private".to_string()])
        .unwrap();
    db.set_important_patterns(&["terraform apply".to_string()], &[])
        .unwrap();

    Fixture {
        device_id: device.id,
        entry_id: entry.id,
        entry2_id: entry2.id,
        session_id: session.id,
        active_session_id: active_session.id,
        group_id: group.id,
        attachment_bytes,
        queued_text,
    }
}

fn assert_fixture_intact(dir: &tempfile::TempDir, db: &Db, fx: &Fixture) {
    let entry = db
        .get_journal_entry(&fx.entry_id)
        .unwrap()
        .expect("entry survives");
    assert_eq!(entry.title, "Junction the photo library");
    assert_eq!(entry.session_id.as_deref(), Some(fx.session_id.as_str()));
    let tags = db.tags_for_journal_entry(&fx.entry_id).unwrap();
    assert_eq!(tags.len(), 2);
    assert!(tags.iter().any(|t| t.name == "backup"));
    let session = db
        .get_experiment_session(&fx.session_id)
        .unwrap()
        .expect("session survives");
    assert_eq!(session.status, "successful");
    assert_eq!(
        session.outcome.as_deref(),
        Some("Library moved, Photos opens.")
    );
    assert_eq!(db.list_devices().unwrap().len(), 1);
    assert_eq!(db.list_journal_entries().unwrap().len(), 2);
    assert_eq!(
        db.get_device(&fx.device_id).unwrap().unwrap().nickname,
        "Test Mac"
    );
    // Change record + configuration history (old superseded, new active).
    let configs = db.list_configurations_for_device(&fx.device_id).unwrap();
    assert_eq!(configs.len(), 2);
    assert!(configs.iter().any(|c| c.status == "superseded"));
    assert!(configs.iter().any(|c| c.status != "superseded"));
    // Commands and both kinds of association.
    let commands = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert_eq!(commands.len(), 2);
    assert!(commands.iter().any(|c| c.command_text == "ls -la"));
    let entry_cmds = db.commands_for_journal_entry(&fx.entry_id).unwrap();
    assert_eq!(entry_cmds.len(), 1);
    assert_eq!(entry_cmds[0].id, uuid(1));
    let session_cmds = db.commands_for_session(&fx.session_id).unwrap();
    assert_eq!(session_cmds.len(), 2, "direct + inherited via the entry");
    // Migration-0010 tables round-trip (M3): the active period,
    // the group, and the group membership all survive.
    let groups = db.list_command_groups(&fx.active_session_id).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].id, fx.group_id);
    assert_eq!(groups[0].title, "Setup");
    let active_cmds = db.commands_for_session(&fx.active_session_id).unwrap();
    assert_eq!(active_cmds.len(), 1);
    assert_eq!(active_cmds[0].command.id, uuid(1));
    assert_eq!(
        active_cmds[0].group_id.as_deref(),
        Some(fx.group_id.as_str())
    );
    let db_path = dir.path().join("database").join("techjournal.db");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let periods: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM session_active_periods WHERE session_id = ?1",
            [&fx.active_session_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        periods, 1,
        "one open active period for the in-progress session"
    );
    let grouped: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM command_group_commands WHERE group_id = ?1",
            [&fx.group_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(grouped, 1);
    // Attachment bytes, byte for byte.
    let attachments = db.attachments_for_journal_entry(&fx.entry_id).unwrap();
    assert_eq!(attachments.len(), 1);
    let stored = std::fs::read(
        dir.path()
            .join("attachments")
            .join(&attachments[0].relative_path),
    )
    .unwrap();
    assert_eq!(stored, fx.attachment_bytes);
    // Settings survive.
    let settings = db.get_collection_settings().unwrap();
    assert!(settings.enabled);
    assert_eq!(settings.exclude_commands, vec!["SECRET".to_string()]);
    assert_eq!(settings.exclude_directories, vec!["/private".to_string()]);
    assert_eq!(
        settings.important_commands,
        vec!["terraform apply".to_string()]
    );
    // The undrained queued command is drainable after restore.
    let drain = db.drain_command_queue(&queue_path(dir)).unwrap();
    assert_eq!(drain.ingested, 1);
    let all = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert!(all.iter().any(|c| c.command_text == fx.queued_text));
}

// ------------------------------------------------------------ round trip
#[test]
fn round_trip_restores_everything_and_replaces_not_merges() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    let report = db.create_backup(&dest).unwrap();
    assert_eq!(report.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(report.attachment_count, 1);
    assert!(
        report.queue_included,
        "undrained queue must be in the backup"
    );
    assert_eq!(report.orphaned_attachment_files, 1);
    assert!(dest.is_file());

    // Mutate the live data: the restore must replace it, not merge.
    db.create_journal_entry_with_tags(
        &NewJournalEntry {
            device_id: None,
            title: "Created after the backup".to_string(),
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
            status: Some("published".to_string()),
            occurred_at: None,
        },
        &[],
    )
    .unwrap();
    db.delete_journal_entry(&fx.entry2_id).unwrap();
    db.set_collection_enabled(false).unwrap();

    let restored = db.restore_backup(&dest).unwrap();
    assert_eq!(restored.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(restored.migrated_from, None);
    assert_eq!(restored.attachment_count, 1);
    // A safety copy of the pre-restore state was kept.
    assert!(
        std::path::Path::new(&restored.pre_restore_backup_path).is_file(),
        "pre-restore safety backup must exist"
    );
    // The post-backup entry is gone, the deleted entry is back.
    assert_eq!(db.list_journal_entries().unwrap().len(), 2);
    assert!(db.get_journal_entry(&fx.entry2_id).unwrap().is_some());
    assert!(
        db.list_journal_entries()
            .unwrap()
            .iter()
            .all(|e| e.title != "Created after the backup"),
        "restore replaces, it does not merge"
    );
    assert_fixture_intact(&dir, &db, &fx);
    // The orphan was not carried over.
    assert!(!dir.path().join("attachments").join("orphan.txt").exists());
}

#[test]
fn backup_is_independently_verifiable() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    let info = Db::inspect_backup(&dest).unwrap();
    assert_eq!(info.format_version, backup::BACKUP_FORMAT_VERSION);
    assert_eq!(info.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(info.attachment_count, 1);
    assert!(info.queue_included);
    assert_eq!(info.record_counts.get("journal_entries"), Some(&2));
    assert_eq!(info.record_counts.get("command_activity"), Some(&2));
    // M3: the migration-0010 tables are counted in the manifest.
    // Two active periods: the closed session's period (rows
    // persist after closing) plus the in-progress session's open
    // one.
    assert_eq!(info.record_counts.get("session_active_periods"), Some(&2));
    assert_eq!(info.record_counts.get("command_groups"), Some(&1));
    assert_eq!(info.record_counts.get("command_group_commands"), Some(&1));
    // M9: a current-schema backup with a healthy staged database
    // inspects as compatible.
    assert!(info.schema_compatible);
    assert!(info.staged_database_ok);
    assert!(info.compatibility_note.is_none());
    assert_eq!(
        info.file_size_bytes,
        std::fs::metadata(&dest).unwrap().len()
    );
    // Independent verification through the public archive API:
    // extract to a fresh directory and check the staged database.
    let staging = tempfile::tempdir().unwrap();
    let manifest = backup::validate_archive_to_dir(&dest, staging.path()).unwrap();
    let (schema, counts) =
        backup::check_database_file(&staging.path().join(backup::DATABASE_ENTRY_PATH)).unwrap();
    assert_eq!(schema, CURRENT_SCHEMA_VERSION);
    assert_eq!(counts, manifest.record_counts);
    let _ = fx;
}

#[test]
fn backup_includes_wal_changes_without_a_checkpoint() {
    // No close, no checkpoint between the write and the backup:
    // the snapshot must still contain the newest row.
    let (dir, db) = open_test_db();
    let entry = db
        .create_journal_entry_with_tags(
            &NewJournalEntry {
                device_id: None,
                title: "Written straight to WAL".to_string(),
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
                status: Some("published".to_string()),
                occurred_at: None,
            },
            &[],
        )
        .unwrap();
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    // Restore into a different, empty database.
    let (_dir2, db2) = open_test_db();
    db2.restore_backup(&dest).unwrap();
    let back = db2
        .get_journal_entry(&entry.id)
        .unwrap()
        .expect("WAL row restored");
    assert_eq!(back.title, "Written straight to WAL");
    let _ = dir;
}

// ------------------------------------------------------------ backup failures
#[test]
fn backup_refuses_an_existing_destination() {
    let (dir, db) = open_test_db();
    let dest = dir.path().join("backup.tjbackup");
    std::fs::write(&dest, b"someone else's file").unwrap();
    let err = db.create_backup(&dest).unwrap_err();
    assert!(err.to_string().contains("already exists"), "got: {err}");
    assert_eq!(std::fs::read(&dest).unwrap(), b"someone else's file");
}

#[test]
fn backup_fails_cleanly_when_an_attachment_file_is_missing() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let attachments = db.attachments_for_journal_entry(&fx.entry_id).unwrap();
    std::fs::remove_file(
        dir.path()
            .join("attachments")
            .join(&attachments[0].relative_path),
    )
    .unwrap();
    let dest = dir.path().join("backup.tjbackup");
    let err = db.create_backup(&dest).unwrap_err();
    assert!(err.to_string().contains("missing"), "got: {err}");
    assert!(
        !dest.exists(),
        "a failed backup must not leave a destination file"
    );
    // The live database is untouched by the failed backup.
    assert!(db.get_journal_entry(&fx.entry_id).unwrap().is_some());
}

// ------------------------------------------------------------ restore failures
fn corrupt_last_byte(path: &std::path::Path) {
    let mut bytes = std::fs::read(path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(path, &bytes).unwrap();
}

#[test]
fn restore_rejects_a_corrupted_backup_and_preserves_current_data() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    // Corrupt the archive after it was verified good.
    let bad = dir.path().join("corrupt.tjbackup");
    std::fs::copy(&dest, &bad).unwrap();
    corrupt_last_byte(&bad);
    let err = db.restore_backup(&bad).unwrap_err();
    assert!(
        err.to_string().contains("checksum") || err.to_string().contains("corrupt"),
        "got: {err}"
    );
    // Current data is exactly as it was, and no safety backup was
    // written for a restore that never got past validation.
    assert_fixture_intact(&dir, &db, &fx);
    assert!(
        !dir.path().join("backups").exists()
            || std::fs::read_dir(dir.path().join("backups"))
                .map(|mut d| d.next().is_none())
                .unwrap_or(true),
        "a rejected restore must not write a safety backup"
    );
}

#[test]
fn restore_rejects_garbage_truncated_and_future_format_backups() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let garbage = dir.path().join("garbage.tjbackup");
    std::fs::write(&garbage, b"this is not a backup at all").unwrap();
    assert!(db.restore_backup(&garbage).is_err());
    // Truncated valid backup.
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    let bytes = std::fs::read(&dest).unwrap();
    let truncated = dir.path().join("truncated.tjbackup");
    std::fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
    let err = Db::inspect_backup(&truncated).unwrap_err();
    assert!(err.to_string().contains("truncated"), "got: {err}");
    assert!(db.restore_backup(&truncated).is_err());
    // Future format version in the header.
    let mut future = bytes.clone();
    future[8..12].copy_from_slice(&99u32.to_le_bytes());
    let future_path = dir.path().join("future.tjbackup");
    std::fs::write(&future_path, &future).unwrap();
    let err = db.restore_backup(&future_path).unwrap_err();
    assert!(
        err.to_string()
            .contains("unsupported backup format version 99"),
        "got: {err}"
    );
    assert_fixture_intact(&dir, &db, &fx);
}

#[test]
fn restore_rejects_a_newer_schema_backup() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    // Rebuild the archive around a database that claims schema 999:
    // extract, bump schema_migrations, rewrite the manifest to match.
    let staging = tempfile::tempdir().unwrap();
    let mut manifest = backup::validate_archive_to_dir(&dest, staging.path()).unwrap();
    {
        let conn =
            rusqlite::Connection::open(staging.path().join(backup::DATABASE_ENTRY_PATH)).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (999, '2026-12-06T00:00:00Z')",
            [],
        )
        .unwrap();
    }
    manifest.schema_version = 999;
    // The staged database changed, so its manifest entry must be
    // re-hashed — otherwise the archive fails its own checksum
    // before the schema check is ever reached.
    backup::checkpoint_database_file(&staging.path().join(backup::DATABASE_ENTRY_PATH)).unwrap();
    manifest.database.size_bytes =
        std::fs::metadata(staging.path().join(backup::DATABASE_ENTRY_PATH))
            .unwrap()
            .len();
    manifest.database.sha256 =
        backup::sha256_of_file(&staging.path().join(backup::DATABASE_ENTRY_PATH)).unwrap();
    let future = dir.path().join("future-schema.tjbackup");
    let files: Vec<(String, std::path::PathBuf)> = std::iter::once((
        backup::DATABASE_ENTRY_PATH.to_string(),
        staging.path().join(backup::DATABASE_ENTRY_PATH),
    ))
    .chain(
        manifest
            .attachments
            .iter()
            .map(|a| (a.path.clone(), staging.path().join(&a.path))),
    )
    .chain(
        manifest
            .queue
            .iter()
            .map(|q| (q.path.clone(), staging.path().join(&q.path))),
    )
    .collect();
    backup::write_archive(&future, &manifest, &files).unwrap();
    let err = db.restore_backup(&future).unwrap_err();
    assert!(err.to_string().contains("newer TechJournal"), "got: {err}");
    assert_fixture_intact(&dir, &db, &fx);
}

/// Write an archive without going through `write_archive`'s own
/// validation, so a hostile manifest can be smuggled in for the
/// reader to reject.
fn write_raw_archive(
    dest: &std::path::Path,
    manifest: &serde_json::Value,
    entries: &[(&str, &[u8])],
) {
    let manifest_bytes = serde_json::to_vec(manifest).unwrap();
    let mut out = std::fs::File::create(dest).unwrap();
    out.write_all(b"TJBACKUP").unwrap();
    out.write_all(&1u32.to_le_bytes()).unwrap();
    out.write_all(&(manifest_bytes.len() as u64).to_le_bytes())
        .unwrap();
    out.write_all(&manifest_bytes).unwrap();
    for (path, data) in entries {
        out.write_all(&(path.len() as u32).to_le_bytes()).unwrap();
        out.write_all(path.as_bytes()).unwrap();
        out.write_all(&(data.len() as u64).to_le_bytes()).unwrap();
        out.write_all(data).unwrap();
    }
}

#[test]
fn restore_rejects_path_traversal_entries() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let evil = dir.path().join("evil.tjbackup");
    let manifest = serde_json::json!({
        "format_version": 1,
        "app_version": "0.1.0",
        "schema_version": 9,
        "created_at": "2026-12-06T00:00:00Z",
        "database": {
            "path": "database/techjournal.db",
            "size_bytes": 4,
            "sha256": backup::sha256_of_reader(&b"db!"[..]).unwrap(),
        },
        "attachments": [{
            "path": "../evil.txt",
            "size_bytes": 5,
            "sha256": backup::sha256_of_reader(&b"evil!"[..]).unwrap(),
        }],
        "queue": null,
        "record_counts": {},
    });
    write_raw_archive(
        &evil,
        &manifest,
        &[
            ("database/techjournal.db", b"db!"),
            ("../evil.txt", b"evil!"),
        ],
    );
    let err = db.restore_backup(&evil).unwrap_err();
    assert!(
        err.to_string().contains("unsafe") || err.to_string().contains("unexpected"),
        "got: {err}"
    );
    assert!(!dir.path().join("evil.txt").exists());
    assert_fixture_intact(&dir, &db, &fx);
}

// ------------------------------------------------------------ compatibility
#[test]
fn restore_migrates_an_older_schema_backup() {
    // Hand-build a schema-8 database (migrations 0001–0008 only),
    // with one device and one entry, and wrap it in a v1 archive
    // claiming schema 8 — the way an older TechJournal would have.
    let build_dir = tempfile::tempdir().unwrap();
    let db_path = build_dir.path().join("techjournal.db");
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        for sql in [
            MIGRATION_0001,
            MIGRATION_0002,
            MIGRATION_0003,
            MIGRATION_0004,
            MIGRATION_0005,
            MIGRATION_0006,
            MIGRATION_0007,
            MIGRATION_0008,
        ] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL)",
            [],
        )
        .unwrap();
        for version in 1..=8i64 {
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, '2026-12-06T00:00:00Z')",
                [version],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO devices (id, nickname, platform, status, created_at, updated_at) \
             VALUES ('dev-old', 'Old Mac', 'macos', 'active', '2026-12-06T00:00:00Z', '2026-12-06T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO journal_entries (id, title, entry_type, source, status, created_at, updated_at) \
             VALUES ('entry-old', 'Old entry', 'general_note', 'manual', 'published', '2026-12-06T00:00:00Z', '2026-12-06T00:00:00Z')",
            [],
        )
        .unwrap();
        // An in-progress session: migration 0010 must backfill one
        // open active period for it (M3), and the restore must not
        // reject the backup over the legitimately created rows.
        conn.execute(
            "INSERT INTO experiment_sessions (id, title, status, created_at, updated_at) \
             VALUES ('session-old', 'Old in-progress session', 'in_progress', '2026-12-06T00:00:00Z', '2026-12-06T00:00:00Z')",
            [],
        )
        .unwrap();
    }
    backup::checkpoint_database_file(&db_path).unwrap();
    let manifest = backup::BackupManifest {
        format_version: backup::BACKUP_FORMAT_VERSION,
        app_version: "0.1.0".to_string(),
        schema_version: 8,
        created_at: "2026-12-06T00:00:00Z".to_string(),
        database: backup::BackupFileEntry {
            path: backup::DATABASE_ENTRY_PATH.to_string(),
            size_bytes: std::fs::metadata(&db_path).unwrap().len(),
            sha256: backup::sha256_of_file(&db_path).unwrap(),
        },
        attachments: vec![],
        queue: None,
        record_counts: [
            ("devices".to_string(), 1),
            ("journal_entries".to_string(), 1),
            // Deliberately includes schema_migrations at the OLD
            // count (8): a real v8 backup's manifest says 8, and
            // the migration to 9 must not make restore reject it.
            ("schema_migrations".to_string(), 8),
        ]
        .into_iter()
        .collect(),
    };
    let archive = build_dir.path().join("old.tjbackup");
    backup::write_archive(
        &archive,
        &manifest,
        &[(backup::DATABASE_ENTRY_PATH.to_string(), db_path)],
    )
    .unwrap();

    let (_dir, db) = open_test_db();
    let report = db.restore_backup(&archive).unwrap();
    assert_eq!(report.migrated_from, Some(8));
    assert_eq!(report.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    let entry = db
        .get_journal_entry("entry-old")
        .unwrap()
        .expect("old entry survives migration");
    assert_eq!(entry.title, "Old entry");
    assert!(db.get_device("dev-old").unwrap().is_some());
    assert!(db.get_experiment_session("session-old").unwrap().is_some());
    // The migration-0010 backfill ran: one open active period for
    // the in-progress session — and the restore was not rejected
    // over those legitimately created rows.
    let db_path = _dir.path().join("database").join("techjournal.db");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let periods: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM session_active_periods WHERE session_id = 'session-old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(periods, 1);
}

#[test]
fn restoring_the_safety_backup_undoes_a_restore() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    // State A: the fixture. Back it up, then change to state B.
    let backup_a = dir.path().join("a.tjbackup");
    db.create_backup(&backup_a).unwrap();
    db.create_journal_entry_with_tags(
        &NewJournalEntry {
            device_id: None,
            title: "State B entry".to_string(),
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
            status: Some("published".to_string()),
            occurred_at: None,
        },
        &[],
    )
    .unwrap();
    // Restore A: a safety backup of state B is kept.
    let report = db.restore_backup(&backup_a).unwrap();
    assert!(
        db.list_journal_entries()
            .unwrap()
            .iter()
            .all(|e| e.title != "State B entry"),
        "state B is gone after restoring A"
    );
    // Restoring the safety backup brings state B back.
    let safety = std::path::PathBuf::from(&report.pre_restore_backup_path);
    db.restore_backup(&safety).unwrap();
    assert!(
        db.list_journal_entries()
            .unwrap()
            .iter()
            .any(|e| e.title == "State B entry"),
        "safety backup restores the pre-restore state"
    );
    // And A is still restorable afterwards.
    db.restore_backup(&backup_a).unwrap();
    assert_fixture_intact(&dir, &db, &fx);
}

// ------------------------------------------------------------ post-audit remediation (M2, M4–M8, H1)

/// Repack a staging directory into a new archive at `name` in
/// `dir`, using `manifest` (files in manifest order). The staging
/// directory must already hold the (possibly modified) entries.
fn repack_archive(
    dir: &tempfile::TempDir,
    name: &str,
    manifest: &backup::BackupManifest,
    staging: &std::path::Path,
) -> std::path::PathBuf {
    let files: Vec<(String, std::path::PathBuf)> = std::iter::once((
        backup::DATABASE_ENTRY_PATH.to_string(),
        staging.join(backup::DATABASE_ENTRY_PATH),
    ))
    .chain(
        manifest
            .attachments
            .iter()
            .map(|a| (a.path.clone(), staging.join(&a.path))),
    )
    .chain(
        manifest
            .queue
            .iter()
            .map(|q| (q.path.clone(), staging.join(&q.path))),
    )
    .collect();
    let out = dir.path().join(name);
    backup::write_archive(&out, manifest, &files).unwrap();
    out
}

/// Re-hash the staged database entry of `manifest` after the
/// staged database was modified, so the archive passes its own
/// checksum and only the targeted validation can reject it.
fn rehash_staged_db(manifest: &mut backup::BackupManifest, staging: &std::path::Path) {
    let db_path = staging.join(backup::DATABASE_ENTRY_PATH);
    backup::checkpoint_database_file(&db_path).unwrap();
    manifest.database.size_bytes = std::fs::metadata(&db_path).unwrap().len();
    manifest.database.sha256 = backup::sha256_of_file(&db_path).unwrap();
}

// ------------------------------------------------------------ M2: fault injection + rollback
#[test]
fn rollback_restores_original_data_after_injected_install_failure() {
    use tech_journal::db::InstallFault;
    for fault in [
        InstallFault::AfterAttachments,
        InstallFault::AfterQueue,
        InstallFault::AfterDatabase,
    ] {
        let (dir, db) = open_test_db();
        let fx = build_rich_db(&dir, &db);
        let dest = dir.path().join("backup.tjbackup");
        db.create_backup(&dest).unwrap();
        // Mutate after the backup: the restore would change this,
        // the rollback must put the pre-restore state back.
        db.delete_journal_entry(&fx.entry2_id).unwrap();
        db.set_install_fault(Some(fault));
        let err = db.restore_backup(&dest).unwrap_err();
        db.set_install_fault(None);
        assert!(
            err.to_string().contains("previous data was put back"),
            "fault {fault:?}: got: {err}"
        );
        // The rolled-back database was verified (M2): the
        // pre-restore state is live and the connection is usable.
        assert!(db.database_status().usable);
        assert!(db.get_journal_entry(&fx.entry_id).unwrap().is_some());
        assert!(db.get_journal_entry(&fx.entry2_id).unwrap().is_none());
        assert_eq!(db.list_journal_entries().unwrap().len(), 1);
        // A write still works against the live database — the
        // dummy in-memory connection is not serving requests.
        db.create_journal_entry_with_tags(
            &NewJournalEntry {
                device_id: None,
                title: "Written after rollback".to_string(),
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
                status: Some("published".to_string()),
                occurred_at: None,
            },
            &[],
        )
        .unwrap();
        // And a restore works once the fault is cleared.
        db.restore_backup(&dest).unwrap();
        assert!(db.get_journal_entry(&fx.entry2_id).unwrap().is_some());
    }
}

#[test]
fn rollback_failure_recovers_live_database_instead_of_serving_dummy() {
    use tech_journal::db::InstallFault;
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    // Mutate after the backup so the pre-restore and restored
    // states differ: the recovery must report the pre-restore one.
    db.delete_journal_entry(&fx.entry2_id).unwrap();
    // The fault is sticky: it fires on the restore install AND
    // on the rollback reinstall (both go through
    // install_staged_backup).
    db.set_install_fault_sticky(Some(InstallFault::AfterAttachments));
    let err = db.restore_backup(&dest).unwrap_err();
    db.set_install_fault(None);
    let msg = err.to_string();
    assert!(msg.contains("rollback also failed"), "got: {msg}");
    assert!(msg.contains("safety backup"), "got: {msg}");
    assert!(msg.contains("pre-restore"), "got: {msg}");
    // H1: the live database was recovered by reopening the on-disk
    // file (the failure happened before the database install, so
    // the on-disk file is the original), and the app is NOT in the
    // unrecovered state.
    assert!(
        db.database_status().usable,
        "live DB must have been recovered"
    );
    assert_eq!(db.list_journal_entries().unwrap().len(), 1);
    assert!(db.get_journal_entry(&fx.entry_id).unwrap().is_some());
    assert!(db.get_journal_entry(&fx.entry2_id).unwrap().is_none());
    // Writes work against the recovered live database.
    db.create_journal_entry_with_tags(
        &NewJournalEntry {
            device_id: None,
            title: "Written after failed rollback".to_string(),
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
            status: Some("published".to_string()),
            occurred_at: None,
        },
        &[],
    )
    .unwrap();
    // The safety backup is on disk for a manual restore.
    let backups_dir = dir.path().join("backups");
    let mut found_safety = false;
    for entry in std::fs::read_dir(&backups_dir).unwrap() {
        let name = entry.unwrap().file_name();
        if name.to_string_lossy().starts_with("pre-restore-") {
            found_safety = true;
        }
    }
    assert!(
        found_safety,
        "safety backup must exist after a failed rollback"
    );
}

// ------------------------------------------------------------ M4: schema shape
#[test]
fn restore_rejects_database_claiming_current_schema_but_missing_a_table() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    // Craft an archive whose database claims schema 10 but has no
    // session_active_periods table (a leaf table: dropping it
    // cannot trip the foreign-key check first). Its count is
    // removed from the manifest too, so only the schema-shape
    // check can catch it.
    let staging = tempfile::tempdir().unwrap();
    let mut manifest = backup::validate_archive_to_dir(&dest, staging.path()).unwrap();
    {
        let conn =
            rusqlite::Connection::open(staging.path().join(backup::DATABASE_ENTRY_PATH)).unwrap();
        conn.execute("DROP TABLE session_active_periods", [])
            .unwrap();
    }
    manifest.record_counts.remove("session_active_periods");
    rehash_staged_db(&mut manifest, staging.path());
    let bad = repack_archive(&dir, "no-groups.tjbackup", &manifest, staging.path());
    let err = db.restore_backup(&bad).unwrap_err();
    assert!(err.to_string().contains("schema-shape"), "got: {err}");
    assert_fixture_intact(&dir, &db, &fx);
}

#[test]
fn restore_rejects_database_claiming_current_schema_but_missing_a_column() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    let staging = tempfile::tempdir().unwrap();
    let mut manifest = backup::validate_archive_to_dir(&dest, staging.path()).unwrap();
    {
        let conn =
            rusqlite::Connection::open(staging.path().join(backup::DATABASE_ENTRY_PATH)).unwrap();
        // `commands` is not referenced by any FTS trigger (unlike
        // `outcome`), so it can be dropped without tripping the
        // trigger check first.
        conn.execute("ALTER TABLE journal_entries DROP COLUMN commands", [])
            .unwrap();
    }
    rehash_staged_db(&mut manifest, staging.path());
    let bad = repack_archive(&dir, "no-column.tjbackup", &manifest, staging.path());
    let err = db.restore_backup(&bad).unwrap_err();
    assert!(
        err.to_string().contains("schema-shape")
            && err.to_string().contains("journal_entries.commands"),
        "got: {err}"
    );
    assert_fixture_intact(&dir, &db, &fx);
}

// ------------------------------------------------------------ M5: attachment cross-check
#[test]
fn restore_rejects_attachment_row_without_an_archive_entry() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    // Craft an archive that omits the attachment file but keeps
    // the database row (and its manifest count): checksums are
    // self-consistent, only the cross-check can catch it.
    let staging = tempfile::tempdir().unwrap();
    let mut manifest = backup::validate_archive_to_dir(&dest, staging.path()).unwrap();
    let attachments = db.attachments_for_journal_entry(&fx.entry_id).unwrap();
    let rel = attachments[0].relative_path.clone();
    std::fs::remove_file(staging.path().join("attachments").join(&rel)).unwrap();
    manifest.attachments.clear();
    let bad = repack_archive(&dir, "missing-file.tjbackup", &manifest, staging.path());
    let err = db.restore_backup(&bad).unwrap_err();
    assert!(
        err.to_string().contains("missing from the backup"),
        "got: {err}"
    );
    assert_fixture_intact(&dir, &db, &fx);
}

#[test]
fn restore_rejects_attachment_entry_without_a_database_row() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    // Craft an archive with an extra, correctly checksummed
    // attachment entry that no database row references.
    let staging = tempfile::tempdir().unwrap();
    let mut manifest = backup::validate_archive_to_dir(&dest, staging.path()).unwrap();
    let extra_bytes = b"unreferenced file contents";
    std::fs::write(
        staging.path().join("attachments").join("extra.txt"),
        extra_bytes,
    )
    .unwrap();
    manifest.attachments.push(backup::BackupFileEntry {
        path: "attachments/extra.txt".to_string(),
        size_bytes: extra_bytes.len() as u64,
        sha256: backup::sha256_of_reader(&extra_bytes[..]).unwrap(),
    });
    let bad = repack_archive(&dir, "extra-file.tjbackup", &manifest, staging.path());
    let err = db.restore_backup(&bad).unwrap_err();
    assert!(
        err.to_string().contains("no database row references"),
        "got: {err}"
    );
    assert_fixture_intact(&dir, &db, &fx);
}

// ------------------------------------------------------------ M9: preview compatibility
#[test]
fn inspect_backup_reports_newer_schema_as_incompatible() {
    let (dir, db) = open_test_db();
    let _fx = build_rich_db(&dir, &db);
    let dest = dir.path().join("backup.tjbackup");
    db.create_backup(&dest).unwrap();
    let staging = tempfile::tempdir().unwrap();
    let mut manifest = backup::validate_archive_to_dir(&dest, staging.path()).unwrap();
    {
        let conn =
            rusqlite::Connection::open(staging.path().join(backup::DATABASE_ENTRY_PATH)).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (999, '2026-12-06T00:00:00Z')",
            [],
        )
        .unwrap();
    }
    manifest.schema_version = 999;
    rehash_staged_db(&mut manifest, staging.path());
    let future = repack_archive(&dir, "future-schema.tjbackup", &manifest, staging.path());
    let info = Db::inspect_backup(&future).unwrap();
    assert!(
        !info.schema_compatible,
        "a newer-schema backup must inspect as incompatible"
    );
    assert!(info
        .compatibility_note
        .as_deref()
        .unwrap_or("")
        .contains("newer TechJournal"));
}

// ------------------------------------------------------------ M6: interrupted drain files
#[test]
fn interrupted_drain_files_survive_backup_and_do_not_resurrect_after_restore() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let qdir = dir.path().join("activity-queue");
    // A leftover drain file from an interrupted drain: two queued
    // commands not yet ingested. (The fixture already leaves one
    // undrained command in the live queue file.)
    let leftover = qdir.join("commands.drain-999-111.jsonl");
    {
        let mut f = std::fs::File::create(&leftover).unwrap();
        writeln!(
            f,
            "{}",
            queue_line(&queued(&uuid(9), "echo from leftover drain"))
        )
        .unwrap();
        writeln!(
            f,
            "{}",
            queue_line(&queued(&uuid(10), "echo second leftover"))
        )
        .unwrap();
    }
    let dest = dir.path().join("backup.tjbackup");
    let report = db.create_backup(&dest).unwrap();
    assert!(report.queue_included);
    // Post-backup state that the restore must replace, not merge:
    // another leftover file and a new entry.
    let post_leftover = qdir.join("commands.drain-999-222.jsonl");
    {
        let mut f = std::fs::File::create(&post_leftover).unwrap();
        writeln!(
            f,
            "{}",
            queue_line(&queued(&uuid(11), "echo post-backup leftover"))
        )
        .unwrap();
    }
    db.create_journal_entry_with_tags(
        &NewJournalEntry {
            device_id: None,
            title: "Created after the backup".to_string(),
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
            status: Some("published".to_string()),
            occurred_at: None,
        },
        &[],
    )
    .unwrap();

    db.restore_backup(&dest).unwrap();
    // The restore replaced the queue: no stale drain files remain.
    assert!(
        !leftover.exists() && !post_leftover.exists(),
        "stale drain files must be removed by the install"
    );
    assert!(
        std::fs::read_dir(&qdir).unwrap().flatten().all(|e| !e
            .file_name()
            .to_string_lossy()
            .starts_with("commands.drain-")),
        "no drain files may survive a restore"
    );
    // The post-backup entry is gone (replace, not merge).
    assert_eq!(db.list_journal_entries().unwrap().len(), 2);
    // Draining now ingests the leftover commands AND the live
    // queue command from the backup — but never the post-backup
    // leftover, whose file was removed before any drain could see
    // it.
    let drain = db.drain_command_queue(&queue_path(&dir)).unwrap();
    assert_eq!(drain.ingested, 3, "2 leftover + 1 queued, got: {drain:?}");
    let all = db
        .list_command_activity(&CommandFilters::default())
        .unwrap();
    assert!(all
        .iter()
        .any(|c| c.command_text == "echo from leftover drain"));
    assert!(all.iter().any(|c| c.command_text == "echo second leftover"));
    assert!(all.iter().any(|c| c.command_text == fx.queued_text));
    assert!(
        !all.iter()
            .any(|c| c.command_text == "echo post-backup leftover"),
        "a post-backup leftover must never reappear after restore"
    );
    // The fixture's own data is intact apart from the queue.
    assert!(db.get_journal_entry(&fx.entry_id).unwrap().is_some());
    assert!(db.get_journal_entry(&fx.entry2_id).unwrap().is_some());
}

// ------------------------------------------------------------ M7: corrupt live database
#[test]
fn restore_over_corrupt_live_database_needs_explicit_raw_recovery() {
    let (dir, db) = open_test_db();
    let fx = build_rich_db(&dir, &db);
    let good = dir.path().join("good.tjbackup");
    db.create_backup(&good).unwrap();
    let db_path = dir.path().join("database").join("techjournal.db");
    // Corrupt the live database without breaking its schema: flip
    // bytes in one data page near the end of the file, searching
    // backwards until a page is found whose corruption still lets
    // the database open (schema pages intact, so migrations run)
    // but makes any full read fail. Which pages hold schema data
    // depends on the file layout, so the search is empirical: a
    // page is accepted only when `Db::open` succeeds on it and
    // `VACUUM INTO` fails on it. Restoring the original bytes
    // between attempts keeps the file exact.
    drop(db);
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
            "{}{suffix}",
            db_path.display()
        )));
    }
    let original = std::fs::read(&db_path).unwrap();
    let page_size = 4096;
    let pages = original.len() / page_size;
    assert!(pages > 10, "fixture DB must span several pages");
    let mut corrupted = false;
    for p in (2..pages).rev() {
        let mut bytes = original.clone();
        let off = p * page_size;
        for b in &mut bytes[off..off + 64] {
            *b ^= 0xff;
        }
        std::fs::write(&db_path, &bytes).unwrap();
        // Trial 1: does the database still open?
        let open_ok = match Db::open(&db_path) {
            Ok(trial) => {
                drop(trial);
                true
            }
            Err(_) => false,
        };
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
                "{}{suffix}",
                db_path.display()
            )));
        }
        if !open_ok {
            std::fs::write(&db_path, &original).unwrap();
            continue;
        }
        // Trial 2: does a full read fail?
        let vacuum_fails = {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let tmp = dir.path().join("vacuum-probe.db");
            let r = conn.execute("VACUUM INTO ?1", [&tmp.to_string_lossy().into_owned()]);
            let _ = std::fs::remove_file(&tmp);
            r.is_err()
        };
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
                "{}{suffix}",
                db_path.display()
            )));
        }
        if vacuum_fails {
            corrupted = true;
            break;
        }
        std::fs::write(&db_path, &original).unwrap();
    }
    assert!(
        corrupted,
        "no corruptible data page found in the fixture database"
    );
    let db = Db::open(&db_path).unwrap();
    // A normal backup of the corrupt database fails (VACUUM INTO
    // cannot read the truncated pages).
    let dest = dir.path().join("corrupt-backup.tjbackup");
    assert!(db.create_backup(&dest).is_err());
    // So a plain restore refuses, with the current data untouched,
    // and no raw recovery copy is made without confirmation.
    let err = db.restore_backup(&good).unwrap_err();
    assert!(err.to_string().contains("safety backup"), "got: {err}");
    let backups_dir = dir.path().join("backups");
    assert!(
        !backups_dir.is_dir()
            || std::fs::read_dir(&backups_dir)
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().starts_with("raw-recovery-")),
        "no raw recovery copy without explicit confirmation"
    );
    // With explicit confirmation, the raw copy is preserved and
    // the restore proceeds.
    let report = db.restore_backup_with_options(&good, true).unwrap();
    let raw = report
        .raw_recovery_path
        .clone()
        .expect("raw recovery path must be set");
    let raw_path = std::path::PathBuf::from(&raw);
    assert!(raw_path.is_dir());
    assert!(raw_path.join("RECOVERY-README.txt").is_file());
    assert!(raw_path.join("techjournal.db").is_file());
    assert!(raw_path.join("attachments").is_dir());
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("raw, unvalidated")),
        "warnings must explain the raw copy, got: {:?}",
        report.warnings
    );
    // The restored data is intact, and the raw copy is still there
    // afterwards — it is never deleted automatically.
    assert_fixture_intact(&dir, &db, &fx);
    assert!(
        raw_path.exists(),
        "raw recovery copy must survive a successful restore"
    );
}

// ------------------------------------------------------------ M8: concurrent writes during backup
#[test]
fn concurrent_writes_during_backup_produce_a_consistent_snapshot() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let (dir, db) = open_test_db();
    let _fx = build_rich_db(&dir, &db);
    let db_path = dir.path().join("database").join("techjournal.db");
    let stop = Arc::new(AtomicBool::new(false));

    // Writer thread: its own connection, inserting entries while
    // backups run — the app's connection lock cannot serialise
    // this writer, so the snapshot must be consistent anyway.
    let writer_path = db_path.clone();
    let stop_w = Arc::clone(&stop);
    let writer = std::thread::spawn(move || {
        let wdb = Db::open(&writer_path).unwrap();
        let mut n = 0;
        while !stop_w.load(Ordering::Relaxed) {
            n += 1;
            let _ = wdb.create_journal_entry_with_tags(
                &NewJournalEntry {
                    device_id: None,
                    title: format!("Concurrent entry {n}"),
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
                    status: Some("published".to_string()),
                    occurred_at: None,
                },
                &[],
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        n
    });
    // Hook-append thread: complete JSON lines appended to the live
    // queue file, one write per line, while backups run.
    let queue = queue_path(&dir);
    let stop_q = Arc::clone(&stop);
    let appender = std::thread::spawn(move || {
        let mut n = 0;
        while !stop_q.load(Ordering::Relaxed) {
            n += 1;
            let q = QueuedCommand {
                id: format!("00000000-0000-4000-8000-{n:012}"),
                ..queued(&uuid(1), &format!("echo concurrent {n}"))
            };
            let line = format!("{}\n", queue_line(&q));
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(&queue)
            {
                use std::io::Write as _;
                let _ = f.write_all(line.as_bytes());
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        n
    });

    let mut backups = Vec::new();
    for i in 0..4 {
        let dest = dir.path().join(format!("concurrent-{i}.tjbackup"));
        db.create_backup(&dest).unwrap();
        backups.push(dest);
    }
    stop.store(true, Ordering::Relaxed);
    let written = writer.join().unwrap();
    let appended = appender.join().unwrap();
    assert!(written > 0, "writer thread must have inserted rows");
    assert!(appended > 0, "appender thread must have appended lines");

    // Every backup restores into a fresh database that is
    // internally consistent: integrity + foreign keys pass and the
    // row counts match that backup's own manifest exactly — no
    // mixture of incompatible states.
    for dest in &backups {
        let (_dir2, db2) = open_test_db();
        db2.restore_backup(dest).unwrap();
        let info = Db::inspect_backup(dest).unwrap();
        let staging = tempfile::tempdir().unwrap();
        let manifest = backup::validate_archive_to_dir(dest, staging.path()).unwrap();
        let (schema, counts) =
            backup::check_database_file(&staging.path().join(backup::DATABASE_ENTRY_PATH)).unwrap();
        assert_eq!(schema, info.schema_version);
        assert_eq!(counts, manifest.record_counts);
        assert_eq!(counts, info.record_counts);
        // The backed-up queue, when present, contains only
        // complete, parseable JSON lines — no torn final line from
        // a hook append landing mid-copy.
        if manifest.queue.is_some() {
            let bytes = std::fs::read(staging.path().join(backup::QUEUE_ENTRY_PATH)).unwrap();
            assert!(!bytes.is_empty());
            for line in bytes.split(|&b| b == b'\n') {
                if line.iter().all(|b| b.is_ascii_whitespace()) {
                    continue;
                }
                let parsed: std::result::Result<QueuedCommand, _> = serde_json::from_slice(line);
                assert!(
                    parsed.is_ok(),
                    "torn or invalid queue line in backup {}: {:?}",
                    dest.display(),
                    String::from_utf8_lossy(line)
                );
            }
        }
    }
}
