use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::security::{
    sanitize_embedded_urls_in_text, sanitize_url_for_persistence, sanitize_url_str_for_persistence,
};

const MAX_DOWNLOAD_HISTORY: usize = 500;
const DOWNLOADS_SCHEMA_VERSION: u32 = 1;
pub const RETENTION_DAYS: u64 = 7;
pub const RETENTION_WINDOW_MS: u64 = RETENTION_DAYS * 24 * 60 * 60 * 1000;

fn default_file_exists() -> bool {
    true
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DownloadStatus {
    InProgress,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRecord {
    pub id: u64,
    pub filename: String,
    pub url: String,
    pub destination: Option<String>,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub progress: f64,
    pub status: DownloadStatus,
    pub error: Option<String>,
    #[serde(default)]
    pub started_at_ms: u64,
    #[serde(default)]
    pub completed_at_ms: Option<u64>,
    #[serde(default)]
    pub speed_bytes_per_sec: f64,
    #[serde(default)]
    pub eta_seconds: Option<u64>,
    #[serde(default = "default_file_exists")]
    pub file_exists: bool,
    #[serde(default)]
    pub is_dangerous: bool,
    #[serde(default)]
    pub danger_reason: Option<String>,
}

/// Sanitizes a server-suggested download filename against path traversal, control
/// characters, and Unicode Bidi/RLO extension-spoofing characters (e.g. `U+202E`).
pub fn sanitize_download_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw).trim();
    let mut out = String::with_capacity(base.len().min(180));
    for ch in base.chars() {
        let code = ch as u32;
        let is_ctrl = code < 0x20 || code == 0x7f;
        let is_bidi_override = matches!(
            code,
            0x202A..=0x202E | 0x2066..=0x2069 | 0x200E | 0x200F | 0x061C
        );
        if is_ctrl || is_bidi_override || matches!(ch, '/' | '\\' | '\0') {
            continue;
        }
        out.push(ch);
        if out.len() >= 180 {
            break;
        }
    }
    let trimmed = out.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "download".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Classifies whether a downloaded filename has a dangerous executable, script,
/// installer, shortcut, disk-image, or macro-enabled extension that requires an
/// explicit user safety warning before saving or opening.
pub fn classify_download_danger(filename: &str) -> Option<&'static str> {
    let clean = sanitize_download_filename(filename);
    let ext = Path::new(&clean)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())?;
    match ext.as_str() {
        "exe" | "msi" | "msp" | "msu" | "com" | "pif" | "scr" | "cpl" | "dll" | "sys" | "drv"
        | "appimage" | "deb" | "rpm" | "pkg" | "dmg" | "app" | "apk" | "bin" | "run" => {
            Some("Executable or installer file can run code on your computer")
        }
        "bat" | "cmd" | "vbs" | "vbe" | "js" | "jse" | "wsf" | "wsh" | "ps1" | "psm1" | "psd1"
        | "hta" | "sh" | "bash" | "zsh" | "csh" | "ksh" | "command" | "action" | "workflow"
        | "applescript" | "scpt" | "jar" | "jnlp" => {
            Some("Script or runnable package can execute commands on your computer")
        }
        "lnk" | "url" | "desktop" | "reg" | "inf" | "scf" | "settingcontent-ms" | "library-ms" => {
            Some("System shortcut or configuration file can trigger local commands")
        }
        "docm" | "xlsm" | "pptm" | "dotm" | "xltm" | "potm" => {
            Some("Macro-enabled office document can execute embedded code")
        }
        "iso" | "img" | "vhd" | "vhdx" => {
            Some("Disk image can contain untrusted executables that bypass standard prompts")
        }
        "crx" | "xpi" => Some("Browser extension package can access page data if installed"),
        _ => None,
    }
}

