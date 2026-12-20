use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use keyring::credential::{Credential, CredentialApi, CredentialBuilderApi, CredentialPersistence};
use nimble_lib::diagnostics::{format_redacted_panic, redact_diagnostic_text};
use nimble_lib::passwords::{PasswordVault, PendingSavePasswordPrompt};
use nimble_lib::platform::paths::{
    APP_IDENTIFIER, build_windows_private_sddl, is_windows_dacl_sddl_private,
};
#[cfg(unix)]
use nimble_lib::platform::paths::{
    set_private_file_permissions_checked, write_file_atomic, write_private_file_atomic,
};
#[cfg(unix)]
use nimble_lib::profile_security::{
    RootSkipReason, SENSITIVE_APP_DATA_FILES, ensure_private_child_dir,
    is_forbidden_system_or_shared_dir,
};
use nimble_lib::{apply_save_password_prompt_response, prepare_startup_app_data_dirs};

static FIXTURE_SEQ: AtomicU64 = AtomicU64::new(1);

struct DisposableDir(PathBuf);

impl DisposableDir {
    fn new(label: &str) -> Self {
        let dir = env::temp_dir().join(format!(
            "nimble-phase7-int-{label}-{}-{}",
            std::process::id(),
            FIXTURE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create disposable root");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for DisposableDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn mode_bits(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::symlink_metadata(path)
        .unwrap_or_else(|e| panic!("symlink_metadata failed for {}: {e}", path.display()))
        .permissions()
        .mode()
        & 0o777
}

#[cfg(unix)]
#[test]
fn fresh_default_and_override_profile_creation_enforces_owner_only_without_modifying_ancestors() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = DisposableDir::new("fresh");
    let shared_ancestor = fixture.path().join("xdg-data");
    fs::create_dir_all(&shared_ancestor).expect("create shared ancestor");
    fs::set_permissions(&shared_ancestor, fs::Permissions::from_mode(0o755))
        .expect("set ancestor 0755");

    // 1. Standard Nimble app data dir under shared ancestor via production startup entry point.
    let app_data = shared_ancestor.join(APP_IDENTIFIER);
    let (profile_dir, report) =
        prepare_startup_app_data_dirs(&app_data).expect("create standard layout");
    assert!(report.root_hardened);
    assert!(report.profile_dir_hardened);
    assert_eq!(report.root_skipped_reason, None);
    assert!(report.errors.is_empty());

    assert_eq!(mode_bits(&shared_ancestor), 0o755);
    assert_eq!(mode_bits(&app_data), 0o700);
    assert_eq!(mode_bits(&app_data.join("profiles")), 0o700);
    assert_eq!(profile_dir, app_data.join("profiles").join("default"));
    assert_eq!(mode_bits(&profile_dir), 0o700);

    // Child dirs created on demand are also owner-only without changing ancestors.
    let favicons = ensure_private_child_dir(&profile_dir, "favicons").expect("create favicons");
    let pdf_cache = ensure_private_child_dir(&profile_dir, "pdf-cache").expect("create pdf-cache");
    assert_eq!(mode_bits(&favicons), 0o700);
    assert_eq!(mode_bits(&pdf_cache), 0o700);

    // 2. Empty pre-created disposable override dir (like mktemp -d + NIMBLE_PROFILE_DIR).
    let override_empty = fixture.path().join("portable-empty");
    fs::create_dir_all(&override_empty).expect("create empty override");
    fs::set_permissions(&override_empty, fs::Permissions::from_mode(0o755))
        .expect("set empty override 0755");
    let (override_profile, report2) =
        prepare_startup_app_data_dirs(&override_empty).expect("harden empty override");
    assert!(report2.root_hardened);
    assert!(report2.profile_dir_hardened);
    assert_eq!(mode_bits(&override_empty), 0o700);
    assert_eq!(mode_bits(&override_profile), 0o700);

    #[cfg(target_os = "linux")]
    {
        let webext_dir = nimble_lib::profile_security::ensure_private_webext_dir(&shared_ancestor)
            .expect("create private webext dir");
        assert_eq!(mode_bits(&shared_ancestor), 0o755);
        assert_eq!(
            mode_bits(&shared_ancestor.join("com.nimble.browser")),
            0o700
        );
        assert_eq!(mode_bits(&webext_dir), 0o700);
    }
}

#[cfg(unix)]
#[test]
fn upgrade_hardens_legacy_nimble_override_and_preserves_all_synthetic_user_data() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = DisposableDir::new("upgrade-portable");
    let app_data = fixture.path().join("portable-nimble");
    let profile_dir = app_data.join("profiles").join("default");
    let nested_engine_dir = profile_dir.join("localstorage").join("leveldb");
    let wallpapers_dir = app_data.join("wallpapers");
    let ext_dir = app_data.join("extensions").join("bettermarks");
    fs::create_dir_all(&nested_engine_dir).expect("create engine dir");
    fs::create_dir_all(&wallpapers_dir).expect("create wallpapers dir");
    fs::create_dir_all(&ext_dir).expect("create ext dir");

    for dir in [
        &app_data,
        &app_data.join("profiles"),
        &profile_dir,
        &profile_dir.join("localstorage"),
        &nested_engine_dir,
        &wallpapers_dir,
        &ext_dir,
    ] {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).expect("set legacy 0755");
    }

