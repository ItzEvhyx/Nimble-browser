use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::security::is_allowed_content_navigation;

pub const MAX_QUICK_SITES: usize = 6;
const MAX_TRACKED_SITES: usize = 48;
const QUICK_SITES_VERSION: u32 = 1;
const VISIT_DEBOUNCE_MS: u64 = 30_000;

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
                .filter(|s| s.starts_with("data:image/png;base64,") && s.len() <= 32 * 1024);

            if let Some(existing) = store.sites.iter_mut().find(|s| s.origin == canon_origin) {
                existing.visit_count = existing.visit_count.saturating_add(site.visit_count);
                if site.last_visited_ms > existing.last_visited_ms {
                    existing.last_visited_ms = site.last_visited_ms;
                    if !site.title.is_empty() {
                        existing.title = site.title;
                    }
                    existing.url = site.url;
                }
                if existing.favicon_data_url.is_none() && site.favicon_data_url.is_some() {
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
        let sanitized_fav = favicon_data_url
            .filter(|s| s.starts_with("data:image/png;base64,") && s.len() <= 32 * 1024);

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
            if sanitized_fav.is_some() && existing.favicon_data_url != sanitized_fav {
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
        if !favicon_data_url.starts_with("data:image/png;base64,")
            || favicon_data_url.len() > 32 * 1024
        {
            return false;
        }
        let Ok(parsed) = Url::parse(raw_url.trim()) else {
            return false;
        };
        let Some(origin) = canonical_origin(&parsed) else {
            return false;
        };
        let Some(existing) = self.sites.iter_mut().find(|s| s.origin == origin) else {
            return false;
        };
        if existing.favicon_data_url.as_deref() == Some(favicon_data_url) {
            return false;
        }
        existing.favicon_data_url = Some(favicon_data_url.to_string());
        true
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
}
