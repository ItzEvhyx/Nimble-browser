use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::fs::{self, File};
use std::hash::{BuildHasher, Hasher};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_CUSTOM_UPLOADS: usize = 5;
pub const MAX_WALLPAPER_FILE_BYTES: usize = 25 * 1024 * 1024;
pub const MAX_WALLPAPER_DIMENSION: u32 = 8192;
pub const MAX_WALLPAPER_PIXELS: u64 = 40_000_000;
const MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;
const THUMBNAIL_MAX_WIDTH: u32 = 360;
const THUMBNAIL_MAX_HEIGHT: u32 = 240;
const MANIFEST_VERSION: u32 = 1;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);
static RNG_SEED_SEQ: AtomicU64 = AtomicU64::new(1);

pub struct BundledWallpaper {
    pub id: &'static str,
    pub label: &'static str,
    pub filename: &'static str,
    pub bytes: &'static [u8],
}

pub const DEFAULT_WALLPAPERS: [BundledWallpaper; 10] = [
    BundledWallpaper {
        id: "default:wallpaper_imagepack5_15",
        label: "Pack 5 · 15",
        filename: "wallpaper_imagepack5_15.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack5_15.webp"),
    },
    BundledWallpaper {
        id: "default:wallpaper_imagepack5_7",
        label: "Pack 5 · 7",
        filename: "wallpaper_imagepack5_7.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack5_7.webp"),
    },
    BundledWallpaper {
        id: "default:wallpaper_imagepack5_2",
        label: "Pack 5 · 2",
        filename: "wallpaper_imagepack5_2.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack5_2.webp"),
    },
    BundledWallpaper {
        id: "default:wallpaper_imagepack4_15",
        label: "Pack 4 · 15",
        filename: "wallpaper_imagepack4_15.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack4_15.webp"),
    },
    BundledWallpaper {
        id: "default:wallpaper_imagepack4_8",
        label: "Pack 4 · 8",
        filename: "wallpaper_imagepack4_8.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack4_8.webp"),
    },
    BundledWallpaper {
        id: "default:wallpaper_imagepack3_19",
        label: "Pack 3 · 19",
        filename: "wallpaper_imagepack3_19.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack3_19.webp"),
    },
    BundledWallpaper {
        id: "default:wallpaper_imagepack3_13",
        label: "Pack 3 · 13",
        filename: "wallpaper_imagepack3_13.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack3_13.webp"),
    },
    BundledWallpaper {
        id: "default:wallpaper_imagepack3_5",
        label: "Pack 3 · 5",
        filename: "wallpaper_imagepack3_5.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack3_5.webp"),
    },
    BundledWallpaper {
        id: "default:wallpaper_imagepack4_12",
        label: "Pack 4 · 12",
        filename: "wallpaper_imagepack4_12.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack4_12.webp"),
    },
    BundledWallpaper {
        id: "default:wallpaper_imagepack3_3",
        label: "Pack 3 · 3",
        filename: "wallpaper_imagepack3_3.webp",
        bytes: include_bytes!("../assets/wallpapers/wallpaper_imagepack3_3.webp"),
    },
];

pub fn bundled_wallpaper_by_index(index: usize) -> Option<&'static BundledWallpaper> {
    DEFAULT_WALLPAPERS.get(index)
}

