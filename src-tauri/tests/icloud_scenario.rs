//! The iCloud Photos / directory-junction scenario, end to end.
//!
//! Verifies the whole linked record graph from the project brief, plus the
//! two invariants the scenario exists to prove:
//!   1. `outcome` and `disposition` are independent.
//!   2. Configuration history is preserved when a config is superseded.

mod common;

use common::open_test_db;
use tech_journal::models::{NewChangeRecord, NewConfiguration};
use tech_journal::seed::seed_icloud_scenario;

const MKLINK: &str = "mklink /J \"%USERPROFILE%\\Pictures\\iCloud Photos\" \"D:\\iCloud Photos\"";

#[test]
fn seed_builds_the_full_scenario_graph() {
    let (_dir, db) = open_test_db();
    let report = seed_icloud_scenario(&db).unwrap();

    // Device: a Windows machine, representable while running on macOS.
    let device = db.get_device(&report.device_id).unwrap().expect("device");
    assert_eq!(device.nickname, "Windows Desktop");
    assert_eq!(device.platform, "windows");
    assert_eq!(device.status, "active");

    // Software + installation.
    let software = db
        .get_software(&report.software_id)
        .unwrap()
        .expect("software");
    assert_eq!(software.name, "iCloud for Windows");
    let installs = db.list_installations_for_device(&device.id).unwrap();
    assert_eq!(installs.len(), 1);
    assert_eq!(installs[0].id, report.installation_id);
    assert_eq!(installs[0].software_id, software.id);
    assert_eq!(installs[0].status, "installed");

    // Journal entry: problem, reason, outcome all recorded.
    let entry = db
        .get_journal_entry(&report.journal_entry_id)
        .unwrap()
        .expect("entry");
    assert_eq!(entry.device_id.as_deref(), Some(device.id.as_str()));
    assert_eq!(entry.source, "manual");
    assert_eq!(entry.status, "published");
    assert!(entry.description.as_deref().unwrap().contains("C:"));
    assert!(entry.reason.as_deref().unwrap().contains("C:"));

    // Tags attached to the entry.
    let tags = db.tags_for_journal_entry(&entry.id).unwrap();
    let names: Vec<&str> = tags.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["icloud", "junction", "storage", "windows"]);

    // Relationship: follow-up entry explains the main entry.
    let rels = db.relationships_from(&report.follow_up_entry_id).unwrap();
    assert_eq!(rels.len(), 1);
    assert_eq!(rels[0].id, report.relationship_id);
    assert_eq!(rels[0].to_entry_id, entry.id);
    assert_eq!(rels[0].relationship_type, "explains");

    // Session groups exactly three changes, in order.
    let session = db
        .get_experiment_session(&report.session_id)
        .unwrap()
        .expect("session");
    assert_eq!(session.status, "successful");
    let changes = db.list_changes_for_session(&session.id).unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(
        changes.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
        report.change_ids
    );
    for change in &changes {
        assert_eq!(change.session_id.as_deref(), Some(session.id.as_str()));
        assert_eq!(change.journal_entry_id.as_deref(), Some(entry.id.as_str()));
        assert_eq!(change.device_id.as_deref(), Some(device.id.as_str()));
    }

    // Change 1: settings hunt — failed, superseded.
    assert_eq!(changes[0].outcome, "failed");
    assert_eq!(changes[0].disposition, "superseded");
    assert!(changes[0].command.is_none());

    // Change 2: manual move — failed, reverted, with undo instructions.
    assert_eq!(changes[1].outcome, "failed");
    assert_eq!(changes[1].disposition, "reverted");
    assert!(changes[1]
        .undo_instructions
        .as_deref()
        .unwrap()
        .contains("Move the folder back"));

    // Change 3: the junction — succeeded, active, exact command stored.
    assert_eq!(changes[2].outcome, "succeeded");
    assert_eq!(changes[2].disposition, "active");
    assert_eq!(changes[2].command.as_deref(), Some(MKLINK));
    assert!(changes[2]
        .after_state
        .as_deref()
        .unwrap()
        .contains("D:\\iCloud Photos"));
    assert!(changes[2]
        .undo_instructions
        .as_deref()
        .unwrap()
        .contains("rmdir"));

    // Configuration: confirmed, verified, linked to change 3.
    let config = db
        .get_configuration(&report.configuration_id)
        .unwrap()
        .expect("config");
    assert_eq!(
        config.source_change_id.as_deref(),
        Some(changes[2].id.as_str())
    );
    assert_eq!(config.status, "active");
    assert_eq!(config.verification_status, "verified");
    assert!(config.verified_at.is_some());
    assert_eq!(
        config.value["junction_path"].as_str(),
        Some("%USERPROFILE%\\Pictures\\iCloud Photos")
    );
    assert_eq!(
        config.value["target_path"].as_str(),
        Some("D:\\iCloud Photos")
    );
    assert_eq!(config.value["type"].as_str(), Some("directory_junction"));

    // Knowledge item: reusable, Windows-scoped, contains the command.
    let item = db
        .get_knowledge_item(&report.knowledge_item_id)
        .unwrap()
        .expect("item");
    assert_eq!(item.kind, "terminal_command");
    assert_eq!(item.platform.as_deref(), Some("windows"));
    assert!(item.content.contains(MKLINK));
    assert!(item.content.contains("rmdir"));
}

