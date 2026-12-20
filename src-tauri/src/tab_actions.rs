use super::*;

pub(super) fn insertion_index(tabs: &[TabSummary], index: usize, pinned: bool) -> usize {
    let pinned_count = tabs.iter().take_while(|tab| tab.pinned).count();
    if pinned {
        index.min(pinned_count)
    } else {
        index.clamp(pinned_count, tabs.len())
    }
}

pub(super) fn apply(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    action: TabAction,
) -> Result<ShellSnapshot, String> {
    let snapshot = state.snapshot_for(win).ok_or("window is unavailable")?;
    let target_index = |id| {
        snapshot
            .tabs
            .iter()
            .position(|tab| tab.id == id)
            .ok_or("tab is unavailable".to_string())
    };
    match action {
        TabAction::NewAfter { id } => {
            let index = target_index(id)?;
            let new = create_tab(state, win)?;
            {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let inner = browser
                    .windows
                    .get_mut(win)
                    .ok_or("window is unavailable")?;
                reorder_tabs(&mut inner.snapshot.tabs, new, index + 1);
            }
            activate_tab(app, state, win, new)?;
            focus_address_bar(app, win);
        }
        TabAction::FocusAddress => focus_address_bar(app, win),
        TabAction::Duplicate { id } | TabAction::MoveToNewWindow { id } => {
            let index = target_index(id)?;
            let payload = build_tab_drag_payload(app, win, id).ok_or("tab is unavailable")?;
            let native_session = capture_session(app, win, id)?;
            if matches!(action, TabAction::Duplicate { .. }) {
                return adopt_tab(app, win, payload, index + 1, native_session, false);
            }
            let receiver = open_browser_window(
                app,
                state,
                payload,
                None,
                native_session,
                snapshot.private_mode,
            )?;
            let remaining = match close_tab_internal(app, state, win, id, false) {
                Ok(remaining) => remaining,
                Err(error) => {
                    if let Some(window) = app.get_window(&receiver) {
                        let _ = window.close();
                    }
                    return Err(error);
                }
            };
            if snapshot.tabs.len() == 1
                && let Some(source) = app.get_window(win)
            {
                let _ = source.close();
            }
            if let Some(window) = app.get_window(&receiver) {
                let _ = window.set_focus();
            }
            return Ok(remaining);
        }
        TabAction::TogglePin { id } => {
            target_index(id)?;
            sync_shell_after_mutation(app, state, win, |inner| {
                let tabs = &mut inner.snapshot.tabs;
                if let Some(index) = tabs.iter().position(|tab| tab.id == id) {
                    let mut tab = tabs.remove(index);
                    tab.pinned = !tab.pinned;
                    let boundary = tabs.iter().take_while(|other| other.pinned).count();
                    tabs.insert(boundary, tab);
                }
            })
            .ok_or("window is unavailable")?;
            persist_regular_window_session(state, win);
        }
        TabAction::ToggleMuteTab { id } => {
            target_index(id)?;
            sync_shell_after_mutation(app, state, win, |inner| {
                if let Some(tab) = inner.snapshot.tabs.iter_mut().find(|tab| tab.id == id) {
                    tab.muted = !tab.muted;
                }
            })
            .ok_or("window is unavailable")?;
            apply_tab_mute(app, win, id, None);
            persist_regular_window_session(state, win);
        }
        TabAction::ToggleMuteSite { id } => {
            let target = &snapshot.tabs[target_index(id)?];
            let origin = target
                .committed_url
                .as_deref()
                .and_then(site_origin)
                .ok_or("tab has no committed website")?;
            change_preferences(app, state, win, |prefs| {
                if prefs.muted_origins.contains(&origin) {
                    prefs.muted_origins.retain(|value| value != &origin);
                } else {
                    prefs.muted_origins.push(origin.clone());
                }
            })?;
            for label in state.open_window_labels() {
                if let Some(window) = state.snapshot_for(&label) {
                    for tab in window.tabs {
                        if tab.committed_url.as_deref().and_then(site_origin).as_ref()
                            == Some(&origin)
                        {
                            apply_tab_mute(app, &label, tab.id, None);
                        }
                    }
                }
            }
        }
        TabAction::CloseDuplicates { id } | TabAction::CloseOthers { id } => {
            let target = &snapshot.tabs[target_index(id)?];
            let duplicate_only = matches!(action, TabAction::CloseDuplicates { .. });
            let others: Vec<_> = snapshot
                .tabs
                .iter()
                .filter(|tab| {
                    tab.id != id
                        && !tab.pinned
                        && (!duplicate_only
                            || (target.committed_url.is_some()
                                && target.committed_url == tab.committed_url))
                })
                .map(|tab| tab.id)
                .collect();
            if others.contains(&snapshot.active_tab) {
                activate_tab(app, state, win, id)?;
            }
            for other in others.into_iter().rev() {
                close_tab_internal(app, state, win, other, true)?;
            }
        }
        TabAction::ToggleCollapsedTabs => {
            change_preferences(app, state, win, |prefs| {
                prefs.collapsed_vertical_tabs = !prefs.collapsed_vertical_tabs
            })?;
        }
        TabAction::ToggleVertical => {
            change_preferences(app, state, win, |prefs| {
                prefs.vertical_tabs = !prefs.vertical_tabs
            })?;
        }
        TabAction::Split { id, partner } => {
            return split_tabs(app, state, win, &snapshot, id, partner);
        }
        TabAction::SeparateSplit { id } => {
            if snapshot.split_view.is_some_and(|split| split.contains(id)) {
                update_split(app, state, win, None)?;
            }
        }
        TabAction::ResizeSplit { ratio } => {
            if let Some(mut split) = snapshot.visible_split().filter(|_| ratio.is_finite()) {
                split.ratio = ratio.clamp(0.0, 1.0);
                update_split(app, state, win, Some(split))?;
            }
        }
        _ => return Err("unsupported tab action".into()),
    }
    state
        .snapshot_for(win)
        .ok_or_else(|| "window is unavailable".into())
}

