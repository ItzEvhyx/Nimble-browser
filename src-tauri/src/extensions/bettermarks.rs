use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::extensions::is_safe_asset_id;
use crate::security::{
    sanitize_embedded_urls_in_text, sanitize_title_for_persistence, sanitize_url_for_persistence,
};
use crate::wallpapers::write_file_atomic;

pub const BETTERMARKS_EXT_ID: &str = "bettermarks";
const STATE_VERSION: u32 = 1;
const MAX_BG_BYTES: usize = 15 * 1024 * 1024;
const MAX_BG_DIMENSION_PX: u32 = 8192;
const MAX_CATEGORIES: usize = 100;
const MAX_TOTAL_BOOKMARKS: usize = 5_000;
const MAX_CUSTOM_FONTS: usize = 50;
const MAX_CACHED_FAVICONS: usize = 400;
const LOCAL_ASSET_PREFIX: &str = "local-asset:";

static BG_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BetterMarksBookmark {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BetterMarksCategory {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub bg: Option<String>,
    #[serde(default)]
    pub bg_asset_id: Option<String>,
    #[serde(default)]
    pub bg_public_id: Option<String>,
    #[serde(default)]
    pub bookmarks: Vec<BetterMarksBookmark>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BetterMarksCustomFont {
    pub label: String,
    pub family: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BetterMarksShortcutMap {
    #[serde(default = "default_trigger_bookmark")]
    pub trigger_bookmark: String,
    #[serde(default = "default_execute_action")]
    pub _execute_action: String,
    #[serde(default = "default_bookmark_all_tabs")]
    pub bookmark_all_tabs: String,
}

fn default_trigger_bookmark() -> String {
    "Ctrl+Shift+S".to_string()
}

fn default_execute_action() -> String {
    "Ctrl+Shift+B".to_string()
}

fn default_bookmark_all_tabs() -> String {
    "Ctrl+Shift+A".to_string()
}

impl Default for BetterMarksShortcutMap {
    fn default() -> Self {
        Self {
            trigger_bookmark: default_trigger_bookmark(),
            _execute_action: default_execute_action(),
            bookmark_all_tabs: default_bookmark_all_tabs(),
        }
    }
}

fn default_accent() -> String {
    "#2563eb".to_string()
}

fn default_font() -> String {
    "'Nunito', sans-serif".to_string()
}

fn default_bg() -> String {
    "nimble-auto".to_string()
}

fn default_bg_type() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BetterMarksSettings {
    #[serde(default = "default_accent")]
    pub accent: String,
    #[serde(default = "default_font")]
    pub font: String,
    #[serde(default = "default_bg")]
    pub bg: String,
    #[serde(default = "default_bg_type")]
    pub bg_type: String,
    #[serde(default)]
    pub bg_asset_id: Option<String>,
    #[serde(default)]
    pub bg_public_id: Option<String>,
    #[serde(default)]
    pub modal_bg: Option<String>,
    #[serde(default)]
    pub custom_fonts: Vec<BetterMarksCustomFont>,
    #[serde(default)]
    pub sidebar_hidden: bool,
    #[serde(default)]
    pub favourites_bg: Option<String>,
    #[serde(default)]
    pub favourites_bg_asset_id: Option<String>,
    #[serde(default)]
    pub favourites_bg_id: Option<String>,
    #[serde(default)]
    pub import_bg: Option<String>,
    #[serde(default)]
    pub import_bg_id: Option<String>,
    #[serde(default)]
    pub dim_opacity: f64,
    #[serde(default)]
    pub custom_shortcuts: Option<BetterMarksShortcutMap>,
}

impl Default for BetterMarksSettings {
    fn default() -> Self {
        Self {
            accent: default_accent(),
            font: default_font(),
            bg: default_bg(),
            bg_type: default_bg_type(),
            bg_asset_id: None,
            bg_public_id: None,
            modal_bg: None,
            custom_fonts: Vec::new(),
            sidebar_hidden: false,
            favourites_bg: None,
            favourites_bg_asset_id: None,
            favourites_bg_id: None,
            import_bg: None,
            import_bg_id: None,
            dim_opacity: 0.0,
            custom_shortcuts: Some(BetterMarksShortcutMap::default()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BetterMarksState {
    #[serde(default = "default_state_version")]
    pub version: u32,
    #[serde(default)]
    pub selected_category_id: Option<String>,
    #[serde(default)]
    pub settings: BetterMarksSettings,
    #[serde(default)]
    pub categories: Vec<BetterMarksCategory>,
}

fn default_state_version() -> u32 {
    STATE_VERSION
}

impl Default for BetterMarksState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            selected_category_id: None,
            settings: BetterMarksSettings::default(),
            categories: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedBgAsset {
    pub asset_id: String,
    pub data_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedJsonFile {
    pub filename: String,
    pub content: String,
}

pub struct BetterMarksStore {
    state_path: PathBuf,
    backgrounds_dir: PathBuf,
    favicons_dir: PathBuf,
    state: BetterMarksState,
}

impl BetterMarksStore {
    pub fn load_from_dir(root_dir: PathBuf) -> Self {
        let state_path = root_dir.join("state.json");
        let backgrounds_dir = root_dir.join("backgrounds");
        let favicons_dir = root_dir.join("favicons");

        let mut state = fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<BetterMarksState>(&raw).ok())
            .unwrap_or_default();
        Self::sanitize_state(&mut state);

        Self {
            state_path,
            backgrounds_dir,
            favicons_dir,
            state,
        }
    }

    pub fn shortcuts(&self) -> BetterMarksShortcutMap {
        self.state
            .settings
            .custom_shortcuts
            .clone()
            .unwrap_or_default()
    }

    pub fn load_hydrated(&self) -> BetterMarksState {
        let mut out = self.state.clone();
        self.hydrate_state(&mut out);
        out
    }

    pub fn save_state(&mut self, mut next: BetterMarksState) -> Result<(), String> {
        next.version = STATE_VERSION;
        if next.settings.custom_shortcuts.is_none() {
            next.settings.custom_shortcuts = Some(BetterMarksShortcutMap::default());
        }
        Self::dehydrate_state(&mut next);
        Self::sanitize_state(&mut next);
        let json = serde_json::to_vec_pretty(&next)
            .map_err(|err| format!("failed to serialize BetterMarks state: {err}"))?;
        crate::platform::paths::write_private_file_atomic(&self.state_path, &json)
            .map_err(|err| format!("failed to persist BetterMarks state: {err}"))?;
        self.state = next;
        Ok(())
    }

    pub fn save_background_data_url(
        &self,
        data_url: &str,
        old_asset_id: Option<&str>,
    ) -> Result<SavedBgAsset, String> {
        let comma = data_url
            .find(',')
            .ok_or_else(|| "invalid image data URL".to_string())?;
        let header = data_url[..comma].trim().to_ascii_lowercase();
        let allowed_raster = matches!(
            header.as_str(),
            "data:image/png;base64"
                | "data:image/jpeg;base64"
                | "data:image/jpg;base64"
                | "data:image/webp;base64"
                | "data:image/gif;base64"
        );
        if !allowed_raster {
            return Err("unsupported image data URL format".to_string());
        }
        let encoded = &data_url[comma + 1..];
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded.trim())
            .map_err(|err| format!("failed to decode base64 image: {err}"))?;
        self.save_background_bytes(&bytes, old_asset_id)
    }

    pub fn save_background_bytes(
        &self,
        bytes: &[u8],
        old_asset_id: Option<&str>,
    ) -> Result<SavedBgAsset, String> {
        if bytes.is_empty() || bytes.len() > MAX_BG_BYTES {
            return Err("background image size is out of bounds".to_string());
        }
        let reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|err| format!("invalid background image: {err}"))?;
        let (width, height) = reader
            .into_dimensions()
            .map_err(|err| format!("invalid background image dimensions: {err}"))?;
        if width == 0 || height == 0 || width > MAX_BG_DIMENSION_PX || height > MAX_BG_DIMENSION_PX
        {
            return Err("background image dimensions exceed safe bounds".to_string());
        }
        let decoded = image::load_from_memory(bytes)
            .map_err(|err| format!("invalid background image: {err}"))?;
        let rgb = decoded.to_rgb8();
        let mut jpeg_out = Vec::new();
        {
            let mut cursor = Cursor::new(&mut jpeg_out);
            let mut encoder = JpegEncoder::new_with_quality(&mut cursor, 92);
            encoder
                .encode_image(&rgb)
                .map_err(|err| format!("failed to encode JPEG background: {err}"))?;
        }

        fs::create_dir_all(&self.backgrounds_dir)
            .map_err(|err| format!("failed to create backgrounds directory: {err}"))?;

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let seq = BG_SEQ.fetch_add(1, Ordering::Relaxed);
        let asset_id = format!("bg_{now}_{seq}");
        let file_path = self.backgrounds_dir.join(format!("{asset_id}.jpg"));
        write_file_atomic(&file_path, &jpeg_out)
            .map_err(|err| format!("failed to write local background: {err}"))?;

        if let Some(old_id) = old_asset_id
            && old_id != asset_id
        {
            let _ = self.delete_background(old_id);
        }

        let data_url = format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&jpeg_out)
        );
        Ok(SavedBgAsset { asset_id, data_url })
    }

    pub fn get_background_data_url(&self, asset_id: &str) -> Option<String> {
        if !is_safe_asset_id(asset_id) {
            return None;
        }
        let path = self.backgrounds_dir.join(format!("{asset_id}.jpg"));
        let bytes = fs::read(path).ok()?;
        Some(format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        ))
    }

    pub fn delete_background(&self, asset_id: &str) -> Result<(), String> {
        if !is_safe_asset_id(asset_id) {
            return Err("invalid background asset ID".to_string());
        }
        let path = self.backgrounds_dir.join(format!("{asset_id}.jpg"));
        if path.exists() {
            fs::remove_file(&path)
                .map_err(|err| format!("failed to delete background file: {err}"))?;
        }
        Ok(())
    }

    pub fn get_cached_favicon(&self, domain: &str) -> Option<String> {
        let key = favicon_cache_key(domain)?;
        let path = self.favicons_dir.join(format!("{key}.txt"));
        let content = fs::read_to_string(path).ok()?;
        if content.starts_with("data:image/") {
            Some(content)
        } else {
            None
        }
    }

    pub fn store_cached_favicon(&self, domain: &str, data_url: &str) {
        if !data_url.starts_with("data:image/") {
            return;
        }
        let Some(key) = favicon_cache_key(domain) else {
            return;
        };
        if fs::create_dir_all(&self.favicons_dir).is_err() {
            return;
        }
        let path = self.favicons_dir.join(format!("{key}.txt"));
        let _ = write_file_atomic(&path, data_url.as_bytes());
        prune_favicon_dir(&self.favicons_dir, MAX_CACHED_FAVICONS);
    }

    fn hydrate_state(&self, state: &mut BetterMarksState) {
        if state.settings.bg_type == "image"
            && let Some(asset_id) = state.settings.bg_asset_id.as_deref()
            && let Some(data_url) = self.get_background_data_url(asset_id)
        {
            state.settings.bg = format!("url('{data_url}') center/cover no-repeat");
        }

        if let Some(asset_id) = state.settings.favourites_bg_asset_id.as_deref()
            && let Some(data_url) = self.get_background_data_url(asset_id)
        {
            state.settings.favourites_bg = Some(data_url);
        }

        for cat in &mut state.categories {
            if let Some(asset_id) = cat.bg_asset_id.as_deref()
                && let Some(data_url) = self.get_background_data_url(asset_id)
            {
                cat.bg = Some(data_url);
            }
        }
    }

    fn dehydrate_state(state: &mut BetterMarksState) {
        if state.settings.bg_type == "image"
            && let Some(asset_id) = state.settings.bg_asset_id.as_deref()
            && is_safe_asset_id(asset_id)
        {
            state.settings.bg = format!("{LOCAL_ASSET_PREFIX}{asset_id}");
        } else if state.settings.bg_type != "image" {
            state.settings.bg_asset_id = None;
        }

        if let Some(asset_id) = state.settings.favourites_bg_asset_id.as_deref()
            && is_safe_asset_id(asset_id)
        {
            state.settings.favourites_bg = Some(format!("{LOCAL_ASSET_PREFIX}{asset_id}"));
        }

        for cat in &mut state.categories {
            if let Some(asset_id) = cat.bg_asset_id.as_deref()
                && is_safe_asset_id(asset_id)
            {
                cat.bg = Some(format!("{LOCAL_ASSET_PREFIX}{asset_id}"));
            }
        }
    }

    fn sanitize_state(state: &mut BetterMarksState) {
        state.settings.bg = sanitize_bettermarks_bg_value(&state.settings.bg);
        if let Some(ref mut bg) = state.settings.favourites_bg {
            *bg = sanitize_bettermarks_bg_value(bg);
        }
        if let Some(ref mut bg) = state.settings.import_bg {
            *bg = sanitize_bettermarks_bg_value(bg);
        }
        if let Some(ref mut bg) = state.settings.modal_bg {
            *bg = sanitize_bettermarks_bg_value(bg);
        }
        // Only retain valid Google Fonts CSS2 custom fonts with safe family names.
        state.settings.custom_fonts.retain_mut(|font| {
            let Some(clean_family) = sanitize_bettermarks_font_family(&font.family) else {
                return false;
            };
            let Some(clean_url) = sanitize_google_font_stylesheet_url(&font.url) else {
                return false;
            };
            font.family = clean_family;
            font.url = clean_url;
            if font.label.trim().is_empty() {
                font.label = font.family.clone();
            } else if font.label.chars().count() > 64 {
                font.label = font.label.chars().take(64).collect();
            }
            true
        });
        if state.settings.custom_fonts.len() > MAX_CUSTOM_FONTS {
            state.settings.custom_fonts.truncate(MAX_CUSTOM_FONTS);
        }

        if state.categories.len() > MAX_CATEGORIES {
            state.categories.truncate(MAX_CATEGORIES);
        }
        let mut total_bookmarks = 0usize;
        for cat in &mut state.categories {
            if let Some(ref mut bg) = cat.bg {
                *bg = sanitize_bettermarks_bg_value(bg);
            }
            let remaining = MAX_TOTAL_BOOKMARKS.saturating_sub(total_bookmarks);
            if cat.bookmarks.len() > remaining {
                cat.bookmarks.truncate(remaining);
            }
            for bm in &mut cat.bookmarks {
                bm.url = sanitize_bettermarks_url(&bm.url);
                bm.name = sanitize_bettermarks_bookmark_name(&bm.name, &bm.url);
            }
            total_bookmarks += cat.bookmarks.len();
        }
    }
}

fn sanitize_bettermarks_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(parsed) = Url::parse(trimmed) {
        return sanitize_url_for_persistence(&parsed).to_string();
    }
    if !trimmed.contains(char::is_whitespace)
        && let Ok(synthetic) = Url::parse(&format!("https://{trimmed}"))
    {
        let sanitized = sanitize_url_for_persistence(&synthetic);
        if sanitized.as_str() != synthetic.as_str() {
            let stripped = sanitized
                .as_str()
                .strip_prefix("https://")
                .unwrap_or(sanitized.as_str());
            return if !trimmed.ends_with('/') && stripped.ends_with('/') && !trimmed.contains('/') {
                stripped.trim_end_matches('/').to_string()
            } else {
                stripped.to_string()
            };
        }
    }
    sanitize_embedded_urls_in_text(trimmed)
}

fn sanitize_bettermarks_bookmark_name(raw_name: &str, sanitized_url: &str) -> String {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() || trimmed == "New tab" {
        return raw_name.to_string();
    }
    if let Ok(parsed) = Url::parse(sanitized_url) {
        let max_chars = raw_name.chars().count().max(160);
        return sanitize_title_for_persistence(raw_name, &parsed, raw_name, max_chars);
    }
    sanitize_embedded_urls_in_text(raw_name)
}

fn sanitize_bettermarks_font_family(raw: &str) -> Option<String> {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() || collapsed.len() > 64 {
        return None;
    }
    let bytes = collapsed.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return None;
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b' ' || b == b'-')
    {
        return None;
    }
    Some(collapsed)
}

