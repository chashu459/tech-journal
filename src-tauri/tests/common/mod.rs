//! Shared helper for integration tests: every test gets a fresh database
//! in a fresh temporary directory. Tests use real SQLite files — never a
//! mock — and never touch the real application-data directory.

use tech_journal::db::Db;

pub fn open_test_db() -> (tempfile::TempDir, Db) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("database").join("techjournal.db");
    let db = Db::open(&path).expect("open test db");
    (dir, db)
}
