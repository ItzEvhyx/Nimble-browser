#![cfg(target_os = "linux")]

//! Live Phase 6 private-mode disk-persistence audit on Linux WebKitGTK 4.1.
//!
//! Builds the exact ephemeral `WebContext` used by Nimble Private windows, loads a local
//! page that writes a persistent cookie, HTTP-cacheable resources, `localStorage`,
//! `sessionStorage`, IndexedDB, and CacheStorage, reads the data back inside the same
//! private session (proving it was really stored in memory), tears the session down, and
//! then diffs every file under a disposable root that also hosts `HOME`, `XDG_CACHE_HOME`,
//! `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, and `XDG_STATE_HOME`.
//!
//! A control run with a regular persistent profile on the same page must produce new files,
//! proving the diff detector would catch real site-data writes.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use nimble_lib::storage::linux::build_persistent_context;
use nimble_lib::{build_private_ephemeral_context, create_ephemeral_pdf_cache_dir};
use webkit2gtk::{WebContext, WebContextExt, WebView, WebViewExt, WebsiteDataManagerExt};

type Snapshot = BTreeMap<PathBuf, (u64, Option<SystemTime>)>;

/// Runtime caches that WebKitGTK/GPU/media stacks create independent of page content
/// (no URLs, cookies, or storage). Changes here are reported, never treated as site data;
/// the byte-level marker scan below still covers them.
const RUNTIME_CACHE_SEGMENTS: &[&str] = &["mesa_shader_cache", "gstreamer-1.0"];

fn is_runtime_cache(path: &Path) -> bool {
    path.components().any(|c| {
        RUNTIME_CACHE_SEGMENTS
            .iter()
            .any(|seg| c.as_os_str() == std::ffi::OsStr::new(seg))
    })
}

/// Returns every file under `root` whose bytes contain any of `markers`.
fn files_containing_markers(root: &Path, markers: &[&[u8]]) -> Vec<String> {
    let mut hits = Vec::new();
    for path in snapshot_files(root).keys() {
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        for marker in markers {
            if bytes.windows(marker.len()).any(|w| w == *marker) {
                hits.push(format!(
                    "{} contains {:?}",
                    path.display(),
                    String::from_utf8_lossy(marker)
                ));
            }
        }
    }
    hits
}

fn snapshot_files(root: &Path) -> Snapshot {
    let mut out = Snapshot::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(path);
            } else {
                out.insert(path, (meta.len(), meta.modified().ok()));
            }
        }
    }
    out
}

