use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nimble-vault-{label}-{}-{unique}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp test dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone)]
enum MockReadMode {
    Normal,
    Error(KeyStoreError),
    Override(KeyLookup),
}

#[derive(Clone)]
enum MockWriteMode {
    Normal,
    Error(KeyStoreError),
    /// Pretends `set_key` succeeded, but does not actually persist to storage.
    DropSilently,
    /// Pretends `set_key` succeeded, but stores a corrupted value so readback mismatches.
    CorruptOnWrite(String),
}

struct MockKeyStoreInner {
    stored: Option<SecretKey>,
    read_mode: MockReadMode,
    write_mode: MockWriteMode,
    fail_next_get_after_set: Option<KeyStoreError>,
    get_calls: usize,
    set_calls: usize,
}

#[derive(Clone)]
struct MockKeyStore {
    inner: Arc<Mutex<MockKeyStoreInner>>,
}

impl MockKeyStore {
    fn new_empty() -> Self {
        Self {
            inner: Arc::new(Mutex::new(MockKeyStoreInner {
                stored: None,
                read_mode: MockReadMode::Normal,
                write_mode: MockWriteMode::Normal,
                fail_next_get_after_set: None,
                get_calls: 0,
                set_calls: 0,
            })),
        }
    }

    fn with_key(raw: &str) -> Self {
        let store = Self::new_empty();
        store.set_stored_directly(Some(raw));
        store
    }

    fn boxed(&self) -> Box<dyn VaultKeyStore> {
        Box::new(self.clone())
    }

    fn set_stored_directly(&self, key: Option<&str>) {
        let mut g = self.inner.lock().expect("mock lock");
        g.stored = key.and_then(|s| SecretKey::new(s.to_string()));
    }

    fn set_read_mode(&self, mode: MockReadMode) {
        self.inner.lock().expect("mock lock").read_mode = mode;
    }

    fn set_write_mode(&self, mode: MockWriteMode) {
        self.inner.lock().expect("mock lock").write_mode = mode;
    }

    fn fail_next_get_after_set(&self, err: KeyStoreError) {
        self.inner
            .lock()
            .expect("mock lock")
            .fail_next_get_after_set = Some(err);
    }

    fn stored_raw(&self) -> Option<String> {
        self.inner
            .lock()
            .expect("mock lock")
            .stored
            .as_ref()
            .map(|k| k.as_str().to_string())
    }

    fn counts(&self) -> (usize, usize) {
        let g = self.inner.lock().expect("mock lock");
        (g.get_calls, g.set_calls)
    }
}

impl VaultKeyStore for MockKeyStore {
    fn get_key(&self) -> Result<KeyLookup, KeyStoreError> {
        let mut g = self.inner.lock().expect("mock lock");
        g.get_calls += 1;
        if g.set_calls > 0
            && let Some(err) = g.fail_next_get_after_set.take()
        {
            return Err(err);
        }
        match &g.read_mode {
            MockReadMode::Normal => Ok(match &g.stored {
                Some(key) => KeyLookup::Found(key.clone()),
                None => KeyLookup::NotFound,
            }),
            MockReadMode::Error(err) => Err(err.clone()),
            MockReadMode::Override(val) => Ok(val.clone()),
        }
    }

    fn set_key(&self, key: &SecretKey) -> Result<(), KeyStoreError> {
        let mut g = self.inner.lock().expect("mock lock");
        g.set_calls += 1;
        match g.write_mode.clone() {
            MockWriteMode::Normal => {
                g.stored = Some(key.clone());
                Ok(())
            }
            MockWriteMode::Error(err) => Err(err),
            MockWriteMode::DropSilently => Ok(()),
            MockWriteMode::CorruptOnWrite(bad) => {
                g.stored = SecretKey::new(bad);
                Ok(())
            }
        }
    }
}

fn write_synthetic_v2_vault(dir: &Path, key: &str, data: &VaultPlaintext) {
    let plain_bytes = serde_json::to_vec(data).expect("serialize plaintext");
    let (nonce_bytes, cipher_bytes) =
        aes_gcm_encrypt(&plain_bytes, key).expect("encrypt synthetic vault");
    let nonce_b64 = base64::engine::general_purpose::STANDARD.encode(nonce_bytes);
    let cipher_b64 = base64::engine::general_purpose::STANDARD.encode(&cipher_bytes);
    let mac_hex = compute_mac(key, &cipher_b64);
    let envelope = EncryptedVaultFile {
        version: VAULT_VERSION,
        nonce_b64: Some(nonce_b64),
        cipher_b64,
        mac_hex,
    };
    let payload = serde_json::to_vec_pretty(&envelope).expect("serialize envelope");
    write_private_file_atomic(&dir.join("passwords.vault.json"), &payload).expect("write vault");
}

fn synthetic_login(id: u64, origin: &str, username: &str, password: &str) -> SavedLogin {
    SavedLogin {
        id,
        site_name: format_site_name(origin, None),
        url: format!("{origin}/login"),
        origin: origin.to_string(),
        username: username.to_string(),
        email: format!("{username}@example.invalid"),
        password: password.to_string(),
        created_at_ms: 1_000,
        updated_at_ms: 1_000,
    }
}

