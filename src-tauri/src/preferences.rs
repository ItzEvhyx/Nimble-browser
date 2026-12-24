use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::inspector::{DEFAULT_INSPECTOR_DOCK_WIDTH, clamp_preferred_dock_width};
use crate::navigation::SearchProvider;
use crate::security::sanitize_url_for_persistence;

const PREFERENCES_VERSION: u32 = 1;
const TRANSLATE_ENDPOINT_SECRET_ERR: &str =
    "Translation endpoint URL cannot include embedded credentials or token parameters.";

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
pub enum GlassStyle {
    FrostedGlass,
    #[default]
    LiquidGlass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserLayout {
    #[default]
    NimbleFloating,
    Compact,
    Utility,
    Workspace,
    Centered,
    Classic,
}

impl BrowserLayout {
    pub const ALL: [Self; 6] = [
        Self::NimbleFloating,
        Self::Compact,
        Self::Utility,
        Self::Workspace,
        Self::Centered,
        Self::Classic,
    ];

    pub fn parse_strict(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "nimble-floating" => Ok(Self::NimbleFloating),
            "compact" => Ok(Self::Compact),
            "utility" => Ok(Self::Utility),
            "workspace" => Ok(Self::Workspace),
            "centered" => Ok(Self::Centered),
            "classic" => Ok(Self::Classic),
            other => Err(format!("Unsupported browser layout `{other}`")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::NimbleFloating => "nimble-floating",
            Self::Compact => "compact",
            Self::Utility => "utility",
            Self::Workspace => "workspace",
            Self::Centered => "centered",
            Self::Classic => "classic",
        }
    }

    pub fn is_docked(self) -> bool {
        !matches!(self, Self::NimbleFloating)
    }
}

fn deserialize_browser_layout_lossy<'de, D>(deserializer: D) -> Result<BrowserLayout, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = serde_json::Value::deserialize(deserializer)?;
    Ok(raw
        .as_str()
        .and_then(|s| BrowserLayout::parse_strict(s).ok())
        .unwrap_or_default())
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

pub const DEFAULT_TAB_SLEEP_MINUTES: u32 = 120;
pub const DEFAULT_FONT_SIZE: u32 = 16;
pub const MIN_FONT_SIZE_LIMIT: u32 = 24;
pub const DEFAULT_GLASS_GRADIENT_CONTRAST: u32 = 100;
pub const MAX_GLASS_GRADIENT_CONTRAST: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPreferences {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub search_provider: SearchProvider,
    #[serde(default)]
    pub appearance: AppearanceMode,
    #[serde(default, deserialize_with = "deserialize_browser_layout_lossy")]
    pub browser_layout: BrowserLayout,
    #[serde(default = "default_ui_scale_percent")]
    pub ui_scale_percent: u32,
    #[serde(default)]
    pub startup: StartupPreference,
    #[serde(default)]
    pub download_behavior: DownloadBehavior,
    #[serde(default)]
    pub download_dir: Option<String>,
    #[serde(default)]
    pub vertical_tabs: bool,
    #[serde(default)]
    pub collapsed_vertical_tabs: bool,
    #[serde(default)]
    pub glass_style: GlassStyle,
    #[serde(default = "default_glass_gradient_contrast")]
    pub glass_gradient_contrast: u32,
    #[serde(default)]
    pub prefer_dark_sites: bool,
    #[serde(default)]
    pub muted_origins: Vec<String>,
    #[serde(default = "default_inspector_dock_width")]
    pub inspector_dock_width: u32,
    #[serde(default = "default_tab_sleep_minutes")]
    pub tab_sleep_minutes: u32,
    #[serde(default)]
    pub sleep_exclusions: Vec<String>,
    #[serde(default)]
    pub default_font_family: String,
    #[serde(default = "default_font_size")]
    pub default_font_size: u32,
    #[serde(default)]
    pub minimum_font_size: u32,
    #[serde(default)]
    pub caret_browsing: bool,
    #[serde(default = "default_true")]
    pub spellcheck_enabled: bool,
    #[serde(default = "default_spellcheck_languages")]
    pub spellcheck_languages: Vec<String>,
    #[serde(default = "default_translate_language")]
    pub translate_language: String,
    #[serde(default)]
    pub translate_endpoint: String,
    #[serde(default)]
    pub custom_shortcuts: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    pub confirm_close_multiple_tabs: bool,
    #[serde(default = "default_true")]
    pub tab_hover_previews: bool,
    #[serde(default = "default_true")]
    pub tab_hover_preview_memory: bool,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub setup_guide_seen: bool,
    #[serde(default)]
    pub default_browser_prompt_dismissed: bool,
}

pub const UI_SCALE_PERCENTAGES: &[u32] = &[90, 100, 110, 125, 140, 150];

fn default_ui_scale_percent() -> u32 {
    100
}

fn normalize_ui_scale_percent(percent: u32) -> u32 {
    UI_SCALE_PERCENTAGES
        .iter()
        .copied()
        .min_by_key(|value| value.abs_diff(percent))
        .unwrap_or(100)
}

fn default_version() -> u32 {
    PREFERENCES_VERSION
}

fn default_inspector_dock_width() -> u32 {
    DEFAULT_INSPECTOR_DOCK_WIDTH
}

fn default_tab_sleep_minutes() -> u32 {
    DEFAULT_TAB_SLEEP_MINUTES
}

fn default_font_size() -> u32 {
    DEFAULT_FONT_SIZE
}

fn default_glass_gradient_contrast() -> u32 {
    DEFAULT_GLASS_GRADIENT_CONTRAST
}

fn default_true() -> bool {
    true
}

fn default_spellcheck_languages() -> Vec<String> {
    vec!["en_US".to_string()]
}

fn default_translate_language() -> String {
    "en".to_string()
}

pub fn translate_language_label(code: &str) -> &'static str {
    match code {
        "en" => "English",
        "tl" => "Filipino (Tagalog)",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "pt" => "Portuguese",
        "ja" => "Japanese",
        "ko" => "Korean",
        "zh-CN" | "zh" => "Chinese",
        "it" => "Italian",
        "ru" => "Russian",
        "ar" => "Arabic",
        "hi" => "Hindi",
        "vi" => "Vietnamese",
        "id" => "Indonesian",
        "th" => "Thai",
        _ => "preferred language",
    }
}

