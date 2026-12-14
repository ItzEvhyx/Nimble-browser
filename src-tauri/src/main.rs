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

    #[cfg(target_os = "linux")]
    {
        // On PipeWire desktops, route GStreamer through `alsasink` (via `pipewire-alsa`) by
        // ranking `alsasink` above `pulsesink` (266). Unlike `pulsesink`, `alsasink` does not
        // implement GstStreamVolume, so playbin3 mixes HTML5 <video>.volume in software without
        // overwriting PipeWire/WirePlumber's per-app volume — while avoiding both WebKitGTK's
        // crashing experimental WEBKIT_GST_ENABLE_AUDIO_MIXER and `pipewiresink`'s MSE stalls.
        // SAFETY: Called at process start before any threads are spawned.
        let pipewire_alsa_ready = std::env::var_os("XDG_RUNTIME_DIR")
            .map(|dir| std::path::Path::new(&dir).join("pipewire-0").exists())
            .unwrap_or(false)
            && nimble_lib::platform::has_pipewire_alsa_bridge();
        unsafe {
            if pipewire_alsa_ready && std::env::var_os("GST_PLUGIN_FEATURE_RANK").is_none() {
                std::env::set_var("GST_PLUGIN_FEATURE_RANK", "alsasink:300");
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