#[test]
fn new_vault_uses_os_keyring_creates_no_fallback_key_and_roundtrips_across_restart() {
    let dir = TestDir::new("new-keyring");
    let store = MockKeyStore::new_empty();

    let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    // Fresh empty profile should not query or mutate keyring at startup.
    assert_eq!(store.counts(), (0, 0));

    let created = vault
        .upsert(
            "https://code.example.invalid/login".to_string(),
            "synthetic-alice".to_string(),
            Some("alice@example.invalid".to_string()),
            None,
            "SynthPass!2026#01".to_string(),
            1_000,
        )
        .expect("upsert login");
    assert_eq!(created.origin, "https://code.example.invalid");
    assert_eq!(created.site_name, "Code.example.invalid");
    assert_eq!(created.url, "https://code.example.invalid/login");
    assert_eq!(created.username, "synthetic-alice");
    assert_eq!(created.email, "alice@example.invalid");
    assert_eq!(created.password_len, "SynthPass!2026#01".chars().count());

    // Key was generated, stored in keyring, verified by readback, and no .vault.key exists.
    let stored_key = store.stored_raw().expect("key stored in keyring");
    assert_eq!(stored_key.len(), 64);
    assert!(!dir.path().join(".vault.key").exists());

    vault
        .mark_never_save("https://never.example.invalid/signin")
        .expect("mark never save");
    assert!(vault.is_never_save("https://never.example.invalid"));

    let disk_raw = fs::read_to_string(dir.path().join("passwords.vault.json")).unwrap();
    assert!(!disk_raw.contains("SynthPass!2026#01"));
    assert!(!disk_raw.contains(&stored_key));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.path().join("passwords.vault.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // Simulate restart with the same keyring.
    let mut reloaded = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    assert_eq!(reloaded.summaries().len(), 1);
    assert_eq!(
        reloaded.reveal_password(created.id).as_deref(),
        Some("SynthPass!2026#01")
    );
    assert!(reloaded.is_never_save("https://never.example.invalid"));

    // Update password and delete across restart.
    reloaded
        .upsert(
            "https://code.example.invalid/login".to_string(),
            "synthetic-alice".to_string(),
            Some("alice@example.invalid".to_string()),
            None,
            "SynthPass!2026#02".to_string(),
            2_000,
        )
        .expect("update login");
    assert_eq!(
        reloaded.reveal_password(created.id).as_deref(),
        Some("SynthPass!2026#02")
    );

    assert!(reloaded.remove(created.id).expect("remove login"));
    assert!(!reloaded.remove(created.id).expect("remove already absent"));
    assert!(reloaded.summaries().is_empty());

    // Restart after deleting the last login retains never_save and monotonic IDs.
    let mut after_delete = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    assert!(after_delete.summaries().is_empty());
    assert!(after_delete.is_never_save("https://never.example.invalid"));
    let disk_after_delete = fs::read_to_string(dir.path().join("passwords.vault.json")).unwrap();
    assert!(!disk_after_delete.contains("SynthPass!2026#02"));

    let next_created = after_delete
        .upsert(
            "https://second.example.invalid".to_string(),
            "synthetic-bob".to_string(),
            None,
            None,
            "SynthPass!2026#03".to_string(),
            3_000,
        )
        .expect("insert after delete");
    assert_eq!(next_created.id, created.id + 1);
    assert!(!dir.path().join(".vault.key").exists());
}

#[test]
fn new_vault_fails_closed_when_keyring_unavailable_locked_or_unverified() {
    for (label, read_mode, write_mode) in [
        (
            "unavailable",
            MockReadMode::Error(KeyStoreError::Unavailable),
            MockWriteMode::Normal,
        ),
        (
            "locked",
            MockReadMode::Error(KeyStoreError::Locked),
            MockWriteMode::Normal,
        ),
        (
            "drop-silently",
            MockReadMode::Normal,
            MockWriteMode::DropSilently,
        ),
        (
            "readback-mismatch",
            MockReadMode::Normal,
            MockWriteMode::CorruptOnWrite("corrupted-readback-key".to_string()),
        ),
    ] {
        let dir = TestDir::new(label);
        let store = MockKeyStore::new_empty();
        store.set_read_mode(read_mode);
        store.set_write_mode(write_mode);

        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        let err = vault
            .upsert(
                "https://fail.example.invalid".to_string(),
                "synthetic-user".to_string(),
                None,
                None,
                "SynthPass!Fail01".to_string(),
                1_000,
            )
            .expect_err("new vault write must fail without verified OS keyring");
        assert!(!err.contains("SynthPass!Fail01"));
        assert!(!dir.path().join(".vault.key").exists());
        assert!(!dir.path().join("passwords.vault.json").exists());
        assert!(vault.summaries().is_empty());

        vault
            .mark_never_save("https://fail.example.invalid")
            .expect_err("mark_never_save must also fail without verified OS keyring");
        assert!(!vault.is_never_save("https://fail.example.invalid"));
        assert!(!dir.path().join(".vault.key").exists());
        assert!(!dir.path().join("passwords.vault.json").exists());
    }
}

#[test]
fn distinguishes_missing_key_from_locked_or_unavailable_and_never_overwrites_existing_vault() {
    let dir = TestDir::new("locked-missing");
    let real_key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let initial_data = VaultPlaintext {
        version: VAULT_VERSION,
        next_id: 2,
        logins: vec![synthetic_login(
            1,
            "https://keep.example.invalid",
            "synthetic-keep",
            "KeepSecret!01",
        )],
        never_save_origins: vec![],
    };
    write_synthetic_v2_vault(dir.path(), real_key, &initial_data);
    let original_bytes = fs::read(dir.path().join("passwords.vault.json")).unwrap();

    // 1. Keyring NotFound (missing key) -> distinct message, no overwrite, no new key stored.
    let missing_store = MockKeyStore::new_empty();
    let mut vault_missing =
        PasswordVault::load_from_dir_with_store(dir.path(), missing_store.boxed());
    assert!(vault_missing.summaries().is_empty());
    let err_missing = vault_missing
        .upsert(
            "https://new.example.invalid".to_string(),
            "synthetic-new".to_string(),
            None,
            None,
            "NewSecret!02".to_string(),
            2_000,
        )
        .expect_err("must not overwrite vault when key missing");
    assert!(err_missing.to_ascii_lowercase().contains("missing"));
    assert!(missing_store.stored_raw().is_none());
    assert_eq!(missing_store.counts().1, 0);
    assert_eq!(
        fs::read(dir.path().join("passwords.vault.json")).unwrap(),
        original_bytes
    );
    assert!(vault_missing.summaries().is_empty());
    assert!(vault_missing.remove(1).is_err());

    // 2. Keyring Locked -> distinct message, no overwrite, recovers once unlocked.
    let locked_store = MockKeyStore::with_key(real_key);
    locked_store.set_read_mode(MockReadMode::Error(KeyStoreError::Locked));
    let mut vault_locked =
        PasswordVault::load_from_dir_with_store(dir.path(), locked_store.boxed());
    let err_locked = vault_locked
        .upsert(
            "https://new.example.invalid".to_string(),
            "synthetic-new".to_string(),
            None,
            None,
            "NewSecret!02".to_string(),
            2_000,
        )
        .expect_err("must not overwrite vault when keyring locked");
    assert!(err_locked.to_ascii_lowercase().contains("locked"));
    assert_eq!(
        fs::read(dir.path().join("passwords.vault.json")).unwrap(),
        original_bytes
    );
    assert!(vault_locked.summaries().is_empty());

    // 3. Keyring Unavailable -> distinct message, no overwrite.
    locked_store.set_read_mode(MockReadMode::Error(KeyStoreError::Unavailable));
    let err_unavail = vault_locked
        .mark_never_save("https://skip.example.invalid")
        .expect_err("must not overwrite vault when keyring unavailable");
    assert!(err_unavail.to_ascii_lowercase().contains("unavailable"));
    assert_eq!(
        fs::read(dir.path().join("passwords.vault.json")).unwrap(),
        original_bytes
    );
    assert!(!vault_locked.is_never_save("https://skip.example.invalid"));

    // 4. Keyring unlocks -> upsert reloads existing logins first and preserves both!
    locked_store.set_read_mode(MockReadMode::Normal);
    let added = vault_locked
        .upsert(
            "https://new.example.invalid".to_string(),
            "synthetic-new".to_string(),
            None,
            None,
            "NewSecret!02".to_string(),
            2_000,
        )
        .expect("should recover and append once keyring unlocks");
    assert_eq!(added.id, 2);
    assert_eq!(vault_locked.summaries().len(), 2);
    assert_eq!(
        vault_locked.reveal_password(1).as_deref(),
        Some("KeepSecret!01")
    );
    assert_eq!(
        vault_locked.reveal_password(2).as_deref(),
        Some("NewSecret!02")
    );
}

#[test]
fn no_overwrite_on_wrong_keyring_key_or_corrupted_vault_files() {
    let dir = TestDir::new("wrong-key-corrupt");
    let real_key = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let wrong_key = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let data = VaultPlaintext {
        version: VAULT_VERSION,
        next_id: 2,
        logins: vec![synthetic_login(
            1,
            "https://protected.example.invalid",
            "synthetic-owner",
            "OwnerPass!99",
        )],
        never_save_origins: vec![],
    };
    write_synthetic_v2_vault(dir.path(), real_key, &data);
    let original_bytes = fs::read(dir.path().join("passwords.vault.json")).unwrap();

    // Wrong keyring key
    let wrong_store = MockKeyStore::with_key(wrong_key);
    let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), wrong_store.boxed());
    assert!(vault.summaries().is_empty());
    assert!(
        vault
            .upsert(
                "https://other.example.invalid".to_string(),
                "synthetic-other".to_string(),
                None,
                None,
                "OtherPass!01".to_string(),
                2_000,
            )
            .is_err()
    );
    assert_eq!(
        fs::read(dir.path().join("passwords.vault.json")).unwrap(),
        original_bytes
    );
    assert_eq!(wrong_store.stored_raw().as_deref(), Some(wrong_key));
    assert!(vault.summaries().is_empty());

    // Corrupted JSON & tampered ciphertext & unsupported version
    for bad_payload in [
        b"{not-valid-json".to_vec(),
        serde_json::to_vec(&EncryptedVaultFile {
            version: VAULT_VERSION,
            nonce_b64: Some("AAAAAAAAAAAAAAAA".to_string()),
            cipher_b64: "dGFtcGVyZWQ=".to_string(),
            mac_hex: String::new(),
        })
        .unwrap(),
        serde_json::to_vec(&EncryptedVaultFile {
            version: 99,
            nonce_b64: Some("AAAAAAAAAAAAAAAA".to_string()),
            cipher_b64: "dGFtcGVyZWQ=".to_string(),
            mac_hex: String::new(),
        })
        .unwrap(),
    ] {
        let corrupt_dir = TestDir::new("corrupt-payload");
        fs::write(
            corrupt_dir.path().join("passwords.vault.json"),
            &bad_payload,
        )
        .unwrap();
        let store = MockKeyStore::with_key(real_key);
        let mut corrupt_vault =
            PasswordVault::load_from_dir_with_store(corrupt_dir.path(), store.boxed());
        assert!(
            corrupt_vault
                .upsert(
                    "https://x.example.invalid".to_string(),
                    "u".to_string(),
                    None,
                    None,
                    "P@ss1234".to_string(),
                    1_000,
                )
                .is_err()
        );
        assert!(corrupt_vault.remove(1).is_err());
        assert!(
            corrupt_vault
                .mark_never_save("https://x.example.invalid")
                .is_err()
        );
        assert_eq!(
            fs::read(corrupt_dir.path().join("passwords.vault.json")).unwrap(),
            bad_payload
        );
        assert!(corrupt_vault.summaries().is_empty());
    }
}

