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

use crate::platform::paths::{set_private_file_permissions, write_file_atomic};

const VAULT_VERSION_LEGACY_OPENSSL: u32 = 1;
const VAULT_VERSION: u32 = 2;
const KEYRING_SERVICE: &str = "nimble-browser";
const KEYRING_ACCOUNT: &str = "vault-master-key";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VaultPlaintext {
    version: u32,
    next_id: u64,
    logins: Vec<SavedLogin>,
    #[serde(default)]
    never_save_origins: Vec<String>,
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

pub struct PasswordVault {
    vault_path: PathBuf,
    fallback_key_path: PathBuf,
    data: VaultPlaintext,
    master_key: Option<String>,
}

fn generate_random_hex_key() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|err| format!("failed to generate random vault key: {err}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn try_keyring_lookup() -> Option<String> {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        && let Ok(val) = entry.get_password()
    {
        let trimmed = val.trim().to_string();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }

    // Legacy Linux fallback: look up keys stored by older `secret-tool` builds.
    #[cfg(target_os = "linux")]
    {
        let out = Command::new("secret-tool")
            .args([
                "lookup",
                "service",
                KEYRING_SERVICE,
                "account",
                KEYRING_ACCOUNT,
            ])
            .output()
            .ok()?;
        if out.status.success() {
            let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !val.is_empty() {
                return Some(val);
            }
        }
    }

    None
}

fn try_keyring_store(secret: &str) -> bool {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        && entry.set_password(secret).is_ok()
    {
        return true;
    }

    #[cfg(target_os = "linux")]
    {
        let Ok(mut child) = Command::new("secret-tool")
            .args([
                "store",
                "--label=Nimble Browser Password Vault",
                "service",
                KEYRING_SERVICE,
                "account",
                KEYRING_ACCOUNT,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(secret.as_bytes());
        }
        child.wait().is_ok_and(|s| s.success())
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = secret;
        false
    }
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
        .map_err(|err| format!("failed to initialize AES-256-GCM cipher: {err}"))?;
    let mut nonce_bytes = [0u8; 12];
    getrandom::fill(&mut nonce_bytes)
        .map_err(|err| format!("failed to generate vault nonce: {err}"))?;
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
        .map_err(|err| format!("failed to initialize AES-256-GCM cipher: {err}"))?;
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
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("failed to launch openssl for legacy vault migration: {err}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(passphrase.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.write_all(ciphertext))
            .map_err(|err| format!("failed to feed legacy vault ciphertext to openssl: {err}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("openssl legacy decryption failed: {err}"))?;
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

impl PasswordVault {
    pub fn load_from_dir(app_data_dir: &Path) -> Self {
        let vault_path = app_data_dir.join("passwords.vault.json");
        let fallback_key_path = app_data_dir.join(".vault.key");
        let mut vault = Self {
            vault_path,
            fallback_key_path,
            data: VaultPlaintext::default(),
            master_key: None,
        };
        let _ = vault.ensure_loaded();
        vault
    }

    fn resolve_or_create_key(&mut self, create_if_missing: bool) -> Result<Option<String>, String> {
        if let Some(ref k) = self.master_key {
            return Ok(Some(k.clone()));
        }
        if let Some(k) = try_keyring_lookup() {
            self.master_key = Some(k.clone());
            return Ok(Some(k));
        }
        if let Ok(raw) = fs::read_to_string(&self.fallback_key_path) {
            let trimmed = raw.trim().to_string();
            if !trimmed.is_empty() {
                self.master_key = Some(trimmed.clone());
                return Ok(Some(trimmed));
            }
        }
        if !create_if_missing {
            return Ok(None);
        }
        let generated = generate_random_hex_key()?;
        if !try_keyring_store(&generated) {
            if let Some(parent) = self.fallback_key_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("failed to create vault key dir: {err}"))?;
            }
            fs::write(&self.fallback_key_path, generated.as_bytes())
                .map_err(|err| format!("failed to write fallback vault key: {err}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ =
                    fs::set_permissions(&self.fallback_key_path, fs::Permissions::from_mode(0o600));
            }
        }
        self.master_key = Some(generated.clone());
        Ok(Some(generated))
    }

    fn ensure_loaded(&mut self) -> Result<(), String> {
        if !self.vault_path.is_file() {
            return Ok(());
        }
        let raw = fs::read_to_string(&self.vault_path)
            .map_err(|err| format!("failed to read password vault: {err}"))?;
        let enc: EncryptedVaultFile = serde_json::from_str(&raw)
            .map_err(|err| format!("failed to parse password vault envelope: {err}"))?;
        let Some(key) = self.resolve_or_create_key(false)? else {
            return Err("Vault key missing from keyring".to_string());
        };
        let cipher_bytes = base64::engine::general_purpose::STANDARD
            .decode(&enc.cipher_b64)
            .map_err(|err| format!("failed to decode vault ciphertext: {err}"))?;
        let plain_bytes = if enc.version == VAULT_VERSION_LEGACY_OPENSSL && enc.nonce_b64.is_none()
        {
            if compute_mac(&key, &enc.cipher_b64) != enc.mac_hex {
                return Err("Password vault integrity check failed".to_string());
            }
            legacy_openssl_decrypt(&cipher_bytes, &key)?
        } else {
            let nonce_b64 = enc
                .nonce_b64
                .as_deref()
                .ok_or_else(|| "Password vault missing AES-GCM nonce".to_string())?;
            let nonce_bytes = base64::engine::general_purpose::STANDARD
                .decode(nonce_b64)
                .map_err(|err| format!("failed to decode vault nonce: {err}"))?;
            aes_gcm_decrypt(&nonce_bytes, &cipher_bytes, &key)?
        };
        let mut parsed: VaultPlaintext = serde_json::from_slice(&plain_bytes)
            .map_err(|err| format!("failed to parse decrypted vault: {err}"))?;
        parsed.version = VAULT_VERSION;
        let max_id = parsed.logins.iter().map(|l| l.id).max().unwrap_or(0);
        if parsed.next_id <= max_id {
            parsed.next_id = max_id + 1;
        }
        self.data = parsed;
        Ok(())
    }

    fn save(&mut self) -> Result<(), String> {
        let key = self
            .resolve_or_create_key(true)?
            .ok_or_else(|| "failed to obtain vault master key".to_string())?;
        let plain_bytes = serde_json::to_vec(&self.data)
            .map_err(|err| format!("failed to serialize password vault: {err}"))?;
        let (nonce_bytes, cipher_bytes) = aes_gcm_encrypt(&plain_bytes, &key)?;
        let nonce_b64 = base64::engine::general_purpose::STANDARD.encode(nonce_bytes);
        let cipher_b64 = base64::engine::general_purpose::STANDARD.encode(&cipher_bytes);
        let mac_hex = compute_mac(&key, &cipher_b64);
        let envelope = EncryptedVaultFile {
            version: VAULT_VERSION,
            nonce_b64: Some(nonce_b64),
            cipher_b64,
            mac_hex,
        };
        let payload = serde_json::to_vec_pretty(&envelope)
            .map_err(|err| format!("failed to serialize encrypted vault: {err}"))?;
        write_file_atomic(&self.vault_path, &payload)
            .map_err(|err| format!("failed to commit password vault: {err}"))?;
        set_private_file_permissions(&self.vault_path);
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
        if !self.is_never_save(&clean_origin) {
            self.data.never_save_origins.push(clean_origin);
            self.save()?;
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
            trimmed_url.clone()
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

        self.data
            .never_save_origins
            .retain(|o| !o.eq_ignore_ascii_case(&clean_origin));

        if let Some(existing) = self.data.logins.iter_mut().find(|l| {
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
            let summary = Self::to_summary(existing);
            self.save()?;
            return Ok(summary);
        }

        let id = self.data.next_id;
        self.data.next_id = self.data.next_id.saturating_add(1);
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
        self.data.logins.push(entry);
        self.save()?;
        Ok(summary)
    }

    pub fn remove(&mut self, id: u64) -> Result<bool, String> {
        let before = self.data.logins.len();
        self.data.logins.retain(|l| l.id != id);
        if self.data.logins.len() != before {
            self.save()?;
            return Ok(true);
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn encrypts_roundtrips_updates_and_deletes_saved_logins() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("nimble-vault-test-{unique}"));
        fs::create_dir_all(&dir).unwrap();

        let mut vault = PasswordVault {
            vault_path: dir.join("passwords.vault.json"),
            fallback_key_path: dir.join(".vault.key"),
            data: VaultPlaintext::default(),
            master_key: Some("test-master-key-0123456789abcdef".to_string()),
        };

        let created = vault
            .upsert(
                "https://github.com/login".to_string(),
                "ItzEvhyx".to_string(),
                Some("evhyyy7@gmail.com".to_string()),
                None,
                "s3cr3t!".to_string(),
                1_000,
            )
            .expect("upsert login");
        assert_eq!(created.origin, "https://github.com");
        assert_eq!(created.site_name, "Github.com");
        assert_eq!(created.url, "https://github.com/login");
        assert_eq!(created.username, "ItzEvhyx");
        assert_eq!(created.email, "evhyyy7@gmail.com");
        assert_eq!(created.password_len, 8);

        vault.mark_never_save("https://example.org/signin").unwrap();
        assert!(vault.is_never_save("https://example.org"));

        // Ensure ciphertext on disk does not contain plaintext password.
        let disk_raw = fs::read_to_string(dir.join("passwords.vault.json")).unwrap();
        assert!(!disk_raw.contains("s3cr3t!"));

        let mut reloaded = PasswordVault {
            vault_path: dir.join("passwords.vault.json"),
            fallback_key_path: dir.join(".vault.key"),
            data: VaultPlaintext::default(),
            master_key: Some("test-master-key-0123456789abcdef".to_string()),
        };
        reloaded.ensure_loaded().expect("decrypt vault");
        assert_eq!(reloaded.summaries().len(), 1);
        assert_eq!(
            reloaded.reveal_password(created.id).as_deref(),
            Some("s3cr3t!")
        );

        assert!(reloaded.remove(created.id).expect("remove login"));
        assert!(reloaded.summaries().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
