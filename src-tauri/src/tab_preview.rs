use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{GenericImageView, RgbImage};
use serde::Serialize;

/// Target thumbnail dimensions (16:10 aspect ratio, Retina-crisp at ~240–276 CSS px width).
pub const THUMBNAIL_WIDTH: u32 = 480;
pub const THUMBNAIL_HEIGHT: u32 = 300;
const THUMBNAIL_JPEG_QUALITY: u8 = 76;
const MAX_CACHED_THUMBNAILS: usize = 24;
pub const THUMBNAIL_FRESH_TTL: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabHoverPreviewData {
    pub tab_id: u64,
    pub thumbnail_data_url: Option<String>,
    pub memory_bytes: Option<u64>,
    pub memory_shared_tabs: u32,
    pub memory_is_estimated: bool,
    pub is_sleeping: bool,
    pub is_playing_audio: bool,
}

#[derive(Debug, Clone)]
pub struct CachedThumbnail {
    pub url: String,
    pub data_url: String,
    pub captured_at: Instant,
    last_access: u64,
}

#[derive(Default)]
struct TabPreviewCache {
    entries: HashMap<u64, CachedThumbnail>,
    access_seq: u64,
    pending: HashMap<u64, (u64, String)>,
}

impl TabPreviewCache {
    fn touch(&mut self) -> u64 {
        self.access_seq = self.access_seq.wrapping_add(1);
        self.access_seq
    }

    fn store(&mut self, tab_id: u64, url: String, data_url: String) {
        let seq = self.touch();
        self.entries.insert(
            tab_id,
            CachedThumbnail {
                url,
                data_url,
                captured_at: Instant::now(),
                last_access: seq,
            },
        );
        while self.entries.len() > MAX_CACHED_THUMBNAILS {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_access)
                .map(|(&id, _)| id);
            if let Some(evict_id) = oldest {
                self.entries.remove(&evict_id);
            } else {
                break;
            }
        }
    }

    fn get(&mut self, tab_id: u64) -> Option<CachedThumbnail> {
        let seq = self.touch();
        let entry = self.entries.get_mut(&tab_id)?;
        entry.last_access = seq;
        Some(entry.clone())
    }

    fn remove(&mut self, tab_id: u64) {
        self.entries.remove(&tab_id);
        self.pending.remove(&tab_id);
    }

    fn invalidate_if_url_changed(&mut self, tab_id: u64, next_url: &str) {
        let should_drop = self.entries.get(&tab_id).is_some_and(|entry| {
            normalized_preview_url(&entry.url) != normalized_preview_url(next_url)
        });
        if should_drop {
            self.entries.remove(&tab_id);
        }
        if self
            .pending
            .get(&tab_id)
            .is_some_and(|(_, url)| normalized_preview_url(url) != normalized_preview_url(next_url))
        {
            self.pending.remove(&tab_id);
        }
    }
}

fn normalized_preview_url(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed.split('#').next().unwrap_or(trimmed)
}

fn preview_cache() -> &'static Mutex<TabPreviewCache> {
    static CACHE: OnceLock<Mutex<TabPreviewCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(TabPreviewCache::default()))
}

/// A capture must still belong to the same navigation and open tab when it finishes.
/// Beginning a newer capture supersedes an older one, even if callbacks complete out of order.
pub struct CaptureTicket {
    tab_id: u64,
    url: String,
    seq: u64,
}

impl CaptureTicket {
    pub fn finish(self, data_url: Option<String>) -> Option<String> {
        let mut cache = preview_cache().lock().ok()?;
        if cache.pending.get(&self.tab_id).map(|(seq, _)| *seq) != Some(self.seq) {
            return None;
        }
        cache.pending.remove(&self.tab_id);
        if let Some(ref data_url) = data_url {
            cache.store(self.tab_id, self.url.clone(), data_url.clone());
        }
        data_url
    }
}

impl Drop for CaptureTicket {
    fn drop(&mut self) {
        if let Ok(mut cache) = preview_cache().lock()
            && cache.pending.get(&self.tab_id).map(|(seq, _)| *seq) == Some(self.seq)
        {
            cache.pending.remove(&self.tab_id);
        }
    }
}

