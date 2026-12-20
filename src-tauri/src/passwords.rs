use std::fmt;
use std::fs;
#[cfg(target_os = "linux")]
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::platform::paths::{is_symlink_or_reparse_point, write_private_file_atomic};

const VAULT_VERSION_LEGACY_OPENSSL: u32 = 1;
const VAULT_VERSION: u32 = 2;
const KEYRING_SERVICE: &str = "nimble-browser";
const KEYRING_ACCOUNT: &str = "vault-master-key";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedLogin {
    pub id: u64,
    #[serde(default)]
    pub site_name: String,
    #[serde(default)]
    pub url: String,
    pub origin: String,
    pub username: String,
    #[serde(default)]
    pub email: String,
    pub password: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

fn sanitize_url_for_debug(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(mut parsed) = url::Url::parse(trimmed) else {
        return "[REDACTED]".to_string();
    };
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return "[REDACTED]".to_string();
    }
    if parsed.set_username("").is_err() || parsed.set_password(None).is_err() {
        return "[REDACTED]".to_string();
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    parsed.to_string()
}

impl fmt::Debug for SavedLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedLogin")
            .field("id", &self.id)
            .field("site_name", &self.site_name)
            .field("url", &sanitize_url_for_debug(&self.url))
            .field("origin", &sanitize_url_for_debug(&self.origin))
            .field("username", &"[REDACTED]")
            .field("email", &"[REDACTED]")
            .field("password", &"[REDACTED]")
            .field("created_at_ms", &self.created_at_ms)
            .field("updated_at_ms", &self.updated_at_ms)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedLoginSummary {
    pub id: u64,
    pub site_name: String,
    pub url: String,
    pub origin: String,
    pub username: String,
    pub email: String,
    pub password_len: usize,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

impl fmt::Debug for SavedLoginSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedLoginSummary")
            .field("id", &self.id)
            .field("site_name", &self.site_name)
            .field("url", &sanitize_url_for_debug(&self.url))
            .field("origin", &sanitize_url_for_debug(&self.origin))
            .field("username", &"[REDACTED]")
            .field("email", &"[REDACTED]")
            .field("password_len", &self.password_len)
            .field("created_at_ms", &self.created_at_ms)
            .field("updated_at_ms", &self.updated_at_ms)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingSavePasswordPrompt {
    pub tab_id: u64,
    pub site_name: String,
    pub url: String,
    pub origin: String,
    pub username: String,
    pub email: String,
    pub password: String,
    pub is_update: bool,
}

impl fmt::Debug for PendingSavePasswordPrompt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingSavePasswordPrompt")
            .field("tab_id", &self.tab_id)
            .field("site_name", &self.site_name)
            .field("url", &sanitize_url_for_debug(&self.url))
            .field("origin", &sanitize_url_for_debug(&self.origin))
            .field("username", &"[REDACTED]")
            .field("email", &"[REDACTED]")
            .field("password", &"[REDACTED]")
            .field("is_update", &self.is_update)
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VaultPlaintext {
    version: u32,
    next_id: u64,
    logins: Vec<SavedLogin>,
    #[serde(default)]
    never_save_origins: Vec<String>,
}

impl fmt::Debug for VaultPlaintext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sanitized_never_save: Vec<String> = self
            .never_save_origins
            .iter()
            .map(|o| sanitize_url_for_debug(o))
            .collect();
        f.debug_struct("VaultPlaintext")
            .field("version", &self.version)
            .field("next_id", &self.next_id)
            .field("logins", &self.logins)
            .field("never_save_origins", &sanitized_never_save)
            .finish()
    }
}

impl Default for VaultPlaintext {
    fn default() -> Self {
        Self {
            version: VAULT_VERSION,
            next_id: 1,
            logins: Vec::new(),
            never_save_origins: Vec::new(),
        }
    }
}

pub fn format_site_name(origin_or_url: &str, explicit_name: Option<&str>) -> String {
    if let Some(name) = explicit_name.map(str::trim).filter(|s| !s.is_empty()) {
        return name.chars().take(80).collect();
    }
    if let Ok(parsed) = url::Url::parse(origin_or_url)
        && let Some(host) = parsed.host_str()
    {
        let stripped = host.strip_prefix("www.").unwrap_or(host);
        let mut chars = stripped.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_ascii_uppercase(), chars.as_str());
        }
        return stripped.to_string();
    }
    origin_or_url.trim().to_string()
}

fn looks_like_email(s: &str) -> bool {
    let trimmed = s.trim();
    if let Some((local, domain)) = trimmed.split_once('@') {
        !local.is_empty() && domain.contains('.') && !trimmed.contains(char::is_whitespace)
    } else {
        false
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Clone, PartialEq, Eq)]
struct SecretKey(String);

