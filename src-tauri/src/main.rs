// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();

    // Handle standalone `--uninstall` (invoked by Windows Control Panel / Settings -> Installed apps)
    // before Tauri / WebView2 starts so removal is instant with zero console window.
    if args.iter().skip(1).any(|a| a == "--uninstall") {
        return ExitCode::from(nimble_lib::run_standalone_uninstall(&args[1..]));
    }

    #[cfg(target_os = "windows")]
    {
        // Configure WebView2's shared Chromium environment before Tauri initializes any WebView:
        // cap renderer process sprawl by host RAM (mirroring Linux's bounded WebProcess pool)
        // while keeping BackForwardCache enabled for instant history navigation.
        // SAFETY: Called at process start before any threads are spawned.
        if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
            let total_ram_mib =
                nimble_lib::task_manager::read_system_total_memory_bytes() / (1024 * 1024);
            let effective_mib = if total_ram_mib > 0 {
                total_ram_mib
            } else {
                8 * 1024
            };
            unsafe {
                std::env::set_var(
                    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                    nimble_lib::platform::default_windows_webview2_browser_args(effective_mib),
                );
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        // Let JavaScriptCore age out cold startup code earlier on 8 GiB-or-smaller Macs,
        // mirroring Linux's WebKit tuning while keeping JIT compilation and normal GC intact.
        // SAFETY: Called at process start before any threads are spawned.
        let ram = nimble_lib::task_manager::read_system_total_memory_bytes();
        if nimble_lib::platform::should_enable_jsc_eager_code_jettison(ram)
            && std::env::var_os("JSC_useEagerCodeBlockJettisonTiming").is_none()
        {
            unsafe {
                std::env::set_var("JSC_useEagerCodeBlockJettisonTiming", "true");
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        // On Linux, demote GStreamer's stateless VA-API hardware decoders below software decoders
        // (`avdec_h264`, `avdec_h265`, `vp9dec`, `av1dec`) so real-world chat/mobile videos do not
        // abort mid-stream with `MEDIA_ERR_DECODE ("Media failed to decode: Failed to decode data")`.
        // On PipeWire desktops, also route audio through `alsasink` (via `pipewire-alsa`) by
        // ranking `alsasink` above `pulsesink` (266) so playbin3 mixes HTML5 `<video>.volume` in
        // software without overwriting PipeWire/WirePlumber's per-app volume — while avoiding both
        // WebKitGTK's crashing experimental WEBKIT_GST_ENABLE_AUDIO_MIXER and `pipewiresink`'s MSE stalls.
        // SAFETY: Called at process start before any threads are spawned.
        let pipewire_alsa_ready = std::env::var_os("XDG_RUNTIME_DIR")
            .map(|dir| std::path::Path::new(&dir).join("pipewire-0").exists())
            .unwrap_or(false)
            && nimble_lib::platform::has_pipewire_alsa_bridge();
        unsafe {
            if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
                std::env::set_var("MALLOC_ARENA_MAX", "2");
            }
            // Let JavaScriptCore age out cold startup code earlier on small
            // machines. Keep JIT compilation and normal GC scheduling intact.
            // This WebKit port option is inherited by the web processes.
            let ram = nimble_lib::task_manager::read_system_total_memory_bytes();
            if nimble_lib::platform::should_enable_jsc_eager_code_jettison(ram)
                && std::env::var_os("JSC_useEagerCodeBlockJettisonTiming").is_none()
            {
                std::env::set_var("JSC_useEagerCodeBlockJettisonTiming", "true");
            }
            if std::env::var_os("GST_PLUGIN_FEATURE_RANK").is_none() {
                std::env::set_var(
                    "GST_PLUGIN_FEATURE_RANK",
                    nimble_lib::platform::default_linux_gst_plugin_feature_rank(
                        pipewire_alsa_ready,
                    ),
                );
            }
            if std::env::var_os("PIPEWIRE_PROPS").is_none() {
                std::env::set_var(
                    "PIPEWIRE_PROPS",
                    "{ application.name = \"Nimble\", application.icon-name = \"nimble\" }",
                );
            }
            if std::env::var_os("PULSE_PROP_application.name").is_none() {
                std::env::set_var("PULSE_PROP_application.name", "Nimble");
            }
            if std::env::var_os("PULSE_PROP_application.icon_name").is_none() {
                std::env::set_var("PULSE_PROP_application.icon_name", "nimble");
            }
            if let Some(so_path) = nimble_lib::ensure_procname_webext_so() {
                let so_str = so_path.to_string_lossy();
                let existing = std::env::var("LD_PRELOAD").unwrap_or_default();
                let already_present = existing
                    .split([':', ' '])
                    .any(|entry| !entry.is_empty() && entry == so_str.as_ref());
                if !already_present {
                    let next = if existing.trim().is_empty() {
                        so_str.into_owned()
                    } else {
                        format!("{existing}:{so_str}")
                    };
                    std::env::set_var("LD_PRELOAD", next);
                }
            }
        }
    }
    nimble_lib::run();
    ExitCode::SUCCESS
}
