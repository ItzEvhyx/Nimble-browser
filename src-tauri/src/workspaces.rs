use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::session::{PersistedSession, PersistedTab};

pub const WORKSPACE_SESSION_VERSION: u32 = 2;
pub const MAX_WORKSPACES: usize = 24;
const MAX_TABS_PER_WORKSPACE: usize = 64;

/// Infers a semantic workspace icon key from a workspace's name.
pub fn infer_workspace_icon(name: &str) -> &'static str {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return "workspace";
    }

    let has_any = |keywords: &[&str]| keywords.iter().any(|kw| lower.contains(kw));

    if has_any(&[
        "dev", "code", "coding", "prog", "git", "rust", "web", "eng", "hack", "tech", "api",
        "build", "debug", "front", "back", "full", "script", "soft", "linux", "terminal",
    ]) {
        return "code";
    }
    if has_any(&[
        "academ", "school", "study", "class", "uni", "college", "course", "homework", "exam",
        "lecture", "math", "science", "thesis", "learn", "edu", "student", "term",
    ]) {
        return "academics";
    }
    if has_any(&[
        "design", "art", "figma", "canva", "ui", "ux", "draw", "photo", "creative", "studio",
        "sketch", "graphic",
    ]) {
        return "design";
    }
    if has_any(&[
        "read", "book", "article", "news", "blog", "doc", "research", "wiki", "paper", "note",
        "library",
    ]) {
        return "reading";
    }
    if has_any(&[
        "work",
        "office",
        "job",
        "client",
        "meeting",
        "corp",
        "team",
        "career",
        "freelance",
        "project",
        "biz",
        "business",
        "task",
        "ops",
    ]) {
        return "work";
    }
    if has_any(&[
        "music", "media", "watch", "stream", "youtube", "anime", "movie", "video", "chill",
        "podcast", "audio",
    ]) {
        return "media";
    }
    if has_any(&["game", "gaming", "steam", "esport", "play"]) {
        return "gaming";
    }
    if has_any(&[
        "finance", "bank", "money", "budget", "shop", "store", "buy", "crypto", "invest", "bill",
    ]) {
        return "finance";
    }
    if has_any(&[
        "social",
        "chat",
        "mail",
        "inbox",
        "community",
        "friend",
        "personal",
        "home",
        "life",
    ]) {
        return "social";
    }

    "workspace"
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceEntry {
    pub id: String,
    pub name: String,
    pub icon: String,
    #[serde(default)]
    pub tabs: Vec<PersistedTab>,
    #[serde(default)]
    pub active_index: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSummary {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub tab_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceStore {
    pub version: u32,
    pub active_workspace_id: Option<String>,
    pub workspaces: Vec<WorkspaceEntry>,
    #[serde(default)]
    pub disposable_tabs: Vec<PersistedTab>,
    #[serde(default)]
    pub disposable_active_index: usize,
    #[serde(default = "default_next_workspace_id")]
    pub next_id: u64,
}

fn default_next_workspace_id() -> u64 {
    2
}

impl Default for WorkspaceStore {
    fn default() -> Self {
        Self {
            version: WORKSPACE_SESSION_VERSION,
            active_workspace_id: Some("ws-1".to_string()),
            workspaces: vec![WorkspaceEntry {
                id: "ws-1".to_string(),
                name: "Personal".to_string(),
                icon: infer_workspace_icon("Personal").to_string(),
                tabs: vec![PersistedTab::new_tab()],
                active_index: 0,
            }],
            disposable_tabs: Vec::new(),
            disposable_active_index: 0,
            next_id: 2,
        }
    }
}

fn sanitize_persisted_tabs(raw: Vec<PersistedTab>) -> Vec<PersistedTab> {
    raw.into_iter()
        .take(MAX_TABS_PER_WORKSPACE)
        .map(|tab| {
            let mut tab = tab.sanitized();
            tab.title = tab.title.trim().chars().take(180).collect();
            if tab.title.is_empty() {
                tab.title = "New tab".to_string();
            }
            match tab.page_kind.as_str() {
                "web" => {
                    tab.pdf_path = None;
                }
                "downloads" => {
                    tab.url.clear();
                    tab.pdf_path = None;
                    tab.title = "Downloads".to_string();
                }
                "history" => {
                    tab.url.clear();
                    tab.pdf_path = None;
                    tab.title = "History".to_string();
                }
                "settings" => {
                    tab.url.clear();
                    tab.pdf_path = None;
                    tab.title = "Settings".to_string();
                }
                "privacy-policy" => {
                    tab.url.clear();
                    tab.pdf_path = None;
                    tab.title = "Privacy Policy".to_string();
                }
                "legal-terms" => {
                    tab.url.clear();
                    tab.pdf_path = None;
                    tab.title = "Legal Terms".to_string();
                }
                "pdf-viewer" => {
                    tab.url.clear();
                    if tab.pdf_path.as_deref().is_none_or(|p| p.trim().is_empty()) {
                        tab.page_kind = "new-tab".to_string();
                        tab.title = "New tab".to_string();
                        tab.pdf_path = None;
                    }
                }
                _ => {
                    tab.page_kind = "new-tab".to_string();
                    tab.url.clear();
                    tab.pdf_path = None;
                    tab.title = "New tab".to_string();
                    tab.favicon_data_url = None;
                }
            }
            tab
        })
        .collect()
}

impl WorkspaceStore {
    pub fn load_from_path(path: &Path) -> Option<Self> {
        let raw = fs::read_to_string(path).ok()?;

        // Try v2 WorkspaceStore first.
        if let Ok(mut store) = serde_json::from_str::<Self>(&raw)
            && store.version == WORKSPACE_SESSION_VERSION
        {
            store.workspaces.truncate(MAX_WORKSPACES);
            let mut max_num = 1_u64;
            for ws in &mut store.workspaces {
                ws.name = ws.name.trim().chars().take(48).collect();
                if ws.name.is_empty() {
                    ws.name = "Workspace".to_string();
                }
                ws.icon = infer_workspace_icon(&ws.name).to_string();
                ws.tabs = sanitize_persisted_tabs(std::mem::take(&mut ws.tabs));
                if ws.tabs.is_empty() {
                    ws.tabs.push(PersistedTab::new_tab());
                }
                ws.active_index = ws.active_index.min(ws.tabs.len() - 1);
                if let Some(num) = ws
                    .id
                    .strip_prefix("ws-")
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    max_num = max_num.max(num);
                }
            }
            store.disposable_tabs =
                sanitize_persisted_tabs(std::mem::take(&mut store.disposable_tabs));
            if !store.disposable_tabs.is_empty() {
                store.disposable_active_index = store
                    .disposable_active_index
                    .min(store.disposable_tabs.len() - 1);
            } else {
                store.disposable_active_index = 0;
            }
            if let Some(ref active_id) = store.active_workspace_id
                && !store.workspaces.iter().any(|ws| ws.id == *active_id)
            {
                store.active_workspace_id = store.workspaces.first().map(|ws| ws.id.clone());
            }
            store.next_id = store.next_id.max(max_num + 1);
            return Some(store);
        }

        // Backward-compatible migration from M2A v1 PersistedSession.
        if let Some(v1) = PersistedSession::load_from_path(path) {
            let mut store = Self::default();
            if let Some(first) = store.workspaces.first_mut() {
                first.tabs = v1.tabs;
                first.active_index = v1.active_index.min(first.tabs.len().saturating_sub(1));
            }
            return Some(store);
        }

        None
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let mut sanitized = self.clone();
        for ws in &mut sanitized.workspaces {
            ws.tabs = sanitize_persisted_tabs(std::mem::take(&mut ws.tabs));
            if ws.tabs.is_empty() {
                ws.tabs.push(PersistedTab::new_tab());
            }
            ws.active_index = ws.active_index.min(ws.tabs.len() - 1);
        }
        sanitized.disposable_tabs =
            sanitize_persisted_tabs(std::mem::take(&mut sanitized.disposable_tabs));
        if !sanitized.disposable_tabs.is_empty() {
            sanitized.disposable_active_index = sanitized
                .disposable_active_index
                .min(sanitized.disposable_tabs.len() - 1);
        } else {
            sanitized.disposable_active_index = 0;
        }
        let json = serde_json::to_string_pretty(&sanitized)
            .map_err(|err| format!("failed to serialize workspace session: {err}"))?;
        crate::platform::paths::write_private_file_atomic(path, json.as_bytes())
            .map_err(|err| format!("failed to commit session file: {err}"))?;
        Ok(())
    }

    pub fn summaries(&self) -> Vec<WorkspaceSummary> {
        self.workspaces
            .iter()
            .map(|ws| WorkspaceSummary {
                id: ws.id.clone(),
                name: ws.name.clone(),
                icon: ws.icon.clone(),
                tab_count: ws.tabs.len(),
            })
            .collect()
    }

    pub fn active_session(&self) -> PersistedSession {
        if let Some(ref active_id) = self.active_workspace_id
            && let Some(ws) = self.workspaces.iter().find(|w| w.id == *active_id)
        {
            let tabs = if ws.tabs.is_empty() {
                vec![PersistedTab::new_tab()]
            } else {
                ws.tabs.clone()
            };
            let active_index = ws.active_index.min(tabs.len() - 1);
            return PersistedSession {
                version: 1,
                active_index,
                tabs,
            };
        }

        let tabs = if self.disposable_tabs.is_empty() {
            vec![PersistedTab::new_tab()]
        } else {
            self.disposable_tabs.clone()
        };
        let active_index = self.disposable_active_index.min(tabs.len() - 1);
        PersistedSession {
            version: 1,
            active_index,
            tabs,
        }
    }

    /// Updates the currently active workspace (or disposable session) with the live tab list.
    pub fn sync_live_tabs(&mut self, tabs: Vec<PersistedTab>, active_index: usize) {
        let sanitized = sanitize_persisted_tabs(tabs);
        let clamped = if sanitized.is_empty() {
            vec![PersistedTab::new_tab()]
        } else {
            sanitized
        };
        let idx = active_index.min(clamped.len() - 1);

        if let Some(ref active_id) = self.active_workspace_id {
            if let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == *active_id) {
                ws.tabs = clamped;
                ws.active_index = idx;
            }
        } else {
            self.disposable_tabs = clamped;
            self.disposable_active_index = idx;
        }
    }

    pub fn create_workspace(&mut self, raw_name: &str) -> Result<String, String> {
        let name: String = raw_name.trim().chars().take(48).collect();
        if name.is_empty() {
            return Err("Workspace name cannot be empty".to_string());
        }
        if self.workspaces.len() >= MAX_WORKSPACES {
            return Err(format!("Maximum of {MAX_WORKSPACES} workspaces reached"));
        }
        let id = format!("ws-{}", self.next_id);
        self.next_id += 1;
        let icon = infer_workspace_icon(&name).to_string();
        self.workspaces.push(WorkspaceEntry {
            id: id.clone(),
            name,
            icon,
            tabs: vec![PersistedTab::new_tab()],
            active_index: 0,
        });
        Ok(id)
    }

    pub fn rename_workspace(&mut self, id: &str, raw_name: &str) -> Result<(), String> {
        let name: String = raw_name.trim().chars().take(48).collect();
        if name.is_empty() {
            return Err("Workspace name cannot be empty".to_string());
        }
        let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == id) else {
            return Err("Workspace not found".to_string());
        };
        ws.name = name;
        ws.icon = infer_workspace_icon(&ws.name).to_string();
        Ok(())
    }

    /// Switches from the current workspace/disposable state to `target_id` (`None` = Disposable mode).
    /// Leaving Disposable mode clears its temporary tabs so it never pollutes workspaces.
    pub fn switch_to(
        &mut self,
        target_id: Option<&str>,
        current_tabs: Vec<PersistedTab>,
        current_active_index: usize,
    ) -> Result<PersistedSession, String> {
        if let Some(tid) = target_id
            && !self.workspaces.iter().any(|w| w.id == tid)
        {
            return Err("Workspace not found".to_string());
        }

        // Persist outgoing workspace tabs, or wipe disposable scratchpad when leaving disposable mode.
        if self.active_workspace_id.is_some() {
            self.sync_live_tabs(current_tabs, current_active_index);
        } else if target_id.is_some() {
            self.disposable_tabs.clear();
            self.disposable_active_index = 0;
        } else {
            // Re-selecting Disposable mode starts a fresh clean disposable session.
            self.disposable_tabs = vec![PersistedTab::new_tab()];
            self.disposable_active_index = 0;
        }

        self.active_workspace_id = target_id.map(str::to_string);
        if self.active_workspace_id.is_none() {
            self.disposable_tabs = vec![PersistedTab::new_tab()];
            self.disposable_active_index = 0;
        }

        Ok(self.active_session())
    }

    /// Removes `id`, optionally moving all non-blank tabs into `move_tabs_to` so tabs stay recoverable.
    /// Returns `Ok(true)` if the active workspace changed and tabs need re-hydrating.
    pub fn remove_workspace(
        &mut self,
        id: &str,
        move_tabs_to: Option<&str>,
        current_tabs: Vec<PersistedTab>,
        current_active_index: usize,
    ) -> Result<bool, String> {
        if self.active_workspace_id.as_deref() == Some(id) {
            self.sync_live_tabs(current_tabs, current_active_index);
        }

        let Some(pos) = self.workspaces.iter().position(|w| w.id == id) else {
            return Err("Workspace not found".to_string());
        };
        let removed = self.workspaces.remove(pos);

        if let Some(target_id) = move_tabs_to
            && target_id != id
            && let Some(target) = self.workspaces.iter_mut().find(|w| w.id == target_id)
        {
            let movable: Vec<PersistedTab> = removed
                .tabs
                .into_iter()
                .filter(PersistedTab::is_reopenable)
                .collect();
            if !movable.is_empty() {
                // Drop lone blank placeholder tab in target before appending moved tabs.
                if target.tabs.len() == 1 && !target.tabs[0].is_reopenable() {
                    target.tabs.clear();
                }
                for tab in movable {
                    if target.tabs.len() < MAX_TABS_PER_WORKSPACE {
                        target.tabs.push(tab);
                    }
                }
                if target.tabs.is_empty() {
                    target.tabs.push(PersistedTab::new_tab());
                }
                target.active_index = target.active_index.min(target.tabs.len() - 1);
            }
        }

        let was_active = self.active_workspace_id.as_deref() == Some(id);
        if was_active {
            let next_active = move_tabs_to
                .filter(|tid| self.workspaces.iter().any(|w| w.id == *tid))
                .map(str::to_string)
                .or_else(|| {
                    self.workspaces
                        .get(pos.min(self.workspaces.len().saturating_sub(1)))
                        .map(|w| w.id.clone())
                });
            self.active_workspace_id = next_active;
            if self.active_workspace_id.is_none() {
                self.disposable_tabs = vec![PersistedTab::new_tab()];
                self.disposable_active_index = 0;
            }
        }

        Ok(was_active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn web_tab(title: &str, url: &str) -> PersistedTab {
        PersistedTab {
            pinned: false,
            muted: false,
            title: title.to_string(),
            url: url.to_string(),
            page_kind: "web".to_string(),
            pdf_path: None,
            favicon_data_url: None,
        }
    }

    #[test]
    fn infers_appropriate_icons_for_workspace_names() {
        assert_eq!(infer_workspace_icon("Dev work"), "code");
        assert_eq!(infer_workspace_icon("Academics"), "academics");
        assert_eq!(infer_workspace_icon("Work"), "work");
        assert_eq!(infer_workspace_icon("Reading list"), "reading");
        assert_eq!(infer_workspace_icon("Canva Design"), "design");
        assert_eq!(infer_workspace_icon("YouTube Music"), "media");
        assert_eq!(infer_workspace_icon("Personal"), "social");
        assert_eq!(infer_workspace_icon("Random"), "workspace");
    }

    #[test]
    fn switches_workspaces_preserves_last_active_tab_and_isolates_disposable_mode() {
        let mut store = WorkspaceStore::default();
        let dev_id = store.create_workspace("Dev work").unwrap();
        let read_id = store.create_workspace("Reading").unwrap();

        // Populate Personal and switch to Dev work.
        let personal_tabs = vec![web_tab("GitHub", "https://github.com/")];
        let dev_session = store
            .switch_to(Some(&dev_id), personal_tabs, 0)
            .expect("switch to dev");
        assert_eq!(store.active_workspace_id.as_deref(), Some(dev_id.as_str()));
        assert_eq!(dev_session.tabs.len(), 1);
        assert_eq!(dev_session.tabs[0].page_kind, "new-tab");

        // Open 2 local URLs in Dev work with tab 1 active, then switch to Reading.
        let dev_tabs = vec![
            web_tab("Local API", "http://127.0.0.1:8080/"),
            web_tab("Vite App", "http://localhost:5173/"),
        ];
        store
            .switch_to(Some(&read_id), dev_tabs, 1)
            .expect("switch to reading");

        // Open 1 web URL in Reading, then switch to Disposable mode (None).
        let read_tabs = vec![web_tab("Rust Book", "https://doc.rust-lang.org/")];
        let disp_session = store
            .switch_to(None, read_tabs, 0)
            .expect("switch to disposable");
        assert!(store.active_workspace_id.is_none());
        assert_eq!(disp_session.tabs[0].page_kind, "new-tab");

        // Browse in Disposable mode, then switch back to Dev work -> Dev work restores tab index 1!
        let disp_tabs = vec![web_tab("One-off lookup", "https://example.com/")];
        let restored_dev = store
            .switch_to(Some(&dev_id), disp_tabs, 0)
            .expect("switch back to dev");
        assert_eq!(restored_dev.active_index, 1);
        assert_eq!(restored_dev.tabs.len(), 2);
        assert_eq!(restored_dev.tabs[0].url, "http://127.0.0.1:8080/");
        assert_eq!(restored_dev.tabs[1].url, "http://localhost:5173/");
        // Disposable scratchpad was cleared upon returning to a workspace.
        assert!(store.disposable_tabs.is_empty());
    }

    #[test]
    fn reassigns_tabs_before_removing_workspace_and_persists_roundtrip() {
        let mut store = WorkspaceStore::default();
        let dev_id = store.create_workspace("Dev").unwrap();
        let read_id = store.create_workspace("Reading").unwrap();

        store
            .switch_to(Some(&dev_id), vec![PersistedTab::new_tab()], 0)
            .unwrap();
        let dev_tabs = vec![
            web_tab("Localhost", "http://127.0.0.1:3000/"),
            web_tab("Docs", "https://docs.rs/"),
        ];

        // Remove active Dev workspace and move its tabs into Reading.
        let active_changed = store
            .remove_workspace(&dev_id, Some(&read_id), dev_tabs, 0)
            .expect("remove with reassignment");
        assert!(active_changed);
        assert_eq!(store.active_workspace_id.as_deref(), Some(read_id.as_str()));

        let reading_session = store.active_session();
        assert_eq!(reading_session.tabs.len(), 2);
        assert_eq!(reading_session.tabs[0].url, "http://127.0.0.1:3000/");
        assert_eq!(reading_session.tabs[1].url, "https://docs.rs/");

        // Rename Reading -> Research and persist roundtrip.
        store.rename_workspace(&read_id, "Research").unwrap();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("nimble-ws-test-{stamp}.json"));
        store.save_to_path(&path).expect("save workspace store");

        let loaded = WorkspaceStore::load_from_path(&path).expect("load workspace store");
        let _ = fs::remove_file(&path);

        assert_eq!(
            loaded.active_workspace_id.as_deref(),
            Some(read_id.as_str())
        );
        let ws = loaded.workspaces.iter().find(|w| w.id == read_id).unwrap();
        assert_eq!(ws.name, "Research");
        assert_eq!(ws.icon, "reading");
        assert_eq!(ws.tabs.len(), 2);
    }

    #[test]
    fn workspace_sync_save_and_load_scrub_sensitive_urls_and_fallback_titles() {
        let mut store = WorkspaceStore::default();
        let raw_url = "https://carol:fakePass3@portal.example.test/auth?access_token=fake_ws_tok&tab=billing#id_token=fake_ws_id&state=fake_ws_state";
        let legit_url = "https://docs.example.test/api?v=2#overview";

        store.sync_live_tabs(
            vec![web_tab(raw_url, raw_url), web_tab("API Docs", legit_url)],
            0,
        );
        let active = store.active_session();
        assert_eq!(
            active.tabs[0].url,
            "https://portal.example.test/auth?tab=billing"
        );
        assert_eq!(
            active.tabs[0].title,
            "https://portal.example.test/auth?tab=billing"
        );
        assert_eq!(active.tabs[1].url, legit_url);

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("nimble-ws-sanitize-{stamp}.json"));
        store.save_to_path(&path).expect("save sanitized workspace");

        let serialized = fs::read_to_string(&path).expect("read workspace json");
        for secret in [
            "carol",
            "fakePass3",
            "fake_ws_tok",
            "fake_ws_id",
            "fake_ws_state",
        ] {
            assert!(
                !serialized.contains(secret),
                "serialized workspace json must not contain synthetic sensitive marker"
            );
        }

        // Legacy unsanitized workspace JSON on disk is scrubbed on load.
        let legacy = serialized.replace(
            "https://portal.example.test/auth?tab=billing",
            "https://dave:legacyWsPass@portal.example.test/auth?tab=billing&token=legacy_ws_tok",
        );
        fs::write(&path, legacy).expect("write legacy workspace json");
        let loaded = WorkspaceStore::load_from_path(&path).expect("load sanitized workspace");
        let _ = fs::remove_file(&path);
        assert_eq!(
            loaded.active_session().tabs[0].url,
            "https://portal.example.test/auth?tab=billing"
        );
        assert_eq!(
            loaded.active_session().tabs[0].title,
            "https://portal.example.test/auth?tab=billing"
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
        let dir =
            std::env::temp_dir().join(format!("nimble-ws-priv-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let sentinel = dir.join("outside-sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::set_permissions(&sentinel, fs::Permissions::from_mode(0o644)).unwrap();

        let path = dir.join("session.json");
        let stale_tmp = path.with_extension("json.tmp");
        symlink(&sentinel, &stale_tmp).unwrap();

        let mut store = WorkspaceStore::default();
        store.sync_live_tabs(vec![web_tab("Docs", "https://docs.example.test/")], 0);
        store.save_to_path(&path).expect("save private workspace");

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
        let loaded = WorkspaceStore::load_from_path(&path).expect("reload workspace");
        assert_eq!(
            loaded.active_session().tabs[0].url,
            "https://docs.example.test/"
        );

        let symlink_dest = dir.join("symlink-session.json");
        symlink(&sentinel, &symlink_dest).unwrap();
        assert!(store.save_to_path(&symlink_dest).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");

        let _ = fs::remove_dir_all(&dir);
    }
}
