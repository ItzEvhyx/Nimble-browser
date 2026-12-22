use std::env;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::platform::paths::{
    APP_IDENTIFIER, PrivateDirStatus, create_private_dir, ensure_private_dir,
    ensure_private_dir_permissions, ensure_private_file_permissions,
    is_dir_already_private_and_usable, is_hard_linked_file, is_symlink_or_reparse_point,
};

const MAX_WALK_DEPTH: usize = 16;
const MAX_WALK_ENTRIES: usize = 50_000;

/// Exact set of sensitive Nimble-owned root files stored directly under `app_data_dir`.
pub const SENSITIVE_APP_DATA_FILES: &[&str] = &[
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
];

/// Nimble-owned subdirectories directly under `app_data_dir` (besides `profiles`).
const NIMBLE_OWNED_ROOT_SUBDIRS: &[&str] = &["wallpapers", "extensions"];

/// Entries that legitimately belong directly inside a Nimble-owned `app_data_dir` root.
/// Used to verify that an existing `NIMBLE_PROFILE_DIR` override directory is Nimble-owned
/// before tightening its permissions on upgrade.
const KNOWN_NIMBLE_ROOT_ENTRIES: &[&str] = &[
    "profiles",
    "wallpapers",
    "extensions",
    "web-extensions",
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
    "SingletonLock",
    "SingletonCookie",
    "SingletonSocket",
];

/// Exact set of key cookie and HSTS store paths under `profiles/default` that must never be
/// symlinks, reparse points, hard links, or non-regular files at startup.
pub const KEY_PROFILE_COOKIE_FILES: &[&str] = &[
    "session_cookies.enc",
    "persistent_cookies.enc",
    "session_cookies.json",
    "session_cookies.vault.json",
    "cookies",
    "cookies.sqlite",
    "cookies.sqlite-wal",
    "cookies.sqlite-shm",
    "cookies.sqlite-journal",
    ".cookies-migrated",
    "hsts-storage.sqlite",
    "hsts-storage.sqlite-wal",
    "hsts-storage.sqlite-shm",
    "hsts-storage.sqlite-journal",
];

/// Known entries inside a Nimble `profiles/default` directory (for safety validation when the
/// parent override directory itself was not recognized as exclusively Nimble-owned).
const KNOWN_PROFILE_SUBENTRIES: &[&str] = &[
    "session_cookies.enc",
    "persistent_cookies.enc",
    "session_cookies.json",
    "session_cookies.vault.json",
    "cookies",
    "cookies.sqlite",
    "cookies.sqlite-wal",
    "cookies.sqlite-shm",
    "cookies.sqlite-journal",
    ".cookies-migrated",
    "hsts-storage.sqlite",
    "hsts-storage.sqlite-wal",
    "hsts-storage.sqlite-shm",
    "hsts-storage.sqlite-journal",
    "favicons",
    "content-filters",
    "pdf-cache",
    "localstorage",
    "databases",
    "indexeddb",
    "mediakeys",
    "serviceworkers",
    "itp",
    "cache",
    "websitedata",
    "storage",
    "EBWebView",
];

/// Reason why `app_data_dir` itself was not chmodded / re-ACL'd.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootSkipReason {
    /// Target `app_data_dir` is a symlink or Windows reparse point.
    Symlink,
    /// Target `app_data_dir` points to a system, root, temp, home, or standard parent directory.
    ForbiddenSharedPath,
    /// Existing override directory contains unrelated files/subdirectories.
    UnrelatedExistingDir,
}

/// Structured summary returned by [`ensure_private_app_data_layout`] for diagnostics and testing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileSecurityReport {
    pub root_hardened: bool,
    pub root_skipped_reason: Option<RootSkipReason>,
    pub profile_dir_hardened: bool,
    pub hardened_dirs: usize,
    pub hardened_files: usize,
    pub already_private_dirs: usize,
    pub already_private_files: usize,
    pub skipped_symlinks: usize,
    pub skipped_hard_links: usize,
    pub walk_truncated: bool,
    pub errors: Vec<String>,
}