pub fn sanitize_translate_language(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(12)
        .collect();
    if cleaned.is_empty() {
        default_translate_language()
    } else {
        cleaned
    }
}

pub fn default_browser_shortcut(action: &str) -> Option<&'static str> {
    match action {
        "new-tab" => Some("Ctrl+T"),
        "close-tab" => Some("Ctrl+W"),
        "reopen-closed-tab" => Some("Ctrl+Shift+T"),
        "next-tab" => Some("Ctrl+Tab"),
        "prev-tab" => Some("Ctrl+Shift+Tab"),
        "new-private-window" => Some("Ctrl+Shift+N"),
        "toggle-fullscreen" => Some("F11"),
        "focus-address-bar" => Some("Ctrl+L"),
        "navigate-back" => Some("Ctrl+ArrowLeft"),
        "navigate-forward" => Some("Ctrl+ArrowRight"),
        "reload" => Some("Ctrl+R"),
        "hard-reload" => Some("Ctrl+Shift+R"),
        "find-in-page" => Some("Ctrl+F"),
        #[cfg(target_os = "macos")]
        "save-page-as" => Some("Ctrl+Alt+S"),
        #[cfg(not(target_os = "macos"))]
        "save-page-as" => Some("Ctrl+S"),
        "zoom-in" => Some("Ctrl++"),
        "zoom-out" => Some("Ctrl+-"),
        "zoom-reset" => Some("Ctrl+0"),
        "open-downloads" => Some("Ctrl+J"),
        "open-history" => Some("Ctrl+H"),
        "open-settings" => Some("Ctrl+,"),
        "delete-browsing-data" => Some("Ctrl+Shift+Delete"),
        "task-manager" => Some("Shift+Escape"),
        "web-inspector" => Some("F12"),
        _ => None,
    }
}

