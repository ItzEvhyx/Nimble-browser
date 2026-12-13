//! Cross-platform app uninstallation and Windows Control Panel / Default Apps registration.
//!
//! Ensures non-technical users can view details or remove Nimble cleanly without opening a terminal:
//! - **Windows**:
//!   - NSIS (`Nimble-Setup-x64.exe`) and MSI installs register in Windows Control Panel
//!     (*Programs and Features*), *Settings -> Apps -> Installed apps*, and *Default apps*.
//!   - Script (`installer.ps1`) and portable installs self-register in
//!     `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nimble-Local` pointing
//!     to `"<nimble.exe>" --uninstall`, plus `HKCU\Software\Clients\StartMenuInternet\Nimble`
//!     so Control Panel, Installed apps, and Default apps work graphically with zero console window.
//! - **macOS**:
//!   - Standard `Nimble.app` in `/Applications` supports Launchpad, Spotlight, Finder -> Move to Trash,
//!     *System Settings -> General -> Storage -> Applications*, and *System Settings -> Desktop & Dock -> Default web browser*.
//!   - In-app uninstall cleans optional CLI/data and moves `Nimble.app` to Trash (with admin fallback).
//! - **Linux**:
//!   - User-space installs (`~/.local/bin/nimble`) support in-app cleanup of binary, XDG desktop entry,
//!     icons, and optional profile data; `.deb`/system packages direct users to their package manager.

use std::path::{Path, PathBuf};

use serde::Serialize;

const BUNDLE_ID: &str = "io.github.itzevhyx.nimble";

#[cfg(windows)]
const WINDOWS_UNINSTALL_ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
#[cfg(windows)]
const NSIS_UNINSTALL_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Nimble";
#[cfg(windows)]
const LOCAL_UNINSTALL_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Nimble-Local";
#[cfg(windows)]
const LEGACY_UNINSTALL_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\NimbleBrowser";
#[cfg(windows)]
const PUBLISHER: &str = "ItzEvhyx";
#[cfg(windows)]
const HOMEPAGE: &str = "https://github.com/ItzEvhyx/Nimble-browser";
#[cfg(windows)]
const HELP_URL: &str = "https://github.com/ItzEvhyx/Nimble-browser";

/// Describes how Nimble is installed on this machine and how it can be uninstalled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallInfo {
    /// Whether one-click in-app uninstall is available for this installation.
    pub supported: bool,
    /// Machine-readable installation/uninstall strategy:
    /// `"nsis"`, `"msi"`, `"windows-local"`, `"macos-app"`, `"linux-local"`,
    /// `"linux-package"`, or `"dev"`.
    pub method: String,
    /// Short description shown in Settings and the Uninstall confirmation modal.
    pub summary: String,
    /// Non-technical OS steps shown in Settings.
    pub manual_steps: Vec<String>,
}

/// Returns `true` when `exe` lives inside a Cargo build output directory
/// (`.../target/debug/...`, `.../target/release/...`, or `.../target/<triple>/...`).
pub fn is_dev_build_path(exe: &Path) -> bool {
    let parts: Vec<String> = exe
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    for (idx, part) in parts.iter().enumerate() {
        if part == "target" {
            let next1 = parts.get(idx + 1).map(String::as_str);
            let next2 = parts.get(idx + 2).map(String::as_str);
            if matches!(next1, Some("debug" | "release"))
                || matches!(next2, Some("debug" | "release"))
            {
                return true;
            }
        }
    }
    false
}

/// Locate the enclosing `.app` bundle directory when running from
/// `<...>/Nimble.app/Contents/MacOS/<binary>` outside a Cargo dev build tree.
#[cfg(any(target_os = "macos", test))]
pub fn find_macos_app_bundle(exe: &Path) -> Option<PathBuf> {
    if is_dev_build_path(exe) {
        return None;
    }
    let macos_dir = exe.parent()?;
    if !macos_dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("MacOS"))
    {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if !contents_dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("Contents"))
    {
        return None;
    }
    let app_bundle = contents_dir.parent()?;
    let bundle_name = app_bundle.file_name().and_then(|n| n.to_str())?;
    if bundle_name.to_ascii_lowercase().ends_with(".app") {
        Some(app_bundle.to_path_buf())
    } else {
        None
    }
}

/// Extract an MSI GUID product code (`{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`) from
/// a Windows `UninstallString` such as `MsiExec.exe /I{...}` or `MsiExec.exe /X{...}`.
#[cfg(any(windows, test))]
pub fn extract_msi_product_code(uninstall_string: &str) -> Option<String> {
    let lower = uninstall_string.to_ascii_lowercase();
    if !lower.contains("msiexec") {
        return None;
    }
    let start = uninstall_string.find('{')?;
    let end = uninstall_string[start..].find('}')? + start;
    let candidate = &uninstall_string[start..=end];
    if candidate.len() == 38
        && candidate.starts_with('{')
        && candidate.ends_with('}')
        && candidate[1..37]
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() || ch == '-')
    {
        Some(candidate.to_owned())
    } else {
        None
    }
}

