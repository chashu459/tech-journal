//! Pre-session cleanup, Task 2: Rust-side validation for experiment
//! sessions. All against real SQLite files — no mocks.
//!
//! The validation lives in `insert_session` (via `validate_session_input`),
//! so it runs before any database work: a rejected session is a
//! human-readable `DbError::InvalidInput`, never a raw SQLite CHECK
//! failure, and no row is inserted.

mod common;

use common::open_test_db;
use tech_journal::db::DbError;
use tech_journal::models::{NewExperimentSession, SESSION_STATUSES};

fn session(title: &str, status: Option<&str>) -> NewExperimentSession {
    NewExperimentSession {
        device_id: None,
        title: title.to_string(),
        objective: None,
        description: None,
        status: status.map(|s| s.to_string()),
        started_at: None,
        completed_at: None,
        outcome: None,
    }
}

fn is_validation_error(err: &DbError) -> bool {
    matches!(err, DbError::InvalidInput(_))
}

#[test]
fn valid_session_creation_defaults_to_in_progress() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Move iCloud Photos to D:", None))
        .unwrap();
    assert_eq!(created.title, "Move iCloud Photos to D:");
    assert_eq!(created.status, "in_progress");
    assert_eq!(db.list_experiment_sessions().unwrap().len(), 1);
}

#[test]
fn empty_title_is_rejected_and_inserts_nothing() {
    let (_dir, db) = open_test_db();
    let err = db
        .create_experiment_session(&session("", None))
        .unwrap_err();
    assert!(
        is_validation_error(&err),
        "expected a validation error, got: {err:?}"
    );
    assert!(db.list_experiment_sessions().unwrap().is_empty());
}

#[test]
fn whitespace_only_title_is_rejected_and_inserts_nothing() {
    let (_dir, db) = open_test_db();
    for title in ["   ", "\t\n "] {
        let err = db
            .create_experiment_session(&session(title, None))
            .unwrap_err();
        assert!(
            is_validation_error(&err),
            "title {title:?}: expected a validation error, got: {err:?}"
        );
    }
    assert!(db.list_experiment_sessions().unwrap().is_empty());
}

#[test]
fn invalid_status_is_rejected_and_inserts_nothing() {
    let (_dir, db) = open_test_db();
    // The retired verdicts are invalid now (migration 0011).
    for status in [
        "done",
        "archived",
        "IN_PROGRESS",
        "",
        "successful",
        "failed",
        "abandoned",
    ] {
        let err = db
            .create_experiment_session(&session("A session", Some(status)))
            .unwrap_err();
        assert!(
            is_validation_error(&err),
            "status {status:?}: expected a validation error, got: {err:?}"
        );
    }
    assert!(db.list_experiment_sessions().unwrap().is_empty());
}

#[test]
fn every_valid_session_status_is_accepted() {
    let (_dir, db) = open_test_db();
    for status in SESSION_STATUSES {
        let created = db
            .create_experiment_session(&session(&format!("Session {status}"), Some(status)))
            .unwrap();
        assert_eq!(created.status, status);
    }
    assert_eq!(
        db.list_experiment_sessions().unwrap().len(),
        SESSION_STATUSES.len()
    );
}

#[test]
fn title_with_surrounding_whitespace_is_accepted_as_given() {
    // Validation trims only to test emptiness; it does not rewrite the
    // stored title.
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("  Padded title  ", None))
        .unwrap();
    assert_eq!(created.title, "  Padded title  ");
}
