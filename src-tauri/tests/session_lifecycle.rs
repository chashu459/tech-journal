//! Experiment Sessions milestone: CRUD, lifecycle, entry
//! associations, and timeline ordering. All against real SQLite
//! files — no mocks.
//!
//! The lifecycle rules under test are the ones in
//! `Db::update_experiment_session`'s docs (migration 0011): ending
//! an in-progress session stamps `completed_at` and preserves
//! `started_at`; reopening clears `completed_at` and opens a fresh
//! active period; the retrospective (`outcome`) is content, never a
//! verdict — ending and reopening both preserve it, and ending
//! requires no outcome at all; entry statuses are never touched by
//! session lifecycle changes; deleting a session preserves its
//! entries via `ON DELETE SET NULL`.

mod common;

use common::open_test_db;
use tech_journal::db::DbError;

const MIGRATION_0001: &str = include_str!("../migrations/0001_initial.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_journal_editor_fields.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_recovery_instructions.sql");
use tech_journal::models::{
    NewDevice, NewExperimentSession, NewJournalEntry, UpdateExperimentSession,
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

fn entry_at(
    title: &str,
    session_id: Option<String>,
    occurred_at: &str,
    status: &str,
) -> NewJournalEntry {
    let mut e = entry(title, session_id, None);
    e.occurred_at = Some(occurred_at.to_string());
    e.status = Some(status.to_string());
    e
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

// --------------------------------------------------------------------- CRUD

#[test]
fn migration_0004_applies_to_a_0003_database_and_keeps_old_sessions() {
    use rusqlite::Connection;
    use tech_journal::db::Db;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("techjournal.db");
    {
        // Build a 0003-only database by hand, with one pre-migration
        // session (no `outcome` column yet) and one entry in it.
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations (version, applied_at) VALUES (1, '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (2, '2026-12-05T00:00:00Z');
             INSERT INTO schema_migrations (version, applied_at) VALUES (3, '2026-12-05T00:00:00Z');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO experiment_sessions (id, device_id, title, objective, description, status, started_at, completed_at, created_at, updated_at)
             VALUES ('00000000-0000-0000-0000-000000000001', NULL, 'Old session', NULL, NULL, 'in_progress', '2026-12-01T00:00:00Z', NULL, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
            [],
        )
        .unwrap();
    }
    // Opening through Db must migrate 3 -> 11 (0004 through 0011), idempotently.
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), 11);
    let kept = db
        .get_experiment_session("00000000-0000-0000-0000-000000000001")
        .unwrap()
        .unwrap();
    assert_eq!(kept.title, "Old session");
    assert_eq!(kept.outcome, None);
    // And the new column is usable: ending the old session records one.
    let closed = db
        .update_experiment_session(
            &kept.id,
            &UpdateExperimentSession {
                status: Some("ended".to_string()),
                outcome: Some("Done after the upgrade.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(closed.outcome.as_deref(), Some("Done after the upgrade."));
    drop(db);
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), 11);
}

#[test]
fn create_retrieve_update_delete_session() {
    let (_dir, db) = open_test_db();
    assert_eq!(db.schema_version().unwrap(), 11);

    let created = db
        .create_experiment_session(&session("Migrate app storage"))
        .unwrap();
    assert_eq!(created.status, "in_progress");
    assert!(created.started_at.is_some(), "a new session starts now");
    assert_eq!(created.completed_at, None);
    assert_eq!(created.outcome, None);

    let fetched = db.get_experiment_session(&created.id).unwrap().unwrap();
    assert_eq!(fetched.title, "Migrate app storage");

    let updated = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                title: Some("Migrate app storage to D:".to_string()),
                description: Some("Move the data dir off C:.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.title, "Migrate app storage to D:");
    assert_eq!(
        updated.description.as_deref(),
        Some("Move the data dir off C:.")
    );
    assert_eq!(updated.status, "in_progress");
    assert_eq!(updated.started_at, created.started_at);

    assert!(db.delete_experiment_session(&created.id).unwrap());
    assert!(db.get_experiment_session(&created.id).unwrap().is_none());
    assert!(!db.delete_experiment_session(&created.id).unwrap());
}

#[test]
fn update_rejects_empty_title_and_invalid_status() {
    let (_dir, db) = open_test_db();
    let created = db.create_experiment_session(&session("A session")).unwrap();
    for title in ["", "   "] {
        let err = db
            .update_experiment_session(
                &created.id,
                &UpdateExperimentSession {
                    title: Some(title.to_string()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(is_validation_error(&err), "title {title:?}: got {err:?}");
    }
    // The retired verdicts are invalid now (migration 0011).
    for status in ["done", "archived", "", "successful", "failed", "abandoned"] {
        let err = db
            .update_experiment_session(
                &created.id,
                &UpdateExperimentSession {
                    status: Some(status.to_string()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(is_validation_error(&err), "status {status:?}: got {err:?}");
    }
    // Nothing was applied: the session is unchanged.
    let after = db.get_experiment_session(&created.id).unwrap().unwrap();
    assert_eq!(after.title, "A session");
    assert_eq!(after.status, "in_progress");
}

#[test]
fn update_of_missing_session_is_not_found() {
    let (_dir, db) = open_test_db();
    let err = db
        .update_experiment_session(
            "no-such-id",
            &UpdateExperimentSession {
                title: Some("x".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, DbError::NotFound(_)), "got {err:?}");
}

#[test]
fn update_rejects_unknown_device() {
    let (_dir, db) = open_test_db();
    let created = db.create_experiment_session(&session("A session")).unwrap();
    let err = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                device_id: Some("no-such-device".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(is_validation_error(&err), "got {err:?}");
}

#[test]
fn list_orders_in_progress_first_then_recently_updated() {
    let (_dir, db) = open_test_db();
    let closed = db
        .create_experiment_session(&session("Closed first"))
        .unwrap();
    db.update_experiment_session(
        &closed.id,
        &UpdateExperimentSession {
            status: Some("ended".to_string()),
            outcome: Some("It worked.".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let open_a = db.create_experiment_session(&session("Open A")).unwrap();
    db.create_experiment_session(&session("Open B")).unwrap();
    // Touch Open A so it is the most recently updated open session.
    db.update_experiment_session(
        &open_a.id,
        &UpdateExperimentSession {
            description: Some("touched".to_string()),
            ..Default::default()
        },
    )
    .unwrap();

    let listed = db.list_experiment_sessions().unwrap();
    let titles: Vec<&str> = listed.iter().map(|s| s.title.as_str()).collect();
    // In-progress sessions come before closed ones. The two open
    // sessions may share a one-second-resolution updated_at, so their
    // relative order is not asserted — only that both precede the
    // closed session.
    assert_eq!(titles.len(), 3);
    assert_eq!(titles[2], "Closed first");
    assert!(titles[..2].contains(&"Open A"));
    assert!(titles[..2].contains(&"Open B"));
}

// ----------------------------------------------------------------- lifecycle

#[test]
fn ending_sets_completed_at_and_preserves_started_at() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let started_at = created.started_at.clone().unwrap();
    let closed = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("ended".to_string()),
                outcome: Some("Drive is dead; ordered a replacement.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(closed.status, "ended");
    assert_eq!(closed.started_at.as_deref(), Some(started_at.as_str()));
    let completed_at = closed.completed_at.clone().unwrap();
    assert!(completed_at >= started_at);
    assert_eq!(
        closed.outcome.as_deref(),
        Some("Drive is dead; ordered a replacement.")
    );
}

#[test]
fn ending_requires_no_outcome_and_keeps_a_missing_retrospective_missing() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    // Ending with no outcome at all is fine — the retrospective is
    // optional content, not a required verdict.
    let closed = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("ended".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(closed.status, "ended");
    assert!(closed.completed_at.is_some());
    assert_eq!(closed.outcome, None);
}

#[test]
fn ending_an_ended_session_is_a_noop() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let closed = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("ended".to_string()),
                outcome: Some("Done.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    let completed_at = closed.completed_at.clone().unwrap();
    // Ending again changes nothing — same status, same completion
    // time, same retrospective, no updated_at bump.
    let again = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("ended".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(again.status, "ended");
    assert_eq!(again.completed_at.as_deref(), Some(completed_at.as_str()));
    assert_eq!(again.outcome.as_deref(), Some("Done."));
    assert_eq!(again.updated_at, closed.updated_at);
}

#[test]
fn reopening_clears_completed_at_but_preserves_the_retrospective() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    db.update_experiment_session(
        &created.id,
        &UpdateExperimentSession {
            status: Some("ended".to_string()),
            outcome: Some("Done.".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let reopened = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("in_progress".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(reopened.status, "in_progress");
    assert_eq!(reopened.completed_at, None);
    // The retrospective is content, not a verdict: reopening keeps
    // it instead of clearing it (migration 0011).
    assert_eq!(reopened.outcome.as_deref(), Some("Done."));
    assert_eq!(reopened.started_at, created.started_at);
}

#[test]
fn reopening_with_a_supplied_outcome_sets_it() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    db.update_experiment_session(
        &created.id,
        &UpdateExperimentSession {
            status: Some("ended".to_string()),
            outcome: Some("First attempt failed.".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let reopened = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("in_progress".to_string()),
                outcome: Some("Retrying with a new drive.".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(reopened.status, "in_progress");
    assert_eq!(reopened.completed_at, None);
    assert_eq!(
        reopened.outcome.as_deref(),
        Some("Retrying with a new drive.")
    );
}

#[test]
fn ending_preserves_an_existing_retrospective() {
    let (_dir, db) = open_test_db();
    let created = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    // Write the retrospective while the session is still in
    // progress, then end it with no outcome in the patch: the text
    // must survive — ending never requires or erases a retrospective.
    db.update_experiment_session(
        &created.id,
        &UpdateExperimentSession {
            outcome: Some("Drive replaced, sync verified.".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let ended = db
        .update_experiment_session(
            &created.id,
            &UpdateExperimentSession {
                status: Some("ended".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(ended.status, "ended");
    assert_eq!(
        ended.outcome.as_deref(),
        Some("Drive replaced, sync verified.")
    );
}

#[test]
fn session_lifecycle_leaves_entry_statuses_untouched() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let draft = db
        .create_journal_entry(&entry("Draft note", Some(s.id.clone()), None))
        .unwrap();
    let mut published = entry("Published note", Some(s.id.clone()), None);
    published.status = Some("published".to_string());
    let published = db.create_journal_entry(&published).unwrap();

    db.update_experiment_session(
        &s.id,
        &UpdateExperimentSession {
            status: Some("ended".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        db.get_journal_entry(&draft.id).unwrap().unwrap().status,
        "draft"
    );
    assert_eq!(
        db.get_journal_entry(&published.id).unwrap().unwrap().status,
        "published"
    );
    db.update_experiment_session(
        &s.id,
        &UpdateExperimentSession {
            status: Some("in_progress".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        db.get_journal_entry(&draft.id).unwrap().unwrap().status,
        "draft"
    );
}

// -------------------------------------------------------------- associations

#[test]
fn link_unlink_and_reassign_entries() {
    let (_dir, db) = open_test_db();
    let a = db.create_experiment_session(&session("Session A")).unwrap();
    let b = db.create_experiment_session(&session("Session B")).unwrap();
    let e = db
        .create_journal_entry(&entry("Standalone", None, None))
        .unwrap();
    assert_eq!(e.session_id, None);

    // Link an existing entry.
    let linked = db.link_entry_to_session(&e.id, &a.id).unwrap();
    assert_eq!(linked.session_id.as_deref(), Some(a.id.as_str()));
    assert_eq!(linked.title, "Standalone");
    assert_eq!(linked.status, "draft");
    // Linking again to the same session is a no-op, not a duplicate.
    let again = db.link_entry_to_session(&e.id, &a.id).unwrap();
    assert_eq!(again.session_id.as_deref(), Some(a.id.as_str()));
    assert_eq!(again.updated_at, linked.updated_at);

    // Explicit reassignment to another session.
    let moved = db.link_entry_to_session(&e.id, &b.id).unwrap();
    assert_eq!(moved.session_id.as_deref(), Some(b.id.as_str()));

    // Unlink: the entry survives, standalone again.
    let unlinked = db.unlink_entry_from_session(&e.id).unwrap();
    assert_eq!(unlinked.session_id, None);
    assert_eq!(unlinked.title, "Standalone");
    // Unlinking a standalone entry is a no-op.
    let again = db.unlink_entry_from_session(&e.id).unwrap();
    assert_eq!(again.updated_at, unlinked.updated_at);
}

#[test]
fn create_entry_within_a_session_and_delete_session_preserves_entries() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    let e = db
        .create_journal_entry(&entry("First attempt", Some(s.id.clone()), None))
        .unwrap();
    assert_eq!(e.session_id.as_deref(), Some(s.id.as_str()));

    assert!(db.delete_experiment_session(&s.id).unwrap());
    let after = db.get_journal_entry(&e.id).unwrap().unwrap();
    assert_eq!(after.session_id, None);
    assert_eq!(after.title, "First attempt");
    assert_eq!(after.status, "draft");
}

#[test]
fn cross_device_entries_share_one_session() {
    let (_dir, db) = open_test_db();
    let mac = db.create_device(&device("MacBook", "macos")).unwrap();
    let win = db
        .create_device(&device("Windows Desktop", "windows"))
        .unwrap();
    let nas = db.create_device(&device("NAS", "macos")).unwrap();
    let s = db
        .create_experiment_session(&{
            let mut input = session("Fix the NAS");
            input.device_id = Some(mac.id.clone());
            input
        })
        .unwrap();
    // The session's primary device is the MacBook, but its entries may
    // belong to any device — no device matching is enforced. Distinct
    // occurred_at values keep the timeline order deterministic (see
    // `identical_timestamps_order_deterministically` for the
    // same-timestamp case).
    let mut first = entry("From the MacBook", Some(s.id.clone()), Some(mac.id));
    first.occurred_at = Some("2026-12-01T10:00:00Z".to_string());
    first.status = Some("published".to_string());
    let e1 = db.create_journal_entry(&first).unwrap();
    let mut second = entry("From Windows", Some(s.id.clone()), Some(win.id.clone()));
    second.occurred_at = Some("2026-12-02T10:00:00Z".to_string());
    second.status = Some("published".to_string());
    let e2 = db.create_journal_entry(&second).unwrap();
    let mut third = entry("On the NAS", Some(s.id.clone()), Some(nas.id.clone()));
    third.occurred_at = Some("2026-12-03T10:00:00Z".to_string());
    third.status = Some("published".to_string());
    let e3 = db.create_journal_entry(&third).unwrap();
    let timeline = db.list_journal_entries_for_session(&s.id).unwrap();
    assert_eq!(timeline.len(), 3);
    assert_eq!(timeline[0].device_id, e1.device_id);
    assert_eq!(timeline[1].device_id, e2.device_id);
    assert_eq!(timeline[2].device_id, e3.device_id);
    // The primary device can change without touching the entries.
    db.update_experiment_session(
        &s.id,
        &UpdateExperimentSession {
            device_id: Some(win.id),
            ..Default::default()
        },
    )
    .unwrap();
    let timeline = db.list_journal_entries_for_session(&s.id).unwrap();
    assert_eq!(timeline.len(), 3);
}

#[test]
fn standalone_entries_continue_to_work() {
    let (_dir, db) = open_test_db();
    let e = db
        .create_journal_entry(&entry("No session", None, None))
        .unwrap();
    assert_eq!(e.session_id, None);
    assert_eq!(
        db.list_journal_entries_for_session("no-such-session")
            .unwrap()
            .len(),
        0
    );
    assert!(db
        .list_journal_entries()
        .unwrap()
        .iter()
        .any(|row| row.id == e.id));
}

#[test]
fn session_entry_counts() {
    let (_dir, db) = open_test_db();
    let a = db.create_experiment_session(&session("A")).unwrap();
    let b = db.create_experiment_session(&session("B")).unwrap();
    db.create_journal_entry(&entry("one", Some(a.id.clone()), None))
        .unwrap();
    db.create_journal_entry(&entry("two", Some(a.id.clone()), None))
        .unwrap();
    let counts = db.session_entry_counts().unwrap();
    assert_eq!(counts.len(), 1);
    assert_eq!(counts[0].session_id, a.id);
    assert_eq!(counts[0].entry_count, 2);
    // Session B has no entries and is absent (callers treat missing as 0).
    assert!(!counts.iter().any(|c| c.session_id == b.id));
}

// ------------------------------------------------------------------ timeline

#[test]
fn timeline_is_chronological_and_deterministic() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    // Inserted out of order on purpose.
    db.create_journal_entry(&entry_at(
        "Third",
        Some(s.id.clone()),
        "2026-12-03T10:00:00Z",
        "published",
    ))
    .unwrap();
    db.create_journal_entry(&entry_at(
        "First",
        Some(s.id.clone()),
        "2026-12-01T10:00:00Z",
        "published",
    ))
    .unwrap();
    db.create_journal_entry(&entry_at(
        "Second",
        Some(s.id.clone()),
        "2026-12-02T10:00:00Z",
        "published",
    ))
    .unwrap();
    let timeline = db.list_journal_entries_for_session(&s.id).unwrap();
    let titles: Vec<&str> = timeline.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles, ["First", "Second", "Third"]);
}

#[test]
fn identical_timestamps_order_deterministically() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    // Same occurred_at for all three: order falls back to created_at,
    // then id, so two runs over the same data give the same order.
    let mut ids = Vec::new();
    for title in ["C", "A", "B"] {
        let e = db
            .create_journal_entry(&entry_at(
                title,
                Some(s.id.clone()),
                "2026-12-01T10:00:00Z",
                "published",
            ))
            .unwrap();
        ids.push(e.id);
    }
    let first = db.list_journal_entries_for_session(&s.id).unwrap();
    let second = db.list_journal_entries_for_session(&s.id).unwrap();
    assert_eq!(
        first.iter().map(|e| &e.id).collect::<Vec<_>>(),
        second.iter().map(|e| &e.id).collect::<Vec<_>>()
    );
    // And the order is a strict sort by (created_at, id): re-sorting
    // the rows by those keys reproduces the returned order.
    let mut sorted = first.clone();
    sorted.sort_by(|a, b| {
        (a.created_at.clone(), a.id.clone()).cmp(&(b.created_at.clone(), b.id.clone()))
    });
    assert_eq!(
        first.iter().map(|e| &e.id).collect::<Vec<_>>(),
        sorted.iter().map(|e| &e.id).collect::<Vec<_>>()
    );
    assert_eq!(ids.len(), 3);
}

#[test]
fn timeline_includes_drafts_and_archived_entries() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    db.create_journal_entry(&entry_at(
        "Draft",
        Some(s.id.clone()),
        "2026-12-01T10:00:00Z",
        "draft",
    ))
    .unwrap();
    db.create_journal_entry(&entry_at(
        "Published",
        Some(s.id.clone()),
        "2026-12-02T10:00:00Z",
        "published",
    ))
    .unwrap();
    db.create_journal_entry(&entry_at(
        "Archived",
        Some(s.id.clone()),
        "2026-12-03T10:00:00Z",
        "archived",
    ))
    .unwrap();
    let timeline = db.list_journal_entries_for_session(&s.id).unwrap();
    assert_eq!(timeline.len(), 3);
    assert_eq!(timeline[0].status, "draft");
    assert_eq!(timeline[2].status, "archived");
}

#[test]
fn empty_session_returns_empty_timeline_and_detail() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Nothing yet"))
        .unwrap();
    assert!(db
        .list_journal_entries_for_session(&s.id)
        .unwrap()
        .is_empty());
    let detail = db.get_experiment_session_detail(&s.id).unwrap().unwrap();
    assert_eq!(detail.session.id, s.id);
    assert!(detail.entries.is_empty());
    assert_eq!(detail.entry_count, 0);
    assert!(db
        .get_experiment_session_detail("no-such-id")
        .unwrap()
        .is_none());
}

#[test]
fn session_detail_returns_timeline_and_count() {
    let (_dir, db) = open_test_db();
    let s = db
        .create_experiment_session(&session("Fix the NAS"))
        .unwrap();
    db.create_journal_entry(&entry_at(
        "First",
        Some(s.id.clone()),
        "2026-12-01T10:00:00Z",
        "published",
    ))
    .unwrap();
    db.create_journal_entry(&entry_at(
        "Second",
        Some(s.id.clone()),
        "2026-12-02T10:00:00Z",
        "draft",
    ))
    .unwrap();
    let detail = db.get_experiment_session_detail(&s.id).unwrap().unwrap();
    assert_eq!(detail.entry_count, 2);
    assert_eq!(detail.entries.len(), 2);
    assert_eq!(detail.entries[0].title, "First");
    assert_eq!(detail.entries[1].title, "Second");
}
