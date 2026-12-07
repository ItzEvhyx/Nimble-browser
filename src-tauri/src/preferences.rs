use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::inspector::{DEFAULT_INSPECTOR_DOCK_WIDTH, clamp_preferred_dock_width};
use crate::navigation::SearchProvider;

const PREFERENCES_VERSION: u32 = 1;

pub const ZOOM_STEPS: &[u32] = &[50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];
pub const DEFAULT_ZOOM_PERCENT: u32 = 100;
pub const MIN_ZOOM_PERCENT: u32 = 50;
pub const MAX_ZOOM_PERCENT: u32 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AppearanceMode {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum StartupPreference {
    #[default]
    RestoreSession,
    NewTab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DownloadBehavior {
    #[default]
    AskWhereToSave,
    AutoSave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ZoomAction {
    In,
    Out,
    Reset,
}

pub fn clamp_zoom(percent: u32) -> u32 {
    percent.clamp(MIN_ZOOM_PERCENT, MAX_ZOOM_PERCENT)
}

pub fn step_zoom(current: u32, action: ZoomAction) -> u32 {
    let current = clamp_zoom(current);
    match action {
        ZoomAction::Reset => DEFAULT_ZOOM_PERCENT,
        ZoomAction::In => ZOOM_STEPS
            .iter()
            .copied()
            .find(|&step| step > current)
            .unwrap_or(MAX_ZOOM_PERCENT),
        ZoomAction::Out => ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&step| step < current)
            .unwrap_or(MIN_ZOOM_PERCENT),
    }
}

pub fn zoom_level_from_percent(percent: u32) -> f64 {
    f64::from(clamp_zoom(percent)) / 100.0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPreferences {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub search_provider: SearchProvider,
    #[serde(default)]
    pub appearance: AppearanceMode,
    #[serde(default)]
    pub startup: StartupPreference,
    #[serde(default)]
    pub download_behavior: DownloadBehavior,
    #[serde(default)]
    pub download_dir: Option<String>,
    #[serde(default)]
    pub vertical_tabs: bool,
    #[serde(default)]
    pub muted_origins: Vec<String>,
    #[serde(default = "default_inspector_dock_width")]
    pub inspector_dock_width: u32,
}

fn default_version() -> u32 {
    PREFERENCES_VERSION
}

fn default_inspector_dock_width() -> u32 {
    DEFAULT_INSPECTOR_DOCK_WIDTH
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            version: PREFERENCES_VERSION,
            search_provider: SearchProvider::default(),
            appearance: AppearanceMode::default(),
            startup: StartupPreference::default(),
            download_behavior: DownloadBehavior::default(),
            download_dir: None,
            vertical_tabs: false,
            muted_origins: Vec::new(),
            inspector_dock_width: DEFAULT_INSPECTOR_DOCK_WIDTH,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPreferencesUpdate {
    pub search_provider: Option<SearchProvider>,
    pub appearance: Option<AppearanceMode>,
    pub startup: Option<StartupPreference>,
    pub download_behavior: Option<DownloadBehavior>,
    /// `Some("")` resets to the default downloads folder; `Some("/path")` sets a custom folder.
    pub download_dir: Option<String>,
}

impl UserPreferences {
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut prefs) = serde_json::from_str::<Self>(&raw) else {
            return Self::default();
        };
        prefs.version = PREFERENCES_VERSION;
        prefs.download_dir = sanitize_download_dir(prefs.download_dir.as_deref());
        prefs
            .muted_origins
            .retain(|origin| crate::tab_layout::site_origin(origin).as_ref() == Some(origin));
        prefs.inspector_dock_width =
            clamp_preferred_dock_width(f64::from(prefs.inspector_dock_width));
        prefs
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("failed to create preferences directory: {err}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|err| format!("failed to serialize preferences: {err}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)
            .map_err(|err| format!("failed to write preferences temp file: {err}"))?;
        fs::rename(&tmp, path)
            .map_err(|err| format!("failed to commit preferences file: {err}"))?;
        Ok(())
    }

    pub fn apply_update(&mut self, update: UserPreferencesUpdate) -> Result<(), String> {
        if let Some(provider) = update.search_provider {
            self.search_provider = provider;
        }
        if let Some(appearance) = update.appearance {
            self.appearance = appearance;
        }
        if let Some(startup) = update.startup {
            self.startup = startup;
        }
        if let Some(behavior) = update.download_behavior {
            self.download_behavior = behavior;
        }
        if let Some(raw_dir) = update.download_dir {
            let trimmed = raw_dir.trim();
            if trimmed.is_empty() {
                self.download_dir = None;
            } else {
                let candidate = PathBuf::from(trimmed);
                if !candidate.is_absolute() {
                    return Err("Download folder must be an absolute path".to_string());
                }
                if !candidate.is_dir() {
                    return Err("Download folder does not exist".to_string());
                }
                self.download_dir = Some(candidate.to_string_lossy().to_string());
            }
        }
        Ok(())
    }

    pub fn resolved_download_dir(&self, fallback: Option<PathBuf>) -> Option<PathBuf> {
        if let Some(ref custom) = self.download_dir {
            let path = PathBuf::from(custom);
            if path.is_dir() {
                return Some(path);
            }
        }
        fallback
    }
}

fn sanitize_download_dir(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    if path.is_absolute() && path.is_dir() {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Resolves a non-colliding file path inside `dir` for automatic downloads (e.g. `report (1).pdf`).
pub fn unique_download_path(dir: &Path, suggested_filename: &str) -> PathBuf {
    let clean_name = Path::new(suggested_filename)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or("download");
    let first = dir.join(clean_name);
    if !first.exists() {
        return first;
    }

    let path = Path::new(clean_name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("download");
    let ext = path.extension().and_then(|e| e.to_str());

    for n in 1..=999 {
        let candidate_name = match ext {
            Some(ext) if !ext.is_empty() => format!("{stem} ({n}).{ext}"),
            _ => format!("{stem} ({n})"),
        };
        let candidate = dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }

    first
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn enforces_zoom_limits_steps_and_reset() {
        assert_eq!(step_zoom(100, ZoomAction::In), 110);
        assert_eq!(step_zoom(110, ZoomAction::In), 125);
        assert_eq!(step_zoom(250, ZoomAction::In), 300);
        assert_eq!(step_zoom(300, ZoomAction::In), 300);
        assert_eq!(step_zoom(500, ZoomAction::In), 300);

        assert_eq!(step_zoom(100, ZoomAction::Out), 90);
        assert_eq!(step_zoom(67, ZoomAction::Out), 50);
        assert_eq!(step_zoom(50, ZoomAction::Out), 50);
        assert_eq!(step_zoom(10, ZoomAction::Out), 50);

        assert_eq!(step_zoom(175, ZoomAction::Reset), 100);
        assert_eq!(step_zoom(50, ZoomAction::Reset), 100);
        assert!((zoom_level_from_percent(125) - 1.25).abs() < f64::EPSILON);
    }

    #[test]
    fn persists_and_updates_preferences_roundtrip() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("nimble-prefs-test-{unique}"));
        let prefs_path = temp_dir.join("preferences.json");
        let custom_dl_dir = temp_dir.join("downloads");
        fs::create_dir_all(&custom_dl_dir).unwrap();

        let mut prefs = UserPreferences::load_from_path(&prefs_path);
        assert_eq!(prefs, UserPreferences::default());

        prefs
            .apply_update(UserPreferencesUpdate {
                search_provider: Some(SearchProvider::Brave),
                appearance: Some(AppearanceMode::Light),
                startup: Some(StartupPreference::NewTab),
                download_behavior: Some(DownloadBehavior::AutoSave),
                download_dir: Some(custom_dl_dir.to_string_lossy().to_string()),
            })
            .expect("valid preferences update");
        prefs.inspector_dock_width = clamp_preferred_dock_width(512.4);
        prefs.save_to_path(&prefs_path).expect("save preferences");

        let reloaded = UserPreferences::load_from_path(&prefs_path);
        assert_eq!(reloaded.search_provider, SearchProvider::Brave);
        assert_eq!(reloaded.appearance, AppearanceMode::Light);
        assert_eq!(reloaded.startup, StartupPreference::NewTab);
        assert_eq!(reloaded.download_behavior, DownloadBehavior::AutoSave);
        assert_eq!(reloaded.inspector_dock_width, 512);
        assert_eq!(
            reloaded.download_dir.as_deref(),
            Some(custom_dl_dir.to_string_lossy().as_ref())
        );

        // Rejects relative or nonexistent custom download folders cleanly.
        assert!(
            prefs
                .apply_update(UserPreferencesUpdate {
                    download_dir: Some("relative/downloads".to_string()),
                    ..Default::default()
                })
                .is_err()
        );

        // Unique auto-save path avoids overwriting existing files.
        let p1 = unique_download_path(&custom_dl_dir, "report.pdf");
        assert_eq!(p1, custom_dl_dir.join("report.pdf"));
        fs::write(&p1, b"pdf").unwrap();
        let p2 = unique_download_path(&custom_dl_dir, "report.pdf");
        assert_eq!(p2, custom_dl_dir.join("report (1).pdf"));

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
