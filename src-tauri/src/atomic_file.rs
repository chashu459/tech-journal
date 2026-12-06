//! Atomic file writes: write to a temporary file in the same
//! directory, then rename over the target. A crash mid-write leaves
//! either the old file or the new file, never a truncated one.
//!
//! Used for the drain-file tail rewrites (`db.rs`) and for shell
//! configuration / state files (`shell_integration.rs`). The temp
//! file is cleaned up on failure; on success the rename is the
//! commit point. Permissions are the caller's job: files created
//! here get the process default unless the preserving variant is
//! used, and callers that need restricted permissions chmod the
//! target afterwards (the containing directories are created 0700 —
//! see `paths::ensure_data_dirs`).

use std::path::{Path, PathBuf};

fn temp_path(dir: &Path) -> PathBuf {
    dir.join(format!(
        ".techjournal-tmp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

fn write_atomic_inner(
    path: &Path,
    bytes: &[u8],
    preserve_permissions: bool,
) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp = temp_path(dir);
    let result = (|| -> std::io::Result<()> {
        std::fs::write(&tmp, bytes)?;
        if preserve_permissions {
            if let Ok(meta) = std::fs::metadata(path) {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(
                        &tmp,
                        std::fs::Permissions::from_mode(meta.permissions().mode()),
                    )?;
                }
                #[cfg(not(unix))]
                let _ = meta;
            }
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Write `bytes` to `path` atomically. The parent directory must
/// exist. Returns the underlying I/O error on failure; the target is
/// untouched in that case (a leftover temp file is removed
/// best-effort).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic_inner(path, bytes, false)
}

/// Like `write_atomic`, but the new file inherits the existing
/// target's permissions (Unix mode bits) when the target exists.
/// For files the user already owns (their shell rc files), the
/// rename must not silently widen or narrow their permissions.
/// On non-Unix platforms this is identical to `write_atomic`.
pub fn write_atomic_preserving_permissions(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic_inner(path, bytes, true)
}