/// Ensures Nimble's app data root, `profiles/default`, and sensitive files exist and have
/// owner-only access on creation and upgrade (Unix `0700`/`0600`, Windows protected per-user
/// NTFS DACL).
///
/// Safety guarantees:
/// - Rejects forbidden system, root, temp, home, or shared parent directories BEFORE creating
///   any directory or descendant or modifying permissions.
/// - Rejects symbolic links and Windows reparse points at `app_data_dir`, `profiles`,
///   `profiles/default`, sensitive root files, and key cookie paths.
/// - Rejects hard links (`nlink > 1`) at sensitive root files and key cookie paths, and never
///   chmods/re-ACLs non-mandatory symlinks or hard links during tree hardening.
/// - Rejects startup when mandatory directories (`app_data_dir`, `profiles`, `profiles/default`)
///   or existing sensitive/cookie files cannot be secured, while preserving already-private
///   usable override directories with extra entries without modifying unrelated objects or
///   ancestor directories.
/// - Skips redundant `chmod`/`SetSecurityInfo` calls on already-private entries.
pub fn ensure_private_app_data_layout(
    app_data_dir: &Path,
) -> Result<ProfileSecurityReport, String> {
    if app_data_dir.as_os_str().is_empty() {
        return Err("app data directory path is empty".to_string());
    }
    if is_forbidden_system_or_shared_dir(app_data_dir) {
        return Err(
            "refusing to use forbidden system, shared, or home directory as app data root"
                .to_string(),
        );
    }

    let mut report = ProfileSecurityReport::default();
    let root_safe_to_harden: bool;
    let root_created: bool;

    match fs::symlink_metadata(app_data_dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = app_data_dir.parent()
                && !parent.as_os_str().is_empty()
                && fs::symlink_metadata(parent).is_err()
            {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create app data parent directory: {e}"))?;
            }
            create_private_dir(app_data_dir)
                .map_err(|e| format!("failed to create private app data directory: {e}"))?;
            report.root_hardened = true;
            report.hardened_dirs += 1;
            root_safe_to_harden = true;
            root_created = true;
        }
        Ok(meta) => {
            if is_symlink_or_reparse_point(&meta) {
                return Err(
                    "refusing to use symlink or reparse point as app data directory".to_string(),
                );
            }
            if !meta.file_type().is_dir() {
                return Err("app data directory path exists and is not a directory".to_string());
            }

            match evaluate_existing_root_safety(app_data_dir) {
                Ok(()) => {
                    root_safe_to_harden = true;
                }
                Err(RootSkipReason::ForbiddenSharedPath) => {
                    return Err(
                        "refusing to use forbidden system, shared, or home directory as app data root"
                            .to_string(),
                    );
                }
                Err(RootSkipReason::Symlink) => {
                    return Err(
                        "refusing to use symlink or reparse point as app data directory"
                            .to_string(),
                    );
                }
                Err(RootSkipReason::UnrelatedExistingDir) => {
                    // Never chmod an override directory that contains unrelated user entries.
                    // Accept it only when it is already private and usable by the current user.
                    let already_private = is_dir_already_private_and_usable(app_data_dir)
                        .map_err(|e| format!("failed to verify app data root permissions: {e}"))?;
                    if !already_private {
                        return Err(
                            "refusing to use non-private directory with unrelated entries as app data root"
                                .to_string(),
                        );
                    }
                    report.root_skipped_reason = Some(RootSkipReason::UnrelatedExistingDir);
                    report.already_private_dirs += 1;
                    root_safe_to_harden = false;
                }
            }
            root_created = false;
        }
        Err(err) => {
            return Err(format!("failed to inspect app data directory: {err}"));
        }
    }

    let profiles_dir = app_data_dir.join("profiles");
    let profile_dir = profiles_dir.join("default");

    // Pre-flight validation on existing roots: reject unsafe sensitive files, symlinked or
    // non-private mandatory subdirs, and unsafe key cookie paths BEFORE creating any missing
    // descendants or modifying permissions.
    if !root_created {
        validate_existing_sensitive_files(
            app_data_dir,
            SENSITIVE_APP_DATA_FILES,
            "sensitive file",
        )?;
        validate_existing_profiles_layout(&profiles_dir, &profile_dir, root_safe_to_harden)?;
    }

    // Harden an existing dedicated app data root (skipping chmod when already private).
    if !root_created && root_safe_to_harden {
        match ensure_private_dir_permissions(app_data_dir) {
            Ok(true) => {
                report.root_hardened = true;
                report.hardened_dirs += 1;
            }
            Ok(false) => {
                report.root_hardened = true;
                report.already_private_dirs += 1;
            }
            Err(err) => {
                return Err(format!("failed to restrict mandatory app data root: {err}"));
            }
        }
    }

    // 1. Ensure and secure `profiles` and `profiles/default` without following symlinks.
    match ensure_private_dir(&profiles_dir) {
        Ok(PrivateDirStatus::Created) => {
            report.hardened_dirs += 1;
        }
        Ok(PrivateDirStatus::SkippedSymlink) => {
            return Err(
                "refusing to use symlink or reparse point for profiles directory".to_string(),
            );
        }
        Ok(PrivateDirStatus::ExistingDir) => {
            if root_safe_to_harden || is_safe_existing_profiles_container(&profiles_dir) {
                match ensure_private_dir_permissions(&profiles_dir) {
                    Ok(true) => report.hardened_dirs += 1,
                    Ok(false) => report.already_private_dirs += 1,
                    Err(err) => {
                        return Err(format!("failed to restrict profiles directory: {err}"));
                    }
                }
            } else {
                let already_private = is_dir_already_private_and_usable(&profiles_dir)
                    .map_err(|e| format!("failed to verify profiles directory permissions: {e}"))?;
                if !already_private {
                    return Err(
                        "refusing to use non-private profiles directory with unrelated entries"
                            .to_string(),
                    );
                }
                report.already_private_dirs += 1;
            }
        }
        Err(err) => {
            return Err(format!("failed to prepare profiles directory: {err}"));
        }
    }

    let walk_profile_tree = match ensure_private_dir(&profile_dir) {
        Ok(PrivateDirStatus::Created) => {
            report.profile_dir_hardened = true;
            report.hardened_dirs += 1;
            false
        }
        Ok(PrivateDirStatus::SkippedSymlink) => {
            return Err(
                "refusing to use symlink or reparse point for default profile directory"
                    .to_string(),
            );
        }
        Ok(PrivateDirStatus::ExistingDir) => {
            if root_safe_to_harden || is_safe_existing_profile_dir(&profile_dir) {
                match ensure_private_dir_permissions(&profile_dir) {
                    Ok(true) => {
                        report.profile_dir_hardened = true;
                        report.hardened_dirs += 1;
                    }
                    Ok(false) => {
                        report.profile_dir_hardened = true;
                        report.already_private_dirs += 1;
                    }
                    Err(err) => {
                        return Err(format!(
                            "failed to restrict default profile directory: {err}"
                        ));
                    }
                }
                true
            } else {
                let already_private =
                    is_dir_already_private_and_usable(&profile_dir).map_err(|e| {
                        format!("failed to verify default profile directory permissions: {e}")
                    })?;
                if !already_private {
                    return Err(
                        "refusing to use non-private default profile directory with unrelated entries"
                            .to_string(),
                    );
                }
                report.already_private_dirs += 1;
                false
            }
        }
        Err(err) => {
            return Err(format!(
                "failed to prepare default profile directory: {err}"
            ));
        }
    };

    // 2. Harden exact known Nimble sensitive root files and key cookie paths (fail-closed on
    //    symlinks, hard links, non-regular files, or permission failures).
    harden_mandatory_files(
        app_data_dir,
        SENSITIVE_APP_DATA_FILES,
        "sensitive file",
        &mut report,
    )?;
    harden_mandatory_files(
        &profile_dir,
        KEY_PROFILE_COOKIE_FILES,
        "key cookie file",
        &mut report,
    )?;

    // 3. Walk `profiles/default` when safe to harden, skipping symlinks, hard links, already-
    //    private entries, and top-level key cookie files already handled above.
    if walk_profile_tree {
        harden_tree_no_follow(&profile_dir, true, &mut report);
    }

    // 4. Harden Nimble-owned subdirectories (`wallpapers`, `extensions`) only when the root is
    //    confirmed Nimble-owned.
    if root_safe_to_harden {
        for subdir_name in NIMBLE_OWNED_ROOT_SUBDIRS {
            let subdir = app_data_dir.join(subdir_name);
            match fs::symlink_metadata(&subdir) {
                Ok(meta) => {
                    if is_symlink_or_reparse_point(&meta) {
                        report.skipped_symlinks += 1;
                    } else if meta.file_type().is_dir() {
                        match ensure_private_dir_permissions(&subdir) {
                            Ok(true) => report.hardened_dirs += 1,
                            Ok(false) => report.already_private_dirs += 1,
                            Err(err) => report
                                .errors
                                .push(format!("failed to restrict {subdir_name} directory: {err}")),
                        }
                        harden_tree_no_follow(&subdir, false, &mut report);
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => report
                    .errors
                    .push(format!("failed to inspect {subdir_name} directory: {err}")),
            }
        }
    }

    Ok(report)
}

fn validate_existing_sensitive_files(
    dir: &Path,
    filenames: &[&str],
    label: &str,
) -> Result<(), String> {
    for filename in filenames {
        let file_path = dir.join(filename);
        match fs::symlink_metadata(&file_path) {
            Ok(meta) => {
                if is_symlink_or_reparse_point(&meta) {
                    return Err(format!(
                        "refusing to use symlink or reparse point for {label} `{filename}`"
                    ));
                }
                if !meta.file_type().is_file() {
                    return Err(format!(
                        "refusing to use non-regular {label} path `{filename}`"
                    ));
                }
                if is_hard_linked_file(&file_path, &meta) {
                    return Err(format!("refusing to use hard-linked {label} `{filename}`"));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(format!("failed to inspect {label} `{filename}`: {err}"));
            }
        }
    }
    Ok(())
}

fn validate_existing_profiles_layout(
    profiles_dir: &Path,
    profile_dir: &Path,
    root_safe_to_harden: bool,
) -> Result<(), String> {
    match fs::symlink_metadata(profiles_dir) {
        Ok(meta) => {
            if is_symlink_or_reparse_point(&meta) {
                return Err(
                    "refusing to use symlink or reparse point for profiles directory".to_string(),
                );
            }
            if !meta.file_type().is_dir() {
                return Err("profiles path exists and is not a directory".to_string());
            }
            if !root_safe_to_harden && !is_safe_existing_profiles_container(profiles_dir) {
                let already_private = is_dir_already_private_and_usable(profiles_dir)
                    .map_err(|e| format!("failed to verify profiles directory permissions: {e}"))?;
                if !already_private {
                    return Err(
                        "refusing to use non-private profiles directory with unrelated entries"
                            .to_string(),
                    );
                }
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("failed to inspect profiles directory: {err}")),
    }

    match fs::symlink_metadata(profile_dir) {
        Ok(meta) => {
            if is_symlink_or_reparse_point(&meta) {
                return Err(
                    "refusing to use symlink or reparse point for default profile directory"
                        .to_string(),
                );
            }
            if !meta.file_type().is_dir() {
                return Err("default profile path exists and is not a directory".to_string());
            }
            if !root_safe_to_harden && !is_safe_existing_profile_dir(profile_dir) {
                let already_private =
                    is_dir_already_private_and_usable(profile_dir).map_err(|e| {
                        format!("failed to verify default profile directory permissions: {e}")
                    })?;
                if !already_private {
                    return Err(
                        "refusing to use non-private default profile directory with unrelated entries"
                            .to_string(),
                    );
                }
            }
            validate_existing_sensitive_files(
                profile_dir,
                KEY_PROFILE_COOKIE_FILES,
                "key cookie file",
            )?;
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(format!(
                "failed to inspect default profile directory: {err}"
            ));
        }
    }

    Ok(())
}

fn harden_mandatory_files(
    dir: &Path,
    filenames: &[&str],
    label: &str,
    report: &mut ProfileSecurityReport,
) -> Result<(), String> {
    for filename in filenames {
        let file_path = dir.join(filename);
        match fs::symlink_metadata(&file_path) {
            Ok(meta) => {
                if is_symlink_or_reparse_point(&meta) {
                    return Err(format!(
                        "refusing to use symlink or reparse point for {label} `{filename}`"
                    ));
                }
                if !meta.file_type().is_file() {
                    return Err(format!(
                        "refusing to use non-regular {label} path `{filename}`"
                    ));
                }
                if is_hard_linked_file(&file_path, &meta) {
                    return Err(format!("refusing to use hard-linked {label} `{filename}`"));
                }
                match ensure_private_file_permissions(&file_path) {
                    Ok(true) => report.hardened_files += 1,
                    Ok(false) => report.already_private_files += 1,
                    Err(err) => {
                        return Err(format!("failed to restrict {label} `{filename}`: {err}"));
                    }
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(format!("failed to inspect {label} `{filename}`: {err}"));
            }
        }
    }
    Ok(())
}

/// Ensures a Nimble-owned subdirectory immediately under an existing parent (such as
/// `profile_dir/favicons` or `profile_dir/pdf-cache`) exists with owner-only permissions
/// without following symlinks and without altering its parent directory permissions.
pub fn ensure_private_child_dir(parent: &Path, child_name: &str) -> io::Result<PathBuf> {
    let parent_meta = fs::symlink_metadata(parent)?;
    if is_symlink_or_reparse_point(&parent_meta) || !parent_meta.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "parent directory is missing or is a symlink",
        ));
    }
    let child = parent.join(child_name);
    match ensure_private_dir(&child)? {
        PrivateDirStatus::Created => Ok(child),
        PrivateDirStatus::ExistingDir => {
            ensure_private_dir_permissions(&child)?;
            Ok(child)
        }
        PrivateDirStatus::SkippedSymlink => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to use symlinked Nimble child directory",
        )),
    }
}

