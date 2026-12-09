use std::collections::HashSet;
use std::fs;
use std::path::Path;

use base64::Engine;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::security::is_allowed_content_navigation;

pub const MAX_QUICK_SITES: usize = 6;
const MAX_TRACKED_SITES: usize = 48;
const QUICK_SITES_VERSION: u32 = 1;
const VISIT_DEBOUNCE_MS: u64 = 30_000;
pub const MAX_FAVICON_DATA_URL_BYTES: usize = 128 * 1024;
pub const HIGH_RES_ICON_MIN_PX: u32 = 64;

pub fn is_valid_favicon_data_url(raw: &str) -> bool {
    raw.len() <= MAX_FAVICON_DATA_URL_BYTES
        && (raw.starts_with("data:image/png;base64,")
            || raw.starts_with("data:image/webp;base64,")
            || raw.starts_with("data:image/svg+xml;base64,"))
}

pub fn favicon_pixel_size(data_url: &str) -> u32 {
    if data_url.starts_with("data:image/svg+xml;base64,") {
        return 512;
    }
    if let Some(b64) = data_url.strip_prefix("data:image/png;base64,") {
        let prefix_len = b64.len().min(48);
        let prefix = &b64[..prefix_len - (prefix_len % 4)];
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(prefix)
            && bytes.len() >= 24
            && &bytes[0..8] == b"\x89PNG\r\n\x1a\n"
            && &bytes[12..16] == b"IHDR"
        {
            let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
            let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
            return w.max(h);
        }
        return 16;
    }
    if data_url.starts_with("data:image/webp;base64,") {
        return 96;
    }
    0
}

pub fn should_replace_favicon(existing: Option<&str>, incoming: &str) -> bool {
    if !is_valid_favicon_data_url(incoming) {
        return false;
    }
    let Some(prev) = existing else {
        return true;
    };
    if prev == incoming {
        return false;
    }
    let prev_px = favicon_pixel_size(prev);
    let next_px = favicon_pixel_size(incoming);
    if prev_px >= HIGH_RES_ICON_MIN_PX && next_px < prev_px {
        return false;
    }
    next_px >= prev_px || prev_px < HIGH_RES_ICON_MIN_PX
}