#[test]
fn legacy_fallback_migration_authenticates_verifies_readback_and_removes_old_key() {
    let dir = TestDir::new("legacy-migrate-ok");
    let legacy_key = "111122223333444455556666777788889999aaaabbbbccccddddeeeeffff0000";
    let legacy_data = VaultPlaintext {
        version: VAULT_VERSION,
        next_id: 2,
        logins: vec![synthetic_login(
            1,
            "https://legacy.example.invalid",
            "synthetic-legacy",
            "LegacyPass!01",
        )],
        never_save_origins: vec!["https://ignored.example.invalid".to_string()],
    };
    write_synthetic_v2_vault(dir.path(), legacy_key, &legacy_data);
    fs::write(dir.path().join(".vault.key"), legacy_key).unwrap();

    let store = MockKeyStore::new_empty();
    let vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());

    // Authenticated, migrated to keyring, verified via readback, and old .vault.key removed.
    assert_eq!(vault.summaries().len(), 1);
    assert_eq!(vault.reveal_password(1).as_deref(), Some("LegacyPass!01"));
    assert!(vault.is_never_save("https://ignored.example.invalid"));
    assert_eq!(store.stored_raw().as_deref(), Some(legacy_key));
    assert!(!dir.path().join(".vault.key").exists());
    // get_key called at least twice (initial NotFound + post-store readback verification).
    assert!(store.counts().0 >= 2);
    assert_eq!(store.counts().1, 1);

    // Restart uses OS keyring without needing .vault.key.
    let mut restarted = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    assert_eq!(restarted.summaries().len(), 1);
    assert_eq!(
        restarted.reveal_password(1).as_deref(),
        Some("LegacyPass!01")
    );
    restarted
        .upsert(
            "https://post-migrate.example.invalid".to_string(),
            "synthetic-after".to_string(),
            None,
            None,
            "PostMigrate!02".to_string(),
            2_000,
        )
        .expect("write after migration");
    assert!(!dir.path().join(".vault.key").exists());

    let restarted2 = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    assert_eq!(restarted2.summaries().len(), 2);
}

#[test]
fn legacy_fallback_migration_refuses_unauthenticated_wrong_key_or_tampered_vault() {
    let dir = TestDir::new("legacy-unauth");
    let real_key = "22223333444455556666777788889999aaaabbbbccccddddeeeeffff00001111";
    let wrong_legacy_key = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
    let data = VaultPlaintext {
        version: VAULT_VERSION,
        next_id: 2,
        logins: vec![synthetic_login(
            1,
            "https://legacy.example.invalid",
            "synthetic-legacy",
            "LegacyPass!01",
        )],
        never_save_origins: vec![],
    };
    write_synthetic_v2_vault(dir.path(), real_key, &data);
    fs::write(dir.path().join(".vault.key"), wrong_legacy_key).unwrap();
    let original_vault = fs::read(dir.path().join("passwords.vault.json")).unwrap();

    let store = MockKeyStore::new_empty();
    let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    assert!(vault.summaries().is_empty());
    // Must NOT import unauthenticated key into keyring or delete .vault.key.
    assert!(store.stored_raw().is_none());
    assert_eq!(store.counts().1, 0);
    assert!(dir.path().join(".vault.key").exists());
    assert!(
        vault
            .upsert(
                "https://new.example.invalid".to_string(),
                "u".to_string(),
                None,
                None,
                "Pass!1234".to_string(),
                2_000,
            )
            .is_err()
    );
    assert_eq!(
        fs::read(dir.path().join("passwords.vault.json")).unwrap(),
        original_vault
    );
}