    // Create synthetic files for every sensitive root artifact + profile/extension files.
    let mut expected_contents: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for (idx, name) in SENSITIVE_APP_DATA_FILES.iter().enumerate() {
        let path = app_data.join(name);
        let body = format!("{{\"synthetic\":true,\"idx\":{idx}}}").into_bytes();
        fs::write(&path, &body).expect("write legacy root file");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("set 0644");
        expected_contents.push((path, body));
    }

    for (path, body) in [
        (
            profile_dir.join("session_cookies.enc"),
            b"synthetic-encrypted-session-cookies".to_vec(),
        ),
        (
            profile_dir.join("persistent_cookies.enc"),
            b"synthetic-encrypted-persistent-cookies".to_vec(),
        ),
        (
            profile_dir.join("session_cookies.json"),
            b"{\"version\":1,\"cookies\":[]}".to_vec(),
        ),
        (
            profile_dir.join("hsts-storage.sqlite"),
            b"synthetic-hsts-db".to_vec(),
        ),
        (
            nested_engine_dir.join("000001.ldb"),
            b"synthetic-localstorage".to_vec(),
        ),
        (
            wallpapers_dir.join("manifest.json"),
            b"{\"mode\":\"default\"}".to_vec(),
        ),
        (
            ext_dir.join("state.json"),
            b"{\"bookmarks\":[\"https://example.invalid\"]}".to_vec(),
        ),
    ] {
        fs::write(&path, &body).expect("write legacy nested file");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("set 0644");
        expected_contents.push((path, body));
    }

    let (_, report) = prepare_startup_app_data_dirs(&app_data).expect("upgrade portable layout");
    assert!(report.root_hardened);
    assert!(report.profile_dir_hardened);
    assert_eq!(report.skipped_symlinks, 0);
    assert_eq!(report.skipped_hard_links, 0);
    assert!(report.hardened_dirs >= 7);
    assert!(report.hardened_files >= expected_contents.len());
    assert!(report.errors.is_empty());

    assert_eq!(mode_bits(&app_data), 0o700);
    assert_eq!(mode_bits(&profile_dir), 0o700);
    assert_eq!(mode_bits(&nested_engine_dir), 0o700);
    assert_eq!(mode_bits(&wallpapers_dir), 0o700);
    assert_eq!(mode_bits(&ext_dir), 0o700);

    for (path, body) in &expected_contents {
        assert_eq!(
            mode_bits(path),
            0o600,
            "expected 0600 on {}",
            path.display()
        );
        assert_eq!(
            fs::read(path).expect("read preserved data"),
            *body,
            "data changed in {}",
            path.display()
        );
    }

    // Re-running startup on an already-private tree must perform zero redundant chmods.
    use std::os::unix::fs::MetadataExt;
    let sample_file = profile_dir.join("persistent_cookies.enc");
    let before_meta = fs::symlink_metadata(&sample_file).expect("stat before second run");
    let before_ctime = (before_meta.ctime(), before_meta.ctime_nsec());
    std::thread::sleep(std::time::Duration::from_millis(10));