pub fn bundled_wallpaper_by_id(id: &str) -> Option<&'static BundledWallpaper> {
    DEFAULT_WALLPAPERS.iter().find(|entry| entry.id == id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum WallpaperMode {
    #[default]
    Defaults,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WallpaperSource {
    Default,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperAssetRef {
    pub id: String,
    pub source: WallpaperSource,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomWallpaperRecord {
    pub id: String,
    pub filename: String,
    pub added_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperSnapshot {
    pub mode: WallpaperMode,
    pub active_asset: Option<WallpaperAssetRef>,
    pub defaults_count: usize,
    pub recent_uploads: Vec<CustomWallpaperRecord>,
    pub selected_custom_id: Option<String>,
    pub draw_generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum WallpaperAction {
    UseDefaults,
    UploadCustom,
    SelectCustom { id: String },
    RemoveCustom { id: String },
    ClearCustomCache,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredCustomWallpaper {
    id: String,
    slug: String,
    ext: String,
    filename: String,
    added_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedWallpaperManifest {
    version: u32,
    mode: WallpaperMode,
    selected_custom_id: Option<String>,
    recent_uploads: Vec<StoredCustomWallpaper>,
}

pub struct PreparedWallpaperUpload {
    pub id: String,
    slug: String,
    ext: &'static str,
    pub filename: String,
    raw_bytes: Vec<u8>,
    thumb_bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallpaperMutationOutcome {
    pub switched_to_defaults: bool,
    pub active_asset_changed: bool,
}

pub struct WallpaperStore {
    root_dir: PathBuf,
    mode: WallpaperMode,
    selected_custom_id: Option<String>,
    recent_uploads: Vec<StoredCustomWallpaper>,
    default_thumb_cache: HashMap<&'static str, Vec<u8>>,
}

impl WallpaperStore {
    pub(crate) fn with_defaults(root_dir: PathBuf) -> Self {
        Self {
            root_dir,
            mode: WallpaperMode::Defaults,
            selected_custom_id: None,
            recent_uploads: Vec::new(),
            default_thumb_cache: HashMap::new(),
        }
    }

    pub fn load_from_dir(root_dir: PathBuf) -> Self {
        let mut store = Self::with_defaults(root_dir);

        let manifest_path = store.manifest_path();
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            return store;
        };
        let Ok(parsed) = serde_json::from_str::<PersistedWallpaperManifest>(&raw) else {
            return store;
        };
        if parsed.version != MANIFEST_VERSION {
            return store;
        }

        let mut seen = std::collections::HashSet::new();
        for item in parsed.recent_uploads {
            if store.recent_uploads.len() >= MAX_CUSTOM_UPLOADS {
                break;
            }
            if !is_valid_custom_slug(&item.slug) || !is_supported_ext(&item.ext) {
                continue;
            }
            let expected_id = format!("custom:{}", item.slug);
            if item.id != expected_id || !seen.insert(item.id.clone()) {
                continue;
            }
            let file_path = store.custom_file_path(&item.slug, &item.ext);
            if !file_path.is_file() {
                continue;
            }
            store.recent_uploads.push(StoredCustomWallpaper {
                id: item.id,
                slug: item.slug,
                ext: item.ext,
                filename: sanitize_display_filename(&item.filename, "wallpaper"),
                added_at_ms: item.added_at_ms,
            });
        }

        if parsed.mode == WallpaperMode::Custom
            && let Some(selected_id) = parsed.selected_custom_id
            && store.recent_uploads.iter().any(|u| u.id == selected_id)
        {
            store.mode = WallpaperMode::Custom;
            store.selected_custom_id = Some(selected_id);
        } else {
            store.mode = WallpaperMode::Defaults;
            store.selected_custom_id = None;
        }

        store
    }

    pub fn mode(&self) -> WallpaperMode {
        self.mode
    }

    pub fn defaults_count(&self) -> usize {
        DEFAULT_WALLPAPERS.len()
    }

    pub fn selected_custom_id(&self) -> Option<&str> {
        self.selected_custom_id.as_deref()
    }

    pub fn recent_upload_records(&self) -> Vec<CustomWallpaperRecord> {
        self.recent_uploads
            .iter()
            .map(|u| CustomWallpaperRecord {
                id: u.id.clone(),
                filename: u.filename.clone(),
                added_at_ms: u.added_at_ms,
            })
            .collect()
    }

    pub fn active_custom_asset(&self) -> Option<WallpaperAssetRef> {
        if self.mode != WallpaperMode::Custom {
            return None;
        }
        let selected_id = self.selected_custom_id.as_deref()?;
        let record = self.recent_uploads.iter().find(|u| u.id == selected_id)?;
        Some(WallpaperAssetRef {
            id: record.id.clone(),
            source: WallpaperSource::Custom,
            label: record.filename.clone(),
        })
    }

    pub fn read_asset(&mut self, id: &str, thumbnail: bool) -> Result<Vec<u8>, String> {
        if let Some(bundled) = bundled_wallpaper_by_id(id) {
            if !thumbnail {
                return Ok(bundled.bytes.to_vec());
            }
            if let Some(cached) = self.default_thumb_cache.get(bundled.id) {
                return Ok(cached.clone());
            }
            let thumb = generate_thumbnail_from_bytes(bundled.bytes, ImageFormat::WebP)
                .unwrap_or_else(|_| bundled.bytes.to_vec());
            self.default_thumb_cache.insert(bundled.id, thumb.clone());
            return Ok(thumb);
        }

        let record = self
            .recent_uploads
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| "wallpaper asset not found".to_string())?;

        if thumbnail {
            let thumb_path = self.custom_thumb_path(&record.slug);
            if let Ok(bytes) = fs::read(&thumb_path)
                && !bytes.is_empty()
            {
                return Ok(bytes);
            }
        }

        let file_path = self.custom_file_path(&record.slug, &record.ext);
        fs::read(&file_path).map_err(|err| format!("failed to read wallpaper asset: {err}"))
    }

    pub fn import_prepared(
        &mut self,
        prepared: PreparedWallpaperUpload,
        added_at_ms: u64,
    ) -> Result<WallpaperMutationOutcome, String> {
        let prev_mode = self.mode;
        let prev_selected = self.selected_custom_id.clone();

        let file_path = self.custom_file_path(&prepared.slug, prepared.ext);
        let thumb_path = self.custom_thumb_path(&prepared.slug);
        let file_existed = file_path.exists();
        let thumb_existed = thumb_path.exists();

        if !file_existed {
            write_file_atomic(&file_path, &prepared.raw_bytes)
                .map_err(|err| format!("failed to store wallpaper image: {err}"))?;
        }
        if !thumb_existed && let Err(err) = write_file_atomic(&thumb_path, &prepared.thumb_bytes) {
            if !file_existed {
                let _ = fs::remove_file(&file_path);
            }
            return Err(format!("failed to store wallpaper thumbnail: {err}"));
        }

        let mut next_uploads: Vec<StoredCustomWallpaper> = self
            .recent_uploads
            .iter()
            .filter(|item| item.id != prepared.id)
            .cloned()
            .collect();
        next_uploads.insert(
            0,
            StoredCustomWallpaper {
                id: prepared.id.clone(),
                slug: prepared.slug.clone(),
                ext: prepared.ext.to_string(),
                filename: prepared.filename,
                added_at_ms,
            },
        );
        let evicted: Vec<StoredCustomWallpaper> = if next_uploads.len() > MAX_CUSTOM_UPLOADS {
            next_uploads.split_off(MAX_CUSTOM_UPLOADS)
        } else {
            Vec::new()
        };

        let next_manifest = PersistedWallpaperManifest {
            version: MANIFEST_VERSION,
            mode: WallpaperMode::Custom,
            selected_custom_id: Some(prepared.id.clone()),
            recent_uploads: next_uploads.clone(),
        };

        if let Err(err) = self.write_manifest_atomic(&next_manifest) {
            if !file_existed {
                let _ = fs::remove_file(&file_path);
            }
            if !thumb_existed {
                let _ = fs::remove_file(&thumb_path);
            }
            return Err(err);
        }

        self.mode = WallpaperMode::Custom;
        self.selected_custom_id = Some(prepared.id.clone());
        self.recent_uploads = next_uploads;

        for old in evicted {
            if !self.recent_uploads.iter().any(|u| u.slug == old.slug) {
                let _ = fs::remove_file(self.custom_file_path(&old.slug, &old.ext));
                let _ = fs::remove_file(self.custom_thumb_path(&old.slug));
            }
        }

        let active_asset_changed =
            prev_mode != WallpaperMode::Custom || prev_selected.as_deref() != Some(&prepared.id);
        Ok(WallpaperMutationOutcome {
            switched_to_defaults: false,
            active_asset_changed,
        })
    }

    pub fn use_defaults(&mut self) -> Result<WallpaperMutationOutcome, String> {
        if self.mode == WallpaperMode::Defaults && self.selected_custom_id.is_none() {
            return Ok(WallpaperMutationOutcome {
                switched_to_defaults: false,
                active_asset_changed: false,
            });
        }
        let next_manifest = PersistedWallpaperManifest {
            version: MANIFEST_VERSION,
            mode: WallpaperMode::Defaults,
            selected_custom_id: None,
            recent_uploads: self.recent_uploads.clone(),
        };
        self.write_manifest_atomic(&next_manifest)?;
        self.mode = WallpaperMode::Defaults;
        self.selected_custom_id = None;
        Ok(WallpaperMutationOutcome {
            switched_to_defaults: true,
            active_asset_changed: true,
        })
    }

    pub fn select_custom(&mut self, id: &str) -> Result<WallpaperMutationOutcome, String> {
        let Some(record) = self.recent_uploads.iter().find(|entry| entry.id == id) else {
            return Err("selected custom wallpaper was not found".to_string());
        };
        if !self.custom_file_path(&record.slug, &record.ext).is_file() {
            return Err("selected custom wallpaper file is unavailable".to_string());
        }
        let active_asset_changed =
            self.mode != WallpaperMode::Custom || self.selected_custom_id.as_deref() != Some(id);
        if !active_asset_changed {
            return Ok(WallpaperMutationOutcome {
                switched_to_defaults: false,
                active_asset_changed: false,
            });
        }

        let next_manifest = PersistedWallpaperManifest {
            version: MANIFEST_VERSION,
            mode: WallpaperMode::Custom,
            selected_custom_id: Some(id.to_string()),
            recent_uploads: self.recent_uploads.clone(),
        };
        self.write_manifest_atomic(&next_manifest)?;
        self.mode = WallpaperMode::Custom;
        self.selected_custom_id = Some(id.to_string());
        Ok(WallpaperMutationOutcome {
            switched_to_defaults: false,
            active_asset_changed: true,
        })
    }

    pub fn remove_custom(&mut self, id: &str) -> Result<WallpaperMutationOutcome, String> {
        let Some(pos) = self.recent_uploads.iter().position(|entry| entry.id == id) else {
            return Ok(WallpaperMutationOutcome {
                switched_to_defaults: false,
                active_asset_changed: false,
            });
        };

        let mut next_uploads = self.recent_uploads.clone();
        let removed = next_uploads.remove(pos);
        let was_active =
            self.mode == WallpaperMode::Custom && self.selected_custom_id.as_deref() == Some(id);
        let next_mode = if was_active {
            WallpaperMode::Defaults
        } else {
            self.mode
        };
        let next_selected = if self.selected_custom_id.as_deref() == Some(id) {
            None
        } else {
            self.selected_custom_id.clone()
        };

        let next_manifest = PersistedWallpaperManifest {
            version: MANIFEST_VERSION,
            mode: next_mode,
            selected_custom_id: next_selected.clone(),
            recent_uploads: next_uploads.clone(),
        };
        self.write_manifest_atomic(&next_manifest)?;

        self.mode = next_mode;
        self.selected_custom_id = next_selected;
        self.recent_uploads = next_uploads;

        let _ = fs::remove_file(self.custom_file_path(&removed.slug, &removed.ext));
        let _ = fs::remove_file(self.custom_thumb_path(&removed.slug));

        Ok(WallpaperMutationOutcome {
            switched_to_defaults: was_active,
            active_asset_changed: was_active,
        })
    }

    pub fn clear_custom_cache(&mut self) -> Result<WallpaperMutationOutcome, String> {
        let was_custom = self.mode == WallpaperMode::Custom;
        let removed = self.recent_uploads.clone();

        let next_manifest = PersistedWallpaperManifest {
            version: MANIFEST_VERSION,
            mode: WallpaperMode::Defaults,
            selected_custom_id: None,
            recent_uploads: Vec::new(),
        };
        self.write_manifest_atomic(&next_manifest)?;

        self.mode = WallpaperMode::Defaults;
        self.selected_custom_id = None;
        self.recent_uploads.clear();

        for item in removed {
            let _ = fs::remove_file(self.custom_file_path(&item.slug, &item.ext));
            let _ = fs::remove_file(self.custom_thumb_path(&item.slug));
        }
        // Best-effort cleanup of any stale cache files in managed subdirectories.
        for subdir in [self.files_dir(), self.thumbs_dir()] {
            if let Ok(entries) = fs::read_dir(&subdir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() {
                        let _ = fs::remove_file(path);
                    }
                }
            }
        }

        Ok(WallpaperMutationOutcome {
            switched_to_defaults: was_custom,
            active_asset_changed: was_custom,
        })
    }

    pub fn count_custom_since(&self, cutoff_ms: Option<u64>) -> usize {
        match cutoff_ms {
            None => self.recent_uploads.len(),
            Some(cutoff) => self
                .recent_uploads
                .iter()
                .filter(|item| item.added_at_ms >= cutoff)
                .count(),
        }
    }

    pub fn clear_custom_since(
        &mut self,
        cutoff_ms: Option<u64>,
    ) -> Result<(usize, WallpaperMutationOutcome), String> {
        let Some(cutoff) = cutoff_ms else {
            let count = self.recent_uploads.len();
            let outcome = self.clear_custom_cache()?;
            return Ok((count, outcome));
        };
        let ids_to_remove: Vec<String> = self
            .recent_uploads
            .iter()
            .filter(|item| item.added_at_ms >= cutoff)
            .map(|item| item.id.clone())
            .collect();
        let count = ids_to_remove.len();
        let mut combined = WallpaperMutationOutcome {
            switched_to_defaults: false,
            active_asset_changed: false,
        };
        for id in ids_to_remove {
            let out = self.remove_custom(&id)?;
            combined.switched_to_defaults |= out.switched_to_defaults;
            combined.active_asset_changed |= out.active_asset_changed;
        }
        Ok((count, combined))
    }

    fn manifest_path(&self) -> PathBuf {
        self.root_dir.join("manifest.json")
    }

    fn files_dir(&self) -> PathBuf {
        self.root_dir.join("files")
    }

    fn thumbs_dir(&self) -> PathBuf {
        self.root_dir.join("thumbs")
    }

    fn custom_file_path(&self, slug: &str, ext: &str) -> PathBuf {
        self.files_dir().join(format!("{slug}.{ext}"))
    }

    fn custom_thumb_path(&self, slug: &str) -> PathBuf {
        self.thumbs_dir().join(format!("{slug}.jpg"))
    }

    fn write_manifest_atomic(&self, manifest: &PersistedWallpaperManifest) -> Result<(), String> {
        let payload = serde_json::to_vec_pretty(manifest)
            .map_err(|err| format!("failed to serialize wallpaper manifest: {err}"))?;
        write_file_atomic(&self.manifest_path(), &payload)
            .map_err(|err| format!("failed to persist wallpaper manifest: {err}"))
    }
}

pub fn prepare_custom_upload_from_path(path: &Path) -> Result<PreparedWallpaperUpload, String> {
    let file = File::open(path).map_err(|err| format!("could not open selected image: {err}"))?;
    let mut bytes = Vec::new();
    let limit = (MAX_WALLPAPER_FILE_BYTES as u64).saturating_add(1);
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("could not read selected image: {err}"))?;
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wallpaper");
    prepare_custom_upload_bytes(filename, bytes)
}

pub fn prepare_custom_upload_bytes(
    filename: &str,
    bytes: Vec<u8>,
) -> Result<PreparedWallpaperUpload, String> {
    if bytes.is_empty() {
        return Err("Selected image file is empty.".to_string());
    }
    if bytes.len() > MAX_WALLPAPER_FILE_BYTES {
        return Err("Image is too large (maximum 25 MB).".to_string());
    }

    let format = image::guess_format(&bytes)
        .map_err(|_| "Unsupported image format. Choose a PNG, JPEG, or WebP image.".to_string())?;
    let ext = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::WebP => "webp",
        _ => {
            return Err("Unsupported image format. Choose a PNG, JPEG, or WebP image.".to_string());
        }
    };

    let mut dim_reader = ImageReader::with_format(Cursor::new(&bytes), format);
    dim_reader.limits(decode_limits());
    let (width, height) = dim_reader
        .into_dimensions()
        .map_err(|_| "Selected image could not be decoded.".to_string())?;
    validate_dimensions(width, height)?;

    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    reader.limits(decode_limits());
    let decoded = reader
        .decode()
        .map_err(|_| "Selected image is corrupted or could not be decoded.".to_string())?;
    validate_dimensions(decoded.width(), decoded.height())?;

    let thumb_bytes = encode_thumbnail(&decoded)?;
    let hash_hex = sha256_hex(&bytes);
    let slug = hash_hex[..24].to_string();
    let id = format!("custom:{slug}");
    let clean_name = sanitize_display_filename(filename, &format!("wallpaper.{ext}"));

    Ok(PreparedWallpaperUpload {
        id,
        slug,
        ext,
        filename: clean_name,
        raw_bytes: bytes,
        thumb_bytes,
    })
}

fn decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_WALLPAPER_DIMENSION);
    limits.max_image_height = Some(MAX_WALLPAPER_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    limits
}

fn validate_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("Selected image has invalid dimensions.".to_string());
    }
    if width > MAX_WALLPAPER_DIMENSION || height > MAX_WALLPAPER_DIMENSION {
        return Err(format!(
            "Image dimensions exceed maximum supported size ({MAX_WALLPAPER_DIMENSION}px)."
        ));
    }
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if pixels > MAX_WALLPAPER_PIXELS {
        return Err("Image resolution exceeds maximum supported pixel limit.".to_string());
    }
    Ok(())
}

fn generate_thumbnail_from_bytes(bytes: &[u8], format: ImageFormat) -> Result<Vec<u8>, String> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(decode_limits());
    let decoded = reader
        .decode()
        .map_err(|err| format!("failed to decode thumbnail source: {err}"))?;
    encode_thumbnail(&decoded)
}

