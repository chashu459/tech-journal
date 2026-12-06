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
