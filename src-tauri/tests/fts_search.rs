//! FTS5 full-text search over journal entries and knowledge items,
//! including index updates after edits and deletes.

mod common;

use common::open_test_db;
use tech_journal::models::{NewJournalEntry, NewKnowledgeItem, UpdateJournalEntry};

fn entry(title: &str, description: &str) -> NewJournalEntry {
    NewJournalEntry {
        device_id: None,
        title: title.to_string(),
        entry_type: "general_note".to_string(),
        commands: None,
        file_paths: None,
        session_id: None,
        description: Some(description.to_string()),
        reason: None,
        procedure: None,
        outcome: None,
        recovery_instructions: None,
        source: None,
        status: None,
        occurred_at: None,
    }
}

#[test]
fn fts_finds_journal_entry_by_title_and_body() {
    let (_dir, db) = open_test_db();
    let e1 = db
        .create_journal_entry(&entry(
            "Move iCloud Photos to D:",
            "C: drive was running out of space.",
        ))
        .unwrap();
    db.create_journal_entry(&entry("Bake sourdough", "Flour, water, salt, patience."))
        .unwrap();

    let hits = db.search_journal_entries("iCloud Photos").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, e1.id);

    let hits = db.search_journal_entries("running out of space").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, e1.id);

    assert!(db.search_journal_entries("sourdough").unwrap().len() == 1);
    assert!(db
        .search_journal_entries("nonexistentterm")
        .unwrap()
        .is_empty());
}

#[test]
fn fts_index_updates_after_edit_and_delete() {
    let (_dir, db) = open_test_db();
    let e = db
        .create_journal_entry(&entry("Original title", "Some body text about zebras."))
        .unwrap();
    assert_eq!(db.search_journal_entries("zebras").unwrap().len(), 1);

    db.update_journal_entry(
        &e.id,
        &UpdateJournalEntry {
            description: Some("Rewritten body about giraffes.".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(db.search_journal_entries("zebras").unwrap().is_empty());
    assert_eq!(db.search_journal_entries("giraffes").unwrap().len(), 1);

    db.delete_journal_entry(&e.id).unwrap();
    assert!(db.search_journal_entries("giraffes").unwrap().is_empty());
}

#[test]
fn fts_finds_knowledge_items() {
    let (_dir, db) = open_test_db();
    let item = db
        .create_knowledge_item(&NewKnowledgeItem {
            kind: "terminal_command".to_string(),
            title: "Create a Windows directory junction with mklink /J".to_string(),
            content: "mklink /J <link> <target> creates a directory junction.".to_string(),
            platform: Some("windows".to_string()),
            source_url: None,
        })
        .unwrap();
    db.create_knowledge_item(&NewKnowledgeItem {
        kind: "note".to_string(),
        title: "How to pickle vegetables".to_string(),
        content: "Vinegar, salt, time.".to_string(),
        platform: None,
        source_url: None,
    })
    .unwrap();

    let hits = db.search_knowledge_items("mklink junction").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, item.id);
    assert!(db.search_knowledge_items("pickle").unwrap().len() == 1);
}

#[test]
fn fts_query_with_operators_is_treated_as_plain_words() {
    let (_dir, db) = open_test_db();
    db.create_journal_entry(&entry("Plain entry", "Nothing special here."))
        .unwrap();
    // Must not error on FTS5 syntax characters, and must not match everything.
    let hits = db.search_journal_entries("plain entry").unwrap();
    assert_eq!(hits.len(), 1);
    // "OR" is treated as a plain word here, not an operator — and since no
    // entry contains the word "or", this matches nothing instead of erroring.
    assert!(db.search_journal_entries("entry OR *").unwrap().is_empty());
    assert!(db
        .search_journal_entries("\"unbalanced")
        .unwrap()
        .is_empty());
    assert!(db.search_journal_entries("").unwrap().is_empty());
}