    let (_, second_report) =
        prepare_startup_app_data_dirs(&app_data).expect("second startup on private tree");
    assert_eq!(second_report.hardened_dirs, 0);
    assert_eq!(second_report.hardened_files, 0);
    assert!(second_report.already_private_dirs >= 7);
    assert!(second_report.already_private_files >= expected_contents.len());
    assert!(second_report.errors.is_empty());

    let after_meta = fs::symlink_metadata(&sample_file).expect("stat after second run");
    assert_eq!(
        (after_meta.ctime(), after_meta.ctime_nsec()),
        before_ctime,
        "already-private file should not have been chmodded again"
    );
}

#[cfg(unix)]
#[test]
fn startup_rejects_unsafe_roots_links_and_unsecurable_dirs_before_creating_descendants() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let fixture = DisposableDir::new("safety-reject");

    // External directory & file that MUST NEVER have permissions or contents changed.
    let outside_dir = fixture.path().join("outside");
    fs::create_dir_all(&outside_dir).expect("create outside dir");
    fs::set_permissions(&outside_dir, fs::Permissions::from_mode(0o755)).expect("outside 0755");
    let outside_file = outside_dir.join("untouched.txt");
    fs::write(&outside_file, b"do-not-chmod").expect("write outside file");
    fs::set_permissions(&outside_file, fs::Permissions::from_mode(0o644)).expect("outside 0644");

    // 1. Forbidden shared/temp/home roots are rejected BEFORE creating descendants.
    assert!(is_forbidden_system_or_shared_dir(&env::temp_dir()));
    assert!(prepare_startup_app_data_dirs(&env::temp_dir()).is_err());
    if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        let home_path = PathBuf::from(home);
        assert!(prepare_startup_app_data_dirs(&home_path).is_err());
    }

    // 2. Dangling and live symlinked app_data_dir roots are rejected without creating descendants.
    let dangling_root = fixture.path().join("dangling-root");
    symlink(fixture.path().join("does-not-exist"), &dangling_root).expect("dangling symlink");
    assert!(prepare_startup_app_data_dirs(&dangling_root).is_err());

    let live_link_root = fixture.path().join("live-link-root");
    symlink(&outside_dir, &live_link_root).expect("live symlink");
    assert!(prepare_startup_app_data_dirs(&live_link_root).is_err());
    assert!(!outside_dir.join("profiles").exists());
    assert_eq!(mode_bits(&outside_dir), 0o755);

    // 3. Regular file at app_data_dir fails cleanly and preserves file content.
    let file_as_root = fixture.path().join("file-as-root");
    fs::write(&file_as_root, b"keep-file").expect("write file-as-root");
    assert!(prepare_startup_app_data_dirs(&file_as_root).is_err());
    assert_eq!(fs::read(&file_as_root).unwrap(), b"keep-file");

    // 4. Symlinked `profiles` and symlinked `profiles/default` are rejected BEFORE creating subdirs.
    let app_link_profiles = fixture.path().join("link-profiles").join(APP_IDENTIFIER);
    fs::create_dir_all(&app_link_profiles).expect("create app_link_profiles");
    symlink(&outside_dir, app_link_profiles.join("profiles")).expect("symlink profiles");
    assert!(prepare_startup_app_data_dirs(&app_link_profiles).is_err());
    assert!(!outside_dir.join("default").exists());
    assert_eq!(mode_bits(&outside_dir), 0o755);

    let app_link_default = fixture.path().join("link-default").join(APP_IDENTIFIER);
    fs::create_dir_all(app_link_default.join("profiles")).expect("create profiles");
    symlink(
        &outside_dir,
        app_link_default.join("profiles").join("default"),
    )
    .expect("symlink default");
    assert!(prepare_startup_app_data_dirs(&app_link_default).is_err());
    assert_eq!(mode_bits(&outside_dir), 0o755);

    // 5. Symlinked and hard-linked sensitive root files are rejected BEFORE creating profiles/.
    let app_sym_vault = fixture.path().join("sym-vault").join(APP_IDENTIFIER);
    fs::create_dir_all(&app_sym_vault).expect("create app_sym_vault");
    symlink(&outside_file, app_sym_vault.join("passwords.vault.json")).expect("symlink vault file");
    assert!(prepare_startup_app_data_dirs(&app_sym_vault).is_err());
    assert!(!app_sym_vault.join("profiles").exists());
    assert_eq!(mode_bits(&outside_file), 0o644);

    let app_hl_session = fixture.path().join("hl-session").join(APP_IDENTIFIER);
    fs::create_dir_all(&app_hl_session).expect("create app_hl_session");
    fs::hard_link(&outside_file, app_hl_session.join("session.json"))
        .expect("hard link session file");
    assert!(prepare_startup_app_data_dirs(&app_hl_session).is_err());
    assert!(!app_hl_session.join("profiles").exists());
    assert_eq!(mode_bits(&outside_file), 0o644);

    // 6. Symlinked and hard-linked key cookie files are rejected without modifying targets.
    for (label, filename, use_hard_link) in [
        ("sym-session-cookie", "session_cookies.enc", false),
        ("sym-persistent-cookie", "persistent_cookies.enc", false),
        ("hl-persistent-cookie", "persistent_cookies.enc", true),
        ("hl-sqlite-cookie", "cookies.sqlite", true),
    ] {
        let app_cookie = fixture.path().join(label).join(APP_IDENTIFIER);
        let pdir = app_cookie.join("profiles").join("default");
        fs::create_dir_all(&pdir).expect("create cookie test profile");
        let target = pdir.join(filename);
        if use_hard_link {
            fs::hard_link(&outside_file, &target).expect("hard link cookie");
        } else {
            symlink(&outside_file, &target).expect("symlink cookie");
        }
        assert!(
            prepare_startup_app_data_dirs(&app_cookie).is_err(),
            "expected startup rejection for {label}/{filename}"
        );
        assert_eq!(mode_bits(&outside_file), 0o644);
        assert_eq!(fs::read(&outside_file).unwrap(), b"do-not-chmod");
    }

    // 7. Non-private (0755) or read-only (0500) unrelated override dir is rejected BEFORE creating
    //    `profiles` and without chmodding the override dir or its unrelated files.
    let unrelated = fixture.path().join("my-project");
    fs::create_dir_all(&unrelated).expect("create unrelated");
    fs::set_permissions(&unrelated, fs::Permissions::from_mode(0o755)).expect("unrelated 0755");
    let readme = unrelated.join("README.md");
    fs::write(&readme, b"# User Project").expect("write readme");
    fs::set_permissions(&readme, fs::Permissions::from_mode(0o644)).expect("readme 0644");

    assert!(prepare_startup_app_data_dirs(&unrelated).is_err());
    assert!(!unrelated.join("profiles").exists());
    assert_eq!(mode_bits(&unrelated), 0o755);
    assert_eq!(mode_bits(&readme), 0o644);

    fs::set_permissions(&unrelated, fs::Permissions::from_mode(0o500)).expect("unrelated 0500");
    assert!(prepare_startup_app_data_dirs(&unrelated).is_err());
    assert!(!unrelated.join("profiles").exists());
    // Restore writable mode so DisposableDir cleanup succeeds.
    fs::set_permissions(&unrelated, fs::Permissions::from_mode(0o700)).expect("restore 0700");

    // 8. File blocking mandatory `profiles` or `profiles/default` dir is rejected.
    let app_file_profiles = fixture.path().join("file-profiles").join(APP_IDENTIFIER);
    fs::create_dir_all(&app_file_profiles).expect("create app_file_profiles");
    fs::write(app_file_profiles.join("profiles"), b"not-a-dir").expect("write file profiles");
    assert!(prepare_startup_app_data_dirs(&app_file_profiles).is_err());
    assert_eq!(
        fs::read(app_file_profiles.join("profiles")).unwrap(),
        b"not-a-dir"
    );
}

