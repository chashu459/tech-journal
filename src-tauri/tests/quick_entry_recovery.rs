//! Quick-entry redesign: migration 0003 (`recovery_instructions`) and
//! the entry-level recovery round-trip. All against real SQLite files.

mod common;

use common::open_test_db;
use rusqlite::Connection;
use tech_journal::db::{Db, CURRENT_SCHEMA_VERSION};
use tech_journal::models::{NewJournalEntry, UpdateJournalEntry};
use tech_journal::seed::seed_icloud_scenario;

const MIGRATION_0001: &str = include_str!("../migrations/0001_initial.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_journal_editor_fields.sql");

fn entry(title: &str) -> NewJournalEntry {
    NewJournalEntry {
        device_id: None,
        title: title.to_string(),
        entry_type: "system_change".to_string(),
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

#[test]
fn fresh_db_is_current_schema_version() {
    let (_dir, db) = open_test_db();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 10);
}

#[test]
fn migration_0003_applies_to_a_0002_database_and_keeps_old_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("database").join("techjournal.db");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Build a 0002-only database by hand, with one pre-migration entry.
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO journal_entries (id, title, entry_type, description, source, status, occurred_at, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000001', 'Old entry', 'troubleshooting', 'iCloud junction notes', 'manual', 'published', '2026-11-15T14:30:00Z', '2026-11-15T14:30:00Z', '2026-11-15T14:30:00Z')",
            [],
        )
        .unwrap();
    }
    // Opening through Db must migrate 2 -> 3, idempotently.
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), 10);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 10);

    let old = db
        .get_journal_entry("00000000-0000-0000-0000-000000000001")
        .unwrap()
        .unwrap();
    assert_eq!(old.title, "Old entry");
    assert!(old.recovery_instructions.is_none());
    assert!(old.commands.is_none());
    // FTS still works after the migration.
    assert_eq!(db.search_journal_entries("junction").unwrap().len(), 1);
}

#[test]
fn recovery_instructions_round_trip_through_create_update_and_detail() {
    let (_dir, db) = open_test_db();
    let mut e = entry("Moved the photo library");
    e.recovery_instructions = Some("Run rmdir on the junction path; never del it.".to_string());
    e.commands = Some("mklink /J ...".to_string());
    let created = db.create_journal_entry(&e).unwrap();
    assert_eq!(
        created.recovery_instructions.as_deref(),
        Some("Run rmdir on the junction path; never del it.")
    );

    // Detail view carries it too.
    let detail = db.get_journal_entry_detail(&created.id).unwrap().unwrap();
    assert_eq!(
        detail.entry.recovery_instructions.as_deref(),
        Some("Run rmdir on the junction path; never del it.")
    );

    // Update replaces it; an empty string clears it (same convention
    // as the other text fields).
    let updated = db
        .update_journal_entry(
            &created.id,
            &UpdateJournalEntry {
                recovery_instructions: Some("Updated recovery steps.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        updated.recovery_instructions.as_deref(),
        Some("Updated recovery steps.")
    );
    let cleared = db
        .update_journal_entry(
            &created.id,
            &UpdateJournalEntry {
                recovery_instructions: Some(String::new()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.recovery_instructions.as_deref(), Some(""));
}

#[test]
fn seeded_icloud_entry_carries_recovery_instructions() {
    let (_dir, db) = open_test_db();
    let report = seed_icloud_scenario(&db).unwrap();
    let detail = db
        .get_journal_entry_detail(&report.journal_entry_id)
        .unwrap()
        .unwrap();
    let recovery = detail
        .entry
        .recovery_instructions
        .expect("seeded entry has recovery instructions");
    assert!(
        recovery.contains("rmdir"),
        "recovery text names the undo command"
    );
    assert!(
        recovery.contains("Never use del"),
        "recovery text warns against del"
    );
}

// ------------------------------------------------------- current device
#[test]
fn device_lookup_by_identifier_round_trip() {
    use tech_journal::models::NewDevice;
    let (_dir, db) = open_test_db();
    assert!(db
        .get_device_by_identifier("no-such-host")
        .unwrap()
        .is_none());
    let created = db
        .create_device(&NewDevice {
            nickname: "Chashus-MacBook-Pro".to_string(),
            platform: "macos".to_string(),
            os_version: Some("26.1".to_string()),
            hardware_info: None,
            device_identifier: Some("Chashus-MacBook-Pro".to_string()),
            raw_identifier: None,
            first_observed_at: None,
            last_observed_at: None,
            status: None,
        })
        .unwrap();
    let found = db
        .get_device_by_identifier("Chashus-MacBook-Pro")
        .unwrap()
        .expect("device found by its identifier");
    assert_eq!(found.id, created.id);
    // Identifier lookup is canonical, not exact: a different case
    // and the `.local` suffix both match the same row (see
    // `normalize_device_identifier`), while a genuinely different
    // identifier still does not.
    assert_eq!(
        db.get_device_by_identifier("chashus-macbook-pro")
            .unwrap()
            .expect("lowercase lookup finds the device")
            .id,
        created.id
    );
    assert_eq!(
        db.get_device_by_identifier("Chashus-MacBook-Pro.local")
            .unwrap()
            .expect(".local lookup finds the device")
            .id,
        created.id
    );
    assert!(db
        .get_device_by_identifier("other-macbook-pro")
        .unwrap()
        .is_none());
}

#[test]
fn resolve_current_device_returns_none_on_linux() {
    // The resolver is pure lookup: on this Linux VM detection fails,
    // so it returns Ok(None) — never an error, never a registration.
    // (On macOS/Windows it returns the registered device, or None
    // when this machine has not been registered yet.)
    use tech_journal::commands::resolve_current_device;
    let (_dir, db) = open_test_db();
    if std::env::consts::OS == "linux" {
        assert!(resolve_current_device(&db).unwrap().is_none());
    }
}