/// Parse the leading executable path from a Windows `UninstallString` (quoted or unquoted).
#[cfg(any(windows, test))]
pub fn parse_uninstall_executable_path(uninstall_string: &str) -> Option<PathBuf> {
    let trimmed = uninstall_string.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let path = rest[..end].trim();
        if path.is_empty() {
            None
        } else {
            Some(PathBuf::from(path))
        }
    } else {
        let first = trimmed.split_whitespace().next()?;
        Some(PathBuf::from(first))
    }
}

/// Build the Windows Control Panel `UninstallString` / `QuietUninstallString` for a local install.
#[cfg(any(windows, test))]
pub fn build_windows_uninstall_command(exe: &Path, quiet: bool) -> String {
    if quiet {
        format!("\"{}\" --uninstall --yes", exe.display())
    } else {
        format!("\"{}\" --uninstall", exe.display())
    }
}

/// Remove `dir_to_remove` from a semicolon-delimited Windows `PATH` value (case-insensitive,
/// ignoring trailing slashes). Returns `Some(updated)` only if the value changed.
#[cfg(any(windows, test))]
pub fn remove_dir_from_windows_path_str(current_path: &str, dir_to_remove: &str) -> Option<String> {
    let target = normalize_windows_dir(dir_to_remove);
    if target.is_empty() {
        return None;
    }
    let mut kept = Vec::new();
    let mut removed = false;
    for segment in current_path.split(';') {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }
        if normalize_windows_dir(trimmed) == target {
            removed = true;
        } else {
            kept.push(trimmed);
        }
    }
    if removed { Some(kept.join(";")) } else { None }
}