/// Ensures Nimble's Linux web-extension directory (`<xdg_data_base>/com.nimble.browser/web-extensions`)
/// exists with owner-only permissions without ever modifying permissions on `xdg_data_base` or
/// following symlinks.
#[cfg(target_os = "linux")]
pub fn ensure_private_webext_dir(xdg_data_base: &Path) -> io::Result<PathBuf> {
    if fs::symlink_metadata(xdg_data_base).is_err() {
        fs::create_dir_all(xdg_data_base)?;
    }
    let app_dir = xdg_data_base.join("com.nimble.browser");
    match ensure_private_dir(&app_dir)? {
        PrivateDirStatus::Created => {}
        PrivateDirStatus::ExistingDir => {
            ensure_private_dir_permissions(&app_dir)?;
        }
        PrivateDirStatus::SkippedSymlink => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to use symlinked web-extension parent directory",
            ));
        }
    }
    ensure_private_child_dir(&app_dir, "web-extensions")
}

/// Walks `root` iteratively (bounded depth and entry count), tightening permissions on real
/// subdirectories (`0700`/ACL) and regular files (`0600`/ACL) while NEVER following symlinks,
/// Windows reparse points, or hard links, and skipping redundant `chmod`/`SetSecurityInfo`
/// on entries that are already private.
fn harden_tree_no_follow(
    root: &Path,
    skip_top_level_key_cookies: bool,
    report: &mut ProfileSecurityReport,
) {
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    let mut visited: usize = 0;

    while let Some((dir, depth)) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(it) => it,
            Err(err) => {
                report
                    .errors
                    .push(format!("failed to enumerate profile directory: {err}"));
                continue;
            }
        };

        for entry_res in entries {
            visited += 1;
            if visited > MAX_WALK_ENTRIES {
                report.walk_truncated = true;
                return;
            }

            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    report
                        .errors
                        .push(format!("failed to read profile directory entry: {err}"));
                    continue;
                }
            };
            if skip_top_level_key_cookies
                && depth == 0
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| KEY_PROFILE_COOKIE_FILES.contains(&name))
            {
                continue;
            }
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(err) => {
                    report
                        .errors
                        .push(format!("failed to stat profile entry: {err}"));
                    continue;
                }
            };

            if is_symlink_or_reparse_point(&meta) {
                report.skipped_symlinks += 1;
                continue;
            }

            if meta.file_type().is_dir() {
                match ensure_private_dir_permissions(&path) {
                    Ok(true) => report.hardened_dirs += 1,
                    Ok(false) => report.already_private_dirs += 1,
                    Err(err) => report
                        .errors
                        .push(format!("failed to restrict profile subdirectory: {err}")),
                }
                if depth + 1 < MAX_WALK_DEPTH {
                    stack.push((path, depth + 1));
                }
            } else if meta.file_type().is_file() {
                if is_hard_linked_file(&path, &meta) {
                    report.skipped_hard_links += 1;
                    continue;
                }
                match ensure_private_file_permissions(&path) {
                    Ok(true) => report.hardened_files += 1,
                    Ok(false) => report.already_private_files += 1,
                    Err(err) => report
                        .errors
                        .push(format!("failed to restrict profile file: {err}")),
                }
            }
        }
    }
}