#[test]
fn legacy_fallback_migration_handles_store_failure_readback_failure_and_interrupted_cleanup() {
    let legacy_key = "3333444455556666777788889999aaaabbbbccccddddeeeeffff000011112222";
    let data = VaultPlaintext {
        version: VAULT_VERSION,
        next_id: 2,
        logins: vec![synthetic_login(
            1,
            "https://legacy.example.invalid",
            "synthetic-legacy",
            "LegacySecret!77",
        )],
        never_save_origins: vec![],
    };

    // Case A: keyring store fails during load -> keeps .vault.key, retains read access, blocks writes until recovered.
    {
        let dir = TestDir::new("legacy-store-fail");
        write_synthetic_v2_vault(dir.path(), legacy_key, &data);
        fs::write(dir.path().join(".vault.key"), legacy_key).unwrap();
        let original_vault = fs::read(dir.path().join("passwords.vault.json")).unwrap();

        let store = MockKeyStore::new_empty();
        store.set_write_mode(MockWriteMode::Error(KeyStoreError::Unavailable));
        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert_eq!(vault.summaries().len(), 1);
        assert_eq!(vault.reveal_password(1).as_deref(), Some("LegacySecret!77"));
        assert!(dir.path().join(".vault.key").exists());

        // Writes fail while keyring store still fails, without mutating memory or disk.
        assert!(
            vault
                .upsert(
                    "https://added.example.invalid".to_string(),
                    "bob".to_string(),
                    None,
                    None,
                    "AddedSecret!88".to_string(),
                    2_000,
                )
                .is_err()
        );
        assert_eq!(vault.summaries().len(), 1);
        assert!(dir.path().join(".vault.key").exists());
        assert_eq!(
            fs::read(dir.path().join("passwords.vault.json")).unwrap(),
            original_vault
        );

        // Keyring recovers -> next write completes verified migration, removes .vault.key, and saves.
        store.set_write_mode(MockWriteMode::Normal);
        vault
            .upsert(
                "https://added.example.invalid".to_string(),
                "bob".to_string(),
                None,
                None,
                "AddedSecret!88".to_string(),
                2_000,
            )
            .expect("migration and write should succeed once keyring recovers");
        assert_eq!(vault.summaries().len(), 2);
        assert_eq!(store.stored_raw().as_deref(), Some(legacy_key));
        assert!(!dir.path().join(".vault.key").exists());
    }

    // Case B: keyring set_key returns Ok but readback mismatches -> MUST NOT remove .vault.key.
    {
        let dir = TestDir::new("legacy-readback-fail");
        write_synthetic_v2_vault(dir.path(), legacy_key, &data);
        fs::write(dir.path().join(".vault.key"), legacy_key).unwrap();

        let store = MockKeyStore::new_empty();
        store.set_write_mode(MockWriteMode::CorruptOnWrite(
            "wrong-readback-value".to_string(),
        ));
        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert_eq!(vault.summaries().len(), 1);
        assert!(dir.path().join(".vault.key").exists());
        assert!(vault.remove(1).is_err());
        assert_eq!(vault.summaries().len(), 1);
        assert!(dir.path().join(".vault.key").exists());
    }

    // Case C: interrupted AFTER verified store, BEFORE .vault.key deletion -> restart cleans up .vault.key.
    {
        let dir = TestDir::new("legacy-interrupted-unlink");
        write_synthetic_v2_vault(dir.path(), legacy_key, &data);
        fs::write(dir.path().join(".vault.key"), legacy_key).unwrap();

        let store = MockKeyStore::with_key(legacy_key);
        let vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert_eq!(vault.summaries().len(), 1);
        assert!(!dir.path().join(".vault.key").exists());
    }

    // Case D: keyring locked during legacy load -> retains read access; if keyring later unlocks with a DIFFERENT key, refuses to overwrite keyring.
    {
        let dir = TestDir::new("legacy-locked-then-conflict");
        write_synthetic_v2_vault(dir.path(), legacy_key, &data);
        fs::write(dir.path().join(".vault.key"), legacy_key).unwrap();

        let other_key = "9999888877776666555544443333222211110000ffffeeddccbbaa9988776655";
        let store = MockKeyStore::with_key(other_key);
        store.set_read_mode(MockReadMode::Error(KeyStoreError::Locked));

        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert_eq!(vault.summaries().len(), 1);
        assert!(dir.path().join(".vault.key").exists());

        // Unlock keyring (which holds a different key) -> must refuse to clobber keyring or delete .vault.key.
        store.set_read_mode(MockReadMode::Normal);
        assert!(
            vault
                .upsert(
                    "https://conflict.example.invalid".to_string(),
                    "u".to_string(),
                    None,
                    None,
                    "ConflictPass!1".to_string(),
                    3_000,
                )
                .is_err()
        );
        assert_eq!(store.stored_raw().as_deref(), Some(other_key));
        assert!(dir.path().join(".vault.key").exists());
        assert_eq!(vault.summaries().len(), 1);
    }
}

#[test]
fn orphan_fallback_key_without_vault_is_not_imported_for_new_vault() {
    let dir = TestDir::new("orphan-key");
    let orphan_key = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    fs::write(dir.path().join(".vault.key"), orphan_key).unwrap();

    let store = MockKeyStore::new_empty();
    let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    assert!(store.stored_raw().is_none());

    vault
        .upsert(
            "https://fresh.example.invalid".to_string(),
            "synthetic-fresh".to_string(),
            None,
            None,
            "FreshPass!01".to_string(),
            1_000,
        )
        .expect("new vault uses freshly generated OS keyring key");
    let stored = store.stored_raw().expect("new key in keyring");
    assert_ne!(stored, orphan_key);
}