fn sanitize_google_font_stylesheet_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    let sanitized = sanitize_url_for_persistence(&parsed);
    if sanitized.scheme() != "https"
        || !sanitized
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("fonts.googleapis.com"))
        || sanitized.port().is_some()
        || sanitized.path() != "/css2"
        || !sanitized.username().is_empty()
        || sanitized.password().is_some()
        || sanitized.fragment().is_some()
    {
        return None;
    }
    let has_family = sanitized
        .query_pairs()
        .any(|(k, v)| k == "family" && !v.trim().is_empty());
    if !has_family {
        return None;
    }
    Some(sanitized.to_string())
}

fn sanitize_bettermarks_bg_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with(LOCAL_ASSET_PREFIX) {
        let id = trimmed.trim_start_matches(LOCAL_ASSET_PREFIX);
        return if is_safe_asset_id(id) {
            trimmed.to_string()
        } else {
            default_bg()
        };
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("data:") {
        // Reject executable `data:image/svg+xml` or non-raster payloads.
        let allowed_raster = lower.starts_with("data:image/png;base64,")
            || lower.starts_with("data:image/jpeg;base64,")
            || lower.starts_with("data:image/jpg;base64,")
            || lower.starts_with("data:image/webp;base64,")
            || lower.starts_with("data:image/gif;base64,");
        if allowed_raster && !trimmed.contains(['\'', '"', '\\', ';', '{', '}', '\r', '\n']) {
            return trimmed.to_string();
        }
        return default_bg();
    }
    if trimmed.contains([';', '{', '}', '\\', '\r', '\n']) {
        return default_bg();
    }
    if !lower.contains("http://")
        && !lower.contains("https://")
        && !lower.contains("file://")
        && !lower.contains("blob:")
    {
        return raw.to_string();
    }
    if let Ok(parsed) = Url::parse(raw.trim())
        && matches!(parsed.scheme(), "http" | "https" | "file" | "blob")
    {
        return sanitize_url_for_persistence(&parsed).to_string();
    }

    let mut out = String::with_capacity(raw.len());
    let mut cursor = 0;
    while cursor < raw.len() {
        let rest_lower = &lower[cursor..];
        let Some(rel_idx) = rest_lower.find("url(") else {
            out.push_str(&sanitize_embedded_urls_in_text(&raw[cursor..]));
            break;
        };
        let abs_start = cursor + rel_idx;
        out.push_str(&sanitize_embedded_urls_in_text(&raw[cursor..abs_start]));
        let content_start = abs_start + 4;
        let Some(close_rel) = raw[content_start..].find(')') else {
            out.push_str(&sanitize_embedded_urls_in_text(&raw[abs_start..]));
            break;
        };
        let close_abs = content_start + close_rel;
        let inner = &raw[content_start..close_abs];
        let inner_trimmed = inner.trim();
        let (quote, unquoted) = if (inner_trimmed.starts_with('\'')
            && inner_trimmed.ends_with('\'')
            && inner_trimmed.len() >= 2)
            || (inner_trimmed.starts_with('"')
                && inner_trimmed.ends_with('"')
                && inner_trimmed.len() >= 2)
        {
            (
                Some(&inner_trimmed[..1]),
                &inner_trimmed[1..inner_trimmed.len() - 1],
            )
        } else {
            (None, inner_trimmed)
        };
        if let Ok(parsed) = Url::parse(unquoted.trim())
            && matches!(parsed.scheme(), "http" | "https" | "file" | "blob")
        {
            let sanitized = sanitize_url_for_persistence(&parsed);
            out.push_str(&raw[abs_start..content_start]);
            if let Some(q) = quote {
                out.push_str(q);
                out.push_str(sanitized.as_str());
                out.push_str(q);
            } else {
                out.push_str(sanitized.as_str());
            }
            out.push(')');
        } else {
            out.push_str(&raw[abs_start..=close_abs]);
        }
        cursor = close_abs + 1;
    }
    out
}

