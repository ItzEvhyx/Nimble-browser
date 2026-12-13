use std::fs;
use std::path::{Path, PathBuf};

use url::Url;

use crate::security::is_http_or_https_url;

pub fn sanitize_webapp_slug(title: &str, url: &Url) -> String {
    let source = if !title.trim().is_empty() {
        title.trim()
    } else {
        url.host_str().unwrap_or("webapp")
    };
    let mut slug = String::with_capacity(source.len().min(48));
    let mut prev_dash = false;
    for ch in source.chars() {
        if slug.len() >= 48 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "nimble-webapp".to_string()
    } else {
        trimmed
    }
}

pub fn build_webapp_desktop_entry(
    name: &str,
    url: &Url,
    exec_path: &Path,
    icon_name_or_path: &str,
    standalone_window: bool,
) -> Result<String, String> {
    if !is_http_or_https_url(url) {
        return Err("Web app shortcuts only support HTTP and HTTPS URLs.".to_string());
    }
    let clean_name: String = name
        .chars()
        .filter(|&c| c != '\n' && c != '\r')
        .collect::<String>()
        .trim()
        .to_string();
    if clean_name.is_empty() {
        return Err("Shortcut name cannot be empty.".to_string());
    }
    let exec_escaped = escape_desktop_exec_arg(&exec_path.to_string_lossy());
    let arg = if standalone_window {
        format!("--app={}", url.as_str())
    } else {
        url.as_str().to_string()
    };
    let arg_escaped = escape_desktop_exec_arg(&arg);
    let icon_clean: String = icon_name_or_path
        .chars()
        .filter(|&c| c != '\n' && c != '\r')
        .collect();
    let icon = if icon_clean.trim().is_empty() {
        "nimble"
    } else {
        icon_clean.trim()
    };

    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={clean_name}\n\
         Comment=Open {url} in Nimble\n\
         Exec={exec_escaped} {arg_escaped}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories=Network;WebBrowser;\n\
         StartupNotify=true\n\
         StartupWMClass=nimble\n",
        url = url.as_str(),
    ))
}

fn escape_desktop_exec_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for ch in arg.chars() {
        match ch {
            '"' | '\\' | '$' | '`' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' => {}
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

pub fn applications_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join("Microsoft\\Windows\\Start Menu\\Programs"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return Some(PathBuf::from(xdg).join("applications"));
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/applications"))
    }
}

pub fn desktop_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(|h| PathBuf::from(h).join("Desktop"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = std::env::var("XDG_DESKTOP_DIR")
            && !xdg.trim().is_empty()
        {
            return Some(PathBuf::from(xdg));
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Desktop"))
    }
}

/// Sanitizes a human-friendly shortcut display name for use in filenames on Windows & macOS.
#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
pub fn sanitize_shortcut_filename(name: &str, fallback_slug: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\n' | '\r'
            ) && !c.is_control()
        })
        .collect::<String>()
        .trim()
        .trim_matches('.')
        .chars()
        .take(64)
        .collect();
    if cleaned.is_empty() {
        fallback_slug.to_string()
    } else {
        cleaned
    }
}