#[cfg(any(windows, test))]
fn normalize_windows_dir(raw: &str) -> String {
    raw.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// Return `true` if `exe` is installed in the user's `~/.local/bin` directory on Linux.
#[cfg(any(target_os = "linux", test))]
pub fn is_linux_user_space_install(exe: &Path, home: &Path) -> bool {
    if is_dev_build_path(exe) {
        return false;
    }
    let local_bin = home.join(".local").join("bin");
    exe.parent().is_some_and(|parent| parent == local_bin)
}

#[cfg(any(windows, test))]
fn classify_windows_uninstall(
    exe: &Path,
    has_nsis_uninstaller: bool,
    has_msi_product: bool,
) -> UninstallInfo {
    let manual_steps = vec![
        "Open Windows Settings -> Apps -> Installed apps (or Control Panel -> Programs and Features).".to_owned(),
        "Find Nimble in the list, click Uninstall, and follow the prompt — no terminal needed.".to_owned(),
        "Or click Uninstall Nimble below to launch removal right away.".to_owned(),
    ];

    if is_dev_build_path(exe) {
        return UninstallInfo {
            supported: false,
            method: "dev".to_owned(),
            summary: "In-app uninstall is disabled while running from a local development build."
                .to_owned(),
            manual_steps,
        };
    }

    if has_nsis_uninstaller {
        UninstallInfo {
            supported: true,
            method: "nsis".to_owned(),
            summary: "Closes Nimble and opens the Windows uninstaller wizard.".to_owned(),
            manual_steps,
        }
    } else if has_msi_product {
        UninstallInfo {
            supported: true,
            method: "msi".to_owned(),
            summary: "Closes Nimble and opens Windows Installer removal.".to_owned(),
            manual_steps,
        }
    } else {
        UninstallInfo {
            supported: true,
            method: "windows-local".to_owned(),
            summary: "Closes Nimble and removes the app binary, Start Menu shortcut, and Control Panel entry."
                .to_owned(),
            manual_steps,
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn classify_macos_uninstall(exe: &Path) -> UninstallInfo {
    let manual_steps = vec![
        "Quit Nimble first (press Cmd+Q).".to_owned(),
        "Open Finder -> Applications and drag Nimble to the Trash (or right-click -> Move to Trash)."
            .to_owned(),
        "You can also remove Nimble from System Settings -> General -> Storage -> Applications."
            .to_owned(),
        "Or click Uninstall Nimble below to quit and move Nimble.app to the Trash automatically."
            .to_owned(),
    ];

    if is_dev_build_path(exe) {
        return UninstallInfo {
            supported: false,
            method: "dev".to_owned(),
            summary: "In-app uninstall is disabled while running from a local development build."
                .to_owned(),
            manual_steps,
        };
    }

    if find_macos_app_bundle(exe).is_some() {
        UninstallInfo {
            supported: true,
            method: "macos-app".to_owned(),
            summary: "Quits Nimble, removes any CLI launcher, and moves Nimble.app to the Trash."
                .to_owned(),
            manual_steps,
        }
    } else {
        UninstallInfo {
            supported: false,
            method: "dev".to_owned(),
            summary: "Drag Nimble.app from Applications to the Trash after quitting Nimble."
                .to_owned(),
            manual_steps,
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn classify_linux_uninstall(exe: &Path, home: Option<&Path>) -> UninstallInfo {
    if is_dev_build_path(exe) {
        return UninstallInfo {
            supported: false,
            method: "dev".to_owned(),
            summary: "In-app uninstall is disabled while running from a local development build."
                .to_owned(),
            manual_steps: vec![
                "If installed via installer.sh, run `installer.sh --uninstall` or click Uninstall Nimble from an installed build.".to_owned(),
                "If installed via the .deb package, run `sudo apt remove nimble` or use your Software Center.".to_owned(),
            ],
        };
    }

    if let Some(home_dir) = home
        && is_linux_user_space_install(exe, home_dir)
    {
        return UninstallInfo {
            supported: true,
            method: "linux-local".to_owned(),
            summary: "Closes Nimble and removes the binary in ~/.local/bin, desktop launcher entry, and icons."
                .to_owned(),
            manual_steps: vec![
                "Click Uninstall Nimble below, or run the installer with `--uninstall`.".to_owned(),
            ],
        };
    }

    UninstallInfo {
        supported: false,
        method: "linux-package".to_owned(),
        summary: "Nimble is installed system-wide. Uninstall it using your Software Center or `sudo apt remove nimble`."
            .to_owned(),
        manual_steps: vec![
            "Open your system Software Center and remove Nimble, or run `sudo apt remove nimble` in your terminal."
                .to_owned(),
            "To also remove saved browsing data, delete ~/.local/share/io.github.itzevhyx.nimble."
                .to_owned(),
        ],
    }
}

/// Inspect the running executable and host OS to determine uninstall capabilities & guidance.
pub fn collect_uninstall_info(exe: &Path) -> UninstallInfo {
    #[cfg(windows)]
    {
        let has_nsis = nsis_uninstaller_beside(exe).is_some();
        let has_msi = !has_nsis && find_windows_msi_product_code().is_some();
        classify_windows_uninstall(exe, has_nsis, has_msi)
    }
    #[cfg(target_os = "macos")]
    {
        classify_macos_uninstall(exe)
    }
    #[cfg(target_os = "linux")]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        classify_linux_uninstall(exe, home.as_deref())
    }
}

/// On Windows, ensure installed copies of `nimble.exe` appear in Control Panel
/// (*Programs and Features*), *Settings -> Apps -> Installed apps*, and *Default apps*
/// without duplicating official NSIS or MSI registrations.
#[cfg(windows)]
pub fn ensure_windows_control_panel_registration() {
    if cfg!(debug_assertions) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if is_dev_build_path(&exe) {
        return;
    }

    // Always ensure Default Apps browser registration points to the active installed binary.
    let _ = register_windows_browser_associations(&exe);

    // Clean up legacy key if present.
    cleanup_legacy_uninstall_key();

    if nsis_uninstaller_beside(&exe).is_some() {
        cleanup_stale_local_uninstall_key();
        return;
    }
    if has_valid_nsis_registration() || find_windows_msi_product_code().is_some() {
        return;
    }
    let _ = register_windows_local_uninstall_entry(&exe);
}

#[cfg(not(windows))]
pub fn ensure_windows_control_panel_registration() {}

/// Standalone `--uninstall` entry point invoked directly by Windows Control Panel /
/// Settings -> Installed apps (runs before WebView2 / Tauri initialization so it is
/// instant and displays zero console window).
pub fn run_standalone_uninstall(args: &[String]) -> u8 {
    let quiet = args
        .iter()
        .any(|a| a == "--yes" || a == "-y" || a.eq_ignore_ascii_case("/S"));
    let keep_data = args.iter().any(|a| a == "--keep-data");

    #[cfg(windows)]
    {
        let Ok(raw_exe) = std::env::current_exe() else {
            return 1;
        };
        if is_dev_build_path(&raw_exe) {
            if !quiet {
                show_windows_message_box(
                    "Uninstall Nimble",
                    "Uninstall cannot be run from a local development build.",
                    false,
                );
            }
            return 1;
        }

        if let Some(nsis_uninst) = nsis_uninstaller_beside(&raw_exe) {
            stop_windows_nimble_processes();
            let mut cmd = std::process::Command::new(&nsis_uninst);
            if quiet {
                cmd.arg("/S");
            }
            if !keep_data {
                cmd.arg("/DELETEAPPDATA");
            }
            return if cmd.spawn().is_ok() { 0 } else { 1 };
        }

        if !quiet {
            let confirmed = show_windows_confirm_box(
                "Uninstall Nimble",
                "Uninstall Nimble Browser and remove the app, Start Menu shortcut, and Control Panel entry?",
            );
            if !confirmed {
                return 0;
            }
        }

        if let Err(err) = perform_windows_local_uninstall(&raw_exe, keep_data) {
            if !quiet {
                show_windows_message_box(
                    "Uninstall Nimble",
                    &format!("Nimble could not be completely removed: {err}"),
                    true,
                );
            }
            return 1;
        }

        if !quiet {
            show_windows_message_box(
                "Uninstall Nimble",
                "Nimble Browser has been uninstalled.",
                false,
            );
        }
        0
    }

    #[cfg(not(windows))]
    {
        let _ = (quiet, keep_data);
        eprintln!(
            "Use Nimble -> Settings -> System & reset -> Uninstall Nimble, or run installer.sh --uninstall."
        );
        1
    }
}

/// Perform the platform uninstall handoff initiated from in-app Settings.
/// The caller exits the application immediately if this returns `Ok(())`.
pub fn execute_in_app_uninstall(keep_data: bool) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|_| "Could not locate the Nimble executable.".to_owned())?;
    let info = collect_uninstall_info(&exe);
    if !info.supported {
        return Err(info.summary);
    }

    #[cfg(windows)]
    {
        if let Some(nsis_uninst) = nsis_uninstaller_beside(&exe) {
            let mut cmd = std::process::Command::new(&nsis_uninst);
            if !keep_data {
                cmd.arg("/DELETEAPPDATA");
            }
            cmd.spawn()
                .map_err(|err| format!("Could not launch the Windows uninstaller: {err}"))?;
            return Ok(());
        }
        if let Some(product_code) = find_windows_msi_product_code() {
            std::process::Command::new("msiexec.exe")
                .args(["/x", &product_code])
                .spawn()
                .map_err(|err| format!("Could not launch Windows Installer removal: {err}"))?;
            return Ok(());
        }
        perform_windows_local_uninstall(&exe, keep_data)?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        perform_macos_app_uninstall(&exe, keep_data)
    }

    #[cfg(target_os = "linux")]
    {
        perform_linux_local_uninstall(&exe, keep_data)
    }
}

// ── Windows implementation ────────────────────────────────────────────────────

#[cfg(windows)]
fn nsis_uninstaller_beside(exe: &Path) -> Option<PathBuf> {
    let candidate = exe.parent()?.join("uninstall.exe");
    candidate.is_file().then_some(candidate)
}

#[cfg(windows)]
fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub(crate) fn read_reg_string(
    root: windows_sys::Win32::System::Registry::HKEY,
    subkey: &str,
    value_name: &str,
) -> Option<(String, u32)> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };

    let subkey_w = wide_null(subkey);
    let val_w = wide_null(value_name);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != ERROR_SUCCESS {
            return None;
        }
        let mut reg_type: u32 = 0;
        let mut size: u32 = 0;
        let query_len = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut size,
        );
        if query_len != ERROR_SUCCESS
            || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ)
            || size == 0
        {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let mut actual_size = (buf.len() * std::mem::size_of::<u16>()) as u32;
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            buf.as_mut_ptr().cast::<u8>(),
            &mut actual_size,
        );
        RegCloseKey(hkey);
        if status != ERROR_SUCCESS {
            return None;
        }
        let len_u16 = (actual_size as usize) / 2;
        let slice = &buf[..len_u16.min(buf.len())];
        let trimmed_len = slice.iter().rposition(|&c| c != 0).map_or(0, |i| i + 1);
        Some((String::from_utf16_lossy(&slice[..trimmed_len]), reg_type))
    }
}