pub fn begin_capture(tab_id: u64, url: String) -> CaptureTicket {
    let mut cache = preview_cache()
        .lock()
        .expect("tab preview cache lock poisoned");
    let seq = cache.touch();
    cache.pending.insert(tab_id, (seq, url.clone()));
    CaptureTicket { tab_id, url, seq }
}

pub fn get_cached_thumbnail(tab_id: u64, current_url: &str) -> Option<CachedThumbnail> {
    let entry = preview_cache().lock().ok()?.get(tab_id)?;
    (normalized_preview_url(&entry.url) == normalized_preview_url(current_url)).then_some(entry)
}

/// Classify a single cache read without copying a stale JPEG twice.
pub fn cached_thumbnail_pair(tab_id: u64, current_url: &str) -> (Option<String>, Option<String>) {
    match get_cached_thumbnail(tab_id, current_url) {
        Some(entry) if entry.captured_at.elapsed() < THUMBNAIL_FRESH_TTL => {
            (Some(entry.data_url), None)
        }
        Some(entry) => (None, Some(entry.data_url)),
        None => (None, None),
    }
}

/// Estimates per-tab renderer memory by splitting total live web-content process memory across
/// the number of live (non-sleeping) web tabs. Used as a graceful fallback on Linux if the
/// WebExtension doesn't reply in time, and on Windows/macOS when per-tab PID attribution is
/// unavailable.
pub fn fallback_estimate_web_tab_memory(live_web_tabs: usize) -> Option<u64> {
    let mut sampler = crate::task_manager::CpuSampler::default();
    let (procs, _, _) = crate::task_manager::collect_process_entries(&mut sampler);
    let web_mem: u64 = procs
        .iter()
        .filter(|p| p.role == "web")
        .map(|p| p.memory_bytes)
        .sum();
    if web_mem == 0 {
        return None;
    }
    let divisor = (live_web_tabs.max(1)) as u64;
    Some(web_mem / divisor)
}

#[cfg(not(target_os = "linux"))]
#[allow(dead_code)]
pub fn query_pid_memory_bytes(pid: u32) -> Option<u64> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    if pid == 0 {
        return None;
    }
    let target = Pid::from_u32(pid);
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[target]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    let bytes = sys.process(target)?.memory();
    (bytes > 0).then_some(bytes)
}

pub fn remove_tab(tab_id: u64) {
    if let Ok(mut cache) = preview_cache().lock() {
        cache.remove(tab_id);
    }
}

pub fn invalidate_if_url_changed(tab_id: u64, next_url: &str) {
    #[cfg(target_os = "linux")]
    linux::forget_tab_memory(tab_id);
    if let Ok(mut cache) = preview_cache().lock() {
        cache.invalidate_if_url_changed(tab_id, next_url);
    }
}

/// Computes the source crop rectangle anchored to the top-left of the viewport so
/// thumbnails preserve the site header and hero cleanly at 16:10 without distortion.
pub fn compute_top_crop_rect(src_w: u32, src_h: u32, target_w: u32, target_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || target_w == 0 || target_h == 0 {
        return (src_w, src_h);
    }
    let src_ratio = f64::from(src_w) / f64::from(src_h);
    let target_ratio = f64::from(target_w) / f64::from(target_h);
    if src_ratio > target_ratio {
        // Wider viewport: keep full height and crop excess right width cleanly.
        let crop_w = ((f64::from(src_h) * target_ratio).round() as u32).clamp(1, src_w);
        (crop_w, src_h)
    } else {
        // Taller viewport: keep full width and show the top portion of the page.
        let crop_h = ((f64::from(src_w) / target_ratio).round() as u32).clamp(1, src_h);
        (src_w, crop_h)
    }
}

/// Encodes an already-scaled RGB buffer into a compact `data:image/jpeg;base64,...` thumbnail.
pub fn encode_rgb_thumbnail(width: u32, height: u32, rgb: Vec<u8>) -> Option<String> {
    let img = RgbImage::from_raw(width, height, rgb)?;
    let mut out = Vec::with_capacity(16 * 1024);
    JpegEncoder::new_with_quality(&mut out, THUMBNAIL_JPEG_QUALITY)
        .encode_image(&img)
        .ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(out);
    Some(format!("data:image/jpeg;base64,{b64}"))
}

