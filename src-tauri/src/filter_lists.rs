//! Community filter list catalog, bundled gzip snapshot loader, and hardened HTTPS updater.
//!
//! Ships compressed snapshots of EasyList, EasyPrivacy, uBlock Origin core filters,
//! Peter Lowe's list, Fanboy's Annoyances, and Brave/uBO scriptlet & redirect resources so
//! Nimble Shields works immediately offline with zero unsolicited startup traffic.

use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use reqwest::redirect::Policy as RedirectPolicy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

const MAX_DECOMPRESSED_LIST_BYTES: usize = 24 * 1024 * 1024;
const MAX_DOWNLOAD_BYTES: usize = 16 * 1024 * 1024;
const MAX_REDIRECTS: usize = 4;
const UPDATE_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const UPDATE_REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
const UPDATER_USER_AGENT: &str = "Nimble-Shields-Updater/1.0";

/// Strict HTTPS host allowlist for filter list updates.
const ALLOWED_UPDATE_HOSTS: &[&str] = &[
    "easylist.to",
    "raw.githubusercontent.com",
    "pgl.yoyo.org",
    "secure.fanboy.co.nz",
    "small.oisd.nl",
];

pub const AUTO_UPDATE_INTERVAL_MS: u64 = 24 * 60 * 60 * 1000;
/// Bump whenever bundled filter list snapshots expand their upstream sources so stale
/// pre-upgrade cached lists in `shields-lists/` never shadow newly bundled snapshots.
pub const BUNDLED_LIST_SCHEMA_VERSION: u32 = 2;
const LISTS_SCHEMA_FILE: &str = "lists-schema.json";

pub const LIST_ID_EASYLIST: &str = "easylist";
pub const LIST_ID_EASYPRIVACY: &str = "easyprivacy";
pub const LIST_ID_UBLOCK: &str = "ublock-filters";
pub const LIST_ID_OISD_SMALL: &str = "oisd-small";
pub const LIST_ID_PETER_LOWE: &str = "peter-lowe";
pub const LIST_ID_ANNOYANCES: &str = "fanboy-annoyances";

pub struct BuiltinFilterList {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub default_enabled: bool,
    pub strict_auto: bool,
    pub approx_rules: usize,
    pub urls: &'static [&'static str],
    pub bundled_gz: &'static [u8],
}

pub const BUILTIN_FILTER_LISTS: &[BuiltinFilterList] = &[
    BuiltinFilterList {
        id: LIST_ID_EASYLIST,
        title: "EasyList",
        description: "Primary international list blocking display ads, banners, popups, and ad scripts.",
        default_enabled: true,
        strict_auto: false,
        approx_rules: 83_656,
        urls: &["https://easylist.to/easylist/easylist.txt"],
        bundled_gz: include_bytes!("../assets/shields/easylist.txt.gz"),
    },
    BuiltinFilterList {
        id: LIST_ID_EASYPRIVACY,
        title: "EasyPrivacy",
        description: "Blocks third-party trackers, analytics beacons, session replay, and telemetry.",
        default_enabled: true,
        strict_auto: false,
        approx_rules: 57_127,
        urls: &["https://easylist.to/easylist/easyprivacy.txt"],
        bundled_gz: include_bytes!("../assets/shields/easyprivacy.txt.gz"),
    },
    BuiltinFilterList {
        id: LIST_ID_UBLOCK,
        title: "uBlock Origin & Brave Filters",
        description: "Anti-adblock, YouTube, streaming, badware, resource-abuse, quick-fixes, and Brave unbreak rules.",
        default_enabled: true,
        strict_auto: false,
        approx_rules: 32_368,
        urls: &[
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2020.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2021.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2022.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2023.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2024.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2025.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2026.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-general.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/badware.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/resource-abuse.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/privacy.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/quick-fixes.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/unbreak.txt",
            "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/brave-specific.txt",
            "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/brave-unbreak.txt",
        ],
        bundled_gz: include_bytes!("../assets/shields/ublock-filters.txt.gz"),
    },
    BuiltinFilterList {
        id: LIST_ID_OISD_SMALL,
        title: "OISD Trackers & Telemetry",
        description: "Low-false-positive list blocking ad servers, analytics, and device telemetry without breaking sites.",
        default_enabled: true,
        strict_auto: false,
        approx_rules: 69_121,
        urls: &["https://small.oisd.nl/"],
        bundled_gz: include_bytes!("../assets/shields/oisd-small.txt.gz"),
    },
    BuiltinFilterList {
        id: LIST_ID_PETER_LOWE,
        title: "Peter Lowe's Ad & Tracking List",
        description: "Compact, high-signal ad and tracking server blocklist.",
        default_enabled: true,
        strict_auto: false,
        approx_rules: 3_580,
        urls: &[
            "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=0&mimetype=plaintext",
        ],
        bundled_gz: include_bytes!("../assets/shields/peter-lowe.txt.gz"),
    },
    BuiltinFilterList {
        id: LIST_ID_ANNOYANCES,
        title: "Cookie Notices & Annoyances",
        description: "Hides cookie consent banners, newsletter modals, and widgets (auto-active in Strict mode).",
        default_enabled: false,
        strict_auto: true,
        approx_rules: 60_337,
        urls: &[
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/annoyances-cookies.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/annoyances-others.txt",
            "https://secure.fanboy.co.nz/fanboy-annoyance.txt",
        ],
        bundled_gz: include_bytes!("../assets/shields/fanboy-annoyances.txt.gz"),
    },
];