#[cfg(windows)]
fn set_reg_string(
    hkey: windows_sys::Win32::System::Registry::HKEY,
    name: &str,
    value: &str,
    reg_type: u32,
) {
    use windows_sys::Win32::System::Registry::RegSetValueExW;

    let name_w = wide_null(name);
    let value_w = wide_null(value);
    let byte_len = (value_w.len() * std::mem::size_of::<u16>()) as u32;
    unsafe {
        let _ = RegSetValueExW(
            hkey,
            name_w.as_ptr(),
            0,
            reg_type,
            value_w.as_ptr().cast::<u8>(),
            byte_len,
        );
    }
}

#[cfg(windows)]
fn set_reg_dword(hkey: windows_sys::Win32::System::Registry::HKEY, name: &str, value: u32) {
    use windows_sys::Win32::System::Registry::{REG_DWORD, RegSetValueExW};

    let name_w = wide_null(name);
    unsafe {
        let _ = RegSetValueExW(
            hkey,
            name_w.as_ptr(),
            0,
            REG_DWORD,
            (&value as *const u32).cast::<u8>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(windows)]
fn create_hkcu_key_and_set(subkey: &str, entries: &[(&str, &str)]) -> Result<(), String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW,
    };

    let subkey_w = wide_null(subkey);
    let mut hkey: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(format!("RegCreateKeyExW({subkey}) failed with code {rc}"));
    }
    for (name, value) in entries {
        set_reg_string(hkey, name, value, REG_SZ);
    }
    unsafe {
        RegCloseKey(hkey);
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn register_windows_browser_associations(exe: &Path) -> Result<(), String> {
    let exe_quoted = format!("\"{}\"", exe.display());
    let icon = format!("\"{}\",0", exe.display());
    let open_url = format!("\"{}\" \"%1\"", exe.display());

    create_hkcu_key_and_set(
        r"Software\Clients\StartMenuInternet\Nimble",
        &[("", "Nimble")],
    )?;
    create_hkcu_key_and_set(
        r"Software\Clients\StartMenuInternet\Nimble\DefaultIcon",
        &[("", &icon)],
    )?;
    create_hkcu_key_and_set(
        r"Software\Clients\StartMenuInternet\Nimble\shell\open\command",
        &[("", &exe_quoted)],
    )?;
    create_hkcu_key_and_set(
        r"Software\Clients\StartMenuInternet\Nimble\Capabilities",
        &[
            ("ApplicationName", "Nimble"),
            (
                "ApplicationDescription",
                "Nimble - Lightweight personal desktop browser",
            ),
            ("ApplicationIcon", &icon),
        ],
    )?;
    create_hkcu_key_and_set(
        r"Software\Clients\StartMenuInternet\Nimble\Capabilities\Startmenu",
        &[("StartMenuInternet", "Nimble")],
    )?;
    create_hkcu_key_and_set(
        r"Software\Clients\StartMenuInternet\Nimble\Capabilities\URLAssociations",
        &[("http", "NimbleHTML"), ("https", "NimbleHTML")],
    )?;
    create_hkcu_key_and_set(
        r"Software\Clients\StartMenuInternet\Nimble\Capabilities\FileAssociations",
        &[
            (".htm", "NimbleHTML"),
            (".html", "NimbleHTML"),
            (".xhtml", "NimbleHTML"),
            (".pdf", "NimbleHTML"),
        ],
    )?;
    create_hkcu_key_and_set(
        r"Software\RegisteredApplications",
        &[(
            "Nimble",
            r"Software\Clients\StartMenuInternet\Nimble\Capabilities",
        )],
    )?;
    create_hkcu_key_and_set(
        r"Software\Classes\NimbleHTML",
        &[("", "Nimble HTML Document")],
    )?;
    create_hkcu_key_and_set(r"Software\Classes\NimbleHTML\DefaultIcon", &[("", &icon)])?;
    create_hkcu_key_and_set(
        r"Software\Classes\NimbleHTML\shell\open\command",
        &[("", &open_url)],
    )?;
    Ok(())
}

#[cfg(windows)]
fn has_valid_nsis_registration() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        if let Some((uninstall_str, _)) =
            read_reg_string(root, NSIS_UNINSTALL_SUBKEY, "UninstallString")
            && let Some(path) = parse_uninstall_executable_path(&uninstall_str)
            && path.is_file()
        {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn cleanup_stale_local_uninstall_key() {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};

    let Some((uninstall_str, _)) =
        read_reg_string(HKEY_CURRENT_USER, LOCAL_UNINSTALL_SUBKEY, "UninstallString")
    else {
        return;
    };
    let still_exists = parse_uninstall_executable_path(&uninstall_str).is_some_and(|p| p.is_file());
    if !still_exists {
        let subkey_w = wide_null(LOCAL_UNINSTALL_SUBKEY);
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, subkey_w.as_ptr());
        }
    }
}

