#![cfg(target_os = "linux")]

use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use gio::prelude::ActionExt;
use nimble_lib::{
    LINK_CONTEXT_MENU_LABELS, LinkMenuCallbacks, browser_window_label, ensure_trusted_shell,
    ensure_trusted_shell_owner, populate_webkit_context_menu, topbar_label_for_window,
    window_label_for_shell,
};
use url::Url;
use webkit2gtk::{
    ContextMenu, ContextMenuAction, ContextMenuExt, ContextMenuItem, ContextMenuItemExt,
};

fn init_gtk_for_test() -> bool {
    if env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
        return false;
    }
    gtk::init().is_ok()
}

fn recording_callbacks(log: Rc<RefCell<Vec<&'static str>>>) -> LinkMenuCallbacks {
    let l1 = Rc::clone(&log);
    let l2 = Rc::clone(&log);
    let l3 = Rc::clone(&log);
    let l4 = Rc::clone(&log);
    let private = Rc::clone(&log);
    LinkMenuCallbacks {
        open_in_new_tab: Box::new(move || l1.borrow_mut().push("new-tab")),
        open_in_new_window: Box::new(move || l2.borrow_mut().push("new-window")),
        open_in_private_window: Box::new(move || private.borrow_mut().push("private-window")),
        copy_link_address: Box::new(move || l3.borrow_mut().push("copy-link")),
        create_qr: Box::new(move || l4.borrow_mut().push("create-qr")),
    }
}

#[test]
fn verifies_native_gtk_link_menu_order_enabled_private_and_preserved_actions() {
    assert_eq!(
        LINK_CONTEXT_MENU_LABELS,
        [
            "Open link in new tab",
            "Open link in new window",
            "Open in private window",
            "Copy link address",
            "Create QR for this link",
        ]
    );

    if !init_gtk_for_test() {
        return;
    }

    let url = Url::parse("https://example.com/article?ref=nimble").unwrap();

    // 1. Plain link: stock duplicates removed, 5 Nimble items at top in exact order, Inspect preserved.
    let plain_menu = ContextMenu::new();
    plain_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::OpenLink,
    ));
    plain_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::OpenLinkInNewWindow,
    ));
    plain_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::CopyLinkToClipboard,
    ));
    plain_menu.append(&ContextMenuItem::new_separator());
    plain_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::InspectElement,
    ));

    let calls = Rc::new(RefCell::new(Vec::new()));
    populate_webkit_context_menu(
        &plain_menu,
        true,
        Some(&url),
        Some(recording_callbacks(Rc::clone(&calls))),
    );

    let items = plain_menu.items();
    assert!(
        items.len() >= 7,
        "expected 5 link items + separator + Inspect"
    );
    let top_names: Vec<String> = items[..5]
        .iter()
        .map(|it| it.gaction().expect("custom gaction").name().to_string())
        .collect();
    assert_eq!(
        top_names,
        vec![
            "nimble-open-link-new-tab",
            "nimble-open-link-new-window",
            "nimble-open-link-private-window",
            "nimble-copy-link-address",
            "nimble-create-link-qr",
        ]
    );

    // All link actions, including the private window action, are enabled.
    assert!(items[0].gaction().unwrap().is_enabled());
    assert!(items[1].gaction().unwrap().is_enabled());
    assert!(items[2].gaction().unwrap().is_enabled());
    assert!(items[3].gaction().unwrap().is_enabled());
    assert!(items[4].gaction().unwrap().is_enabled());

    assert!(items[5].is_separator());
    assert_eq!(items[6].stock_action(), ContextMenuAction::InspectElement);

    // Stock link duplicates must not remain.
    for item in &items {
        assert!(!matches!(
            item.stock_action(),
            ContextMenuAction::OpenLink
                | ContextMenuAction::OpenLinkInNewWindow
                | ContextMenuAction::CopyLinkToClipboard
        ));
    }

    // Each link action dispatches its own handler.
    items[0].gaction().unwrap().activate(None);
    items[1].gaction().unwrap().activate(None);
    items[2].gaction().unwrap().activate(None);
    items[3].gaction().unwrap().activate(None);
    items[4].gaction().unwrap().activate(None);
    assert_eq!(
        *calls.borrow(),
        vec![
            "new-tab",
            "new-window",
            "private-window",
            "copy-link",
            "create-qr"
        ]
    );

    // 2. Linked image: keeps image actions below a separator after the 5 link items, plus Inspect.
    let linked_img_menu = ContextMenu::new();
    linked_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::OpenLink,
    ));
    linked_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::OpenLinkInNewWindow,
    ));
    linked_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::CopyLinkToClipboard,
    ));
    linked_img_menu.append(&ContextMenuItem::new_separator());
    linked_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::OpenImageInNewWindow,
    ));
    linked_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::DownloadImageToDisk,
    ));
    linked_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::CopyImageToClipboard,
    ));
    linked_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::CopyImageUrlToClipboard,
    ));
    linked_img_menu.append(&ContextMenuItem::new_separator());
    linked_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::InspectElement,
    ));

    populate_webkit_context_menu(
        &linked_img_menu,
        true,
        Some(&url),
        Some(recording_callbacks(Rc::new(RefCell::new(Vec::new())))),
    );
    let linked_items = linked_img_menu.items();
    assert_eq!(
        linked_items[0].gaction().unwrap().name().as_str(),
        "nimble-open-link-new-tab"
    );
    assert_eq!(
        linked_items[4].gaction().unwrap().name().as_str(),
        "nimble-create-link-qr"
    );
    assert!(linked_items[5].is_separator());
    let preserved_actions: Vec<ContextMenuAction> =
        linked_items[6..].iter().map(|i| i.stock_action()).collect();
    assert!(preserved_actions.contains(&ContextMenuAction::OpenImageInNewWindow));
    assert!(preserved_actions.contains(&ContextMenuAction::DownloadImageToDisk));
    assert!(preserved_actions.contains(&ContextMenuAction::CopyImageToClipboard));
    assert!(preserved_actions.contains(&ContextMenuAction::CopyImageUrlToClipboard));
    assert!(preserved_actions.contains(&ContextMenuAction::InspectElement));

    // 3. Standalone image: keeps image actions untouched at the top with no link items injected.
    let solo_img_menu = ContextMenu::new();
    solo_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::OpenImageInNewWindow,
    ));
    solo_img_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::CopyImageToClipboard,
    ));
    populate_webkit_context_menu(&solo_img_menu, false, None, None);
    let solo_items = solo_img_menu.items();
    assert_eq!(
        solo_items[0].stock_action(),
        ContextMenuAction::OpenImageInNewWindow
    );
    assert_eq!(
        solo_items[1].stock_action(),
        ContextMenuAction::CopyImageToClipboard
    );
    assert!(solo_items[2].is_separator());
    assert_eq!(
        solo_items[3].stock_action(),
        ContextMenuAction::InspectElement
    );

    // 4. Disallowed scheme link (e.g. file://) does not inject link open/QR items.
    let bad_url = Url::parse("file:///etc/passwd").unwrap();
    let bad_menu = ContextMenu::new();
    bad_menu.append(&ContextMenuItem::from_stock_action(
        ContextMenuAction::InspectElement,
    ));
    populate_webkit_context_menu(
        &bad_menu,
        true,
        Some(&bad_url),
        Some(recording_callbacks(Rc::new(RefCell::new(Vec::new())))),
    );
    let bad_items = bad_menu.items();
    assert_eq!(bad_items.len(), 1);
    assert_eq!(
        bad_items[0].stock_action(),
        ContextMenuAction::InspectElement
    );
}