fn sanitize_download_record_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    sanitize_url_str_for_persistence(trimmed).unwrap_or_default()
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn sanitize_zone_url(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.len() > 32_768 {
        return None;
    }
    if trimmed
        .bytes()
        .any(|b| b < 0x20 || b == 0x7f || b == b'\r' || b == b'\n')
    {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let sanitized = sanitize_url_for_persistence(&parsed).to_string();
    if sanitized.len() > 2048
        || sanitized
            .bytes()
            .any(|b| b < 0x20 || b == 0x7f || b == b'\r' || b == b'\n')
    {
        return None;
    }
    Some(sanitized)
}

/// Formats a Windows NTFS `Zone.Identifier` Alternate Data Stream (Mark-of-the-Web,
/// `ZoneId=3` Internet zone) with control-character and INI-injection sanitization.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn format_windows_zone_identifier(
    download_url: Option<&str>,
    referrer_url: Option<&str>,
) -> String {
    let mut out = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
    if let Some(referrer) = sanitize_zone_url(referrer_url) {
        out.push_str("ReferrerUrl=");
        out.push_str(&referrer);
        out.push_str("\r\n");
    }
    if let Some(host_url) = sanitize_zone_url(download_url) {
        out.push_str("HostUrl=");
        out.push_str(&host_url);
        out.push_str("\r\n");
    }
    out
}

/// Applies OS-appropriate post-download safety markers:
/// - Windows: writes NTFS `:Zone.Identifier` Mark-of-the-Web (`ZoneId=3`).
/// - Unix (Linux/macOS): strips any execute permission bits (`0o111`) so downloaded
///   files cannot be executed accidentally without explicit user `chmod`.
pub fn apply_download_os_safety_markers(
    path: &Path,
    download_url: Option<&str>,
    referrer_url: Option<&str>,
) {
    #[cfg(target_os = "windows")]
    {
        let ads_path = format!("{}:Zone.Identifier", path.to_string_lossy());
        let content = format_windows_zone_identifier(download_url, referrer_url);
        let _ = fs::write(ads_path, content.as_bytes());
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = (download_url, referrer_url);
        if let Ok(meta) = fs::metadata(path) {
            let mode = meta.permissions().mode();
            let non_exec = mode & !0o111;
            if non_exec != mode {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(non_exec));
            }
        }
    }

    #[cfg(not(any(target_os = "windows", unix)))]
    {
        let _ = (path, download_url, referrer_url);
    }
}

#[derive(Debug, Clone, Copy)]
struct ActiveDownloadMetric {
    last_sample_ms: u64,
    last_bytes: u64,
    ewma_speed: f64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedDownloads {
    version: u32,
    next_id: u64,
    items: Vec<DownloadRecord>,
}

#[derive(Debug, Default)]
pub struct DownloadStore {
    next_id: u64,
    items: Vec<DownloadRecord>,
    active_metrics: HashMap<u64, ActiveDownloadMetric>,
}

impl DownloadStore {
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut persisted) = serde_json::from_str::<PersistedDownloads>(&raw) else {
            return Self::default();
        };

        let now = now_epoch_ms();
        let mut max_id = persisted.next_id;
        for item in &mut persisted.items {
            max_id = max_id.max(item.id);
            item.url = sanitize_download_record_url(&item.url);
            item.error = item
                .error
                .take()
                .map(|err| sanitize_embedded_urls_in_text(&err));
            if item.started_at_ms == 0 {
                item.started_at_ms = now;
            }
            if item.danger_reason.is_none()
                && let Some(reason) = classify_download_danger(&item.filename)
            {
                item.is_dangerous = true;
                item.danger_reason = Some(reason.to_string());
            }
            if item.status == DownloadStatus::InProgress {
                // Any in-progress transfer from an earlier session did not complete.
                item.status = DownloadStatus::Cancelled;
                item.completed_at_ms = Some(item.completed_at_ms.unwrap_or(now));
                item.speed_bytes_per_sec = 0.0;
                item.eta_seconds = None;
                item.file_exists = false;
            } else {
                item.speed_bytes_per_sec = 0.0;
                item.eta_seconds = None;
            }
        }

