use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const APP_IDENTIFIER: &str = "io.github.itzevhyx.nimble";
pub const PROFILE_DIR_ENV: &str = "NIMBLE_PROFILE_DIR";

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Sensitive Nimble-owned profile file names that should always be created with
/// owner-only permissions even when written through the generic atomic helper.
const PRIVATE_PROFILE_FILENAMES: &[&str] = &[
    "passwords.vault.json",
    ".vault.key",
    "session.json",
    "history.json",
    "downloads.json",
    "site_permissions.json",
    "shields.json",
    "quick_sites.json",
    "pinned_projects.json",
    "preferences.json",
    "updater-state.json",
    "session_cookies.enc",
    "persistent_cookies.enc",
    "session_cookies.json",
    "session_cookies.vault.json",
];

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

/// Returns `true` when `meta` describes a symbolic link or (on Windows) a reparse point
/// such as a junction or mount point. Callers must never modify permissions on or recurse
/// through links/reparse points.
pub fn is_symlink_or_reparse_point(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// Returns `true` when `meta` describes a regular file with more than one hard link
/// (`nlink > 1` on Unix, `nNumberOfLinks > 1` on Windows). Callers must never chmod/re-ACL
/// or trust hard-linked sensitive files because doing so can affect or expose unrelated paths.
pub fn is_hard_linked_file(path: &Path, meta: &fs::Metadata) -> bool {
    if is_symlink_or_reparse_point(meta) || !meta.file_type().is_file() {
        return false;
    }

    #[cfg(unix)]
    {
        let _ = path;
        use std::os::unix::fs::MetadataExt;
        meta.nlink() > 1
    }

    #[cfg(target_os = "windows")]
    {
        windows_acl::is_hard_linked_file_windows(path).unwrap_or(false)
    }

    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = path;
        false
    }
}

/// Returns `true` when `path` is an existing real (non-symlink/non-reparse) directory that
/// already has owner-only permissions and is usable by the current user (`0o700` owned by the
/// effective UID on Unix, protected per-user NTFS DACL on Windows).
pub fn is_dir_already_private_and_usable(path: &Path) -> io::Result<bool> {
    let lmeta = fs::symlink_metadata(path)?;
    if is_symlink_or_reparse_point(&lmeta) || !lmeta.file_type().is_dir() {
        return Ok(false);
    }

    #[cfg(unix)]
    {
        Ok(unix_perms::is_metadata_already_private(&lmeta, 0o700))
    }

    #[cfg(target_os = "windows")]
    {
        windows_acl::is_dir_private_and_usable_windows(path)
    }

    #[cfg(not(any(unix, target_os = "windows")))]
    {
        Ok(true)
    }
}

/// Outcome of ensuring a single private directory exists without modifying ancestors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateDirStatus {
    Created,
    ExistingDir,
    SkippedSymlink,
}

/// Creates a single directory with owner-only permissions from creation time
/// (`0o700` on Unix via `DirBuilderExt::mode`, protected per-user NTFS DACL on Windows
/// via `CreateDirectoryW` + `SECURITY_ATTRIBUTES`).
///
/// The parent directory must already exist. Existing ancestor directories are never modified.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }

    #[cfg(target_os = "windows")]
    {
        windows_acl::create_private_dir_windows(path)
    }

    #[cfg(not(any(unix, target_os = "windows")))]
    {
        fs::create_dir(path)
    }
}

/// Ensures a single directory exists without following symlinks and without altering any
/// ancestor directory permissions.
///
/// If `path` does not exist, it is created with owner-only permissions. If it already exists
/// as a symlink/reparse point, returns `Ok(PrivateDirStatus::SkippedSymlink)` without touching
/// the link target. If it exists as a non-directory regular file, returns an error.
pub fn ensure_private_dir(path: &Path) -> io::Result<PrivateDirStatus> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse_point(&meta) {
                return Ok(PrivateDirStatus::SkippedSymlink);
            }
            if meta.file_type().is_dir() {
                return Ok(PrivateDirStatus::ExistingDir);
            }
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "target directory path exists and is not a directory",
            ))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => match create_private_dir(path) {
            Ok(()) => Ok(PrivateDirStatus::Created),
            Err(create_err) if create_err.kind() == io::ErrorKind::AlreadyExists => {
                let meta = fs::symlink_metadata(path)?;
                if is_symlink_or_reparse_point(&meta) {
                    Ok(PrivateDirStatus::SkippedSymlink)
                } else if meta.file_type().is_dir() {
                    Ok(PrivateDirStatus::ExistingDir)
                } else {
                    Err(create_err)
                }
            }
            Err(create_err) => Err(create_err),
        },
        Err(err) => Err(err),
    }
}

/// Ensures an existing real directory has owner-only permissions (`0o700` on Unix, protected
/// per-user NTFS DACL on Windows) without following symlinks or reparse points.
///
/// Returns `Ok(true)` if permissions were modified, or `Ok(false)` if the directory was
/// already private (avoiding unnecessary repeated `chmod`/`SetSecurityInfo` calls).
pub fn ensure_private_dir_permissions(path: &Path) -> io::Result<bool> {
    let lmeta = fs::symlink_metadata(path)?;
    if is_symlink_or_reparse_point(&lmeta) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to modify permissions on a symlink or reparse point",
        ));
    }
    if !lmeta.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path is not a directory",
        ));
    }

    #[cfg(unix)]
    {
        unix_perms::fchmod_verified_dir(path, &lmeta, 0o700)
    }

    #[cfg(target_os = "windows")]
    {
        windows_acl::set_private_acl_windows(path, true)
    }

    #[cfg(not(any(unix, target_os = "windows")))]
    {
        Ok(false)
    }
}