#[cfg(unix)]
#[test]
fn already_private_override_with_extra_entries_and_atomic_writes_preserve_safety() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let fixture = DisposableDir::new("private-override");

    let outside_dir = fixture.path().join("outside");
    fs::create_dir_all(&outside_dir).expect("create outside dir");
    fs::set_permissions(&outside_dir, fs::Permissions::from_mode(0o755)).expect("outside 0755");
    let outside_file = outside_dir.join("untouched.txt");
    fs::write(&outside_file, b"do-not-chmod").expect("write outside file");
    fs::set_permissions(&outside_file, fs::Permissions::from_mode(0o644)).expect("outside 0644");

    // Already-private (0700) override with extra unrelated objects is accepted without chmodding
    // the override root or unrelated files/subdirs.
    let private_override = fixture.path().join("my-private-override");
    fs::create_dir_all(&private_override).expect("create private override");
    let extra_file = private_override.join("README.md");
    let extra_subdir = private_override.join("unrelated-subdir");
    fs::create_dir_all(&extra_subdir).expect("create extra subdir");
    fs::write(&extra_file, b"# Private Override Notes").expect("write extra file");
    fs::set_permissions(&extra_file, fs::Permissions::from_mode(0o644)).expect("extra 0644");
    fs::set_permissions(&extra_subdir, fs::Permissions::from_mode(0o755)).expect("extra dir 0755");
    fs::set_permissions(&private_override, fs::Permissions::from_mode(0o700))
        .expect("override 0700");

    let (profile_dir, report) =
        prepare_startup_app_data_dirs(&private_override).expect("accept already-private override");
    assert!(!report.root_hardened);
    assert_eq!(
        report.root_skipped_reason,
        Some(RootSkipReason::UnrelatedExistingDir)
    );
    assert!(report.profile_dir_hardened);
    assert_eq!(mode_bits(&private_override), 0o700);
    assert_eq!(mode_bits(&extra_file), 0o644);
    assert_eq!(mode_bits(&extra_subdir), 0o755);
    assert_eq!(mode_bits(&profile_dir), 0o700);

    // Non-mandatory symlinks and hard links inside profiles/default are skipped without chmodding.
    symlink(&outside_dir, profile_dir.join("non-mandatory-dir-link")).expect("symlink dir");
    symlink(&outside_file, profile_dir.join("non-mandatory-file-link")).expect("symlink file");
    fs::hard_link(&outside_file, profile_dir.join("non-mandatory-hard-link"))
        .expect("hard link file");

    // Private atomic writes enforce 0600 on session_cookies.enc, persistent_cookies.enc, and
    // passwords.vault.json, and refuse symlinks & hard links.
    for sensitive in [
        private_override.join("passwords.vault.json"),
        profile_dir.join("session_cookies.enc"),
        profile_dir.join("persistent_cookies.enc"),
    ] {
        write_file_atomic(&sensitive, b"synthetic-secret").expect("write sensitive via atomic");
        assert_eq!(
            mode_bits(&sensitive),
            0o600,
            "expected 0600 on {}",
            sensitive.display()
        );
    }

    // Re-running startup recognizes session_cookies.enc / persistent_cookies.enc, skips
    // non-mandatory links, and never chmods outside targets.
    let (_, report2) =
        prepare_startup_app_data_dirs(&private_override).expect("second startup on override");
    assert_eq!(report2.skipped_symlinks, 2);
    assert_eq!(report2.skipped_hard_links, 1);
    assert_eq!(report2.hardened_dirs, 0);
    assert_eq!(report2.hardened_files, 0);
    assert_eq!(mode_bits(&outside_dir), 0o755);
    assert_eq!(mode_bits(&outside_file), 0o644);
    assert_eq!(fs::read(&outside_file).unwrap(), b"do-not-chmod");

    // Refusal on symlink and hard-link destinations in atomic/permission primitives.
    let link_dest = profile_dir.join("evil-link");
    let hl_dest = profile_dir.join("evil-hard-link");
    symlink(&outside_file, &link_dest).expect("symlink dest");
    fs::hard_link(&outside_file, &hl_dest).expect("hard link dest");
    assert!(write_private_file_atomic(&link_dest, b"bad").is_err());
    assert!(set_private_file_permissions_checked(&link_dest).is_err());
    assert!(write_private_file_atomic(&hl_dest, b"bad").is_err());
    assert!(set_private_file_permissions_checked(&hl_dest).is_err());
    assert_eq!(mode_bits(&outside_file), 0o644);
    assert_eq!(fs::read(&outside_file).unwrap(), b"do-not-chmod");

    // Failed replacement preserves previous destination intact.
    let occupied_dir = profile_dir.join("occupied-target");
    fs::create_dir(&occupied_dir).expect("create occupied dir");
    fs::write(occupied_dir.join("keep.dat"), b"preserved").expect("write keep");
    assert!(write_private_file_atomic(&occupied_dir, b"overwrite").is_err());
    assert_eq!(
        fs::read(occupied_dir.join("keep.dat")).unwrap(),
        b"preserved"
    );
}

