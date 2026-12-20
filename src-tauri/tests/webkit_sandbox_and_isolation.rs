#![cfg(target_os = "linux")]

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nimble_lib::sandbox::configure_linux_web_context;
use nimble_lib::storage::linux::build_persistent_context;
use webkit2gtk::{
    LoadEvent, WebContext, WebContextExt, WebView, WebViewExt, WebsiteDataManager,
    WebsiteDataManagerExt,
};

fn unique_temp_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("nimble-sandbox-test-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn pump_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let main = glib::MainContext::default();
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        main.iteration(false);
        thread::sleep(Duration::from_millis(10));
    }
    cond()
}

fn spawn_local_http_server(body: &'static str) -> (u16, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
    let port = listener.local_addr().expect("local addr").port();
    listener
        .set_nonblocking(true)
        .expect("set nonblocking listener");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut req_buf = [0u8; 2048];
                    let _ = stream.read(&mut req_buf);
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    (port, stop)
}

#[derive(Debug)]
struct ProcInfo {
    pid: u32,
    cmdline: String,
    no_new_privs: Option<u32>,
    seccomp: Option<u32>,
    mnt_ns: Option<String>,
    pid_ns: Option<String>,
}

fn parse_status_u32(status: &str, key: &str) -> Option<u32> {
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            return rest.trim().parse::<u32>().ok();
        }
    }
    None
}