#[cfg(target_os = "windows")]
pub fn create_windows_shortcut(
    lnk_path: &Path,
    target_exe: &Path,
    url: &Url,
    name: &str,
    standalone_window: bool,
) -> Result<(), String> {
    if !is_http_or_https_url(url) {
        return Err("Web app shortcuts only support HTTP and HTTPS URLs.".to_string());
    }
    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create shortcut directory: {err}"))?;
    }
    let arg = if standalone_window {
        format!("--app={}", url.as_str())
    } else {
        url.as_str().to_string()
    };
    let ps_script = concat!(
        "$s = New-Object -ComObject WScript.Shell; ",
        "$sc = $s.CreateShortcut($env:NIMBLE_LNK_PATH); ",
        "$sc.TargetPath = $env:NIMBLE_LNK_TARGET; ",
        "$sc.Arguments = $env:NIMBLE_LNK_ARGS; ",
        "$sc.WorkingDirectory = Split-Path -Parent $env:NIMBLE_LNK_TARGET; ",
        "$sc.IconLocation = \"$($env:NIMBLE_LNK_TARGET),0\"; ",
        "$sc.Description = $env:NIMBLE_LNK_DESC; ",
        "$sc.Save()"
    );
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps_script])
        .env("NIMBLE_LNK_PATH", lnk_path)
        .env("NIMBLE_LNK_TARGET", target_exe)
        .env("NIMBLE_LNK_ARGS", &arg)
        .env("NIMBLE_LNK_DESC", format!("Open {name} in Nimble"))
        .output()
        .map_err(|err| format!("failed to create Windows shortcut: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Could not create Windows shortcut.".to_string()
        } else {
            format!("Could not create Windows shortcut: {stderr}")
        });
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn create_macos_app_shortcut(
    app_bundle_path: &Path,
    target_exe: &Path,
    url: &Url,
    name: &str,
    slug: &str,
    standalone_window: bool,
) -> Result<(), String> {
    if !is_http_or_https_url(url) {
        return Err("Web app shortcuts only support HTTP and HTTPS URLs.".to_string());
    }
    let contents_dir = app_bundle_path.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    fs::create_dir_all(&macos_dir)
        .map_err(|err| format!("failed to create macOS app bundle: {err}"))?;
    let clean_name: String = name
        .chars()
        .filter(|&c| c != '\n' && c != '\r' && c != '<' && c != '>' && c != '&')
        .collect::<String>()
        .trim()
        .to_string();
    let display_name = if clean_name.is_empty() {
        slug
    } else {
        clean_name.as_str()
    };
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
           <key>CFBundleName</key><string>{display_name}</string>\n\
           <key>CFBundleDisplayName</key><string>{display_name}</string>\n\
           <key>CFBundleIdentifier</key><string>io.github.itzevhyx.nimble.webapp.{slug}</string>\n\
           <key>CFBundleVersion</key><string>1.0</string>\n\
           <key>CFBundlePackageType</key><string>APPL</string>\n\
           <key>CFBundleExecutable</key><string>launch</string>\n\
         </dict>\n\
         </plist>\n"
    );
    fs::write(contents_dir.join("Info.plist"), plist.as_bytes())
        .map_err(|err| format!("failed to write Info.plist: {err}"))?;

    let arg = if standalone_window {
        format!("--app={}", url.as_str())
    } else {
        url.as_str().to_string()
    };
    let exe_escaped = target_exe.to_string_lossy().replace('\'', "'\\''");
    let arg_escaped = arg.replace('\'', "'\\''");
    let script = format!("#!/usr/bin/env bash\nexec '{exe_escaped}' '{arg_escaped}'\n");
    write_desktop_file(&macos_dir.join("launch"), &script, true)
}

pub fn write_desktop_file(path: &Path, contents: &str, executable: bool) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create shortcut directory: {err}"))?;
    }
    fs::write(path, contents.as_bytes())
        .map_err(|err| format!("failed to write desktop shortcut: {err}"))?;
    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    let _ = executable;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_webapp_desktop_entry_and_rejects_unsafe_urls() {
        let url = Url::parse("https://claude.ai/chats").unwrap();
        let entry = build_webapp_desktop_entry(
            "Claude",
            &url,
            Path::new("/usr/local/bin/nimble"),
            "nimble",
            true,
        )
        .expect("desktop entry");
        assert!(entry.contains("Name=Claude\n"));
        assert!(
            entry.contains("Exec=\"/usr/local/bin/nimble\" \"--app=https://claude.ai/chats\"\n")
        );
        assert!(entry.contains("Icon=nimble\n"));

        let bad = Url::parse("file:///etc/passwd").unwrap();
        assert!(
            build_webapp_desktop_entry("Bad", &bad, Path::new("/usr/bin/nimble"), "nimble", true)
                .is_err()
        );
    }

    #[test]
    fn sanitizes_webapp_slugs() {
        let url = Url::parse("https://github.com/ItzEvhyx").unwrap();
        assert_eq!(
            sanitize_webapp_slug("ItzEvhyx (Yhvhan)", &url),
            "itzevhyx-yhvhan"
        );
        assert_eq!(sanitize_webapp_slug("   ", &url), "github-com");
    }

    #[test]
    fn sanitizes_shortcut_filenames_for_windows_and_macos() {
        assert_eq!(
            sanitize_shortcut_filename("GitHub: Issues / PRs?", "github"),
            "GitHub Issues  PRs"
        );
        assert_eq!(sanitize_shortcut_filename("...", "fallback"), "fallback");
        assert_eq!(sanitize_shortcut_filename("   ", "fallback"), "fallback");
    }
}
