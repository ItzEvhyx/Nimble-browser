use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::atomic::{Ordering, compiler_fence};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Separate OS keyring coordinates for cookie encryption, intentionally distinct from
/// `passwords.rs` (`vault-master-key`) so password vault and cookie store keys are isolated.
pub const COOKIE_KEYRING_SERVICE: &str = "nimble-browser";
pub const COOKIE_KEYRING_ACCOUNT: &str = "cookie-store-master-key";

const ENVELOPE_MAGIC: &str = "nimble-cookies";
const ENVELOPE_VERSION: u32 = 2;
const ENVELOPE_ALG: &str = "aes-256-gcm";
const MASTER_KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreKind {
    Session,
    Persistent,
}

impl StoreKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Persistent => "persistent",
        }
    }

    const fn key_domain(self) -> &'static [u8] {
        match self {
            Self::Session => b"nimble-cookie-store:v2:key:session:",
            Self::Persistent => b"nimble-cookie-store:v2:key:persistent:",
        }
    }

    const fn aad(self) -> &'static [u8] {
        match self {
            Self::Session => b"nimble-cookies:v2:session:aes-256-gcm",
            Self::Persistent => b"nimble-cookies:v2:persistent:aes-256-gcm",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CookieStoreError {
    /// OS secret store is locked or access was denied.
    KeyringLocked(String),
    /// OS secret store is unavailable or returned a platform error.
    KeyringUnavailable(String),
    /// An encrypted cookie store exists on disk, but the master key is absent from the OS keyring.
    KeyMissing,
    /// The entry retrieved from the OS keyring is not a valid 256-bit key.
    InvalidKeyFormat,
    /// Encrypted file failed format validation, AEAD authentication, or decryption.
    CorruptedOrWrongKey(String),
    /// A legacy plaintext cookie file (JSON, Netscape text, or SQLite) could not be read cleanly.
    CorruptedLegacySource(String),
    /// Filesystem I/O error.
    Io(String),
    /// JSON serialization/deserialization error.
    Serialization(String),
    /// CSPRNG failure.
    Rng(String),
}

impl fmt::Display for CookieStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyringLocked(msg) => write!(f, "OS keyring is locked or denied access: {msg}"),
            Self::KeyringUnavailable(msg) => write!(f, "OS keyring is unavailable: {msg}"),
            Self::KeyMissing => {
                write!(
                    f,
                    "cookie encryption key is missing from OS keyring for existing encrypted store"
                )
            }
            Self::InvalidKeyFormat => {
                write!(f, "cookie encryption key in OS keyring has invalid format")
            }
            Self::CorruptedOrWrongKey(msg) => {
                write!(f, "encrypted cookie store failed verification: {msg}")
            }
            Self::CorruptedLegacySource(msg) => {
                write!(f, "legacy cookie source could not be read cleanly: {msg}")
            }
            Self::Io(msg) => write!(f, "cookie store I/O error: {msg}"),
            Self::Serialization(msg) => write!(f, "cookie store serialization error: {msg}"),
            Self::Rng(msg) => write!(f, "random number generation failed: {msg}"),
        }
    }
}

impl std::error::Error for CookieStoreError {}

fn zeroize_bytes(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        // SAFETY: `byte` is a valid, aligned, writable reference to a `u8`.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

fn zeroize_string(s: &mut String) {
    // SAFETY: writing ASCII NUL bytes keeps the UTF-8 buffer valid before clearing.
    unsafe {
        zeroize_bytes(s.as_bytes_mut());
    }
    s.clear();
}

/// 256-bit key material that wipes itself on drop and never exposes key bytes via `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct ZeroizingKey([u8; MASTER_KEY_BYTES]);

impl ZeroizingKey {
    pub fn from_bytes(bytes: [u8; MASTER_KEY_BYTES]) -> Self {
        Self(bytes)
    }

    pub fn generate() -> Result<Self, CookieStoreError> {
        let mut bytes = [0u8; MASTER_KEY_BYTES];
        getrandom::fill(&mut bytes).map_err(|err| CookieStoreError::Rng(err.to_string()))?;
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; MASTER_KEY_BYTES] {
        &self.0
    }

    pub fn encode_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(MASTER_KEY_BYTES * 2);
        for &b in &self.0 {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
        out
    }

    pub fn decode_hex(raw: &str) -> Result<Self, CookieStoreError> {
        let trimmed = raw.trim();
        if trimmed.len() != MASTER_KEY_BYTES * 2 {
            return Err(CookieStoreError::InvalidKeyFormat);
        }
        let mut bytes = [0u8; MASTER_KEY_BYTES];
        let src = trimmed.as_bytes();
        for (idx, dst) in bytes.iter_mut().enumerate() {
            let hi = decode_hex_nibble(src[idx * 2]).ok_or(CookieStoreError::InvalidKeyFormat)?;
            let lo =
                decode_hex_nibble(src[idx * 2 + 1]).ok_or(CookieStoreError::InvalidKeyFormat)?;
            *dst = (hi << 4) | lo;
        }
        Ok(Self(bytes))
    }
}

fn decode_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

impl fmt::Debug for ZeroizingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ZeroizingKey([REDACTED])")
    }
}