#[cfg(windows)]
fn cleanup_legacy_uninstall_key() {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    let subkey_w = wide_null(LEGACY_UNINSTALL_SUBKEY);
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, subkey_w.as_ptr());
    }
}

#[cfg(windows)]
fn find_windows_msi_product_code() -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW,
        RegOpenKeyExW,
    };

    let root_path_w = wide_null(WINDOWS_UNINSTALL_ROOT);
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(hive, root_path_w.as_ptr(), 0, KEY_READ, &mut hkey) != ERROR_SUCCESS {
                continue;
            }
            let mut index: u32 = 0;
            loop {
                let mut name_buf = [0u16; 256];
                let mut name_len = name_buf.len() as u32;
                let rc = RegEnumKeyExW(
                    hkey,
                    index,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                if rc != ERROR_SUCCESS {
                    break;
                }
                index += 1;
                let child = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                if !child.starts_with('{') {
                    continue;
                }
                let full_subkey = format!("{WINDOWS_UNINSTALL_ROOT}\\{child}");
                let is_nimble =
                    read_reg_string(hive, &full_subkey, "DisplayName").is_some_and(|(name, _)| {
                        name.eq_ignore_ascii_case("Nimble")
                            || name.eq_ignore_ascii_case("Nimble Browser")
                    });
                if !is_nimble {
                    continue;
                }
                if let Some((uninstall_str, _)) =
                    read_reg_string(hive, &full_subkey, "UninstallString")
                    && let Some(code) = extract_msi_product_code(&uninstall_str)
                {
                    RegCloseKey(hkey);
                    return Some(code);
                }
            }
            RegCloseKey(hkey);
        }
    }
    None
}

