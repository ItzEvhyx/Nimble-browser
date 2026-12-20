//! Process model, renderer sandbox, and runtime debug-surface hardening (Phase 2).
//!
//! Responsibilities:
//! - Enforce OS-native renderer sandboxing on Linux WebKitGTK contexts (regular,
//!   ephemeral/private, and default shell contexts) and grant read-only sandbox
//!   access solely to the bundled `libnimble_procname.so` web-extension directory.
//! - Strip dangerous runtime environment variables in release builds before any
//!   WebView or thread spawns (`WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS`,
//!   `WEBKIT_INSPECTOR_SERVER`, `WEBKIT_INSPECTOR_HTTP_SERVER`, and untrusted
//!   `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` overrides).
//! - Enforce strict separation between privileged shell WebViews (DevTools
//!   disabled in release builds) and untrusted content WebViews (user-invoked
//!   Web Inspector allowed without Tauri IPC capabilities).

/// Environment variables that must never remain active in release builds because
/// they disable the WebKitGTK renderer sandbox or expose remote debugging ports.
pub const LINUX_STRIPPED_RELEASE_ENV_VARS: &[&str] = &[
    "WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS",
    "WEBKIT_INSPECTOR_SERVER",
    "WEBKIT_INSPECTOR_HTTP_SERVER",
];

/// Environment variables that expose WebKit remote inspector ports on macOS.
pub const MACOS_STRIPPED_RELEASE_ENV_VARS: &[&str] =
    &["WEBKIT_INSPECTOR_SERVER", "WEBKIT_INSPECTOR_HTTP_SERVER"];

/// Whether DevTools may be enabled on privileged shell WebViews (`shell-topbar`,
/// `shell-topbar-*`, `shell-topbar-onboarding`).
///
/// Privileged shell WebViews hold Tauri IPC capabilities (`capabilities/shell.json`)
/// and MUST have DevTools hard-disabled in release builds across every OS.
#[inline]
pub const fn shell_devtools_enabled_for(is_debug_build: bool) -> bool {
    is_debug_build
}

/// Returns `true` only in debug builds so release builds lock down shell DevTools.
#[inline]
pub const fn shell_devtools_enabled() -> bool {
    shell_devtools_enabled_for(cfg!(debug_assertions))
}

/// User-invoked page inspection (Web Inspector) is a supported browser feature for
/// unprivileged content WebViews (`content-*`), which hold zero Tauri capabilities.
#[inline]
pub const fn content_devtools_enabled() -> bool {
    true
}

/// Resolves `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` with release-build fail-closed hardening.
///
/// In release builds (`is_release == true`), untrusted environment overrides are always
/// ignored so local environment injection cannot disable the WebView2 sandbox, site
/// isolation, or TLS verification, or open a remote debugging port. In debug builds,
/// an existing value is honored only when it is non-empty and does not contain known
/// security-bypass switches.
pub fn hardened_windows_webview2_browser_args(
    total_ram_mib: u64,
    existing: Option<&str>,
    is_release: bool,
) -> String {
    let baseline = crate::platform::default_windows_webview2_browser_args(total_ram_mib);
    if is_release {
        return baseline;
    }
    match existing.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) if !contains_disallowed_chromium_switch(raw) => raw.to_string(),
        _ => baseline,
    }
}

fn contains_disallowed_chromium_switch(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    for token in lower.split_whitespace() {
        let key = token.split('=').next().unwrap_or(token);
        if matches!(
            key,
            "--no-sandbox"
                | "--disable-gpu-sandbox"
                | "--disable-setuid-sandbox"
                | "--disable-seccomp-filter-sandbox"
                | "--no-zygote"
                | "--disable-web-security"
                | "--ignore-certificate-errors"
                | "--ignore-ssl-errors"
                | "--allow-running-insecure-content"
                | "--remote-debugging-port"
                | "--remote-debugging-pipe"
                | "--remote-debugging-address"
                | "--remote-allow-origins"
                | "--disable-site-isolation-trials"
        ) {
            return true;
        }
        if key == "--disable-features"
            && (token.contains("siteperprocess") || token.contains("isolateorigins"))
        {
            return true;
        }
    }
    false
}