pub fn sanitize_custom_shortcuts(raw: BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut cleaned = BTreeMap::new();
    for (action, combo) in raw {
        let Some(default_combo) = default_browser_shortcut(&action) else {
            continue;
        };
        let trimmed = combo.trim();
        if trimmed.is_empty() || trimmed.len() > 48 {
            continue;
        }
        if trimmed.eq_ignore_ascii_case(default_combo) {
            continue;
        }
        cleaned.insert(action, trimmed.to_string());
    }
    cleaned
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            version: PREFERENCES_VERSION,
            search_provider: SearchProvider::default(),
            appearance: AppearanceMode::default(),
            browser_layout: BrowserLayout::default(),
            ui_scale_percent: default_ui_scale_percent(),
            startup: StartupPreference::default(),
            download_behavior: DownloadBehavior::default(),
            download_dir: None,
            vertical_tabs: false,
            collapsed_vertical_tabs: false,
            glass_style: GlassStyle::default(),
            glass_gradient_contrast: DEFAULT_GLASS_GRADIENT_CONTRAST,
            prefer_dark_sites: false,
            muted_origins: Vec::new(),
            inspector_dock_width: DEFAULT_INSPECTOR_DOCK_WIDTH,
            tab_sleep_minutes: DEFAULT_TAB_SLEEP_MINUTES,
            sleep_exclusions: Vec::new(),
            default_font_family: String::new(),
            default_font_size: DEFAULT_FONT_SIZE,
            minimum_font_size: 0,
            caret_browsing: false,
            spellcheck_enabled: true,
            spellcheck_languages: default_spellcheck_languages(),
            translate_language: default_translate_language(),
            translate_endpoint: String::new(),
            custom_shortcuts: BTreeMap::new(),
            confirm_close_multiple_tabs: true,
            tab_hover_previews: true,
            tab_hover_preview_memory: true,
            onboarding_completed: false,
            setup_guide_seen: false,
            default_browser_prompt_dismissed: false,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPreferencesUpdate {
    pub search_provider: Option<SearchProvider>,
    pub appearance: Option<AppearanceMode>,
    pub ui_scale_percent: Option<u32>,
    pub glass_style: Option<GlassStyle>,
    pub glass_gradient_contrast: Option<u32>,
    pub prefer_dark_sites: Option<bool>,
    pub startup: Option<StartupPreference>,
    pub download_behavior: Option<DownloadBehavior>,
    /// `Some("")` resets to the default downloads folder; `Some("/path")` sets a custom folder.
    pub download_dir: Option<String>,
    pub tab_sleep_minutes: Option<u32>,
    pub sleep_exclusions: Option<Vec<String>>,
    pub default_font_family: Option<String>,
    pub default_font_size: Option<u32>,
    pub minimum_font_size: Option<u32>,
    pub caret_browsing: Option<bool>,
    pub spellcheck_enabled: Option<bool>,
    pub spellcheck_languages: Option<Vec<String>>,
    pub translate_language: Option<String>,
    pub translate_endpoint: Option<String>,
    pub custom_shortcuts: Option<BTreeMap<String, String>>,
    pub confirm_close_multiple_tabs: Option<bool>,
    pub tab_hover_previews: Option<bool>,
    pub tab_hover_preview_memory: Option<bool>,
    pub onboarding_completed: Option<bool>,
    pub setup_guide_seen: Option<bool>,
    pub default_browser_prompt_dismissed: Option<bool>,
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
        prefs.ui_scale_percent = normalize_ui_scale_percent(prefs.ui_scale_percent);
        prefs.glass_gradient_contrast = prefs
            .glass_gradient_contrast
            .min(MAX_GLASS_GRADIENT_CONTRAST);
        prefs.download_dir = sanitize_download_dir(prefs.download_dir.as_deref());
        prefs
            .muted_origins
            .retain(|origin| crate::tab_layout::site_origin(origin).as_ref() == Some(origin));
        prefs.inspector_dock_width =
            clamp_preferred_dock_width(f64::from(prefs.inspector_dock_width));
        prefs.default_font_size = prefs.default_font_size.clamp(10, 32);
        prefs.minimum_font_size = prefs.minimum_font_size.clamp(0, MIN_FONT_SIZE_LIMIT);
        prefs.sleep_exclusions = normalize_host_list(prefs.sleep_exclusions);
        if prefs.spellcheck_languages.is_empty() {
            prefs.spellcheck_languages = default_spellcheck_languages();
        }
        prefs.translate_language = sanitize_translate_language(&prefs.translate_language);
        prefs.custom_shortcuts = sanitize_custom_shortcuts(prefs.custom_shortcuts);
        prefs
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|err| format!("failed to serialize preferences: {err}"))?;
        crate::platform::paths::write_private_file_atomic(path, json.as_bytes())
            .map_err(|err| format!("failed to commit preferences file: {err}"))?;
        Ok(())
    }

    pub fn apply_update(&mut self, update: UserPreferencesUpdate) -> Result<(), String> {
        let validated_download_dir = if let Some(raw_dir) = update.download_dir {
            let trimmed = raw_dir.trim();
            if trimmed.is_empty() {
                Some(None)
            } else {
                let candidate = PathBuf::from(trimmed);
                if !candidate.is_absolute() {
                    return Err("Download folder must be an absolute path".to_string());
                }
                if !candidate.is_dir() {
                    return Err("Download folder does not exist".to_string());
                }
                Some(Some(candidate.to_string_lossy().to_string()))
            }
        } else {
            None
        };
        let validated_translate_endpoint = if let Some(endpoint) = update.translate_endpoint {
            Some(validate_new_translate_endpoint(&endpoint)?)
        } else {
            None
        };

        if let Some(provider) = update.search_provider {
            self.search_provider = provider;
        }
        if let Some(appearance) = update.appearance {
            self.appearance = appearance;
        }
        if let Some(style) = update.glass_style {
            self.glass_style = style;
        }
        if let Some(contrast) = update.glass_gradient_contrast {
            self.glass_gradient_contrast = contrast.min(MAX_GLASS_GRADIENT_CONTRAST);
        }
        if let Some(enabled) = update.prefer_dark_sites {
            self.prefer_dark_sites = enabled;
        }
        if let Some(percent) = update.ui_scale_percent {
            self.ui_scale_percent = normalize_ui_scale_percent(percent);
        }
        if let Some(startup) = update.startup {
            self.startup = startup;
        }
        if let Some(behavior) = update.download_behavior {
            self.download_behavior = behavior;
        }
        if let Some(dir) = validated_download_dir {
            self.download_dir = dir;
        }
        if let Some(mins) = update.tab_sleep_minutes {
            self.tab_sleep_minutes = mins.min(24 * 60);
        }
        if let Some(exclusions) = update.sleep_exclusions {
            self.sleep_exclusions = normalize_host_list(exclusions);
        }
        if let Some(family) = update.default_font_family {
            self.default_font_family = family.trim().chars().take(80).collect();
        }
        if let Some(size) = update.default_font_size {
            self.default_font_size = size.clamp(10, 32);
        }
        if let Some(min_size) = update.minimum_font_size {
            self.minimum_font_size = min_size.clamp(0, MIN_FONT_SIZE_LIMIT);
        }
        if let Some(caret) = update.caret_browsing {
            self.caret_browsing = caret;
        }
        if let Some(spell) = update.spellcheck_enabled {
            self.spellcheck_enabled = spell;
        }
        if let Some(langs) = update.spellcheck_languages {
            let cleaned: Vec<String> = langs
                .into_iter()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty() && l.len() <= 16)
                .take(8)
                .collect();
            self.spellcheck_languages = if cleaned.is_empty() {
                default_spellcheck_languages()
            } else {
                cleaned
            };
        }
        if let Some(lang) = update.translate_language {
            self.translate_language = sanitize_translate_language(&lang);
        }
        if let Some(endpoint) = validated_translate_endpoint {
            self.translate_endpoint = endpoint;
        }
        if let Some(shortcuts) = update.custom_shortcuts {
            self.custom_shortcuts = sanitize_custom_shortcuts(shortcuts);
        }
        if let Some(confirm) = update.confirm_close_multiple_tabs {
            self.confirm_close_multiple_tabs = confirm;
        }
        if let Some(hover_previews) = update.tab_hover_previews {
            self.tab_hover_previews = hover_previews;
        }
        if let Some(hover_memory) = update.tab_hover_preview_memory {
            self.tab_hover_preview_memory = hover_memory;
        }
        if let Some(done) = update.onboarding_completed {
            self.onboarding_completed = done;
        }
        if let Some(seen) = update.setup_guide_seen {
            self.setup_guide_seen = seen;
        }
        if let Some(dismissed) = update.default_browser_prompt_dismissed {
            self.default_browser_prompt_dismissed = dismissed;
        }
        Ok(())
    }

    pub fn ui_scale(&self) -> f64 {
        f64::from(normalize_ui_scale_percent(self.ui_scale_percent)) / 100.0
    }

    pub fn effective_shortcut(&self, action: &str) -> &str {
        if let Some(custom) = self.custom_shortcuts.get(action)
            && !custom.trim().is_empty()
        {
            return custom.as_str();
        }
        default_browser_shortcut(action).unwrap_or("")
    }

    pub fn is_shortcut_custom(&self, action: &str) -> bool {
        self.custom_shortcuts.contains_key(action)
    }

    pub fn reset_to_defaults(&mut self) {
        *self = Self::default();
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

fn translate_endpoint_has_credentials_or_tokens(parsed: &url::Url) -> bool {
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return true;
    }
    if sanitize_url_for_persistence(parsed).as_str() != parsed.as_str() {
        return true;
    }
    let has_key_param = |raw: &str| {
        url::form_urlencoded::parse(raw.as_bytes())
            .any(|(k, _)| k.trim().eq_ignore_ascii_case("key"))
    };
    if parsed.query().is_some_and(has_key_param) {
        return true;
    }
    if let Some(frag) = parsed.fragment() {
        let frag_query = frag.split_once('?').map(|(_, q)| q).unwrap_or(frag);
        if frag_query.contains('=') && has_key_param(frag_query.trim_start_matches('!')) {
            return true;
        }
    }
    false
}

