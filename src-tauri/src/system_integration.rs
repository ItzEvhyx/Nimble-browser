#[cfg(target_os = "linux")]
use std::collections::BTreeSet;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::env;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultBrowserStatus {
    pub is_default: bool,
    pub current_default: String,
    pub supported: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpellcheckStatus {
    pub available: bool,
    pub available_languages: Vec<String>,
}

#[cfg(any(target_os = "linux", test))]
const BUNDLED_DESKTOP_TEMPLATE: &str = include_str!("../../packaging/nimble.desktop");

static SPELLCHECK_AVAILABLE_CACHE: OnceLock<bool> = OnceLock::new();

#[cfg(target_os = "linux")]
fn dir_contains_lib_prefix(dir: &Path, prefixes: &[&str]) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if prefixes.iter().any(|p| name_str.starts_with(p)) && name_str.contains(".so") {
            return true;
        }
    }
    false
}

#[cfg(target_os = "linux")]
fn has_spellcheck_backend_library() -> bool {
    let lib_dirs = [
        "/usr/lib",
        "/usr/lib64",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/usr/local/lib",
    ];
    let prefixes = ["libhunspell", "libnuspell", "libaspell"];
    lib_dirs
        .iter()
        .any(|dir| dir_contains_lib_prefix(Path::new(dir), &prefixes))
}

#[cfg(target_os = "linux")]
fn scan_dictionary_languages() -> Vec<String> {
    let mut dict_dirs: Vec<PathBuf> = vec![
        PathBuf::from("/usr/share/hunspell"),
        PathBuf::from("/usr/share/myspell"),
        PathBuf::from("/usr/share/myspell/dicts"),
        PathBuf::from("/usr/share/nuspell"),
        PathBuf::from("/usr/share/aspell"),
    ];
    if let Ok(home) = env::var("HOME") {
        let home_path = PathBuf::from(home);
        dict_dirs.push(home_path.join(".local/share/hunspell"));
        dict_dirs.push(home_path.join(".local/share/myspell"));
    }

    let mut langs = BTreeSet::new();
    for dir in dict_dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !matches!(ext, "dic" | "rws") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                && !stem.is_empty()
                && stem.len() <= 20
                && !stem.starts_with("hyph_")
            {
                langs.insert(stem.replace('-', "_"));
            }
        }
    }
    langs.into_iter().collect()
}