#[test]
fn windows_per_user_sddl_builder_enforces_protected_dacl_and_validates_sid() {
    let sid = "S-1-5-21-1000-2000-3000-1001";
    let dir_sddl = build_windows_private_sddl(sid, true).expect("dir sddl");
    let file_sddl = build_windows_private_sddl(sid, false).expect("file sddl");
    assert_eq!(dir_sddl, format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})"));
    assert_eq!(file_sddl, format!("D:P(A;;FA;;;SY)(A;;FA;;;{sid})"));
    assert!(is_windows_dacl_sddl_private(&dir_sddl, sid, true));
    assert!(is_windows_dacl_sddl_private(&file_sddl, sid, false));
    assert!(!is_windows_dacl_sddl_private(
        &format!("D:(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})"),
        sid,
        true
    ));
    assert!(!is_windows_dacl_sddl_private(
        &format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})(A;OICI;FR;;;BU)"),
        sid,
        true
    ));
    assert!(build_windows_private_sddl("S-1-1-0", true).is_err());
    assert!(build_windows_private_sddl("S-1-5-11", true).is_err());
    assert!(build_windows_private_sddl("Everyone", true).is_err());
    assert!(build_windows_private_sddl("S-1-5-21-1)(A;;FA;;;WD", false).is_err());
}

