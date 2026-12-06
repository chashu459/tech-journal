//! Seed data: the iCloud Photos / directory-junction test scenario.
//!
//! This is representative test data, built from the scenario in the project
//! brief. The two failed attempts are plausible reconstructions of the
//! investigation, labelled as such in their descriptions — they are not a
//! verbatim log of a real session. The commands are stored as text only;
//! the application never executes them, and the macOS development machine
//! never runs the Windows `mklink` command.
//!
//! The whole scenario is inserted in ONE transaction, so either every
//! linked record exists or none does.

use crate::db::{
    get_or_create_tag_conn, insert_change, insert_configuration, insert_device,
    insert_installation, insert_journal_entry, insert_knowledge_item, insert_relationship,
    insert_session, insert_software, Db, Result,
};
use crate::models::*;
use serde::Serialize;

/// IDs of everything the seed created, so tests (and the dev UI) can verify
/// the relationships.
#[derive(Debug, Clone, Serialize)]
pub struct SeedReport {
    pub device_id: String,
    pub software_id: String,
    pub installation_id: String,
    pub journal_entry_id: String,
    pub follow_up_entry_id: String,
    pub session_id: String,
    /// In investigation order: settings attempt, manual-move attempt, junction.
    pub change_ids: Vec<String>,
    pub configuration_id: String,
    pub knowledge_item_id: String,
    pub tag_ids: Vec<String>,
    pub relationship_id: String,
}

const OCCURRED: &str = "2026-11-15T14:30:00Z";