/// Applies owner-only (`0o700` on Unix, protected per-user NTFS DACL on Windows) permissions
/// to an existing real directory without following symlinks or reparse points.
pub fn set_private_dir_permissions(path: &Path) -> io::Result<()> {
    let _ = ensure_private_dir_permissions(path)?;
    Ok(())
}

/// Ensures an existing regular file has owner-only permissions (`0o600` on Unix, protected
/// per-user NTFS DACL on Windows) without following symlinks, reparse points, or hard links.
///
/// Returns `Ok(true)` if permissions were modified, or `Ok(false)` if the file was already
/// private (avoiding unnecessary repeated `chmod`/`SetSecurityInfo` calls).
pub fn ensure_private_file_permissions(path: &Path) -> io::Result<bool> {
    let lmeta = fs::symlink_metadata(path)?;
    if is_symlink_or_reparse_point(&lmeta) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to modify permissions on a symlink or reparse point",
        ));
    }
    if !lmeta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path is not a regular file",
        ));
    }
    if is_hard_linked_file(path, &lmeta) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to modify permissions on a hard-linked file",
        ));
    }

    #[cfg(unix)]
    {
        unix_perms::fchmod_verified_file(path, &lmeta, 0o600)
    }

    #[cfg(target_os = "windows")]
    {
        windows_acl::set_private_acl_windows(path, false)
    }

    #[cfg(not(any(unix, target_os = "windows")))]
    {
        Ok(false)
    }
}

/// Applies owner-only (`0o600` on Unix, protected per-user NTFS DACL on Windows) permissions
/// to an existing regular file without following symlinks, reparse points, or hard links.
pub fn set_private_file_permissions_checked(path: &Path) -> io::Result<()> {
    let _ = ensure_private_file_permissions(path)?;
    Ok(())
}

/// Applies owner-only executable (`0o700` on Unix, protected per-user NTFS DACL on Windows)
/// permissions to an existing regular file (such as the Linux WebKit web-extension shared
/// library) without following symlinks, reparse points, or hard links.
pub fn set_private_executable_file_permissions_checked(path: &Path) -> io::Result<()> {
    let lmeta = fs::symlink_metadata(path)?;
    if is_symlink_or_reparse_point(&lmeta) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to modify permissions on a symlink or reparse point",
        ));
    }
    if !lmeta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path is not a regular file",
        ));
    }
    if is_hard_linked_file(path, &lmeta) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to modify permissions on a hard-linked file",
        ));
    }

    #[cfg(unix)]
    {
        let _ = unix_perms::fchmod_verified_file(path, &lmeta, 0o700)?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = windows_acl::set_private_acl_windows(path, false)?;
        Ok(())
    }

    #[cfg(not(any(unix, target_os = "windows")))]
    {
        Ok(())
    }
}

/// Applies owner-only (`0600` on Unix, protected per-user NTFS DACL on Windows) permissions
/// to an existing regular file without following symlinks, ignoring errors for best-effort
/// callers.
pub fn set_private_file_permissions(path: &Path) {
    let _ = set_private_file_permissions_checked(path);
}

fn should_default_private_permissions(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    PRIVATE_PROFILE_FILENAMES.contains(&name)
        || ((name.starts_with("session_cookies.") || name.starts_with("persistent_cookies."))
            && !name.ends_with(".tmp"))
}

/// Writes `bytes` atomically to `path` via a unique sibling temp file + sync + rename.
///
/// For known Nimble sensitive profile files, the temp file is created directly with owner-only
/// permissions (`0o600` on Unix, protected per-user NTFS DACL on Windows) before any sensitive
/// bytes are written.
///
/// Never deletes the previous destination before renaming: if atomic replacement fails, any
/// existing destination file is preserved intact and the temporary file is cleaned up.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if should_default_private_permissions(path) {
        return write_private_file_atomic(path, bytes);
    }
    write_file_atomic_inner(path, bytes, false)
}

/// Writes `bytes` atomically to `path` with owner-only permissions from file creation time
/// (`0o600` on Unix via `OpenOptionsExt::mode`, protected per-user NTFS DACL on Windows
/// via `CreateFileW` + `SECURITY_ATTRIBUTES`).
///
/// Refuses to overwrite a destination that is a symbolic link, reparse point, or hard link,
/// and never changes permissions on pre-existing ancestor directories.
pub fn write_private_file_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if is_symlink_or_reparse_point(&meta) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to write sensitive file through a symlink or reparse point",
            ));
        }
        if is_hard_linked_file(path, &meta) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to overwrite a hard-linked sensitive file",
            ));
        }
    }
    write_file_atomic_inner(path, bytes, true)
}

fn write_file_atomic_inner(path: &Path, bytes: &[u8], private_mode: bool) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("target path has no parent directory"))?;
    if fs::symlink_metadata(parent).is_err() {
        fs::create_dir_all(parent)?;
    }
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
    let mut file = create_new_temp_file(&tmp_path, private_mode)?;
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