#[derive(Default)]
struct MockKeyringState {
    entries: Mutex<HashMap<(String, String), Vec<u8>>>,
    locked: AtomicBool,
}

struct MockCredential {
    state: Arc<MockKeyringState>,
    key: (String, String),
}

impl CredentialApi for MockCredential {
    fn set_password(&self, password: &str) -> keyring::Result<()> {
        self.set_secret(password.as_bytes())
    }

    fn set_secret(&self, secret: &[u8]) -> keyring::Result<()> {
        if self.state.locked.load(Ordering::SeqCst) {
            return Err(keyring::Error::NoStorageAccess(Box::new(
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, "mock keyring locked"),
            )));
        }
        self.state
            .entries
            .lock()
            .unwrap()
            .insert(self.key.clone(), secret.to_vec());
        Ok(())
    }

    fn get_password(&self) -> keyring::Result<String> {
        let bytes = self.get_secret()?;
        String::from_utf8(bytes).map_err(|e| keyring::Error::BadEncoding(e.into_bytes()))
    }

    fn get_secret(&self) -> keyring::Result<Vec<u8>> {
        if self.state.locked.load(Ordering::SeqCst) {
            return Err(keyring::Error::NoStorageAccess(Box::new(
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, "mock keyring locked"),
            )));
        }
        self.state
            .entries
            .lock()
            .unwrap()
            .get(&self.key)
            .cloned()
            .ok_or(keyring::Error::NoEntry)
    }

    fn delete_credential(&self) -> keyring::Result<()> {
        if self.state.locked.load(Ordering::SeqCst) {
            return Err(keyring::Error::NoStorageAccess(Box::new(
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, "mock keyring locked"),
            )));
        }
        self.state
            .entries
            .lock()
            .unwrap()
            .remove(&self.key)
            .map(|_| ())
            .ok_or(keyring::Error::NoEntry)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn debug_fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MockCredential([REDACTED])")
    }
}

struct MockCredentialBuilder(Arc<MockKeyringState>);

