use std::{
    fs,
    net::IpAddr,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::security::{sanitize_title_for_persistence, sanitize_url_for_persistence};

const PINNED_PROJECTS_VERSION: u32 = 1;
const MAX_PINNED_PROJECTS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedProject {
    pub id: u64,
    pub label: String,
    pub url: String,
    pub pinned_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedPinnedProjects {
    version: u32,
    next_id: u64,
    projects: Vec<PinnedProject>,
}

#[derive(Debug, Clone)]
pub struct PinnedProjectStore {
    next_id: u64,
    projects: Vec<PinnedProject>,
}

impl Default for PinnedProjectStore {
    fn default() -> Self {
        Self {
            next_id: 1,
            projects: Vec::new(),
        }
    }
}

/// Returns true if `url` is a loopback or local development URL (`http` or `https`).
pub fn is_local_project_url(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let lower = bare.to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower == "0.0.0.0"
    {
        return true;
    }
    bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Normalizes user input into a canonical local development URL.
/// Accepts explicit `http://` / `https://` loopback URLs as well as bare loopback
/// addresses with optional ports/paths (e.g. `localhost:5173`, `127.0.0.1:3000/app`, `[::1]:8080`).
pub fn normalize_local_project_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a local project URL such as localhost:5173.".to_string());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("Local project URLs cannot contain spaces.".to_string());
    }

    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };

    let parsed = Url::parse(&candidate)
        .map_err(|_| "Enter a valid local URL such as http://localhost:5173.".to_string())?;

    if !is_local_project_url(&parsed) {
        return Err(
            "Only loopback or local development URLs (localhost, 127.0.0.1, [::1], *.local) can be pinned here."
                .to_string(),
        );
    }

    Ok(sanitize_url_for_persistence(&parsed))
}

fn clean_project_label(raw_label: Option<&str>, sanitized_url: &Url) -> String {
    let fallback = default_project_label(sanitized_url);
    let Some(raw) = raw_label.map(str::trim).filter(|s| !s.is_empty()) else {
        return fallback;
    };
    sanitize_title_for_persistence(raw, sanitized_url, &fallback, 48)
}

