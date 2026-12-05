//! Pre-session cleanup, Task 3: `update_journal_entry_with_tags` must
//! be atomic — the entry update and the tag replacement succeed or fail
//! together, in a single transaction. All against real SQLite files.
//!
//! The rollback tests below assert on DATABASE STATE (title, status,
//! and tags re-read after the failed call), not merely that an error
//! was returned.
//!
//! How a tag failure is forced deterministically: there is no natural
//! tag failure in the schema (names are trimmed, empty names skipped,
//! case-insensitive duplicates deduplicated), so `link_tags_tx` rejects
//! tag names longer than 100 characters. The overlong tag is the
//! trigger: in the old code the entry update had already committed by
//! the time tag replacement ran, so the entry would have been left
//! changed; in the new code the whole transaction rolls back.

mod common;

use common::open_test_db;
use tech_journal::db::DbError;
use tech_journal::models::{NewJournalEntry, UpdateJournalEntry};

fn entry(title: &str) -> NewJournalEntry {
    NewJournalEntry {
        device_id: None,
        title: title.to_string(),
        entry_type: "troubleshooting".to_string(),
        description: None,
        reason: None,
        procedure: None,
        outcome: None,
        recovery_instructions: None,
        commands: None,
        file_paths: None,
        session_id: None,
        source: None,
        status: Some("draft".to_string()),
        occurred_at: None,
    }
}

fn patch_title(title: &str) -> UpdateJournalEntry {
    UpdateJournalEntry {
        device_id: None,
        title: Some(title.to_string()),
        entry_type: None,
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
        clear_device_id: false,
        clear_session_id: false,
    }
}

fn tag_names(db: &tech_journal::db::Db, entry_id: &str) -> Vec<String> {
    db.tags_for_journal_entry(entry_id)
        .unwrap()
        .iter()
        .map(|t| t.name.clone())
        .collect()
}

#[test]
fn update_entry_and_replace_tags_successfully() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_journal_entry_with_tags(&entry("Original"), &["alpha".into(), "beta".into()])
        .unwrap();

    let updated = db
        .update_journal_entry_with_tags(
            &created.id,
            &patch_title("Renamed"),
            Some(&["gamma".into()]),
        )
        .unwrap();

    assert_eq!(updated.title, "Renamed");
    assert_eq!(tag_names(&db, &created.id), vec!["gamma".to_string()]);
}

#[test]
fn removing_all_tags_from_an_entry() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_journal_entry_with_tags(&entry("Tagged"), &["alpha".into(), "beta".into()])
        .unwrap();

    let updated = db
        .update_journal_entry_with_tags(&created.id, &patch_title("Untagged"), Some(&[]))
        .unwrap();

    assert_eq!(updated.title, "Untagged");
    assert!(tag_names(&db, &created.id).is_empty());
    // The tag rows themselves survive; only the links are removed.
    assert_eq!(db.list_tags().unwrap().len(), 2);
}

#[test]
fn replacing_tags_with_a_different_set() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_journal_entry_with_tags(&entry("Swap"), &["alpha".into()])
        .unwrap();

    db.update_journal_entry_with_tags(
        &created.id,
        &patch_title("Swapped"),
        Some(&["beta".into(), "gamma".into()]),
    )
    .unwrap();

    assert_eq!(
        tag_names(&db, &created.id),
        vec!["beta".to_string(), "gamma".to_string()]
    );
}

#[test]
fn tags_are_case_insensitively_deduplicated_on_replace() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_journal_entry_with_tags(&entry("Case"), &["alpha".into()])
        .unwrap();

    db.update_journal_entry_with_tags(
        &created.id,
        &patch_title("Case"),
        Some(&["Beta".into(), "beta".into(), "BETA".into()]),
    )
    .unwrap();

    assert_eq!(tag_names(&db, &created.id), vec!["Beta".to_string()]);
}

#[test]
fn update_with_no_tag_change_leaves_tags_untouched() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_journal_entry_with_tags(&entry("Keep"), &["alpha".into()])
        .unwrap();

    let updated = db
        .update_journal_entry_with_tags(&created.id, &patch_title("Kept"), None)
        .unwrap();

    assert_eq!(updated.title, "Kept");
    assert_eq!(tag_names(&db, &created.id), vec!["alpha".to_string()]);
}

#[test]
fn tag_failure_rolls_back_the_entry_update() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_journal_entry_with_tags(&entry("Original"), &["alpha".into(), "beta".into()])
        .unwrap();
    let overlong = "x".repeat(101);

    // The overlong tag is rejected during tag replacement — after the
    // entry update would already have committed in the old code.
    let err = db
        .update_journal_entry_with_tags(
            &created.id,
            &patch_title("Changed"),
            Some(&["ok".into(), overlong.clone()]),
        )
        .unwrap_err();
    assert!(
        matches!(err, DbError::InvalidInput(_)),
        "expected a validation error, got: {err:?}"
    );

    // Database state must be exactly as before the call: title,
    // status, and tags all unchanged, and the bad tag was not created.
    let after = db.get_journal_entry(&created.id).unwrap().unwrap();
    assert_eq!(after.title, "Original");
    assert_eq!(after.status, "draft");
    assert_eq!(
        tag_names(&db, &created.id),
        vec!["alpha".to_string(), "beta".to_string()]
    );
    assert!(
        db.list_tags().unwrap().iter().all(|t| t.name != overlong),
        "overlong tag must not exist"
    );
}

#[test]
fn existing_tags_unchanged_when_the_update_fails_on_validation() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_journal_entry_with_tags(&entry("Original"), &["alpha".into()])
        .unwrap();
    let mut bad_patch = patch_title("");
    bad_patch.status = Some("not-a-status".to_string());

    let err = db
        .update_journal_entry_with_tags(&created.id, &bad_patch, Some(&["new".into()]))
        .unwrap_err();
    assert!(
        matches!(err, DbError::InvalidInput(_)),
        "expected a validation error, got: {err:?}"
    );

    let after = db.get_journal_entry(&created.id).unwrap().unwrap();
    assert_eq!(after.title, "Original");
    assert_eq!(after.status, "draft");
    assert_eq!(tag_names(&db, &created.id), vec!["alpha".to_string()]);
}