impl CredentialBuilderApi for MockCredentialBuilder {
    fn build(
        &self,
        _target: Option<&str>,
        service: &str,
        user: &str,
    ) -> keyring::Result<Box<Credential>> {
        Ok(Box::new(MockCredential {
            state: Arc::clone(&self.0),
            key: (service.to_string(), user.to_string()),
        }))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn persistence(&self) -> CredentialPersistence {
        CredentialPersistence::ProcessOnly
    }
}

fn mock_keyring() -> (
    &'static Arc<MockKeyringState>,
    std::sync::MutexGuard<'static, ()>,
) {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static STATE: OnceLock<Arc<MockKeyringState>> = OnceLock::new();

    let guard = LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let state = STATE.get_or_init(|| {
        let s = Arc::new(MockKeyringState::default());
        keyring::set_default_credential_builder(Box::new(MockCredentialBuilder(Arc::clone(&s))));
        s
    });
    state.entries.lock().unwrap().clear();
    state.locked.store(false, Ordering::SeqCst);
    (state, guard)
}

#[test]
fn save_password_prompt_response_retries_on_failure_and_rejects_missing_prompt() {
    let (keyring_state, _guard) = mock_keyring();
    let fixture = DisposableDir::new("save-pw-prompt");
    let app_data = fixture.path().join(APP_IDENTIFIER);
    let _ = prepare_startup_app_data_dirs(&app_data).expect("prepare disposable app data");

    let mut vault = PasswordVault::load_from_dir(&app_data);
    let sample_prompt = PendingSavePasswordPrompt {
        tab_id: 7,
        site_name: "Example".to_string(),
        url: "https://login.example.invalid/auth".to_string(),
        origin: "https://login.example.invalid".to_string(),
        username: "synthetic-user".to_string(),
        email: "synthetic@example.invalid".to_string(),
        password: "Synthetic-Test-Password-1!".to_string(),
        is_update: false,
    };

    // 1. Missing prompt must NEVER report successful save or never-save.
    let mut empty_prompt: Option<PendingSavePasswordPrompt> = None;
    assert!(
        apply_save_password_prompt_response(
            &mut empty_prompt,
            &mut vault,
            true,
            Some(false),
            None,
            None,
            None,
            None,
            1_700_000_000_000,
        )
        .is_err(),
        "save with no pending prompt must fail"
    );
    assert!(
        apply_save_password_prompt_response(
            &mut empty_prompt,
            &mut vault,
            false,
            Some(true),
            None,
            None,
            None,
            None,
            1_700_000_000_000,
        )
        .is_err(),
        "never-save with no pending prompt must fail"
    );
    // Dismiss with no pending prompt is a safe no-op.
    apply_save_password_prompt_response(
        &mut empty_prompt,
        &mut vault,
        false,
        Some(false),
        None,
        None,
        None,
        None,
        1_700_000_000_000,
    )
    .expect("dismiss without prompt succeeds");

    // 2. Failed upsert (locked keyring) returns error AND keeps pending prompt for retry.
    keyring_state.locked.store(true, Ordering::SeqCst);
    let mut pending = Some(sample_prompt.clone());
    assert!(
        apply_save_password_prompt_response(
            &mut pending,
            &mut vault,
            true,
            Some(false),
            None,
            None,
            None,
            None,
            1_700_000_000_000,
        )
        .is_err(),
        "upsert under locked keyring must fail"
    );
    assert_eq!(
        pending.as_ref(),
        Some(&sample_prompt),
        "failed upsert must preserve pending prompt for retry"
    );
    assert!(vault.summaries().is_empty());

    // Unlock keyring and retry save -> succeeds and clears prompt.
    keyring_state.locked.store(false, Ordering::SeqCst);
    apply_save_password_prompt_response(
        &mut pending,
        &mut vault,
        true,
        Some(false),
        None,
        None,
        None,
        None,
        1_700_000_000_001,
    )
    .expect("retry save succeeds after keyring unlock");
    assert!(pending.is_none());
    assert_eq!(vault.summaries().len(), 1);
    #[cfg(unix)]
    assert_eq!(mode_bits(&app_data.join("passwords.vault.json")), 0o600);

    // Repeating save after prompt was cleared must fail (never falsely report saved).
    assert!(
        apply_save_password_prompt_response(
            &mut pending,
            &mut vault,
            true,
            Some(false),
            None,
            None,
            None,
            None,
            1_700_000_000_002,
        )
        .is_err()
    );

    // 3. Failed mark_never_save returns error AND keeps pending prompt for retry.
    let never_prompt = PendingSavePasswordPrompt {
        tab_id: 8,
        site_name: "NeverSite".to_string(),
        url: "https://never.example.invalid/login".to_string(),
        origin: "https://never.example.invalid".to_string(),
        username: "synthetic-never".to_string(),
        email: String::new(),
        password: "Synthetic-Test-Password-2!".to_string(),
        is_update: false,
    };
    let mut pending_never = Some(never_prompt.clone());
    // Use a fresh vault under locked keyring so mark_never_save cannot persist.
    let app_data_never = fixture.path().join("never-vault").join(APP_IDENTIFIER);
    let _ = prepare_startup_app_data_dirs(&app_data_never).expect("prepare never app data");
    keyring_state.entries.lock().unwrap().clear();
    keyring_state.locked.store(true, Ordering::SeqCst);
    let mut locked_vault = PasswordVault::load_from_dir(&app_data_never);

    assert!(
        apply_save_password_prompt_response(
            &mut pending_never,
            &mut locked_vault,
            false,
            Some(true),
            None,
            None,
            None,
            None,
            1_700_000_000_003,
        )
        .is_err(),
        "mark_never_save under locked keyring must fail"
    );
    assert_eq!(
        pending_never.as_ref(),
        Some(&never_prompt),
        "failed mark_never_save must preserve pending prompt for retry"
    );
    assert!(!locked_vault.is_never_save(&never_prompt.origin));

    // Unlock keyring and retry mark_never_save -> succeeds, marks origin, clears prompt.
    keyring_state.locked.store(false, Ordering::SeqCst);
    apply_save_password_prompt_response(
        &mut pending_never,
        &mut locked_vault,
        false,
        Some(true),
        None,
        None,
        None,
        None,
        1_700_000_000_004,
    )
    .expect("retry mark_never_save succeeds after keyring unlock");
    assert!(pending_never.is_none());
    assert!(locked_vault.is_never_save(&never_prompt.origin));

    // 4. Dismiss clears pending prompt without saving.
    let mut dismiss_pending = Some(sample_prompt);
    apply_save_password_prompt_response(
        &mut dismiss_pending,
        &mut locked_vault,
        false,
        Some(false),
        None,
        None,
        None,
        None,
        1_700_000_000_005,
    )
    .expect("dismiss clears pending prompt");
    assert!(dismiss_pending.is_none());
    assert!(locked_vault.summaries().is_empty());
}

#[test]
fn diagnostic_redaction_scrubs_urls_tokens_cookies_and_credentials_across_error_shapes() {
    let updater_redirect_err = "Update download failed: error sending request for url (https://release-assets.githubusercontent.com/github-production-release-asset/123?X-Amz-Signature=deadbeef9999&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE/20261220/us-east-1/s3/aws4_request): connection reset";
    let redacted_updater = redact_diagnostic_text(updater_redirect_err);
    assert!(redacted_updater.contains("Update download failed:"));
    assert!(redacted_updater.contains("connection reset"));
    assert!(redacted_updater.contains("[redacted-url]"));
    assert!(!redacted_updater.contains("deadbeef9999"));
    assert!(!redacted_updater.contains("AKIAIOSFODNN7EXAMPLE"));
    assert!(!redacted_updater.contains("release-assets.githubusercontent.com"));

    let translate_err = "Translation endpoint error (https://user:pass123@translate.internal.test/v1?api_key=sk_live_synthetic123456789): HTTP 401";
    let redacted_translate = redact_diagnostic_text(translate_err);
    assert!(redacted_translate.contains("HTTP 401"));
    assert!(!redacted_translate.contains("pass123"));
    assert!(!redacted_translate.contains("sk_live_synthetic123456789"));
    assert!(!redacted_translate.contains("translate.internal.test"));

    let panic_line = format_redacted_panic(
        "worker-1",
        Some(("/home/demo/Nimble-browser/src-tauri/src/lib.rs", 123, 4)),
        "panic while loading https://mail.example.test/inbox?session_token=tok_xyz987\nCookie: sid=cookie_secret_42\nAuthorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ0ZXN0In0.sigValue987654\npassword=\"VaultPass!42\"",
    );
    assert!(panic_line.contains("src-tauri/src/lib.rs:123:4"));
    assert!(!panic_line.contains("/home/demo"));
    for secret in [
        "mail.example.test",
        "tok_xyz987",
        "cookie_secret_42",
        "sigValue987654",
        "VaultPass!42",
    ] {
        assert!(
            !panic_line.contains(secret),
            "panic output leaked `{secret}`: {panic_line}"
        );
    }
}
