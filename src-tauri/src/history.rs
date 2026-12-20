use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::security::{
    is_allowed_content_navigation, sanitize_title_for_persistence, sanitize_url_for_persistence,
};

const HISTORY_VERSION: u32 = 1;
const MAX_HISTORY_ENTRIES: usize = 500;
const MERGE_WINDOW_MS: u64 = 15_000;
const MAX_FAVICON_LEN: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: u64,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub favicon_data_url: Option<String>,
    pub visited_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryStore {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_next_id")]
    next_id: u64,
    #[serde(default)]
    entries: Vec<HistoryEntry>,
}

fn default_version() -> u32 {
    HISTORY_VERSION
}

fn default_next_id() -> u64 {
    1
}

impl Default for HistoryStore {
    fn default() -> Self {
        Self {
            version: HISTORY_VERSION,
            next_id: 1,
            entries: Vec::new(),
        }
    }
}

fn sanitize_favicon(fav: Option<String>) -> Option<String> {
    fav.filter(|s| s.starts_with("data:image/png;base64,") && s.len() <= MAX_FAVICON_LEN)
}

fn clean_title(parsed: &Url, raw_title: &str) -> String {
    let fallback = parsed
        .host_str()
        .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
        .unwrap_or_else(|| parsed.to_string());
    sanitize_title_for_persistence(raw_title, parsed, &fallback, 160)
}