fn encode_thumbnail(decoded: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let thumb = decoded
        .thumbnail(THUMBNAIL_MAX_WIDTH, THUMBNAIL_MAX_HEIGHT)
        .to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 82)
        .encode_image(&thumb)
        .map_err(|err| format!("failed to encode wallpaper thumbnail: {err}"))?;
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct WallpaperWindowState {
    rng_state: u64,
    deck: Vec<usize>,
    last_default_index: Option<usize>,
    current_default_index: Option<usize>,
    draw_generation: u64,
    last_observed_blank_tab: Option<u64>,
}

impl WallpaperWindowState {
    pub fn new(window_label: &str) -> Self {
        Self::with_seed(derive_window_seed(window_label))
    }

    pub fn with_seed(seed: u64) -> Self {
        let mut state = Self {
            rng_state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
            deck: Vec::new(),
            last_default_index: None,
            current_default_index: None,
            draw_generation: 0,
            last_observed_blank_tab: None,
        };
        state.draw_next_default();
        state
    }

    pub fn initialize_for_active_page(
        &mut self,
        active_tab_id: u64,
        is_new_tab: bool,
        mode: WallpaperMode,
    ) {
        self.last_observed_blank_tab = is_new_tab.then_some(active_tab_id);
        if mode == WallpaperMode::Defaults && self.current_default_index.is_none() {
            self.draw_next_default();
        }
    }

