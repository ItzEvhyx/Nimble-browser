fn build_linux_procname_webext() {
    println!("cargo:rustc-check-cfg=cfg(nimble_webext_embedded)");
    println!("cargo:rerun-if-changed=webext/procname.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let out_dir = match std::env::var("OUT_DIR") {
        Ok(dir) => std::path::PathBuf::from(dir),
        Err(_) => return,
    };
    let cflags_out = std::process::Command::new("pkg-config")
        .args(["--cflags", "webkit2gtk-4.1"])
        .output();
    let Ok(cflags_out) = cflags_out else {
        return;
    };
    if !cflags_out.status.success() {
        return;
    }
    let cflags_str = String::from_utf8_lossy(&cflags_out.stdout);
    let gst_webrtc_cflags = std::process::Command::new("pkg-config")
        .args(["--cflags", "gstreamer-webrtc-1.0"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    let out_so = out_dir.join("libnimble_procname.so");
    let mut cmd = std::process::Command::new("cc");
    cmd.args([
        "-shared",
        "-fPIC",
        "-O2",
        "-Wall",
        "-fstack-protector-strong",
        "-D_FORTIFY_SOURCE=2",
        "-Wl,-z,relro,-z,now",
        "-Wl,-z,noexecstack",
        "webext/procname.c",
        "-o",
    ])
    .arg(&out_so);
    for flag in cflags_str.split_whitespace() {
        cmd.arg(flag);
    }
    if let Some(gst_flags) = gst_webrtc_cflags {
        cmd.arg("-DNIMBLE_HAS_GST_WEBRTC=1");
        for flag in gst_flags.split_whitespace() {
            cmd.arg(flag);
        }
    }
    cmd.arg("-ldl");
    if let Ok(status) = cmd.status()
        && status.success()
    {
        println!("cargo:rustc-cfg=nimble_webext_embedded");
    }
}

fn emit_os_hardening_linker_flags() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    match target_os.as_str() {
        "linux" => {
            // Enforce full RELRO (immediate binding) and non-executable stack on Linux ELF binaries.
            println!("cargo:rustc-link-arg=-Wl,-z,relro,-z,now");
            println!("cargo:rustc-link-arg=-Wl,-z,noexecstack");
        }
        "windows" if target_env == "msvc" => {
            // Explicitly enforce ASLR, 64-bit high-entropy ASLR, DEP, and Control Flow Guard.
            println!("cargo:rustc-link-arg=/DYNAMICBASE");
            println!("cargo:rustc-link-arg=/HIGHENTROPYVA");
            println!("cargo:rustc-link-arg=/NXCOMPAT");
            println!("cargo:rustc-link-arg=/GUARD:CF");
        }
        _ => {}
    }
}

fn main() {
    emit_os_hardening_linker_flags();
    build_linux_procname_webext();
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "get_platform_info",
            "get_shell_state",
            "get_wallpaper",
            "get_wallpaper_asset",
            "wallpaper_action",
            "dismiss_qr_dialog",
            "save_qr_image",
            "toggle_overlay",
            "toggle_sidebar",
            "set_sidebar_open",
            "sidebar_transition_finished",
            "popup_transition_finished",
            "tools_transition_finished",
            "tab_action",
            "workspace_action",
            "open_quick_site",
            "remove_quick_site",
            "prepare_tab_drag",
            "begin_native_tab_drag",
            "set_chrome_input_region",
            "window_action",
            "dismiss_active_overlay",
            "dismiss_popup_outside",
            "dismiss_tools_outside",
            "navigate_address",
            "query_address_suggestions",
            "navigate_back",
            "navigate_forward",
            "reload_or_stop",
            "reload_tab",
            "focus_content",
            "cancel_download",
            "clear_finished_downloads",
            "remove_download",
            "open_download",
            "open_download_externally",
            "show_download_in_folder",
            "open_downloads_tab",
            "open_history_tab",
            "open_settings_tab",
            "open_legal_tab",
            "open_history_entry",
            "remove_history_entry",
            "clear_history",
            "set_page_zoom",
            "update_preferences",
            "save_browser_layout_and_restart",
            "inspect_active_page",
            "inspector_action",
            "find_in_page",
            "pin_local_project",
            "remove_pinned_project",
            "open_pinned_project",
            "render_pdf_page",
            "extract_pdf_page_text",
            "read_active_pdf",
            "update_site_shields",
            "update_shields_defaults",
            "update_shields_custom_rules",
            "toggle_shields_filter_list",
            "set_shields_auto_update",
            "update_shields_filter_lists",
            "get_site_info",
            "update_site_permission",
            "reset_site_permissions",
            "respond_permission_prompt",
            "delete_site_cookie",
            "clear_site_data",
            "get_browsing_data_summary",
            "delete_browsing_data",
            "copy_qr_image",
            "open_page_qr_dialog",
            "copy_url_as_qr_to_clipboard",
            "save_page_as",
            "create_webapp_shortcut",
            "get_task_manager_snapshot",
            "get_tab_hover_preview",
            "end_tab_process",
            "reset_preferences_to_defaults",
            "get_default_browser_status",
            "get_spellcheck_status",
            "set_as_default_browser",
            "list_saved_logins",
            "save_login_credential",
            "delete_saved_login",
            "reveal_login_password",
            "copy_login_password",
            "respond_save_password_prompt",
            "respond_close_window_prompt",
            "autofill_active_tab",
            "translate_text",
            "copy_plain_text",
            "ext_get_disabled_extensions",
            "ext_bettermarks_shortcuts",
            "ext_bettermarks_load_state",
            "ext_bettermarks_save_state",
            "ext_bettermarks_save_bg",
            "ext_bettermarks_delete_bg",
            "ext_bettermarks_get_bg",
            "ext_bettermarks_import_remote_bg",
            "ext_bettermarks_get_favicon",
            "ext_bettermarks_export_json",
            "ext_bettermarks_import_json",
            "ext_bettermarks_open_urls",
            "ext_bettermarks_set_shortcut_recording",
            "complete_onboarding",
            "close_onboarding",
            "set_banner_height",
            "check_for_update",
            "install_update",
            "get_uninstall_info",
            "uninstall_app",
        ]));

    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