fn evaluate_existing_root_safety(app_data_dir: &Path) -> Result<(), RootSkipReason> {
    if is_forbidden_system_or_shared_dir(app_data_dir) {
        return Err(RootSkipReason::ForbiddenSharedPath);
    }

    // Standard Nimble app data directory ending in our reverse-DNS bundle identifier is
    // unambiguously owned by Nimble.
    if app_data_dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name == APP_IDENTIFIER)
    {
        return Ok(());
    }

    // For override directories (`NIMBLE_PROFILE_DIR`), only harden the existing directory if it is
    // empty or contains exclusively recognized Nimble app-data entries.
    let entries = match fs::read_dir(app_data_dir) {
        Ok(it) => it,
        Err(_) => return Err(RootSkipReason::UnrelatedExistingDir),
    };

    for entry_res in entries {
        let Ok(entry) = entry_res else {
            return Err(RootSkipReason::UnrelatedExistingDir);
        };
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            return Err(RootSkipReason::UnrelatedExistingDir);
        };
        if !is_known_nimble_root_entry(&name) {
            return Err(RootSkipReason::UnrelatedExistingDir);
        }
    }

    Ok(())
}

fn is_known_nimble_root_entry(name: &str) -> bool {
    KNOWN_NIMBLE_ROOT_ENTRIES.contains(&name)
        || (name.starts_with('.') && name.contains(".tmp-"))
        || name.ends_with(".json.tmp")
}

