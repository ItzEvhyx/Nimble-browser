use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const APP_IDENTIFIER: &str = "io.github.itzevhyx.nimble";
pub const PROFILE_DIR_ENV: &str = "NIMBLE_PROFILE_DIR";

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Resolves Nimble's root app data directory across Linux, Windows, and macOS.
///
/// Priority:
/// 1. `NIMBLE_PROFILE_DIR` environment variable (useful for portable runs & automated tests).
/// 2. Tauri's resolved `app_data_dir` when provided.
/// 3. OS-standard fallback (`XDG_DATA_HOME`, `%LOCALAPPDATA%`, or `~/Library/Application Support`).
pub fn resolve_app_data_dir(tauri_fallback: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(override_dir) = env::var_os(PROFILE_DIR_ENV) {
        let path = PathBuf::from(override_dir);
        if !path.as_os_str().is_empty() {
            return Ok(path);
        }
    }

    if let Some(dir) = tauri_fallback {
        return Ok(dir);
    }

    default_os_data_dir().ok_or_else(|| "failed to resolve OS app data directory".to_string())
}

fn default_os_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        env::var_os("LOCALAPPDATA")
            .or_else(|| env::var_os("APPDATA"))
            .filter(|v| !v.is_empty())
            .map(|base| PathBuf::from(base).join(APP_IDENTIFIER))
    }

    #[cfg(target_os = "macos")]
    {
        env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join(APP_IDENTIFIER)
        })
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(xdg).join(APP_IDENTIFIER));
        }
        env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join(APP_IDENTIFIER)
        })
    }
}

/// Writes `bytes` atomically to `path` via a unique sibling temp file + sync + rename.
///
/// On Windows, `std::fs::rename` can fail if the destination file already exists, so
/// this falls back to removing the existing destination before retrying the rename.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("target path has no parent directory"))?;
    fs::create_dir_all(parent)?;
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.tmp-{}-{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("nimble"),
        std::process::id(),
        seq
    );
    let tmp_path = parent.join(tmp_name);
    let mut file = File::create_new(&tmp_path)?;
    let write_res = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = replace_file(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn replace_file(tmp_path: &Path, dest_path: &Path) -> std::io::Result<()> {
    match fs::rename(tmp_path, dest_path) {
        Ok(()) => Ok(()),
        #[cfg(target_os = "windows")]
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied
            ) && dest_path.exists() =>
        {
            fs::remove_file(dest_path)?;
            fs::rename(tmp_path, dest_path)
        }
        Err(err) => Err(err),
    }
}

/// Applies owner-only (`0600`) file permissions on Unix; no-op on Windows where NTFS ACLs
/// on `%LOCALAPPDATA%` already scope files to the current user.
pub fn set_private_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_creates_and_overwrites_target() {
        let dir =
            env::temp_dir().join(format!("nimble-platform-paths-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("nested").join("sample.json");

        write_file_atomic(&file, b"{\"v\":1}").expect("initial write");
        assert_eq!(fs::read(&file).expect("read 1"), b"{\"v\":1}");

        write_file_atomic(&file, b"{\"v\":2}").expect("overwrite");
        assert_eq!(fs::read(&file).expect("read 2"), b"{\"v\":2}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_app_data_dir_prefers_fallback_when_env_unset() {
        if env::var_os(PROFILE_DIR_ENV).is_none() {
            let expected = PathBuf::from("/tmp/nimble-fallback-test");
            let resolved =
                resolve_app_data_dir(Some(expected.clone())).expect("resolve with fallback");
            assert_eq!(resolved, expected);
        }
    }
}
