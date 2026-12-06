//! Milestone 2: migration 0002, filtered journal list, entry detail,
//! tag linking/replacement, attachment copy flow, validation, and the
//! session link. All against real SQLite files — no mocks.

mod common;

use common::open_test_db;
use rusqlite::Connection;
use tech_journal::db::{Db, CURRENT_SCHEMA_VERSION};
use tech_journal::models::{
    EntryFilters, NewDevice, NewExperimentSession, NewJournalEntry, UpdateJournalEntry,
};

const MIGRATION_0001: &str = include_str!("../migrations/0001_initial.sql");

fn device(nickname: &str, platform: &str) -> NewDevice {
    NewDevice {
        nickname: nickname.to_string(),
        platform: platform.to_string(),
        os_version: Some("macOS 26".to_string()),
        hardware_info: None,
        device_identifier: None,
        raw_identifier: None,
        first_observed_at: None,
        last_observed_at: None,
        status: None,
    }
}

fn entry(title: &str, entry_type: &str) -> NewJournalEntry {
    NewJournalEntry {
        device_id: None,
        title: title.to_string(),
        entry_type: entry_type.to_string(),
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
    }
}

// ------------------------------------------------------- migration 0002
#[test]
fn fresh_db_is_current_schema_version() {
    let (_dir, db) = open_test_db();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 10);
}

#[test]
fn migration_0002_applies_to_a_0001_database_and_keeps_old_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("database").join("techjournal.db");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Build a 0001-only database by hand, with one pre-migration entry.
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO journal_entries (id, title, entry_type, description, source, status, occurred_at, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000001', 'Old entry', 'troubleshooting', 'iCloud junction notes', 'manual', 'published', '2026-11-15T14:30:00Z', '2026-11-15T14:30:00Z', '2026-11-15T14:30:00Z')",
            [],
        )
        .unwrap();
    }
    // Opening through Db must migrate 1 -> 2, idempotently.
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), 10);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 10);

    // The old row survives, with the new columns NULL.
    let old = db
        .get_journal_entry("00000000-0000-0000-0000-000000000001")
        .unwrap()
        .unwrap();
    assert_eq!(old.title, "Old entry");
    assert!(old.commands.is_none());
    assert!(old.file_paths.is_none());
    assert!(old.session_id.is_none());
    assert!(old.recovery_instructions.is_none());
    // And its FTS index still works after the migration.
    assert_eq!(db.search_journal_entries("junction").unwrap().len(), 1);

    // New-column writes work on the migrated database.
    let mut e = entry("With commands", "system_change");
    e.commands = Some("echo hello".to_string());
    e.file_paths = Some(vec!["/tmp/a.txt".to_string()]);
    let created = db.create_journal_entry(&e).unwrap();
    assert_eq!(created.commands.as_deref(), Some("echo hello"));
    assert_eq!(created.file_paths, Some(vec!["/tmp/a.txt".to_string()]));
}

