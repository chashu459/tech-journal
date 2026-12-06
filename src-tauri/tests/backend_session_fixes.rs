//! Backend fixes for Experiment Sessions (BACKEND M1, L3, L4) plus
//! the session-delete / change-record preservation gap. All against
//! real SQLite files — no mocks.
//!
//! * M1: creating a session or an entry (or updating an entry) with an
//!   unknown `device_id` / `session_id` is a readable
//!   `DbError::InvalidInput` (`unknown device '…'` /
//!   `unknown session '…'`), never a raw SQLite FOREIGN KEY failure,
//!   and nothing is inserted or changed.
//! * L3: an empty session patch is a no-op — no rewrite, no
//!   `updated_at` bump — while a real lifecycle transition still
//!   updates the row.
//! * L4: a `clear_*` flag wins over a supplied value for the same
//!   field, and a value discarded by its clear flag is NOT validated.
//! * Session delete preserves change records (`ON DELETE SET NULL`).

mod common;

use common::open_test_db;
use tech_journal::db::DbError;
use tech_journal::models::{
    NewChangeRecord, NewDevice, NewExperimentSession, NewJournalEntry, UpdateExperimentSession,
    UpdateJournalEntry,
};

fn session(title: &str) -> NewExperimentSession {
    NewExperimentSession {
        device_id: None,
        title: title.to_string(),
        objective: None,
        description: None,
        status: None,
        started_at: None,
        completed_at: None,
        outcome: None,
    }
}

fn entry(title: &str, session_id: Option<String>, device_id: Option<String>) -> NewJournalEntry {
    NewJournalEntry {
        device_id,
        title: title.to_string(),
        entry_type: "troubleshooting".to_string(),
        description: None,
        reason: None,
        procedure: None,
        outcome: None,
        recovery_instructions: None,
        commands: None,
        file_paths: None,
        session_id,
        source: None,
        status: None,
        occurred_at: None,
    }
}

fn device(nickname: &str, platform: &str) -> NewDevice {
    NewDevice {
        nickname: nickname.to_string(),
        platform: platform.to_string(),
        os_version: None,
        hardware_info: None,
        device_identifier: None,
        raw_identifier: None,
        first_observed_at: None,
        last_observed_at: None,
        status: None,
    }
}

fn is_validation_error(err: &DbError) -> bool {
    matches!(err, DbError::InvalidInput(_))
}

fn assert_unknown_device(err: &DbError, id: &str) {
    assert!(is_validation_error(err), "got {err:?}");
    assert_eq!(
        err.to_string(),
        format!("invalid input: unknown device '{id}'")
    );
}

fn assert_unknown_session(err: &DbError, id: &str) {
    assert!(is_validation_error(err), "got {err:?}");
    assert_eq!(
        err.to_string(),
        format!("invalid input: unknown session '{id}'")
    );
}

// --------------------------------------------------------------------- M1

#[test]
fn create_session_rejects_unknown_device_with_readable_error() {
    let (_dir, db) = open_test_db();
    let mut input = session("A session");
    input.device_id = Some("no-such-device".to_string());
    let err = db.create_experiment_session(&input).unwrap_err();
    assert_unknown_device(&err, "no-such-device");
    assert!(db.list_experiment_sessions().unwrap().is_empty());
}

#[test]
fn create_entry_rejects_unknown_device_with_readable_error() {
    let (_dir, db) = open_test_db();
    let err = db
        .create_journal_entry(&entry("Orphan", None, Some("no-such-device".to_string())))
        .unwrap_err();
    assert_unknown_device(&err, "no-such-device");
    assert!(db.list_journal_entries().unwrap().is_empty());
}

#[test]
fn create_entry_rejects_unknown_session_with_readable_error() {
    let (_dir, db) = open_test_db();
    let err = db
        .create_journal_entry(&entry("Orphan", Some("no-such-session".to_string()), None))
        .unwrap_err();
    assert_unknown_session(&err, "no-such-session");
    assert!(db.list_journal_entries().unwrap().is_empty());
}

