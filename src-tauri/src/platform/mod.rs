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
    let agent = build_http_agent(timeout_secs);
    let mut response = agent
        .get(url)
        .header("User-Agent", DEFAULT_USER_AGENT)
        .call()
        .map_err(|err| format!("HTTP GET failed: {err}"))?;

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
}