pub const BUNDLED_RESOURCES_GZ: &[u8] = include_bytes!("../assets/shields/resources.json.gz");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterListEntry {
    pub id: String,
    pub title: String,
    pub description: String,
    pub enabled: bool,
    pub strict_auto: bool,
    pub rule_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterListUpdateOutcome {
    pub updated_lists: usize,
    pub failed_lists: Vec<String>,
    pub updated_at_ms: u64,
}

pub fn default_enabled_list_ids() -> Vec<String> {
    BUILTIN_FILTER_LISTS
        .iter()
        .filter(|l| l.default_enabled)
        .map(|l| l.id.to_string())
        .collect()
}

pub fn is_known_list_id(id: &str) -> bool {
    BUILTIN_FILTER_LISTS.iter().any(|l| l.id == id)
}

pub fn normalize_enabled_list_ids(raw: &[String]) -> Vec<String> {
    let wanted: HashSet<&str> = raw.iter().map(String::as_str).collect();
    BUILTIN_FILTER_LISTS
        .iter()
        .filter(|l| wanted.contains(l.id))
        .map(|l| l.id.to_string())
        .collect()
}

pub fn catalog_entries(
    enabled_ids: &[String],
    observed_counts: Option<&std::collections::HashMap<String, usize>>,
) -> Vec<FilterListEntry> {
    let enabled_set: HashSet<&str> = enabled_ids.iter().map(String::as_str).collect();
    BUILTIN_FILTER_LISTS
        .iter()
        .map(|item| {
            let rule_count = observed_counts
                .and_then(|m| m.get(item.id).copied())
                .unwrap_or(item.approx_rules);
            FilterListEntry {
                id: item.id.to_string(),
                title: item.title.to_string(),
                description: item.description.to_string(),
                enabled: enabled_set.contains(item.id),
                strict_auto: item.strict_auto,
                rule_count,
            }
        })
        .collect()
}

pub fn count_rule_lines(text: &str) -> usize {
    text.lines()
        .filter(|line| {
            let s = line.trim();
            !s.is_empty() && !s.starts_with('!') && !s.starts_with('[')
        })
        .count()
}

fn cache_file_path(lists_dir: &Path, id: &str) -> Option<PathBuf> {
    if !is_known_list_id(id) {
        return None;
    }
    Some(lists_dir.join(format!("{id}.txt.gz")))
}

fn decompress_gz_bounded(bytes: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut decoder = GzDecoder::new(bytes);
    let mut out = Vec::new();
    let mut limited = (&mut decoder).take((max_bytes as u64).saturating_add(1));
    limited
        .read_to_end(&mut out)
        .map_err(|err| format!("gzip decode failed: {err}"))?;
    if out.len() > max_bytes {
        return Err(format!("decompressed list exceeded {max_bytes} byte limit"));
    }
    Ok(out)
}

fn compress_gz(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(bytes)
        .map_err(|err| format!("gzip write failed: {err}"))?;
    encoder
        .finish()
        .map_err(|err| format!("gzip finish failed: {err}"))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListsCacheSchema {
    schema_version: u32,
}

fn is_cache_schema_current(lists_dir: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(lists_dir.join(LISTS_SCHEMA_FILE)) else {
        return false;
    };
    serde_json::from_str::<ListsCacheSchema>(&raw)
        .is_ok_and(|meta| meta.schema_version >= BUNDLED_LIST_SCHEMA_VERSION)
}

fn write_cache_schema(lists_dir: &Path) {
    let meta = ListsCacheSchema {
        schema_version: BUNDLED_LIST_SCHEMA_VERSION,
    };
    if let Ok(bytes) = serde_json::to_vec(&meta) {
        let _ = crate::platform::paths::write_private_file_atomic(
            &lists_dir.join(LISTS_SCHEMA_FILE),
            &bytes,
        );
    }
}

fn ensure_cache_schema_fresh(lists_dir: &Path) -> bool {
    if is_cache_schema_current(lists_dir) {
        return true;
    }
    if lists_dir.is_dir() {
        for spec in BUILTIN_FILTER_LISTS {
            if let Some(path) = cache_file_path(lists_dir, spec.id) {
                let _ = fs::remove_file(path);
            }
        }
        write_cache_schema(lists_dir);
    }
    false
}

/// Loads a filter list's raw text and SHA-256 content digest. Prefers a locally cached updated
/// snapshot in `lists_dir` when its cache schema matches the current bundled snapshot schema;
/// otherwise prunes stale pre-upgrade caches and falls back cleanly to the bundled snapshot.
pub fn load_list_text_and_hash(lists_dir: Option<&Path>, id: &str) -> Option<(String, [u8; 32])> {
    let spec = BUILTIN_FILTER_LISTS.iter().find(|l| l.id == id)?;

    if let Some(dir) = lists_dir
        && ensure_cache_schema_fresh(dir)
        && let Some(path) = cache_file_path(dir, id)
        && let Ok(cached_gz) = fs::read(&path)
        && let Ok(raw) = decompress_gz_bounded(&cached_gz, MAX_DECOMPRESSED_LIST_BYTES)
        && let Ok(text) = String::from_utf8(raw)
        && count_rule_lines(&text) > 50
    {
        let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
        return Some((text, digest));
    }

    let raw = decompress_gz_bounded(spec.bundled_gz, MAX_DECOMPRESSED_LIST_BYTES).ok()?;
    let text = String::from_utf8(raw).ok()?;
    let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
    Some((text, digest))
}

/// Loads the bundled uBlock Origin + Brave scriptlet & redirect resources.
/// Intentionally loaded strictly from the bundled verified snapshot so remote list updates can
/// never inject unreviewed JavaScript into web pages.
pub fn load_bundled_resources() -> Vec<adblock::resources::Resource> {
    let Ok(raw) = decompress_gz_bounded(BUNDLED_RESOURCES_GZ, MAX_DECOMPRESSED_LIST_BYTES) else {
        return Vec::new();
    };
    let Ok(items) = serde_json::from_slice::<Vec<serde_json::Value>>(&raw) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|v| serde_json::from_value::<adblock::resources::Resource>(v).ok())
        .collect()
}

pub fn is_allowed_filter_update_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != "https" || parsed.port().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    ALLOWED_UPDATE_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

#[allow(deprecated)] // `Cargo.toml` locks rustls with the `ring` crypto provider.
fn ensure_rustls_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

fn build_update_client() -> Result<reqwest::Client, String> {
    ensure_rustls_provider();
    let redirect_policy = RedirectPolicy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        if !is_allowed_filter_update_url(attempt.url().as_str()) {
            return attempt.error("redirect destination is outside the filter list allowlist");
        }
        attempt.follow()
    });

    reqwest::Client::builder()
        .https_only(true)
        .user_agent(UPDATER_USER_AGENT)
        .connect_timeout(UPDATE_CONNECT_TIMEOUT)
        .timeout(UPDATE_REQUEST_TIMEOUT)
        .redirect(redirect_policy)
        .build()
        .map_err(|err| format!("failed to construct filter updater HTTP client: {err}"))
}

