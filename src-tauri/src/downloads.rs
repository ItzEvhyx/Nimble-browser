use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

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
            if item.started_at_ms == 0 {
                item.started_at_ms = now;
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
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("failed to create downloads metadata dir: {err}"))?;
        }
        let persisted = PersistedDownloads {
            version: DOWNLOADS_SCHEMA_VERSION,
            next_id: self.next_id,
            items: self.items.clone(),
        };
        let payload = serde_json::to_vec_pretty(&persisted)
            .map_err(|err| format!("failed to serialize downloads metadata: {err}"))?;
        let tmp_path = path.with_extension("json.tmp");
        fs::write(&tmp_path, payload)
            .map_err(|err| format!("failed to write temp downloads metadata: {err}"))?;
        fs::rename(&tmp_path, path)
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

        let clean_name = if filename.trim().is_empty() {
            "download".to_string()
        } else {
            filename
        };

        self.items.insert(
            0,
            DownloadRecord {
                id,
                filename: clean_name,
                url,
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
            item.error = Some(error);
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
}