#[test]
fn update_entry_rejects_unknown_device_and_changes_nothing() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_journal_entry(&entry("Keep me", None, None))
        .unwrap();
    let err = db
        .update_journal_entry(
            &created.id,
            &UpdateJournalEntry {
                device_id: Some("no-such-device".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_unknown_device(&err, "no-such-device");
    let after = db.get_journal_entry(&created.id).unwrap().unwrap();
    assert_eq!(after.device_id, None);
    assert_eq!(after.title, "Keep me");
    assert_eq!(after.updated_at, created.updated_at);
}

#[test]
fn update_entry_rejects_unknown_session_and_changes_nothing() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Real session"))
        .unwrap();
    let created = db
        .create_journal_entry(&entry("Keep me", Some(s.id.clone()), None))
        .unwrap();
    let err = db
        .update_journal_entry(
            &created.id,
            &UpdateJournalEntry {
                session_id: Some("no-such-session".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_unknown_session(&err, "no-such-session");
    let after = db.get_journal_entry(&created.id).unwrap().unwrap();
    assert_eq!(after.session_id.as_deref(), Some(s.id.as_str()));
    assert_eq!(after.updated_at, created.updated_at);
}

// --------------------------------------------------------------------- L3

#[test]
fn empty_session_patch_is_a_noop_but_a_real_transition_still_updates() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    // Timestamps have one-second resolution: wait past a second
    // boundary so a rewrite would show up as a changed `updated_at`.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let untouched = db
        .update_experiment_session(&created.id, &UpdateExperimentSession::default())
        .unwrap();
    assert_eq!(untouched.id, created.id);
    assert_eq!(untouched.title, created.title);
    assert_eq!(untouched.status, created.status);
    assert_eq!(untouched.device_id, created.device_id);
    assert_eq!(untouched.outcome, created.outcome);
    assert_eq!(untouched.completed_at, created.completed_at);
    assert_eq!(untouched.started_at, created.started_at);
    assert_eq!(untouched.updated_at, created.updated_at);

    // Setting the status to its current value is likewise no change.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let same_status = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("in_progress".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(same_status.updated_at, created.updated_at);
    assert_eq!(same_status.completed_at, None);

    // A real transition still rewrites the row and bumps updated_at.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let closed = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("successful".to_string()),
                outcome: Some("Done.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(closed.status, "successful");
    assert!(closed.completed_at.is_some());
    assert!(closed.updated_at > created.updated_at);
}

// --------------------------------------------------------------------- L4

#[test]
fn session_clear_device_id_wins_over_a_bogus_value_and_is_not_validated() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook", "macos")).unwrap();
    let mut input = session("Fix the NAS");
    input.device_id = Some(mac.id.clone());
    let created = db.create_experiment_session(&input).unwrap();
    assert_eq!(created.device_id.as_deref(), Some(mac.id.as_str()));

    // The bogus value is discarded by the clear flag: this must
    // succeed (not a validation error) and clear the device.
    let cleared = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                device_id: Some("bogus-device".to_string()),
                clear_device_id: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.device_id, None);
    assert_eq!(cleared.title, "Fix the NAS");
}

#[test]
fn session_clear_outcome_wins_over_a_supplied_value() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    db.update_experiment_session(
        &created.id,
        &UpdateExperimentSession {
            status: Some("successful".to_string()),
            outcome: Some("It worked.".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    // Without the clear flag the supplied outcome would win; with it,
    // the outcome is cleared even though a value was supplied.
    let cleared = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                outcome: Some("A different outcome.".to_string()),
                clear_outcome: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.outcome, None);
    assert_eq!(cleared.status, "successful");
    assert!(cleared.completed_at.is_some());
}

#[test]
fn entry_clear_device_id_wins_over_a_bogus_value_and_is_not_validated() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook", "macos")).unwrap();
    let created = db
        .create_journal_entry(&entry("On the Mac", None, Some(mac.id.clone())))
        .unwrap();
    assert_eq!(created.device_id.as_deref(), Some(mac.id.as_str()));

    let cleared = db
        .update_journal_entry(
            &created.id,
            &UpdateJournalEntry {
                device_id: Some("bogus-device".to_string()),
                clear_device_id: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.device_id, None);
}

#[test]
fn entry_clear_session_id_wins_over_a_bogus_value_and_is_not_validated() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let created = db
        .create_journal_entry(&entry("In the session", Some(s.id.clone()), None))
        .unwrap();
    assert_eq!(created.session_id.as_deref(), Some(s.id.as_str()));

    let cleared = db
        .update_journal_entry(
            &created.id,
            &UpdateJournalEntry {
                session_id: Some("bogus-session".to_string()),
                clear_session_id: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.session_id, None);
    assert_eq!(cleared.title, "In the session");
}

// ------------------------------------------------------- session delete (4)

#[test]
fn deleting_a_session_preserves_its_change_records() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let record = db
        .create_change_record(&NewChangeRecord {
            device_id: None,
            session_id: Some(s.id.clone()),
            journal_entry_id: None,
            target: "NAS share".to_string(),
            action: "remount".to_string(),
            outcome: "succeeded".to_string(),
            disposition: None,
            command: None,
            before_state: None,
            after_state: None,
            undo_instructions: Some("Unmount again.".to_string()),
            occurred_at: None,
        })
        .unwrap();
    assert_eq!(record.session_id.as_deref(), Some(s.id.as_str()));

    assert!(db.delete_experiment_session(&s.id).unwrap());
    assert!(db.get_experiment_session(&s.id).unwrap().is_none());

    // Tested at the Db level via the existing `delete_experiment_session`
    // method (a delete command already exists in commands.rs too).
    // The record survives with its session link cleared, not deleted.
    let after = db.get_change_record(&record.id).unwrap().unwrap();
    assert_eq!(after.session_id, None);
    assert_eq!(after.target, "NAS share");
    assert_eq!(after.action, "remount");
    assert_eq!(after.outcome, "succeeded");
    assert_eq!(after.undo_instructions.as_deref(), Some("Unmount again."));
}

// ------------------------------------------- Terminal-switch outcome rule
//
// Decided 2026-12-05: changing between terminal statuses requires a new
// outcome in the same update, so the final status and its explanation
// stay consistent. Closing from in_progress keeps the outcome
// optional; reopening clears it by default unless a revised one is
// supplied; editing the outcome without changing status preserves
// completed_at.

fn close_session(
    db: &tech_journal::db::Db,
    id: &str,
    status: &str,
    outcome: Option<&str>,
) -> tech_journal::models::ExperimentSession {
    db.update_experiment_session(
        id,
        &UpdateExperimentSession {
            status: Some(status.to_string()),
            outcome: outcome.map(str::to_string),
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn terminal_switch_without_new_outcome_is_rejected_and_changes_nothing() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let closed = close_session(
        &db,
        &created.id,
        "successful",
        Some("Pool rebuilt; scrub clean."),
    );
    let completed_at = closed.completed_at.clone().unwrap();

    // Successful -> Failed with no outcome supplied.
    let err = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("failed".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(is_validation_error(&err), "got {err:?}");
    assert_eq!(
        err.to_string(),
        "invalid input: changing a session from 'successful' to 'failed' requires a new outcome"
    );
    let after = db.get_experiment_session(&created.id).unwrap().unwrap();
    assert_eq!(after.status, "successful");
    assert_eq!(after.outcome.as_deref(), Some("Pool rebuilt; scrub clean."));
    assert_eq!(after.completed_at.as_deref(), Some(completed_at.as_str()));
}

#[test]
fn terminal_switch_with_blank_or_cleared_outcome_is_rejected() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    close_session(&db, &created.id, "failed", Some("Drive is dead."));

    // Whitespace-only outcome is not a new outcome.
    let err = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("successful".to_string()),
                outcome: Some("   ".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(is_validation_error(&err), "got {err:?}");

    // Clearing the outcome is not supplying a new one either.
    let err = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("successful".to_string()),
                clear_outcome: true,
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(is_validation_error(&err), "got {err:?}");

    let after = db.get_experiment_session(&created.id).unwrap().unwrap();
    assert_eq!(after.status, "failed");
    assert_eq!(after.outcome.as_deref(), Some("Drive is dead."));
}

#[test]
fn terminal_switch_with_new_outcome_succeeds_and_keeps_completed_at() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let closed = close_session(
        &db,
        &created.id,
        "successful",
        Some("Pool rebuilt; scrub clean."),
    );
    let completed_at = closed.completed_at.clone().unwrap();

    // Successful -> Failed.
    let switched = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("failed".to_string()),
                outcome: Some("Scrub found unrecoverable errors after all.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(switched.status, "failed");
    assert_eq!(
        switched.outcome.as_deref(),
        Some("Scrub found unrecoverable errors after all.")
    );
    assert_eq!(
        switched.completed_at.as_deref(),
        Some(completed_at.as_str())
    );

    // Failed -> Successful.
    let switched_back = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("successful".to_string()),
                outcome: Some("Replaced the drive; scrub clean.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(switched_back.status, "successful");
    assert_eq!(
        switched_back.outcome.as_deref(),
        Some("Replaced the drive; scrub clean.")
    );
    assert_eq!(
        switched_back.completed_at.as_deref(),
        Some(completed_at.as_str())
    );

    // Successful -> Abandoned also requires (and records) a new outcome.
    let abandoned = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("abandoned".to_string()),
                outcome: Some("Gave up: the NAS is being replaced.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(abandoned.status, "abandoned");
    assert_eq!(
        abandoned.outcome.as_deref(),
        Some("Gave up: the NAS is being replaced.")
    );
    assert_eq!(
        abandoned.completed_at.as_deref(),
        Some(completed_at.as_str())
    );
}

#[test]
fn edit_outcome_without_status_change_preserves_completed_at() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let closed = close_session(&db, &created.id, "successful", Some("Pool rebuilt."));
    let completed_at = closed.completed_at.clone().unwrap();

    let edited = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                outcome: Some("Pool rebuilt; verified with a scrub.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(edited.status, "successful");
    assert_eq!(
        edited.outcome.as_deref(),
        Some("Pool rebuilt; verified with a scrub.")
    );
    assert_eq!(edited.completed_at.as_deref(), Some(completed_at.as_str()));
}

#[test]
fn closing_from_in_progress_keeps_outcome_optional() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    // No outcome supplied at close: still allowed, outcome stays None.
    let closed = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("abandoned".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(closed.status, "abandoned");
    assert_eq!(closed.outcome, None);
    assert!(closed.completed_at.is_some());
}

/// M1 (sessions audit): a session reopened with a revised outcome
/// carries that outcome while in progress. Closing it again with a
/// blank outcome must NOT attach the reopen rationale to the new
/// verdict — the close path sends `clear_outcome: true` in that
/// case, and the backend clears it.
#[test]
fn closing_a_reopened_session_with_blank_outcome_clears_the_carried_over_outcome() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let closed = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("failed".to_string()),
                outcome: Some("Drive is dead".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(closed.outcome.as_deref(), Some("Drive is dead"));
    let reopened = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("in_progress".to_string()),
                outcome: Some("Retrying with a new drive".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(reopened.status, "in_progress");
    assert_eq!(
        reopened.outcome.as_deref(),
        Some("Retrying with a new drive")
    );
    assert!(reopened.completed_at.is_none());
    // Close again, blank outcome (the close panel's patch when the
    // field is left empty and an outcome is carried over).
    let closed_again = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("successful".to_string()),
                clear_outcome: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(closed_again.status, "successful");
    assert_eq!(closed_again.outcome, None);
    assert!(closed_again.completed_at.is_some());
}