async fn fetch_url_bounded(client: &reqwest::Client, url: &str) -> Result<String, String> {
    if !is_allowed_filter_update_url(url) {
        return Err(format!("disallowed filter list URL: {url}"));
    }
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|err| format!("request failed: {err}"))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }

    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|err| format!("stream error: {err}"))?
    {
        if buf.len().saturating_add(chunk.len()) > MAX_DOWNLOAD_BYTES {
            return Err("filter list response exceeded size limit".to_string());
        }
        buf.extend_from_slice(&chunk);
    }

    let text = String::from_utf8(buf)
        .map_err(|_| "filter list response was not valid UTF-8".to_string())?;
    if count_rule_lines(&text) < 20 {
        return Err("filter list response contained too few valid rules".to_string());
    }
    Ok(text)
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Fetches fresh copies of the specified filter lists (or all built-in lists if `target_ids` is
/// empty) over HTTPS and writes gzipped caches atomically into `lists_dir`.
pub async fn update_filter_lists(
    lists_dir: &Path,
    target_ids: &[String],
) -> Result<FilterListUpdateOutcome, String> {
    fs::create_dir_all(lists_dir)
        .map_err(|err| format!("failed to prepare filter list cache directory: {err}"))?;
    let client = build_update_client()?;

    let wanted: HashSet<&str> = target_ids.iter().map(String::as_str).collect();
    let mut updated_lists = 0usize;
    let mut failed_lists = Vec::new();

    for spec in BUILTIN_FILTER_LISTS {
        if !wanted.is_empty() && !wanted.contains(spec.id) && !spec.strict_auto {
            continue;
        }
        let mut combined = String::new();
        let mut ok = true;
        for &url in spec.urls {
            match fetch_url_bounded(&client, url).await {
                Ok(part) => {
                    combined.push_str("! Source: ");
                    combined.push_str(url);
                    combined.push('\n');
                    combined.push_str(part.trim());
                    combined.push('\n');
                }
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || count_rule_lines(&combined) < 50 {
            failed_lists.push(spec.id.to_string());
            continue;
        }
        let Some(dest) = cache_file_path(lists_dir, spec.id) else {
            failed_lists.push(spec.id.to_string());
            continue;
        };
        let Ok(gz) = compress_gz(combined.as_bytes()) else {
            failed_lists.push(spec.id.to_string());
            continue;
        };
        if crate::platform::paths::write_private_file_atomic(&dest, &gz).is_ok() {
            updated_lists += 1;
        } else {
            failed_lists.push(spec.id.to_string());
        }
    }

    if updated_lists > 0 {
        write_cache_schema(lists_dir);
    }

    if updated_lists == 0 && !failed_lists.is_empty() {
        return Err(format!(
            "Unable to refresh filter lists ({})",
            failed_lists.join(", ")
        ));
    }

    Ok(FilterListUpdateOutcome {
        updated_lists,
        failed_lists,
        updated_at_ms: now_unix_ms(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_filter_lists_and_resources_decompress_and_parse() {
        for spec in BUILTIN_FILTER_LISTS {
            let (text, digest) = load_list_text_and_hash(None, spec.id)
                .unwrap_or_else(|| panic!("bundled list {} failed to load", spec.id));
            let rules = count_rule_lines(&text);
            assert!(
                rules >= 1_000,
                "expected >= 1000 rules in {}, got {rules}",
                spec.id
            );
            assert_ne!(digest, [0u8; 32]);
        }

        let resources = load_bundled_resources();
        assert!(
            resources.len() >= 100,
            "expected >= 100 bundled resources, got {}",
            resources.len()
        );
        assert!(resources.iter().any(|r| r.name == "set-constant.js"));
        assert!(resources.iter().any(|r| r.name == "noop.js"));
    }

    #[test]
    fn allowlist_restricts_filter_update_destinations() {
        assert!(is_allowed_filter_update_url(
            "https://easylist.to/easylist/easylist.txt"
        ));
        assert!(is_allowed_filter_update_url(
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt"
        ));
        assert!(!is_allowed_filter_update_url(
            "http://easylist.to/easylist/easylist.txt"
        ));
        assert!(!is_allowed_filter_update_url(
            "https://evil.example/easylist.txt"
        ));
        assert!(!is_allowed_filter_update_url(
            "https://easylist.to:8443/easylist/easylist.txt"
        ));
    }

    #[test]
    fn build_update_client_initializes_rustls_provider_without_panicking() {
        let client = build_update_client();
        assert!(
            client.is_ok(),
            "expected hardened filter updater client to initialize cleanly: {client:?}"
        );
    }

    #[test]
    fn stale_pre_schema_cached_list_is_pruned_in_favor_of_bundled_snapshot() {
        let dir = std::env::temp_dir().join(format!(
            "nimble-filter-schema-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut stale_text = String::new();
        for i in 0..80 {
            stale_text.push_str(&format!("||stale-old-ad-{i}.example^\n"));
        }
        let stale_gz = compress_gz(stale_text.as_bytes()).unwrap();
        let stale_path = dir.join("ublock-filters.txt.gz");
        fs::write(&stale_path, &stale_gz).unwrap();

        // Without a current schema file, stale cache must be pruned and bundled list loaded.
        let (loaded, _) = load_list_text_and_hash(Some(&dir), LIST_ID_UBLOCK).unwrap();
        assert!(
            !loaded.contains("stale-old-ad-0.example"),
            "stale pre-schema cached filter list must not shadow upgraded bundled snapshot"
        );
        assert!(
            count_rule_lines(&loaded) > 10_000,
            "expected full bundled ublock-filters list, got {}",
            count_rule_lines(&loaded)
        );
        assert!(!stale_path.exists(), "stale cached file should be pruned");
        assert!(is_cache_schema_current(&dir));

        // Once schema is current, a freshly written cached list IS preferred.
        fs::write(&stale_path, &stale_gz).unwrap();
        let (fresh_cached, _) = load_list_text_and_hash(Some(&dir), LIST_ID_UBLOCK).unwrap();
        assert!(fresh_cached.contains("stale-old-ad-0.example"));

        let _ = fs::remove_dir_all(&dir);
    }
}