#[cfg(windows)]
fn register_windows_local_uninstall_entry(exe: &Path) -> Result<(), String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW,
    };

    let install_dir = exe
        .parent()
        .ok_or_else(|| "Could not determine install directory".to_owned())?;

    let total_bytes: u64 = std::fs::metadata(exe).map(|m| m.len()).unwrap_or(0);
    let estimated_kb = ((total_bytes.div_ceil(1024)) as u32).max(1024);

    let subkey_w = wide_null(LOCAL_UNINSTALL_SUBKEY);
    let mut hkey: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(format!("RegCreateKeyExW failed with code {rc}"));
    }

    let icon = format!("\"{}\",0", exe.display());
    let install_loc = install_dir.display().to_string();
    let uninst = build_windows_uninstall_command(exe, false);
    let quiet_uninst = build_windows_uninstall_command(exe, true);

    set_reg_string(hkey, "DisplayName", "Nimble", REG_SZ);
    set_reg_string(hkey, "DisplayVersion", env!("CARGO_PKG_VERSION"), REG_SZ);
    set_reg_string(hkey, "Publisher", PUBLISHER, REG_SZ);
    set_reg_string(hkey, "DisplayIcon", &icon, REG_SZ);
    set_reg_string(hkey, "InstallLocation", &install_loc, REG_SZ);
    set_reg_string(hkey, "URLInfoAbout", HOMEPAGE, REG_SZ);
    set_reg_string(hkey, "HelpLink", HELP_URL, REG_SZ);
    set_reg_string(hkey, "UninstallString", &uninst, REG_SZ);
    set_reg_string(hkey, "QuietUninstallString", &quiet_uninst, REG_SZ);
    set_reg_dword(hkey, "EstimatedSize", estimated_kb);
    set_reg_dword(hkey, "NoModify", 1);
    set_reg_dword(hkey, "NoRepair", 1);

    unsafe {
        RegCloseKey(hkey);
    }
    Ok(())
}

#[cfg(windows)]
fn show_windows_confirm_box(title: &str, message: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MessageBoxW,
    };

    let title_w = wide_null(title);
    let msg_w = wide_null(message);
    let res = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            msg_w.as_ptr(),
            title_w.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        )
    };
    res == IDYES
}

#[cfg(windows)]
fn show_windows_message_box(title: &str, message: &str, is_error: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW,
    };

    let title_w = wide_null(title);
    let msg_w = wide_null(message);
    let icon = if is_error {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            msg_w.as_ptr(),
            title_w.as_ptr(),
            MB_OK | icon,
        );
    }
}

#[cfg(windows)]
fn stop_windows_nimble_processes() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let my_pid = std::process::id();
    let pid_filter = format!("PID ne {my_pid}");
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/IM", "nimble.exe", "/FI", &pid_filter])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    std::thread::sleep(std::time::Duration::from_millis(250));
}

#[cfg(windows)]
fn remove_windows_user_path_entry(dir: &Path) {
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LPARAM};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegOpenKeyExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };

    let Some((current_path, reg_type)) = read_reg_string(HKEY_CURRENT_USER, "Environment", "Path")
    else {
        return;
    };
    let dir_str = dir.display().to_string();
    let Some(updated) = remove_dir_from_windows_path_str(&current_path, &dir_str) else {
        return;
    };

    let env_subkey = wide_null("Environment");
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            env_subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        ) == ERROR_SUCCESS
        {
            set_reg_string(hkey, "Path", &updated, reg_type);
            RegCloseKey(hkey);
            let mut result: usize = 0;
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                env_subkey.as_ptr() as LPARAM,
                SMTO_ABORTIFHUNG,
                1000,
                &mut result,
            );
        }
    }
}

