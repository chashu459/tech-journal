//! Detecting the machine the app is running on, for "Register this Mac".
//!
//! Detection is deliberately small and uses only the standard library
//! plus one external command (`hostname`):
//! * platform comes from `std::env::consts::OS` — `"macos"` or
//!   `"windows"` map to the schema's platform enum; anything else is an
//!   error, because the `devices` table only accepts those two values
//!   (see the CHECK constraint in migration 0001). On this Linux VM the
//!   command therefore fails gracefully with a clear message instead of
//!   registering a bogus "macos" row — see docs/DECISIONS.md.
//! * hostname comes from running `hostname`; on macOS, if that fails or
//!   is empty, `scutil --get LocalHostName` is tried as a fallback.
//! * the OS version is best-effort: `sw_vers -productVersion` on macOS,
//!   `None` elsewhere (a missing version is fine; it is optional data).
//!
//! Identity: the device's `device_identifier` is the hostname, so
//! re-registering the same machine finds the existing row instead of
//! creating a duplicate (see `commands::register_current_device`).

use std::process::Command;

/// What detection found about this machine.
#[derive(Debug, Clone)]
pub struct CurrentDeviceInfo {
    /// Short hostname, e.g. `Chashus-MacBook-Pro`.
    pub hostname: String,
    /// `"macos"` or `"windows"` — matches the schema's platform CHECK.
    pub platform: String,
    /// e.g. `Some("26.1")` on macOS; `None` when it cannot be read.
    pub os_version: Option<String>,
}

/// Detect this machine. Returns `Err` with a human-readable message when
/// the OS is not macOS/Windows or the hostname cannot be determined.
/// This function is pure detection — it touches no database — so tests
/// can exercise it on any platform.
pub fn detect_current_device() -> Result<CurrentDeviceInfo, String> {
    let os = std::env::consts::OS;
    let platform = match os {
        "macos" => "macos",
        "windows" => "windows",
        other => {
            return Err(format!(
                "registering this machine is only supported on macOS and Windows; \
                 this machine reports OS '{other}', so no device was registered"
            ));
        }
    };
    let hostname = detect_hostname(platform).ok_or_else(|| {
        "could not determine this machine's hostname (tried `hostname`".to_string()
            + if platform == "macos" {
                " and `scutil --get LocalHostName`"
            } else {
                ""
            }
            + "); no device was registered"
    })?;
    let os_version = detect_os_version(platform);
    Ok(CurrentDeviceInfo {
        hostname,
        platform: platform.to_string(),
        os_version,
    })
}

fn run_capture(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn detect_hostname(platform: &str) -> Option<String> {
    if let Some(name) = run_capture("hostname", &[]) {
        return Some(name);
    }
    if platform == "macos" {
        run_capture("scutil", &["--get", "LocalHostName"])
    } else {
        None
    }
}

fn detect_os_version(platform: &str) -> Option<String> {
    if platform == "macos" {
        run_capture("sw_vers", &["-productVersion"])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_on_linux_is_a_clear_error_not_a_bogus_row() {
        // This test runs on the Linux VM (and would need adjusting if the
        // suite ever ran on macOS/Windows). The point: on an unsupported
        // OS the command must fail with an explanation, never register
        // the machine as the wrong platform.
        if std::env::consts::OS == "linux" {
            let err = detect_current_device().unwrap_err();
            assert!(err.contains("only supported on macOS and Windows"), "{err}");
            assert!(err.contains("linux"), "{err}");
        }
    }

    #[test]
    fn hostname_command_returns_something_on_this_machine() {
        // Sanity check for the helper itself, independent of platform.
        // (If `hostname` is missing in some minimal container this fails
        // loudly rather than silently registering nothing.)
        let name = run_capture("hostname", &[]);
        assert!(name.is_some(), "expected `hostname` to return a name");
    }
}