fn is_safe_existing_profiles_container(profiles_dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(profiles_dir) else {
        return false;
    };
    for entry_res in entries {
        let Ok(entry) = entry_res else {
            return false;
        };
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            return false;
        };
        if name != "default" {
            return false;
        }
    }
    true
}

fn is_safe_existing_profile_dir(profile_dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(profile_dir) else {
        return false;
    };
    let mut saw_any = false;
    let mut saw_known = false;
    for entry_res in entries {
        let Ok(entry) = entry_res else {
            return false;
        };
        saw_any = true;
        if let Some(name) = entry.file_name().to_str()
            && KNOWN_PROFILE_SUBENTRIES.contains(&name)
        {
            saw_known = true;
        }
    }
    !saw_any || saw_known
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn paths_match(candidate: &Path, candidate_canon: Option<&Path>, forbidden: &Path) -> bool {
    let norm_forbidden = normalize_lexical(forbidden);
    if candidate == norm_forbidden {
        return true;
    }
    if let (Some(c_canon), Ok(f_canon)) = (candidate_canon, fs::canonicalize(forbidden))
        && c_canon == f_canon
    {
        return true;
    }
    false
}

/// Returns `true` if `path` matches a filesystem root, temp directory, user home directory,
/// standard XDG/OS data parent, or common user folder that Nimble must never chmod or re-ACL.
pub fn is_forbidden_system_or_shared_dir(path: &Path) -> bool {
    let norm = normalize_lexical(path);
    if norm.as_os_str().is_empty() || norm.parent().is_none() {
        return true;
    }

    let abs_norm = if path.is_relative() {
        env::current_dir()
            .ok()
            .map(|cwd| normalize_lexical(&cwd.join(path)))
    } else {
        None
    };
    if let Some(ref abs) = abs_norm
        && (abs.as_os_str().is_empty() || abs.parent().is_none())
    {
        return true;
    }

    let canon = fs::canonicalize(path).ok();
    if let Some(ref c) = canon
        && c.parent().is_none()
    {
        return true;
    }

    let mut forbidden: Vec<PathBuf> = vec![env::temp_dir()];

    #[cfg(unix)]
    {
        for static_dir in [
            "/",
            "/tmp",
            "/var",
            "/var/tmp",
            "/private",
            "/private/tmp",
            "/private/var",
            "/home",
            "/Users",
            "/root",
            "/etc",
            "/usr",
            "/opt",
            "/srv",
            "/mnt",
            "/media",
            "/run",
            "/dev",
            "/proc",
            "/sys",
            "/bin",
            "/sbin",
            "/lib",
            "/lib64",
            "/Applications",
            "/Library",
            "/System",
        ] {
            forbidden.push(PathBuf::from(static_dir));
        }
    }

    for env_key in [
        "HOME",
        "USERPROFILE",
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "XDG_RUNTIME_DIR",
        "LOCALAPPDATA",
        "APPDATA",
        "PROGRAMDATA",
        "PUBLIC",
        "SYSTEMROOT",
        "WINDIR",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "TMPDIR",
        "TEMP",
        "TMP",
    ] {
        if let Some(val) = env::var_os(env_key).filter(|v| !v.is_empty()) {
            forbidden.push(PathBuf::from(val));
        }
    }

    if let Some(home) = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
    {
        let home_path = PathBuf::from(home);
        for rel in [
            ".local",
            ".local/share",
            ".config",
            ".cache",
            "Library",
            "Library/Application Support",
            "Desktop",
            "Documents",
            "Downloads",
            "Pictures",
            "Videos",
            "Music",
        ] {
            forbidden.push(home_path.join(rel));
        }
    }

    forbidden.iter().any(|f| {
        paths_match(&norm, canon.as_deref(), f)
            || abs_norm
                .as_deref()
                .is_some_and(|abs| paths_match(abs, canon.as_deref(), f))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn disposable_dir(label: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "nimble-profile-sec-{label}-{}-{}",
            std::process::id(),
            TEST_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create disposable root");
        dir
    }

    #[test]
    fn forbidden_dir_check_blocks_root_temp_and_home() {
        assert!(is_forbidden_system_or_shared_dir(&env::temp_dir()));
        #[cfg(unix)]
        {
            assert!(is_forbidden_system_or_shared_dir(Path::new("/")));
            assert!(is_forbidden_system_or_shared_dir(Path::new("/tmp")));
            assert!(is_forbidden_system_or_shared_dir(Path::new("/home")));
        }
        if let Some(home) = env::var_os("HOME") {
            let home_path = PathBuf::from(home);
            assert!(is_forbidden_system_or_shared_dir(&home_path));
            assert!(is_forbidden_system_or_shared_dir(
                &home_path.join(".local").join("share")
            ));
            assert!(!is_forbidden_system_or_shared_dir(
                &home_path.join(".local").join("share").join(APP_IDENTIFIER)
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn fresh_creation_hardens_root_and_profile_without_touching_ancestors() {
        use std::os::unix::fs::PermissionsExt;

        let base = disposable_dir("fresh");
        let ancestor = base.join("shared-parent");
        fs::create_dir_all(&ancestor).expect("create ancestor");
        fs::set_permissions(&ancestor, fs::Permissions::from_mode(0o755))
            .expect("set ancestor 0755");

        let app_data = ancestor.join(APP_IDENTIFIER);
        let report = ensure_private_app_data_layout(&app_data).expect("ensure layout");

        assert!(report.root_hardened);
        assert_eq!(report.root_skipped_reason, None);
        assert!(report.profile_dir_hardened);
        assert!(report.errors.is_empty());

        // Ancestor remains untouched (0755).
        assert_eq!(
            fs::symlink_metadata(&ancestor)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        // App data root, profiles, and profiles/default are owner-only (0700).
        for dir in [
            app_data.clone(),
            app_data.join("profiles"),
            app_data.join("profiles").join("default"),
        ] {
            assert_eq!(
                fs::symlink_metadata(&dir).unwrap().permissions().mode() & 0o777,
                0o700,
                "expected 0700 on {}",
                dir.display()
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn upgrade_tightens_existing_profile_preserves_data_and_skips_non_mandatory_links() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let base = disposable_dir("upgrade");
        let external_dir = base.join("external-target");
        fs::create_dir_all(&external_dir).expect("create external");
        fs::set_permissions(&external_dir, fs::Permissions::from_mode(0o755))
            .expect("external 0755");
        let external_file = external_dir.join("outside.txt");
        fs::write(&external_file, b"outside-data").expect("write outside");
        fs::set_permissions(&external_file, fs::Permissions::from_mode(0o644))
            .expect("outside 0644");

        let app_data = base.join(APP_IDENTIFIER);
        let profile_dir = app_data.join("profiles").join("default");
        let favicons_dir = profile_dir.join("favicons");
        let ext_dir = app_data.join("extensions").join("bettermarks");
        fs::create_dir_all(&favicons_dir).expect("create favicons");
        fs::create_dir_all(&ext_dir).expect("create extensions");

        // Simulate legacy world-readable permissions on directories and files.
        for dir in [
            &app_data,
            &app_data.join("profiles"),
            &profile_dir,
            &favicons_dir,
            &app_data.join("extensions"),
            &ext_dir,
        ] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).expect("set legacy 0755");
        }

        let session_file = app_data.join("session.json");
        let vault_file = app_data.join("passwords.vault.json");
        let session_cookie_enc = profile_dir.join("session_cookies.enc");
        let persistent_cookie_enc = profile_dir.join("persistent_cookies.enc");
        let hsts_file = profile_dir.join("hsts-storage.sqlite");
        let bm_file = ext_dir.join("state.json");
        fs::write(&session_file, b"{\"tabs\":[\"https://example.test\"]}").expect("write session");
        fs::write(&vault_file, b"{\"version\":2}").expect("write vault");
        fs::write(&session_cookie_enc, b"enc-session").expect("write session enc");
        fs::write(&persistent_cookie_enc, b"enc-persistent").expect("write persistent enc");
        fs::write(&hsts_file, b"sqlite-placeholder").expect("write hsts");
        fs::write(&bm_file, b"{\"bookmarks\":[]}").expect("write bm");
        for f in [
            &session_file,
            &vault_file,
            &session_cookie_enc,
            &persistent_cookie_enc,
            &hsts_file,
            &bm_file,
        ] {
            fs::set_permissions(f, fs::Permissions::from_mode(0o644)).expect("set legacy 0644");
        }

        // Plant non-mandatory symlinks and a hard link inside profiles/default pointing outside.
        symlink(&external_dir, profile_dir.join("linked-dir")).expect("plant profile dir symlink");
        symlink(&external_file, profile_dir.join("linked-file"))
            .expect("plant profile file symlink");
        fs::hard_link(&external_file, profile_dir.join("hardlinked-file"))
            .expect("plant profile hard link");

        let report = ensure_private_app_data_layout(&app_data).expect("upgrade layout");
        assert!(report.root_hardened);
        assert!(report.profile_dir_hardened);
        assert_eq!(report.skipped_symlinks, 2);
        assert_eq!(report.skipped_hard_links, 1);
        assert!(report.hardened_dirs >= 6);
        assert!(report.hardened_files >= 6);
        assert!(report.errors.is_empty());

        // Real directories & sensitive files were tightened to 0700 / 0600.
        assert_eq!(
            fs::symlink_metadata(&app_data)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::symlink_metadata(&profile_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::symlink_metadata(&favicons_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::symlink_metadata(&ext_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for f in [
            &session_file,
            &vault_file,
            &session_cookie_enc,
            &persistent_cookie_enc,
            &hsts_file,
            &bm_file,
        ] {
            assert_eq!(
                fs::symlink_metadata(f).unwrap().permissions().mode() & 0o777,
                0o600,
                "expected 0600 on {}",
                f.display()
            );
        }

        // All user data is preserved intact.
        assert_eq!(
            fs::read(&session_file).unwrap(),
            b"{\"tabs\":[\"https://example.test\"]}"
        );
        assert_eq!(fs::read(&vault_file).unwrap(), b"{\"version\":2}");
        assert_eq!(fs::read(&session_cookie_enc).unwrap(), b"enc-session");
        assert_eq!(fs::read(&persistent_cookie_enc).unwrap(), b"enc-persistent");

        // Symlink and hard-link targets outside Nimble were NEVER chmodded or traversed.
        assert_eq!(
            fs::symlink_metadata(&external_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert_eq!(
            fs::symlink_metadata(&external_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );
        assert_eq!(fs::read(&external_file).unwrap(), b"outside-data");

        // Second run on an already-private tree performs zero chmod operations.
        let second = ensure_private_app_data_layout(&app_data).expect("second run");
        assert_eq!(second.hardened_dirs, 0);
        assert_eq!(second.hardened_files, 0);
        assert!(second.already_private_dirs >= 6);
        assert!(second.already_private_files >= 6);
        assert!(second.errors.is_empty());

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn already_private_override_with_extra_entries_is_preserved_while_non_private_is_rejected() {
        use std::os::unix::fs::PermissionsExt;

        let base = disposable_dir("unrelated-override");
        let override_dir = base.join("user-documents");
        fs::create_dir_all(&override_dir).expect("create override");
        fs::set_permissions(&override_dir, fs::Permissions::from_mode(0o755))
            .expect("override 0755");
        let unrelated_file = override_dir.join("notes.txt");
        fs::write(&unrelated_file, b"important user notes").expect("write notes");
        fs::set_permissions(&unrelated_file, fs::Permissions::from_mode(0o644))
            .expect("notes 0644");

        // World-readable override with unrelated entries must be rejected BEFORE creating profiles
        // and without chmodding the override directory or unrelated file.
        assert!(ensure_private_app_data_layout(&override_dir).is_err());
        assert!(!override_dir.join("profiles").exists());
        assert_eq!(
            fs::symlink_metadata(&override_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert_eq!(
            fs::symlink_metadata(&unrelated_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );

        // Once the override dir itself is already private (0700), it is usable without chmodding
        // the root or its unrelated entries, while Nimble's profiles/default is created private.
        fs::set_permissions(&override_dir, fs::Permissions::from_mode(0o700))
            .expect("override 0700");
        let report =
            ensure_private_app_data_layout(&override_dir).expect("run on private override");
        assert!(!report.root_hardened);
        assert_eq!(
            report.root_skipped_reason,
            Some(RootSkipReason::UnrelatedExistingDir)
        );
        assert!(report.profile_dir_hardened);
        assert_eq!(
            fs::symlink_metadata(&unrelated_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );
        assert_eq!(fs::read(&unrelated_file).unwrap(), b"important user notes");
        assert_eq!(
            fs::symlink_metadata(override_dir.join("profiles").join("default"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_root_forbidden_root_and_linked_sensitive_paths_are_rejected() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let base = disposable_dir("reject-unsafe");
        let real_target = base.join("real-target");
        fs::create_dir_all(&real_target).expect("create target");
        fs::set_permissions(&real_target, fs::Permissions::from_mode(0o755)).expect("target 0755");
        let external_file = real_target.join("outside.txt");
        fs::write(&external_file, b"keep-me").expect("write outside");
        fs::set_permissions(&external_file, fs::Permissions::from_mode(0o644))
            .expect("outside 0644");

        // 1. Forbidden shared root is rejected without creating descendants.
        assert!(ensure_private_app_data_layout(&env::temp_dir()).is_err());

        // 2. Symlinked root is rejected without following, chmodding, or creating descendants.
        let link_root = base.join("linked-profile-root");
        symlink(&real_target, &link_root).expect("create root symlink");
        assert!(ensure_private_app_data_layout(&link_root).is_err());
        assert!(!real_target.join("profiles").exists());
        assert_eq!(
            fs::symlink_metadata(&real_target)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );

        // 3. Symlinked sensitive root file is rejected BEFORE creating profiles/.
        let app_bad_sensitive = base.join("bad-sensitive").join(APP_IDENTIFIER);
        fs::create_dir_all(&app_bad_sensitive).expect("create app_bad_sensitive");
        symlink(&external_file, app_bad_sensitive.join("history.json")).expect("symlink history");
        assert!(ensure_private_app_data_layout(&app_bad_sensitive).is_err());
        assert!(!app_bad_sensitive.join("profiles").exists());
        assert_eq!(
            fs::symlink_metadata(&external_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );

        // 4. Hard-linked key cookie file is rejected without modifying target.
        let app_bad_cookie = base.join("bad-cookie").join(APP_IDENTIFIER);
        let bad_profile = app_bad_cookie.join("profiles").join("default");
        fs::create_dir_all(&bad_profile).expect("create bad_profile");
        fs::hard_link(&external_file, bad_profile.join("persistent_cookies.enc"))
            .expect("hard link cookie");
        assert!(ensure_private_app_data_layout(&app_bad_cookie).is_err());
        assert_eq!(
            fs::symlink_metadata(&external_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_fresh_and_upgrade_profile_hardening_are_idempotent_and_writable() {
        let base = disposable_dir("win-layout");
        let app_data = base.join(APP_IDENTIFIER);

        // Fresh creation secures root, profiles, and profiles/default with protected per-user DACLs.
        let report = ensure_private_app_data_layout(&app_data).expect("fresh Windows layout");
        assert!(report.root_hardened);
        assert_eq!(report.root_skipped_reason, None);
        assert!(report.profile_dir_hardened);
        assert!(report.errors.is_empty());

        for dir in [
            app_data.clone(),
            app_data.join("profiles"),
            app_data.join("profiles").join("default"),
        ] {
            assert!(
                is_dir_already_private_and_usable(&dir).expect("verify Windows private dir"),
                "expected protected per-user DACL on {}",
                dir.display()
            );
        }

        // Writing preferences and updater state inside the hardened root must succeed and overwrite.
        let prefs_path = app_data.join("preferences.json");
        let updater_path = app_data.join("updater-state.json");
        crate::platform::paths::write_private_file_atomic(&prefs_path, b"{\"version\":1}")
            .expect("write preferences.json");
        crate::platform::paths::write_file_atomic(&updater_path, b"{\"schema_version\":1}")
            .expect("write updater-state.json");

        // Second startup pass finds everything already private and performs zero redundant re-ACLs.
        let second = ensure_private_app_data_layout(&app_data).expect("second Windows layout");
        assert_eq!(second.hardened_dirs, 0);
        assert_eq!(second.hardened_files, 0);
        assert!(second.already_private_dirs >= 3);
        assert!(second.already_private_files >= 2);
        assert!(second.errors.is_empty());

        let _ = fs::remove_dir_all(&base);
    }
}
