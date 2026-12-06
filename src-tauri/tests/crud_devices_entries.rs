//! CRUD for devices and journal entries, including the ON DELETE SET NULL
//! behaviour that protects historical entries when a device is deleted.

mod common;

use common::open_test_db;
use tech_journal::models::{NewDevice, NewJournalEntry, UpdateDevice, UpdateJournalEntry};

fn device(nickname: &str, platform: &str) -> NewDevice {
    NewDevice {
        nickname: nickname.to_string(),
        platform: platform.to_string(),
        os_version: Some("macOS 26".to_string()),
        hardware_info: Some(serde_json::json!({"model": "MacBook Pro 14"})),
        device_identifier: None,
        raw_identifier: None,
        first_observed_at: None,
        last_observed_at: None,
        status: None,
    }
}

#[test]
fn device_crud_round_trip() {
    let (_dir, db) = open_test_db();
    let created = db.create_device(&device("MacBook", "macos")).unwrap();
    assert_eq!(created.status, "active"); // default applied
    assert_eq!(created.platform, "macos");
    assert!(uuid::Uuid::parse_str(&created.id).is_ok());
    assert!(!created.created_at.is_empty());
    assert_eq!(created.created_at, created.updated_at);

    let fetched = db.get_device(&created.id).unwrap().expect("device exists");
    assert_eq!(fetched.nickname, "MacBook");
    assert_eq!(
        fetched.hardware_info,
        Some(serde_json::json!({"model": "MacBook Pro 14"}))
    );

    let updated = db
        .update_device(
            &created.id,
            &UpdateDevice {
                nickname: Some("MacBook Pro".to_string()),
                status: Some("retired".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.nickname, "MacBook Pro");
    assert_eq!(updated.status, "retired");
    assert_eq!(updated.platform, "macos"); // untouched fields preserved

    assert_eq!(db.list_devices().unwrap().len(), 1);
    assert!(db.delete_device(&created.id).unwrap());
    assert!(db.get_device(&created.id).unwrap().is_none());
    assert!(!db.delete_device(&created.id).unwrap());
}

#[test]
fn device_platform_check_constraint_rejects_bad_value() {
    let (_dir, db) = open_test_db();
    let err = db.create_device(&device("Weird", "linux")).unwrap_err();
    assert!(err.to_string().contains("CHECK"), "unexpected error: {err}");
}

#[test]
fn device_identifier_is_unique() {
    let (_dir, db) = open_test_db();
    let mut a = device("A", "macos");
    a.device_identifier = Some("serial-1".to_string());
    db.create_device(&a).unwrap();
    let mut b = device("B", "macos");
    b.device_identifier = Some("serial-1".to_string());
    assert!(db.create_device(&b).is_err());
}

#[test]
fn journal_entry_crud_round_trip() {
    let (_dir, db) = open_test_db();
    let device = db.create_device(&device("MacBook", "macos")).unwrap();
    let entry = db
        .create_journal_entry(&NewJournalEntry {
            device_id: Some(device.id.clone()),
            title: "Installed Homebrew".to_string(),
            entry_type: "system_change".to_string(),
            commands: None,
            file_paths: None,
            session_id: None,
            description: Some("Installed Homebrew and a few formulae.".to_string()),
            reason: Some("Need a package manager.".to_string()),
            procedure: None,
            outcome: Some("Works.".to_string()),
            source: None, // defaults to manual
            status: None, // defaults to draft
            occurred_at: Some("2026-12-01T10:00:00Z".to_string()),

            recovery_instructions: None,
        })
        .unwrap();
    assert_eq!(entry.source, "manual");
    assert_eq!(entry.status, "draft");
    assert_eq!(entry.device_id.as_deref(), Some(device.id.as_str()));

    let fetched = db
        .get_journal_entry(&entry.id)
        .unwrap()
        .expect("entry exists");
    assert_eq!(fetched.title, "Installed Homebrew");

    let updated = db
        .update_journal_entry(
            &entry.id,
            &UpdateJournalEntry {
                status: Some("published".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.status, "published");
    assert_eq!(updated.title, "Installed Homebrew");

    assert_eq!(db.list_journal_entries().unwrap().len(), 1);
    assert!(db.delete_journal_entry(&entry.id).unwrap());
    assert!(db.get_journal_entry(&entry.id).unwrap().is_none());
}

#[test]
fn journal_entry_without_device_is_general_knowledge() {
    let (_dir, db) = open_test_db();
    let entry = db
        .create_journal_entry(&NewJournalEntry {
            device_id: None,
            title: "How DNS works".to_string(),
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
    assert!(entry.device_id.is_none());
}

#[test]
fn deleting_a_device_nulls_entry_device_id_instead_of_deleting_history() {
    let (_dir, db) = open_test_db();
    let device = db.create_device(&device("Old PC", "windows")).unwrap();
    let entry = db
        .create_journal_entry(&NewJournalEntry {
            device_id: Some(device.id.clone()),
            title: "Something I did on the old PC".to_string(),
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
    assert!(db.delete_device(&device.id).unwrap());
    let kept = db
        .get_journal_entry(&entry.id)
        .unwrap()
        .expect("entry survives");
    assert!(
        kept.device_id.is_none(),
        "history must survive device deletion"
    );
}
