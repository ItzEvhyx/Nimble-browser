use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::extensions::is_safe_asset_id;
use crate::wallpapers::write_file_atomic;

pub const BETTERMARKS_EXT_ID: &str = "bettermarks";
const STATE_VERSION: u32 = 1;
const MAX_BG_BYTES: usize = 15 * 1024 * 1024;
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
    "#ffffff".to_string()
}

fn default_font() -> String {
    "'Nunito', sans-serif".to_string()
}

fn default_bg() -> String {
    "linear-gradient(135deg, #1a1a2e, #16213e)".to_string()
}

fn default_bg_type() -> String {
    "gradient".to_string()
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

        let state = fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<BetterMarksState>(&raw).ok())
            .unwrap_or_default();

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
        let json = serde_json::to_vec_pretty(&next)
            .map_err(|err| format!("failed to serialize BetterMarks state: {err}"))?;
        if let Some(parent) = self.state_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("failed to create BetterMarks directory: {err}"))?;
        }
        write_file_atomic(&self.state_path, &json)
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
        let header = &data_url[..comma];
        if !header.starts_with("data:image/") || !header.contains(";base64") {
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
}
