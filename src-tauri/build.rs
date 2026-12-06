fn main() {
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "get_shell_state",
            "get_wallpaper",
            "toggle_overlay",
            "toggle_sidebar",
            "set_sidebar_open",
            "sidebar_transition_finished",
            "popup_transition_finished",
            "tools_transition_finished",
            "tab_action",
            "set_chrome_input_region",
            "window_action",
            "dismiss_active_overlay",
            "dismiss_popup_outside",
            "dismiss_tools_outside",
            "navigate_address",
            "navigate_back",
            "navigate_forward",
            "reload_or_stop",
            "focus_content",
            "cancel_download",
            "clear_finished_downloads",
            "remove_download",
            "open_download",
            "open_download_externally",
            "show_download_in_folder",
            "open_downloads_tab",
            "render_pdf_page",
        ]));

    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