fn change_preferences(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    update: impl FnOnce(&mut UserPreferences),
) -> Result<(), String> {
    {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser.update_profile_preferences(win, Some(&state.preferences_path), update)?;
    }
    sync_shared_mutation_and_broadcast(app, state, win, |_| {}).ok_or("window is unavailable")?;
    Ok(())
}

fn update_split(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    pair: Option<SplitView>,
) -> Result<ShellSnapshot, String> {
    let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
        inner.snapshot.split_view = pair;
    })
    .ok_or("window is unavailable")?;
    apply_all_bounds(app, win, &snapshot);
    #[cfg(target_os = "linux")]
    backdrop::notify_state_changed(app, win);
    Ok(snapshot)
}

fn split_tabs(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    snapshot: &ShellSnapshot,
    id: u64,
    partner: Option<u64>,
) -> Result<ShellSnapshot, String> {
    let active = snapshot.active_tab;
    let is_web = |id| {
        snapshot
            .tabs
            .iter()
            .any(|tab| tab.id == id && tab.page_kind == "web")
    };
    if !is_web(active) || !is_web(id) {
        return Err("Split view needs a website tab".into());
    }
    let open_blank = id == active && partner.is_none();
    let other = if open_blank {
        create_tab(state, win)?
    } else {
        let other = if id == active {
            partner.ok_or("choose a tab")?
        } else {
            id
        };
        if other == active || !is_web(other) {
            return Err("split partner is unavailable".into());
        }
        wake_tab(app, state, win, other)?;
        other
    };
    let pair = SplitView {
        left: active,
        right: other,
        ratio: 0.5,
    };
    let split_snapshot = update_split(app, state, win, Some(pair))?;
    if open_blank {
        activate_tab(app, state, win, other)?;
        focus_address_bar(app, win);
        state
            .snapshot_for(win)
            .ok_or_else(|| "window is unavailable".into())
    } else {
        Ok(split_snapshot)
    }
}

pub(super) fn wake_other_pane(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    selected: u64,
) -> Result<(), String> {
    if let Some(pair) = state
        .snapshot_for(win)
        .and_then(|snapshot| snapshot.split_view)
        .filter(|pair| pair.contains(selected))
    {
        let other = if pair.left == selected {
            pair.right
        } else {
            pair.left
        };
        wake_tab(app, state, win, other)?;
    }
    Ok(())
}