impl SecretKey {
    fn new(raw: String) -> Option<Self> {
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(Self(trimmed))
        }
    }

    fn as_str(&self) -> &str {
        &self.0
    }

    fn ct_eq(&self, other: &Self) -> bool {
        constant_time_eq(self.0.as_bytes(), other.0.as_bytes())
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey([REDACTED])")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum KeyLookup {
    Found(SecretKey),
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum KeyStoreError {
    Locked,
    Unavailable,
    InvalidEntry,
    Ambiguous,
    VerificationFailed,
    PlatformFailure,
}

impl KeyStoreError {
    fn to_user_message(&self) -> String {
        match self {
            Self::Locked => {
                "OS keyring is locked or access was denied; unlock the system keyring to access or save passwords".to_string()
            }
            Self::Unavailable => {
                "OS secure storage is unavailable; saved passwords require an available OS keyring"
                    .to_string()
            }
            Self::InvalidEntry => {
                "OS keyring entry for the password vault is invalid or corrupted".to_string()
            }
            Self::Ambiguous => {
                "Multiple conflicting password vault entries exist in the OS keyring".to_string()
            }
            Self::VerificationFailed => {
                "OS keyring readback verification failed after storing the vault key".to_string()
            }
            Self::PlatformFailure => "OS secure storage operation failed".to_string(),
        }
    }
}

trait VaultKeyStore: Send + Sync {
    fn get_key(&self) -> Result<KeyLookup, KeyStoreError>;
    fn set_key(&self, key: &SecretKey) -> Result<(), KeyStoreError>;
}

struct OsKeyStore;

fn map_keyring_error(err: keyring::Error) -> KeyStoreError {
    match err {
        keyring::Error::NoStorageAccess(_) => KeyStoreError::Locked,
        keyring::Error::PlatformFailure(_) => KeyStoreError::Unavailable,
        keyring::Error::BadEncoding(_) => KeyStoreError::InvalidEntry,
        keyring::Error::Ambiguous(_) => KeyStoreError::Ambiguous,
        keyring::Error::TooLong(_, _) | keyring::Error::Invalid(_, _) | keyring::Error::NoEntry => {
            KeyStoreError::PlatformFailure
        }
        _ => KeyStoreError::PlatformFailure,
    }
}

#[cfg(target_os = "linux")]
fn try_legacy_linux_secret_tool_lookup() -> Result<Option<SecretKey>, KeyStoreError> {
    let output = match Command::new("secret-tool")
        .args([
            "lookup",
            "service",
            KEYRING_SERVICE,
            "account",
            KEYRING_ACCOUNT,
        ])
        .output()
    {
        Ok(out) => out,
        Err(_) => return Ok(None),
    };
    if output.status.success() {
        let val = String::from_utf8(output.stdout).map_err(|_| KeyStoreError::InvalidEntry)?;
        return Ok(SecretKey::new(val));
    }
    Ok(None)
}

impl VaultKeyStore for OsKeyStore {
    fn get_key(&self) -> Result<KeyLookup, KeyStoreError> {
        let entry =
            keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT).map_err(map_keyring_error)?;
        match entry.get_password() {
            Ok(val) => match SecretKey::new(val) {
                Some(key) => Ok(KeyLookup::Found(key)),
                None => Err(KeyStoreError::InvalidEntry),
            },
            Err(keyring::Error::NoEntry) => {
                #[cfg(target_os = "linux")]
                if let Some(legacy_key) = try_legacy_linux_secret_tool_lookup()? {
                    return Ok(KeyLookup::Found(legacy_key));
                }
                Ok(KeyLookup::NotFound)
            }
            Err(err) => Err(map_keyring_error(err)),
        }
    }

    fn set_key(&self, key: &SecretKey) -> Result<(), KeyStoreError> {
        let entry =
            keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT).map_err(map_keyring_error)?;
        entry.set_password(key.as_str()).map_err(map_keyring_error)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EncryptedVaultFile {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nonce_b64: Option<String>,
    cipher_b64: String,
    #[serde(default)]
    mac_hex: String,
}

#[derive(Debug)]
enum VaultState {
    /// No vault file existed on disk at load time.
    Empty,
    /// A brand-new key write into the OS keyring failed readback verification;
    /// subsequent writes recheck the keyring against `attempted_key` without
    /// overwriting any intervening conflicting key, reusing only the verified
    /// intended key or retrying only if the keyring entry is truly absent.
    NewKeyVerificationFailed { attempted_key: SecretKey },
    /// Vault is loaded and backed by a verified OS keyring key with no matching
    /// legacy `.vault.key` file remaining on disk.
    Ready { master_key: SecretKey },
    /// Vault is authenticated and its key is verified in the OS keyring, but
    /// removing the matching legacy `.vault.key` file failed. Read access is
    /// retained so data stays recoverable, while writes retry cleanup and fail
    /// closed until the plaintext legacy key file is removed.
    LegacyCleanupPending { master_key: SecretKey },
    /// Legacy vault was authenticated and decrypted with `.vault.key`,
    /// but storing & verifying the key in the OS keyring has not succeeded yet
    /// (or the OS keyring holds a conflicting key).
    /// Read access is retained while `.vault.key` stays untouched; writes retry
    /// verified migration and fail closed if the OS keyring is unavailable,
    /// conflicting, or if cleanup of the matching `.vault.key` fails.
    LegacyPendingMigration { legacy_key: SecretKey },
    /// An existing vault file could not be unlocked or parsed; writes are blocked
    /// unless a reload succeeds, preventing overwrites or key replacement.
    LoadFailed,
}

#[cfg(test)]
type FallbackRemoveHook = std::sync::Arc<dyn Fn(&Path) -> std::io::Result<()> + Send + Sync>;

pub struct PasswordVault {
    vault_path: PathBuf,
    fallback_key_path: PathBuf,
    data: VaultPlaintext,
    state: VaultState,
    key_store: Box<dyn VaultKeyStore>,
    #[cfg(test)]
    remove_fallback_hook: Option<FallbackRemoveHook>,
}

fn generate_random_hex_key() -> Result<SecretKey, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| "failed to generate random vault master key".to_string())?;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    SecretKey::new(hex).ok_or_else(|| "failed to construct random vault master key".to_string())
}

