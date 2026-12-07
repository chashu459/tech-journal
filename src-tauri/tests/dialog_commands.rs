//! Async file-dialog commands (dialog-hang fix).
//!
//! Drives the real `pick_backup_destination` / `pick_backup_file`
//! commands through a mock Tauri app and the real dialog plugin, and
//! dismisses the native GTK dialog with Escape. The old `blocking_*`
//! calls deadlocked the main thread (Tauri runs synchronous commands
//! there, and the blocking call waited for a callback the event loop
//! itself had to deliver); this proves the async commands resolve
//! through the plugin callback instead of hanging.
//!
//! Environment-gated: needs an X display (`DISPLAY`) and `xdotool`
//! to dismiss the dialog. Without them the tests pass vacuously (and
//! say so) so `cargo test` stays green where no GUI exists. Run with
//! Xvfb up, e.g. `DISPLAY=:99 cargo test --test dialog_commands`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Dismiss whatever native dialog is open by sending Escape to the
/// focused window. Best-effort: the dialog resolves on its own when
/// dismissed; without a dismissal the command future would pend
/// until the test timeout.
fn dismiss_dialog_after(delay: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        let _ = std::process::Command::new("xdotool")
            .args(["key", "Escape"])
            .output();
        // One Escape is normally enough; a second covers the case
        // where the first landed before the dialog had focus.
        std::thread::sleep(Duration::from_secs(1));
        let _ = std::process::Command::new("xdotool")
            .args(["key", "Escape"])
            .output();
    });
}

fn can_drive_dialog() -> bool {
    std::env::var("DISPLAY").is_ok_and(|v| !v.is_empty())
        && std::process::Command::new("xdotool")
            .arg("--version")
            .output()
            .is_ok()
}

/// Shared slot for the command's result, filled by the spawned task.
type DialogResultSlot = Arc<Mutex<Option<Result<Option<String>, String>>>>;

/// Run one async dialog command to completion against a mock app,
/// pumping the mock event loop so the plugin's main-thread task
/// executes. Returns the command's result, or panics on timeout.
// `run_iteration` is deprecated for real apps because it busy-loops
// when called in a loop; here it is the only way to pump a mock app
// (run_return would block until the app exits and consume it).
#[allow(deprecated)]
fn run_dialog_command<F, Fut>(make: F) -> Result<Option<String>, String>
where
    F: FnOnce(tauri::AppHandle<tauri::test::MockRuntime>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<Option<String>, String>> + Send + 'static,
{
    let mut app = tauri::test::mock_builder()
        .plugin(tauri_plugin_dialog::init())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    // The first iteration runs setup, installing the dialog plugin
    // state the commands read.
    app.run_iteration(|_, _| {});
    let handle = app.handle().clone();
    let result: DialogResultSlot = Arc::new(Mutex::new(None));
    let result2 = Arc::clone(&result);
    tauri::async_runtime::spawn(async move {
        let r = make(handle).await;
        *result2.lock().unwrap() = Some(r);
    });
    dismiss_dialog_after(Duration::from_secs(3));
    let start = Instant::now();
    loop {
        app.run_iteration(|_, _| {});
        if let Some(r) = result.lock().unwrap().take() {
            return r;
        }
        if start.elapsed() > Duration::from_secs(20) {
            panic!("dialog command did not resolve within 20s — the dialog callback never fired");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn pick_backup_destination_resolves_on_cancel() {
    if !can_drive_dialog() {
        println!("skipped: no X display or xdotool available");
        return;
    }
    let r = run_dialog_command(tech_journal::commands::pick_backup_destination);
    assert_eq!(r.unwrap(), None, "dismissing the dialog is a cancel");
}

#[test]
fn pick_backup_file_resolves_on_cancel() {
    if !can_drive_dialog() {
        println!("skipped: no X display or xdotool available");
        return;
    }
    let r = run_dialog_command(tech_journal::commands::pick_backup_file);
    assert_eq!(r.unwrap(), None, "dismissing the dialog is a cancel");
}