#[test]
fn verifies_third_window_shell_labels_and_capability_acl() {
    let win3 = browser_window_label(3);
    assert_eq!(win3, "window-3");
    let shell3 = topbar_label_for_window(&win3);
    assert_eq!(shell3, "shell-topbar-3");
    assert_eq!(window_label_for_shell(&shell3).as_deref(), Some("window-3"));
    assert_eq!(ensure_trusted_shell(&shell3).as_deref(), Ok("window-3"));
    assert_eq!(
        ensure_trusted_shell_owner(&shell3, &win3).as_deref(),
        Ok("window-3")
    );
    // Cross-window spoofing and content webviews remain blocked on the 3rd window too.
    assert!(ensure_trusted_shell_owner(&shell3, "main").is_err());
    assert!(ensure_trusted_shell_owner(&shell3, "window-2").is_err());
    assert!(ensure_trusted_shell_owner("content-42", &win3).is_err());

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cap_raw = fs::read_to_string(manifest_dir.join("capabilities/shell.json"))
        .expect("shell.json exists");
    let cap: serde_json::Value = serde_json::from_str(&cap_raw).expect("valid shell.json");
    let webviews: Vec<&str> = cap["webviews"]
        .as_array()
        .expect("webviews list")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let matches_acl = |label: &str| {
        webviews.iter().any(|pat| {
            if let Some(prefix) = pat.strip_suffix('*') {
                label.starts_with(prefix)
            } else {
                label == *pat
            }
        })
    };
    assert!(matches_acl(&shell3));
    assert!(!matches_acl("content-0"));
    assert!(!matches_acl("content-42"));
    assert!(!matches_acl(&win3));
}