#[cfg(windows)]
fn perform_windows_local_uninstall(exe: &Path, keep_data: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteTreeW, RegDeleteValueW,
        RegOpenKeyExW,
    };

    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    stop_windows_nimble_processes();

    // 1. Remove Start Menu & Desktop shortcuts and optional user data.
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        let _ = std::fs::remove_file(
            appdata
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Nimble.lnk"),
        );
        if !keep_data {
            let _ = std::fs::remove_dir_all(appdata.join(BUNDLE_ID));
        }
    }
    if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        && !keep_data
    {
        let _ = std::fs::remove_dir_all(local_appdata.join(BUNDLE_ID));
    }
    if let Some(userprofile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        let _ = std::fs::remove_file(userprofile.join("Desktop").join("Nimble.lnk"));
    }

    // 2. Remove Windows Control Panel & Default Apps registrations.
    for subkey in [
        LOCAL_UNINSTALL_SUBKEY,
        LEGACY_UNINSTALL_SUBKEY,
        r"Software\Clients\StartMenuInternet\Nimble",
        r"Software\Classes\NimbleHTML",
    ] {
        let subkey_w = wide_null(subkey);
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, subkey_w.as_ptr());
        }
    }
    unsafe {
        let reg_apps_w = wide_null(r"Software\RegisteredApplications");
        let val_w = wide_null("Nimble");
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            reg_apps_w.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        ) == ERROR_SUCCESS
        {
            let _ = RegDeleteValueW(hkey, val_w.as_ptr());
            RegCloseKey(hkey);
        }
    }

    // 3. Remove ~/.local/bin from User PATH if `nimble.exe` is the sole remaining file.
    if let Some(userprofile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        let local_bin = userprofile.join(".local").join("bin");
        if exe.parent().is_some_and(|p| {
            normalize_windows_dir(&p.display().to_string())
                == normalize_windows_dir(&local_bin.display().to_string())
        }) {
            let other_entries_exist = std::fs::read_dir(&local_bin)
                .ok()
                .map(|entries| {
                    entries.filter_map(|e| e.ok()).any(|entry| {
                        entry
                            .file_name()
                            .to_str()
                            .is_none_or(|n| !n.eq_ignore_ascii_case("nimble.exe"))
                    })
                })
                .unwrap_or(true);
            if !other_entries_exist {
                remove_windows_user_path_entry(&local_bin);
            }
        }
    }

    // 4. Schedule hidden self-deletion of `nimble.exe` once this process exits.
    let cleanup_script_path =
        std::env::temp_dir().join(format!("nimble-uninstall-{}.cmd", std::process::id()));
    let cleanup_script = concat!(
        "@echo off\r\n",
        "for /L %%I in (1,1,20) do (\r\n",
        "  del /f /q \"%NIMBLE_DEL_EXE%\" >nul 2>&1\r\n",
        "  if not exist \"%NIMBLE_DEL_EXE%\" goto cleanup_dir\r\n",
        "  ping -n 2 127.0.0.1 >nul\r\n",
        ")\r\n",
        ":cleanup_dir\r\n",
        "if defined NIMBLE_DEL_DIR rmdir \"%NIMBLE_DEL_DIR%\" >nul 2>&1\r\n",
        "del /f /q \"%~f0\" >nul 2>&1\r\n",
    );
    std::fs::write(&cleanup_script_path, cleanup_script)
        .map_err(|err| format!("Failed to prepare cleanup script: {err}"))?;

    let mut cmd = std::process::Command::new("cmd.exe");
    cmd.args(["/C", &cleanup_script_path.to_string_lossy()])
        .env("NIMBLE_DEL_EXE", exe)
        .creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    if let (Some(parent), Some(local_appdata)) = (
        exe.parent(),
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
    ) {
        let default_app_dir = local_appdata.join("Nimble");
        if normalize_windows_dir(&parent.display().to_string())
            == normalize_windows_dir(&default_app_dir.display().to_string())
        {
            cmd.env("NIMBLE_DEL_DIR", parent);
        }
    }

    cmd.spawn()
        .map_err(|err| format!("Failed to start final cleanup helper: {err}"))?;
    Ok(())
}

// ── macOS implementation ──────────────────────────────────────────────────────