fn create_new_temp_file(tmp_path: &Path, private_mode: bool) -> io::Result<File> {
    #[cfg(target_os = "windows")]
    if private_mode {
        return windows_acl::create_private_file_windows(tmp_path);
    }

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    if private_mode {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(tmp_path)?;

    #[cfg(unix)]
    if private_mode {
        use std::os::unix::fs::PermissionsExt;
        if let Err(err) = file.set_permissions(fs::Permissions::from_mode(0o600)) {
            drop(file);
            let _ = fs::remove_file(tmp_path);
            return Err(err);
        }
    }

    Ok(file)
}

fn replace_file(tmp_path: &Path, dest_path: &Path) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        const ERROR_ACCESS_DENIED: i32 = 5;
        const ERROR_SHARING_VIOLATION: i32 = 32;
        const RETRY_DELAYS_MS: [u64; 6] = [10, 25, 50, 100, 200, 350];

        let mut last_err = match fs::rename(tmp_path, dest_path) {
            Ok(()) => return Ok(()),
            Err(err) => err,
        };
        let mut repaired_dest = false;
        for delay_ms in RETRY_DELAYS_MS {
            let raw = last_err.raw_os_error();
            let dest_meta = fs::symlink_metadata(dest_path).ok();
            let dest_is_dir = dest_meta
                .as_ref()
                .is_some_and(|meta| meta.file_type().is_dir());
            let transient = raw == Some(ERROR_SHARING_VIOLATION)
                || (raw == Some(ERROR_ACCESS_DENIED) && !dest_is_dir);
            if !transient {
                return Err(last_err);
            }
            if raw == Some(ERROR_ACCESS_DENIED)
                && !repaired_dest
                && let Some(meta) = dest_meta.as_ref()
                && !is_symlink_or_reparse_point(meta)
                && meta.file_type().is_file()
                && !is_hard_linked_file(dest_path, meta)
            {
                repaired_dest = true;
                if meta.permissions().readonly() {
                    let mut perms = meta.permissions();
                    // Windows-only: clears FILE_ATTRIBUTE_READONLY (not Unix mode bits);
                    // the private NTFS DACL is immediately enforced below.
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(dest_path, perms);
                }
                let _ = windows_acl::set_private_acl_windows(dest_path, false);
            }
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            match fs::rename(tmp_path, dest_path) {
                Ok(()) => return Ok(()),
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }

    #[cfg(not(target_os = "windows"))]
    {
        fs::rename(tmp_path, dest_path)
    }
}

/// Validates a Windows SID string (`S-1-...`) and builds a protected per-user SDDL string
/// granting Full Access (`FA`) strictly to `LOCAL SYSTEM` (`SY`) and the current user SID,
/// with inheritance blocked (`D:P`).
///
/// For directories, ACEs include `OICI` (Object Inherit + Container Inherit) so newly created
/// children inherit the user-only policy automatically.
pub fn build_windows_private_sddl(user_sid: &str, is_dir: bool) -> Result<String, String> {
    if !is_valid_windows_sid_string(user_sid)
        || matches!(
            user_sid,
            "S-1-1-0" | "S-1-5-7" | "S-1-5-11" | "S-1-5-32-545"
        )
    {
        return Err("invalid or overly broad Windows user SID".to_string());
    }
    let inherit = if is_dir { "OICI" } else { "" };
    if user_sid == "S-1-5-18" {
        return Ok(format!("D:P(A;{inherit};FA;;;SY)"));
    }
    Ok(format!(
        "D:P(A;{inherit};FA;;;SY)(A;{inherit};FA;;;{user_sid})"
    ))
}

/// Validates whether a Windows DACL SDDL string represents a protected per-user ACL that
/// blocks inheritance (`P`), grants access solely to `LOCAL SYSTEM` (`SY`/`S-1-5-18`) and
/// `user_sid`, has no deny ACEs blocking the current user, and grants `user_sid` effective
/// full access (with `OICI` inheritance flags when `require_dir_inherit` is true).
pub fn is_windows_dacl_sddl_private(sddl: &str, user_sid: &str, require_dir_inherit: bool) -> bool {
    if !is_valid_windows_sid_string(user_sid)
        || matches!(
            user_sid,
            "S-1-1-0" | "S-1-5-7" | "S-1-5-11" | "S-1-5-32-545"
        )
    {
        return false;
    }
    let Some(rest) = sddl.strip_prefix("D:") else {
        return false;
    };
    let Some(first_ace_idx) = rest.find('(') else {
        return false;
    };
    let flags = &rest[..first_ace_idx];
    if !flags.contains('P') {
        return false;
    }

    let mut remaining = &rest[first_ace_idx..];
    let mut user_has_full_access = false;

    while !remaining.is_empty() {
        let Some(after_open) = remaining.strip_prefix('(') else {
            return false;
        };
        let Some(close_idx) = after_open.find(')') else {
            return false;
        };
        let ace = &after_open[..close_idx];
        remaining = &after_open[close_idx + 1..];

        let fields: Vec<&str> = ace.split(';').collect();
        if fields.len() != 6 {
            return false;
        }
        let ace_type = fields[0];
        let ace_flags = fields[1];
        let rights = fields[2];
        let trustee = fields[5];

        match ace_type {
            "A" => {
                let is_system = trustee == "SY" || trustee == "S-1-5-18";
                let is_local_admin_alias = trustee == "LA"
                    && user_sid.starts_with("S-1-5-21-")
                    && user_sid.ends_with("-500");
                let is_user = trustee == user_sid
                    || (user_sid == "S-1-5-18" && is_system)
                    || is_local_admin_alias;
                if !is_system && !is_user {
                    return false;
                }
                if is_user {
                    let inherit_only = ace_flags.contains("IO");
                    let grants_full = rights.contains("FA")
                        || rights.contains("GA")
                        || rights.eq_ignore_ascii_case("0x1f01ff");
                    let inherit_ok = !require_dir_inherit
                        || (ace_flags.contains("OI") && ace_flags.contains("CI"));
                    if !inherit_only && grants_full && inherit_ok {
                        user_has_full_access = true;
                    }
                }
            }
            "D" => {
                let is_local_admin_alias = trustee == "LA"
                    && user_sid.starts_with("S-1-5-21-")
                    && user_sid.ends_with("-500");
                if trustee == user_sid
                    || is_local_admin_alias
                    || trustee == "WD"
                    || trustee == "S-1-1-0"
                    || trustee == "AU"
                    || trustee == "S-1-5-11"
                    || (user_sid == "S-1-5-18" && (trustee == "SY" || trustee == "S-1-5-18"))
                {
                    return false;
                }
            }
            _ => return false,
        }
    }

    user_has_full_access
}

fn is_valid_windows_sid_string(sid: &str) -> bool {
    if sid.len() > 184 || !sid.starts_with("S-1-") {
        return false;
    }
    let mut parts = sid.split('-');
    if parts.next() != Some("S") || parts.next() != Some("1") {
        return false;
    }
    let rest: Vec<&str> = parts.collect();
    if rest.len() < 2 {
        return false;
    }
    rest.iter()
        .all(|seg| !seg.is_empty() && seg.len() <= 20 && seg.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(unix)]
mod unix_perms {
    use std::fs::{self, File};
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::Path;

    fn current_euid() -> u32 {
        unsafe extern "C" {
            fn geteuid() -> u32;
        }
        // SAFETY: POSIX `geteuid` has no preconditions and always succeeds.
        unsafe { geteuid() }
    }

    pub(super) fn is_metadata_already_private(meta: &fs::Metadata, expected_mode: u32) -> bool {
        (meta.permissions().mode() & 0o777) == expected_mode && meta.uid() == current_euid()
    }

    pub(super) fn fchmod_verified_dir(
        path: &Path,
        expected: &fs::Metadata,
        mode: u32,
    ) -> io::Result<bool> {
        if is_metadata_already_private(expected, mode) {
            return Ok(false);
        }
        let dir_fd = File::open(path)?;
        let actual = dir_fd.metadata()?;
        if !actual.file_type().is_dir()
            || actual.dev() != expected.dev()
            || actual.ino() != expected.ino()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "directory identity changed before permission update",
            ));
        }
        if is_metadata_already_private(&actual, mode) {
            return Ok(false);
        }
        dir_fd.set_permissions(fs::Permissions::from_mode(mode))?;
        Ok(true)
    }

    pub(super) fn fchmod_verified_file(
        path: &Path,
        expected: &fs::Metadata,
        mode: u32,
    ) -> io::Result<bool> {
        if expected.nlink() > 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to modify permissions on a hard-linked file",
            ));
        }
        if is_metadata_already_private(expected, mode) {
            return Ok(false);
        }
        let file_fd = File::open(path)?;
        let actual = file_fd.metadata()?;
        if !actual.file_type().is_file()
            || actual.dev() != expected.dev()
            || actual.ino() != expected.ino()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "file identity changed before permission update",
            ));
        }
        if actual.nlink() > 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to modify permissions on a hard-linked file",
            ));
        }
        if is_metadata_already_private(&actual, mode) {
            return Ok(false);
        }
        file_fd.set_permissions(fs::Permissions::from_mode(mode))?;
        Ok(true)
    }
}