#[test]
fn failed_disk_write_does_not_leave_in_memory_updates_applied() {
    let dir = TestDir::new("failed-disk-write");
    let store = MockKeyStore::new_empty();
    let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());

    let initial = vault
        .upsert(
            "https://stable.example.invalid".to_string(),
            "synthetic-stable".to_string(),
            None,
            None,
            "StablePass!01".to_string(),
            1_000,
        )
        .expect("initial upsert");
    assert_eq!(vault.summaries().len(), 1);

    // Replace `passwords.vault.json` with a non-empty directory so atomic rename fails
    // reliably across users (including root) without modifying permissions.
    let vault_path = dir.path().join("passwords.vault.json");
    let saved_bytes = fs::read(&vault_path).unwrap();
    fs::remove_file(&vault_path).unwrap();
    fs::create_dir(&vault_path).unwrap();
    fs::write(vault_path.join("blocker"), b"x").unwrap();

    // 1. Failed upsert (new entry) must not appear in memory.
    assert!(
        vault
            .upsert(
                "https://unsaved.example.invalid".to_string(),
                "synthetic-unsaved".to_string(),
                None,
                None,
                "UnsavedPass!02".to_string(),
                2_000,
            )
            .is_err()
    );
    assert_eq!(vault.summaries().len(), 1);
    assert!(
        vault
            .matching_for_origin("https://unsaved.example.invalid")
            .is_empty()
    );

    // 2. Failed upsert (update existing password) must keep old password in memory.
    assert!(
        vault
            .upsert(
                "https://stable.example.invalid".to_string(),
                "synthetic-stable".to_string(),
                None,
                None,
                "ChangedButUnsaved!03".to_string(),
                3_000,
            )
            .is_err()
    );
    assert_eq!(
        vault.reveal_password(initial.id).as_deref(),
        Some("StablePass!01")
    );

    // 3. Failed mark_never_save must not mark origin in memory.
    assert!(
        vault
            .mark_never_save("https://unsaved-never.example.invalid")
            .is_err()
    );
    assert!(!vault.is_never_save("https://unsaved-never.example.invalid"));

    // 4. Failed remove must not remove entry from memory.
    assert!(vault.remove(initial.id).is_err());
    assert_eq!(vault.summaries().len(), 1);
    assert_eq!(
        vault.reveal_password(initial.id).as_deref(),
        Some("StablePass!01")
    );

    // Restore vault file and verify subsequent write succeeds with clean state and ID continuity.
    fs::remove_dir_all(&vault_path).unwrap();
    fs::write(&vault_path, saved_bytes).unwrap();
    let next = vault
        .upsert(
            "https://after-recovery.example.invalid".to_string(),
            "synthetic-recovered".to_string(),
            None,
            None,
            "RecoveredPass!04".to_string(),
            4_000,
        )
        .expect("write after disk recovery");
    assert_eq!(next.id, initial.id + 1);
    assert_eq!(vault.summaries().len(), 2);
}

#[test]
fn debug_and_error_outputs_never_leak_passwords_or_master_keys() {
    let synthetic_pw = "UltraSecretSyntheticPassword!987654";
    let synthetic_key = "deadbeefcafebabe0123456789abcdef0123456789abcdefdeadbeefcafebabe";

    let login = synthetic_login(1, "https://redact.example.invalid", "u", synthetic_pw);
    let login_dbg = format!("{login:?}");
    assert!(!login_dbg.contains(synthetic_pw));
    assert!(login_dbg.contains("[REDACTED]"));

    let prompt = PendingSavePasswordPrompt {
        tab_id: 1,
        site_name: "Redact".to_string(),
        url: "https://redact.example.invalid/login".to_string(),
        origin: "https://redact.example.invalid".to_string(),
        username: "u".to_string(),
        email: "u@example.invalid".to_string(),
        password: synthetic_pw.to_string(),
        is_update: false,
    };
    let prompt_dbg = format!("{prompt:?}");
    assert!(!prompt_dbg.contains(synthetic_pw));
    assert!(prompt_dbg.contains("[REDACTED]"));

    let secret_key = SecretKey::new(synthetic_key.to_string()).unwrap();
    let key_dbg = format!("{secret_key:?}");
    assert!(!key_dbg.contains(synthetic_key));
    assert!(key_dbg.contains("[REDACTED]"));

    let dir = TestDir::new("redact-errors");
    let data = VaultPlaintext {
        version: VAULT_VERSION,
        next_id: 2,
        logins: vec![login],
        never_save_origins: vec![],
    };
    write_synthetic_v2_vault(dir.path(), synthetic_key, &data);

    let wrong_key = "0000111122223333444455556666777788889999aaaabbbbccccddddeeeeffff";
    let store = MockKeyStore::with_key(wrong_key);
    let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    let err = vault
        .upsert(
            "https://redact.example.invalid".to_string(),
            "u".to_string(),
            None,
            None,
            synthetic_pw.to_string(),
            2_000,
        )
        .expect_err("wrong key must fail");
    assert!(!err.contains(synthetic_pw));
    assert!(!err.contains(synthetic_key));
    assert!(!err.contains(wrong_key));
}

#[test]
fn mid_session_keyring_loss_or_change_blocks_write_without_memory_mutation() {
    let dir = TestDir::new("mid-session-loss");
    let store = MockKeyStore::new_empty();
    let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());

    let created = vault
        .upsert(
            "https://session.example.invalid".to_string(),
            "synthetic-user".to_string(),
            None,
            None,
            "SessionPass!01".to_string(),
            1_000,
        )
        .expect("initial save");
    let original_bytes = fs::read(dir.path().join("passwords.vault.json")).unwrap();

    // Keyring suddenly becomes locked mid-session.
    store.set_read_mode(MockReadMode::Error(KeyStoreError::Locked));
    assert!(vault.remove(created.id).is_err());
    assert_eq!(vault.summaries().len(), 1);
    assert_eq!(
        fs::read(dir.path().join("passwords.vault.json")).unwrap(),
        original_bytes
    );

    // Keyring entry gets replaced with a different key mid-session.
    store.set_read_mode(MockReadMode::Override(KeyLookup::Found(
        SecretKey::new("different-key-mid-session".to_string()).unwrap(),
    )));
    assert!(
        vault
            .upsert(
                "https://session2.example.invalid".to_string(),
                "synthetic-user2".to_string(),
                None,
                None,
                "SessionPass!02".to_string(),
                2_000,
            )
            .is_err()
    );
    assert_eq!(vault.summaries().len(), 1);
    assert_eq!(
        fs::read(dir.path().join("passwords.vault.json")).unwrap(),
        original_bytes
    );
}