// ------------------------------------------------------- filtered list
#[test]
fn filtered_list_covers_device_type_status_tag_date_and_search() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook", "macos")).unwrap();
    let win = db.create_device(&device("Desktop", "windows")).unwrap();
    let session = db
        .create_experiment_session(&NewExperimentSession {
            device_id: Some(mac.id.clone()),
            title: "Session".to_string(),
            objective: None,
            description: None,
            status: None,
            started_at: None,
            completed_at: None,
            outcome: None,
        })
        .unwrap();

    let mut a = entry("Fix iCloud junction", "troubleshooting");
    a.device_id = Some(mac.id.clone());
    a.description = Some("iCloud Photos moved to D:".to_string());
    a.status = Some("published".to_string());
    a.occurred_at = Some("2026-11-15T14:30:00Z".to_string());
    a.session_id = Some(session.id.clone());
    let a = db
        .create_journal_entry_with_tags(&a, &["icloud".to_string(), "storage".to_string()])
        .unwrap();

    let mut b = entry("Discover Raycast", "software_discovery");
    b.device_id = Some(win.id.clone());
    b.status = Some("draft".to_string());
    b.occurred_at = Some("2026-11-20T10:00:00Z".to_string());
    let b = db.create_journal_entry(&b).unwrap();

    let mut c = entry("Note about DNS", "general_note");
    c.status = Some("published".to_string());
    c.occurred_at = Some("2026-12-01T09:00:00Z".to_string());
    db.create_journal_entry(&c).unwrap();

    let none = EntryFilters::default();
    assert_eq!(db.list_journal_entries_filtered(&none).unwrap().len(), 3);

    // Newest first.
    let rows = db.list_journal_entries_filtered(&none).unwrap();
    assert_eq!(rows[0].title, "Note about DNS");

    let by_device = db
        .list_journal_entries_filtered(&EntryFilters {
            device_id: Some(mac.id.clone()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_device.len(), 1);
    assert_eq!(by_device[0].id, a.id);

    let by_type = db
        .list_journal_entries_filtered(&EntryFilters {
            entry_type: Some("software_discovery".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_type.len(), 1);
    assert_eq!(by_type[0].id, b.id);

    let by_status = db
        .list_journal_entries_filtered(&EntryFilters {
            status: Some("draft".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_status.len(), 1);
    assert_eq!(by_status[0].id, b.id);

    let by_tag = db
        .list_journal_entries_filtered(&EntryFilters {
            tag: Some("ICLOUD".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_tag.len(), 1, "tag filter is case-insensitive");
    assert_eq!(by_tag[0].id, a.id);

    let by_date = db
        .list_journal_entries_filtered(&EntryFilters {
            date_from: Some("2026-11-16T00:00:00Z".to_string()),
            date_to: Some("2026-11-30T23:59:59Z".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_date.len(), 1);
    assert_eq!(by_date[0].id, b.id);

    let by_query = db
        .list_journal_entries_filtered(&EntryFilters {
            query: Some("iCloud junction".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_query.len(), 1);
    assert_eq!(by_query[0].id, a.id);

    // Combined filters AND together.
    let combined = db
        .list_journal_entries_filtered(&EntryFilters {
            device_id: Some(mac.id.clone()),
            status: Some("draft".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert!(combined.is_empty());
    // Empty query string means no FTS filter.
    let empty_q = db
        .list_journal_entries_filtered(&EntryFilters {
            query: Some("   ".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(empty_q.len(), 3);
}

// ------------------------------------------------------- validation
#[test]
fn entry_validation_rejects_empty_title_bad_type_bad_status() {
    let (_dir, db) = open_test_db();
    let mut bad = entry("   ", "general_note");
    assert!(db.create_journal_entry(&bad).is_err());

    bad = entry("Ok", "note");
    assert!(
        db.create_journal_entry(&bad).is_err(),
        "free-form 'note' is no longer valid"
    );

    bad = entry("Ok", "general_note");
    bad.status = Some("weird".to_string());
    assert!(db.create_journal_entry(&bad).is_err());

    let ok = db
        .create_journal_entry(&entry("Ok", "general_note"))
        .unwrap();
    let err = db
        .update_journal_entry(
            &ok.id,
            &UpdateJournalEntry {
                entry_type: Some("note".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(err.to_string().contains("invalid entry_type"), "{err}");
    // The failed update changed nothing.
    assert_eq!(
        db.get_journal_entry(&ok.id).unwrap().unwrap().entry_type,
        "general_note"
    );
}

// ------------------------------------------------------- CRUD + detail
#[test]
fn create_update_archive_delete_entry_round_trip() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook", "macos")).unwrap();
    let session = db
        .create_experiment_session(&NewExperimentSession {
            device_id: Some(mac.id.clone()),
            title: "Junction experiment".to_string(),
            objective: None,
            description: None,
            status: None,
            started_at: None,
            completed_at: None,
            outcome: None,
        })
        .unwrap();

    let mut input = entry("Move photos", "troubleshooting");
    input.device_id = Some(mac.id.clone());
    input.reason = Some("C: is full".to_string());
    input.commands = Some("mklink /J X Y".to_string());
    input.file_paths = Some(vec!["C:\\Photos".to_string()]);
    input.session_id = Some(session.id.clone());
    let created = db
        .create_journal_entry_with_tags(&input, &["icloud".to_string()])
        .unwrap();
    assert_eq!(created.status, "draft");
    assert_eq!(created.session_id.as_deref(), Some(session.id.as_str()));
    assert!(uuid::Uuid::parse_str(&created.id).is_ok());

    // Detail resolves tags + session.
    let detail = db.get_journal_entry_detail(&created.id).unwrap().unwrap();
    assert_eq!(detail.tags.len(), 1);
    assert_eq!(detail.tags[0].name, "icloud");
    assert_eq!(detail.session.as_ref().unwrap().id, session.id);
    assert!(detail.attachments.is_empty());
    assert!(detail.related.is_empty());

    // Update: change the title, replace tags, clear the session link.
    let updated = db
        .update_journal_entry_with_tags(
            &created.id,
            &UpdateJournalEntry {
                title: Some("Move photos to D:".to_string()),
                commands: Some("mklink /J \"%USERPROFILE%\\Pictures\" \"D:\\Photos\"".to_string()),
                clear_session_id: true,
                ..Default::default()
            },
            Some(&["icloud".to_string(), "windows".to_string()]),
        )
        .unwrap();
    assert_eq!(updated.title, "Move photos to D:");
    assert_eq!(updated.id, created.id, "update never regenerates the id");
    assert!(
        updated.session_id.is_none(),
        "clear flag nulled the session link"
    );
    assert_eq!(
        updated.device_id.as_deref(),
        Some(mac.id.as_str()),
        "untouched fields preserved"
    );
    let tags = db.tags_for_journal_entry(&created.id).unwrap();
    assert_eq!(tags.len(), 2);
    assert_eq!(tags[0].name, "icloud");
    assert_eq!(tags[1].name, "windows");

    // Update with tags=None leaves tags alone.
    db.update_journal_entry_with_tags(
        &created.id,
        &UpdateJournalEntry {
            status: Some("published".to_string()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(db.tags_for_journal_entry(&created.id).unwrap().len(), 2);

    // Archive, then delete.
    let archived = db
        .update_journal_entry(
            &created.id,
            &UpdateJournalEntry {
                status: Some("archived".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(archived.status, "archived");
    assert!(db.delete_journal_entry(&created.id).unwrap());
    assert!(db.get_journal_entry(&created.id).unwrap().is_none());
    assert!(db.get_journal_entry_detail(&created.id).unwrap().is_none());
    // Tag links are gone with the entry (CASCADE); the tags themselves live on.
    assert_eq!(db.list_tags().unwrap().len(), 2);
}

#[test]
fn detail_resolves_related_entries_in_both_directions() {
    let (_dir, db) = open_test_db();
    let a = db
        .create_journal_entry(&entry("Main", "troubleshooting"))
        .unwrap();
    let b = db
        .create_journal_entry(&entry("Follow-up", "general_note"))
        .unwrap();
    db.create_entry_relationship(&tech_journal::models::NewEntryRelationship {
        from_entry_id: b.id.clone(),
        to_entry_id: a.id.clone(),
        relationship_type: "explains".to_string(),
    })
    .unwrap();
    let detail_a = db.get_journal_entry_detail(&a.id).unwrap().unwrap();
    assert_eq!(detail_a.related.len(), 1);
    assert_eq!(detail_a.related[0].entry_id, b.id);
    assert_eq!(detail_a.related[0].direction, "to");
    assert_eq!(detail_a.related[0].relationship_type, "explains");
    let detail_b = db.get_journal_entry_detail(&b.id).unwrap().unwrap();
    assert_eq!(detail_b.related[0].direction, "from");
}

#[test]
fn clear_device_link_via_flag_and_entry_counts() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook", "macos")).unwrap();
    let mut input = entry("On the Mac", "system_change");
    input.device_id = Some(mac.id.clone());
    let e = db.create_journal_entry(&input).unwrap();
    let counts = db.device_entry_counts().unwrap();
    assert_eq!(counts.len(), 1);
    assert_eq!(counts[0].device_id, mac.id);
    assert_eq!(counts[0].entry_count, 1);

    let cleared = db
        .update_journal_entry(
            &e.id,
            &UpdateJournalEntry {
                clear_device_id: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(cleared.device_id.is_none());
    assert!(db.device_entry_counts().unwrap().is_empty());

    // Device lookup by identifier (register_current_device idempotency).
    let found = db.get_device_by_identifier("nope").unwrap();
    assert!(found.is_none());
}

// ------------------------------------------------------- attachments
#[test]
fn attachment_copy_flow_copies_file_and_records_real_sha256() {
    let (dir, db) = open_test_db();
    let entry = db
        .create_journal_entry(&entry("With screenshot", "troubleshooting"))
        .unwrap();
    let source = dir.path().join("screenshot.png");
    // sha256("abc") — a known constant, so the test proves the hash is
    // genuinely computed, not a placeholder.
    std::fs::write(&source, b"abc").unwrap();
    let attachments_dir = dir.path().join("attachments");

    let attachment = db
        .add_attachment_for_entry(&entry.id, &source, &attachments_dir)
        .unwrap();
    assert_eq!(attachment.original_filename, "screenshot.png");
    assert_eq!(attachment.size_bytes, Some(3));
    assert_eq!(
        attachment.sha256.as_deref(),
        Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    assert_eq!(attachment.mime_type.as_deref(), Some("image/png"));
    let copied = attachments_dir.join(&attachment.relative_path);
    assert!(copied.is_file(), "copied file must exist on disk");
    assert_eq!(std::fs::read(&copied).unwrap(), b"abc");
    // The original is untouched.
    assert_eq!(std::fs::read(&source).unwrap(), b"abc");

    let listed = db.attachments_for_journal_entry(&entry.id).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, attachment.id);
    // Detail includes the attachment.
    let detail = db.get_journal_entry_detail(&entry.id).unwrap().unwrap();
    assert_eq!(detail.attachments.len(), 1);

    // A second attach of a different file gets a different stored name.
    let source2 = dir.path().join("notes.txt");
    std::fs::write(&source2, b"hello").unwrap();
    let att2 = db
        .add_attachment_for_entry(&entry.id, &source2, &attachments_dir)
        .unwrap();
    assert_ne!(att2.relative_path, attachment.relative_path);
    assert_eq!(
        db.attachments_for_journal_entry(&entry.id).unwrap().len(),
        2
    );
}

#[test]
fn attachment_for_missing_entry_or_missing_file_fails_cleanly() {
    let (dir, db) = open_test_db();
    let attachments_dir = dir.path().join("attachments");
    let missing = dir.path().join("nope.png");
    let err = db
        .add_attachment_for_entry(
            "00000000-0000-0000-0000-000000000000",
            &missing,
            &attachments_dir,
        )
        .unwrap_err();
    assert!(err.to_string().contains("not found"), "{err}");
    let entry = db
        .create_journal_entry(&entry("E", "general_note"))
        .unwrap();
    assert!(db
        .add_attachment_for_entry(&entry.id, &missing, &attachments_dir)
        .is_err());
    // No orphaned file was left behind.
    assert!(!attachments_dir.exists() || std::fs::read_dir(&attachments_dir).unwrap().count() == 0);
}

// ------------------------------------------------------- sessions + tags
#[test]
fn sessions_list_and_tags_list() {
    let (_dir, db) = open_test_db();
    assert!(db.list_experiment_sessions().unwrap().is_empty());
    assert!(db.list_tags().unwrap().is_empty());
    db.create_experiment_session(&NewExperimentSession {
        device_id: None,
        title: "S1".to_string(),
        objective: None,
        description: None,
        status: None,
        started_at: Some("2026-12-01T00:00:00Z".to_string()),
        completed_at: None,
        outcome: None,
    })
    .unwrap();
    db.create_experiment_session(&NewExperimentSession {
        device_id: None,
        title: "S2".to_string(),
        objective: None,
        description: None,
        status: Some("successful".to_string()),
        started_at: Some("2026-12-02T00:00:00Z".to_string()),
        completed_at: None,
        outcome: None,
    })
    .unwrap();
    let sessions = db.list_experiment_sessions().unwrap();
    assert_eq!(sessions.len(), 2);
    // Sessions milestone ordering: in-progress first, then most
    // recently updated — so S1 (in progress, started earlier) comes
    // before S2 (closed, started later).
    assert_eq!(sessions[0].title, "S1", "in-progress first");
    assert_eq!(sessions[1].title, "S2");
    db.get_or_create_tag("icloud").unwrap();
    db.get_or_create_tag("Windows").unwrap();
    let tags = db.list_tags().unwrap();
    assert_eq!(tags.len(), 2);
    // ORDER BY name uses the column's NOCASE collation: "icloud" < "windows".
    assert_eq!(tags[0].name, "icloud");
    assert_eq!(tags[1].name, "Windows");
}

// ------------------------------------------------------- persistence
#[test]
fn data_survives_reopening_the_same_database_file() {
    let (dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook", "macos")).unwrap();
    let mut input = entry("Persistent entry", "configuration");
    input.device_id = Some(mac.id.clone());
    input.commands = Some("defaults write x y".to_string());
    input.file_paths = Some(vec!["~/Library/Preferences/x.plist".to_string()]);
    let created = db
        .create_journal_entry_with_tags(&input, &["macos".to_string()])
        .unwrap();
    let path = dir.path().join("database").join("techjournal.db");
    drop(db);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 10);
    let again = db2.get_journal_entry_detail(&created.id).unwrap().unwrap();
    assert_eq!(again.entry.title, "Persistent entry");
    assert_eq!(again.entry.commands.as_deref(), Some("defaults write x y"));
    assert_eq!(
        again.entry.file_paths,
        Some(vec!["~/Library/Preferences/x.plist".to_string()])
    );
    assert_eq!(again.tags.len(), 1);
    assert_eq!(again.tags[0].name, "macos");
    assert_eq!(db2.list_devices().unwrap().len(), 1);
    // And migrations on reopen are a no-op.
    let db3 = Db::open(&path).unwrap();
    assert_eq!(db3.schema_version().unwrap(), 10);
}
