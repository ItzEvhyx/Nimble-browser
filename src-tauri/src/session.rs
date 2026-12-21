use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::security::{
    is_allowed_content_navigation, sanitize_title_for_persistence, sanitize_url_for_persistence,
};

const SESSION_SCHEMA_VERSION: u32 = 1;
const MAX_RESTORED_TABS: usize = 64;
const MAX_CLOSED_TAB_STACK: usize = 25;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedTab {
    pub title: String,
    pub url: String,
    pub page_kind: String,
    #[serde(default)]
    pub pdf_path: Option<String>,
    #[serde(default)]
    pub favicon_data_url: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub muted: bool,
}

impl PersistedTab {
    pub fn new_tab() -> Self {
        Self {
            title: "New tab".to_string(),
            url: String::new(),
            page_kind: "new-tab".to_string(),
            pdf_path: None,
            favicon_data_url: None,
            pinned: false,
            muted: false,
        }
    }

    pub fn is_reopenable(&self) -> bool {
        match self.page_kind.as_str() {
            "web" => Url::parse(&self.url)
                .map(|u| is_allowed_content_navigation(&u))
                .unwrap_or(false),
            "downloads" | "history" | "settings" | "privacy-policy" | "legal-terms" => true,
            "pdf-viewer" => self
                .pdf_path
                .as_deref()
                .is_some_and(|p| !p.trim().is_empty()),
            _ => false,
        }
    }