fn favicon_cache_key(domain: &str) -> Option<String> {
    let normalized = domain.trim().to_ascii_lowercase();
    if normalized.is_empty() || normalized.len() > 253 {
        return None;
    }
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for b in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Some(hex)
}

fn prune_favicon_dir(dir: &Path, max_entries: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, SystemTime)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified = meta.modified().unwrap_or(UNIX_EPOCH);
            Some((e.path(), modified))
        })
        .collect();
    if files.len() <= max_entries {
        return;
    }
    files.sort_by_key(|(_, modified)| *modified);
    let remove_count = files.len() - max_entries;
    for (path, _) in files.into_iter().take(remove_count) {
        let _ = fs::remove_file(path);
    }
}

/// Normalizes both JS `KeyboardEvent` / display key tokens (e.g. `"."`, `"↑"`, `"Space"`,
/// `"1"`, `"!"`) and GTK/GDK keysym names (e.g. `"period"`, `"Up"`, `"space"`, `"exclam"`,
/// `"ISO_Left_Tab"`, `"Page_Up"`) into a single canonical lowercase token for matching.
pub fn normalize_shortcut_key(raw: &str, shift: bool) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed {
        "↑" => return "arrowup".to_string(),
        "↓" => return "arrowdown".to_string(),
        "←" => return "arrowleft".to_string(),
        "→" => return "arrowright".to_string(),
        " " => return "space".to_string(),
        _ => {}
    }

    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "up" | "arrowup" | "kp_up" => "arrowup".to_string(),
        "down" | "arrowdown" | "kp_down" => "arrowdown".to_string(),
        "left" | "arrowleft" | "kp_left" => "arrowleft".to_string(),
        "right" | "arrowright" | "kp_right" => "arrowright".to_string(),
        "space" | "kp_space" => "space".to_string(),
        "tab" | "iso_left_tab" | "kp_tab" => "tab".to_string(),
        "return" | "enter" | "kp_enter" => "enter".to_string(),
        "backspace" => "backspace".to_string(),
        "delete" | "del" | "kp_delete" => "delete".to_string(),
        "insert" | "kp_insert" => "insert".to_string(),
        "home" | "kp_home" => "home".to_string(),
        "end" | "kp_end" => "end".to_string(),
        "page_up" | "pageup" | "prior" | "kp_page_up" => "pageup".to_string(),
        "page_down" | "pagedown" | "next" | "kp_page_down" => "pagedown".to_string(),
        "escape" | "esc" => "escape".to_string(),
        "kp_0" => "0".to_string(),
        "kp_1" => "1".to_string(),
        "kp_2" => "2".to_string(),
        "kp_3" => "3".to_string(),
        "kp_4" => "4".to_string(),
        "kp_5" => "5".to_string(),
        "kp_6" => "6".to_string(),
        "kp_7" => "7".to_string(),
        "kp_8" => "8".to_string(),
        "kp_9" => "9".to_string(),
        "period" | "." | "kp_decimal" => ".".to_string(),
        "greater" | ">" if shift => ".".to_string(),
        "greater" | ">" => ">".to_string(),
        "comma" | "," => ",".to_string(),
        "less" | "<" if shift => ",".to_string(),
        "less" | "<" => "<".to_string(),
        "slash" | "/" | "kp_divide" => "/".to_string(),
        "question" | "?" if shift => "/".to_string(),
        "question" | "?" => "?".to_string(),
        "backslash" | "\\" => "\\".to_string(),
        "bar" | "|" if shift => "\\".to_string(),
        "bar" | "|" => "|".to_string(),
        "semicolon" | ";" => ";".to_string(),
        "colon" | ":" if shift => ";".to_string(),
        "colon" | ":" => ":".to_string(),
        "apostrophe" | "'" => "'".to_string(),
        "quotedbl" | "\"" if shift => "'".to_string(),
        "quotedbl" | "\"" => "\"".to_string(),
        "grave" | "`" => "`".to_string(),
        "asciitilde" | "~" if shift => "`".to_string(),
        "asciitilde" | "~" => "~".to_string(),
        "minus" | "-" | "kp_subtract" => "-".to_string(),
        "underscore" | "_" if shift => "-".to_string(),
        "underscore" | "_" => "_".to_string(),
        "equal" | "=" | "kp_equal" => "=".to_string(),
        "plus" | "+" | "kp_add" if shift => "=".to_string(),
        "plus" | "+" | "kp_add" => "+".to_string(),
        "bracketleft" | "[" => "[".to_string(),
        "braceleft" | "{" if shift => "[".to_string(),
        "braceleft" | "{" => "{".to_string(),
        "bracketright" | "]" => "]".to_string(),
        "braceright" | "}" if shift => "]".to_string(),
        "braceright" | "}" => "}".to_string(),
        "exclam" | "!" if shift => "1".to_string(),
        "at" | "@" if shift => "2".to_string(),
        "numbersign" | "#" if shift => "3".to_string(),
        "dollar" | "$" if shift => "4".to_string(),
        "percent" | "%" if shift => "5".to_string(),
        "asciicircum" | "^" if shift => "6".to_string(),
        "ampersand" | "&" if shift => "7".to_string(),
        "asterisk" | "*" if shift => "8".to_string(),
        "parenleft" | "(" if shift => "9".to_string(),
        "parenright" | ")" if shift => "0".to_string(),
        other => other.to_string(),
    }
}