    pub fn observe_active_page(
        &mut self,
        active_tab_id: u64,
        is_new_tab: bool,
        mode: WallpaperMode,
    ) -> bool {
        if !is_new_tab {
            self.last_observed_blank_tab = None;
            return false;
        }
        let entered_new_blank = self.last_observed_blank_tab != Some(active_tab_id);
        self.last_observed_blank_tab = Some(active_tab_id);
        if mode == WallpaperMode::Defaults
            && (entered_new_blank || self.current_default_index.is_none())
        {
            self.draw_next_default();
            return true;
        }
        false
    }

    pub fn on_switched_to_defaults(&mut self) {
        self.draw_next_default();
    }

    pub fn on_custom_selection_changed(&mut self) {
        self.draw_generation = self.draw_generation.saturating_add(1);
    }

    pub fn draw_next_default(&mut self) -> Option<usize> {
        let count = DEFAULT_WALLPAPERS.len();
        if count == 0 {
            self.current_default_index = None;
            return None;
        }
        if self.deck.is_empty() {
            let mut next_deck: Vec<usize> = (0..count).collect();
            for i in (1..count).rev() {
                let j = (self.next_u64() as usize) % (i + 1);
                next_deck.swap(i, j);
            }
            // Items are popped from the back, so ensure deck.last() != last_default_index.
            if count > 1 && next_deck.last().copied() == self.last_default_index {
                next_deck.swap(0, count - 1);
            }
            self.deck = next_deck;
        }
        let drawn = self.deck.pop()?;
        self.current_default_index = Some(drawn);
        self.last_default_index = Some(drawn);
        self.draw_generation = self.draw_generation.saturating_add(1);
        Some(drawn)
    }