fn wake_tab(app: &AppHandle, state: &ShellState, win: &str, id: u64) -> Result<(), String> {
    let restore = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser.windows.get(win).ok_or("window is unavailable")?;
        inner
            .pending_restore_urls
            .get(&id)
            .cloned()
            .map(|url| (url, inner.snapshot.tab_bounds(id)))
    };
    if let Some((url, bounds)) = restore {
        create_content_view(app, win, id, url, &state.profile_dir, bounds, false)?;
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get_mut(win)
            .ok_or("window is unavailable")?;
        inner.pending_restore_urls.remove(&id);
        inner.navigated_tabs.insert(id);
    }
    Ok(())
}

pub(super) fn capture_session(
    app: &AppHandle,
    win: &str,
    id: u64,
) -> Result<Option<Vec<u8>>, String> {
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::{BackForwardListExt, WebViewExt};
        let win = win.to_string();
        run_on_gtk_main_sync(app, move || {
            Ok(CONTENT_LAYERS.with(|cell| {
                let layer = cell.borrow();
                let view = layer.get(&win)?.content_views.get(&id)?;
                view.back_forward_list()?.current_item()?;
                view.session_state()?
                    .serialize()
                    .map(|bytes| bytes.to_vec())
            }))
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, win, id);
        Ok(None)
    }
}

pub(super) fn apply_tab_mute(app: &AppHandle, win: &str, id: u64, initial_url: Option<&str>) {
    let muted = {
        let state = app.state::<ShellState>();
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .get(win)
            .and_then(|inner| inner.snapshot.tabs.iter().find(|tab| tab.id == id))
            .is_some_and(|tab| {
                tab.muted
                    || initial_url
                        .or(tab.committed_url.as_deref())
                        .and_then(site_origin)
                        .is_some_and(|origin| {
                            browser.preferences_for(win).muted_origins.contains(&origin)
                        })
            })
    };
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::WebViewExt;
        with_linux_content_tab(app, win, id, move |view| view.set_is_muted(muted));
    }
    #[cfg(not(target_os = "linux"))]
    if let Some(view) = app.get_webview(&content_label(id)) {
        #[cfg(target_os = "windows")]
        platform::webview::windows::set_muted(&view, muted);
        #[cfg(target_os = "macos")]
        platform::webview::macos::set_muted(&view, muted);
    }
}

#[cfg(target_os = "linux")]
pub(super) fn record_committed_url(
    app: &AppHandle,
    win: &str,
    id: u64,
    raw_url: &str,
    view: &webkit2gtk::WebView,
) {
    use webkit2gtk::WebViewExt;
    let state = app.state::<ShellState>();
    let url = Url::parse(raw_url)
        .ok()
        .filter(is_allowed_content_navigation);
    let mut browser = state.browser.lock().expect("shell state lock poisoned");
    let site_muted = site_origin(raw_url)
        .is_some_and(|origin| browser.preferences_for(win).muted_origins.contains(&origin));
    let Some(tab) = browser
        .windows
        .get_mut(win)
        .and_then(|inner| inner.snapshot.tabs.iter_mut().find(|tab| tab.id == id))
    else {
        return;
    };
    tab.committed_url = url.map(|url| url.to_string());
    let muted = tab.muted || site_muted;
    drop(browser);
    if view.is_muted() != muted {
        view.set_is_muted(muted);
    }
}

#[cfg(target_os = "linux")]
pub(super) fn select_clicked_split_pane(app: &AppHandle, win: &str, id: u64) {
    let state = app.state::<ShellState>();
    let matching = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser.windows.get(win).is_some_and(|inner| {
            inner.snapshot.tab_ui.is_none()
                && inner.snapshot.active_tab != id
                && inner
                    .snapshot
                    .visible_split()
                    .is_some_and(|pair| pair.contains(id))
        })
    };
    if matching {
        let _ = activate_tab(app, &state, win, id);
    }
}