    pub fn sanitized(&self) -> Self {
        let mut clone = self.clone();
        // Bound cached favicon data URLs to keep session.json small.
        if clone
            .favicon_data_url
            .as_deref()
            .is_some_and(|s| s.len() > 32 * 1024 || !s.starts_with("data:image/png;base64,"))
        {
            clone.favicon_data_url = None;
        }
        if clone.page_kind == "web" {
            match Url::parse(&clone.url)
                .ok()
                .filter(is_allowed_content_navigation)
            {
                Some(parsed) => {
                    let sanitized = sanitize_url_for_persistence(&parsed);
                    let fallback = sanitized
                        .host_str()
                        .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
                        .unwrap_or_else(|| sanitized.to_string());
                    clone.title =
                        sanitize_title_for_persistence(&clone.title, &sanitized, &fallback, 180);
                    clone.url = sanitized.to_string();
                }
                None => {
                    clone.page_kind = "new-tab".to_string();
                    clone.url.clear();
                    clone.title = "New tab".to_string();
                    clone.favicon_data_url = None;
                }
            }
        } else {
            clone.url.clear();
        }
        clone
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedSession {
    pub version: u32,
    pub active_index: usize,
    pub tabs: Vec<PersistedTab>,
}

impl PersistedSession {
    pub fn new(tabs: Vec<PersistedTab>, active_index: usize) -> Self {
        let mut sanitized: Vec<PersistedTab> = tabs
            .into_iter()
            .take(MAX_RESTORED_TABS)
            .map(|t| t.sanitized())
            .collect();
        if sanitized.is_empty() {
            sanitized.push(PersistedTab {
                pinned: false,
                muted: false,
                title: "New tab".to_string(),
                url: String::new(),
                page_kind: "new-tab".to_string(),
                pdf_path: None,
                favicon_data_url: None,
            });
        }
        let clamped_active = active_index.min(sanitized.len().saturating_sub(1));
        Self {
            version: SESSION_SCHEMA_VERSION,
            active_index: clamped_active,
            tabs: sanitized,
        }
    }

    pub fn load_from_path(path: &Path) -> Option<Self> {
        let raw = fs::read_to_string(path).ok()?;
        let parsed = serde_json::from_str::<PersistedSession>(&raw).ok()?;
        if parsed.version != SESSION_SCHEMA_VERSION || parsed.tabs.is_empty() {
            return None;
        }
        Some(Self::new(parsed.tabs, parsed.active_index))
    }

    #[cfg(test)]
    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let normalized = Self::new(self.tabs.clone(), self.active_index);
        let payload = serde_json::to_vec_pretty(&normalized)
            .map_err(|err| format!("failed to serialize session metadata: {err}"))?;
        crate::platform::paths::write_private_file_atomic(path, &payload)
            .map_err(|err| format!("failed to commit session metadata: {err}"))?;
        Ok(())
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedTabEntry {
    pub tab: PersistedTab,
    pub previous_index: usize,
    pub closed_at_ms: u64,
}

#[derive(Debug, Default)]
pub struct ClosedTabStack {
    entries: Vec<ClosedTabEntry>,
}

impl ClosedTabStack {
    pub fn push(&mut self, tab: PersistedTab, previous_index: usize) -> bool {
        let sanitized = tab.sanitized();
        if !sanitized.is_reopenable() {
            return false;
        }
        self.entries.push(ClosedTabEntry {
            tab: sanitized,
            previous_index,
            closed_at_ms: now_epoch_ms(),
        });
        if self.entries.len() > MAX_CLOSED_TAB_STACK {
            let overflow = self.entries.len() - MAX_CLOSED_TAB_STACK;
            self.entries.drain(0..overflow);
        }
        true
    }

    #[cfg(test)]
    pub fn pop(&mut self) -> Option<ClosedTabEntry> {
        self.entries.pop()
    }

    pub fn remove_from_top(&mut self, index_from_top: usize) -> Option<ClosedTabEntry> {
        if index_from_top >= self.entries.len() {
            return None;
        }
        let vec_index = self.entries.len() - 1 - index_from_top;
        Some(self.entries.remove(vec_index))
    }

    pub fn recent(&self) -> impl Iterator<Item = &ClosedTabEntry> {
        self.entries.iter().rev()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Computes the index of the tab that should become active when the active tab at `closed_index`
/// is removed from a list of `tab_count` tabs (returns `None` when closing the last remaining tab).
pub fn select_replacement_index_after_close(
    closed_index: usize,
    tab_count: usize,
) -> Option<usize> {
    if tab_count <= 1 || closed_index >= tab_count {
        return None;
    }
    if closed_index + 1 < tab_count {
        Some(closed_index + 1)
    } else {
        Some(closed_index - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn web_tab(title: &str, url: &str) -> PersistedTab {
        PersistedTab {
            pinned: false,
            muted: false,
            title: title.to_string(),
            url: url.to_string(),
            page_kind: "web".to_string(),
            pdf_path: None,
            favicon_data_url: Some("data:image/png;base64,AAAA".to_string()),
        }
    }

    fn new_tab() -> PersistedTab {
        PersistedTab {
            pinned: false,
            muted: false,
            title: "New tab".to_string(),
            url: String::new(),
            page_kind: "new-tab".to_string(),
            pdf_path: None,
            favicon_data_url: None,
        }
    }

    #[test]
    fn old_session_tabs_default_to_unpinned_and_unmuted() {
        let tab: PersistedTab = serde_json::from_str(
            r#"{"title":"Website","url":"https://example.com","pageKind":"web"}"#,
        )
        .unwrap();
        assert!(!tab.pinned && !tab.muted);
        let updated = PersistedTab {
            pinned: true,
            muted: true,
            ..tab
        };
        assert_eq!(
            serde_json::from_value::<PersistedTab>(serde_json::to_value(&updated).unwrap())
                .unwrap(),
            updated
        );
    }

    #[test]
    fn closed_tab_stack_reopens_in_lifo_order_and_skips_blank_new_tabs() {
        let mut stack = ClosedTabStack::default();
        assert!(stack.is_empty());

        // Blank new tabs are ignored so Ctrl+Shift+T restores meaningful pages.
        assert!(!stack.push(new_tab(), 0));
        assert!(stack.is_empty());

        assert!(stack.push(web_tab("Docs", "https://example.com/docs"), 0));
        assert!(stack.push(web_tab("Local Dev", "http://127.0.0.1:5173/"), 1));
        assert!(stack.push(
            PersistedTab {
                pinned: false,
                muted: false,
                title: "Downloads".to_string(),
                url: String::new(),
                page_kind: "downloads".to_string(),
                pdf_path: None,
                favicon_data_url: None,
            },
            2,
        ));
        assert_eq!(stack.len(), 3);

        let first_reopened = stack.pop().unwrap();
        assert_eq!(first_reopened.tab.page_kind, "downloads");
        assert_eq!(first_reopened.previous_index, 2);

        let second_reopened = stack.pop().unwrap();
        assert_eq!(second_reopened.tab.url, "http://127.0.0.1:5173/");
        assert_eq!(second_reopened.previous_index, 1);

        let third_reopened = stack.pop().unwrap();
        assert_eq!(third_reopened.tab.url, "https://example.com/docs");
        assert_eq!(third_reopened.previous_index, 0);

        assert!(stack.pop().is_none());
    }

    #[test]
    fn selects_right_neighbor_or_left_fallback_when_closing_active_tab() {
        // Closing index 0 of 3 -> selects index 1 (right neighbor)
        assert_eq!(select_replacement_index_after_close(0, 3), Some(1));
        // Closing index 1 of 3 -> selects index 2 (right neighbor)
        assert_eq!(select_replacement_index_after_close(1, 3), Some(2));
        // Closing index 2 of 3 (last tab) -> selects index 1 (left neighbor)
        assert_eq!(select_replacement_index_after_close(2, 3), Some(1));
        // Closing the only remaining tab -> None (caller creates a fresh New Tab)
        assert_eq!(select_replacement_index_after_close(0, 1), None);
    }

    #[test]
    fn persists_and_restores_session_order_active_tab_and_sanitizes_urls() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = env::temp_dir().join(format!(
            "nimble-session-test-{}-{stamp}.json",
            std::process::id()
        ));

        let session = PersistedSession::new(
            vec![
                web_tab("Example", "https://example.com/"),
                web_tab("Localhost App", "http://localhost:5173/dashboard"),
                web_tab("Unsafe", "file:///etc/passwd"),
            ],
            1,
        );
        session.save_to_path(&path).expect("saves session json");

        let restored = PersistedSession::load_from_path(&path).expect("reloads session json");
        let _ = fs::remove_file(&path);

        assert_eq!(restored.version, SESSION_SCHEMA_VERSION);
        assert_eq!(restored.active_index, 1);
        assert_eq!(restored.tabs.len(), 3);
        assert_eq!(restored.tabs[0].title, "Example");
        assert_eq!(restored.tabs[0].url, "https://example.com/");
        assert_eq!(
            restored.tabs[0].favicon_data_url.as_deref(),
            Some("data:image/png;base64,AAAA")
        );
        assert_eq!(restored.tabs[1].title, "Localhost App");
        assert_eq!(restored.tabs[1].url, "http://localhost:5173/dashboard");
        // Disallowed file:// scheme is sanitized back to a safe local new-tab entry.
        assert_eq!(restored.tabs[2].page_kind, "new-tab");
        assert_eq!(restored.tabs[2].url, "");
    }

    #[test]
    fn scrubs_credentials_tokens_and_url_fallback_titles_in_session_and_closed_tabs() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = env::temp_dir().join(format!(
            "nimble-session-sanitize-{}-{stamp}.json",
            std::process::id()
        ));

        let raw_sensitive_url = "https://alice:fakePass2@app.example.test/callback?code=fake_code_77&state=fake_st_77&view=inbox#access_token=fake_tok_77&expires_in=3600";
        let legit_url = "https://docs.example.test/guide?lang=en&page=3#install";
        let file_url = if cfg!(windows) {
            "file:///C:/Users/tester/guide.html#sec-1"
        } else {
            "file:///home/tester/guide.html#sec-1"
        };

        let session = PersistedSession::new(
            vec![
                web_tab(raw_sensitive_url, raw_sensitive_url),
                web_tab("Guide", legit_url),
                web_tab(file_url, file_url),
            ],
            0,
        );
        session.save_to_path(&path).expect("save session");
        let serialized = fs::read_to_string(&path).expect("read serialized session");
        for secret in [
            "alice",
            "fakePass2",
            "fake_code_77",
            "fake_st_77",
            "fake_tok_77",
        ] {
            assert!(
                !serialized.contains(secret),
                "serialized session must not contain synthetic sensitive marker"
            );
        }

        let restored = PersistedSession::load_from_path(&path).expect("reload session");
        let _ = fs::remove_file(&path);
        assert_eq!(
            restored.tabs[0].url,
            "https://app.example.test/callback?view=inbox"
        );
        assert_eq!(
            restored.tabs[0].title,
            "https://app.example.test/callback?view=inbox"
        );
        assert_eq!(restored.tabs[1].url, legit_url);
        assert_eq!(restored.tabs[2].url, file_url);

        let mut stack = ClosedTabStack::default();
        assert!(stack.push(web_tab(raw_sensitive_url, raw_sensitive_url), 0));
        let popped = stack.pop().expect("popped closed tab");
        assert_eq!(
            popped.tab.url,
            "https://app.example.test/callback?view=inbox"
        );
        assert_eq!(
            popped.tab.title,
            "https://app.example.test/callback?view=inbox"
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_to_path_creates_private_file_and_ignores_stale_tmp_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "nimble-session-priv-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let sentinel = dir.join("outside-sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::set_permissions(&sentinel, fs::Permissions::from_mode(0o644)).unwrap();

        let path = dir.join("session.json");
        let stale_tmp = path.with_extension("json.tmp");
        symlink(&sentinel, &stale_tmp).unwrap();

        let session = PersistedSession::new(vec![web_tab("Example", "https://example.com/")], 0);
        session.save_to_path(&path).expect("save private session");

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
        assert_eq!(
            PersistedSession::load_from_path(&path)
                .expect("reload")
                .tabs[0]
                .url,
            "https://example.com/"
        );

        let symlink_dest = dir.join("symlink-session.json");
        symlink(&sentinel, &symlink_dest).unwrap();
        assert!(session.save_to_path(&symlink_dest).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");

        let _ = fs::remove_dir_all(&dir);
    }
}