impl HistoryStore {
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut store) = serde_json::from_str::<Self>(&raw) else {
            return Self::default();
        };
        store.version = HISTORY_VERSION;
        store.entries = store
            .entries
            .into_iter()
            .filter_map(|mut entry| {
                let parsed = Url::parse(entry.url.trim()).ok()?;
                if !is_allowed_content_navigation(&parsed) {
                    return None;
                }
                let sanitized = sanitize_url_for_persistence(&parsed);
                entry.url = sanitized.to_string();
                entry.title = clean_title(&sanitized, &entry.title);
                entry.favicon_data_url = sanitize_favicon(entry.favicon_data_url.take());
                Some(entry)
            })
            .collect();
        store.entries.sort_by(|a, b| {
            b.visited_at_ms
                .cmp(&a.visited_at_ms)
                .then_with(|| b.id.cmp(&a.id))
        });
        store.entries.truncate(MAX_HISTORY_ENTRIES);
        let max_id = store.entries.iter().map(|e| e.id).max().unwrap_or(0);
        if store.next_id <= max_id {
            store.next_id = max_id + 1;
        }
        store
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let sanitized_store = Self {
            version: HISTORY_VERSION,
            next_id: self.next_id,
            entries: self
                .entries
                .iter()
                .filter_map(|entry| {
                    let parsed = Url::parse(entry.url.trim()).ok()?;
                    if !is_allowed_content_navigation(&parsed) {
                        return None;
                    }
                    let sanitized = sanitize_url_for_persistence(&parsed);
                    Some(HistoryEntry {
                        id: entry.id,
                        url: sanitized.to_string(),
                        title: clean_title(&sanitized, &entry.title),
                        favicon_data_url: sanitize_favicon(entry.favicon_data_url.clone()),
                        visited_at_ms: entry.visited_at_ms,
                    })
                })
                .collect(),
        };
        let json = serde_json::to_string_pretty(&sanitized_store)
            .map_err(|err| format!("failed to serialize history: {err}"))?;
        crate::platform::paths::write_private_file_atomic(path, json.as_bytes())
            .map_err(|err| format!("failed to commit history file: {err}"))?;
        Ok(())
    }

    /// Records a website visit. Returns `true` if the stored history changed.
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
        if !is_allowed_content_navigation(&parsed) {
            return false;
        }
        let sanitized = sanitize_url_for_persistence(&parsed);
        let normalized_url = sanitized.to_string();
        let title = clean_title(&sanitized, raw_title);
        let favicon = sanitize_favicon(favicon_data_url);

        if let Some(latest) = self.entries.first_mut()
            && latest.url == normalized_url
            && now_ms.saturating_sub(latest.visited_at_ms) <= MERGE_WINDOW_MS
        {
            let mut changed = false;
            if !raw_title.trim().is_empty() && latest.title != title {
                latest.title = title;
                changed = true;
            }
            if favicon.is_some() && latest.favicon_data_url != favicon {
                latest.favicon_data_url = favicon;
                changed = true;
            }
            return changed;
        }

        let id = self.next_id;
        self.next_id += 1;
        self.entries.insert(
            0,
            HistoryEntry {
                id,
                url: normalized_url,
                title,
                favicon_data_url: favicon,
                visited_at_ms: now_ms,
            },
        );
        self.entries.truncate(MAX_HISTORY_ENTRIES);
        true
    }

    pub fn update_favicon(&mut self, raw_url: &str, favicon_data_url: &str) -> bool {
        let Some(favicon) = sanitize_favicon(Some(favicon_data_url.to_string())) else {
            return false;
        };
        let Ok(parsed) = Url::parse(raw_url.trim()) else {
            return false;
        };
        let normalized = sanitize_url_for_persistence(&parsed).to_string();
        let mut changed = false;
        for entry in self.entries.iter_mut().take(12) {
            if entry.url == normalized && entry.favicon_data_url.as_deref() != Some(&favicon) {
                entry.favicon_data_url = Some(favicon.clone());
                changed = true;
            }
        }
        changed
    }

    pub fn remove_entry(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        self.entries.len() != before
    }

    pub fn clear_all(&mut self) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        self.entries.clear();
        true
    }

    pub fn count_since(&self, cutoff_ms: Option<u64>) -> usize {
        match cutoff_ms {
            None => self.entries.len(),
            Some(cutoff) => self
                .entries
                .iter()
                .filter(|entry| entry.visited_at_ms >= cutoff)
                .count(),
        }
    }

    pub fn clear_since(&mut self, cutoff_ms: Option<u64>) -> usize {
        let before = self.entries.len();
        match cutoff_ms {
            None => self.entries.clear(),
            Some(cutoff) => self.entries.retain(|entry| entry.visited_at_ms < cutoff),
        }
        before.saturating_sub(self.entries.len())
    }

    pub fn entries(&self) -> Vec<HistoryEntry> {
        self.entries.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn records_enriches_removes_and_persists_local_history() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("nimble-history-test-{unique}"));
        let history_path = temp_dir.join("history.json");

        let mut store = HistoryStore::default();
        // Disallowed schemes are ignored.
        assert!(!store.record_visit("file:///etc/passwd", "Passwd", None, 1_000));
        assert!(!store.record_visit("tauri://localhost/index.html", "Shell", None, 1_000));

        // Recording a URL and then receiving its real title shortly after merges cleanly.
        assert!(store.record_visit("https://example.com/docs", "", None, 10_000));
        assert!(store.record_visit(
            "https://example.com/docs",
            "Example Docs",
            Some("data:image/png;base64,AAAA".to_string()),
            12_000
        ));
        assert_eq!(store.entries().len(), 1);
        assert_eq!(store.entries()[0].title, "Example Docs");

        // Visiting another URL prepends it newest-first.
        assert!(store.record_visit("http://127.0.0.1:5173/app", "Local Dev", None, 40_000));
        assert_eq!(store.entries().len(), 2);
        assert_eq!(store.entries()[0].url, "http://127.0.0.1:5173/app");

        store.save_to_path(&history_path).expect("save history");
        let mut reloaded = HistoryStore::load_from_path(&history_path);
        assert_eq!(reloaded.entries().len(), 2);
        assert_eq!(reloaded.entries()[0].title, "Local Dev");
        assert_eq!(reloaded.entries()[1].title, "Example Docs");

        let first_id = reloaded.entries()[0].id;
        assert!(reloaded.remove_entry(first_id));
        assert_eq!(reloaded.entries().len(), 1);

        assert!(reloaded.clear_all());
        assert!(reloaded.entries().is_empty());

        // Time-range clearing removes only entries at or after the cutoff.
        assert!(reloaded.record_visit("https://old.example/", "Old", None, 10_000));
        assert!(reloaded.record_visit("https://mid.example/", "Mid", None, 50_000));
        assert!(reloaded.record_visit("https://new.example/", "New", None, 90_000));
        assert_eq!(reloaded.count_since(Some(50_000)), 2);
        assert_eq!(reloaded.clear_since(Some(50_000)), 2);
        assert_eq!(reloaded.entries().len(), 1);
        assert_eq!(reloaded.entries()[0].title, "Old");
        assert_eq!(reloaded.clear_since(None), 1);
        assert!(reloaded.entries().is_empty());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn sanitizes_credentials_sensitive_params_and_url_fallback_titles_on_record_save_and_load() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("nimble-history-sanitize-{unique}"));
        let history_path = temp_dir.join("history.json");

        let mut store = HistoryStore::default();
        let raw_oauth_url = "https://alice:fakePass1@app.example.test/oauth/callback?code=fake_oauth_code_99&state=fake_state_1&tab=home#access_token=fake_frag_tok&expires_in=3600";
        assert!(store.record_visit(raw_oauth_url, raw_oauth_url, None, 10_000));

        // Favicon update with raw live URL still matches the sanitized history entry.
        assert!(store.update_favicon(raw_oauth_url, "data:image/png;base64,AAAA"));

        // Non-sensitive query string, anchor fragment, and local file link are preserved.
        let legit_url = "https://docs.example.test/search?q=nimble&page=2#results";
        assert!(store.record_visit(legit_url, "Docs Search", None, 20_000));
        let file_url = if cfg!(windows) {
            "file:///C:/Users/tester/docs/manual.html#chapter-2"
        } else {
            "file:///home/tester/docs/manual.html#chapter-2"
        };
        assert!(store.record_visit(file_url, file_url, None, 30_000));

        store.save_to_path(&history_path).expect("save history");
        let serialized = fs::read_to_string(&history_path).expect("read serialized history");
        for secret in [
            "alice",
            "fakePass1",
            "fake_oauth_code_99",
            "fake_state_1",
            "fake_frag_tok",
        ] {
            assert!(
                !serialized.contains(secret),
                "serialized history must not contain synthetic sensitive marker"
            );
        }
        assert!(serialized.contains("https://app.example.test/oauth/callback?tab=home"));
        assert!(serialized.contains(legit_url));
        assert!(serialized.contains(file_url));

        // Legacy unsanitized JSON on disk is also scrubbed on load.
        let legacy_json = r#"{
            "version": 1,
            "nextId": 2,
            "entries": [{
                "id": 1,
                "url": "https://bob:legacyPass@legacy.example.test/view?token=legacy_tok&page=5#id_token=legacy_jwt",
                "title": "https://bob:legacyPass@legacy.example.test/view?token=legacy_tok&page=5",
                "visitedAtMs": 50000
            }]
        }"#;
        fs::write(&history_path, legacy_json).expect("write legacy history");
        let reloaded = HistoryStore::load_from_path(&history_path);
        assert_eq!(reloaded.entries().len(), 1);
        assert_eq!(
            reloaded.entries()[0].url,
            "https://legacy.example.test/view?page=5"
        );
        assert_eq!(
            reloaded.entries()[0].title,
            "https://legacy.example.test/view?page=5"
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[cfg(unix)]
    #[test]
    fn save_to_path_creates_private_file_and_ignores_stale_tmp_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!(
            "nimble-history-priv-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&temp_dir).unwrap();
        let sentinel = temp_dir.join("outside-sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::set_permissions(&sentinel, fs::Permissions::from_mode(0o644)).unwrap();

        let history_path = temp_dir.join("history.json");
        let stale_tmp = history_path.with_extension("json.tmp");
        symlink(&sentinel, &stale_tmp).unwrap();

        let mut store = HistoryStore::default();
        assert!(store.record_visit("https://example.org/docs", "Docs", None, 10_000));
        store
            .save_to_path(&history_path)
            .expect("save private history");

        let mode = fs::symlink_metadata(&history_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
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
        let reloaded = HistoryStore::load_from_path(&history_path);
        assert_eq!(reloaded.entries().len(), 1);
        assert_eq!(reloaded.entries()[0].url, "https://example.org/docs");

        let symlink_dest = temp_dir.join("symlink-history.json");
        symlink(&sentinel, &symlink_dest).unwrap();
        assert!(store.save_to_path(&symlink_dest).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