pub fn detect_spellcheck_status() -> SpellcheckStatus {
    #[cfg(target_os = "linux")]
    {
        let mut available_languages = if has_spellcheck_backend_library() {
            scan_dictionary_languages()
        } else {
            Vec::new()
        };
        if !available_languages.iter().any(|lang| lang == "en_US") {
            available_languages.insert(0, "en_US".to_string());
        }
        SpellcheckStatus {
            available: true,
            available_languages,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        SpellcheckStatus {
            available: true,
            available_languages: vec!["en_US".to_string()],
        }
    }
}

pub fn is_spellcheck_runtime_available() -> bool {
    *SPELLCHECK_AVAILABLE_CACHE.get_or_init(|| {
        #[cfg(target_os = "linux")]
        {
            has_spellcheck_backend_library() && !scan_dictionary_languages().is_empty()
        }
        #[cfg(not(target_os = "linux"))]
        {
            true
        }
    })
}

pub fn get_default_browser_status() -> DefaultBrowserStatus {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;

        let current = crate::uninstall::read_reg_string(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice",
            "ProgId",
        )
        .or_else(|| {
            crate::uninstall::read_reg_string(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\http\UserChoice",
                "ProgId",
            )
        })
        .map(|(val, _)| val)
        .unwrap_or_default();

        let is_default = current.eq_ignore_ascii_case("NimbleHTML")
            || current.to_ascii_lowercase().starts_with("nimble");

        DefaultBrowserStatus {
            is_default,
            current_default: current,
            supported: true,
        }
    }

    #[cfg(target_os = "macos")]
    {
        let current = detect_macos_default_https_handler().unwrap_or_default();
        let is_default = current.eq_ignore_ascii_case("io.github.itzevhyx.nimble");
        DefaultBrowserStatus {
            is_default,
            current_default: current,
            supported: true,
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(output) = Command::new("xdg-settings")
            .args(["get", "default-web-browser"])
            .output()
            && output.status.success()
        {
            let current = String::from_utf8_lossy(&output.stdout).trim().to_string();
            return DefaultBrowserStatus {
                is_default: current == "nimble.desktop",
                current_default: current,
                supported: true,
            };
        }

        if let Ok(output) = Command::new("xdg-mime")
            .args(["query", "default", "x-scheme-handler/https"])
            .output()
            && output.status.success()
        {
            let current = String::from_utf8_lossy(&output.stdout).trim().to_string();
            return DefaultBrowserStatus {
                is_default: current == "nimble.desktop",
                current_default: current,
                supported: true,
            };
        }

        DefaultBrowserStatus {
            is_default: false,
            current_default: String::new(),
            supported: false,
        }
    }
}

#[cfg(target_os = "macos")]
fn detect_macos_default_https_handler() -> Option<String> {
    let output = Command::new("defaults")
        .args([
            "read",
            "com.apple.LaunchServices/com.apple.launchservices.secure",
            "LSHandlers",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    // Walk `{ ... }` blocks looking for `LSHandlerURLScheme = https;` and grab `LSHandlerRoleAll`.
    for block in text.split('{') {
        let lower = block.to_ascii_lowercase();
        if !lower.contains("lshandlerurlscheme = https")
            && !lower.contains("lshandlerurlscheme = \"https\"")
        {
            continue;
        }
        for line in block.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("LSHandlerRoleAll")
                && let Some((_, rhs)) = rest.split_once('=')
            {
                let value = rhs
                    .trim()
                    .trim_end_matches(';')
                    .trim()
                    .trim_matches('"')
                    .to_string();
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
    }
    None
}

pub fn set_nimble_as_default_browser() -> Result<DefaultBrowserStatus, String> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(exe) = env::current_exe()
            && !crate::uninstall::is_dev_build_path(&exe)
        {
            let _ = crate::uninstall::register_windows_browser_associations(&exe);
        }

        // Open Windows Settings -> Apps -> Default apps focused directly on Nimble.
        let deep_link = Command::new("cmd")
            .args([
                "/C",
                "start",
                "",
                "ms-settings:defaultapps?registeredAppUser=Nimble",
            ])
            .spawn();
        if deep_link.is_err() {
            let _ = Command::new("cmd")
                .args(["/C", "start", "", "ms-settings:defaultapps"])
                .spawn();
        }
        Ok(get_default_browser_status())
    }

    #[cfg(target_os = "macos")]
    {
        // Trigger macOS System Settings -> Desktop & Dock (Default web browser) so
        // the user can pick Nimble natively.
        let opened = Command::new("open")
            .arg("x-apple.systempreferences:com.apple.Desktop-Settings.extension")
            .status()
            .is_ok_and(|s| s.success());
        if !opened {
            let _ = Command::new("open")
                .args(["-b", "com.apple.systempreferences"])
                .spawn();
        }
        Ok(get_default_browser_status())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(apps_dir) = crate::webapp::applications_dir() {
            let desktop_path = apps_dir.join("nimble.desktop");
            let needs_write = match fs::read_to_string(&desktop_path) {
                Ok(existing) => {
                    !existing.contains("MimeType=")
                        || !existing.contains("application/pdf")
                        || existing.contains("__NIMBLE_BIN__")
                }
                Err(_) => true,
            };
            if needs_write {
                let exe = env::current_exe()
                    .map_err(|err| format!("failed to resolve Nimble executable path: {err}"))?;
                let content =
                    BUNDLED_DESKTOP_TEMPLATE.replace("__NIMBLE_BIN__", &exe.to_string_lossy());
                fs::create_dir_all(&apps_dir)
                    .map_err(|err| format!("failed to create applications dir: {err}"))?;
                fs::write(&desktop_path, content.as_bytes())
                    .map_err(|err| format!("failed to write nimble.desktop: {err}"))?;
                let _ = Command::new("update-desktop-database")
                    .arg(&apps_dir)
                    .output();
            }
        }

        let xdg_settings_ok = Command::new("xdg-settings")
            .args(["set", "default-web-browser", "nimble.desktop"])
            .output()
            .is_ok_and(|out| out.status.success());

        if !xdg_settings_ok {
            let mime_out = Command::new("xdg-mime")
                .args([
                    "default",
                    "nimble.desktop",
                    "x-scheme-handler/http",
                    "x-scheme-handler/https",
                    "text/html",
                ])
                .output()
                .map_err(|err| format!("failed to run xdg-mime: {err}"))?;
            if !mime_out.status.success() {
                let stderr = String::from_utf8_lossy(&mime_out.stderr).trim().to_string();
                return Err(if stderr.is_empty() {
                    "Could not register nimble.desktop as default browser".to_string()
                } else {
                    stderr
                });
            }
        }

        Ok(get_default_browser_status())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_desktop_entry_declares_browser_mime_types() {
        assert!(BUNDLED_DESKTOP_TEMPLATE.contains("MimeType="));
        assert!(BUNDLED_DESKTOP_TEMPLATE.contains("x-scheme-handler/http"));
        assert!(BUNDLED_DESKTOP_TEMPLATE.contains("x-scheme-handler/https"));
        assert!(BUNDLED_DESKTOP_TEMPLATE.contains("text/html"));
        assert!(BUNDLED_DESKTOP_TEMPLATE.contains("application/pdf"));
    }

    #[test]
    fn spellcheck_detection_completes_without_panicking() {
        let status = detect_spellcheck_status();
        assert_eq!(
            status.available,
            !status.available_languages.is_empty() || cfg!(not(target_os = "linux"))
        );
    }
}