#[cfg(target_os = "linux")]
#[test]
fn legacy_v1_openssl_vault_migrates_key_to_keyring_and_upgrades_to_v2_on_save() {
    // Skip only if `openssl` CLI is not installed in the local test environment.
    let Ok(mut child) = Command::new("openssl")
        .args([
            "enc",
            "-aes-256-cbc",
            "-pbkdf2",
            "-iter",
            "100000",
            "-pass",
            "stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };

    let legacy_key = "444455556666777788889999aaaabbbbccccddddeeeeffff0000111122223333";
    let plain = VaultPlaintext {
        version: VAULT_VERSION_LEGACY_OPENSSL,
        next_id: 2,
        logins: vec![synthetic_login(
            1,
            "https://v1.example.invalid",
            "synthetic-v1",
            "LegacyV1Pass!42",
        )],
        never_save_origins: vec![],
    };
    let plain_bytes = serde_json::to_vec(&plain).unwrap();
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(legacy_key.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.write_all(&plain_bytes).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "openssl v1 fixture encryption failed");

    let cipher_b64 = base64::engine::general_purpose::STANDARD.encode(&out.stdout);
    let mac_hex = compute_mac(legacy_key, &cipher_b64);
    let envelope = EncryptedVaultFile {
        version: VAULT_VERSION_LEGACY_OPENSSL,
        nonce_b64: None,
        cipher_b64,
        mac_hex,
    };

    let dir = TestDir::new("legacy-v1-openssl");
    fs::write(
        dir.path().join("passwords.vault.json"),
        serde_json::to_vec_pretty(&envelope).unwrap(),
    )
    .unwrap();
    fs::write(dir.path().join(".vault.key"), legacy_key).unwrap();

    let store = MockKeyStore::new_empty();
    let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    assert_eq!(vault.summaries().len(), 1);
    assert_eq!(vault.reveal_password(1).as_deref(), Some("LegacyV1Pass!42"));
    assert_eq!(store.stored_raw().as_deref(), Some(legacy_key));
    assert!(!dir.path().join(".vault.key").exists());

    // Next save upgrades the on-disk format from v1 to v2 AES-256-GCM.
    vault
        .mark_never_save("https://v1-never.example.invalid")
        .expect("upgrade v1 vault on save");
    let upgraded: EncryptedVaultFile =
        serde_json::from_str(&fs::read_to_string(dir.path().join("passwords.vault.json")).unwrap())
            .unwrap();
    assert_eq!(upgraded.version, VAULT_VERSION);
    assert!(upgraded.nonce_b64.is_some());

    let reloaded = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
    assert_eq!(reloaded.summaries().len(), 1);
    assert_eq!(
        reloaded.reveal_password(1).as_deref(),
        Some("LegacyV1Pass!42")
    );
    assert!(reloaded.is_never_save("https://v1-never.example.invalid"));
}

#[test]
fn new_key_verification_failed_rechecks_without_overwriting_conflicting_key_and_recovers() {
    // Case A: initial write drops silently -> another profile writes a conflicting OS key ->
    // retry MUST NOT overwrite or adopt the conflicting key.
    {
        let dir = TestDir::new("new-key-verify-conflict");
        let store = MockKeyStore::new_empty();
        store.set_write_mode(MockWriteMode::DropSilently);

        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert!(
            vault
                .upsert(
                    "https://retry.example.invalid".to_string(),
                    "u1".to_string(),
                    None,
                    None,
                    "RetryPass!01".to_string(),
                    1_000,
                )
                .is_err()
        );
        assert_eq!(store.counts().1, 1);
        assert!(!dir.path().join("passwords.vault.json").exists());

        // Another profile/instance writes a different key into the shared OS keyring service.
        let intervening_key = "77776666555544443333222211110000fedcba9876543210fedcba9876543210";
        store.set_write_mode(MockWriteMode::Normal);
        store.set_stored_directly(Some(intervening_key));

        let err = vault
            .upsert(
                "https://retry.example.invalid".to_string(),
                "u1".to_string(),
                None,
                None,
                "RetryPass!01".to_string(),
                2_000,
            )
            .expect_err("must refuse to overwrite or adopt intervening OS key");
        assert!(!err.contains(intervening_key));
        assert!(!err.contains("RetryPass!01"));
        assert_eq!(
            store.counts().1,
            1,
            "must not call set_key over conflicting key"
        );
        assert_eq!(store.stored_raw().as_deref(), Some(intervening_key));
        assert!(!dir.path().join("passwords.vault.json").exists());
        assert!(vault.summaries().is_empty());

        // Also verify mark_never_save stays blocked without overwriting.
        assert!(
            vault
                .mark_never_save("https://retry.example.invalid")
                .is_err()
        );
        assert_eq!(store.counts().1, 1);
        assert_eq!(store.stored_raw().as_deref(), Some(intervening_key));
        assert!(!dir.path().join("passwords.vault.json").exists());
    }

    // Case B: set_key actually stored attempted_key, but immediate readback transiently failed ->
    // retry verifies the intended key is present and reuses it without calling set_key again.
    {
        let dir = TestDir::new("new-key-verify-reuse");
        let store = MockKeyStore::new_empty();
        store.fail_next_get_after_set(KeyStoreError::Locked);

        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert!(
            vault
                .upsert(
                    "https://reuse.example.invalid".to_string(),
                    "u2".to_string(),
                    None,
                    None,
                    "ReusePass!02".to_string(),
                    1_000,
                )
                .is_err()
        );
        assert_eq!(store.counts().1, 1);
        let attempted_key = store
            .stored_raw()
            .expect("attempted key persisted in keyring");
        assert!(!dir.path().join("passwords.vault.json").exists());

        // Keyring is readable again and returns our exact attempted key.
        let saved = vault
            .upsert(
                "https://reuse.example.invalid".to_string(),
                "u2".to_string(),
                None,
                None,
                "ReusePass!02".to_string(),
                2_000,
            )
            .expect("retry should reuse verified intended key");
        assert_eq!(
            store.counts().1,
            1,
            "must reuse verified attempted key without rewriting"
        );
        assert_eq!(store.stored_raw().as_deref(), Some(attempted_key.as_str()));

        let reloaded = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert_eq!(
            reloaded.reveal_password(saved.id).as_deref(),
            Some("ReusePass!02")
        );
    }

    // Case C: initial write dropped silently and keyring is truly absent on retry ->
    // retry stores and verifies the intended key and commits cleanly.
    {
        let dir = TestDir::new("new-key-verify-absent-retry");
        let store = MockKeyStore::new_empty();
        store.set_write_mode(MockWriteMode::DropSilently);

        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert!(
            vault
                .upsert(
                    "https://absent.example.invalid".to_string(),
                    "u3".to_string(),
                    None,
                    None,
                    "AbsentPass!03".to_string(),
                    1_000,
                )
                .is_err()
        );
        assert_eq!(store.counts().1, 1);
        assert!(store.stored_raw().is_none());

        // Keyring storage recovers and is still empty -> retry stores and verifies key.
        store.set_write_mode(MockWriteMode::Normal);
        let saved = vault
            .upsert(
                "https://absent.example.invalid".to_string(),
                "u3".to_string(),
                None,
                None,
                "AbsentPass!03".to_string(),
                2_000,
            )
            .expect("retry should succeed when keyring entry is truly absent");
        assert_eq!(store.counts().1, 2);
        assert!(store.stored_raw().is_some());

        let reloaded = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert_eq!(
            reloaded.reveal_password(saved.id).as_deref(),
            Some("AbsentPass!03")
        );
    }
}

#[test]
fn legacy_migration_blocks_writes_and_retries_when_matching_fallback_key_removal_fails() {
    use std::sync::atomic::AtomicBool;

    let legacy_key = "55556666777788889999aaaabbbbccccddddeeeeffff00001111222233334444";
    let data = VaultPlaintext {
        version: VAULT_VERSION,
        next_id: 2,
        logins: vec![synthetic_login(
            1,
            "https://cleanup.example.invalid",
            "synthetic-legacy",
            "CleanupSecret!01",
        )],
        never_save_origins: vec![],
    };

    // Case A: removal fails immediately after authenticated migration at load time.
    {
        let dir = TestDir::new("legacy-cleanup-fail-load");
        write_synthetic_v2_vault(dir.path(), legacy_key, &data);
        fs::write(dir.path().join(".vault.key"), legacy_key).unwrap();
        let original_vault = fs::read(dir.path().join("passwords.vault.json")).unwrap();

        let fail_remove = Arc::new(AtomicBool::new(true));
        let hook_flag = fail_remove.clone();
        let hook: FallbackRemoveHook = Arc::new(move |path| {
            if hook_flag.load(Ordering::SeqCst) {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated unlink failure",
                ))
            } else {
                fs::remove_file(path)
            }
        });

        let store = MockKeyStore::new_empty();
        let mut vault = PasswordVault::load_from_dir_with_store_and_remove_hook(
            dir.path(),
            store.boxed(),
            Some(hook),
        );

        // Key migrated and data remains readable/recoverable, but .vault.key is still on disk.
        assert_eq!(store.stored_raw().as_deref(), Some(legacy_key));
        assert_eq!(vault.summaries().len(), 1);
        assert_eq!(
            vault.reveal_password(1).as_deref(),
            Some("CleanupSecret!01")
        );
        assert!(dir.path().join(".vault.key").exists());

        // Writes MUST be blocked with a safe actionable error while .vault.key removal fails.
        let err = vault
            .upsert(
                "https://blocked.example.invalid".to_string(),
                "bob".to_string(),
                None,
                None,
                "BlockedPass!02".to_string(),
                2_000,
            )
            .expect_err("writes must fail closed while matching .vault.key cannot be removed");
        assert!(err.contains(".vault.key"));
        assert!(!err.contains(legacy_key));
        assert!(!err.contains("BlockedPass!02"));
        assert!(!err.contains("CleanupSecret!01"));
        assert_eq!(vault.summaries().len(), 1);
        assert!(dir.path().join(".vault.key").exists());
        assert_eq!(
            fs::read(dir.path().join("passwords.vault.json")).unwrap(),
            original_vault
        );

        // If OS keyring loses the key while cleanup is pending, even after unlink permissions recover,
        // it MUST NOT delete .vault.key (keeps data recoverable!).
        fail_remove.store(false, Ordering::SeqCst);
        store.set_read_mode(MockReadMode::Override(KeyLookup::NotFound));
        assert!(
            vault
                .mark_never_save("https://blocked.example.invalid")
                .is_err()
        );
        assert!(dir.path().join(".vault.key").exists());

        // Once OS keyring readback matches and unlink succeeds, next write cleans up .vault.key and succeeds.
        store.set_read_mode(MockReadMode::Normal);
        vault
            .upsert(
                "https://recovered.example.invalid".to_string(),
                "bob".to_string(),
                None,
                None,
                "RecoveredPass!03".to_string(),
                3_000,
            )
            .expect("write should succeed after matching .vault.key is removed");
        assert!(!dir.path().join(".vault.key").exists());
        assert_eq!(vault.summaries().len(), 2);
        assert_eq!(
            vault.reveal_password(2).as_deref(),
            Some("RecoveredPass!03")
        );
    }

    // Case B: removal fails on deferred migration (keyring was initially unavailable at load).
    {
        let dir = TestDir::new("legacy-cleanup-fail-deferred");
        write_synthetic_v2_vault(dir.path(), legacy_key, &data);
        fs::write(dir.path().join(".vault.key"), legacy_key).unwrap();
        let original_vault = fs::read(dir.path().join("passwords.vault.json")).unwrap();

        let fail_remove = Arc::new(AtomicBool::new(true));
        let hook_flag = fail_remove.clone();
        let hook: FallbackRemoveHook = Arc::new(move |path| {
            if hook_flag.load(Ordering::SeqCst) {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated deferred unlink failure",
                ))
            } else {
                fs::remove_file(path)
            }
        });

        let store = MockKeyStore::new_empty();
        store.set_write_mode(MockWriteMode::Error(KeyStoreError::Unavailable));
        let mut vault = PasswordVault::load_from_dir_with_store_and_remove_hook(
            dir.path(),
            store.boxed(),
            Some(hook),
        );
        assert_eq!(vault.summaries().len(), 1);
        assert!(dir.path().join(".vault.key").exists());

        // Keyring recovers, but .vault.key removal fails: key is stored & verified, write is blocked.
        store.set_write_mode(MockWriteMode::Normal);
        let err = vault
            .upsert(
                "https://deferred.example.invalid".to_string(),
                "carol".to_string(),
                None,
                None,
                "DeferredPass!04".to_string(),
                2_000,
            )
            .expect_err("deferred migration must block write if .vault.key removal fails");
        assert!(err.contains(".vault.key"));
        assert!(!err.contains(legacy_key));
        assert_eq!(store.stored_raw().as_deref(), Some(legacy_key));
        assert!(dir.path().join(".vault.key").exists());
        assert_eq!(vault.summaries().len(), 1);
        assert_eq!(
            fs::read(dir.path().join("passwords.vault.json")).unwrap(),
            original_vault
        );

        // Once removal succeeds, retry cleans up .vault.key and commits write.
        fail_remove.store(false, Ordering::SeqCst);
        vault
            .upsert(
                "https://deferred.example.invalid".to_string(),
                "carol".to_string(),
                None,
                None,
                "DeferredPass!04".to_string(),
                3_000,
            )
            .expect("write should succeed after deferred cleanup succeeds");
        assert!(!dir.path().join(".vault.key").exists());
        assert_eq!(vault.summaries().len(), 2);
    }

    // Case C: keyring already has the matching key at load (interrupted unlink), and removal still fails.
    {
        let dir = TestDir::new("legacy-cleanup-fail-restart");
        write_synthetic_v2_vault(dir.path(), legacy_key, &data);
        fs::write(dir.path().join(".vault.key"), legacy_key).unwrap();

        let fail_remove = Arc::new(AtomicBool::new(true));
        let hook_flag = fail_remove.clone();
        let hook: FallbackRemoveHook = Arc::new(move |path| {
            if hook_flag.load(Ordering::SeqCst) {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated restart unlink failure",
                ))
            } else {
                fs::remove_file(path)
            }
        });

        let store = MockKeyStore::with_key(legacy_key);
        let mut vault = PasswordVault::load_from_dir_with_store_and_remove_hook(
            dir.path(),
            store.boxed(),
            Some(hook),
        );
        assert_eq!(vault.summaries().len(), 1);
        assert!(vault.remove(1).is_err());
        assert!(dir.path().join(".vault.key").exists());
        assert_eq!(vault.summaries().len(), 1);

        fail_remove.store(false, Ordering::SeqCst);
        assert!(vault.remove(1).expect("remove after cleanup succeeds"));
        assert!(!dir.path().join(".vault.key").exists());
        assert!(vault.summaries().is_empty());
    }
}

