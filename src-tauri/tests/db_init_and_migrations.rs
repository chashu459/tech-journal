//! Migration + pragma behaviour: migrations are idempotent, the schema
//! version is recorded, WAL mode is on, and foreign keys are enforced.

mod common;

use common::open_test_db;
use tech_journal::db::{Db, CURRENT_SCHEMA_VERSION};

#[test]
fn migrations_run_and_record_schema_version() {
    let (_dir, db) = open_test_db();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 10);
}

#[test]
fn migrations_are_idempotent_on_reopen() {
    let (dir, db) = open_test_db();
    assert_eq!(db.schema_version().unwrap(), 10);
    drop(db);
    // Reopen the same file: running migrations again must be a no-op.
    let path = dir.path().join("database").join("techjournal.db");
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 10);
    // And the schema must still be fully usable.
    assert_eq!(db2.list_devices().unwrap().len(), 0);
}

#[test]
fn wal_mode_and_foreign_keys_are_enabled() {
    let (_dir, db) = open_test_db();
    assert_eq!(db.pragma_string("journal_mode").unwrap(), "wal");
    assert_eq!(db.pragma_int("foreign_keys").unwrap(), 1);
}

#[test]
fn fts_tables_exist_and_search_empty_db() {
    let (_dir, db) = open_test_db();
    // Searching an empty database exercises the FTS5 tables; if they were
    // missing this would error instead of returning empty results.
    assert!(db.search_journal_entries("anything").unwrap().is_empty());
    assert!(db.search_knowledge_items("anything").unwrap().is_empty());
}