/// Build the iCloud scenario. Refuses to run when the database already
/// contains devices, so seeding can never duplicate or pollute real data.
pub fn seed_icloud_scenario(db: &Db) -> Result<SeedReport> {
    if !db.list_devices()?.is_empty() {
        return Err(crate::db::DbError::InvalidInput(
            "database already contains devices; refusing to seed into a non-empty database"
                .to_string(),
        ));
    }
    db.in_transaction(|tx| {
        // --- Device: the Windows desktop (representable on macOS; no
        // Windows-only code is involved — this is just a data row).
        let device = insert_device(
            tx,
            &NewDevice {
                nickname: "Windows Desktop".to_string(),
                platform: "windows".to_string(),
                os_version: Some("Windows 11".to_string()),
                hardware_info: Some(serde_json::json!({
                    "form_factor": "desktop",
                    "primary_drive": "C: 512 GB NVMe SSD",
                    "secondary_drive": "D: 2 TB SATA SSD"
                })),
                device_identifier: None,
                raw_identifier: None,
                first_observed_at: Some("2026-11-01T00:00:00Z".to_string()),
                last_observed_at: Some(OCCURRED.to_string()),
                status: Some("active".to_string()),
            },
        )?;

        // --- Software + installation.
        let software = insert_software(
            tx,
            &NewSoftware {
                name: "iCloud for Windows".to_string(),
                description: Some("Apple's iCloud client for Windows: syncs iCloud Photos, iCloud Drive, Mail, and browser bookmarks.".to_string()),
                purpose: Some("Keep iCloud Photos available locally on the Windows desktop.".to_string()),
                official_website: Some("https://www.apple.com/icloud/".to_string()),
                why_useful: Some("The only supported way to sync iCloud Photos to a Windows PC.".to_string()),
            },
        )?;
        let installation = insert_installation(
            tx,
            &NewSoftwareInstallation {
                software_id: software.id.clone(),
                device_id: device.id.clone(),
                version: Some("15.0".to_string()),
                status: Some("installed".to_string()),
                installed_at: Some("2026-11-01T12:00:00Z".to_string()),
                removed_at: None,
                last_verified_at: Some(OCCURRED.to_string()),
            },
        )?;

        // --- Experiment session grouping the attempts.
        // Created before the main entry so the entry can link it directly
        // via session_id (migration 0002).
        let session = insert_session(
            tx,
            &NewExperimentSession {
                device_id: Some(device.id.clone()),
                title: "Relocate iCloud Photos to D:".to_string(),
                objective: Some(
                    "Relocate iCloud Photos storage from C: to D: without breaking sync, \
                     and keep a working undo path."
                        .to_string(),
                ),
                description: Some("Investigated supported options, tried a manual move, then used a directory junction.".to_string()),
                status: Some("successful".to_string()),
                started_at: Some("2026-11-15T13:00:00Z".to_string()),
                completed_at: Some("2026-11-15T15:00:00Z".to_string()),
                outcome: Some("Junction created; iCloud Photos syncing from D:.".to_string()),
            },
        )?;

        // --- Journal entry: the problem, the why, and the outcome.
        let entry = insert_journal_entry(
            tx,
            &NewJournalEntry {
                device_id: Some(device.id.clone()),
                title: "Move iCloud Photos storage from C: to D: with a directory junction".to_string(),
                entry_type: "troubleshooting".to_string(),
                description: Some(
                    "The C: drive (512 GB) was nearly full because iCloud Photos syncs \
                     into %USERPROFILE%\\Pictures\\iCloud Photos on C:. The photo library \
                     keeps growing and there was not enough free space left on C: for \
                     Windows updates or new downloads."
                        .to_string(),
                ),
                reason: Some(
                    "Free space on C: without buying a larger system drive; keep the photo \
                     library on the roomy D: drive while iCloud for Windows keeps working \
                     as if nothing moved."
                        .to_string(),
                ),
                procedure: Some(
                    "1. Looked for a supported location setting in iCloud for Windows (none exists). \
                     2. Tried moving the folder manually; iCloud recreated an empty folder on C: and sync broke. \
                     3. Moved the photo data to D:\\iCloud Photos, then created a directory junction so the old C: path \
                     resolves to D:. Verified in iCloud for Windows and in Explorer that new photos still sync."
                        .to_string(),
                ),
                outcome: Some(
                    "Junction created successfully. iCloud for Windows syncs new photos into D:\\iCloud Photos \
                     through the junction, and C: has its space back."
                        .to_string(),
                ),
                // The junction command, stored as text only — never executed.
                commands: Some(
                    "mklink /J \"%USERPROFILE%\\Pictures\\iCloud Photos\" \"D:\\iCloud Photos\""
                        .to_string(),
                ),
                file_paths: Some(vec![
                    "%USERPROFILE%\\Pictures\\iCloud Photos".to_string(),
                    "D:\\iCloud Photos".to_string(),
                ]),
                session_id: Some(session.id.clone()),
                source: Some("manual".to_string()),
                status: Some("published".to_string()),
                occurred_at: Some(OCCURRED.to_string()),
                // Entry-level recovery notes: how to undo the junction.
                recovery_instructions: Some(
                    "Stop iCloud for Windows first, then run: rmdir \
                     \"%USERPROFILE%\\Pictures\\iCloud Photos\" — this removes the junction ONLY, \
                     it does not delete the photos on D:. Never use del on the junction path. \
                     Confirm the D: copy is intact before removing the junction."
                        .to_string(),
                ),
            },
        )?;

        // --- Follow-up entry, linked with an 'explains' relationship.
        let follow_up = insert_journal_entry(
            tx,
            &NewJournalEntry {
                device_id: Some(device.id.clone()),
                title: "Directory junctions vs shortcuts on Windows".to_string(),
                entry_type: "general_note".to_string(),
                description: Some(
                    "A shortcut is just a .lnk file that Explorer understands; most programs see \
                     it as a file, not a folder. A directory junction is a filesystem-level \
                     reparse point: programs (including iCloud for Windows) see the junction \
                     path as an ordinary directory, and reads/writes land on the target drive. \
                     That is why the junction works where a shortcut would not."
                        .to_string(),
                ),
                reason: None,
                procedure: None,
                outcome: None,
                commands: None,
                file_paths: None,
                session_id: None,
                recovery_instructions: None,
                source: Some("manual".to_string()),
                status: Some("published".to_string()),
                occurred_at: Some(OCCURRED.to_string()),
            },
        )?;
        let relationship = insert_relationship(
            tx,
            &NewEntryRelationship {
                from_entry_id: follow_up.id.clone(),
                to_entry_id: entry.id.clone(),
                relationship_type: "explains".to_string(),
            },
        )?;

        // --- Change 1: look for a supported setting. Failed; superseded by
        // the junction approach. (Plausible reconstruction.)
        let change1 = insert_change(
            tx,
            &NewChangeRecord {
                device_id: Some(device.id.clone()),
                session_id: Some(session.id.clone()),
                journal_entry_id: Some(entry.id.clone()),
                target: "iCloud for Windows settings".to_string(),
                action: "Look for a supported option to change the iCloud Photos storage location inside the iCloud for Windows app".to_string(),
                outcome: "failed".to_string(),
                disposition: Some("superseded".to_string()),
                command: None,
                before_state: Some("iCloud Photos location fixed at %USERPROFILE%\\Pictures\\iCloud Photos on C:.".to_string()),
                after_state: Some("No location setting exists in iCloud for Windows; storage path cannot be changed from the app.".to_string()),
                undo_instructions: Some("No change was made, so nothing to undo.".to_string()),
                occurred_at: Some("2026-11-15T13:15:00Z".to_string()),
            },
        )?;

        // --- Change 2: move the folder manually. Failed; reverted.
        // (Plausible reconstruction.)
        let change2 = insert_change(
            tx,
            &NewChangeRecord {
                device_id: Some(device.id.clone()),
                session_id: Some(session.id.clone()),
                journal_entry_id: Some(entry.id.clone()),
                target: "%USERPROFILE%\\Pictures\\iCloud Photos".to_string(),
                action: "Move the iCloud Photos folder to D: manually and let iCloud re-create it".to_string(),
                outcome: "failed".to_string(),
                disposition: Some("reverted".to_string()),
                command: None,
                before_state: Some("Real folder on C: containing the synced photo library.".to_string()),
                after_state: Some("iCloud recreated an empty folder on C: and sync stopped matching the moved copy; photos on D: were ignored.".to_string()),
                undo_instructions: Some(
                    "Move the folder back to %USERPROFILE%\\Pictures\\iCloud Photos on C:, \
                     restart iCloud for Windows, and confirm sync resumes before deleting any \
                     copy on D:."
                        .to_string(),
                ),
                occurred_at: Some("2026-11-15T13:45:00Z".to_string()),
            },
        )?;

        // --- Change 3: the directory junction. Succeeded; still active.
        // The command is stored as text only and is NEVER executed by the app.
        let change3 = insert_change(
            tx,
            &NewChangeRecord {
                device_id: Some(device.id.clone()),
                session_id: Some(session.id.clone()),
                journal_entry_id: Some(entry.id.clone()),
                target: "%USERPROFILE%\\Pictures\\iCloud Photos".to_string(),
                action: "Create a directory junction pointing the old C: path at D:\\iCloud Photos".to_string(),
                outcome: "succeeded".to_string(),
                disposition: Some("active".to_string()),
                command: Some(
                    "mklink /J \"%USERPROFILE%\\Pictures\\iCloud Photos\" \"D:\\iCloud Photos\""
                        .to_string(),
                ),
                before_state: Some(
                    "Real folder on C: at %USERPROFILE%\\Pictures\\iCloud Photos; photo data physically stored on C:."
                        .to_string(),
                ),
                after_state: Some(
                    "Directory junction at %USERPROFILE%\\Pictures\\iCloud Photos pointing to D:\\iCloud Photos; \
                     photo data physically stored on D:, iCloud for Windows reads/writes through the junction."
                        .to_string(),
                ),
                undo_instructions: Some(
                    "Run: rmdir \"%USERPROFILE%\\Pictures\\iCloud Photos\" — this removes the junction ONLY, \
                     it does not delete the photos on D:. Never use del on the junction path. Confirm the D: copy \
                     is intact before removing the junction, and stop iCloud for Windows first."
                        .to_string(),
                ),
                occurred_at: Some("2026-11-15T14:30:00Z".to_string()),
            },
        )?;

        // --- Confirmed configuration resulting from change 3.
        // verification_status is 'verified' here because the scenario
        // records that sync was actually checked afterwards — not merely
        // because the mklink command ran.
        let configuration = insert_configuration(
            tx,
            &NewConfiguration {
                device_id: Some(device.id.clone()),
                source_change_id: Some(change3.id.clone()),
                name: "iCloud Photos storage location".to_string(),
                category: Some("storage".to_string()),
                value: serde_json::json!({
                    "junction_path": "%USERPROFILE%\\Pictures\\iCloud Photos",
                    "target_path": "D:\\iCloud Photos",
                    "type": "directory_junction"
                }),
                status: Some("active".to_string()),
                verification_status: Some("verified".to_string()),
                verified_at: Some("2026-11-15T15:00:00Z".to_string()),
                effective_from: Some(OCCURRED.to_string()),
                effective_until: None,
            },
        )?;

        // --- Reusable knowledge item.
        let knowledge = insert_knowledge_item(
            tx,
            &NewKnowledgeItem {
                kind: "terminal_command".to_string(),
                title: "Create a Windows directory junction with mklink /J".to_string(),
                content: "Create a directory junction (run in an elevated Command Prompt):\n\nmklink /J \"%USERPROFILE%\\Pictures\\iCloud Photos\" \"D:\\iCloud Photos\"\n\nThe first path is the junction (it must not already exist as a folder); the second is where the data really lives. Programs see the junction as an ordinary directory.\n\nUndo — removes the junction only, never the target data:\n\nrmdir \"%USERPROFILE%\\Pictures\\iCloud Photos\"\n\nDo not use del on a junction path, and confirm the target copy is intact first.".to_string(),
                platform: Some("windows".to_string()),
                source_url: None,
            },
        )?;

        // --- Tags on the main entry.
        let mut tag_ids = Vec::new();
        for name in ["icloud", "windows", "storage", "junction"] {
            let tag = get_or_create_tag_conn(tx, name)?;
            tx.execute(
                "INSERT OR IGNORE INTO journal_entry_tags (journal_entry_id, tag_id) VALUES (?1, ?2)",
                rusqlite::params![entry.id, tag.id],
            )?;
            tag_ids.push(tag.id);
        }

        Ok(SeedReport {
            device_id: device.id,
            software_id: software.id,
            installation_id: installation.id,
            journal_entry_id: entry.id,
            follow_up_entry_id: follow_up.id,
            session_id: session.id,
            change_ids: vec![change1.id, change2.id, change3.id],
            configuration_id: configuration.id,
            knowledge_item_id: knowledge.id,
            tag_ids,
            relationship_id: relationship.id,
        })
    })
}