pub fn canonical_origin_for_url(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    canonical_origin(&parsed)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuickSiteRecord {
    pub origin: String,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub favicon_data_url: Option<String>,
    pub visit_count: u64,
    pub last_visited_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QuickSiteStore {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub sites: Vec<QuickSiteRecord>,
    #[serde(default)]
    pub dismissed_origins: HashSet<String>,
}

fn default_version() -> u32 {
    QUICK_SITES_VERSION
}

fn is_search_engine_results_page(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    let has_q = url.query().is_some_and(|q| q.contains("q="));
    has_q
        && ((host.contains("google.") && path.starts_with("/search"))
            || (host == "search.brave.com" && path.starts_with("/search"))
            || (host.contains("duckduckgo.com") && path == "/")
            || (host.contains("bing.com") && path.starts_with("/search")))
}

fn is_auth_or_utility_site(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() >= 3
        && matches!(
            labels[0],
            "accounts"
                | "account"
                | "login"
                | "signin"
                | "sign-in"
                | "auth"
                | "oauth"
                | "sso"
                | "id"
                | "identity"
                | "passport"
                | "connect"
                | "consent"
                | "verify"
                | "challenge"
                | "redirect"
                | "out"
        )
    {
        return true;
    }

    let path = url.path().to_ascii_lowercase();
    path == "/login"
        || path.starts_with("/login/")
        || path == "/signin"
        || path.starts_with("/signin/")
        || path.starts_with("/oauth")
        || path.starts_with("/accounts/login")
}

fn canonical_host_for_grouping(host: &str) -> String {
    let lower = host.to_ascii_lowercase();
    let labels: Vec<&str> = lower.split('.').filter(|s| !s.is_empty()).collect();
    if labels.len() < 3 {
        return lower;
    }
    let first = labels[0];
    let second_last = labels[labels.len() - 2];
    let is_second_level_tld = matches!(
        second_last,
        "co" | "com" | "org" | "net" | "edu" | "gov" | "ac"
    );
    let is_generic_prefix = matches!(first, "www" | "m" | "mobile" | "web")
        || (first.len() == 2 && first.bytes().all(|b| b.is_ascii_lowercase()));

    if is_generic_prefix && (labels.len() >= 4 || !is_second_level_tld) {
        labels[1..].join(".")
    } else {
        lower
    }
}

fn canonical_origin(url: &Url) -> Option<String> {
    let host = canonical_host_for_grouping(url.host_str()?);
    let scheme = url.scheme();
    if let Some(port) = url.port() {
        Some(format!("{scheme}://{host}:{port}"))
    } else {
        Some(format!("{scheme}://{host}"))
    }
}

fn raw_root_url(url: &Url) -> Option<String> {
    let host = url.host_str()?.to_ascii_lowercase();
    let scheme = url.scheme();
    if let Some(port) = url.port() {
        Some(format!("{scheme}://{host}:{port}/"))
    } else {
        Some(format!("{scheme}://{host}/"))
    }
}

fn clean_site_label(url: &Url, raw_title: &str) -> String {
    let trimmed = raw_title.trim();
    if !trimmed.is_empty()
        && !trimmed.starts_with("http://")
        && !trimmed.starts_with("https://")
        && trimmed != "New tab"
    {
        return trimmed.chars().take(48).collect();
    }
    let host = canonical_host_for_grouping(url.host_str().unwrap_or("Site"));
    if let Some(port) = url.port() {
        format!("{host}:{port}")
    } else {
        host
    }
}

impl QuickSiteStore {
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(raw_store) = serde_json::from_str::<Self>(&raw) else {
            return Self::default();
        };
        let mut store = Self {
            version: raw_store.version,
            sites: Vec::new(),
            dismissed_origins: raw_store.dismissed_origins,
        };
        for mut site in raw_store.sites {
            let Ok(parsed) = Url::parse(&site.url) else {
                continue;
            };
            if !is_allowed_content_navigation(&parsed)
                || is_search_engine_results_page(&parsed)
                || is_auth_or_utility_site(&parsed)
            {
                continue;
            }
            let Some(canon_origin) = canonical_origin(&parsed) else {
                continue;
            };
            if store.dismissed_origins.contains(&site.origin)
                || store.dismissed_origins.contains(&canon_origin)
            {
                continue;
            }
            site.origin = canon_origin.clone();
            site.favicon_data_url = site
                .favicon_data_url
                .take()
                .filter(|s| is_valid_favicon_data_url(s));

            if let Some(existing) = store.sites.iter_mut().find(|s| s.origin == canon_origin) {
                existing.visit_count = existing.visit_count.saturating_add(site.visit_count);
                if site.last_visited_ms > existing.last_visited_ms {
                    existing.last_visited_ms = site.last_visited_ms;
                    if !site.title.is_empty() {
                        existing.title = site.title;
                    }
                    existing.url = site.url;
                }
                if let Some(ref fav) = site.favicon_data_url
                    && should_replace_favicon(existing.favicon_data_url.as_deref(), fav)
                {
                    existing.favicon_data_url = site.favicon_data_url;
                }
            } else {
                store.sites.push(site);
            }
        }
        store.prune_to_capacity();
        store
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("failed to create quick sites directory: {err}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|err| format!("failed to serialize quick sites: {err}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)
            .map_err(|err| format!("failed to write quick sites temp file: {err}"))?;
        fs::rename(&tmp, path)
            .map_err(|err| format!("failed to commit quick sites file: {err}"))?;
        Ok(())
    }

    /// Records a visit to `raw_url`. Returns `true` if the visible top-6 or stored metadata changed.
    pub fn record_visit(
        &mut self,
        raw_url: &str,
        raw_title: &str,
        favicon_data_url: Option<String>,
        now_ms: u64,
    ) -> bool {
        let Ok(parsed) = Url::parse(raw_url.trim()) else {
            return false;
        };
        if !is_allowed_content_navigation(&parsed)
            || is_search_engine_results_page(&parsed)
            || is_auth_or_utility_site(&parsed)
        {
            return false;
        }
        let Some(origin) = canonical_origin(&parsed) else {
            return false;
        };
        if self.dismissed_origins.contains(&origin) {
            return false;
        }

        let label = clean_site_label(&parsed, raw_title);
        let root_url = raw_root_url(&parsed).unwrap_or_else(|| format!("{origin}/"));
        let sanitized_fav = favicon_data_url.filter(|s| is_valid_favicon_data_url(s));

        if let Some(existing) = self.sites.iter_mut().find(|s| s.origin == origin) {
            let mut changed = false;
            if now_ms.saturating_sub(existing.last_visited_ms) >= VISIT_DEBOUNCE_MS {
                existing.visit_count = existing.visit_count.saturating_add(1);
                existing.last_visited_ms = now_ms;
                changed = true;
            }
            if !label.is_empty() && existing.title != label {
                existing.title = label;
                changed = true;
            }
            if let Some(ref fav) = sanitized_fav
                && should_replace_favicon(existing.favicon_data_url.as_deref(), fav)
            {
                existing.favicon_data_url = sanitized_fav;
                changed = true;
            }
            return changed;
        }

        self.sites.push(QuickSiteRecord {
            origin,
            url: root_url,
            title: label,
            favicon_data_url: sanitized_fav,
            visit_count: 1,
            last_visited_ms: now_ms,
        });
        self.prune_to_capacity();
        true
    }

    pub fn update_favicon(&mut self, raw_url: &str, favicon_data_url: &str) -> bool {
        if !is_valid_favicon_data_url(favicon_data_url) {
            return false;
        }
        let Ok(parsed) = Url::parse(raw_url.trim()) else {
            return false;
        };
        let Some(origin) = canonical_origin(&parsed) else {
            return false;
        };
        self.update_favicon_for_origin(&origin, favicon_data_url)
    }

    pub fn update_favicon_for_origin(&mut self, origin: &str, favicon_data_url: &str) -> bool {
        if !is_valid_favicon_data_url(favicon_data_url) {
            return false;
        }
        let Some(existing) = self.sites.iter_mut().find(|s| s.origin == origin) else {
            return false;
        };
        if !should_replace_favicon(existing.favicon_data_url.as_deref(), favicon_data_url) {
            return false;
        }
        existing.favicon_data_url = Some(favicon_data_url.to_string());
        true
    }

    pub fn needs_high_res_icon(&self, raw_url: &str) -> Option<(String, String)> {
        let origin = canonical_origin_for_url(raw_url)?;
        let site = self.sites.iter().find(|s| s.origin == origin)?;
        let px = site
            .favicon_data_url
            .as_deref()
            .map(favicon_pixel_size)
            .unwrap_or(0);
        (px < HIGH_RES_ICON_MIN_PX).then(|| (site.origin.clone(), site.url.clone()))
    }

    pub fn origins_needing_high_res_icons(&self) -> Vec<(String, String)> {
        self.top_sites()
            .into_iter()
            .filter(|s| {
                s.favicon_data_url
                    .as_deref()
                    .map(favicon_pixel_size)
                    .unwrap_or(0)
                    < HIGH_RES_ICON_MIN_PX
            })
            .map(|s| (s.origin, s.url))
            .collect()
    }

    pub fn remove_origin(&mut self, origin: &str) -> bool {
        let before = self.sites.len();
        self.sites.retain(|s| s.origin != origin);
        self.dismissed_origins.insert(origin.to_string());
        self.sites.len() != before
    }

    pub fn clear_since(&mut self, cutoff_ms: Option<u64>) -> bool {
        let before = self.sites.len();
        match cutoff_ms {
            None => self.sites.clear(),
            Some(cutoff) => self.sites.retain(|s| s.last_visited_ms < cutoff),
        }
        self.sites.len() != before
    }

    pub fn top_sites(&self) -> Vec<QuickSiteRecord> {
        let mut ranked: Vec<QuickSiteRecord> = self
            .sites
            .iter()
            .filter(|s| !self.dismissed_origins.contains(&s.origin))
            .cloned()
            .collect();
        ranked.sort_by(|a, b| {
            b.visit_count
                .cmp(&a.visit_count)
                .then_with(|| b.last_visited_ms.cmp(&a.last_visited_ms))
                .then_with(|| a.origin.cmp(&b.origin))
        });
        ranked.truncate(MAX_QUICK_SITES);
        ranked
    }

    fn prune_to_capacity(&mut self) {
        if self.sites.len() <= MAX_TRACKED_SITES {
            return;
        }
        self.sites.sort_by(|a, b| {
            b.visit_count
                .cmp(&a.visit_count)
                .then_with(|| b.last_visited_ms.cmp(&a.last_visited_ms))
        });
        self.sites.truncate(MAX_TRACKED_SITES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_top_six_frequent_sites_excludes_searches_and_supports_dismissal() {
        let mut store = QuickSiteStore::default();
        let mut t = 1_000_000_u64;

        // Search engine results page is ignored.
        assert!(!store.record_visit(
            "https://www.google.com/search?q=rust+tauri",
            "rust tauri - Google Search",
            None,
            t
        ));

        for i in 1..=8 {
            t += 60_000;
            store.record_visit(
                &format!("https://site{i}.example/page"),
                &format!("Site {i}"),
                None,
                t,
            );
        }

        // Visit site 7 twice more so it rises to #1.
        t += 60_000;
        store.record_visit("https://site7.example/other", "Site 7", None, t);
        t += 60_000;
        store.record_visit("https://site7.example/third", "Site 7", None, t);

        let top = store.top_sites();
        assert_eq!(top.len(), MAX_QUICK_SITES);
        assert_eq!(top[0].origin, "https://site7.example");
        assert_eq!(top[0].visit_count, 3);

        // Dismissing site 7 removes it permanently from top sites.
        assert!(store.remove_origin("https://site7.example"));
        let after = store.top_sites();
        assert_eq!(after.len(), MAX_QUICK_SITES);
        assert!(!after.iter().any(|s| s.origin == "https://site7.example"));
    }

    #[test]
    fn excludes_auth_subdomains_and_deduplicates_regional_subdomains() {
        let mut store = QuickSiteStore::default();
        let mut t = 2_000_000_u64;

        // OAuth / account / login subdomains must never pollute Quick sites.
        assert!(!store.record_visit(
            "https://accounts.google.com/v3/signin",
            "Sign in - Google Accounts",
            None,
            t
        ));
        assert!(!store.record_visit(
            "https://login.microsoftonline.com/common",
            "Sign in",
            None,
            t + 60_000
        ));
        assert!(!store.record_visit(
            "https://www.pinterest.com/login/",
            "Pinterest Login",
            None,
            t + 120_000
        ));

        // Regional & www subdomains of Pinterest deduplicate into one Quick Site.
        t += 180_000;
        assert!(store.record_visit("https://ph.pinterest.com/ideas", "Pinterest", None, t));
        t += 60_000;
        assert!(store.record_visit("https://www.pinterest.com/home", "Pinterest", None, t));

        let top = store.top_sites();
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].origin, "https://pinterest.com");
        assert_eq!(top[0].visit_count, 2);
    }

    #[test]
    fn preserves_high_res_icons_and_rejects_low_res_downgrades() {
        fn fake_png_data_url(width: u32, height: u32) -> String {
            let mut raw = Vec::new();
            raw.extend_from_slice(b"\x89PNG\r\n\x1a\n");
            raw.extend_from_slice(&13u32.to_be_bytes());
            raw.extend_from_slice(b"IHDR");
            raw.extend_from_slice(&width.to_be_bytes());
            raw.extend_from_slice(&height.to_be_bytes());
            raw.extend_from_slice(&[8, 6, 0, 0, 0]);
            format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(raw)
            )
        }

        let small = fake_png_data_url(24, 24);
        let large = fake_png_data_url(128, 128);
        assert_eq!(favicon_pixel_size(&small), 24);
        assert_eq!(favicon_pixel_size(&large), 128);

        let mut store = QuickSiteStore::default();
        store.record_visit(
            "https://github.com/",
            "GitHub",
            Some(small.clone()),
            100_000,
        );
        assert_eq!(store.origins_needing_high_res_icons().len(), 1);

        // Upgrading from 24px to 128px succeeds.
        assert!(store.update_favicon_for_origin("https://github.com", &large));
        assert!(store.origins_needing_high_res_icons().is_empty());

        // Subsequent 24px WebKit favicon must NOT overwrite the crisp 128px icon.
        assert!(!store.update_favicon("https://github.com/explore", &small));
        assert_eq!(
            store.top_sites()[0].favicon_data_url.as_deref(),
            Some(large.as_str())
        );
    }
}