#[cfg(target_os = "macos")]
fn perform_macos_app_uninstall(exe: &Path, keep_data: bool) -> Result<(), String> {
    let app_bundle = find_macos_app_bundle(exe)
        .ok_or_else(|| "Nimble is not running from an installed .app bundle.".to_owned())?;

    if let Some(home_dir) = std::env::var_os("HOME").map(PathBuf::from) {
        let _ = std::fs::remove_file(home_dir.join(".local").join("bin").join("nimble"));
        if !keep_data {
            let lib = home_dir.join("Library");
            let _ = std::fs::remove_dir_all(lib.join("Application Support").join(BUNDLE_ID));
            let _ = std::fs::remove_dir_all(lib.join("Caches").join(BUNDLE_ID));
            let _ = std::fs::remove_dir_all(lib.join("WebKit").join(BUNDLE_ID));
            let _ =
                std::fs::remove_file(lib.join("Preferences").join(format!("{BUNDLE_ID}.plist")));
        }
    }

    let helper = concat!(
        "pid=\"$1\"; app=\"$2\"; i=0; ",
        "while [ \"$i\" -lt 40 ] && kill -0 \"$pid\" 2>/dev/null; do sleep 0.25; i=$((i + 1)); done; ",
        "if [ -d \"$app\" ]; then ",
        "  osascript -e 'on run argv' ",
        "    -e 'tell application \"Finder\" to delete (POSIX file (item 1 of argv) as alias)' ",
        "    -e 'end run' -- \"$app\" >/dev/null 2>&1 || true; ",
        "fi; ",
        "if [ -d \"$app\" ]; then rm -rf \"$app\" >/dev/null 2>&1 || true; fi; ",
        "if [ -d \"$app\" ]; then ",
        "  osascript -e 'on run argv' ",
        "    -e 'do shell script \"rm -rf \" & quoted form of (item 1 of argv) with administrator privileges' ",
        "    -e 'end run' -- \"$app\" >/dev/null 2>&1 || true; ",
        "fi"
    );

    std::process::Command::new("/bin/sh")
        .args([
            "-c",
            helper,
            "_",
            &std::process::id().to_string(),
            &app_bundle.to_string_lossy(),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|err| format!("Failed to start macOS removal helper: {err}"))?;
    Ok(())
}

// ── Linux implementation ──────────────────────────────────────────────────────

#[cfg(target_os = "linux")]
fn perform_linux_local_uninstall(exe: &Path, keep_data: bool) -> Result<(), String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "Could not determine HOME directory.".to_owned())?;
    if !is_linux_user_space_install(exe, &home) {
        return Err(
            "Nimble is installed system-wide. Uninstall it with `sudo apt remove nimble` or your Software Center."
                .to_owned(),
        );
    }

    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("share"));
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let cache_home = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".cache"));

    let apps_dir = data_home.join("applications");
    let _ = std::fs::remove_file(apps_dir.join("nimble.desktop"));
    let icons_base = data_home.join("icons").join("hicolor");
    for sz in ["32x32", "64x64", "128x128", "256x256", "512x512"] {
        let _ = std::fs::remove_file(icons_base.join(sz).join("apps").join("nimble.png"));
    }
    let _ = std::fs::remove_file(icons_base.join("scalable").join("apps").join("nimble.svg"));
    let _ = std::process::Command::new("update-desktop-database")
        .arg(&apps_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();

    if !keep_data {
        let _ = std::fs::remove_dir_all(data_home.join(BUNDLE_ID));
        let _ = std::fs::remove_dir_all(config_home.join(BUNDLE_ID));
        let _ = std::fs::remove_dir_all(cache_home.join(BUNDLE_ID));
    }

    let _ = std::fs::remove_file(exe);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_dev_build_paths_accurately_across_platforms() {
        assert!(is_dev_build_path(Path::new(
            "/home/user/Nimble-browser/src-tauri/target/debug/nimble"
        )));
        assert!(is_dev_build_path(Path::new(
            "/home/user/Nimble-browser/src-tauri/target/release/nimble"
        )));
        assert!(is_dev_build_path(Path::new(
            "/home/user/Nimble-browser/src-tauri/target/x86_64-apple-darwin/release/bundle/macos/Nimble.app/Contents/MacOS/nimble"
        )));
        assert!(!is_dev_build_path(Path::new(
            "/Applications/Nimble.app/Contents/MacOS/nimble"
        )));
        assert!(!is_dev_build_path(Path::new(
            "/home/user/.local/bin/nimble"
        )));
        assert!(!is_dev_build_path(Path::new("/usr/bin/nimble")));
    }

    #[test]
    fn finds_macos_app_bundle_only_for_installed_bundles() {
        assert_eq!(
            find_macos_app_bundle(Path::new("/Applications/Nimble.app/Contents/MacOS/nimble")),
            Some(PathBuf::from("/Applications/Nimble.app"))
        );
        assert_eq!(
            find_macos_app_bundle(Path::new(
                "/Users/alex/Applications/Nimble.app/Contents/MacOS/nimble"
            )),
            Some(PathBuf::from("/Users/alex/Applications/Nimble.app"))
        );
        assert_eq!(
            find_macos_app_bundle(Path::new(
                "/Users/alex/Nimble-browser/src-tauri/target/release/bundle/macos/Nimble.app/Contents/MacOS/nimble"
            )),
            None
        );
    }

    #[test]
    fn parses_windows_uninstall_strings_and_classifies_platforms() {
        assert_eq!(
            extract_msi_product_code("MsiExec.exe /X{12345678-90AB-CDEF-1234-567890ABCDEF}"),
            Some("{12345678-90AB-CDEF-1234-567890ABCDEF}".to_owned())
        );
        assert_eq!(
            parse_uninstall_executable_path(r#""C:\Users\Alex\.local\bin\nimble.exe" --uninstall"#),
            Some(PathBuf::from(r"C:\Users\Alex\.local\bin\nimble.exe"))
        );

        let exe = Path::new(r"C:\Users\Alex\.local\bin\nimble.exe");
        assert_eq!(
            build_windows_uninstall_command(exe, false),
            r#""C:\Users\Alex\.local\bin\nimble.exe" --uninstall"#
        );
        assert_eq!(
            build_windows_uninstall_command(exe, true),
            r#""C:\Users\Alex\.local\bin\nimble.exe" --uninstall --yes"#
        );

        let win_nsis = classify_windows_uninstall(exe, true, false);
        assert!(win_nsis.supported);
        assert_eq!(win_nsis.method, "nsis");

        let mac_app =
            classify_macos_uninstall(Path::new("/Applications/Nimble.app/Contents/MacOS/nimble"));
        assert!(mac_app.supported);
        assert_eq!(mac_app.method, "macos-app");

        let linux_local = classify_linux_uninstall(
            Path::new("/home/alex/.local/bin/nimble"),
            Some(Path::new("/home/alex")),
        );
        assert!(linux_local.supported);
        assert_eq!(linux_local.method, "linux-local");
    }
}