fn validate_new_translate_endpoint(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let parsed = url::Url::parse(trimmed)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .ok_or_else(|| {
            "Translation endpoint must be a valid http:// or https:// URL".to_string()
        })?;
    if translate_endpoint_has_credentials_or_tokens(&parsed) {
        return Err(TRANSLATE_ENDPOINT_SECRET_ERR.to_string());
    }
    Ok(parsed.to_string())
}

fn normalize_host_list(raw: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        let host = crate::shields::normalize_host(&item);
        if !host.is_empty() && !out.iter().any(|existing| existing == &host) {
            out.push(host);
        }
    }
    out.truncate(64);
    out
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

const COMPOUND_ARCHIVE_EXTENSIONS: &[&str] = &[
    ".tar.gz",
    ".tar.bz2",
    ".tar.xz",
    ".tar.zst",
    ".tar.lz",
    ".tar.lzma",
];

fn split_download_filename(clean_name: &str) -> (&str, Option<&str>) {
    let lower = clean_name.to_ascii_lowercase();
    for suffix in COMPOUND_ARCHIVE_EXTENSIONS {
        if lower.ends_with(suffix) && clean_name.len() > suffix.len() {
            let split_at = clean_name.len() - suffix.len();
            let stem = &clean_name[..split_at];
            let ext = &clean_name[split_at + 1..];
            if !stem.is_empty() {
                return (stem, Some(ext));
            }
        }
    }

    let path = Path::new(clean_name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("download");
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty());
    (stem, ext)
}