    pub fn snapshot(&self, store: &WallpaperStore) -> WallpaperSnapshot {
        let active_asset = match store.mode() {
            WallpaperMode::Custom => store.active_custom_asset().or_else(|| {
                self.current_default_index
                    .and_then(bundled_wallpaper_by_index)
                    .or_else(|| DEFAULT_WALLPAPERS.first())
                    .map(|entry| WallpaperAssetRef {
                        id: entry.id.to_string(),
                        source: WallpaperSource::Default,
                        label: entry.label.to_string(),
                    })
            }),
            WallpaperMode::Defaults => self
                .current_default_index
                .and_then(bundled_wallpaper_by_index)
                .or_else(|| DEFAULT_WALLPAPERS.first())
                .map(|entry| WallpaperAssetRef {
                    id: entry.id.to_string(),
                    source: WallpaperSource::Default,
                    label: entry.label.to_string(),
                }),
        };

        WallpaperSnapshot {
            mode: store.mode(),
            active_asset,
            defaults_count: store.defaults_count(),
            recent_uploads: store.recent_upload_records(),
            selected_custom_id: store.selected_custom_id().map(str::to_string),
            draw_generation: self.draw_generation,
        }
    }

    fn next_u64(&mut self) -> u64 {
        // SplitMix64 step
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn derive_window_seed(window_label: &str) -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    hasher.write_u128(nanos);
    hasher.write_u32(std::process::id());
    hasher.write_u64(RNG_SEED_SEQ.fetch_add(1, Ordering::Relaxed));
    hasher.write(window_label.as_bytes());
    hasher.finish()
}

fn is_valid_custom_slug(slug: &str) -> bool {
    slug.len() == 24 && slug.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_supported_ext(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "webp")
}

fn sanitize_display_filename(raw: &str, fallback: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(raw);
    let cleaned: String = base
        .trim()
        .chars()
        .filter(|c| !c.is_control() && *c != '/' && *c != '\\')
        .take(120)
        .collect();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("target path has no parent directory"))?;
    fs::create_dir_all(parent)?;
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.tmp-{}-{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("nimble"),
        std::process::id(),
        seq
    );
    let tmp_path = parent.join(tmp_name);
    let mut file = File::create_new(&tmp_path)?;
    let write_res = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn sha256_hex(data: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(data).iter() {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::png::PngEncoder;
    use image::{ImageEncoder, Rgb, RgbImage};
    use std::collections::HashSet;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nimble-wp-test-{name}-{}-{}",
            std::process::id(),
            TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_png_bytes(width: u32, height: u32, seed: u8) -> Vec<u8> {
        let img = RgbImage::from_fn(width, height, |x, y| {
            Rgb([
                seed.wrapping_add(x as u8),
                seed.wrapping_mul(3).wrapping_add(y as u8),
                seed.wrapping_add((x ^ y) as u8),
            ])
        });
        let mut buf = Vec::new();
        PngEncoder::new(&mut buf)
            .write_image(&img, width, height, image::ExtendedColorType::Rgb8)
            .unwrap();
        buf
    }

    fn make_jpeg_bytes(width: u32, height: u32, seed: u8) -> Vec<u8> {
        let img = RgbImage::from_fn(width, height, |x, y| {
            Rgb([seed.wrapping_add(x as u8), seed, y as u8])
        });
        let mut buf = Vec::new();
        JpegEncoder::new_with_quality(&mut buf, 85)
            .encode_image(&img)
            .unwrap();
        buf
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn bundled_manifest_has_all_ten_offline_webp_assets() {
        assert_eq!(DEFAULT_WALLPAPERS.len(), 10);
        let mut ids = HashSet::new();
        for entry in &DEFAULT_WALLPAPERS {
            assert!(ids.insert(entry.id), "duplicate id {}", entry.id);
            assert!(entry.bytes.len() > 12, "non-empty asset {}", entry.filename);
            assert_eq!(
                image::guess_format(entry.bytes).ok(),
                Some(ImageFormat::WebP),
                "asset {} should be valid WebP",
                entry.filename
            );
        }
    }

    #[test]
    fn shuffled_cycle_covers_all_defaults_without_immediate_repeat() {
        let mut win = WallpaperWindowState::with_seed(42);
        let mut last = win.current_default_index.expect("initial draw");
        for _cycle in 0..5 {
            let mut seen = HashSet::new();
            seen.insert(last);
            for _ in 1..DEFAULT_WALLPAPERS.len() {
                let next = win.draw_next_default().unwrap();
                assert_ne!(next, last, "must never repeat immediately");
                seen.insert(next);
                last = next;
            }
            assert_eq!(
                seen.len(),
                DEFAULT_WALLPAPERS.len(),
                "each cycle must visit all 10 defaults"
            );
            // Cross cycle boundary and ensure no immediate repeat.
            let boundary_next = win.draw_next_default().unwrap();
            assert_ne!(
                boundary_next, last,
                "cycle boundary must not repeat last wallpaper"
            );
            last = boundary_next;
        }
    }

    #[test]
    fn blank_tab_transition_rules_hold_steady_and_draw_on_entry_or_return() {
        let dir = unique_temp_dir("transitions");
        let store = WallpaperStore::load_from_dir(dir.clone());
        let mut win = WallpaperWindowState::with_seed(99);
        win.initialize_for_active_page(0, true, store.mode());
        let gen0 = win.snapshot(&store).draw_generation;
        let asset0 = win.snapshot(&store).active_asset;

        // Rerenders / resizes / picker interactions on the same blank tab keep image stable.
        assert!(!win.observe_active_page(0, true, store.mode()));
        assert_eq!(win.snapshot(&store).draw_generation, gen0);
        assert_eq!(win.snapshot(&store).active_asset, asset0);

        // Switching to a different blank tab draws once.
        assert!(win.observe_active_page(1, true, store.mode()));
        let gen1 = win.snapshot(&store).draw_generation;
        let asset1 = win.snapshot(&store).active_asset;
        assert_eq!(gen1, gen0 + 1);
        assert_ne!(asset1, asset0);

        // Leaving to a web tab does not draw; returning to blank tab 1 draws again.
        assert!(!win.observe_active_page(1, false, store.mode()));
        assert_eq!(win.snapshot(&store).draw_generation, gen1);
        assert!(win.observe_active_page(1, true, store.mode()));
        let gen2 = win.snapshot(&store).draw_generation;
        let asset2 = win.snapshot(&store).active_asset;
        assert_eq!(gen2, gen1 + 1);
        assert_ne!(asset2, asset1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_raster_formats_and_bounds() {
        assert!(prepare_custom_upload_bytes("ok.png", make_png_bytes(16, 16, 1)).is_ok());
        assert!(prepare_custom_upload_bytes("ok.jpg", make_jpeg_bytes(16, 16, 2)).is_ok());
        assert!(
            prepare_custom_upload_bytes("ok.webp", DEFAULT_WALLPAPERS[0].bytes.to_vec()).is_ok()
        );

        // Reject empty, text/SVG, and truncated PNG bytes.
        assert!(prepare_custom_upload_bytes("empty.png", vec![]).is_err());
        assert!(
            prepare_custom_upload_bytes(
                "vector.svg",
                b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec()
            )
            .is_err()
        );
        let valid_png = make_png_bytes(32, 32, 7);
        assert!(prepare_custom_upload_bytes("truncated.png", valid_png[..24].to_vec()).is_err());
        // Reject oversized dimensions without decoding.
        assert!(validate_dimensions(MAX_WALLPAPER_DIMENSION + 1, 100).is_err());
        assert!(validate_dimensions(7000, 7000).is_err());
        assert!(validate_dimensions(0, 100).is_err());
    }

    #[test]
    fn custom_import_deduplicates_persists_evicts_at_six_and_restores_defaults_on_remove() {
        let dir = unique_temp_dir("cache");
        let mut store = WallpaperStore::load_from_dir(dir.clone());

        let mut imported_ids = Vec::new();
        for i in 0..6u8 {
            let prep = prepare_custom_upload_bytes(
                &format!("img-{i}.png"),
                make_png_bytes(24, 24, i * 17 + 1),
            )
            .unwrap();
            let id = prep.id.clone();
            store.import_prepared(prep, 1000 + u64::from(i)).unwrap();
            imported_ids.push(id);
        }

        // Max 5 retained, newest-first; oldest (index 0) evicted from list and disk.
        assert_eq!(store.recent_upload_records().len(), MAX_CUSTOM_UPLOADS);
        assert_eq!(store.recent_upload_records()[0].id, imported_ids[5]);
        assert!(
            !store
                .recent_upload_records()
                .iter()
                .any(|u| u.id == imported_ids[0])
        );
        assert!(store.read_asset(&imported_ids[0], false).is_err());
        assert!(store.read_asset(&imported_ids[5], false).is_ok());
        assert!(store.read_asset(&imported_ids[5], true).is_ok());

        // Deduplicating an existing upload moves it to front without changing count.
        let dup =
            prepare_custom_upload_bytes("renamed.png", make_png_bytes(24, 24, 2 * 17 + 1)).unwrap();
        assert_eq!(dup.id, imported_ids[2]);
        store.import_prepared(dup, 9999).unwrap();
        assert_eq!(store.recent_upload_records().len(), MAX_CUSTOM_UPLOADS);
        assert_eq!(store.recent_upload_records()[0].id, imported_ids[2]);
        assert_eq!(store.selected_custom_id(), Some(imported_ids[2].as_str()));

        // Persistence across reload.
        let reloaded = WallpaperStore::load_from_dir(dir.clone());
        assert_eq!(reloaded.mode(), WallpaperMode::Custom);
        assert_eq!(
            reloaded.selected_custom_id(),
            Some(imported_ids[2].as_str())
        );
        assert_eq!(reloaded.recent_upload_records().len(), MAX_CUSTOM_UPLOADS);

        // Removing the active custom wallpaper falls back to defaults.
        let outcome = store.remove_custom(&imported_ids[2]).unwrap();
        assert!(outcome.switched_to_defaults);
        assert_eq!(store.mode(), WallpaperMode::Defaults);
        assert_eq!(store.selected_custom_id(), None);
        assert_eq!(store.recent_upload_records().len(), MAX_CUSTOM_UPLOADS - 1);

        // Clearing custom cache deletes remaining uploads.
        store.select_custom(&imported_ids[5]).unwrap();
        let cleared = store.clear_custom_cache().unwrap();
        assert!(cleared.switched_to_defaults);
        assert_eq!(store.mode(), WallpaperMode::Defaults);
        assert!(store.recent_upload_records().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deserializes_wallpaper_action_contract() {
        assert_eq!(
            serde_json::from_str::<WallpaperAction>(r#"{"kind":"use-defaults"}"#).unwrap(),
            WallpaperAction::UseDefaults
        );
        assert_eq!(
            serde_json::from_str::<WallpaperAction>(r#"{"kind":"use-defaults","id":null}"#)
                .unwrap(),
            WallpaperAction::UseDefaults
        );
        assert_eq!(
            serde_json::from_str::<WallpaperAction>(r#"{"kind":"upload-custom"}"#).unwrap(),
            WallpaperAction::UploadCustom
        );
        assert_eq!(
            serde_json::from_str::<WallpaperAction>(
                r#"{"kind":"select-custom","id":"custom:123"}"#
            )
            .unwrap(),
            WallpaperAction::SelectCustom {
                id: "custom:123".to_string()
            }
        );
        assert_eq!(
            serde_json::from_str::<WallpaperAction>(
                r#"{"kind":"remove-custom","id":"custom:123"}"#
            )
            .unwrap(),
            WallpaperAction::RemoveCustom {
                id: "custom:123".to_string()
            }
        );
        assert_eq!(
            serde_json::from_str::<WallpaperAction>(r#"{"kind":"clear-custom-cache"}"#).unwrap(),
            WallpaperAction::ClearCustomCache
        );
    }

    #[test]
    fn keeps_storage_atomic_when_manifest_write_fails() {
        let dir = unique_temp_dir("atomic-rollback");
        let mut store = WallpaperStore::load_from_dir(dir.clone());
        let first = prepare_custom_upload_bytes("first.png", make_png_bytes(16, 16, 11)).unwrap();
        let first_id = first.id.clone();
        store.import_prepared(first, 100).unwrap();

        // Force manifest rename failure by replacing manifest.json with a non-empty directory.
        let manifest_path = dir.join("manifest.json");
        fs::remove_file(&manifest_path).unwrap();
        fs::create_dir_all(manifest_path.join("blocker")).unwrap();

        let second = prepare_custom_upload_bytes("second.png", make_png_bytes(16, 16, 77)).unwrap();
        let second_slug = second.slug.clone();
        assert!(store.import_prepared(second, 200).is_err());

        // Existing in-memory state must remain untouched and newly written files rolled back.
        assert_eq!(store.selected_custom_id(), Some(first_id.as_str()));
        assert_eq!(store.recent_upload_records().len(), 1);
        assert!(
            !dir.join("files")
                .join(format!("{second_slug}.png"))
                .exists()
        );
        assert!(
            !dir.join("thumbs")
                .join(format!("{second_slug}.jpg"))
                .exists()
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
