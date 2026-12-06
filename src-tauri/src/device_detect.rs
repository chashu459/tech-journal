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
//! * hostname: on macOS `scutil --get LocalHostName` is tried first
//!   and `hostname` only as a fallback — the same precedence the
//!   shell hooks use — because `hostname` typically returns
//!   `<LocalHostName>.local` while `LocalHostName` is `<LocalHostName>`.
//!   Both values are then canonicalised (see
//!   `normalize_device_identifier`), so the app and the hooks agree.
//! * the OS version is best-effort: `sw_vers -productVersion` on macOS,
//!   `None` elsewhere (a missing version is fine; it is optional data).
//!
//! Identity: the device's `device_identifier` is the *canonical*
//! hostname (lowercase, no trailing `.local`), so re-registering the
//! same machine finds the existing row instead of creating a
//! duplicate (see `commands::register_current_device`). The raw
//! hostname as reported is kept in `raw_hostname` / the row's
//! `raw_identifier`, for display and troubleshooting.

use std::process::Command;

/// The canonical form of a device identifier: lowercase, no trailing
/// `.local`, surrounding whitespace trimmed. macOS `hostname`
/// typically returns `<LocalHostName>.local` while `scutil --get
/// LocalHostName` returns `<LocalHostName>`, and Windows machine
/// names are case-insensitive — without this, the same machine
/// registers under two identifiers and its captured commands never
/// resolve to its device row. The hooks apply the same rule, so both
/// sides agree; ingestion compares canonical forms too, so devices
/// registered before canonicalisation still match.
pub fn normalize_device_identifier(identifier: &str) -> String {
    let lower = identifier.trim().to_lowercase();
    match lower.strip_suffix(".local") {
        Some(stripped) => stripped.to_string(),
        None => lower,
    }
}

/// What detection found about this machine.
#[derive(Debug, Clone)]
pub struct CurrentDeviceInfo {
    /// Canonical hostname, e.g. `chashus-macbook-pro` — the
    /// `device_identifier` used for matching.
    pub hostname: String,
    /// The hostname exactly as the machine reported it, e.g.
    /// `Chashus-MacBook-Pro.local` — kept for display.
    pub raw_hostname: String,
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
    let raw_hostname = detect_hostname(platform).ok_or_else(|| {
        "could not determine this machine's hostname (tried `hostname`".to_string()
            + if platform == "macos" {
                " and `scutil --get LocalHostName`"
            } else {
                ""
            }
            + "); no device was registered"
    })?;
    let hostname = normalize_device_identifier(&raw_hostname);
    let os_version = detect_os_version(platform);
    Ok(CurrentDeviceInfo {
        hostname,
        raw_hostname,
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
    // macOS first: LocalHostName is what the hooks report, and
    // `hostname` usually appends `.local` to it. The result is
    // canonicalised by the caller.
    if platform == "macos" {
        if let Some(name) = run_capture("scutil", &["--get", "LocalHostName"]) {
            return Some(name);
        }
    }
    run_capture("hostname", &[])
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
    fn normalization_is_case_insensitive_and_strips_local() {
        // The two macOS forms of the same machine.
        assert_eq!(
            normalize_device_identifier("Chashus-MacBook-Pro.local"),
            "chashus-macbook-pro"
        );
        assert_eq!(
            normalize_device_identifier("Chashus-MacBook-Pro"),
            "chashus-macbook-pro"
        );
        // Uppercase `.LOCAL` is stripped too (lowercased first).
        assert_eq!(normalize_device_identifier("MACBOOK.LOCAL"), "macbook");
        // A `.local` in the middle is not a suffix: left alone.
        assert_eq!(
            normalize_device_identifier("my.local.host"),
            "my.local.host"
        );
        // Plain names and surrounding whitespace.
        assert_eq!(normalize_device_identifier("macbook"), "macbook");
        assert_eq!(normalize_device_identifier("  MacBook.local  "), "macbook");
        // The bare word "local" is not stripped (no leading dot).
        assert_eq!(normalize_device_identifier("local"), "local");
    }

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