#[test]
fn outcome_and_disposition_are_independent() {
    let (_dir, db) = open_test_db();
    let report = seed_icloud_scenario(&db).unwrap();
    let junction_id = &report.change_ids[2];

    // The junction is succeeded + active. Now simulate removing it later:
    // disposition moves to reverted, outcome must stay succeeded.
    let reverted = db
        .update_change_disposition(junction_id, "reverted")
        .unwrap();
    assert_eq!(reverted.outcome, "succeeded");
    assert_eq!(reverted.disposition, "reverted");

    // And a failed attempt that is later superseded keeps outcome failed.
    let first = db
        .update_change_disposition(&report.change_ids[0], "reverted")
        .unwrap();
    assert_eq!(first.outcome, "failed");
    assert_eq!(first.disposition, "reverted");
}

#[test]
fn superseding_a_configuration_preserves_history() {
    let (_dir, db) = open_test_db();
    let report = seed_icloud_scenario(&db).unwrap();
    let old = db
        .get_configuration(&report.configuration_id)
        .unwrap()
        .expect("old config");
    let old_value = old.value.clone();

    let replacement = db
        .supersede_configuration(
            &old.id,
            &NewConfiguration {
                device_id: old.device_id.clone(),
                source_change_id: None,
                name: "iCloud Photos storage location".to_string(),
                category: Some("storage".to_string()),
                value: serde_json::json!({
                    "junction_path": "%USERPROFILE%\\Pictures\\iCloud Photos",
                    "target_path": "E:\\iCloud Photos",
                    "type": "directory_junction"
                }),
                status: Some("active".to_string()),
                verification_status: Some("unverified".to_string()),
                verified_at: None,
                effective_from: Some("2026-12-01T00:00:00Z".to_string()),
                effective_until: None,
            },
        )
        .unwrap();

    assert_ne!(replacement.id, old.id);
    assert_eq!(replacement.status, "active");
    assert_eq!(
        replacement.value["target_path"].as_str(),
        Some("E:\\iCloud Photos")
    );

    // The old row still exists, its value untouched, now superseded with an
    // end date. History was not overwritten.
    let old_after = db
        .get_configuration(&old.id)
        .unwrap()
        .expect("old row kept");
    assert_eq!(old_after.value, old_value);
    assert_eq!(old_after.status, "superseded");
    assert!(old_after.effective_until.is_some());

    let all = db
        .list_configurations_for_device(&old.device_id.clone().unwrap())
        .unwrap();
    assert_eq!(all.len(), 2);
}

#[test]
fn fts_finds_the_scenario_entry_and_knowledge_item() {
    let (_dir, db) = open_test_db();
    let report = seed_icloud_scenario(&db).unwrap();
    let entries = db.search_journal_entries("iCloud junction").unwrap();
    assert!(entries.iter().any(|e| e.id == report.journal_entry_id));
    let items = db.search_knowledge_items("mklink junction").unwrap();
    assert!(items.iter().any(|i| i.id == report.knowledge_item_id));
}

#[test]
fn seed_refuses_a_non_empty_database() {
    let (_dir, db) = open_test_db();
    seed_icloud_scenario(&db).unwrap();
    let err = seed_icloud_scenario(&db).unwrap_err();
    assert!(
        err.to_string().contains("non-empty"),
        "unexpected error: {err}"
    );
    // Exactly one device still — the second run added nothing.
    assert_eq!(db.list_devices().unwrap().len(), 1);
}

#[test]
fn change_with_bogus_device_id_fails_on_foreign_key() {
    let (_dir, db) = open_test_db();
    let err = db
        .create_change_record(&NewChangeRecord {
            device_id: Some("00000000-0000-0000-0000-000000000000".to_string()),
            session_id: None,
            journal_entry_id: None,
            target: "nowhere".to_string(),
            action: "do a thing".to_string(),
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
