//! GTK3 on Wayland can leave a window mapped on an inactive Hyprland workspace.
//! Tell WebKit when all of this process's windows are actually offscreen. Focus
//! alone is insufficient: split windows and other monitors must keep painting.
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use gtk::prelude::WidgetExt;
use serde::Deserialize;

#[derive(Deserialize)]
struct Workspace {
    // Hyprland omits the ID on an empty specialWorkspace object.
    #[serde(default)]
    id: i64,
}

#[derive(Deserialize)]
struct Monitor {
    #[serde(rename = "activeWorkspace")]
    active: Workspace,
    #[serde(rename = "specialWorkspace")]
    special: Workspace,
}

#[derive(Deserialize)]
struct Client {
    pid: i64,
    mapped: bool,
    pinned: bool,
    workspace: Workspace,
}

fn all_offscreen(pid: i64, clients: &[Client], monitors: &[Monitor]) -> bool {
    if monitors.is_empty() || monitors.iter().any(|m| m.active.id == 0) {
        return false;
    }
    let mut found = false;
    for client in clients.iter().filter(|c| c.pid == pid && c.mapped) {
        let id = client.workspace.id;
        if client.pinned
            || id == 0
            || monitors
                .iter()
                .any(|m| m.active.id == id || m.special.id == id)
        {
            return false;
        }
        found = true;
    }
    found
}

fn query<T: serde::de::DeserializeOwned>(dir: &Path, command: &[u8]) -> Option<T> {
    let mut socket = UnixStream::connect(dir.join(".socket.sock")).ok()?;
    let timeout = Some(Duration::from_millis(250));
    socket.set_read_timeout(timeout).ok()?;
    socket.set_write_timeout(timeout).ok()?;
    socket.write_all(command).ok()?;
    let mut bytes = Vec::new();
    socket.take(4 * 1024 * 1024).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn offscreen(dir: &Path) -> Option<bool> {
    let monitors: Vec<Monitor> = query(dir, b"j/monitors")?;
    let clients: Vec<Client> = query(dir, b"j/clients")?;
    Some(all_offscreen(
        std::process::id().into(),
        &clients,
        &monitors,
    ))
}

thread_local! {
    static PENDING: std::cell::RefCell<Option<glib::SourceId>> = const { std::cell::RefCell::new(None) };
    static PENDING_TRIM: std::cell::RefCell<Option<glib::SourceId>> = const { std::cell::RefCell::new(None) };
}

fn show_content(visible: bool) {
    let hosts = super::CONTENT_LAYERS.with(|layers| {
        layers
            .borrow()
            .values()
            .map(|layer| layer.content_host.clone())
            .collect::<Vec<_>>()
    });
    for host in hosts {
        if host.is_child_visible() != visible {
            host.set_child_visible(visible);
        }
    }
}

/// Also called on focus-in, independently of compositor IPC.
pub(super) fn resume() {
    if let Some(source) = PENDING.with(|p| p.take()) {
        source.remove();
    }
    if let Some(source) = PENDING_TRIM.with(|p| p.take()) {
        source.remove();
    }
    show_content(true);
}

fn update(hidden: bool) {
    if !hidden {
        resume();
    } else if PENDING.with(|p| p.borrow().is_none()) {
        // Don't unmap during a quick workspace peek or the compositor's slide.
        let id = glib::timeout_add_local_once(Duration::from_millis(750), || {
            PENDING.with(|p| p.take());
            show_content(false);
            if PENDING_TRIM.with(|p| p.borrow().is_none()) {
                let trim_id = glib::timeout_add_local_once(Duration::from_secs(4), || {
                    PENDING_TRIM.with(|p| p.take());
                    super::trim_idle_renderers(true);
                    super::trim_host_allocator();
                });
                PENDING_TRIM.with(|p| p.replace(Some(trim_id)));
            }
        });
        PENDING.with(|p| p.replace(Some(id)));
    }
}

pub(super) fn watch() {
    let Some(signature) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") else {
        return;
    };
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return;
    };
    let dir = Path::new(&runtime).join("hypr").join(signature);
    let _ = std::thread::Builder::new()
        .name("nimble-visibility".into())
        .spawn(move || {
            let Ok(events) = UnixStream::connect(dir.join(".socket2.sock")) else {
                return;
            };
            // Block on compositor events, never poll. No IPC on the GTK thread.
            for line in BufReader::new(events).lines() {
                let Ok(line) = line else { break };
                let Some((event, _)) = line.split_once(">>") else {
                    continue;
                };
                if matches!(
                    event,
                    "workspacev2"
                        | "movewindowv2"
                        | "activespecial"
                        | "moveworkspacev2"
                        | "monitoraddedv2"
                        | "monitorremoved"
                        | "pin"
                        | "openwindow"
                        | "closewindow"
                ) {
                    let hidden = offscreen(&dir).unwrap_or(false);
                    glib::idle_add_once(move || update(hidden));
                }
            }
            glib::idle_add_once(resume);
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn monitor(id: i64) -> Monitor {
        Monitor {
            active: Workspace { id },
            special: Workspace { id: -99 },
        }
    }
    fn client(id: i64) -> Client {
        Client {
            pid: 1,
            mapped: true,
            pinned: false,
            workspace: Workspace { id },
        }
    }
    #[test]
    fn empty_special_workspace_has_no_id() {
        let screens: Vec<Monitor> = serde_json::from_str(
            r#"[{"activeWorkspace":{"id":5},"specialWorkspace":{"address":"","type":"","name":""}}]"#,
        )
        .unwrap();
        assert!(all_offscreen(1, &[client(8)], &screens));
        assert!(!all_offscreen(1, &[client(5)], &screens));
        assert!(!all_offscreen(1, &[client(0)], &screens));
    }

    #[test]
    fn only_suspend_when_all_our_windows_are_known_to_be_offscreen() {
        assert!(all_offscreen(1, &[client(2)], &[monitor(1)]));
        assert!(!all_offscreen(
            1,
            &[client(2), client(3)],
            &[monitor(1), monitor(3)]
        ));
        assert!(!all_offscreen(1, &[client(-99)], &[monitor(1)]));
        assert!(!all_offscreen(
            1,
            &[Client {
                pinned: true,
                ..client(2)
            }],
            &[monitor(1)]
        ));
        assert!(!all_offscreen(1, &[client(1)], &[]));
        assert!(!all_offscreen(2, &[client(1)], &[monitor(2)]));
    }
}