fn find_descendant_web_processes(root_pid: u32) -> Vec<ProcInfo> {
    let mut children_by_ppid: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut all_procs: HashMap<u32, ProcInfo> = HashMap::new();

    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        let status_path = entry.path().join("status");
        let Ok(status) = fs::read_to_string(&status_path) else {
            continue;
        };
        let Some(ppid) = parse_status_u32(&status, "PPid:") else {
            continue;
        };
        let cmdline = fs::read(entry.path().join("cmdline"))
            .map(|bytes| {
                bytes
                    .split(|&b| b == 0)
                    .filter(|s| !s.is_empty())
                    .map(|s| String::from_utf8_lossy(s).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let no_new_privs = parse_status_u32(&status, "NoNewPrivs:");
        let seccomp = parse_status_u32(&status, "Seccomp:");
        let mnt_ns = fs::read_link(entry.path().join("ns/mnt"))
            .ok()
            .map(|p| p.to_string_lossy().into_owned());
        let pid_ns = fs::read_link(entry.path().join("ns/pid"))
            .ok()
            .map(|p| p.to_string_lossy().into_owned());

        children_by_ppid.entry(ppid).or_default().push(pid);
        all_procs.insert(
            pid,
            ProcInfo {
                pid,
                cmdline,
                no_new_privs,
                seccomp,
                mnt_ns,
                pid_ns,
            },
        );
    }

    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back(root_pid);
    visited.insert(root_pid);

    let mut web_procs = Vec::new();
    while let Some(curr) = queue.pop_front() {
        if let Some(kids) = children_by_ppid.get(&curr) {
            for &kid in kids {
                if visited.insert(kid) {
                    queue.push_back(kid);
                    if let Some(info) = all_procs.remove(&kid)
                        && info
                            .cmdline
                            .split_whitespace()
                            .next()
                            .is_some_and(|argv0| argv0.ends_with("/WebKitWebProcess"))
                    {
                        web_procs.push(info);
                    }
                }
            }
        }
    }
    web_procs
}

#[test]
fn verifies_webkit_renderer_sandbox_multiprocess_and_shell_api_isolation() {
    if gtk::init().is_err() {
        eprintln!("Skipping WebKit sandbox integration test without a display");
        return;
    }

    let profile_dir = unique_temp_dir("regular");
    let regular_ctx = build_persistent_context(&profile_dir, false, false);
    assert!(
        regular_ctx.is_sandbox_enabled(),
        "regular persistent WebContext must have WebKitGTK sandbox enabled"
    );

    let ephemeral_dm = WebsiteDataManager::new_ephemeral();
    let ephemeral_ctx = WebContext::builder()
        .website_data_manager(&ephemeral_dm)
        .build();
    configure_linux_web_context(&ephemeral_ctx);
    assert!(
        ephemeral_ctx.is_sandbox_enabled(),
        "ephemeral/private WebContext must have WebKitGTK sandbox enabled"
    );
    assert!(
        ephemeral_ctx
            .website_data_manager()
            .expect("ephemeral data manager")
            .is_ephemeral()
    );

    let (port_a, stop_a) = spawn_local_http_server(
        "<!doctype html><html><head><title>OriginA</title></head><body><script>document.title = (typeof window.__TAURI__ === 'undefined' && typeof window.__TAURI_INTERNALS__ === 'undefined') ? 'ISOLATED:' + location.origin : 'LEAKED';</script></body></html>",
    );
    let (port_b, stop_b) = spawn_local_http_server(
        "<!doctype html><html><head><title>OriginB</title></head><body><script>document.title = (typeof window.__TAURI__ === 'undefined' && typeof window.__TAURI_INTERNALS__ === 'undefined') ? 'ISOLATED:' + location.origin : 'LEAKED';</script></body></html>",
    );

    // Mirror Nimble's independent tab construction (no `.related_view` sharing across tabs).
    let view_a = WebView::builder().web_context(&regular_ctx).build();
    let view_b = WebView::builder().web_context(&regular_ctx).build();

    let loaded_a = Arc::new(AtomicBool::new(false));
    let loaded_b = Arc::new(AtomicBool::new(false));
    {
        let flag = Arc::clone(&loaded_a);
        view_a.connect_load_changed(move |_, ev| {
            if ev == LoadEvent::Finished {
                flag.store(true, Ordering::SeqCst);
            }
        });
    }
    {
        let flag = Arc::clone(&loaded_b);
        view_b.connect_load_changed(move |_, ev| {
            if ev == LoadEvent::Finished {
                flag.store(true, Ordering::SeqCst);
            }
        });
    }

    let url_a = format!("http://127.0.0.1:{port_a}/");
    let url_b = format!("http://127.0.0.1:{port_b}/");
    view_a.load_uri(&url_a);
    view_b.load_uri(&url_b);

    assert!(
        pump_until(Duration::from_secs(10), || {
            loaded_a.load(Ordering::SeqCst)
                && loaded_b.load(Ordering::SeqCst)
                && view_a
                    .title()
                    .is_some_and(|t| !t.is_empty() && t != "OriginA")
                && view_b
                    .title()
                    .is_some_and(|t| !t.is_empty() && t != "OriginB")
        }),
        "timed out waiting for independent sandboxed WebViews to execute page script (a={:?}, b={:?})",
        view_a.title(),
        view_b.title(),
    );

    let title_a = view_a.title().map(|s| s.to_string()).unwrap_or_default();
    let title_b = view_b.title().map(|s| s.to_string()).unwrap_or_default();
    assert_eq!(
        title_a,
        format!("ISOLATED:http://127.0.0.1:{port_a}"),
        "web content must not see __TAURI__ / __TAURI_INTERNALS__"
    );
    assert_eq!(
        title_b,
        format!("ISOLATED:http://127.0.0.1:{port_b}"),
        "web content must not see __TAURI__ / __TAURI_INTERNALS__"
    );

    // Inspect live OS renderer processes via /proc to confirm multi-process isolation and
    // bubblewrap/seccomp sandboxing (NoNewPrivs + isolated mount/PID namespaces + Seccomp filter).
    let host_pid = std::process::id();
    let host_mnt_ns = fs::read_link("/proc/self/ns/mnt")
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .expect("read host mount namespace");
    let host_pid_ns = fs::read_link("/proc/self/ns/pid")
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .expect("read host pid namespace");

    let web_procs = find_descendant_web_processes(host_pid);
    assert!(
        web_procs.len() >= 2,
        "expected >= 2 distinct WebKitWebProcess renderers for two independent tabs, found {}: {:?}",
        web_procs.len(),
        web_procs
    );

    let mut distinct_mnt_ns = HashSet::new();
    for proc_info in &web_procs {
        assert_ne!(proc_info.pid, host_pid);
        assert_eq!(
            proc_info.no_new_privs,
            Some(1),
            "WebKitWebProcess {} must have NoNewPrivs=1 inside sandbox: {:?}",
            proc_info.pid,
            proc_info
        );
        assert_eq!(
            proc_info.seccomp,
            Some(2),
            "WebKitWebProcess {} must have SECCOMP_MODE_FILTER (Seccomp=2) active: {:?}",
            proc_info.pid,
            proc_info
        );
        assert_ne!(
            proc_info.mnt_ns.as_deref(),
            Some(host_mnt_ns.as_str()),
            "WebKitWebProcess {} must run in an isolated mount namespace (bubblewrap sandbox): {:?}",
            proc_info.pid,
            proc_info
        );
        assert_ne!(
            proc_info.pid_ns.as_deref(),
            Some(host_pid_ns.as_str()),
            "WebKitWebProcess {} must run in an isolated PID namespace (bubblewrap sandbox): {:?}",
            proc_info.pid,
            proc_info
        );
        if let Some(ns) = &proc_info.mnt_ns {
            distinct_mnt_ns.insert(ns.clone());
        }
    }
    assert!(
        distinct_mnt_ns.len() >= 2,
        "independent tabs must run in distinct sandboxed mount namespaces, got: {:?}",
        web_procs
    );

    stop_a.store(true, Ordering::Relaxed);
    stop_b.store(true, Ordering::Relaxed);
    // Explicitly terminate sandboxed WebProcesses and drain pending GLib main-context
    // callbacks before test teardown so bubblewrap/xdg-dbus-proxy exits deterministically.
    view_a.terminate_web_process();
    view_b.terminate_web_process();
    drop(view_a);
    drop(view_b);
    let main = glib::MainContext::default();
    for _ in 0..10 {
        while main.iteration(false) {}
        thread::sleep(Duration::from_millis(5));
    }
    let _ = fs::remove_dir_all(&profile_dir);
}