/// Parses a BetterMarks shortcut string (e.g. "Ctrl+Shift+B", "Alt+K", "Ctrl+Shift+1",
/// "Ctrl+/") and checks whether it matches the pressed modifier mask + GDK key name.
pub fn matches_shortcut_combo(
    combo: &str,
    ctrl: bool,
    shift: bool,
    alt: bool,
    super_held: bool,
    key_name: &str,
) -> bool {
    let mut req_ctrl = false;
    let mut req_shift = false;
    let mut req_alt = false;
    let mut req_super = false;
    let mut req_key: Option<String> = None;

    // Handle trailing literal '+' (e.g. "Ctrl++") gracefully
    let mut rest = combo.trim();
    if rest.ends_with("++") {
        req_key = Some("+".to_string());
        rest = &rest[..rest.len() - 1];
    }

    for raw_part in rest.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => req_ctrl = true,
            "shift" => req_shift = true,
            "alt" | "option" => req_alt = true,
            "meta" | "super" | "cmd" | "command" => req_super = true,
            _ => req_key = Some(part.to_string()),
        }
    }

    let Some(expected_raw) = req_key else {
        return false;
    };

    if ctrl != req_ctrl || shift != req_shift || alt != req_alt || super_held != req_super {
        return false;
    }

    let expected_norm = normalize_shortcut_key(&expected_raw, req_shift);
    let actual_norm = normalize_shortcut_key(key_name, shift);
    !expected_norm.is_empty() && expected_norm == actual_norm
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn temp_store(label: &str) -> (PathBuf, BetterMarksStore) {
        let dir = std::env::temp_dir().join(format!(
            "nimble-bm-test-{}-{}-{}",
            label,
            std::process::id(),
            BG_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let store = BetterMarksStore::load_from_dir(dir.clone());
        (dir, store)
    }

    fn sample_png_data_url() -> String {
        let img = RgbImage::from_pixel(4, 4, Rgb([42, 120, 210]));
        let mut buf = Vec::new();
        {
            let mut cursor = Cursor::new(&mut buf);
            let mut enc = JpegEncoder::new_with_quality(&mut cursor, 90);
            enc.encode_image(&img).expect("encode test jpg");
        }
        format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&buf)
        )
    }

    #[test]
    fn saves_and_reloads_state_with_hydrated_local_backgrounds() {
        let (dir, mut store) = temp_store("roundtrip");
        let saved_bg = store
            .save_background_data_url(&sample_png_data_url(), None)
            .expect("save bg");
        let cat_bg = store
            .save_background_data_url(&sample_png_data_url(), None)
            .expect("save cat bg");

        let mut next = BetterMarksState::default();
        next.settings.bg_type = "image".to_string();
        next.settings.bg_asset_id = Some(saved_bg.asset_id.clone());
        next.settings.bg = format!("url('{}') center/cover no-repeat", saved_bg.data_url);
        next.categories.push(BetterMarksCategory {
            id: "cat_1".to_string(),
            name: "Dev".to_string(),
            bg: Some(cat_bg.data_url.clone()),
            bg_asset_id: Some(cat_bg.asset_id.clone()),
            bg_public_id: None,
            bookmarks: vec![BetterMarksBookmark {
                id: "bm_1".to_string(),
                name: "Rust".to_string(),
                url: "https://www.rust-lang.org".to_string(),
                pinned: true,
            }],
        });
        next.selected_category_id = Some("cat_1".to_string());

        store.save_state(next).expect("save state");

        // Raw JSON on disk should store compact local-asset references, not huge base64 strings
        let raw = fs::read_to_string(dir.join("state.json")).expect("read state.json");
        assert!(raw.contains(&format!("local-asset:{}", saved_bg.asset_id)));
        assert!(raw.contains(&format!("local-asset:{}", cat_bg.asset_id)));

        // Reloading hydrates full data URLs back for rendering
        let reloaded = BetterMarksStore::load_from_dir(dir.clone()).load_hydrated();
        assert!(
            reloaded
                .settings
                .bg
                .starts_with("url('data:image/jpeg;base64,")
        );
        assert!(
            reloaded.categories[0]
                .bg
                .as_deref()
                .unwrap_or_default()
                .starts_with("data:image/jpeg;base64,")
        );
        assert_eq!(reloaded.categories[0].bookmarks.len(), 1);
        assert!(reloaded.categories[0].bookmarks[0].pinned);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replacing_background_deletes_old_local_file_and_blocks_traversal() {
        let (dir, store) = temp_store("replace");
        let first = store
            .save_background_data_url(&sample_png_data_url(), None)
            .expect("first bg");
        let first_path = dir
            .join("backgrounds")
            .join(format!("{}.jpg", first.asset_id));
        assert!(first_path.exists());

        let second = store
            .save_background_data_url(&sample_png_data_url(), Some(&first.asset_id))
            .expect("second bg");
        assert!(!first_path.exists());
        assert!(
            dir.join("backgrounds")
                .join(format!("{}.jpg", second.asset_id))
                .exists()
        );

        assert!(store.delete_background("../evil").is_err());
        assert!(store.get_background_data_url("../evil").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn caches_favicons_by_normalized_domain() {
        let (dir, store) = temp_store("favicon");
        assert!(store.get_cached_favicon("example.com").is_none());
        store.store_cached_favicon("Example.COM", "data:image/png;base64,AAAA");
        assert_eq!(
            store.get_cached_favicon("example.com").as_deref(),
            Some("data:image/png;base64,AAAA")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn matches_default_and_custom_shortcut_combos() {
        assert!(matches_shortcut_combo(
            "Ctrl+Shift+B",
            true,
            true,
            false,
            false,
            "b"
        ));
        assert!(matches_shortcut_combo(
            "Ctrl+Shift+S",
            true,
            true,
            false,
            false,
            "S"
        ));
        assert!(matches_shortcut_combo(
            "Ctrl+Shift+A",
            true,
            true,
            false,
            false,
            "a"
        ));
        assert!(!matches_shortcut_combo(
            "Ctrl+Shift+B",
            true,
            false,
            false,
            false,
            "b"
        ));
        assert!(matches_shortcut_combo(
            "Alt+Shift+K",
            false,
            true,
            true,
            false,
            "k"
        ));
        // Shifted digits & punctuation GDK keysym normalization
        assert!(matches_shortcut_combo(
            "Ctrl+Shift+1",
            true,
            true,
            false,
            false,
            "exclam"
        ));
        assert!(matches_shortcut_combo(
            "Ctrl+Shift+!",
            true,
            true,
            false,
            false,
            "exclam"
        ));
        assert!(matches_shortcut_combo(
            "Ctrl+/", true, false, false, false, "slash"
        ));
        assert!(matches_shortcut_combo(
            "Ctrl+.", true, false, false, false, "period"
        ));
        assert!(matches_shortcut_combo(
            "Alt+↑", false, false, true, false, "Up"
        ));
        assert!(matches_shortcut_combo(
            "Ctrl+Shift+Tab",
            true,
            true,
            false,
            false,
            "ISO_Left_Tab"
        ));
        assert!(matches_shortcut_combo(
            "F8", false, false, false, false, "F8"
        ));
        // Super held must not falsely match a non-Super shortcut
        assert!(!matches_shortcut_combo(
            "Ctrl+Shift+B",
            true,
            true,
            false,
            true,
            "b"
        ));
        assert!(!matches_shortcut_combo(
            "Ctrl+", true, false, false, false, ""
        ));
    }

    #[test]
    fn sanitizes_bettermarks_links_titles_and_remote_urls_on_save_while_preserving_safe_urls() {
        let (dir, mut store) = temp_store("sanitize-urls");
        let fake_jwt =
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJmYWtlLWJtIn0.fakeSigValue1234567890";

        let mut next = BetterMarksState::default();
        next.settings.bg =
            "url('https://alice:fakeBgPass@cdn.example.test/bg.jpg?access_token=fake_bg_tok&w=1920') center/cover no-repeat"
                .to_string();
        next.settings.favourites_bg = Some(
            "https://alice:fakeFavPass@cdn.example.test/fav.jpg?api_key=fake_fav_key&size=lg"
                .to_string(),
        );
        next.settings.custom_fonts.push(BetterMarksCustomFont {
            label: "Custom Sans".to_string(),
            family: "Custom Sans".to_string(),
            url: "https://bob:fakeFontPass@fonts.googleapis.com/css2?family=Inter:wght@400;700&token=fake_font_tok"
                .to_string(),
        });
        next.categories.push(BetterMarksCategory {
            id: "cat_sec".to_string(),
            name: "Links".to_string(),
            bg: Some(
                "https://cat:fakeCatPass@cdn.example.test/cat.png?X-Amz-Signature=deadbeef&v=2"
                    .to_string(),
            ),
            bg_asset_id: None,
            bg_public_id: None,
            bookmarks: vec![
                BetterMarksBookmark {
                    id: "bm_cred".to_string(),
                    name: "https://alice:fakePass99@docs.example.test/guide?page=2&access_token=fake_tok_123&sort=asc#section-2"
                        .to_string(),
                    url: "https://alice:fakePass99@docs.example.test/guide?page=2&access_token=fake_tok_123&sort=asc#section-2"
                        .to_string(),
                    pinned: true,
                },
                BetterMarksBookmark {
                    id: "bm_oauth".to_string(),
                    name: "App Dashboard".to_string(),
                    url: format!(
                        "https://app.example.test/oauth/callback?code=fake_code_987&state=fake_st&tab=home#id_token={fake_jwt}"
                    ),
                    pinned: false,
                },
                BetterMarksBookmark {
                    id: "bm_file".to_string(),
                    name: "Local Manual".to_string(),
                    url: "file:///home/user/docs/guide.html?view=print#chapter-3".to_string(),
                    pinned: false,
                },
                BetterMarksBookmark {
                    id: "bm_safe".to_string(),
                    name: "Video Note".to_string(),
                    url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s#comments".to_string(),
                    pinned: false,
                },
                BetterMarksBookmark {
                    id: "bm_legacy_text".to_string(),
                    name: "Legacy Note".to_string(),
                    url: "not-a-standard-url".to_string(),
                    pinned: false,
                },
            ],
        });

        store.save_state(next).expect("save sanitized state");

        let raw = fs::read_to_string(dir.join("state.json")).expect("read state.json");
        for secret in [
            "fakePass99",
            "fake_tok_123",
            "fake_code_987",
            "fake_st",
            fake_jwt,
            "fakeBgPass",
            "fake_bg_tok",
            "fakeFavPass",
            "fake_fav_key",
            "fakeFontPass",
            "fake_font_tok",
            "fakeCatPass",
            "deadbeef",
        ] {
            assert!(
                !raw.contains(secret),
                "state.json must not contain synthetic sensitive marker"
            );
        }

        let reloaded = BetterMarksStore::load_from_dir(dir.clone()).load_hydrated();
        assert_eq!(reloaded.categories.len(), 1);
        let bms = &reloaded.categories[0].bookmarks;
        assert_eq!(bms.len(), 5, "all existing bookmarks must be preserved");
        assert_eq!(
            bms[0].url,
            "https://docs.example.test/guide?page=2&sort=asc#section-2"
        );
        assert_eq!(
            bms[0].name,
            "https://docs.example.test/guide?page=2&sort=asc#section-2"
        );
        assert_eq!(
            bms[1].url,
            "https://app.example.test/oauth/callback?tab=home"
        );
        assert_eq!(bms[1].name, "App Dashboard");
        assert_eq!(
            bms[2].url,
            "file:///home/user/docs/guide.html?view=print#chapter-3"
        );
        assert_eq!(
            bms[3].url,
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s#comments"
        );
        assert_eq!(bms[4].url, "not-a-standard-url");
        assert_eq!(
            reloaded.settings.bg,
            "url('https://cdn.example.test/bg.jpg?w=1920') center/cover no-repeat"
        );
        assert_eq!(
            reloaded.settings.favourites_bg.as_deref(),
            Some("https://cdn.example.test/fav.jpg?size=lg")
        );
        assert_eq!(
            reloaded.settings.custom_fonts[0].url,
            "https://fonts.googleapis.com/css2?family=Inter%3Awght%40400%3B700"
        );
        assert_eq!(
            reloaded.categories[0].bg.as_deref(),
            Some("https://cdn.example.test/cat.png?v=2")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn loading_legacy_bettermarks_state_scrubs_secrets_without_deleting_bookmarks() {
        let (dir, _) = temp_store("legacy-load");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("state.json"),
            r#"{
              "version": 1,
              "categories": [
                {
                  "id": "cat_legacy",
                  "name": "Legacy",
                  "bookmarks": [
                    {
                      "id": "bm_1",
                      "name": "Internal Docs",
                      "url": "https://user:legacySecret@docs.example.test/start?page=1&api_key=legacy_api_key#intro",
                      "pinned": true
                    },
                    {
                      "id": "bm_2",
                      "name": "Local HTML",
                      "url": "file:///tmp/notes.html#top",
                      "pinned": false
                    }
                  ]
                }
              ]
            }"#,
        )
        .unwrap();

        let loaded = BetterMarksStore::load_from_dir(dir.clone()).load_hydrated();
        let bms = &loaded.categories[0].bookmarks;
        assert_eq!(bms.len(), 2);
        assert_eq!(bms[0].url, "https://docs.example.test/start?page=1#intro");
        assert_eq!(bms[0].name, "Internal Docs");
        assert_eq!(bms[1].url, "file:///tmp/notes.html#top");

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn save_state_creates_private_file_and_ignores_stale_tmp_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let (dir, mut store) = temp_store("priv-state");
        fs::create_dir_all(&dir).unwrap();
        let sentinel = dir.join("outside-sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::set_permissions(&sentinel, fs::Permissions::from_mode(0o644)).unwrap();

        let state_path = dir.join("state.json");
        let stale_tmp = state_path.with_extension("json.tmp");
        symlink(&sentinel, &stale_tmp).unwrap();

        let mut next = BetterMarksState::default();
        next.categories.push(BetterMarksCategory {
            id: "cat_priv".to_string(),
            name: "Private".to_string(),
            bg: None,
            bg_asset_id: None,
            bg_public_id: None,
            bookmarks: vec![BetterMarksBookmark {
                id: "bm_priv".to_string(),
                name: "Docs".to_string(),
                url: "https://example.org/docs".to_string(),
                pinned: false,
            }],
        });
        store.save_state(next.clone()).expect("save private state");

        let mode = fs::symlink_metadata(&state_path)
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
        let reloaded = BetterMarksStore::load_from_dir(dir.clone()).load_hydrated();
        assert_eq!(reloaded.categories.len(), 1);
        assert_eq!(
            reloaded.categories[0].bookmarks[0].url,
            "https://example.org/docs"
        );

        // Destination symlink refusal for state.json.
        fs::remove_file(&state_path).unwrap();
        symlink(&sentinel, &state_path).unwrap();
        assert!(store.save_state(next).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_svg_backgrounds_arbitrary_font_urls_and_enforces_state_bounds() {
        let dir = std::env::temp_dir().join(format!(
            "nimble-bm-sec-{}-{}",
            std::process::id(),
            BG_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut store = BetterMarksStore::load_from_dir(dir.clone());

        // Reject executable SVG data URL in save_background_data_url.
        assert!(
            store
                .save_background_data_url("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=", None)
                .is_err()
        );

        // Sanitize custom fonts (strip non-Google-Fonts and CSS breakout names) and SVG/breakout bg.
        let mut next = BetterMarksState::default();
        next.settings.bg = "data:image/svg+xml;base64,PHN2Zz4=".to_string();
        next.settings.modal_bg = Some("#fff; background: url(https://evil.test)".to_string());
        next.settings.custom_fonts = vec![
            BetterMarksCustomFont {
                label: "Good".to_string(),
                family: "Inter".to_string(),
                url: "https://fonts.googleapis.com/css2?family=Inter:wght@400;700&display=swap"
                    .to_string(),
            },
            BetterMarksCustomFont {
                label: "EvilHost".to_string(),
                family: "Evil".to_string(),
                url: "https://evil.example/evil.css?family=Evil".to_string(),
            },
            BetterMarksCustomFont {
                label: "EvilBreakout".to_string(),
                family: "Nunito'; } body { color: red } /*".to_string(),
                url: "https://fonts.googleapis.com/css2?family=Nunito&display=swap".to_string(),
            },
        ];
        store.save_state(next).expect("save sanitized state");
        let hydrated = store.load_hydrated();
        assert_eq!(hydrated.settings.bg, default_bg());
        assert_eq!(
            hydrated.settings.modal_bg.as_deref(),
            Some(default_bg().as_str())
        );
        assert_eq!(hydrated.settings.custom_fonts.len(), 1);
        assert_eq!(hydrated.settings.custom_fonts[0].family, "Inter");

        let _ = fs::remove_dir_all(&dir);
    }
}