/// Decodes raw image bytes (e.g., WebView2 CDP screenshot JPEG/PNG), crops top-anchored to
/// 16:10, downscales to `THUMBNAIL_WIDTH x THUMBNAIL_HEIGHT`, and re-encodes as compact JPEG.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn reencode_image_bytes_thumbnail(raw: &[u8]) -> Option<String> {
    let decoded = image::load_from_memory(raw).ok()?;
    let (src_w, src_h) = decoded.dimensions();
    if src_w < 16 || src_h < 16 {
        return None;
    }
    let (crop_w, crop_h) = compute_top_crop_rect(src_w, src_h, THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT);
    let cropped = decoded.crop_imm(0, 0, crop_w, crop_h);
    let scaled = cropped.resize_exact(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT, FilterType::Triangle);
    let rgb = scaled.to_rgb8();
    encode_rgb_thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT, rgb.into_raw())
}

/// Computes the per-tab memory share when multiple live pages share a renderer process.
pub fn compute_per_tab_memory_bytes(process_bytes: u64, shared_pages: u32) -> Option<u64> {
    if process_bytes == 0 {
        return None;
    }
    let divisor = u64::from(shared_pages.max(1));
    Some(process_bytes / divisor)
}

#[cfg(target_os = "linux")]
pub mod linux {
    use super::*;
    use gtk::cairo::{Context, Filter, Format, ImageSurface};
    use std::sync::mpsc::{self, SyncSender};
    use std::thread;
    use webkit2gtk::{SnapshotOptions, SnapshotRegion, UserMessage, UserMessageExt, WebViewExt};

    struct ThumbEncodeJob {
        ticket: CaptureTicket,
        width: u32,
        height: u32,
        rgb: Vec<u8>,
        reply: Option<mpsc::Sender<Option<String>>>,
    }

