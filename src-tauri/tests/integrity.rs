//! Integrity guarantees: foreign keys, JSON validation, uniqueness,
//! relationship rules, and the attachment junction tables.

mod common;

use common::open_test_db;
use rusqlite::{params, Connection};
use tech_journal::db::Db;
use tech_journal::models::{
    NewAttachment, NewChangeRecord, NewDevice, NewEntryRelationship, NewJournalEntry,
    NewKnowledgeItem,
};

fn device() -> NewDevice {
    NewDevice {
        nickname: "Test PC".to_string(),
        platform: "windows".to_string(),
        os_version: None,
        hardware_info: None,
        device_identifier: None,
        raw_identifier: None,
        first_observed_at: None,
        last_observed_at: None,
        status: None,
    }
}

#[test]
fn journal_entry_with_unknown_device_is_rejected_with_readable_error() {
    // The Db layer pre-validates FK ids (BACKEND M1), so a bogus
    // device is a readable `InvalidInput`, not a raw SQLite
    // FOREIGN KEY failure. The constraint itself is still enforced
    // at the SQL level — see the raw-SQL checks in this file — this
    // test covers the public-API error shape.
    let (_dir, db) = open_test_db();
    let err = db
        .create_journal_entry(&NewJournalEntry {
            device_id: Some("00000000-0000-0000-0000-000000000000".to_string()),
            title: "Orphan".to_string(),
            entry_type: "general_note".to_string(),
            commands: None,
            file_paths: None,
            session_id: None,
            description: None,
            reason: None,
            procedure: None,
            outcome: None,
            source: None,
            status: None,
            occurred_at: None,

            recovery_instructions: None,
        })
        .unwrap_err();
    assert!(
        matches!(err, tech_journal::db::DbError::InvalidInput(_)),
        "unexpected error: {err}"
    );
    assert_eq!(
        err.to_string(),
        "invalid input: unknown device '00000000-0000-0000-0000-000000000000'"
    );
    assert!(db.list_journal_entries().unwrap().is_empty());
}

#[test]
fn foreign_key_enforced_for_change_record_links() {
    let (_dir, db) = open_test_db();
    let err = db
        .create_change_record(&NewChangeRecord {
            device_id: None,
            session_id: Some("00000000-0000-0000-0000-000000000000".to_string()),
            journal_entry_id: None,
            target: "x".to_string(),
            action: "y".to_string(),
            outcome: "attempted".to_string(),
            disposition: None,
            command: None,
            before_state: None,
            after_state: None,
            undo_instructions: None,
            occurred_at: None,
        })
        .unwrap_err();
    assert!(
        err.to_string().contains("FOREIGN KEY"),
        "unexpected error: {err}"
    );
}

#[test]
fn invalid_json_in_configuration_value_is_rejected_by_check_constraint() {
    let (dir, db) = open_test_db();
    let device = db.create_device(&device()).unwrap();
    drop(db); // release the lock so a second connection can write
    let path = dir.path().join("database").join("techjournal.db");
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let err = conn
        .execute(
            "INSERT INTO configurations
             (id, device_id, name, value, created_at, updated_at)
             VALUES (?1, ?2, 'bad config', '{not valid json', '2026-12-04T00:00:00Z', '2026-12-04T00:00:00Z')",
            params![uuid::Uuid::new_v4().to_string(), device.id],
        )
        .unwrap_err();
    assert!(err.to_string().contains("CHECK"), "unexpected error: {err}");

    // And invalid JSON in hardware_info is rejected the same way.
    let err = conn
        .execute(
            "INSERT INTO devices
             (id, nickname, platform, hardware_info, created_at, updated_at)
             VALUES (?1, 'bad', 'macos', '[1,2', '2026-12-04T00:00:00Z', '2026-12-04T00:00:00Z')",
            params![uuid::Uuid::new_v4().to_string()],
        )
        .unwrap_err();
    assert!(err.to_string().contains("CHECK"), "unexpected error: {err}");
}

#[test]
fn tag_names_are_case_insensitively_unique() {
    let (_dir, db) = open_test_db();
    let a = db.get_or_create_tag("iCloud").unwrap();
    let b = db.get_or_create_tag("icloud").unwrap();
    assert_eq!(a.id, b.id, "same tag, different case");
    let c = db.get_or_create_tag("ICLOUD").unwrap();
    assert_eq!(a.id, c.id);
}

#[test]
fn entry_relationship_cannot_point_at_itself() {
    let (_dir, db) = open_test_db();
    let entry = db
        .create_journal_entry(&NewJournalEntry {
            device_id: None,
            title: "Self".to_string(),
            entry_type: "general_note".to_string(),
            commands: None,
            file_paths: None,
            session_id: None,
            description: None,
            reason: None,
            procedure: None,
            outcome: None,
            source: None,
            status: None,
            occurred_at: None,

            recovery_instructions: None,
        })
        .unwrap();
    let err = db
        .create_entry_relationship(&NewEntryRelationship {
            from_entry_id: entry.id.clone(),
            to_entry_id: entry.id.clone(),
            relationship_type: "relates_to".to_string(),
        })
        .unwrap_err();
    assert!(err.to_string().contains("CHECK"), "unexpected error: {err}");
}

#[test]
fn entry_relationship_type_is_constrained() {
    let (_dir, db) = open_test_db();
    let mk = |title: &str| {
        db.create_journal_entry(&NewJournalEntry {
            device_id: None,
            title: title.to_string(),
            entry_type: "general_note".to_string(),
            commands: None,
            file_paths: None,
            session_id: None,
            description: None,
            reason: None,
            procedure: None,
            outcome: None,
            source: None,
            status: None,
            occurred_at: None,

            recovery_instructions: None,
        })
        .unwrap()
    };
    let a = mk("A");
    let b = mk("B");
    let err = db
        .create_entry_relationship(&NewEntryRelationship {
            from_entry_id: a.id,
            to_entry_id: b.id,
            relationship_type: "likes".to_string(),
        })
        .unwrap_err();
    assert!(err.to_string().contains("CHECK"), "unexpected error: {err}");
}

