use std::collections::HashMap;
use std::fs;
use std::path::Path;

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::shields::normalize_host;

const SITE_PERMISSIONS_VERSION: u32 = 2;

/// Normalizes a web URL or origin string into a canonical ASCII origin key
/// (`scheme://ascii-host[:non-default-port]`), rejecting non-HTTP(S) schemes
/// and stripping userinfo, paths, queries, and fragments.
pub fn normalize_permission_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    parsed.host_str()?;
    let origin = parsed.origin().ascii_serialization();
    if origin.is_empty() || origin == "null" {
        return None;
    }
    Some(origin)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SitePermissionKind {
    Camera,
    Microphone,
    Location,
    Notifications,
    ClipboardRead,
    Autoplay,
    Popups,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionState {
    #[default]
    Ask,
    Allow,
    Block,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SitePermissions {
    #[serde(default)]
    pub camera: PermissionState,
    #[serde(default)]
    pub microphone: PermissionState,
    #[serde(default)]
    pub location: PermissionState,
    #[serde(default)]
    pub notifications: PermissionState,
    #[serde(default)]
    pub clipboard_read: PermissionState,
    #[serde(default)]
    pub autoplay: PermissionState,
    #[serde(default)]
    pub popups: PermissionState,
    #[serde(default)]
    pub updated_at_ms: u64,
}

impl SitePermissions {
    pub fn get(&self, kind: SitePermissionKind) -> PermissionState {
        match kind {
            SitePermissionKind::Camera => self.camera,
            SitePermissionKind::Microphone => self.microphone,
            SitePermissionKind::Location => self.location,
            SitePermissionKind::Notifications => self.notifications,
            SitePermissionKind::ClipboardRead => self.clipboard_read,
            SitePermissionKind::Autoplay => self.autoplay,
            SitePermissionKind::Popups => self.popups,
        }
    }

    pub fn set(&mut self, kind: SitePermissionKind, state: PermissionState, now_ms: u64) {
        match kind {
            SitePermissionKind::Camera => self.camera = state,
            SitePermissionKind::Microphone => self.microphone = state,
            SitePermissionKind::Location => self.location = state,
            SitePermissionKind::Notifications => self.notifications = state,
            SitePermissionKind::ClipboardRead => self.clipboard_read = state,
            SitePermissionKind::Autoplay => self.autoplay = state,
            SitePermissionKind::Popups => self.popups = state,
        }
        self.updated_at_ms = now_ms;
    }

    pub fn is_all_default(&self) -> bool {
        self.camera == PermissionState::Ask
            && self.microphone == PermissionState::Ask
            && self.location == PermissionState::Ask
            && self.notifications == PermissionState::Ask
            && self.clipboard_read == PermissionState::Ask
            && self.autoplay == PermissionState::Ask
            && self.popups == PermissionState::Ask
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitePermissionsEntry {
    pub host: String,
    pub permissions: SitePermissions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitePermissionsStore {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub sites: HashMap<String, SitePermissions>,
}

fn default_version() -> u32 {
    SITE_PERMISSIONS_VERSION
}

impl Default for SitePermissionsStore {
    fn default() -> Self {
        Self {
            version: SITE_PERMISSIONS_VERSION,
            sites: HashMap::new(),
        }
    }
}

impl SitePermissionsStore {
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut store) = serde_json::from_str::<Self>(&raw) else {
            return Self::default();
        };
        // A legacy host does not identify a scheme, port or exact subdomain.
        // Ask again for every old grant. Keep explicit denials on the base HTTPS
        // origin, with any existing exact-origin record taking precedence.
        let mut migrated = HashMap::new();
        for (key, mut perms) in std::mem::take(&mut store.sites) {
            if let Some(origin) = normalize_permission_origin(&key) {
                if key == origin && !perms.is_all_default() {
                    store.sites.insert(origin, perms);
                }
                continue;
            }
            let Ok(url::Host::Domain(host)) = url::Host::parse(&key) else {
                continue;
            };
            for value in [
                &mut perms.camera,
                &mut perms.microphone,
                &mut perms.location,
                &mut perms.notifications,
                &mut perms.clipboard_read,
                &mut perms.autoplay,
                &mut perms.popups,
            ] {
                if *value == PermissionState::Allow {
                    *value = PermissionState::Ask;
                }
            }
            if !host.is_empty() && !perms.is_all_default() {
                migrated.insert(format!("https://{host}"), perms);
            }
        }
        for (origin, perms) in migrated {
            store.sites.entry(origin).or_insert(perms);
        }
        store.version = SITE_PERMISSIONS_VERSION;
        store
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let payload = serde_json::to_vec_pretty(self)
            .map_err(|err| format!("failed to serialize site permissions: {err}"))?;
        crate::platform::paths::write_private_file_atomic(path, &payload)
            .map_err(|err| format!("failed to commit site permissions: {err}"))?;
        Ok(())
    }

    pub fn for_origin(&self, origin_or_url: Option<&str>) -> SitePermissions {
        origin_or_url
            .and_then(normalize_permission_origin)
            .and_then(|key| self.sites.get(&key).cloned())
            .unwrap_or_default()
    }

    pub fn has_custom_for_origin(&self, origin_or_url: Option<&str>) -> bool {
        !self.for_origin(origin_or_url).is_all_default()
    }

    pub fn set_permission(
        &mut self,
        origin_or_url: &str,
        kind: SitePermissionKind,
        state: PermissionState,
        now_ms: u64,
    ) -> SitePermissions {
        let Some(key) = normalize_permission_origin(origin_or_url) else {
            return SitePermissions::default();
        };
        let mut entry = self.for_origin(Some(&key));
        entry.set(kind, state, now_ms);
        if entry.is_all_default() {
            self.sites.remove(&key);
            SitePermissions::default()
        } else {
            self.sites.insert(key, entry.clone());
            entry
        }
    }

    pub fn reset_site(&mut self, origin_or_url: &str) -> bool {
        let Some(key) = normalize_permission_origin(origin_or_url) else {
            return false;
        };
        self.sites.remove(&key).is_some()
    }

    pub fn count_since(&self, cutoff_ms: Option<u64>) -> usize {
        match cutoff_ms {
            None => self.sites.len(),
            Some(cutoff) => self
                .sites
                .values()
                .filter(|perms| perms.updated_at_ms == 0 || perms.updated_at_ms >= cutoff)
                .count(),
        }
    }

    pub fn clear_since(&mut self, cutoff_ms: Option<u64>) -> usize {
        let before = self.sites.len();
        match cutoff_ms {
            None => self.sites.clear(),
            Some(cutoff) => {
                self.sites
                    .retain(|_, perms| perms.updated_at_ms > 0 && perms.updated_at_ms < cutoff);
            }
        }
        before.saturating_sub(self.sites.len())
    }

    pub fn entries(&self) -> Vec<SitePermissionsEntry> {
        let mut out: Vec<SitePermissionsEntry> = self
            .sites
            .iter()
            .filter(|(_, perms)| !perms.is_all_default())
            .map(|(host, perms)| SitePermissionsEntry {
                host: host.clone(),
                permissions: perms.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.host.cmp(&b.host));
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPermissionPrompt {
    pub id: u64,
    pub tab_id: u64,
    pub host: String,
    pub permissions: Vec<SitePermissionKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionPromptDecision {
    Allow,
    Block,
    Dismiss,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TlsCertificateInfo {
    pub subject: String,
    pub issuer: String,
    pub valid_from: Option<String>,
    pub valid_until: Option<String>,
    pub san_dns_names: Vec<String>,
    pub sha256_fingerprint: Option<String>,
    pub errors: Vec<String>,
    pub chain: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteCookieInfo {
    pub name: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: String,
    pub is_session: bool,
    pub expires_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteInfoSnapshot {
    pub url: String,
    pub host: Option<String>,
    pub origin: Option<String>,
    pub security: String,
    pub error_summary: Option<String>,
    pub certificate: Option<TlsCertificateInfo>,
    pub cookies: Vec<SiteCookieInfo>,
    pub storage_bytes: u64,
    pub storage_types: Vec<String>,
    pub permissions: SitePermissions,
    pub requested_permissions: Vec<SitePermissionKind>,
    pub has_custom_permissions: bool,
    pub private_mode: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum BrowsingDataTimeRange {
    LastHour,
    Last24Hours,
    Last7Days,
    Last30Days,
    #[default]
    AllTime,
}

impl BrowsingDataTimeRange {
    pub fn duration_secs(self) -> Option<u64> {
        match self {
            Self::LastHour => Some(60 * 60),
            Self::Last24Hours => Some(24 * 60 * 60),
            Self::Last7Days => Some(7 * 24 * 60 * 60),
            Self::Last30Days => Some(30 * 24 * 60 * 60),
            Self::AllTime => None,
        }
    }

    pub fn cutoff_ms(self, now_ms: u64) -> Option<u64> {
        self.duration_secs()
            .map(|secs| now_ms.saturating_sub(secs.saturating_mul(1000)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteBrowsingDataRequest {
    pub time_range: BrowsingDataTimeRange,
    #[serde(default)]
    pub history: bool,
    #[serde(default)]
    pub cookies_and_site_data: bool,
    #[serde(default)]
    pub cached_images_and_files: bool,
    #[serde(default)]
    pub download_history: bool,
    #[serde(default)]
    pub site_permissions: bool,
    #[serde(default)]
    pub wallpaper_cache: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowsingDataSummary {
    pub time_range: BrowsingDataTimeRange,
    pub history_count: usize,
    pub cookie_site_count: usize,
    pub cache_bytes: u64,
    pub download_count: usize,
    pub permission_site_count: usize,
    pub wallpaper_upload_count: usize,
    pub private_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteBrowsingDataResult {
    pub cleared_history: usize,
    pub cleared_downloads: usize,
    pub cleared_permissions: usize,
    pub cleared_wallpapers: usize,
    pub cleared_cookies: bool,
    pub cleared_cache: bool,
}

/// Returns true if `candidate` (e.g. a cookie domain `.claude.ai` or WebsiteData name `claude.ai`)
/// belongs to the same site as `site_host` (e.g. `claude.ai` or `app.claude.ai`).
pub fn host_matches_site_domain(candidate: &str, site_host: &str) -> bool {
    let cand = candidate
        .trim()
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let cand = cand.strip_prefix("www.").unwrap_or(&cand);
    let site = normalize_host(site_host);
    if cand.is_empty() || site.is_empty() {
        return false;
    }
    if cand == site {
        return true;
    }
    // Subdomain match in either direction (e.g. site is `app.example.com`, cookie domain is `example.com`,
    // or site is `example.com` and cookie domain is `cdn.example.com`).
    if site.ends_with(&format!(".{cand}")) || cand.ends_with(&format!(".{site}")) {
        return true;
    }
    false
}

/// Computes a colon-separated uppercase SHA-256 fingerprint from an X.509 PEM certificate string.
pub fn extract_pem_sha256_fingerprint(pem: &str) -> Option<String> {
    let mut b64 = String::new();
    let mut in_block = false;
    for line in pem.lines() {
        let trimmed = line.trim();
        if trimmed == "-----BEGIN CERTIFICATE-----" {
            in_block = true;
            continue;
        }
        if trimmed == "-----END CERTIFICATE-----" {
            break;
        }
        if in_block {
            b64.push_str(trimmed);
        }
    }
    if b64.is_empty() {
        return None;
    }
    let der = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let digest = Sha256::digest(&der);
    Some(
        digest
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

/// Formats an X.509 distinguished name like `CN=*.example.com,O=Example Inc,C=US` into a readable label.
pub fn format_dn_summary(raw_dn: &str) -> String {
    let trimmed = raw_dn.trim();
    if trimmed.is_empty() {
        return "Unknown".to_string();
    }
    let mut cn: Option<&str> = None;
    let mut org: Option<&str> = None;
    for part in trimmed.split(',') {
        let part = part.trim();
        if let Some(val) = part
            .strip_prefix("CN=")
            .or_else(|| part.strip_prefix("cn="))
        {
            if !val.trim().is_empty() && cn.is_none() {
                cn = Some(val.trim());
            }
        } else if let Some(val) = part.strip_prefix("O=").or_else(|| part.strip_prefix("o="))
            && !val.trim().is_empty()
            && org.is_none()
        {
            org = Some(val.trim());
        }
    }
    match (cn, org) {
        (Some(c), Some(o)) if !c.eq_ignore_ascii_case(o) => format!("{c} ({o})"),
        (Some(c), _) => c.to_string(),
        (None, Some(o)) => o.to_string(),
        (None, None) => trimmed.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn persists_updates_resets_and_clears_site_permissions_by_time_range() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("nimble-site-perms-test-{unique}"));
        let path = dir.join("site_permissions.json");

        let mut store = SitePermissionsStore::default();
        assert!(!store.has_custom_for_origin(Some("https://meet.example.com")));

        store.set_permission(
            "https://Meet.Example.com",
            SitePermissionKind::Camera,
            PermissionState::Allow,
            1_000,
        );
        store.set_permission(
            "https://meet.example.com",
            SitePermissionKind::Microphone,
            PermissionState::Block,
            2_000,
        );
        store.set_permission(
            "https://video.example.org",
            SitePermissionKind::Autoplay,
            PermissionState::Allow,
            10_000,
        );

        assert!(store.has_custom_for_origin(Some("https://meet.example.com")));
        assert_eq!(
            store.for_origin(Some("https://meet.example.com")).camera,
            PermissionState::Allow
        );
        assert_eq!(
            store
                .for_origin(Some("https://meet.example.com"))
                .microphone,
            PermissionState::Block
        );

        store.save_to_path(&path).expect("save permissions");
        let mut reloaded = SitePermissionsStore::load_from_path(&path);
        assert_eq!(reloaded.entries().len(), 2);
        assert_eq!(
            reloaded
                .for_origin(Some("https://video.example.org"))
                .autoplay,
            PermissionState::Allow
        );

        // Clearing since t=5000 removes only video.example.org (updated at 10_000).
        assert_eq!(reloaded.count_since(Some(5_000)), 1);
        assert_eq!(reloaded.clear_since(Some(5_000)), 1);
        assert!(!reloaded.has_custom_for_origin(Some("https://video.example.org")));
        assert!(reloaded.has_custom_for_origin(Some("https://meet.example.com")));

        // Resetting back to Ask removes the site record cleanly.
        assert!(reloaded.reset_site("https://meet.example.com"));
        assert!(!reloaded.has_custom_for_origin(Some("https://meet.example.com")));
        assert!(reloaded.entries().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn matches_site_domains_safely_and_formats_cert_metadata() {
        assert!(host_matches_site_domain(".claude.ai", "claude.ai"));
        assert!(host_matches_site_domain("www.claude.ai", "claude.ai"));
        assert!(host_matches_site_domain("claude.ai", "app.claude.ai"));
        assert!(host_matches_site_domain("cdn.claude.ai", "claude.ai"));
        assert!(!host_matches_site_domain("evilclaude.ai", "claude.ai"));
        assert!(!host_matches_site_domain("claude.ai.evil.com", "claude.ai"));

        assert_eq!(
            format_dn_summary("CN=Let's Encrypt E6,O=Let's Encrypt,C=US"),
            "Let's Encrypt E6 (Let's Encrypt)"
        );
        assert_eq!(format_dn_summary("CN=example.com"), "example.com");

        // SHA-256 of empty bytes ("") encoded as base64 doesn't apply; test with "hello" -> aGVsbG8=
        let pem = "-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\n";
        let fp = extract_pem_sha256_fingerprint(pem).expect("fingerprint");
        assert!(fp.starts_with("2C:F2:4D:BA:"));
        assert_eq!(fp.split(':').count(), 32);
    }

    #[test]
    fn computes_time_range_cutoffs_consistently() {
        let now = 10_000_000_000u64;
        assert_eq!(BrowsingDataTimeRange::AllTime.cutoff_ms(now), None);
        assert_eq!(
            BrowsingDataTimeRange::LastHour.cutoff_ms(now),
            Some(now - 3_600_000)
        );
        assert_eq!(
            BrowsingDataTimeRange::Last24Hours.cutoff_ms(now),
            Some(now - 86_400_000)
        );
        assert_eq!(
            BrowsingDataTimeRange::Last7Days.cutoff_ms(now),
            Some(now - 7 * 86_400_000)
        );
        assert_eq!(
            BrowsingDataTimeRange::Last30Days.cutoff_ms(now),
            Some(now - 30 * 86_400_000)
        );
    }

    #[test]
    fn scopes_permissions_strictly_by_origin_and_supports_clipboard_read() {
        let mut store = SitePermissionsStore::default();

        // Grant camera and clipboard read on HTTPS origin.
        store.set_permission(
            "https://Example.COM:443/app/room",
            SitePermissionKind::Camera,
            PermissionState::Allow,
            1_000,
        );
        store.set_permission(
            "https://example.com/page",
            SitePermissionKind::ClipboardRead,
            PermissionState::Allow,
            1_500,
        );

        // HTTPS default-port origin receives the grants.
        let https_perms = store.for_origin(Some("https://example.com/other"));
        assert_eq!(https_perms.camera, PermissionState::Allow);
        assert_eq!(https_perms.clipboard_read, PermissionState::Allow);

        // Cleartext HTTP and alternate ports MUST NOT inherit HTTPS permissions.
        let http_perms = store.for_origin(Some("http://example.com/"));
        assert_eq!(http_perms.camera, PermissionState::Ask);
        assert_eq!(http_perms.clipboard_read, PermissionState::Ask);

        let alt_port_perms = store.for_origin(Some("https://example.com:8443/"));
        assert_eq!(alt_port_perms.camera, PermissionState::Ask);
        assert_eq!(alt_port_perms.clipboard_read, PermissionState::Ask);

        // Distinct localhost ports remain strictly isolated.
        store.set_permission(
            "http://localhost:3000/editor",
            SitePermissionKind::ClipboardRead,
            PermissionState::Allow,
            2_000,
        );
        assert_eq!(
            store
                .for_origin(Some("http://localhost:3000/other"))
                .clipboard_read,
            PermissionState::Allow
        );
        assert_eq!(
            store
                .for_origin(Some("http://localhost:8080/"))
                .clipboard_read,
            PermissionState::Ask
        );

        // A bare host cannot be used to write a grant.
        store.set_permission(
            "legacy.example",
            SitePermissionKind::Location,
            PermissionState::Allow,
            3_000,
        );
        assert_eq!(
            store.for_origin(Some("https://legacy.example/")).location,
            PermissionState::Ask
        );
        assert_eq!(
            store.for_origin(Some("http://legacy.example/")).location,
            PermissionState::Ask
        );
        assert_eq!(
            store
                .for_origin(Some("https://legacy.example:8443/"))
                .location,
            PermissionState::Ask
        );

        // Canonicalization strips userinfo and punycode-encodes IDN hosts, and rejects non-web schemes.
        assert_eq!(
            normalize_permission_origin("https://user:pass@\u{0430}pple.com:443/path?q=1")
                .as_deref(),
            Some("https://xn--pple-43d.com")
        );
        assert_eq!(normalize_permission_origin("file:///etc/passwd"), None);
        assert_eq!(normalize_permission_origin("data:text/html,hi"), None);
        assert_eq!(normalize_permission_origin("javascript:alert(1)"), None);
    }

    #[test]
    fn legacy_permissions_require_new_consent_and_reset_stays_reset() {
        let path = std::env::temp_dir().join(format!("nimble-legacy-{}.json", std::process::id()));
        fs::write(&path, r#"{"version":1,"sites":{"example.org":{"camera":"allow","microphone":"block","clipboardRead":"allow"},"other.org":{"location":"allow"}}}"#).unwrap();
        let mut store = SitePermissionsStore::load_from_path(&path);
        assert_eq!(store.entries().len(), 1);
        let perms = store.for_origin(Some("https://example.org"));
        assert_eq!(perms.camera, PermissionState::Ask);
        assert_eq!(perms.clipboard_read, PermissionState::Ask);
        assert_eq!(perms.microphone, PermissionState::Block);
        assert!(store.reset_site("https://example.org"));
        store.save_to_path(&path).unwrap();
        assert!(
            SitePermissionsStore::load_from_path(&path)
                .entries()
                .is_empty()
        );
        fs::remove_file(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn save_to_path_creates_private_file_and_ignores_stale_tmp_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "nimble-site-perms-priv-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let sentinel = dir.join("outside-sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::set_permissions(&sentinel, fs::Permissions::from_mode(0o644)).unwrap();

        let path = dir.join("site_permissions.json");
        let stale_tmp = path.with_extension("json.tmp");
        symlink(&sentinel, &stale_tmp).unwrap();

        let mut store = SitePermissionsStore::default();
        store.set_permission(
            "https://meet.example.org",
            SitePermissionKind::Camera,
            PermissionState::Allow,
            1_000,
        );
        store
            .save_to_path(&path)
            .expect("save private site permissions");

        let mode = fs::symlink_metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");
        assert_eq!(
            fs::symlink_metadata(&sentinel)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );
        let reloaded = SitePermissionsStore::load_from_path(&path);
        assert_eq!(
            reloaded.for_origin(Some("https://meet.example.org")).camera,
            PermissionState::Allow
        );

        let symlink_dest = dir.join("symlink-site-perms.json");
        symlink(&sentinel, &symlink_dest).unwrap();
        assert!(store.save_to_path(&symlink_dest).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");

        let _ = fs::remove_dir_all(&dir);
    }
}