fn derive_aes_key(master_key: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"nimble-vault-v2:");
    hasher.update(master_key.as_bytes());
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn aes_gcm_encrypt(plaintext: &[u8], master_key: &str) -> Result<([u8; 12], Vec<u8>), String> {
    let key = derive_aes_key(master_key);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "failed to initialize AES-256-GCM cipher".to_string())?;
    let mut nonce_bytes = [0u8; 12];
    getrandom::fill(&mut nonce_bytes)
        .map_err(|_| "failed to generate vault encryption nonce".to_string())?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| "failed to encrypt password vault".to_string())?;
    Ok((nonce_bytes, ciphertext))
}

fn aes_gcm_decrypt(
    nonce_bytes: &[u8],
    ciphertext: &[u8],
    master_key: &str,
) -> Result<Vec<u8>, String> {
    if nonce_bytes.len() != 12 {
        return Err("invalid password vault nonce length".to_string());
    }
    let key = derive_aes_key(master_key);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "failed to initialize AES-256-GCM cipher".to_string())?;
    let nonce = Nonce::from_slice(nonce_bytes);
    cipher.decrypt(nonce, ciphertext).map_err(|_| {
        "Could not decrypt password vault (wrong keyring key or corrupted file)".into()
    })
}

fn compute_mac(key: &str, cipher_b64: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    hasher.update(b":nimble-vault:");
    hasher.update(cipher_b64.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(target_os = "linux")]
fn legacy_openssl_decrypt(ciphertext: &[u8], passphrase: &str) -> Result<Vec<u8>, String> {
    let mut child = Command::new("openssl")
        .args([
            "enc",
            "-d",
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
        .map_err(|_| "failed to launch openssl for legacy vault migration".to_string())?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(passphrase.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.write_all(ciphertext))
            .map_err(|_| "failed to feed legacy vault ciphertext to openssl".to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|_| "openssl legacy decryption failed".to_string())?;
    if !output.status.success() {
        return Err(
            "Could not decrypt legacy password vault (wrong keyring key or corrupted file)".into(),
        );
    }
    Ok(output.stdout)
}

#[cfg(not(target_os = "linux"))]
fn legacy_openssl_decrypt(_ciphertext: &[u8], _passphrase: &str) -> Result<Vec<u8>, String> {
    Err("Legacy Linux v1 openssl vault format is not supported on this OS".to_string())
}

fn decrypt_vault_payload(
    enc: &EncryptedVaultFile,
    key: &SecretKey,
) -> Result<VaultPlaintext, String> {
    let cipher_bytes = base64::engine::general_purpose::STANDARD
        .decode(&enc.cipher_b64)
        .map_err(|_| "failed to decode password vault ciphertext".to_string())?;
    let plain_bytes = if enc.version == VAULT_VERSION_LEGACY_OPENSSL && enc.nonce_b64.is_none() {
        let expected_mac = compute_mac(key.as_str(), &enc.cipher_b64);
        if !constant_time_eq(expected_mac.as_bytes(), enc.mac_hex.as_bytes()) {
            return Err("Password vault integrity check failed".to_string());
        }
        legacy_openssl_decrypt(&cipher_bytes, key.as_str())?
    } else if enc.version == VAULT_VERSION {
        if !enc.mac_hex.is_empty() {
            let expected_mac = compute_mac(key.as_str(), &enc.cipher_b64);
            if !constant_time_eq(expected_mac.as_bytes(), enc.mac_hex.as_bytes()) {
                return Err(
                    "Could not decrypt password vault (wrong keyring key or corrupted file)"
                        .to_string(),
                );
            }
        }
        let nonce_b64 = enc
            .nonce_b64
            .as_deref()
            .ok_or_else(|| "Password vault missing AES-GCM nonce".to_string())?;
        let nonce_bytes = base64::engine::general_purpose::STANDARD
            .decode(nonce_b64)
            .map_err(|_| "failed to decode password vault nonce".to_string())?;
        aes_gcm_decrypt(&nonce_bytes, &cipher_bytes, key.as_str())?
    } else {
        return Err(format!(
            "Unsupported password vault version: {}",
            enc.version
        ));
    };

    let mut parsed: VaultPlaintext = serde_json::from_slice(&plain_bytes)
        .map_err(|_| "failed to parse decrypted password vault".to_string())?;
    parsed.version = VAULT_VERSION;
    let max_id = parsed.logins.iter().map(|l| l.id).max().unwrap_or(0);
    if parsed.next_id <= max_id {
        parsed.next_id = max_id + 1;
    }
    Ok(parsed)
}

impl PasswordVault {
    pub fn load_from_dir(app_data_dir: &Path) -> Self {
        Self::load_from_dir_with_store(app_data_dir, Box::new(OsKeyStore))
    }

    fn load_from_dir_with_store(app_data_dir: &Path, key_store: Box<dyn VaultKeyStore>) -> Self {
        let vault_path = app_data_dir.join("passwords.vault.json");
        let fallback_key_path = app_data_dir.join(".vault.key");
        let mut vault = Self {
            vault_path,
            fallback_key_path,
            data: VaultPlaintext::default(),
            state: VaultState::Empty,
            key_store,
            #[cfg(test)]
            remove_fallback_hook: None,
        };
        let _ = vault.ensure_loaded();
        vault
    }

    #[cfg(test)]
    fn load_from_dir_with_store_and_remove_hook(
        app_data_dir: &Path,
        key_store: Box<dyn VaultKeyStore>,
        remove_fallback_hook: Option<FallbackRemoveHook>,
    ) -> Self {
        let vault_path = app_data_dir.join("passwords.vault.json");
        let fallback_key_path = app_data_dir.join(".vault.key");
        let mut vault = Self {
            vault_path,
            fallback_key_path,
            data: VaultPlaintext::default(),
            state: VaultState::Empty,
            key_store,
            remove_fallback_hook,
        };
        let _ = vault.ensure_loaded();
        vault
    }

    fn remove_fallback_key_file(&self) -> std::io::Result<()> {
        #[cfg(test)]
        if let Some(hook) = &self.remove_fallback_hook {
            return hook(&self.fallback_key_path);
        }
        fs::remove_file(&self.fallback_key_path)
    }

    fn read_legacy_fallback_key(&self) -> Result<Option<SecretKey>, String> {
        match fs::symlink_metadata(&self.fallback_key_path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(format!(
                    "failed to inspect legacy fallback vault key: {}",
                    err.kind()
                ));
            }
            Ok(meta) => {
                if is_symlink_or_reparse_point(&meta) || !meta.file_type().is_file() {
                    return Err("Legacy fallback vault key path is not a regular file".to_string());
                }
            }
        }
        match fs::read_to_string(&self.fallback_key_path) {
            Ok(raw) => match SecretKey::new(raw) {
                Some(key) => Ok(Some(key)),
                None => Err("Legacy fallback vault key file is empty".to_string()),
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!(
                "failed to read legacy fallback vault key: {}",
                err.kind()
            )),
        }
    }

    fn verify_keyring_readback(&self, expected: &SecretKey) -> Result<(), String> {
        match self.key_store.get_key() {
            Ok(KeyLookup::Found(readback)) if readback.ct_eq(expected) => Ok(()),
            Ok(KeyLookup::Found(_)) | Ok(KeyLookup::NotFound) => {
                Err(KeyStoreError::VerificationFailed.to_user_message())
            }
            Err(err) => Err(err.to_user_message()),
        }
    }

    fn store_and_verify_key(&self, key: &SecretKey) -> Result<(), String> {
        self.key_store
            .set_key(key)
            .map_err(|err| err.to_user_message())?;
        self.verify_keyring_readback(key)
    }

    fn cleanup_matching_legacy_key(&self, verified_key: &SecretKey) -> Result<(), String> {
        match fs::symlink_metadata(&self.fallback_key_path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                return Err(format!(
                    "Unable to inspect legacy .vault.key file ({}); writes are blocked until .vault.key is removed or permissions are fixed",
                    err.kind()
                ));
            }
            Ok(meta) => {
                if is_symlink_or_reparse_point(&meta) || !meta.file_type().is_file() {
                    return Ok(());
                }
            }
        }

        let raw = match fs::read_to_string(&self.fallback_key_path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                return Err(format!(
                    "Unable to read legacy .vault.key file for cleanup verification ({}); writes are blocked until .vault.key is removed or permissions are fixed",
                    err.kind()
                ));
            }
        };

        let Some(legacy_key) = SecretKey::new(raw) else {
            return Ok(());
        };
        if !legacy_key.ct_eq(verified_key) {
            return Ok(());
        }

        self.verify_keyring_readback(verified_key)?;
        match self.remove_fallback_key_file() {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!(
                "Vault key is stored in the OS keyring, but removing the legacy .vault.key file failed ({}); writes are blocked until .vault.key is removed or permissions are fixed",
                err.kind()
            )),
        }
    }

    fn set_verified_state_after_cleanup(&mut self, master_key: SecretKey) {
        if self.cleanup_matching_legacy_key(&master_key).is_ok() {
            self.state = VaultState::Ready { master_key };
        } else {
            self.state = VaultState::LegacyCleanupPending { master_key };
        }
    }

    fn resolve_legacy_pending_migration(
        &mut self,
        legacy_key: SecretKey,
    ) -> Result<(SecretKey, bool), String> {
        match self.key_store.get_key() {
            Ok(KeyLookup::Found(existing)) => {
                if existing.ct_eq(&legacy_key) {
                    self.verify_keyring_readback(&legacy_key)?;
                    if let Err(err) = self.cleanup_matching_legacy_key(&legacy_key) {
                        self.state = VaultState::LegacyCleanupPending {
                            master_key: legacy_key,
                        };
                        return Err(err);
                    }
                    self.state = VaultState::Ready {
                        master_key: legacy_key.clone(),
                    };
                    Ok((legacy_key, false))
                } else {
                    Err(
                        "OS keyring already contains a different vault key; refusing to overwrite"
                            .to_string(),
                    )
                }
            }
            Ok(KeyLookup::NotFound) => {
                self.store_and_verify_key(&legacy_key)?;
                if let Err(err) = self.cleanup_matching_legacy_key(&legacy_key) {
                    self.state = VaultState::LegacyCleanupPending {
                        master_key: legacy_key,
                    };
                    return Err(err);
                }
                self.state = VaultState::Ready {
                    master_key: legacy_key.clone(),
                };
                Ok((legacy_key, false))
            }
            Err(err) => Err(err.to_user_message()),
        }
    }

    fn set_load_failed(&mut self, msg: String) -> Result<(), String> {
        self.data = VaultPlaintext::default();
        self.state = VaultState::LoadFailed;
        Err(msg)
    }

    fn ensure_loaded(&mut self) -> Result<(), String> {
        match fs::symlink_metadata(&self.vault_path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                self.data = VaultPlaintext::default();
                self.state = VaultState::Empty;
                return Ok(());
            }
            Err(err) => {
                return self
                    .set_load_failed(format!("failed to access password vault: {}", err.kind()));
            }
            Ok(meta) if is_symlink_or_reparse_point(&meta) => {
                return self
                    .set_load_failed("password vault path is a symlink or reparse point".into());
            }
            Ok(meta) if !meta.file_type().is_file() => {
                return self.set_load_failed("password vault path is not a regular file".into());
            }
            Ok(_) => {}
        }

        let raw = match fs::read_to_string(&self.vault_path) {
            Ok(raw) => raw,
            Err(err) => {
                return self
                    .set_load_failed(format!("failed to read password vault: {}", err.kind()));
            }
        };
        let enc: EncryptedVaultFile = match serde_json::from_str(&raw) {
            Ok(enc) => enc,
            Err(_) => {
                return self.set_load_failed(
                    "failed to parse password vault envelope (corrupted file)".into(),
                );
            }
        };

        match self.key_store.get_key() {
            Ok(KeyLookup::Found(keyring_key)) => match decrypt_vault_payload(&enc, &keyring_key) {
                Ok(parsed) => {
                    self.data = parsed;
                    self.set_verified_state_after_cleanup(keyring_key);
                    Ok(())
                }
                Err(err) => {
                    if let Ok(Some(legacy_key)) = self.read_legacy_fallback_key() {
                        if let Ok(parsed) = decrypt_vault_payload(&enc, &legacy_key) {
                            self.data = parsed;
                            self.state = VaultState::LegacyPendingMigration { legacy_key };
                            return Ok(());
                        }
                        return self.set_load_failed(
                            "Could not decrypt password vault (neither the OS keyring key nor legacy .vault.key matches this vault)".into(),
                        );
                    }
                    self.set_load_failed(err)
                }
            },
            Ok(KeyLookup::NotFound) => match self.read_legacy_fallback_key() {
                Ok(Some(legacy_key)) => match decrypt_vault_payload(&enc, &legacy_key) {
                    Ok(parsed) => {
                        self.data = parsed;
                        match self.store_and_verify_key(&legacy_key) {
                            Ok(()) => {
                                self.set_verified_state_after_cleanup(legacy_key);
                            }
                            Err(_) => {
                                self.state = VaultState::LegacyPendingMigration { legacy_key };
                            }
                        }
                        Ok(())
                    }
                    Err(err) => self.set_load_failed(err),
                },
                Ok(None) => self.set_load_failed(
                    "Vault key missing from OS keyring; existing password vault cannot be unlocked"
                        .into(),
                ),
                Err(err) => self.set_load_failed(err),
            },
            Err(ks_err) => {
                if let Ok(Some(legacy_key)) = self.read_legacy_fallback_key()
                    && let Ok(parsed) = decrypt_vault_payload(&enc, &legacy_key)
                {
                    self.data = parsed;
                    self.state = VaultState::LegacyPendingMigration { legacy_key };
                    return Ok(());
                }
                self.set_load_failed(ks_err.to_user_message())
            }
        }
    }

    fn ensure_loaded_for_mutation(&mut self) -> Result<(), String> {
        match &self.state {
            VaultState::LoadFailed => self.ensure_loaded(),
            VaultState::Empty | VaultState::NewKeyVerificationFailed { .. } => {
                match fs::symlink_metadata(&self.vault_path) {
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    _ => self.ensure_loaded(),
                }
            }
            VaultState::Ready { .. }
            | VaultState::LegacyCleanupPending { .. }
            | VaultState::LegacyPendingMigration { .. } => Ok(()),
        }
    }

    fn resolve_verified_write_key(&mut self) -> Result<(SecretKey, bool), String> {
        match &self.state {
            VaultState::Empty => {
                match fs::symlink_metadata(&self.vault_path) {
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    _ => {
                        self.ensure_loaded()?;
                        return self.resolve_verified_write_key();
                    }
                }
                match self.key_store.get_key() {
                    Ok(KeyLookup::Found(existing_key)) => Ok((existing_key, true)),
                    Ok(KeyLookup::NotFound) => {
                        let generated = generate_random_hex_key()?;
                        self.key_store
                            .set_key(&generated)
                            .map_err(|err| err.to_user_message())?;
                        if let Err(err) = self.verify_keyring_readback(&generated) {
                            self.state = VaultState::NewKeyVerificationFailed {
                                attempted_key: generated,
                            };
                            return Err(err);
                        }
                        Ok((generated, true))
                    }
                    Err(err) => Err(err.to_user_message()),
                }
            }
            VaultState::NewKeyVerificationFailed { attempted_key } => {
                let expected = attempted_key.clone();
                match fs::symlink_metadata(&self.vault_path) {
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    _ => {
                        self.ensure_loaded()?;
                        return self.resolve_verified_write_key();
                    }
                }
                match self.key_store.get_key() {
                    Ok(KeyLookup::Found(current)) if current.ct_eq(&expected) => {
                        Ok((expected, true))
                    }
                    Ok(KeyLookup::Found(_)) => Err(
                        "OS keyring contains a different or unverified vault key after a failed key verification; refusing to overwrite or adopt it"
                            .to_string(),
                    ),
                    Ok(KeyLookup::NotFound) => {
                        self.store_and_verify_key(&expected)?;
                        Ok((expected, true))
                    }
                    Err(err) => Err(err.to_user_message()),
                }
            }
            VaultState::Ready { master_key } => {
                let expected = master_key.clone();
                match self.key_store.get_key() {
                    Ok(KeyLookup::Found(current)) if current.ct_eq(&expected) => {
                        if let Err(err) = self.cleanup_matching_legacy_key(&expected) {
                            self.state = VaultState::LegacyCleanupPending {
                                master_key: expected,
                            };
                            return Err(err);
                        }
                        Ok((expected, false))
                    }
                    Ok(KeyLookup::Found(_)) => Err(
                        "OS keyring vault key changed unexpectedly; refusing to overwrite password vault"
                            .to_string(),
                    ),
                    Ok(KeyLookup::NotFound) => Err(
                        "Vault key missing from OS keyring; refusing to overwrite password vault"
                            .to_string(),
                    ),
                    Err(err) => Err(err.to_user_message()),
                }
            }
            VaultState::LegacyCleanupPending { master_key } => {
                let expected = master_key.clone();
                match self.key_store.get_key() {
                    Ok(KeyLookup::Found(current)) if current.ct_eq(&expected) => {
                        self.cleanup_matching_legacy_key(&expected)?;
                        self.state = VaultState::Ready {
                            master_key: expected.clone(),
                        };
                        Ok((expected, false))
                    }
                    Ok(KeyLookup::Found(_)) => Err(
                        "OS keyring vault key changed unexpectedly; refusing to remove legacy .vault.key or overwrite password vault"
                            .to_string(),
                    ),
                    Ok(KeyLookup::NotFound) => Err(
                        "Vault key missing from OS keyring; refusing to remove legacy .vault.key or overwrite password vault"
                            .to_string(),
                    ),
                    Err(err) => Err(err.to_user_message()),
                }
            }
            VaultState::LegacyPendingMigration { legacy_key } => {
                let key = legacy_key.clone();
                self.resolve_legacy_pending_migration(key)
            }
            VaultState::LoadFailed => {
                self.ensure_loaded()?;
                self.resolve_verified_write_key()
            }
        }
    }

    fn persist_and_commit(&mut self, next_data: VaultPlaintext) -> Result<(), String> {
        let (key, promote_empty_to_ready) = self.resolve_verified_write_key()?;
        let plain_bytes = serde_json::to_vec(&next_data)
            .map_err(|_| "failed to serialize password vault".to_string())?;
        let (nonce_bytes, cipher_bytes) = aes_gcm_encrypt(&plain_bytes, key.as_str())?;
        let nonce_b64 = base64::engine::general_purpose::STANDARD.encode(nonce_bytes);
        let cipher_b64 = base64::engine::general_purpose::STANDARD.encode(&cipher_bytes);
        let mac_hex = compute_mac(key.as_str(), &cipher_b64);
        let envelope = EncryptedVaultFile {
            version: VAULT_VERSION,
            nonce_b64: Some(nonce_b64),
            cipher_b64,
            mac_hex,
        };
        let payload = serde_json::to_vec_pretty(&envelope)
            .map_err(|_| "failed to serialize encrypted password vault".to_string())?;
        write_private_file_atomic(&self.vault_path, &payload)
            .map_err(|err| format!("failed to commit password vault: {}", err.kind()))?;
        if promote_empty_to_ready {
            self.state = VaultState::Ready { master_key: key };
        }
        self.data = next_data;
        Ok(())
    }

    fn to_summary(l: &SavedLogin) -> SavedLoginSummary {
        let site_name = if l.site_name.trim().is_empty() {
            format_site_name(&l.origin, None)
        } else {
            l.site_name.clone()
        };
        let url = if l.url.trim().is_empty() {
            l.origin.clone()
        } else {
            l.url.clone()
        };
        SavedLoginSummary {
            id: l.id,
            site_name,
            url,
            origin: l.origin.clone(),
            username: l.username.clone(),
            email: l.email.clone(),
            password_len: l.password.chars().count().max(8),
            created_at_ms: l.created_at_ms,
            updated_at_ms: l.updated_at_ms,
        }
    }

    pub fn summaries(&self) -> Vec<SavedLoginSummary> {
        let mut out: Vec<SavedLoginSummary> =
            self.data.logins.iter().map(Self::to_summary).collect();
        out.sort_by(|a, b| {
            a.site_name
                .to_ascii_lowercase()
                .cmp(&b.site_name.to_ascii_lowercase())
                .then_with(|| a.origin.cmp(&b.origin))
                .then_with(|| a.username.cmp(&b.username))
        });
        out
    }

    pub fn matching_for_origin(&self, origin: &str) -> Vec<&SavedLogin> {
        self.data
            .logins
            .iter()
            .filter(|l| l.origin == origin)
            .collect()
    }

    pub fn get_by_id(&self, id: u64) -> Option<&SavedLogin> {
        self.data.logins.iter().find(|l| l.id == id)
    }

    pub fn has_exact_credential(
        &self,
        origin: &str,
        username: &str,
        email: &str,
        password: &str,
    ) -> bool {
        let clean_user = username.trim();
        let clean_email = email.trim();
        self.data.logins.iter().any(|l| {
            l.origin == origin
                && l.password == password
                && ((l.username == clean_user && !clean_user.is_empty())
                    || (l.email == clean_email && !clean_email.is_empty()))
        })
    }

    pub fn has_username_for_origin(&self, origin: &str, username: &str, email: &str) -> bool {
        let clean_user = username.trim();
        let clean_email = email.trim();
        self.data.logins.iter().any(|l| {
            l.origin == origin
                && ((!clean_user.is_empty() && l.username == clean_user)
                    || (!clean_email.is_empty() && l.email == clean_email))
        })
    }

    pub fn is_never_save(&self, origin: &str) -> bool {
        self.data
            .never_save_origins
            .iter()
            .any(|o| o.eq_ignore_ascii_case(origin))
    }

    pub fn mark_never_save(&mut self, origin: &str) -> Result<(), String> {
        let clean_origin = crate::tab_layout::site_origin(origin)
            .ok_or_else(|| "Origin must be a valid HTTP or HTTPS site".to_string())?;
        self.ensure_loaded_for_mutation()?;
        if !self.is_never_save(&clean_origin) {
            let mut next_data = self.data.clone();
            next_data.never_save_origins.push(clean_origin);
            self.persist_and_commit(next_data)?;
        }
        Ok(())
    }

    pub fn reveal_password(&self, id: u64) -> Option<String> {
        self.data
            .logins
            .iter()
            .find(|l| l.id == id)
            .map(|l| l.password.clone())
    }

    pub fn upsert(
        &mut self,
        origin_or_url: String,
        username: String,
        email: Option<String>,
        site_name: Option<String>,
        password: String,
        now_ms: u64,
    ) -> Result<SavedLoginSummary, String> {
        let trimmed_url = origin_or_url.trim().to_string();
        let normalized_input = if trimmed_url.contains("://") {
            trimmed_url
        } else {
            format!("https://{trimmed_url}")
        };
        let clean_origin = crate::tab_layout::site_origin(&normalized_input)
            .ok_or_else(|| "Website link must be a valid HTTP or HTTPS URL".to_string())?;
        let clean_url = url::Url::parse(&normalized_input)
            .map(|u| u.to_string())
            .unwrap_or_else(|_| clean_origin.clone());
        let clean_site_name = format_site_name(&clean_origin, site_name.as_deref());

        let mut clean_user = username.trim().to_string();
        let mut clean_email = email.unwrap_or_default().trim().to_string();
        if clean_email.is_empty() && looks_like_email(&clean_user) {
            clean_email = clean_user.clone();
        }
        if clean_user.is_empty() && !clean_email.is_empty() {
            clean_user = clean_email.clone();
        }
        if (clean_user.is_empty() && clean_email.is_empty()) || password.is_empty() {
            return Err("Username or email and password are required".to_string());
        }

        self.ensure_loaded_for_mutation()?;

        let mut next_data = self.data.clone();
        next_data
            .never_save_origins
            .retain(|o| !o.eq_ignore_ascii_case(&clean_origin));

        let summary = if let Some(existing) = next_data.logins.iter_mut().find(|l| {
            l.origin == clean_origin
                && (l.username == clean_user || (!clean_email.is_empty() && l.email == clean_email))
        }) {
            existing.site_name = clean_site_name;
            existing.url = clean_url;
            if !clean_user.is_empty() {
                existing.username = clean_user;
            }
            if !clean_email.is_empty() {
                existing.email = clean_email;
            }
            existing.password = password;
            existing.updated_at_ms = now_ms;
            Self::to_summary(existing)
        } else {
            let id = next_data.next_id;
            next_data.next_id = next_data.next_id.saturating_add(1);
            let entry = SavedLogin {
                id,
                site_name: clean_site_name,
                url: clean_url,
                origin: clean_origin,
                username: clean_user,
                email: clean_email,
                password,
                created_at_ms: now_ms,
                updated_at_ms: now_ms,
            };
            let summary = Self::to_summary(&entry);
            next_data.logins.push(entry);
            summary
        };

        self.persist_and_commit(next_data)?;
        Ok(summary)
    }

    pub fn remove(&mut self, id: u64) -> Result<bool, String> {
        self.ensure_loaded_for_mutation()?;
        let mut next_data = self.data.clone();
        let before = next_data.logins.len();
        next_data.logins.retain(|l| l.id != id);
        if next_data.logins.len() != before {
            self.persist_and_commit(next_data)?;
            return Ok(true);
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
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
        write_private_file_atomic(&dir.join("passwords.vault.json"), &payload)
            .expect("write vault");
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
        let disk_after_delete =
            fs::read_to_string(dir.path().join("passwords.vault.json")).unwrap();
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
        let upgraded: EncryptedVaultFile = serde_json::from_str(
            &fs::read_to_string(dir.path().join("passwords.vault.json")).unwrap(),
        )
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
            let intervening_key =
                "77776666555544443333222211110000fedcba9876543210fedcba9876543210";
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
                    "{label} Debug output leaked sensitive substring {secret:?}: {dbg}"
                );
            }
            assert!(
                dbg.contains("https://auth.example.invalid:8443/oauth/callback"),
                "{label} Debug output should preserve sanitized host/path: {dbg}"
            );
            assert!(dbg.contains("[REDACTED]"));
        }
    }
}