#[test]
fn attachment_junction_tables_link_and_cascade() {
    let (dir, db) = open_test_db();
    // A real file on disk under attachments/, metadata in the DB.
    let attachments_dir = dir.path().join("attachments");
    std::fs::create_dir_all(&attachments_dir).unwrap();
    let file_path = attachments_dir.join("screenshot.png");
    std::fs::write(&file_path, b"fake png bytes").unwrap();

    let entry = db
        .create_journal_entry(&NewJournalEntry {
            device_id: None,
            title: "With screenshot".to_string(),
            entry_type: "general_note".to_string(),
            commands: None,
            file_paths: None,
            session_id: None,
            description: None,
            reason: None,
            procedure: None,
            outcome: None,
            source: None,
            status: None,
            occurred_at: None,

            recovery_instructions: None,
        })
        .unwrap();
    let attachment = db
        .create_attachment(&NewAttachment {
            original_filename: "screenshot.png".to_string(),
            relative_path: "screenshot.png".to_string(),
            mime_type: Some("image/png".to_string()),
            size_bytes: Some(14),
            sha256: None,
        })
        .unwrap();
    db.link_attachment_to_journal_entry(&entry.id, &attachment.id)
        .unwrap();
    let linked = db.attachments_for_journal_entry(&entry.id).unwrap();
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].relative_path, "screenshot.png");
    assert!(
        !linked[0].relative_path.starts_with('/'),
        "relative path only"
    );

    // Linking to a nonexistent entry must fail on the foreign key. (The
    // link helpers use INSERT OR IGNORE, which would swallow the violation,
    // so verify the constraint directly at the SQL level.)
    drop(db); // release the lock so a second connection can write
    let path = dir.path().join("database").join("techjournal.db");
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let err = conn
        .execute(
            "INSERT INTO journal_entry_attachments (journal_entry_id, attachment_id) VALUES (?1, ?2)",
            params!["00000000-0000-0000-0000-000000000000", attachment.id],
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("FOREIGN KEY"),
        "unexpected error: {err}"
    );

    // Reopen the Db to check the cascade below.
    let db = Db::open(&path).unwrap();

    // Deleting the entry removes the link row (CASCADE) but keeps the
    // attachment row itself; the file on disk is untouched by the DB.
    db.delete_journal_entry(&entry.id).unwrap();
    assert!(db
        .attachments_for_journal_entry(&entry.id)
        .unwrap()
        .is_empty());
    assert!(file_path.exists());
}

#[test]
fn attachment_relative_path_is_unique() {
    let (_dir, db) = open_test_db();
    let mk = || NewAttachment {
        original_filename: "a.txt".to_string(),
        relative_path: "notes/a.txt".to_string(),
        mime_type: Some("text/plain".to_string()),
        size_bytes: None,
        sha256: None,
    };
    db.create_attachment(&mk()).unwrap();
    assert!(db.create_attachment(&mk()).is_err());
}

#[test]
fn software_can_be_reinstalled_same_version_as_separate_history_rows() {
    let (_dir, db) = open_test_db();
    let device = db.create_device(&device()).unwrap();
    let software = db
        .create_software(&tech_journal::models::NewSoftware {
            name: "Widget".to_string(),
            description: None,
            purpose: None,
            official_website: None,
            why_useful: None,
        })
        .unwrap();
    let first = db
        .create_installation(&tech_journal::models::NewSoftwareInstallation {
            software_id: software.id.clone(),
            device_id: device.id.clone(),
            version: Some("1.0".to_string()),
            status: Some("uninstalled".to_string()),
            installed_at: Some("2026-01-01T00:00:00Z".to_string()),
            removed_at: Some("2026-02-01T00:00:00Z".to_string()),
            last_verified_at: None,
        })
        .unwrap();
    // Reinstall of the same version: must be allowed as its own row.
    let second = db
        .create_installation(&tech_journal::models::NewSoftwareInstallation {
            software_id: software.id.clone(),
            device_id: device.id.clone(),
            version: Some("1.0".to_string()),
            status: Some("installed".to_string()),
            installed_at: Some("2026-03-01T00:00:00Z".to_string()),
            removed_at: None,
            last_verified_at: None,
        })
        .unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(
        db.list_installations_for_device(&device.id).unwrap().len(),
        2
    );

    // Deleting the device cascades its installations away.
    db.delete_device(&device.id).unwrap();
    assert!(db
        .list_installations_for_device(&device.id)
        .unwrap()
        .is_empty());
    // ...but the software itself survives.
    assert!(db.get_software(&software.id).unwrap().is_some());
}

#[test]
fn knowledge_item_platform_is_constrained_but_optional() {
    let (_dir, db) = open_test_db();
    let ok = db
        .create_knowledge_item(&NewKnowledgeItem {
            kind: "note".to_string(),
            title: "General".to_string(),
            content: "Platform-free knowledge.".to_string(),
            platform: None,
            source_url: None,
        })
        .unwrap();
    assert!(ok.platform.is_none());
    let err = db
        .create_knowledge_item(&NewKnowledgeItem {
            kind: "note".to_string(),
            title: "Bad platform".to_string(),
            content: "x".to_string(),
            platform: Some("linux".to_string()),
            source_url: None,
        })
        .unwrap_err();
    assert!(err.to_string().contains("CHECK"), "unexpected error: {err}");
}