impl Drop for ZeroizingKey {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.0);
    }
}

/// Abstraction over the OS secret store for cookie master key lookup and creation.
///
/// Production code uses [`OsKeyringStore`] backed directly by the `keyring` crate's
/// native OS backends (libsecret/Secret Service, macOS Keychain, Windows Credential Manager)
/// with no plaintext disk fallback. Tests inject an in-memory mock implementation or install
/// a mock `keyring::CredentialBuilder`.
pub trait CookieKeyStore: Send + Sync {
    fn get_key(&self) -> Result<Option<ZeroizingKey>, CookieStoreError>;
    fn set_key(&self, key: &ZeroizingKey) -> Result<(), CookieStoreError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct OsKeyringStore;

fn map_keyring_error(err: keyring::Error) -> CookieStoreError {
    match err {
        keyring::Error::NoStorageAccess(inner) => {
            CookieStoreError::KeyringLocked(inner.to_string())
        }
        keyring::Error::PlatformFailure(inner) => {
            let msg = inner.to_string();
            let lower = msg.to_ascii_lowercase();
            if lower.contains("locked")
                || lower.contains("unlock")
                || lower.contains("denied")
                || lower.contains("cancelled")
                || lower.contains("canceled")
                || lower.contains("prompt")
            {
                CookieStoreError::KeyringLocked(msg)
            } else {
                CookieStoreError::KeyringUnavailable(msg)
            }
        }
        keyring::Error::BadEncoding(_) => CookieStoreError::InvalidKeyFormat,
        other => CookieStoreError::KeyringUnavailable(other.to_string()),
    }
}

impl CookieKeyStore for OsKeyringStore {
    fn get_key(&self) -> Result<Option<ZeroizingKey>, CookieStoreError> {
        let entry = keyring::Entry::new(COOKIE_KEYRING_SERVICE, COOKIE_KEYRING_ACCOUNT)
            .map_err(map_keyring_error)?;
        match entry.get_password() {
            Ok(mut raw) => {
                let decoded = ZeroizingKey::decode_hex(&raw);
                zeroize_string(&mut raw);
                decoded.map(Some)
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(map_keyring_error(err)),
        }
    }

    fn set_key(&self, key: &ZeroizingKey) -> Result<(), CookieStoreError> {
        let entry = keyring::Entry::new(COOKIE_KEYRING_SERVICE, COOKIE_KEYRING_ACCOUNT)
            .map_err(map_keyring_error)?;
        let mut hex = key.encode_hex();
        let res = entry.set_password(&hex).map_err(map_keyring_error);
        zeroize_string(&mut hex);
        res
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EncryptedCookieEnvelope {
    magic: String,
    version: u32,
    kind: String,
    alg: String,
    nonce_b64: String,
    ciphertext_b64: String,
}

fn derive_subkey(master_key: &ZeroizingKey, kind: StoreKind) -> ZeroizingKey {
    let mut hasher = Sha256::new();
    hasher.update(kind.key_domain());
    hasher.update(master_key.as_bytes());
    let digest = hasher.finalize();
    let mut key = [0u8; MASTER_KEY_BYTES];
    key.copy_from_slice(&digest);
    ZeroizingKey::from_bytes(key)
}

pub fn encrypt_envelope(
    kind: StoreKind,
    plaintext: &[u8],
    master_key: &ZeroizingKey,
) -> Result<Vec<u8>, CookieStoreError> {
    let subkey = derive_subkey(master_key, kind);
    let cipher = Aes256Gcm::new_from_slice(subkey.as_bytes())
        .map_err(|_| CookieStoreError::Serialization("cipher initialization failed".into()))?;

    let mut nonce_bytes = [0u8; NONCE_BYTES];
    getrandom::fill(&mut nonce_bytes).map_err(|err| CookieStoreError::Rng(err.to_string()))?;
    let nonce = Nonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad: kind.aad(),
            },
        )
        .map_err(|_| CookieStoreError::Serialization("cookie encryption failed".into()))?;

    let envelope = EncryptedCookieEnvelope {
        magic: ENVELOPE_MAGIC.to_string(),
        version: ENVELOPE_VERSION,
        kind: kind.as_str().to_string(),
        alg: ENVELOPE_ALG.to_string(),
        nonce_b64: base64::engine::general_purpose::STANDARD.encode(nonce_bytes),
        ciphertext_b64: base64::engine::general_purpose::STANDARD.encode(ciphertext),
    };
    serde_json::to_vec(&envelope).map_err(|err| CookieStoreError::Serialization(err.to_string()))
}

pub fn decrypt_envelope(
    kind: StoreKind,
    raw: &[u8],
    master_key: &ZeroizingKey,
) -> Result<Vec<u8>, CookieStoreError> {
    let envelope: EncryptedCookieEnvelope = serde_json::from_slice(raw)
        .map_err(|_| CookieStoreError::CorruptedOrWrongKey("malformed envelope JSON".into()))?;

    if envelope.magic != ENVELOPE_MAGIC
        || envelope.version != ENVELOPE_VERSION
        || envelope.kind != kind.as_str()
        || envelope.alg != ENVELOPE_ALG
    {
        return Err(CookieStoreError::CorruptedOrWrongKey(
            "unexpected envelope header or store kind".into(),
        ));
    }

    let nonce_bytes = base64::engine::general_purpose::STANDARD
        .decode(&envelope.nonce_b64)
        .map_err(|_| CookieStoreError::CorruptedOrWrongKey("invalid nonce encoding".into()))?;
    if nonce_bytes.len() != NONCE_BYTES {
        return Err(CookieStoreError::CorruptedOrWrongKey(
            "invalid nonce length".into(),
        ));
    }

    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(&envelope.ciphertext_b64)
        .map_err(|_| CookieStoreError::CorruptedOrWrongKey("invalid ciphertext encoding".into()))?;

    let subkey = derive_subkey(master_key, kind);
    let cipher = Aes256Gcm::new_from_slice(subkey.as_bytes()).map_err(|_| {
        CookieStoreError::CorruptedOrWrongKey("cipher initialization failed".into())
    })?;
    let nonce = Nonce::from_slice(&nonce_bytes);

    cipher
        .decrypt(
            nonce,
            Payload {
                msg: &ciphertext,
                aad: kind.aad(),
            },
        )
        .map_err(|_| {
            CookieStoreError::CorruptedOrWrongKey(
                "authentication tag verification failed (wrong key or tampered file)".into(),
            )
        })
}

/// Ensures `dir` exists as a real directory with owner-only permissions (Unix `0700`, Windows
/// protected per-user NTFS DACL) without following symlinks or reparse points and without
/// modifying existing ancestor directory permissions.
pub fn ensure_private_dir(dir: &Path) -> Result<(), CookieStoreError> {
    if let Some(parent) = dir.parent()
        && !parent.as_os_str().is_empty()
        && fs::symlink_metadata(parent).is_err()
    {
        fs::create_dir_all(parent).map_err(|err| CookieStoreError::Io(err.to_string()))?;
    }
    match crate::platform::paths::ensure_private_dir(dir)
        .map_err(|err| CookieStoreError::Io(err.to_string()))?
    {
        crate::platform::paths::PrivateDirStatus::Created => Ok(()),
        crate::platform::paths::PrivateDirStatus::ExistingDir => {
            crate::platform::paths::set_private_dir_permissions(dir)
                .map_err(|err| CookieStoreError::Io(err.to_string()))
        }
        crate::platform::paths::PrivateDirStatus::SkippedSymlink => Err(CookieStoreError::Io(
            "refusing to use symlinked cookie directory".into(),
        )),
    }
}

/// Writes `bytes` atomically to `path` with owner-only permissions from file creation time
/// (Unix `0600`, Windows protected per-user NTFS DACL), refusing symlink/reparse-point targets,
/// fsyncing file contents and parent directory, then atomically renaming into place.
pub fn write_private_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), CookieStoreError> {
    let parent = path
        .parent()
        .ok_or_else(|| CookieStoreError::Io("target path has no parent directory".into()))?;
    ensure_private_dir(parent)?;
    crate::platform::paths::write_private_file_atomic(path, bytes)
        .map_err(|err| CookieStoreError::Io(err.to_string()))
}