#[test]
fn unrelated_fallback_file_is_preserved_and_key_conflicts_are_handled_safely() {
    let real_key = "6666777788889999aaaabbbbccccddddeeeeffff000011112222333344445555";
    let unrelated_key = "1010101020202020303030304040404050505050606060607070707080808080";
    let wrong_os_key = "9090909080808080707070706060606050505050404040403030303020202020";
    let data = VaultPlaintext {
        version: VAULT_VERSION,
        next_id: 2,
        logins: vec![synthetic_login(
            1,
            "https://safe.example.invalid",
            "synthetic-owner",
            "SafeOwner!01",
        )],
        never_save_origins: vec![],
    };

    // Case A: authenticated OS keyring vault + unrelated .vault.key -> never delete unrelated file.
    {
        let dir = TestDir::new("unrelated-fallback-preserve");
        write_synthetic_v2_vault(dir.path(), real_key, &data);
        fs::write(dir.path().join(".vault.key"), unrelated_key).unwrap();

        let store = MockKeyStore::with_key(real_key);
        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert_eq!(vault.summaries().len(), 1);
        assert_eq!(
            fs::read_to_string(dir.path().join(".vault.key")).unwrap(),
            unrelated_key
        );

        vault
            .mark_never_save("https://skip.example.invalid")
            .expect("write should succeed while preserving unrelated .vault.key");
        assert_eq!(
            fs::read_to_string(dir.path().join(".vault.key")).unwrap(),
            unrelated_key
        );
    }

    // Case B: authenticated legacy .vault.key + conflicting OS keyring key ->
    // keep data readable, never overwrite OS keyring or delete .vault.key, block writes.
    {
        let dir = TestDir::new("auth-legacy-vs-conflicting-os");
        write_synthetic_v2_vault(dir.path(), real_key, &data);
        fs::write(dir.path().join(".vault.key"), real_key).unwrap();
        let original_vault = fs::read(dir.path().join("passwords.vault.json")).unwrap();

        let store = MockKeyStore::with_key(wrong_os_key);
        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert_eq!(vault.summaries().len(), 1);
        assert_eq!(vault.reveal_password(1).as_deref(), Some("SafeOwner!01"));

        let err = vault
            .upsert(
                "https://blocked.example.invalid".to_string(),
                "u".to_string(),
                None,
                None,
                "Blocked!02".to_string(),
                2_000,
            )
            .expect_err("conflicting OS keyring key must block writes");
        assert!(!err.contains(real_key));
        assert!(!err.contains(wrong_os_key));
        assert_eq!(store.stored_raw().as_deref(), Some(wrong_os_key));
        assert_eq!(store.counts().1, 0);
        assert!(dir.path().join(".vault.key").exists());
        assert_eq!(
            fs::read(dir.path().join("passwords.vault.json")).unwrap(),
            original_vault
        );
    }

    // Case C: unauthenticated key conflict (neither OS keyring key nor .vault.key decrypts vault) ->
    // fail closed, keep both untouched, never import or delete .vault.key, never overwrite vault.
    {
        let dir = TestDir::new("unauth-key-conflict");
        write_synthetic_v2_vault(dir.path(), real_key, &data);
        fs::write(dir.path().join(".vault.key"), unrelated_key).unwrap();
        let original_vault = fs::read(dir.path().join("passwords.vault.json")).unwrap();

        let store = MockKeyStore::with_key(wrong_os_key);
        let mut vault = PasswordVault::load_from_dir_with_store(dir.path(), store.boxed());
        assert!(vault.summaries().is_empty());

        let err = vault
            .upsert(
                "https://blocked.example.invalid".to_string(),
                "u".to_string(),
                None,
                None,
                "Blocked!03".to_string(),
                2_000,
            )
            .expect_err("unauthenticated key conflict must block writes");
        assert!(!err.contains(real_key));
        assert!(!err.contains(wrong_os_key));
        assert!(!err.contains(unrelated_key));
        assert_eq!(store.stored_raw().as_deref(), Some(wrong_os_key));
        assert_eq!(store.counts().1, 0);
        assert_eq!(
            fs::read_to_string(dir.path().join(".vault.key")).unwrap(),
            unrelated_key
        );
        assert_eq!(
            fs::read(dir.path().join("passwords.vault.json")).unwrap(),
            original_vault
        );
    }
}