fn wkdownload_temp_path(path: &Path) -> PathBuf {
    let mut raw = OsString::from(path.as_os_str());
    raw.push(".wkdownload");
    PathBuf::from(raw)
}

fn is_download_path_taken(path: &Path, reserved: &HashSet<PathBuf>) -> bool {
    reserved.contains(path)
        || path.symlink_metadata().is_ok()
        || wkdownload_temp_path(path).symlink_metadata().is_ok()
}

/// Resolves a non-colliding file path inside `dir` (e.g. `mobprog.pdf`, then `mobprog (2).pdf`,
/// `mobprog (3).pdf`, ...), avoiding both existing files on disk (including WebKit's in-progress
/// `.wkdownload` temp file) and any `reserved` paths already claimed by active downloads.
pub fn unique_download_path_excluding(
    dir: &Path,
    suggested_filename: &str,
    reserved: &HashSet<PathBuf>,
) -> PathBuf {
    let clean_name = Path::new(suggested_filename)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or("download");
    let first = dir.join(clean_name);
    if !is_download_path_taken(&first, reserved) {
        return first;
    }

    let (stem, ext) = split_download_filename(clean_name);

    for n in 2u32..=u32::MAX {
        let candidate_name = match ext {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = dir.join(candidate_name);
        if !is_download_path_taken(&candidate, reserved) {
            return candidate;
        }
    }

    first
}

/// Resolves a non-colliding file path inside `dir` for downloads (e.g. `report (2).pdf`).
#[allow(dead_code)]
pub fn unique_download_path(dir: &Path, suggested_filename: &str) -> PathBuf {
    unique_download_path_excluding(dir, suggested_filename, &HashSet::new())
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
    fn legacy_opacity_keys_do_not_reset_other_preferences() {
        let prefs: UserPreferences = serde_json::from_str(
            r#"{"translucentBrowser":true,"browserOpacity":45,"preferDarkSites":true,"uiScalePercent":125}"#,
        ).unwrap();
        assert!(prefs.prefer_dark_sites);
        assert_eq!(prefs.ui_scale_percent, 125);
        let saved = serde_json::to_value(prefs).unwrap();
        assert!(saved.get("translucentBrowser").is_none());
        assert!(saved.get("browserOpacity").is_none());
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
        assert!(prefs.tab_hover_previews);
        assert!(prefs.tab_hover_preview_memory);
        assert_eq!(prefs.glass_style, GlassStyle::LiquidGlass);
        assert!(!prefs.prefer_dark_sites);
        prefs.collapsed_vertical_tabs = true;

        prefs
            .apply_update(UserPreferencesUpdate {
                glass_style: Some(GlassStyle::FrostedGlass),
                prefer_dark_sites: Some(true),
                search_provider: Some(SearchProvider::Brave),
                appearance: Some(AppearanceMode::Light),
                startup: Some(StartupPreference::NewTab),
                download_behavior: Some(DownloadBehavior::AutoSave),
                download_dir: Some(custom_dl_dir.to_string_lossy().to_string()),
                tab_hover_previews: Some(false),
                tab_hover_preview_memory: Some(false),
                ..Default::default()
            })
            .expect("valid preferences update");
        prefs.inspector_dock_width = clamp_preferred_dock_width(512.4);
        prefs.save_to_path(&prefs_path).expect("save preferences");

        let reloaded = UserPreferences::load_from_path(&prefs_path);
        assert_eq!(reloaded.search_provider, SearchProvider::Brave);
        assert!(reloaded.collapsed_vertical_tabs);
        assert_eq!(reloaded.glass_style, GlassStyle::FrostedGlass);
        assert!(reloaded.prefer_dark_sites);
        assert_eq!(reloaded.appearance, AppearanceMode::Light);
        assert_eq!(reloaded.startup, StartupPreference::NewTab);
        assert_eq!(reloaded.download_behavior, DownloadBehavior::AutoSave);
        assert!(!reloaded.tab_hover_previews);
        assert!(!reloaded.tab_hover_preview_memory);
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

        // Unique download paths allow multiple instances without overwriting existing or active files.
        let p1 = unique_download_path(&custom_dl_dir, "mobprog.pdf");
        assert_eq!(p1, custom_dl_dir.join("mobprog.pdf"));
        fs::write(&p1, b"pdf").unwrap();
        let p2 = unique_download_path(&custom_dl_dir, "mobprog.pdf");
        assert_eq!(p2, custom_dl_dir.join("mobprog (2).pdf"));
        fs::write(&p2, b"pdf-2").unwrap();
        let p3 = unique_download_path(&custom_dl_dir, "mobprog.pdf");
        assert_eq!(p3, custom_dl_dir.join("mobprog (3).pdf"));

        // Active in-progress downloads and `.wkdownload` temp files also increment cleanly.
        let mut reserved = HashSet::new();
        reserved.insert(p3.clone());
        let p4 = unique_download_path_excluding(&custom_dl_dir, "mobprog.pdf", &reserved);
        assert_eq!(p4, custom_dl_dir.join("mobprog (4).pdf"));

        let wk_temp = custom_dl_dir.join("notes.pdf.wkdownload");
        fs::write(&wk_temp, b"partial").unwrap();
        assert_eq!(
            unique_download_path(&custom_dl_dir, "notes.pdf"),
            custom_dl_dir.join("notes (2).pdf")
        );

        // Compound archive extensions and extensionless files preserve their structure.
        let archive = custom_dl_dir.join("bundle.tar.gz");
        fs::write(&archive, b"tar").unwrap();
        assert_eq!(
            unique_download_path(&custom_dl_dir, "bundle.tar.gz"),
            custom_dl_dir.join("bundle (2).tar.gz")
        );

        let readme = custom_dl_dir.join("README");
        fs::write(&readme, b"hi").unwrap();
        assert_eq!(
            unique_download_path(&custom_dl_dir, "README"),
            custom_dl_dir.join("README (2)")
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn browser_layout_defaults_missing_and_obsolete_values_while_retaining_other_prefs() {
        let temp_dir = std::env::temp_dir().join(format!(
            "nimble-layout-prefs-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&temp_dir).unwrap();
        let prefs_path = temp_dir.join("preferences.json");

        // Missing browserLayout defaults to NimbleFloating while preserving other fields.
        fs::write(
            &prefs_path,
            r#"{"version":1,"appearance":"light","verticalTabs":true,"searchProvider":"brave"}"#,
        )
        .unwrap();
        let missing = UserPreferences::load_from_path(&prefs_path);
        assert_eq!(missing.browser_layout, BrowserLayout::NimbleFloating);
        assert_eq!(missing.glass_style, GlassStyle::LiquidGlass);
        assert_eq!(missing.appearance, AppearanceMode::Light);
        assert!(missing.vertical_tabs);
        assert_eq!(missing.search_provider, SearchProvider::Brave);

        // Obsolete / unknown browserLayout value defaults to NimbleFloating while preserving other fields.
        fs::write(
            &prefs_path,
            r#"{"version":1,"appearance":"light","browserLayout":"legacy-ribbon-2024","verticalTabs":true}"#,
        )
        .unwrap();
        let obsolete = UserPreferences::load_from_path(&prefs_path);
        assert_eq!(obsolete.browser_layout, BrowserLayout::NimbleFloating);
        assert_eq!(obsolete.appearance, AppearanceMode::Light);
        assert!(obsolete.vertical_tabs);

        // All six valid layouts round-trip cleanly and invalid save strings are rejected.
        for layout in BrowserLayout::ALL {
            let prefs = UserPreferences {
                appearance: AppearanceMode::Light,
                browser_layout: layout,
                ..Default::default()
            };
            prefs.save_to_path(&prefs_path).unwrap();
            let loaded = UserPreferences::load_from_path(&prefs_path);
            assert_eq!(loaded.browser_layout, layout);
            assert_eq!(loaded.appearance, AppearanceMode::Light);
            assert_eq!(BrowserLayout::parse_strict(layout.as_str()), Ok(layout));
        }
        assert!(BrowserLayout::parse_strict("obsolete-layout").is_err());
        assert!(BrowserLayout::parse_strict("").is_err());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn rejects_credentials_and_tokens_on_new_translate_endpoint_updates_without_leaking_secrets() {
        let mut prefs = UserPreferences::default();
        prefs
            .apply_update(UserPreferencesUpdate {
                translate_endpoint: Some("http://127.0.0.1:5000/translate?mode=fast".to_string()),
                ..Default::default()
            })
            .expect("clean local translate endpoint should be accepted");
        assert_eq!(
            prefs.translate_endpoint,
            "http://127.0.0.1:5000/translate?mode=fast"
        );

        let fake_jwt =
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJmYWtlLXRyIn0.fakeSigValue1234567890";
        let rejected_cases = [
            (
                "https://alice:fakeTransPass@translate.example.test/translate",
                &["alice", "fakeTransPass", "translate.example.test"][..],
            ),
            (
                "https://alice@translate.example.test/translate",
                &["alice", "translate.example.test"][..],
            ),
            (
                "https://:fakeOnlyPass@translate.example.test/translate",
                &["fakeOnlyPass", "translate.example.test"][..],
            ),
            (
                "https://translate.example.test/translate?api_key=fake_api_key_99",
                &["fake_api_key_99", "translate.example.test"][..],
            ),
            (
                "https://translate.example.test/translate?token=fake_tok_88&format=text",
                &["fake_tok_88", "translate.example.test"][..],
            ),
            (
                "https://translate.example.test/translate?key=short_key_77",
                &["short_key_77", "translate.example.test"][..],
            ),
            (
                "https://translate.example.test/translate#access_token=fake_frag_66",
                &["fake_frag_66", "translate.example.test"][..],
            ),
        ];

        for (candidate, secrets) in rejected_cases {
            let err = prefs
                .apply_update(UserPreferencesUpdate {
                    appearance: Some(AppearanceMode::Light),
                    translate_endpoint: Some(candidate.to_string()),
                    ..Default::default()
                })
                .expect_err("credential/token endpoint update must be rejected");
            assert_eq!(err, TRANSLATE_ENDPOINT_SECRET_ERR);
            for secret in secrets {
                assert!(
                    !err.contains(secret),
                    "error message must not echo synthetic sensitive marker"
                );
            }
            // Existing endpoint and unrelated preferences stay intact (no silent redirect to Google).
            assert_eq!(
                prefs.translate_endpoint,
                "http://127.0.0.1:5000/translate?mode=fast"
            );
            assert_eq!(prefs.appearance, AppearanceMode::Dark);
        }

        let jwt_err = prefs
            .apply_update(UserPreferencesUpdate {
                translate_endpoint: Some(format!(
                    "https://translate.example.test/translate?ctx={fake_jwt}"
                )),
                ..Default::default()
            })
            .expect_err("JWT parameter must be rejected");
        assert_eq!(jwt_err, TRANSLATE_ENDPOINT_SECRET_ERR);
        assert!(!jwt_err.contains(fake_jwt));

        // Explicit empty string clears the endpoint back to default.
        prefs
            .apply_update(UserPreferencesUpdate {
                translate_endpoint: Some(String::new()),
                ..Default::default()
            })
            .expect("explicit clear should succeed");
        assert!(prefs.translate_endpoint.is_empty());
    }

    #[test]
    fn preserves_existing_translate_endpoint_on_load_without_silently_redirecting_to_google() {
        let temp_dir = std::env::temp_dir().join(format!(
            "nimble-translate-legacy-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&temp_dir).unwrap();
        let prefs_path = temp_dir.join("preferences.json");

        let legacy_endpoint =
            "https://legacyUser:legacyPass@translate.internal.test/translate?api_key=legacy_key";
        fs::write(
            &prefs_path,
            format!(
                r#"{{"version":1,"translateEndpoint":"{legacy_endpoint}","appearance":"dark"}}"#
            ),
        )
        .unwrap();

        let mut loaded = UserPreferences::load_from_path(&prefs_path);
        assert!(
            !loaded.translate_endpoint.is_empty(),
            "existing translation endpoint must never be cleared to empty (Google fallback)"
        );
        assert_eq!(loaded.translate_endpoint, legacy_endpoint);

        // Updating unrelated preferences keeps the existing endpoint intact.
        loaded
            .apply_update(UserPreferencesUpdate {
                appearance: Some(AppearanceMode::Light),
                ..Default::default()
            })
            .expect("unrelated update should succeed");
        assert_eq!(loaded.translate_endpoint, legacy_endpoint);

        // Trying to save a new credentialed endpoint is rejected while preserving the existing one.
        let err = loaded
            .apply_update(UserPreferencesUpdate {
                translate_endpoint: Some(
                    "https://newUser:newPass@translate.other.test/translate".to_string(),
                ),
                ..Default::default()
            })
            .expect_err("new credentialed update must fail");
        assert_eq!(err, TRANSLATE_ENDPOINT_SECRET_ERR);
        assert_eq!(loaded.translate_endpoint, legacy_endpoint);

        // Replacing with a clean endpoint succeeds.
        loaded
            .apply_update(UserPreferencesUpdate {
                translate_endpoint: Some("https://translate.internal.test/translate".to_string()),
                ..Default::default()
            })
            .expect("clean replacement endpoint should succeed");
        assert_eq!(
            loaded.translate_endpoint,
            "https://translate.internal.test/translate"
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
        let temp_dir =
            std::env::temp_dir().join(format!("nimble-prefs-priv-{}-{unique}", std::process::id()));
        fs::create_dir_all(&temp_dir).unwrap();
        let sentinel = temp_dir.join("outside-sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::set_permissions(&sentinel, fs::Permissions::from_mode(0o644)).unwrap();

        let prefs_path = temp_dir.join("preferences.json");
        let stale_tmp = prefs_path.with_extension("json.tmp");
        symlink(&sentinel, &stale_tmp).unwrap();

        let prefs = UserPreferences {
            appearance: AppearanceMode::Light,
            ..Default::default()
        };
        prefs.save_to_path(&prefs_path).expect("save preferences");

        let mode = fs::symlink_metadata(&prefs_path)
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
        assert_eq!(
            UserPreferences::load_from_path(&prefs_path).appearance,
            AppearanceMode::Light
        );

        let symlink_dest = temp_dir.join("symlink-preferences.json");
        symlink(&sentinel, &symlink_dest).unwrap();
        assert!(prefs.save_to_path(&symlink_dest).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn glass_gradient_contrast_defaults_clamps_and_persists() {
        let mut prefs = UserPreferences::default();
        assert_eq!(
            prefs.glass_gradient_contrast,
            DEFAULT_GLASS_GRADIENT_CONTRAST
        );

        prefs
            .apply_update(UserPreferencesUpdate {
                glass_gradient_contrast: Some(165),
                ..Default::default()
            })
            .expect("update glass gradient contrast");
        assert_eq!(prefs.glass_gradient_contrast, 165);

        prefs
            .apply_update(UserPreferencesUpdate {
                glass_gradient_contrast: Some(999),
                ..Default::default()
            })
            .expect("clamp glass gradient contrast");
        assert_eq!(prefs.glass_gradient_contrast, MAX_GLASS_GRADIENT_CONTRAST);
    }
}
