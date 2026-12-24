pub mod paths;
pub mod webview;

use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::Serialize;

const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Platform metadata exposed to the frontend shell and built-in extensions so
/// shortcut labels (`Ctrl` vs `⌘`), window control placement, and engine
/// capabilities adapt automatically across Linux, Windows, and macOS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformInfo {
    pub os: &'static str,
    pub arch: &'static str,
    pub primary_modifier: &'static str,
    pub supports_docked_inspector: bool,
    pub supports_native_glass: bool,
}

impl PlatformInfo {
    pub fn current() -> Self {
        let os = if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };

        let primary_modifier = if os == "macos" { "⌘" } else { "Ctrl" };

        Self {
            os,
            arch: std::env::consts::ARCH,
            primary_modifier,
            supports_docked_inspector: cfg!(target_os = "linux"),
            supports_native_glass: cfg!(target_os = "macos"),
        }
    }
}

fn build_http_agent(timeout_secs: u64) -> ureq::Agent {
    // Use `ring` rather than `aws-lc-rs` so cross-platform LTO builds link cleanly without
    // CMake/NASM or `aws-lc-sys` symbol conflicts.
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .http_status_as_error(true)
        .build();
    config.into()
}

/// Pure-Rust cross-platform HTTP GET returning up to `max_bytes` of body bytes.
/// Replaces `Command::new("curl")` for favicons, remote background imports, and
/// translation requests on Linux, Windows, and macOS.
pub fn http_get_bytes(url: &str, max_bytes: usize, timeout_secs: u64) -> Result<Vec<u8>, String> {
    get_bytes(url, max_bytes, timeout_secs, true)
}

/// Site icons are background requests. Do not let responses choose a new destination.
pub(super) fn http_get_icon(url: &str) -> Result<Vec<u8>, String> {
    get_bytes(url, 524_288, 6, false)
}

/// Fetches a remote HTTPS resource requested by a built-in extension (e.g. BetterMarks
/// remote background import) after validating that the URL is public HTTPS, every DNS-resolved
/// IP address is globally routable (blocking loopback, RFC1918, CGNAT, ULA, and link-local
/// cloud metadata SSRF), and HTTP redirects are disabled.
pub fn http_get_public_https_no_redirects(
    raw_url: &str,
    max_bytes: usize,
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    use std::net::ToSocketAddrs;

    let parsed = crate::security::validate_public_https_remote_url(raw_url)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "remote URL is missing a host".to_string())?;
    let port = parsed.port_or_known_default().unwrap_or(443);
    let resolved: Vec<std::net::SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|err| format!("DNS resolution failed: {err}"))?
        .collect();
    if resolved.is_empty() {
        return Err("remote host resolved to no addresses".to_string());
    }
    for addr in &resolved {
        if !crate::security::is_public_ip(addr.ip()) {
            return Err("remote host resolved to a non-public IP address".to_string());
        }
    }
    get_bytes(parsed.as_str(), max_bytes, timeout_secs, false)
}

fn get_bytes(
    url: &str,
    max_bytes: usize,
    timeout_secs: u64,
    redirects: bool,
) -> Result<Vec<u8>, String> {
    let agent = build_http_agent(timeout_secs);
    let request = agent.get(url);
    let request = if redirects {
        request
    } else {
        request.config().max_redirects(0).build()
    };
    let mut response = request
        .header("User-Agent", DEFAULT_USER_AGENT)
        .call()
        .map_err(|err| format!("HTTP GET failed: {err}"))?;

    if !redirects && !response.status().is_success() {
        return Err("Icon request did not return a successful response".into());
    }
    let mut reader = response
        .body_mut()
        .as_reader()
        .take((max_bytes as u64).saturating_add(1));
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .map_err(|err| format!("failed to read HTTP response body: {err}"))?;

    if buf.len() > max_bytes {
        return Err(format!(
            "HTTP response exceeded maximum size ({max_bytes} bytes)"
        ));
    }
    Ok(buf)
}

/// Pure-Rust cross-platform HTTP POST with a JSON body.
pub fn http_post_json(
    url: &str,
    json_body: &str,
    max_bytes: usize,
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    let agent = build_http_agent(timeout_secs);
    let mut response = agent
        .post(url)
        .header("User-Agent", DEFAULT_USER_AGENT)
        .header("Content-Type", "application/json")
        .send(json_body.as_bytes())
        .map_err(|err| format!("HTTP POST failed: {err}"))?;

    let mut reader = response
        .body_mut()
        .as_reader()
        .take((max_bytes as u64).saturating_add(1));
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .map_err(|err| format!("failed to read HTTP response body: {err}"))?;

    if buf.len() > max_bytes {
        return Err(format!(
            "HTTP response exceeded maximum size ({max_bytes} bytes)"
        ));
    }
    Ok(buf)
}