fn diff_snapshots(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut changes = Vec::new();
    for path in before.keys().filter(|p| !after.contains_key(*p)) {
        changes.push(format!("deleted {}", path.display()));
    }
    for (path, meta) in after {
        match before.get(path) {
            None => changes.push(format!("created {}", path.display())),
            Some(old) if old != meta => changes.push(format!("modified {}", path.display())),
            _ => {}
        }
    }
    changes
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

fn drain_glib() {
    let main = glib::MainContext::default();
    for _ in 0..20 {
        while main.iteration(false) {}
        thread::sleep(Duration::from_millis(10));
    }
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_site_data_server() -> (u16, ChildGuard) {
    let py_server = r#"
import http.server
WRITE_PAGE = b"""<!doctype html><html><head><title>LOADING</title>
<link rel="stylesheet" href="/style.css"></head><body>
<img src="/pixel.png" alt="">
<script>
try {
  localStorage.setItem('nimble_k', 'v');
  sessionStorage.setItem('nimble_s', 'v');
} catch (e) { document.title = 'STORAGE_ERR'; }
const req = indexedDB.open('nimble_private_db', 1);
req.onupgradeneeded = (e) => e.target.result.createObjectStore('s');
req.onerror = () => { document.title = 'IDB_ERR'; };
req.onsuccess = (e) => {
  const db = e.target.result;
  const tx = db.transaction('s', 'readwrite');
  tx.objectStore('s').put('secret-value', 'k');
  tx.oncomplete = async () => {
    try {
      const c = await caches.open('nimble_cache');
      await c.put('/cached-entry', new Response('cached-body'));
      const entry = await c.match('/cached-entry');
      if (!entry || await entry.text() !== 'cached-body') throw new Error();
    } catch (err) { document.title = 'CACHE_ERR'; return; }
    document.title = 'WRITE_DONE';
  };
};
</script></body></html>"""
CHECK_PAGE = b"""<!doctype html><html><head><title>CHECKING</title></head><body><script>
const ok = sessionStorage.getItem('nimble_s') === 'v' && localStorage.getItem('nimble_k') === 'v' && document.cookie.includes('nimble_priv=1');
if (!ok) { document.title = 'READBACK_FAIL:' + document.cookie; } else {
  const req = indexedDB.open('nimble_private_db', 1);
  req.onsuccess = (e) => {
    const get = e.target.result.transaction('s').objectStore('s').get('k');
    get.onsuccess = () => { document.title = get.result === 'secret-value' ? 'READBACK_OK' : 'READBACK_IDB_FAIL'; };
    get.onerror = () => { document.title = 'READBACK_IDB_FAIL'; };
  };
  req.onerror = () => { document.title = 'READBACK_IDB_FAIL'; };
}
</script></body></html>"""
PNG = bytes.fromhex("89504e470d0a1a0a0000000d4948445200000001000000010806000000"
                    "1f15c4890000000d49444154789c6360000002000154a24f5d0000000049454e44ae426082")
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split('?')[0]
        if path == '/style.css':
            body, ctype = b'body{color:#123}', 'text/css'
        elif path == '/warmup':
            body, ctype = b'<!doctype html><html><head><title>WARM</title><link rel="stylesheet" href="/style.css"></head><body><img src="/pixel.png" alt=""></body></html>', 'text/html'
        elif path == '/pixel.png':
            body, ctype = PNG, 'image/png'
        elif path == '/check':
            body, ctype = CHECK_PAGE, 'text/html'
        else:
            body, ctype = WRITE_PAGE, 'text/html'
        self.send_response(200)
        self.send_header('Content-Type', ctype)
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Cache-Control', 'public, max-age=86400')
        if path == '/':
            self.send_header('Set-Cookie', 'nimble_priv=1; Max-Age=86400; Path=/; SameSite=Lax')
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass
srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H)
print(srv.server_address[1], flush=True)
srv.serve_forever()
"#;
    let mut child = Command::new("python3")
        .args(["-c", py_server])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn local site-data HTTP server");
    let mut line = String::new();
    {
        let stdout = child.stdout.as_mut().expect("child stdout");
        BufReader::new(stdout)
            .read_line(&mut line)
            .expect("read server port");
    }
    let port: u16 = line.trim().parse().expect("parse server port");
    (port, ChildGuard(child))
}

/// Loads the write page then the read-back page in a fresh view on `ctx`, returning the
/// final read-back title.
fn exercise_site_data(ctx: &WebContext, base: &str) -> String {
    let view = WebView::builder().web_context(ctx).build();
    view.load_uri(&format!("{base}/"));
    let wrote = pump_until(Duration::from_secs(20), || {
        view.title()
            .is_some_and(|t| t == "WRITE_DONE" || t.ends_with("_ERR"))
    });
    let write_title = view.title().map(|t| t.to_string()).unwrap_or_default();
    assert!(
        wrote && write_title == "WRITE_DONE",
        "site-data write page did not complete (title={write_title:?})"
    );

    view.load_uri(&format!("{base}/check"));
    pump_until(Duration::from_secs(20), || {
        view.title().is_some_and(|t| t.starts_with("READBACK"))
    });
    let readback = view.title().map(|t| t.to_string()).unwrap_or_default();

    view.terminate_web_process();
    drop(view);
    drain_glib();
    readback
}

#[test]
fn private_session_writes_no_site_data_to_disk_while_regular_profile_does() {
    let temporary = tempfile::tempdir().expect("create disposable root");
    let root = temporary.path().to_path_buf();
    let home = root.join("home");
    let profile_dir = root.join("profile");
    for dir in [
        home.join(".cache"),
        home.join(".local/share"),
        home.join(".local/state"),
        home.join(".config"),
        profile_dir.clone(),
    ] {
        fs::create_dir_all(&dir).expect("create disposable dir");
    }
    fs::write(profile_dir.join("preferences.json"), b"{}").expect("seed profile file");

    // SAFETY: this integration-test binary contains a single test and sets the environment
    // before GTK/WebKit or any helper threads start.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_CACHE_HOME", home.join(".cache"));
        std::env::set_var("XDG_DATA_HOME", home.join(".local/share"));
        std::env::set_var("XDG_STATE_HOME", home.join(".local/state"));
        std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
    }

    gtk::init().expect("private-mode test needs a display, use xvfb-run on headless Linux");

    let (port, _server) = spawn_site_data_server();
    let base = format!("http://127.0.0.1:{port}");
    let origin_marker = format!("127.0.0.1:{port}");
    let markers: [&[u8]; 8] = [
        b"nimble_k",
        b"nimble_s",
        b"nimble_cache",
        b"cached-body",
        b"nimble_priv",
        b"secret-value",
        b"nimble_private_db",
        origin_marker.as_bytes(),
    ];

    // 0. Warm-up: a neutral private page (no cookies/storage) so first-run runtime caches
    //    (GPU shaders, media registry, extracted web-extension) exist before the snapshot.
    {
        let ctx = build_private_ephemeral_context(true);
        let view = WebView::builder().web_context(&ctx).build();
        view.load_uri(&format!("{base}/warmup"));
        assert!(
            pump_until(Duration::from_secs(20), || view
                .title()
                .is_some_and(|t| t == "WARM")),
            "warm-up page did not load"
        );
        view.terminate_web_process();
        drop(view);
        drop(ctx);
        drain_glib();
    }

    // 1. Private session: data must be readable in-session but never reach disk.
    let before = snapshot_files(&root);
    {
        let ctx = build_private_ephemeral_context(true);
        assert!(ctx.is_ephemeral(), "private context must be ephemeral");
        assert!(
            ctx.website_data_manager()
                .expect("data manager")
                .is_ephemeral(),
            "private WebsiteDataManager must be ephemeral"
        );
        let readback = exercise_site_data(&ctx, &base);
        assert_eq!(
            readback, "READBACK_OK",
            "private session must hold cookie/localStorage/IndexedDB in memory"
        );
        assert!(
            files_containing_markers(&root, &markers).is_empty(),
            "private markers persisted while the session was active"
        );
        drop(ctx);
        drain_glib();
    }
    let after_private = snapshot_files(&root);
    let (runtime_changes, private_changes): (Vec<String>, Vec<String>) =
        diff_snapshots(&before, &after_private)
            .into_iter()
            .partition(|line| {
                line.split_once(' ')
                    .is_some_and(|(_, p)| is_runtime_cache(Path::new(p)))
            });
    if !runtime_changes.is_empty() {
        eprintln!(
            "runtime (non-site) cache changes during private run:\n{}",
            runtime_changes.join("\n")
        );
    }
    assert!(
        private_changes.is_empty(),
        "private session wrote files to disk:\n{}",
        private_changes.join("\n")
    );
    let private_marker_hits = files_containing_markers(&root, &markers);
    assert!(
        private_marker_hits.is_empty(),
        "private session left site data markers on disk:\n{}",
        private_marker_hits.join("\n")
    );

    // 2. Inline PDF previews opened in private windows live in a per-session temp directory
    //    outside the profile and are removed when the session ends.
    let cache = create_ephemeral_pdf_cache_dir().expect("create private cache");
    let pdf_dir = cache.path().to_owned();
    let other = create_ephemeral_pdf_cache_dir().unwrap();
    assert_ne!(pdf_dir, other.path());
    assert!(!pdf_dir.starts_with(&profile_dir));
    fs::write(pdf_dir.join("preview.pdf"), b"%PDF-1.4").expect("write preview");
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&pdf_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "private PDF preview dir must be owner-only");
    }
    drop(cache);
    assert!(other.path().exists());
    assert!(!pdf_dir.exists(), "private PDF previews must be purged");

    // 3. Control: a regular persistent profile on the same page DOES write site data,
    //    proving the diff detector catches real persistence.
    {
        let ctx = build_persistent_context(&profile_dir, false, false);
        let readback = exercise_site_data(&ctx, &base);
        assert_eq!(readback, "READBACK_OK");
        drop(ctx);
        drain_glib();
    }
    let after_regular = snapshot_files(&root);
    let regular_changes: Vec<String> = diff_snapshots(&after_private, &after_regular)
        .into_iter()
        .filter(|line| {
            !line
                .split_once(' ')
                .is_some_and(|(_, p)| is_runtime_cache(Path::new(p)))
        })
        .collect();
    assert!(
        !regular_changes.is_empty(),
        "control: regular profile should persist site data, detector found none"
    );
    let regular_marker_hits = files_containing_markers(&root, &markers);
    assert!(
        !regular_marker_hits.is_empty(),
        "control: regular profile should leave site-data markers on disk"
    );
    eprintln!(
        "control regular-profile run wrote {} site-data file(s) with {} marker hit(s); private run wrote 0",
        regular_changes.len(),
        regular_marker_hits.len()
    );
}