pub fn default_project_label(url: &Url) -> String {
    let host = url.host_str().unwrap_or("localhost");
    let mut base = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    let path = url.path().trim_matches('/');
    if !path.is_empty() {
        let first = path.split('/').next().unwrap_or("");
        if !first.is_empty() {
            base.push('/');
            base.push_str(first);
        }
    }
    base.chars().take(48).collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl PinnedProjectStore {
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(parsed) = serde_json::from_str::<PersistedPinnedProjects>(&raw) else {
            return Self::default();
        };
        if parsed.version != PINNED_PROJECTS_VERSION {
            return Self::default();
        }
        let mut projects = Vec::new();
        for mut item in parsed.projects {
            let Ok(url) = normalize_local_project_url(&item.url) else {
                continue;
            };
            let canonical = url.to_string();
            if projects.iter().any(|p: &PinnedProject| p.url == canonical) {
                continue;
            }
            item.url = canonical;
            item.label = clean_project_label(Some(&item.label), &url);
            projects.push(item);
            if projects.len() >= MAX_PINNED_PROJECTS {
                break;
            }
        }
        let max_id = projects.iter().map(|p| p.id).max().unwrap_or(0);
        Self {
            next_id: parsed.next_id.max(max_id + 1),
            projects,
        }
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let mut sanitized_projects = Vec::with_capacity(self.projects.len());
        for item in &self.projects {
            let Ok(url) = normalize_local_project_url(&item.url) else {
                continue;
            };
            let canonical = url.to_string();
            if sanitized_projects
                .iter()
                .any(|p: &PinnedProject| p.url == canonical)
            {
                continue;
            }
            sanitized_projects.push(PinnedProject {
                id: item.id,
                label: clean_project_label(Some(&item.label), &url),
                url: canonical,
                pinned_at_ms: item.pinned_at_ms,
            });
            if sanitized_projects.len() >= MAX_PINNED_PROJECTS {
                break;
            }
        }
        let payload = PersistedPinnedProjects {
            version: PINNED_PROJECTS_VERSION,
            next_id: self.next_id,
            projects: sanitized_projects,
        };
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|err| format!("failed to serialize pinned projects: {err}"))?;
        crate::platform::paths::write_private_file_atomic(path, json.as_bytes())
            .map_err(|err| format!("failed to persist pinned projects file: {err}"))?;
        Ok(())
    }

    pub fn list(&self) -> Vec<PinnedProject> {
        self.projects.clone()
    }

    pub fn find(&self, id: u64) -> Option<&PinnedProject> {
        self.projects.iter().find(|p| p.id == id)
    }

    pub fn pin(
        &mut self,
        raw_url: &str,
        custom_label: Option<&str>,
    ) -> Result<PinnedProject, String> {
        let parsed = normalize_local_project_url(raw_url)?;
        let canonical = parsed.to_string();
        let label = clean_project_label(custom_label, &parsed);

        if let Some(existing) = self.projects.iter_mut().find(|p| p.url == canonical) {
            existing.label = label;
            existing.pinned_at_ms = now_ms();
            return Ok(existing.clone());
        }

        if self.projects.len() >= MAX_PINNED_PROJECTS {
            return Err(format!(
                "You can pin up to {MAX_PINNED_PROJECTS} local projects. Unpin one to add another."
            ));
        }

        let item = PinnedProject {
            id: self.next_id,
            label,
            url: canonical,
            pinned_at_ms: now_ms(),
        };
        self.next_id += 1;
        self.projects.push(item.clone());
        Ok(item)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.projects.len();
        self.projects.retain(|p| p.id != id);
        self.projects.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn normalizes_loopback_ports_and_local_https_and_rejects_public_or_unsafe_urls() {
        assert_eq!(
            normalize_local_project_url("localhost:5173")
                .unwrap()
                .as_str(),
            "http://localhost:5173/"
        );
        assert_eq!(
            normalize_local_project_url("127.0.0.1:3000/dashboard")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:3000/dashboard"
        );
        assert_eq!(
            normalize_local_project_url("[::1]:8080").unwrap().as_str(),
            "http://[::1]:8080/"
        );
        assert_eq!(
            normalize_local_project_url("https://localhost:8443/api")
                .unwrap()
                .as_str(),
            "https://localhost:8443/api"
        );
        assert_eq!(
            normalize_local_project_url("https://app.local:4443")
                .unwrap()
                .as_str(),
            "https://app.local:4443/"
        );

        assert!(normalize_local_project_url("https://example.com").is_err());
        assert!(normalize_local_project_url("file:///etc/passwd").is_err());
        assert!(normalize_local_project_url("javascript:alert(1)").is_err());
        assert!(normalize_local_project_url("   ").is_err());
    }

    #[test]
    fn pins_deduplicates_removes_and_persists_local_projects() {
        let mut store = PinnedProjectStore::default();
        let p1 = store.pin("localhost:5173", Some("Vite App")).unwrap();
        assert_eq!(p1.label, "Vite App");
        assert_eq!(p1.url, "http://localhost:5173/");

        let p2 = store.pin("https://127.0.0.1:8443", None).unwrap();
        assert_eq!(p2.label, "127.0.0.1:8443");
        assert_eq!(store.list().len(), 2);

        // Pinning the same URL updates its label rather than duplicating.
        let p1_updated = store
            .pin("http://localhost:5173/", Some("Frontend"))
            .unwrap();
        assert_eq!(p1_updated.id, p1.id);
        assert_eq!(p1_updated.label, "Frontend");
        assert_eq!(store.list().len(), 2);

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("nimble-pinned-projects-{stamp}.json"));
        store.save_to_path(&path).unwrap();

        let loaded = PinnedProjectStore::load_from_path(&path);
        assert_eq!(loaded.list().len(), 2);
        assert_eq!(loaded.list()[0].label, "Frontend");
        assert_eq!(loaded.list()[1].url, "https://127.0.0.1:8443/");

        let mut loaded = loaded;
        assert!(loaded.remove(p1.id));
        assert!(!loaded.remove(999));
        assert_eq!(loaded.list().len(), 1);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn sanitizes_userinfo_and_tokens_on_pinned_projects_while_keeping_safe_queries_and_anchors() {
        let mut store = PinnedProjectStore::default();
        let p1 = store
            .pin(
                "http://admin:fakeDevPass@localhost:5173/dashboard?env=dev&access_token=fake_tok_123&sort=asc#panel-1",
                Some("http://admin:fakeDevPass@localhost:5173/?token=fake_label_tok"),
            )
            .expect("pin credentialed local project");
        assert_eq!(
            p1.url,
            "http://localhost:5173/dashboard?env=dev&sort=asc#panel-1"
        );
        assert_eq!(p1.label, "http://localhost:5173/");

        let p2 = store
            .pin(
                "https://127.0.0.1:8443/oauth/callback?code=fake_oauth_code_123&state=fake_st&tab=metrics#access_token=fake_frag_tok&token_type=bearer",
                Some("Local Metrics"),
            )
            .expect("pin oauth callback local project");
        assert_eq!(p2.url, "https://127.0.0.1:8443/oauth/callback?tab=metrics");
        assert_eq!(p2.label, "Local Metrics");

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("nimble-pinned-projects-sec-{stamp}.json"));
        store.save_to_path(&path).unwrap();

        let raw = fs::read_to_string(&path).unwrap();
        for secret in [
            "fakeDevPass",
            "fake_tok_123",
            "fake_label_tok",
            "fake_oauth_code_123",
            "fake_st",
            "fake_frag_tok",
        ] {
            assert!(
                !raw.contains(secret),
                "pinned projects file must not contain synthetic sensitive marker"
            );
        }

        let loaded = PinnedProjectStore::load_from_path(&path);
        assert_eq!(loaded.list().len(), 2);
        assert_eq!(
            loaded.list()[0].url,
            "http://localhost:5173/dashboard?env=dev&sort=asc#panel-1"
        );
        assert_eq!(
            loaded.list()[1].url,
            "https://127.0.0.1:8443/oauth/callback?tab=metrics"
        );

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn loading_legacy_pinned_projects_scrubs_secrets_without_deleting_entries() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("nimble-pinned-projects-legacy-{stamp}.json"));
        fs::write(
            &path,
            r#"{
              "version": 1,
              "nextId": 3,
              "projects": [
                {
                  "id": 1,
                  "label": "Dev API",
                  "url": "http://dev:legacySecret@localhost:3000/docs?api_key=legacy_key_99&page=2#auth",
                  "pinnedAtMs": 1000
                },
                {
                  "id": 2,
                  "label": "Storybook",
                  "url": "http://127.0.0.1:6006/?path=/story/button#canvas",
                  "pinnedAtMs": 2000
                }
              ]
            }"#,
        )
        .unwrap();

        let loaded = PinnedProjectStore::load_from_path(&path);
        assert_eq!(loaded.list().len(), 2);
        assert_eq!(
            loaded.list()[0].url,
            "http://localhost:3000/docs?page=2#auth"
        );
        assert_eq!(loaded.list()[0].label, "Dev API");
        assert_eq!(
            loaded.list()[1].url,
            "http://127.0.0.1:6006/?path=/story/button#canvas"
        );

        let _ = fs::remove_file(&path);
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
            std::env::temp_dir().join(format!("nimble-pinned-priv-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let sentinel = dir.join("outside-sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::set_permissions(&sentinel, fs::Permissions::from_mode(0o644)).unwrap();

        let path = dir.join("pinned_projects.json");
        let stale_tmp = path.with_extension("json.tmp");
        symlink(&sentinel, &stale_tmp).unwrap();

        let mut store = PinnedProjectStore::default();
        store.pin("localhost:5173", Some("Vite App")).unwrap();
        store
            .save_to_path(&path)
            .expect("save private pinned projects");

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
        let loaded = PinnedProjectStore::load_from_path(&path);
        assert_eq!(loaded.list().len(), 1);
        assert_eq!(loaded.list()[0].label, "Vite App");

        let symlink_dest = dir.join("symlink-pinned.json");
        symlink(&sentinel, &symlink_dest).unwrap();
        assert!(store.save_to_path(&symlink_dest).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");

        let _ = fs::remove_dir_all(&dir);
    }
}