/// Copies plain UTF-8 text to the OS clipboard using `arboard` (cross-platform).
#[cfg(not(target_os = "linux"))]
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|err| format!("clipboard unavailable: {err}"))?;
    clipboard
        .set_text(text.to_string())
        .map_err(|err| format!("failed to copy text to clipboard: {err}"))
}

/// Copies a PNG-encoded image to the OS clipboard using `arboard` (cross-platform).
#[cfg(not(target_os = "linux"))]
pub fn copy_png_to_clipboard(png_bytes: &[u8]) -> Result<(), String> {
    let rgba = image::load_from_memory_with_format(png_bytes, image::ImageFormat::Png)
        .map_err(|err| format!("failed to decode PNG for clipboard: {err}"))?
        .to_rgba8();
    let (width, height) = rgba.dimensions();
    let img_data = arboard::ImageData {
        width: width as usize,
        height: height as usize,
        bytes: std::borrow::Cow::Owned(rgba.into_raw()),
    };
    let mut clipboard =
        arboard::Clipboard::new().map_err(|err| format!("clipboard unavailable: {err}"))?;
    clipboard
        .set_image(img_data)
        .map_err(|err| format!("failed to copy image to clipboard: {err}"))
}

/// Opens an external protocol URI (e.g. `codex://connector/...`, `antigravity://...`,
/// `vscode://...`, `mailto:...`) with the OS default handler without invoking a shell that
/// would mangle `&` or `?` OAuth query parameters.
pub fn open_uri_with_os(uri: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::ptr;

        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }

        const SW_SHOWNORMAL: i32 = 1;
        let op: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let target: Vec<u16> = OsStr::new(uri).encode_wide().chain(Some(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if rc <= 32 {
            return Err(format!("failed to open external URI (ShellExecuteW={rc})"));
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(uri)
            .spawn()
            .map_err(|err| format!("failed to open URI: {err}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        use std::process::Stdio;
        // Strip Nimble's WebKit process-name LD_PRELOAD shim before launching external desktop apps.
        let gio_attempt = Command::new("gio")
            .env_remove("LD_PRELOAD")
            .arg("open")
            .arg(uri)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if gio_attempt.is_ok() {
            return Ok(());
        }
        Command::new("xdg-open")
            .env_remove("LD_PRELOAD")
            .arg(uri)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("failed to open URI: {err}"))?;
        Ok(())
    }
}

/// Opens a local file or folder with the OS default handler.
pub fn open_path_with_os(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .spawn()
            .map_err(|err| format!("failed to open path: {err}"))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|err| format!("failed to open path: {err}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        // Strip Nimble's WebKit process-name LD_PRELOAD shim before launching external desktop apps.
        let gio_attempt = Command::new("gio")
            .env_remove("LD_PRELOAD")
            .arg("open")
            .arg(path)
            .spawn();
        if gio_attempt.is_ok() {
            return Ok(());
        }
        Command::new("xdg-open")
            .env_remove("LD_PRELOAD")
            .arg(path)
            .spawn()
            .map_err(|err| format!("failed to open path: {err}"))?;
        Ok(())
    }
}

/// Checks whether the `pipewire-alsa` bridge (both ALSA routing config and PCM plugin `.so`)
/// is installed in the provided search directories.
pub fn has_pipewire_alsa_bridge_in(conf_dirs: &[&Path], lib_dirs: &[&Path]) -> bool {
    const CONF_NAMES: &[&str] = &["99-pipewire-default.conf", "50-pipewire.conf"];
    const MODULE_NAME: &str = "libasound_module_pcm_pipewire.so";

    let has_conf = conf_dirs
        .iter()
        .any(|dir| CONF_NAMES.iter().any(|name| dir.join(name).exists()));
    let has_module = lib_dirs.iter().any(|dir| dir.join(MODULE_NAME).exists());
    has_conf && has_module
}

/// Default `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` for Windows WebView2 site isolation
/// and memory efficiency.
///
/// Explicitly preserves Chromium Strict Site Isolation (`--site-per-process`) while
/// bounding non-site-locked renderer process sprawl by host RAM and keeping Chromium's
/// BackForwardCache enabled so history back/forward navigation stays instant.
pub fn default_windows_webview2_browser_args(total_ram_mib: u64) -> String {
    let renderer_limit = if total_ram_mib >= 24 * 1024 {
        6
    } else if total_ram_mib >= 10 * 1024 {
        4
    } else {
        3
    };
    format!("--site-per-process --renderer-process-limit={renderer_limit}")
}

/// Returns `true` on 16 GiB-or-smaller machines where WebKit's JavaScriptCore should
/// age out cold startup code blocks earlier without disabling JIT or normal GC.
pub fn should_enable_jsc_eager_code_jettison(total_ram_bytes: u64) -> bool {
    (1..=16 * 1024 * 1024 * 1024).contains(&total_ram_bytes)
}

/// Default `GST_PLUGIN_FEATURE_RANK` overrides for Linux WebKitGTK media playback.
///
/// Demotes GStreamer's stateless VA-API hardware decoders (`gst-plugin-va` and `gstreamer-vaapi`)
/// to rank `1` so rock-solid software decoders (`avdec_h264`, `avdec_h265`, `vp9dec`, `vp8dec`,
/// `av1dec`, `libde265dec`) are always selected first while keeping VA-API available as a
/// last-resort fallback. On Intel/AMD/NVIDIA Linux setups, `libgstva` stateless decoders abort
/// mid-stream with `MEDIA_ERR_DECODE ("Media failed to decode: Failed to decode data")` on
/// real-world chat/mobile videos (e.g. Facebook Messenger E2EE `blob:` videos) without letting
/// `decodebin3` fall back to software decoding.
///
/// When `pipewire_alsa_ready` is true, also ranks `alsasink` above `pulsesink` (`266`) so
/// `playbin3` mixes HTML5 `<video>.volume` in software via `pipewire-alsa` without overwriting
/// PipeWire/WirePlumber's per-app volume or hitting `pipewiresink`'s MSE stalls.
pub fn default_linux_gst_plugin_feature_rank(pipewire_alsa_ready: bool) -> &'static str {
    const VA_DECODER_DEMOTIONS: &str = "vah264dec:1,vah265dec:1,vaav1dec:1,vavp9dec:1,vavp8dec:1,vavp9alphadecodebin:1,vavp8alphadecodebin:1,vampeg2dec:1,vajpegdec:1,varenderD129h264dec:1,varenderD129h265dec:1,varenderD129av1dec:1,varenderD129vp9dec:1,varenderD129vp8dec:1,vaapidecodebin:1,vaapih264dec:1,vaapih265dec:1,vaapivp9dec:1,vaapivp8dec:1,vaapiav1dec:1";
    const WITH_PIPEWIRE_ALSA: &str = "alsasink:300,vah264dec:1,vah265dec:1,vaav1dec:1,vavp9dec:1,vavp8dec:1,vavp9alphadecodebin:1,vavp8alphadecodebin:1,vampeg2dec:1,vajpegdec:1,varenderD129h264dec:1,varenderD129h265dec:1,varenderD129av1dec:1,varenderD129vp9dec:1,varenderD129vp8dec:1,vaapidecodebin:1,vaapih264dec:1,vaapih265dec:1,vaapivp9dec:1,vaapivp8dec:1,vaapiav1dec:1";
    if pipewire_alsa_ready {
        WITH_PIPEWIRE_ALSA
    } else {
        VA_DECODER_DEMOTIONS
    }
}

/// Returns `true` when the system has `pipewire-alsa` installed so GStreamer's `alsasink`
/// routes safely through PipeWire rather than trying to open raw hardware ALSA directly.
#[cfg(target_os = "linux")]
pub fn has_pipewire_alsa_bridge() -> bool {
    const CONF_DIRS: &[&str] = &["/etc/alsa/conf.d", "/usr/share/alsa/alsa.conf.d"];
    const LIB_DIRS: &[&str] = &[
        "/usr/lib/alsa-lib",
        "/usr/lib64/alsa-lib",
        "/usr/lib/x86_64-linux-gnu/alsa-lib",
        "/usr/lib/aarch64-linux-gnu/alsa-lib",
        "/usr/lib/i386-linux-gnu/alsa-lib",
    ];
    let conf_paths: Vec<&Path> = CONF_DIRS.iter().map(Path::new).collect();
    let lib_paths: Vec<&Path> = LIB_DIRS.iter().map(Path::new).collect();
    has_pipewire_alsa_bridge_in(&conf_paths, &lib_paths)
}

/// Reveals a local file inside the OS file manager (selecting it where supported).
pub fn reveal_path_in_folder(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let select_arg = format!("/select,{}", path.display());
        Command::new("explorer")
            .arg(select_arg)
            .spawn()
            .map_err(|err| format!("failed to reveal file in Explorer: {err}"))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
            .map_err(|err| format!("failed to reveal file in Finder: {err}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let parent = path.parent().unwrap_or(path);
        open_path_with_os(parent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_info_matches_current_target() {
        let info = PlatformInfo::current();
        assert!(!info.arch.is_empty());
        if cfg!(target_os = "macos") {
            assert_eq!(info.os, "macos");
            assert_eq!(info.primary_modifier, "⌘");
            assert!(info.supports_native_glass);
            assert!(!info.supports_docked_inspector);
        } else if cfg!(target_os = "windows") {
            assert_eq!(info.os, "windows");
            assert_eq!(info.primary_modifier, "Ctrl");
            assert!(!info.supports_docked_inspector);
        } else {
            assert_eq!(info.os, "linux");
            assert_eq!(info.primary_modifier, "Ctrl");
            assert!(info.supports_docked_inspector);
        }
    }

    #[test]
    fn pipewire_alsa_bridge_requires_both_config_and_plugin_module() {
        let base = std::env::temp_dir().join(format!(
            "nimble-pw-alsa-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let conf_dir = base.join("conf.d");
        let lib_dir = base.join("alsa-lib");
        std::fs::create_dir_all(&conf_dir).expect("create conf_dir");
        std::fs::create_dir_all(&lib_dir).expect("create lib_dir");

        assert!(!has_pipewire_alsa_bridge_in(
            &[conf_dir.as_path()],
            &[lib_dir.as_path()]
        ));

        std::fs::write(conf_dir.join("99-pipewire-default.conf"), b"# pw").expect("write conf");
        assert!(!has_pipewire_alsa_bridge_in(
            &[conf_dir.as_path()],
            &[lib_dir.as_path()]
        ));

        std::fs::write(lib_dir.join("libasound_module_pcm_pipewire.so"), b"so")
            .expect("write module");
        assert!(has_pipewire_alsa_bridge_in(
            &[conf_dir.as_path()],
            &[lib_dir.as_path()]
        ));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn linux_gst_rank_demotes_va_decoders_and_conditionally_ranks_alsasink() {
        let with_pw = default_linux_gst_plugin_feature_rank(true);
        assert!(with_pw.starts_with("alsasink:300,"));
        for feature in [
            "vah264dec:1",
            "vah265dec:1",
            "vaav1dec:1",
            "vavp9dec:1",
            "vavp8dec:1",
            "vaapih264dec:1",
        ] {
            assert!(with_pw.contains(feature), "missing {feature} in {with_pw}");
        }

        let without_pw = default_linux_gst_plugin_feature_rank(false);
        assert!(!without_pw.contains("alsasink"));
        assert!(without_pw.contains("vah264dec:1"));
        assert!(without_pw.contains("vah265dec:1"));
        assert!(without_pw.contains("vaav1dec:1"));
    }

    #[test]
    fn windows_webview2_browser_args_scale_renderer_limit_and_preserve_bfcache() {
        let low = default_windows_webview2_browser_args(8 * 1024);
        assert!(low.contains("--site-per-process"));
        assert!(low.contains("--renderer-process-limit=3"));
        assert!(!low.contains("BackForwardCache"));

        let mid = default_windows_webview2_browser_args(16 * 1024);
        assert!(mid.contains("--site-per-process"));
        assert!(mid.contains("--renderer-process-limit=4"));
        assert!(!mid.contains("BackForwardCache"));

        let high = default_windows_webview2_browser_args(32 * 1024);
        assert!(high.contains("--site-per-process"));
        assert!(high.contains("--renderer-process-limit=6"));
        assert!(!high.contains("BackForwardCache"));
    }

    #[test]
    fn jsc_eager_code_jettison_targets_small_ram_machines() {
        assert!(!should_enable_jsc_eager_code_jettison(0));
        assert!(should_enable_jsc_eager_code_jettison(
            4 * 1024 * 1024 * 1024
        ));
        assert!(should_enable_jsc_eager_code_jettison(
            8 * 1024 * 1024 * 1024
        ));
        assert!(should_enable_jsc_eager_code_jettison(
            16 * 1024 * 1024 * 1024
        ));
        assert!(!should_enable_jsc_eager_code_jettison(
            24 * 1024 * 1024 * 1024
        ));
    }
}