/// Hardens the process environment at startup before any threads, GTK, WebKitGTK,
/// WKWebView, or WebView2 runtimes are initialized.
///
/// # Safety
/// Must be called from `main()` while the process is still single-threaded.
pub unsafe fn harden_process_environment_at_startup(is_release: bool) {
    #[cfg(target_os = "linux")]
    {
        if is_release {
            for key in LINUX_STRIPPED_RELEASE_ENV_VARS {
                unsafe {
                    std::env::remove_var(key);
                }
            }
            unsafe {
                std::env::set_var("WEBKIT_FORCE_SANDBOX", "1");
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if is_release {
            for key in MACOS_STRIPPED_RELEASE_ENV_VARS {
                unsafe {
                    std::env::remove_var(key);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let total_ram_mib = crate::task_manager::read_system_total_memory_bytes() / (1024 * 1024);
        let effective_mib = if total_ram_mib > 0 {
            total_ram_mib
        } else {
            8 * 1024
        };
        let existing = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
        let args =
            hardened_windows_webview2_browser_args(effective_mib, existing.as_deref(), is_release);
        unsafe {
            std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", args);
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = is_release;
    }
}

/// Enables WebKitGTK's bubblewrap/seccomp renderer sandbox on a `WebContext` before
/// any `WebView` is created on it, and exposes only the bundled `libnimble_procname.so`
/// directory read-only so sandboxed WebProcesses can load Nimble's native extension.
#[cfg(target_os = "linux")]
pub fn configure_linux_web_context(context: &webkit2gtk::WebContext) {
    use webkit2gtk::{TLSErrorsPolicy, WebContextExt, WebsiteDataManagerExt};

    context.set_sandbox_enabled(true);
    if let Some(dm) = context.website_data_manager() {
        dm.set_tls_errors_policy(TLSErrorsPolicy::Fail);
    }
    if let Some(so_path) = crate::ensure_procname_webext_so()
        && let Some(dir) = so_path.parent()
    {
        context.add_path_to_sandbox(dir, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_devtools_disabled_in_release_and_allowed_only_in_debug() {
        assert!(!shell_devtools_enabled_for(false));
        assert!(shell_devtools_enabled_for(true));
        assert!(content_devtools_enabled());
    }

    #[test]
    fn stripped_env_var_lists_cover_sandbox_disable_and_remote_inspectors() {
        assert!(
            LINUX_STRIPPED_RELEASE_ENV_VARS.contains(&"WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS")
        );
        assert!(LINUX_STRIPPED_RELEASE_ENV_VARS.contains(&"WEBKIT_INSPECTOR_SERVER"));
        assert!(LINUX_STRIPPED_RELEASE_ENV_VARS.contains(&"WEBKIT_INSPECTOR_HTTP_SERVER"));
        assert!(MACOS_STRIPPED_RELEASE_ENV_VARS.contains(&"WEBKIT_INSPECTOR_SERVER"));
        assert!(MACOS_STRIPPED_RELEASE_ENV_VARS.contains(&"WEBKIT_INSPECTOR_HTTP_SERVER"));
    }

    #[test]
    fn hardened_windows_webview2_args_ignore_env_override_in_release_and_reject_unsafe_debug_flags()
    {
        let baseline = crate::platform::default_windows_webview2_browser_args(16 * 1024);

        // Release builds unconditionally ignore any caller-supplied override, even benign ones.
        assert_eq!(
            hardened_windows_webview2_browser_args(16 * 1024, Some("--enable-logging"), true),
            baseline
        );
        assert_eq!(
            hardened_windows_webview2_browser_args(
                16 * 1024,
                Some("--no-sandbox --remote-debugging-port=9222"),
                true
            ),
            baseline
        );

        // Debug builds allow benign overrides but reject dangerous sandbox/debug/isolation flags.
        assert_eq!(
            hardened_windows_webview2_browser_args(16 * 1024, Some("--enable-logging"), false),
            "--enable-logging"
        );
        for bad in [
            "--no-sandbox",
            "--remote-debugging-port=9222",
            "--remote-debugging-pipe",
            "--disable-web-security",
            "--ignore-certificate-errors",
            "--disable-site-isolation-trials",
            "--disable-features=SitePerProcess",
        ] {
            assert_eq!(
                hardened_windows_webview2_browser_args(16 * 1024, Some(bad), false),
                baseline,
                "debug sanitizer must reject {bad}"
            );
        }
    }
}
