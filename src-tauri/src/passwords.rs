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
    let key: [u8; 32] = digest.into();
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
        credential_secret: &str,
    ) -> bool {
        let clean_user = username.trim();
        let clean_email = email.trim();
        self.data.logins.iter().any(|l| {
            l.origin == origin
                && l.password == credential_secret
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
        credential_secret: String,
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
        if (clean_user.is_empty() && clean_email.is_empty()) || credential_secret.is_empty() {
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
            existing.password = credential_secret;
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
                password: credential_secret,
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
#[path = "passwords_tests.rs"]
mod tests;