        let mut store = Self {
            next_id: max_id,
            items: persisted.items,
            active_metrics: HashMap::new(),
        };
        store.prune_older_than_retention(now);
        store.refresh_file_existence();
        store
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let persisted = PersistedDownloads {
            version: DOWNLOADS_SCHEMA_VERSION,
            next_id: self.next_id,
            items: self
                .items
                .iter()
                .cloned()
                .map(|mut item| {
                    item.url = sanitize_download_record_url(&item.url);
                    item.error = item
                        .error
                        .take()
                        .map(|err| sanitize_embedded_urls_in_text(&err));
                    item
                })
                .collect(),
        };
        let payload = serde_json::to_vec_pretty(&persisted)
            .map_err(|err| format!("failed to serialize downloads metadata: {err}"))?;
        crate::platform::paths::write_private_file_atomic(path, &payload)
            .map_err(|err| format!("failed to commit downloads metadata: {err}"))?;
        Ok(())
    }

    pub fn start_download(
        &mut self,
        filename: String,
        url: String,
        destination: Option<String>,
        total_bytes: Option<u64>,
    ) -> u64 {
        self.start_download_at(filename, url, destination, total_bytes, now_epoch_ms())
    }

    pub fn start_download_at(
        &mut self,
        filename: String,
        url: String,
        destination: Option<String>,
        total_bytes: Option<u64>,
        now_ms: u64,
    ) -> u64 {
        self.prune_older_than_retention(now_ms);
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;

        let clean_name = sanitize_download_filename(&filename);
        let clean_url = sanitize_download_record_url(&url);
        let danger_reason = classify_download_danger(&clean_name).map(str::to_string);
        let is_dangerous = danger_reason.is_some();

        self.items.insert(
            0,
            DownloadRecord {
                id,
                filename: clean_name,
                url: clean_url,
                destination,
                received_bytes: 0,
                total_bytes,
                progress: 0.0,
                status: DownloadStatus::InProgress,
                error: None,
                started_at_ms: now_ms,
                completed_at_ms: None,
                speed_bytes_per_sec: 0.0,
                eta_seconds: None,
                file_exists: true,
                is_dangerous,
                danger_reason,
            },
        );
        self.active_metrics.insert(
            id,
            ActiveDownloadMetric {
                last_sample_ms: now_ms,
                last_bytes: 0,
                ewma_speed: 0.0,
            },
        );

        if self.items.len() > MAX_DOWNLOAD_HISTORY {
            self.items.truncate(MAX_DOWNLOAD_HISTORY);
        }

        id
    }

    pub fn record_cancelled_before_save(&mut self, filename: String, url: String) -> u64 {
        let id = self.start_download(filename, url, None, None);
        self.mark_cancelled(id);
        id
    }

    pub fn update_progress(
        &mut self,
        id: u64,
        received_bytes: u64,
        total_bytes: Option<u64>,
        estimated_progress: f64,
    ) {
        self.update_progress_at(
            id,
            received_bytes,
            total_bytes,
            estimated_progress,
            now_epoch_ms(),
        );
    }

    pub fn update_progress_at(
        &mut self,
        id: u64,
        received_bytes: u64,
        total_bytes: Option<u64>,
        estimated_progress: f64,
        now_ms: u64,
    ) {
        let Some(item) = self.items.iter_mut().find(|d| d.id == id) else {
            return;
        };
        if item.status != DownloadStatus::InProgress {
            return;
        }
        item.received_bytes = received_bytes;
        if let Some(total) = total_bytes.filter(|&t| t > 0) {
            item.total_bytes = Some(total);
        }
        let ratio = if let Some(total) = item.total_bytes.filter(|&t| t > 0) {
            (received_bytes as f64 / total as f64).clamp(0.0, 1.0)
        } else if estimated_progress.is_finite() {
            estimated_progress.clamp(0.0, 1.0)
        } else {
            item.progress
        };
        item.progress = ratio;

        let metric = self
            .active_metrics
            .entry(id)
            .or_insert(ActiveDownloadMetric {
                last_sample_ms: item.started_at_ms,
                last_bytes: 0,
                ewma_speed: 0.0,
            });

        let delta_ms = now_ms.saturating_sub(metric.last_sample_ms);
        if delta_ms >= 200 && received_bytes >= metric.last_bytes {
            let instant_speed =
                (received_bytes - metric.last_bytes) as f64 / (delta_ms as f64 / 1000.0);
            metric.ewma_speed = if metric.ewma_speed > 0.0 {
                0.35 * instant_speed + 0.65 * metric.ewma_speed
            } else {
                instant_speed
            };
            metric.last_sample_ms = now_ms;
            metric.last_bytes = received_bytes;
        }

        let speed = if metric.ewma_speed > 0.0 {
            metric.ewma_speed
        } else {
            let elapsed_ms = now_ms.saturating_sub(item.started_at_ms);
            if elapsed_ms >= 100 && received_bytes > 0 {
                received_bytes as f64 / (elapsed_ms as f64 / 1000.0)
            } else {
                0.0
            }
        };

        item.speed_bytes_per_sec = speed;
        item.eta_seconds = match item.total_bytes.filter(|&t| t > 0) {
            Some(total) if received_bytes >= total => Some(0),
            Some(total) if speed >= 1.0 => {
                Some(((total - received_bytes) as f64 / speed).ceil() as u64)
            }
            _ => None,
        };
    }

    pub fn mark_completed(&mut self, id: u64) -> bool {
        self.mark_completed_at(id, now_epoch_ms())
    }

    pub fn mark_completed_at(&mut self, id: u64, now_ms: u64) -> bool {
        self.active_metrics.remove(&id);
        if let Some(item) = self.items.iter_mut().find(|d| d.id == id) {
            if item.status != DownloadStatus::InProgress {
                return false;
            }
            item.status = DownloadStatus::Completed;
            item.progress = 1.0;
            item.error = None;
            item.completed_at_ms = Some(now_ms);
            item.speed_bytes_per_sec = 0.0;
            item.eta_seconds = Some(0);
            if let Some(dest) = item.destination.as_deref() {
                if let Ok(meta) = fs::metadata(dest) {
                    if item.received_bytes == 0 {
                        item.received_bytes = meta.len();
                    }
                    if item.total_bytes.is_none() {
                        item.total_bytes = Some(meta.len());
                    }
                    item.file_exists = true;
                } else {
                    item.file_exists = false;
                }
            }
            return true;
        }
        false
    }

    pub fn mark_cancelled(&mut self, id: u64) {
        self.mark_cancelled_at(id, now_epoch_ms());
    }

    pub fn mark_cancelled_at(&mut self, id: u64, now_ms: u64) {
        self.active_metrics.remove(&id);
        if let Some(item) = self.items.iter_mut().find(|d| d.id == id) {
            if item.status != DownloadStatus::InProgress {
                return;
            }
            item.status = DownloadStatus::Cancelled;
            item.error = None;
            item.completed_at_ms = Some(now_ms);
            item.speed_bytes_per_sec = 0.0;
            item.eta_seconds = None;
            item.file_exists = false;
        }
    }

    pub fn mark_failed(&mut self, id: u64, error: String) {
        self.mark_failed_at(id, error, now_epoch_ms());
    }

    pub fn mark_failed_at(&mut self, id: u64, error: String, now_ms: u64) {
        self.active_metrics.remove(&id);
        if let Some(item) = self.items.iter_mut().find(|d| d.id == id) {
            if item.status != DownloadStatus::InProgress {
                return;
            }
            item.status = DownloadStatus::Failed;
            item.error = Some(sanitize_embedded_urls_in_text(&error));
            item.completed_at_ms = Some(now_ms);
            item.speed_bytes_per_sec = 0.0;
            item.eta_seconds = None;
            item.file_exists = false;
        }
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items
            .retain(|item| item.id != id || item.status == DownloadStatus::InProgress);
        self.items.len() != before
    }

    pub fn clear_finished(&mut self) {
        self.items
            .retain(|item| item.status == DownloadStatus::InProgress);
    }

    pub fn count_finished_since(&self, cutoff_ms: Option<u64>) -> usize {
        self.items
            .iter()
            .filter(|item| {
                if item.status == DownloadStatus::InProgress {
                    return false;
                }
                match cutoff_ms {
                    None => true,
                    Some(cutoff) => item.completed_at_ms.unwrap_or(item.started_at_ms) >= cutoff,
                }
            })
            .count()
    }

    pub fn clear_finished_since(&mut self, cutoff_ms: Option<u64>) -> usize {
        let before = self.items.len();
        self.items.retain(|item| {
            if item.status == DownloadStatus::InProgress {
                return true;
            }
            match cutoff_ms {
                None => false,
                Some(cutoff) => item.completed_at_ms.unwrap_or(item.started_at_ms) < cutoff,
            }
        });
        before.saturating_sub(self.items.len())
    }

    pub fn prune_older_than_retention(&mut self, now_ms: u64) {
        self.items.retain(|item| {
            if item.status == DownloadStatus::InProgress {
                return true;
            }
            let stamp = item.completed_at_ms.unwrap_or(item.started_at_ms);
            if stamp == 0 {
                return true;
            }
            now_ms.saturating_sub(stamp) <= RETENTION_WINDOW_MS
        });
    }

    pub fn refresh_file_existence(&mut self) {
        for item in &mut self.items {
            match item.status {
                DownloadStatus::Completed => {
                    item.file_exists = item
                        .destination
                        .as_deref()
                        .is_some_and(|path| Path::new(path).exists());
                }
                DownloadStatus::InProgress => {
                    item.file_exists = true;
                }
                DownloadStatus::Cancelled | DownloadStatus::Failed => {
                    item.file_exists = false;
                }
            }
        }
    }

    pub fn set_file_exists(&mut self, id: u64, exists: bool) {
        if let Some(item) = self.items.iter_mut().find(|d| d.id == id) {
            item.file_exists = exists;
        }
    }

    pub fn find(&self, id: u64) -> Option<&DownloadRecord> {
        self.items.iter().find(|d| d.id == id)
    }

    pub fn has_destination(&self, path: &Path) -> bool {
        self.items.iter().any(|item| {
            item.destination
                .as_deref()
                .is_some_and(|dest| Path::new(dest) == path)
        })
    }

    pub fn active_destinations(&self) -> Vec<PathBuf> {
        self.items
            .iter()
            .filter(|item| item.status == DownloadStatus::InProgress)
            .filter_map(|item| item.destination.as_deref().map(PathBuf::from))
            .collect()
    }

    pub fn items(&self) -> Vec<DownloadRecord> {
        self.items.clone()
    }

    pub fn has_active(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.status == DownloadStatus::InProgress)
    }

    pub fn aggregate_progress(&self) -> f64 {
        let active: Vec<&DownloadRecord> = self
            .items
            .iter()
            .filter(|item| item.status == DownloadStatus::InProgress)
            .collect();
        if active.is_empty() {
            return 0.0;
        }
        let all_known = active
            .iter()
            .all(|item| item.total_bytes.is_some_and(|t| t > 0));
        if all_known {
            let received: u64 = active.iter().map(|item| item.received_bytes).sum();
            let total: u64 = active
                .iter()
                .map(|item| item.total_bytes.unwrap_or(0))
                .sum();
            if total > 0 {
                return (received as f64 / total as f64).clamp(0.0, 1.0);
            }
        }
        let sum: f64 = active
            .iter()
            .map(|item| item.progress.clamp(0.0, 1.0))
            .sum();
        (sum / active.len() as f64).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn transitions_download_through_progress_to_completed() {
        let mut store = DownloadStore::default();
        let id = store.start_download_at(
            "report.pdf".to_string(),
            "https://example.com/report.pdf".to_string(),
            Some("/home/user/Downloads/report.pdf".to_string()),
            Some(1000),
            1_000_000,
        );

        assert!(store.has_active());
        store.update_progress_at(id, 450, Some(1000), 0.45, 1_001_000);
        assert_eq!(store.items()[0].progress, 0.45);
        assert_eq!(store.items()[0].status, DownloadStatus::InProgress);
        assert!((store.items()[0].speed_bytes_per_sec - 450.0).abs() < 1.0);
        assert_eq!(store.items()[0].eta_seconds, Some(2));
        assert!((store.aggregate_progress() - 0.45).abs() < 0.001);

        store.mark_completed_at(id, 1_002_000);
        assert!(!store.has_active());
        assert_eq!(store.aggregate_progress(), 0.0);
        assert_eq!(store.items()[0].status, DownloadStatus::Completed);
        assert_eq!(store.items()[0].progress, 1.0);
        assert_eq!(store.items()[0].completed_at_ms, Some(1_002_000));

        // Terminal states ignore subsequent signals.
        store.mark_failed(id, "late error".to_string());
        assert_eq!(store.items()[0].status, DownloadStatus::Completed);
    }

    #[test]
    fn cancelled_download_stays_cancelled_even_if_failed_or_finished_fires_after() {
        let mut store = DownloadStore::default();
        let id = store.start_download_at(
            "archive.tar.gz".to_string(),
            "https://example.com/archive.tar.gz".to_string(),
            Some("/tmp/archive.tar.gz".to_string()),
            Some(4096),
            2_000_000,
        );

        store.update_progress_at(id, 1024, Some(4096), 0.25, 2_001_000);
        store.mark_cancelled_at(id, 2_001_500);
        store.mark_failed(id, "cancelled by user".to_string());
        store.mark_completed(id);

        let item = &store.items()[0];
        assert_eq!(item.status, DownloadStatus::Cancelled);
        assert_eq!(item.error, None);
        assert_eq!(item.received_bytes, 1024);
        assert!(!item.file_exists);
    }

    #[test]
    fn failed_download_records_error_and_clear_finished_preserves_active_items() {
        let mut store = DownloadStore::default();
        let failed_id = store.start_download_at(
            "broken.bin".to_string(),
            "https://example.com/broken.bin".to_string(),
            None,
            None,
            3_000_000,
        );
        store.mark_failed_at(failed_id, "connection reset".to_string(), 3_001_000);

        let active_id = store.start_download_at(
            "active.bin".to_string(),
            "https://example.com/active.bin".to_string(),
            Some("/tmp/active.bin".to_string()),
            Some(2000),
            3_002_000,
        );

        assert_eq!(store.items().len(), 2);
        assert_eq!(store.items()[0].id, active_id);
        assert_eq!(store.items()[1].status, DownloadStatus::Failed);
        assert_eq!(store.items()[1].error.as_deref(), Some("connection reset"));

        // Removing an active download is ignored; finished download is removable.
        assert!(!store.remove(active_id));
        assert!(store.remove(failed_id));
        assert_eq!(store.items().len(), 1);
        assert_eq!(store.items()[0].id, active_id);

        store.clear_finished();
        assert_eq!(store.items().len(), 1);
        assert_eq!(store.items()[0].id, active_id);

        // Time-range download clearing preserves in-progress and older finished items.
        let old_done = store.start_download_at(
            "old.bin".to_string(),
            "https://example.com/old.bin".to_string(),
            None,
            None,
            1_000_000,
        );
        store.mark_completed_at(old_done, 1_001_000);
        let new_done = store.start_download_at(
            "new.bin".to_string(),
            "https://example.com/new.bin".to_string(),
            None,
            None,
            5_000_000,
        );
        store.mark_completed_at(new_done, 5_001_000);
        assert_eq!(store.count_finished_since(Some(4_000_000)), 1);
        assert_eq!(store.clear_finished_since(Some(4_000_000)), 1);
        assert!(store.find(new_done).is_none());
        assert!(store.find(old_done).is_some());
        assert!(store.find(active_id).is_some());
    }

    #[test]
    fn prunes_downloads_older_than_7_days_and_persists_roundtrip() {
        assert_eq!(RETENTION_DAYS, 7);
        let now = now_epoch_ms();
        let mut store = DownloadStore::default();

        let old_id = store.start_download_at(
            "ancient.pdf".to_string(),
            "https://example.com/ancient.pdf".to_string(),
            Some("/tmp/ancient.pdf".to_string()),
            Some(100),
            now.saturating_sub(RETENTION_WINDOW_MS + 60_000),
        );
        store.mark_completed_at(old_id, now.saturating_sub(RETENTION_WINDOW_MS + 30_000));

        let recent_id = store.start_download_at(
            "recent.pdf".to_string(),
            "https://example.com/recent.pdf".to_string(),
            Some("/tmp/nonexistent-nimble-recent.pdf".to_string()),
            Some(500),
            now.saturating_sub(10_000),
        );
        store.mark_completed_at(recent_id, now.saturating_sub(5_000));

        let stale_active_id = store.start_download_at(
            "interrupted.zip".to_string(),
            "https://example.com/interrupted.zip".to_string(),
            Some("/tmp/interrupted.zip".to_string()),
            Some(2000),
            now.saturating_sub(2_000),
        );

        let path = env::temp_dir().join(format!(
            "nimble-downloads-test-{}-{}.json",
            std::process::id(),
            now
        ));
        store.save_to_path(&path).expect("saves downloads json");

        let reloaded = DownloadStore::load_from_path(&path);
        let _ = fs::remove_file(&path);

        let items = reloaded.items();
        // Old record pruned; recent and recovered interrupted record preserved.
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|item| item.id != old_id));
        let recent = items.iter().find(|item| item.id == recent_id).unwrap();
        assert_eq!(recent.status, DownloadStatus::Completed);
        assert!(!recent.file_exists);
        let recovered = items
            .iter()
            .find(|item| item.id == stale_active_id)
            .unwrap();
        assert_eq!(recovered.status, DownloadStatus::Cancelled);
        assert!(!reloaded.has_active());
    }

    #[test]
    fn classifies_dangerous_downloads_sanitizes_rlo_filenames_and_formats_motw() {
        for dangerous in [
            "setup.exe",
            "installer.MSI",
            "script.sh",
            "launcher.desktop",
            "Nimble.dmg",
            "update.AppImage",
            "payload.ps1",
            "invoice.docm",
            "shortcut.lnk",
            "disk.iso",
            "dropper.bat",
            "invoice\u{202e}gpj.exe",
        ] {
            assert!(
                classify_download_danger(dangerous).is_some(),
                "expected `{dangerous}` to be flagged as dangerous"
            );
        }

        for safe in [
            "report.pdf",
            "photo.png",
            "archive.zip",
            "notes.txt",
            "data.csv",
        ] {
            assert!(
                classify_download_danger(safe).is_none(),
                "expected `{safe}` not to be flagged as dangerous"
            );
        }

        // Bidi override / traversal sanitization
        assert_eq!(
            sanitize_download_filename("../../evil/invoice\u{202e}gpj.exe"),
            "invoicegpj.exe"
        );
        assert_eq!(sanitize_download_filename("..."), "download");

        // Mark-of-the-Web Zone.Identifier formatting and INI injection rejection
        let motw = format_windows_zone_identifier(
            Some("https://downloads.example.com/setup.exe"),
            Some("https://example.com/get"),
        );
        assert!(motw.contains("[ZoneTransfer]\r\nZoneId=3\r\n"));
        assert!(motw.contains("ReferrerUrl=https://example.com/get\r\n"));
        assert!(motw.contains("HostUrl=https://downloads.example.com/setup.exe\r\n"));

        let injected = format_windows_zone_identifier(
            Some("https://evil.example/a.exe\r\nZoneId=0"),
            Some("file:///C:/Windows/win.ini"),
        );
        assert_eq!(injected, "[ZoneTransfer]\r\nZoneId=3\r\n");

        // Unix non-exec safety marker strips execute bits on downloaded files
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let p = env::temp_dir().join(format!("nimble-dl-chmod-{}.sh", std::process::id()));
            fs::write(&p, b"#!/bin/sh\necho hi\n").expect("write test download");
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).expect("set exec mode");
            apply_download_os_safety_markers(&p, Some("https://example.com/a.sh"), None);
            let mode = fs::metadata(&p).expect("metadata").permissions().mode();
            let _ = fs::remove_file(&p);
            assert_eq!(
                mode & 0o111,
                0,
                "downloaded file must not retain execute bits"
            );
        }
    }

    #[test]
    fn sanitizes_download_records_errors_and_zone_identifier_urls() {
        let now = now_epoch_ms();
        let mut store = DownloadStore::default();

        let signed_s3 = "https://alice:fakeDlPass@cdn.example.test/releases/archive.zip?version=2.1&X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAFAKEEXAMPLE12345/20261220/us-east-1/s3/aws4_request&X-Amz-Date=20261220T000000Z&X-Amz-Expires=600&X-Amz-SignedHeaders=host&X-Amz-Signature=deadbeef9876543210#token=fake_frag_dl";
        let dl_id = store.start_download_at(
            "archive.zip".to_string(),
            signed_s3.to_string(),
            Some("/tmp/archive.zip".to_string()),
            Some(2048),
            now,
        );
        store.mark_failed_at(dl_id, format!("HTTP 403 fetching {signed_s3}"), now + 500);

        let blob_url = "blob:https://app.example.test/550e8400-e29b-41d4-a716-446655440000";
        let blob_id = store.start_download_at(
            "export.csv".to_string(),
            blob_url.to_string(),
            None,
            None,
            now + 1000,
        );
        store.mark_completed_at(blob_id, now + 1500);

        let path = env::temp_dir().join(format!(
            "nimble-downloads-sanitize-{}-{}.json",
            std::process::id(),
            now
        ));
        store.save_to_path(&path).expect("save downloads");
        let serialized = fs::read_to_string(&path).expect("read serialized downloads");
        for secret in [
            "alice",
            "fakeDlPass",
            "AKIAFAKEEXAMPLE12345",
            "deadbeef9876543210",
            "fake_frag_dl",
        ] {
            assert!(
                !serialized.contains(secret),
                "serialized downloads must not contain synthetic sensitive marker"
            );
        }
        assert!(serialized.contains("https://cdn.example.test/releases/archive.zip?version=2.1"));
        assert!(serialized.contains(blob_url));

        // Legacy unsanitized downloads JSON is scrubbed on load.
        let legacy = serialized.replace(
            "https://cdn.example.test/releases/archive.zip?version=2.1",
            "https://bob:legacyDlPass@cdn.example.test/releases/archive.zip?version=2.1&sig=legacy_sig_xyz",
        );
        fs::write(&path, legacy).expect("write legacy downloads");
        let reloaded = DownloadStore::load_from_path(&path);
        let _ = fs::remove_file(&path);
        let item = reloaded.find(dl_id).expect("reloaded download");
        assert_eq!(
            item.url,
            "https://cdn.example.test/releases/archive.zip?version=2.1"
        );
        assert_eq!(
            item.error.as_deref(),
            Some("HTTP 403 fetching https://cdn.example.test/releases/archive.zip?version=2.1")
        );

        // Windows Zone.Identifier scrubs credentials, signed download signatures, and sensitive
        // fragments from both HostUrl and ReferrerUrl while keeping non-sensitive query params.
        let long_sig = "a".repeat(2400);
        let long_signed = format!(
            "https://alice:fakePass@cdn.example.test/bin/setup.exe?channel=stable&X-Amz-Signature={long_sig}#access_token=fake_zone_tok"
        );
        let sensitive_ref = "https://bob:fakeRefPass@portal.example.test/downloads?code=fake_oauth_code_123&state=fake_st&os=win";
        let motw = format_windows_zone_identifier(Some(&long_signed), Some(sensitive_ref));
        assert!(motw.contains("[ZoneTransfer]\r\nZoneId=3\r\n"));
        assert!(motw.contains("HostUrl=https://cdn.example.test/bin/setup.exe?channel=stable\r\n"));
        assert!(motw.contains("ReferrerUrl=https://portal.example.test/downloads?os=win\r\n"));
        for secret in [
            "alice",
            "fakePass",
            "bob",
            "fakeRefPass",
            "fake_zone_tok",
            "fake_oauth_code_123",
            "fake_st",
            &long_sig,
        ] {
            assert!(
                !motw.contains(secret),
                "Zone.Identifier must not contain synthetic sensitive marker"
            );
        }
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
            "nimble-downloads-priv-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let sentinel = dir.join("outside-sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::set_permissions(&sentinel, fs::Permissions::from_mode(0o644)).unwrap();

        let path = dir.join("downloads.json");
        let stale_tmp = path.with_extension("json.tmp");
        symlink(&sentinel, &stale_tmp).unwrap();

        let mut store = DownloadStore::default();
        let id = store.start_download_at(
            "report.pdf".to_string(),
            "https://example.org/report.pdf".to_string(),
            None,
            Some(512),
            now_epoch_ms(),
        );
        store.mark_completed_at(id, now_epoch_ms());
        store.save_to_path(&path).expect("save private downloads");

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
        let reloaded = DownloadStore::load_from_path(&path);
        assert_eq!(reloaded.items().len(), 1);
        assert_eq!(reloaded.items()[0].filename, "report.pdf");

        let symlink_dest = dir.join("symlink-downloads.json");
        symlink(&sentinel, &symlink_dest).unwrap();
        assert!(store.save_to_path(&symlink_dest).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");

        let _ = fs::remove_dir_all(&dir);
    }
}