#[test]
fn debug_output_redacts_url_userinfo_query_fragment_usernames_emails_and_passwords() {
    let userinfo_user = "alice-userinfo";
    let userinfo_pass = "UrlSecret99";
    let query_token = "QueryTok123";
    let fragment_token = "FragTok789";
    let username = "sensitive-username-xyz";
    let email = "sensitive.email@example.invalid";
    let password = "UltraSecretPassword!4567";
    let origin_user = "origin-user";
    let origin_pass = "OriginPass88";
    let origin_query = "OriginQueryToken";
    let origin_frag = "OriginFragToken";

    let raw_url = format!(
        "https://{userinfo_user}:{userinfo_pass}@auth.example.invalid:8443/oauth/callback?token={query_token}&code=Code456#access_token={fragment_token}"
    );
    let raw_origin = format!(
        "https://{origin_user}:{origin_pass}@auth.example.invalid:8443/?q={origin_query}#{origin_frag}"
    );

    let login = SavedLogin {
        id: 42,
        site_name: "Auth".to_string(),
        url: raw_url.clone(),
        origin: raw_origin.clone(),
        username: username.to_string(),
        email: email.to_string(),
        password: password.to_string(),
        created_at_ms: 1_000,
        updated_at_ms: 2_000,
    };
    let summary = PasswordVault::to_summary(&login);
    let prompt = PendingSavePasswordPrompt {
        tab_id: 7,
        site_name: "Auth".to_string(),
        url: raw_url.clone(),
        origin: raw_origin.clone(),
        username: username.to_string(),
        email: email.to_string(),
        password: password.to_string(),
        is_update: true,
    };
    let plaintext = VaultPlaintext {
        version: VAULT_VERSION,
        next_id: 43,
        logins: vec![login.clone()],
        never_save_origins: vec![
            raw_url.clone(),
            "user:pass@schemeless.invalid/login?secret=NoSchemeTok#NoSchemeFrag".to_string(),
            "mailto:private.mailbox@example.invalid".to_string(),
        ],
    };

    let forbidden = [
        userinfo_user,
        userinfo_pass,
        query_token,
        "Code456",
        fragment_token,
        username,
        email,
        password,
        origin_user,
        origin_pass,
        origin_query,
        origin_frag,
        "NoSchemeTok",
        "NoSchemeFrag",
        "private.mailbox@example.invalid",
    ];

    for (label, dbg) in [
        ("SavedLogin", format!("{login:?}")),
        ("SavedLoginSummary", format!("{summary:?}")),
        ("PendingSavePasswordPrompt", format!("{prompt:?}")),
        ("VaultPlaintext", format!("{plaintext:?}")),
    ] {
        for secret in forbidden {
            assert!(
                !dbg.contains(secret),
                "{label} Debug output leaked synthetic sensitive marker"
            );
        }
        assert!(
            dbg.contains("https://auth.example.invalid:8443/oauth/callback"),
            "{label} Debug output should preserve sanitized host/path: {dbg}"
        );
        assert!(dbg.contains("[REDACTED]"));
    }
}