    fn thumb_encode_worker() -> &'static SyncSender<ThumbEncodeJob> {
        static WORKER: OnceLock<SyncSender<ThumbEncodeJob>> = OnceLock::new();
        WORKER.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel::<ThumbEncodeJob>(8);
            let _ = thread::Builder::new()
                .name("nimble-tab-thumb".into())
                .spawn(move || {
                    while let Ok(job) = rx.recv() {
                        let encoded = job
                            .ticket
                            .finish(encode_rgb_thumbnail(job.width, job.height, job.rgb));
                        if let Some(reply) = job.reply {
                            let _ = reply.send(encoded);
                        }
                    }
                });
            tx
        })
    }

    fn downsample_surface_for_thumbnail(surface: &ImageSurface) -> Option<(u32, u32, Vec<u8>)> {
        let src_w = surface.width();
        let src_h = surface.height();
        if src_w < 16 || src_h < 16 {
            return None;
        }
        let (crop_w, crop_h) = compute_top_crop_rect(
            src_w as u32,
            src_h as u32,
            THUMBNAIL_WIDTH,
            THUMBNAIL_HEIGHT,
        );
        let dst_w = THUMBNAIL_WIDTH as i32;
        let dst_h = THUMBNAIL_HEIGHT as i32;
        let mut target = ImageSurface::create(Format::Rgb24, dst_w, dst_h).ok()?;
        let ctx = Context::new(&target).ok()?;
        let (dev_x, dev_y) = surface.device_scale();
        ctx.scale(
            f64::from(dst_w) * dev_x / f64::from(crop_w),
            f64::from(dst_h) * dev_y / f64::from(crop_h),
        );
        ctx.set_source_surface(surface, 0.0, 0.0).ok()?;
        ctx.source().set_filter(Filter::Good);
        ctx.paint().ok()?;
        drop(ctx);

        let w = dst_w as usize;
        let h = dst_h as usize;
        let stride = target.stride() as usize;
        let data = target.data().ok()?;
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            let row = &data[y * stride..y * stride + w * 4];
            for &px in row.as_chunks::<4>().0 {
                let pixel = u32::from_ne_bytes(px);
                let [_, r, g, b] = pixel.to_be_bytes();
                rgb.push(r);
                rgb.push(g);
                rgb.push(b);
            }
        }
        Some((THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT, rgb))
    }

    /// Captures a live or visible WebKitGTK `WebView` thumbnail asynchronously without blocking
    /// the GTK main loop, storing it in the LRU cache and optionally notifying `reply`.
    pub fn capture_webview_thumbnail(
        view: &webkit2gtk::WebView,
        tab_id: u64,
        url: String,
        reply: Option<mpsc::Sender<Option<String>>>,
    ) {
        if url.trim().is_empty()
            || url.starts_with("nimble://")
            || view.uri().is_none_or(|current| {
                normalized_preview_url(current.as_str()) != normalized_preview_url(&url)
            })
        {
            if let Some(tx) = reply {
                let _ = tx.send(None);
            }
            return;
        }
        let ticket = begin_capture(tab_id, url);
        view.snapshot(
            SnapshotRegion::Visible,
            SnapshotOptions::NONE,
            gio::Cancellable::NONE,
            move |res| {
                let pixels = res
                    .ok()
                    .and_then(|surface| ImageSurface::try_from(surface).ok())
                    .and_then(|surface| downsample_surface_for_thumbnail(&surface));
                let Some((width, height, rgb)) = pixels else {
                    if let Some(tx) = reply {
                        let _ = tx.send(None);
                    }
                    return;
                };
                let job = ThumbEncodeJob {
                    ticket,
                    width,
                    height,
                    rgb,
                    reply,
                };
                if let Err(mpsc::TrySendError::Full(job) | mpsc::TrySendError::Disconnected(job)) =
                    thumb_encode_worker().try_send(job)
                    && let Some(tx) = job.reply
                {
                    let _ = tx.send(None);
                }
            },
        );
    }

    #[derive(Clone, Copy)]
    struct CachedTabMemory {
        bytes: u64,
        shared_tabs: u32,
        sampled_at: Instant,
    }

    fn tab_memory_cache() -> &'static Mutex<HashMap<u64, CachedTabMemory>> {
        static CACHE: OnceLock<Mutex<HashMap<u64, CachedTabMemory>>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    const MEMORY_CACHE_TTL: Duration = Duration::from_millis(1200);

    pub fn forget_tab_memory(tab_id: u64) {
        if let Ok(mut map) = tab_memory_cache().lock() {
            map.remove(&tab_id);
        }
    }

    pub fn get_cached_tab_memory(tab_id: u64) -> Option<(u64, u32)> {
        let map = tab_memory_cache().lock().ok()?;
        let entry = map.get(&tab_id).copied()?;
        (Instant::now().saturating_duration_since(entry.sampled_at) < MEMORY_CACHE_TTL)
            .then_some((entry.bytes, entry.shared_tabs))
    }

    /// Queries the tab's own `WebKitWebProcess` via our `procname.c` WebExtension for its exact
    /// proportional memory (`Pss` from `/proc/self/smaps_rollup`, fallback `VmRSS`) and live
    /// page count inside that process.
    pub fn query_webview_memory(
        view: &webkit2gtk::WebView,
        tab_id: u64,
        reply: mpsc::Sender<Option<(u64, u32)>>,
    ) {
        if let Some(hit) = get_cached_tab_memory(tab_id) {
            let _ = reply.send(Some(hit));
            return;
        }

        let msg = UserMessage::new("nimble-tab-mem", None);
        view.send_message_to_page(&msg, gio::Cancellable::NONE, move |res| {
            let parsed = res.ok().and_then(|reply_msg| {
                let params = reply_msg.parameters()?;
                let (_pid, mem_bytes, pages): (u64, u64, u32) = params.get()?;
                let per_tab = compute_per_tab_memory_bytes(mem_bytes, pages)?;
                Some((per_tab, pages.max(1)))
            });
            if let Some((bytes, shared_tabs)) = parsed
                && let Ok(mut map) = tab_memory_cache().lock()
            {
                if map.len() > 128 {
                    map.clear();
                }
                map.insert(
                    tab_id,
                    CachedTabMemory {
                        bytes,
                        shared_tabs,
                        sampled_at: Instant::now(),
                    },
                );
            }
            let _ = reply.send(parsed);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_top_anchored_16_10_crop_for_wide_and_tall_viewports() {
        // 1920x1080 (16:9, wider than 16:10) -> full height 1080, width 1728
        assert_eq!(compute_top_crop_rect(1920, 1080, 480, 300), (1728, 1080));
        // 1000x1000 (1:1, taller than 16:10) -> full width 1000, top 625px
        assert_eq!(compute_top_crop_rect(1000, 1000, 480, 300), (1000, 625));
        // Exact 16:10 viewport -> unchanged
        assert_eq!(compute_top_crop_rect(1280, 800, 480, 300), (1280, 800));
    }

    #[test]
    fn encodes_and_reencodes_jpeg_thumbnails_within_bounds() {
        let rgb = vec![42u8; (THUMBNAIL_WIDTH * THUMBNAIL_HEIGHT * 3) as usize];
        let data_url =
            encode_rgb_thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT, rgb).expect("encode thumbnail");
        assert!(data_url.starts_with("data:image/jpeg;base64,"));
        let b64 = data_url.strip_prefix("data:image/jpeg;base64,").unwrap();
        let raw = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("valid base64");
        assert!(raw.starts_with(&[0xFF, 0xD8]));

        let reencoded = reencode_image_bytes_thumbnail(&raw).expect("reencode thumbnail");
        assert!(reencoded.starts_with("data:image/jpeg;base64,"));
    }

    #[test]
    fn lru_cache_evicts_oldest_entries_and_invalidates_only_on_url_change() {
        let mut cache = TabPreviewCache::default();
        for id in 1..=(MAX_CACHED_THUMBNAILS as u64 + 4) {
            cache.store(
                id,
                format!("https://example.com/{id}"),
                format!("data:image/jpeg;base64,img{id}"),
            );
        }
        assert_eq!(cache.entries.len(), MAX_CACHED_THUMBNAILS);
        assert!(cache.get(1).is_none());
        assert!(cache.get(MAX_CACHED_THUMBNAILS as u64 + 4).is_some());

        let keep_id = MAX_CACHED_THUMBNAILS as u64 + 4;
        // Hash change should preserve thumbnail.
        cache.invalidate_if_url_changed(keep_id, &format!("https://example.com/{keep_id}#section"));
        assert!(cache.get(keep_id).is_some());
        // Full path change should invalidate stale thumbnail.
        cache.invalidate_if_url_changed(keep_id, "https://other.example/");
        assert!(cache.get(keep_id).is_none());
    }

    #[test]
    fn late_capture_cannot_restore_a_closed_tab_or_old_navigation() {
        let id = u64::MAX - 1;
        let old = begin_capture(id, "https://example.com/old".into());
        invalidate_if_url_changed(id, "https://example.com/new");
        let new = begin_capture(id, "https://example.com/new".into());
        assert!(old.finish(Some("old image".into())).is_none());
        assert_eq!(
            new.finish(Some("new image".into())).as_deref(),
            Some("new image")
        );
        assert!(get_cached_thumbnail(id, "https://example.com/old").is_none());
        let pending = begin_capture(id, "https://example.com/new".into());
        remove_tab(id);
        assert!(pending.finish(Some("late image".into())).is_none());
        assert!(get_cached_thumbnail(id, "https://example.com/new").is_none());
    }

    #[test]
    fn per_tab_memory_divides_shared_process_cleanly() {
        assert_eq!(compute_per_tab_memory_bytes(0, 1), None);
        assert_eq!(
            compute_per_tab_memory_bytes(120 * 1024 * 1024, 1),
            Some(120 * 1024 * 1024)
        );
        assert_eq!(
            compute_per_tab_memory_bytes(120 * 1024 * 1024, 3),
            Some(40 * 1024 * 1024)
        );
    }
}