#[cfg(target_os = "windows")]
mod windows_acl {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::path::Path;
    use std::ptr;

    use super::{build_windows_private_sddl, is_windows_dacl_sddl_private};

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER_INFO_CLASS: u32 = 1;
    const SDDL_REVISION_1: u32 = 1;
    const SE_FILE_OBJECT: u32 = 1;
    const DACL_SECURITY_INFORMATION: u32 = 0x0000_0004;
    const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    const READ_CONTROL: u32 = 0x0002_0000;
    const WRITE_DAC: u32 = 0x0004_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const FILE_SHARE_DELETE: u32 = 0x0000_0004;
    const CREATE_NEW: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

    #[repr(C)]
    struct SecurityAttributes {
        n_length: u32,
        lp_security_descriptor: *mut c_void,
        b_inherit_handle: i32,
    }

    #[repr(C)]
    struct SidAndAttributes {
        sid: *mut c_void,
        attributes: u32,
    }

    #[repr(C)]
    struct TokenUser {
        user: SidAndAttributes,
    }

    #[repr(C)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    #[repr(C)]
    struct ByHandleFileInformation {
        dw_file_attributes: u32,
        ft_creation_time: FileTime,
        ft_last_access_time: FileTime,
        ft_last_write_time: FileTime,
        dw_volume_serial_number: u32,
        n_file_size_high: u32,
        n_file_size_low: u32,
        n_number_of_links: u32,
        n_file_index_high: u32,
        n_file_index_low: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(h_object: *mut c_void) -> i32;
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
        fn CreateDirectoryW(
            lp_path_name: *const u16,
            lp_security_attributes: *const SecurityAttributes,
        ) -> i32;
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *const SecurityAttributes,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: *mut c_void,
        ) -> *mut c_void;
        fn GetFileInformationByHandle(
            h_file: *mut c_void,
            lp_file_information: *mut ByHandleFileInformation,
        ) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(
            process_handle: *mut c_void,
            desired_access: u32,
            token_handle: *mut *mut c_void,
        ) -> i32;
        fn GetTokenInformation(
            token_handle: *mut c_void,
            token_information_class: u32,
            token_information: *mut c_void,
            token_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
        fn ConvertSidToStringSidW(sid: *mut c_void, string_sid: *mut *mut u16) -> i32;
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            string_security_descriptor: *const u16,
            string_sd_revision: u32,
            security_descriptor: *mut *mut c_void,
            security_descriptor_size: *mut u32,
        ) -> i32;
        fn GetSecurityDescriptorDacl(
            p_security_descriptor: *mut c_void,
            lpb_dacl_present: *mut i32,
            p_dacl: *mut *mut c_void,
            lpb_dacl_defaulted: *mut i32,
        ) -> i32;
        fn GetSecurityInfo(
            handle: *mut c_void,
            object_type: u32,
            security_info: u32,
            ppsid_owner: *mut *mut c_void,
            ppsid_group: *mut *mut c_void,
            pp_dacl: *mut *mut c_void,
            pp_sacl: *mut *mut c_void,
            pp_security_descriptor: *mut *mut c_void,
        ) -> u32;
        fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
            security_descriptor: *mut c_void,
            requested_string_sd_revision: u32,
            security_information: u32,
            string_security_descriptor: *mut *mut u16,
            string_security_descriptor_len: *mut u32,
        ) -> i32;
        fn SetSecurityInfo(
            handle: *mut c_void,
            object_type: u32,
            security_info: u32,
            psid_owner: *mut c_void,
            psid_group: *mut c_void,
            p_dacl: *mut c_void,
            p_sacl: *mut c_void,
        ) -> u32;
    }

    struct HandleGuard(*mut c_void);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                // SAFETY: Valid Win32 handle owned by this guard.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    struct LocalMemGuard(*mut c_void);

    impl Drop for LocalMemGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Buffer allocated via LocalAlloc by Win32 security APIs.
                unsafe {
                    LocalFree(self.0);
                }
            }
        }
    }

    fn encode_wide_null(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    fn current_user_sid_string() -> io::Result<String> {
        let mut token: *mut c_void = ptr::null_mut();
        // SAFETY: Querying the current process token with TOKEN_QUERY.
        let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let _token_guard = HandleGuard(token);

        let mut needed: u32 = 0;
        // SAFETY: First call queries required buffer size for TokenUser.
        let _ = unsafe {
            GetTokenInformation(
                token,
                TOKEN_USER_INFO_CLASS,
                ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        let last = io::Error::last_os_error();
        if needed == 0 || last.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
            return Err(last);
        }

        let mut buf = vec![0u8; needed as usize];
        // SAFETY: Buffer is sized to `needed` bytes as reported by GetTokenInformation.
        let ok = unsafe {
            GetTokenInformation(
                token,
                TOKEN_USER_INFO_CLASS,
                buf.as_mut_ptr().cast::<c_void>(),
                needed,
                &mut needed,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: `buf` starts with a properly populated `TokenUser` struct from Windows.
        let sid_ptr = unsafe { (*(buf.as_ptr().cast::<TokenUser>())).user.sid };
        if sid_ptr.is_null() {
            return Err(io::Error::other("process token returned null user SID"));
        }

        let mut wide_sid: *mut u16 = ptr::null_mut();
        // SAFETY: Converting a valid SID pointer returned by GetTokenInformation.
        if unsafe { ConvertSidToStringSidW(sid_ptr, &mut wide_sid) } == 0 || wide_sid.is_null() {
            return Err(io::Error::last_os_error());
        }
        let _sid_guard = LocalMemGuard(wide_sid.cast::<c_void>());

        let mut len = 0usize;
        // SAFETY: `wide_sid` is a NUL-terminated UTF-16 string allocated by Windows.
        unsafe {
            while *wide_sid.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(wide_sid, len);
            String::from_utf16(slice)
                .map_err(|_| io::Error::other("Windows user SID contained invalid UTF-16"))
        }
    }

    fn build_private_security_descriptor(is_dir: bool) -> io::Result<LocalMemGuard> {
        let user_sid = current_user_sid_string()?;
        let sddl = build_windows_private_sddl(&user_sid, is_dir).map_err(io::Error::other)?;
        let wide_sddl: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
        let mut sd: *mut c_void = ptr::null_mut();
        let mut sd_size: u32 = 0;
        // SAFETY: Passing a NUL-terminated UTF-16 SDDL string to Win32 API.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide_sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                &mut sd_size,
            )
        };
        if ok == 0 || sd.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(LocalMemGuard(sd))
    }

    pub(super) fn create_private_dir_windows(path: &Path) -> io::Result<()> {
        let sd_guard = build_private_security_descriptor(true)?;
        let sa = SecurityAttributes {
            n_length: std::mem::size_of::<SecurityAttributes>() as u32,
            lp_security_descriptor: sd_guard.0,
            b_inherit_handle: 0,
        };
        let wide_path = encode_wide_null(path);
        // SAFETY: `wide_path` is NUL-terminated and `sd_guard` outlives `CreateDirectoryW`.
        let ok = unsafe { CreateDirectoryW(wide_path.as_ptr(), &sa) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn create_private_file_windows(path: &Path) -> io::Result<File> {
        let sd_guard = build_private_security_descriptor(false)?;
        let sa = SecurityAttributes {
            n_length: std::mem::size_of::<SecurityAttributes>() as u32,
            lp_security_descriptor: sd_guard.0,
            b_inherit_handle: 0,
        };
        let wide_path = encode_wide_null(path);
        // SAFETY: `wide_path` is NUL-terminated and `sd_guard` outlives `CreateFileW`.
        // `CREATE_NEW` atomically fails if the path already exists (preventing symlink or
        // reparse-point following) and applies the protected per-user DACL at creation time.
        let handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                &sa,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `handle` is a newly created valid Win32 file handle owned exclusively by this
        // function; transferring ownership to `File` guarantees `CloseHandle` on drop.
        Ok(unsafe { File::from_raw_handle(handle) })
    }

    fn apply_private_dacl_to_handle(handle: *mut c_void, is_dir: bool) -> io::Result<()> {
        let sd_guard = build_private_security_descriptor(is_dir)?;
        let mut dacl_present: i32 = 0;
        let mut dacl_ptr: *mut c_void = ptr::null_mut();
        let mut dacl_defaulted: i32 = 0;
        // SAFETY: `sd_guard.0` is a valid security descriptor owned by `sd_guard`.
        let ok = unsafe {
            GetSecurityDescriptorDacl(
                sd_guard.0,
                &mut dacl_present,
                &mut dacl_ptr,
                &mut dacl_defaulted,
            )
        };
        if ok == 0 || dacl_present == 0 || dacl_ptr.is_null() {
            return Err(io::Error::other(
                "failed to extract protected DACL from Windows security descriptor",
            ));
        }

        // SAFETY: `handle` is an open file/dir handle with WRITE_DAC, and `dacl_ptr`
        // remains valid until `sd_guard` is dropped after this call returns.
        let status = unsafe {
            SetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                dacl_ptr,
                ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        Ok(())
    }

    fn query_handle_file_info(handle: *mut c_void) -> io::Result<ByHandleFileInformation> {
        let mut info = ByHandleFileInformation {
            dw_file_attributes: 0,
            ft_creation_time: FileTime {
                dw_low_date_time: 0,
                dw_high_date_time: 0,
            },
            ft_last_access_time: FileTime {
                dw_low_date_time: 0,
                dw_high_date_time: 0,
            },
            ft_last_write_time: FileTime {
                dw_low_date_time: 0,
                dw_high_date_time: 0,
            },
            dw_volume_serial_number: 0,
            n_file_size_high: 0,
            n_file_size_low: 0,
            n_number_of_links: 0,
            n_file_index_high: 0,
            n_file_index_low: 0,
        };
        // SAFETY: `handle` is an open handle from `CreateFileW`.
        if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info)
    }

    fn read_handle_dacl_sddl(handle: *mut c_void) -> io::Result<String> {
        let mut sd: *mut c_void = ptr::null_mut();
        // SAFETY: Querying DACL security descriptor on an open handle with READ_CONTROL.
        let status = unsafe {
            GetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut sd,
            )
        };
        if status != ERROR_SUCCESS || sd.is_null() {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let _sd_guard = LocalMemGuard(sd);

        let mut wide_sddl: *mut u16 = ptr::null_mut();
        // SAFETY: Converting valid security descriptor to NUL-terminated UTF-16 SDDL string.
        let ok = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut wide_sddl,
                ptr::null_mut(),
            )
        };
        if ok == 0 || wide_sddl.is_null() {
            return Err(io::Error::last_os_error());
        }
        let _sddl_guard = LocalMemGuard(wide_sddl.cast::<c_void>());

        let mut len = 0usize;
        // SAFETY: `wide_sddl` is a NUL-terminated UTF-16 string allocated by Windows.
        unsafe {
            while *wide_sddl.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(wide_sddl, len);
            String::from_utf16(slice)
                .map_err(|_| io::Error::other("Windows DACL SDDL contained invalid UTF-16"))
        }
    }

    pub(super) fn is_hard_linked_file_windows(path: &Path) -> io::Result<bool> {
        let wide_path = encode_wide_null(path);
        // SAFETY: Opening existing file metadata handle without following reparse points.
        let handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let _handle_guard = HandleGuard(handle);
        let info = query_handle_file_info(handle)?;
        if (info.dw_file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
            || (info.dw_file_attributes & FILE_ATTRIBUTE_DIRECTORY) != 0
        {
            return Ok(false);
        }
        Ok(info.n_number_of_links > 1)
    }

    pub(super) fn is_dir_private_and_usable_windows(path: &Path) -> io::Result<bool> {
        let wide_path = encode_wide_null(path);
        // SAFETY: Opening existing directory with READ_CONTROL without following reparse points.
        let handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                READ_CONTROL,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let _handle_guard = HandleGuard(handle);
        let info = query_handle_file_info(handle)?;
        if (info.dw_file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
            || (info.dw_file_attributes & FILE_ATTRIBUTE_DIRECTORY) == 0
        {
            return Ok(false);
        }
        let user_sid = current_user_sid_string()?;
        let sddl = read_handle_dacl_sddl(handle)?;
        Ok(is_windows_dacl_sddl_private(&sddl, &user_sid, false))
    }

    pub(super) fn set_private_acl_windows(path: &Path, expect_dir: bool) -> io::Result<bool> {
        let wide_path = encode_wide_null(path);
        let flags = if expect_dir {
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS
        } else {
            FILE_FLAG_OPEN_REPARSE_POINT
        };
        // First inspect with READ_CONTROL only so already-private objects skip WRITE_DAC and
        // SetSecurityInfo completely.
        // SAFETY: Opening existing file/dir without following reparse points.
        let read_handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                READ_CONTROL,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                flags,
                ptr::null_mut(),
            )
        };
        if read_handle != INVALID_HANDLE_VALUE && !read_handle.is_null() {
            let _read_guard = HandleGuard(read_handle);
            let info = query_handle_file_info(read_handle)?;
            if (info.dw_file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "refusing to modify ACL on a Windows reparse point or symlink",
                ));
            }
            let is_dir = (info.dw_file_attributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
            if is_dir != expect_dir {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "target file type changed before Windows ACL update",
                ));
            }
            if !expect_dir && info.n_number_of_links > 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "refusing to modify ACL on a hard-linked file",
                ));
            }
            if let (Ok(user_sid), Ok(sddl)) = (
                current_user_sid_string(),
                read_handle_dacl_sddl(read_handle),
            ) && is_windows_dacl_sddl_private(&sddl, &user_sid, expect_dir)
            {
                return Ok(false);
            }
        }

        // SAFETY: Opening existing file/dir without following reparse points.
        let handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                READ_CONTROL | WRITE_DAC,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                flags,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let _handle_guard = HandleGuard(handle);

        let info = query_handle_file_info(handle)?;
        if (info.dw_file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to modify ACL on a Windows reparse point or symlink",
            ));
        }
        let is_dir = (info.dw_file_attributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
        if is_dir != expect_dir {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "target file type changed before Windows ACL update",
            ));
        }
        if !expect_dir && info.n_number_of_links > 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to modify ACL on a hard-linked file",
            ));
        }

        apply_private_dacl_to_handle(handle, expect_dir)?;
        Ok(true)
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

    #[test]
    fn windows_private_sddl_formats_valid_sids_and_rejects_injection() {
        let dir_sddl =
            build_windows_private_sddl("S-1-5-21-3623811015-3361044348-30300820-1013", true)
                .expect("valid dir SDDL");
        assert_eq!(
            dir_sddl,
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;S-1-5-21-3623811015-3361044348-30300820-1013)"
        );

        let file_sddl =
            build_windows_private_sddl("S-1-5-21-3623811015-3361044348-30300820-1013", false)
                .expect("valid file SDDL");
        assert_eq!(
            file_sddl,
            "D:P(A;;FA;;;SY)(A;;FA;;;S-1-5-21-3623811015-3361044348-30300820-1013)"
        );

        let sys_sddl = build_windows_private_sddl("S-1-5-18", true).expect("system SID");
        assert_eq!(sys_sddl, "D:P(A;OICI;FA;;;SY)");

        assert!(build_windows_private_sddl("WD", true).is_err());
        assert!(build_windows_private_sddl("S-1-5-21-1000)(A;;FA;;;WD", true).is_err());
        assert!(build_windows_private_sddl("", false).is_err());

        let sid = "S-1-5-21-3623811015-3361044348-30300820-1013";
        assert!(is_windows_dacl_sddl_private(&dir_sddl, sid, true));
        assert!(is_windows_dacl_sddl_private(&file_sddl, sid, false));
        assert!(is_windows_dacl_sddl_private(
            &format!("D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})"),
            sid,
            true
        ));
        // Unprotected DACL (missing P) or broad trustee must be rejected.
        assert!(!is_windows_dacl_sddl_private(
            &format!("D:(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})"),
            sid,
            true
        ));
        assert!(!is_windows_dacl_sddl_private(
            &format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})(A;OICI;FR;;;WD)"),
            sid,
            true
        ));
        assert!(!is_windows_dacl_sddl_private(
            &format!("D:P(A;OICIIO;FA;;;{sid})"),
            sid,
            false
        ));
    }

    #[cfg(unix)]
    #[test]
    fn private_dir_and_file_primitives_enforce_owner_only_and_refuse_symlinks_and_hard_links() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let base = env::temp_dir().join(format!(
            "nimble-paths-priv-test-{}-{}",
            std::process::id(),
            TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("create disposable base");
        fs::set_permissions(&base, fs::Permissions::from_mode(0o755)).expect("set base 0755");

        let priv_dir = base.join("priv-dir");
        create_private_dir(&priv_dir).expect("create private dir");
        assert_eq!(
            fs::symlink_metadata(&priv_dir)
                .expect("stat priv_dir")
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        // Already-private dir skips redundant chmod and reports Ok(false).
        assert!(!ensure_private_dir_permissions(&priv_dir).expect("skip already-private dir"));
        assert!(is_dir_already_private_and_usable(&priv_dir).expect("usable private dir"));
        assert!(!is_dir_already_private_and_usable(&base).expect("0755 base not private"));

        // Ancestor base must remain untouched (0755).
        assert_eq!(
            fs::symlink_metadata(&base)
                .expect("stat base")
                .permissions()
                .mode()
                & 0o777,
            0o755
        );

        for name in [
            "passwords.vault.json",
            "session_cookies.enc",
            "persistent_cookies.enc",
        ] {
            let secret_file = priv_dir.join(name);
            write_file_atomic(&secret_file, b"{\"secret\":true}").expect("write sensitive file");
            assert_eq!(
                fs::symlink_metadata(&secret_file)
                    .expect("stat secret")
                    .permissions()
                    .mode()
                    & 0o777,
                0o600,
                "expected 0600 for {name}"
            );
            assert!(
                !ensure_private_file_permissions(&secret_file).expect("skip already-private file"),
                "expected no redundant chmod for {name}"
            );
        }

        // Symlink and hard link to external file/dir must never be chmodded or overwritten.
        let external_dir = base.join("external-dir");
        fs::create_dir(&external_dir).expect("create external dir");
        fs::set_permissions(&external_dir, fs::Permissions::from_mode(0o755))
            .expect("set external dir 0755");
        let external_file = external_dir.join("keep.txt");
        fs::write(&external_file, b"keep-me").expect("write external file");
        fs::set_permissions(&external_file, fs::Permissions::from_mode(0o644))
            .expect("set external file 0644");

        let dir_link = priv_dir.join("dir-link");
        let file_link = priv_dir.join("file-link");
        let file_hard_link = priv_dir.join("file-hard-link");
        symlink(&external_dir, &dir_link).expect("symlink dir");
        symlink(&external_file, &file_link).expect("symlink file");
        fs::hard_link(&external_file, &file_hard_link).expect("hard link file");

        assert!(set_private_dir_permissions(&dir_link).is_err());
        assert!(set_private_file_permissions_checked(&file_link).is_err());
        assert!(write_private_file_atomic(&file_link, b"overwrite").is_err());
        assert!(set_private_file_permissions_checked(&file_hard_link).is_err());
        assert!(write_private_file_atomic(&file_hard_link, b"overwrite").is_err());
        assert_eq!(
            fs::symlink_metadata(&external_dir)
                .expect("stat external dir")
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert_eq!(
            fs::symlink_metadata(&external_file)
                .expect("stat external file")
                .permissions()
                .mode()
                & 0o777,
            0o644
        );
        assert_eq!(fs::read(&external_file).expect("read external"), b"keep-me");

        // Failed atomic replacement preserves existing target and cleans up temp files.
        let dest_dir = priv_dir.join("occupied-dir");
        fs::create_dir(&dest_dir).expect("create occupied dir");
        fs::write(dest_dir.join("existing.txt"), b"preserve-me").expect("write existing");
        assert!(write_file_atomic(&dest_dir, b"replacement").is_err());
        assert_eq!(
            fs::read(dest_dir.join("existing.txt")).expect("existing preserved"),
            b"preserve-me"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_private_dir_and_atomic_file_primitives_apply_protected_dacl_and_refuse_hard_links() {
        let base = env::temp_dir().join(format!(
            "nimble-paths-win-priv-test-{}-{}",
            std::process::id(),
            TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("create disposable base");

        let priv_dir = base.join("priv-dir");
        create_private_dir(&priv_dir).expect("create private dir on Windows");
        assert!(
            is_dir_already_private_and_usable(&priv_dir).expect("usable private dir on Windows")
        );
        assert!(
            !ensure_private_dir_permissions(&priv_dir)
                .expect("already-private dir should skip redundant SetSecurityInfo")
        );

        for name in [
            "preferences.json",
            "updater-state.json",
            "passwords.vault.json",
            "session_cookies.enc",
        ] {
            let secret_file = priv_dir.join(name);
            write_file_atomic(&secret_file, b"{\"v\":1}")
                .expect("initial private atomic write on Windows");
            assert_eq!(fs::read(&secret_file).expect("read v1"), b"{\"v\":1}");
            assert!(
                !ensure_private_file_permissions(&secret_file)
                    .expect("newly created private file should already have protected DACL"),
                "expected protected DACL from creation time for {name}"
            );

            write_file_atomic(&secret_file, b"{\"v\":2}")
                .expect("overwrite private atomic write on Windows");
            assert_eq!(fs::read(&secret_file).expect("read v2"), b"{\"v\":2}");
            assert!(
                !ensure_private_file_permissions(&secret_file)
                    .expect("overwritten private file should retain protected DACL"),
                "expected protected DACL after overwrite for {name}"
            );
        }

        // Hard-linked sensitive files must be rejected without modifying the external target.
        let external_file = base.join("external-keep.txt");
        fs::write(&external_file, b"keep-me").expect("write external file");
        let hard_link = priv_dir.join("hard-linked.json");
        fs::hard_link(&external_file, &hard_link).expect("create Windows hard link");
        assert!(set_private_file_permissions_checked(&hard_link).is_err());
        assert!(write_private_file_atomic(&hard_link, b"overwrite").is_err());
        assert_eq!(fs::read(&external_file).expect("read external"), b"keep-me");

        // Failed atomic replacement preserves existing occupied directory and cleans up temp files.
        let dest_dir = priv_dir.join("occupied-dir");
        fs::create_dir(&dest_dir).expect("create occupied dir");
        fs::write(dest_dir.join("existing.txt"), b"preserve-me").expect("write existing");
        assert!(write_private_file_atomic(&dest_dir, b"replacement").is_err());
        assert_eq!(
            fs::read(dest_dir.join("existing.txt")).expect("existing preserved"),
            b"preserve-me"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
