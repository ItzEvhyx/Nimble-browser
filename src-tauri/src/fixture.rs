use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::Duration;

use crate::wallpapers::{DEFAULT_WALLPAPERS, bundled_wallpaper_by_index};

pub struct LoopbackFixtureServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl LoopbackFixtureServer {
    pub fn start() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|err| format!("failed to bind local fixture server: {err}"))?;
        let addr = listener
            .local_addr()
            .map_err(|err| format!("failed to inspect local fixture address: {err}"))?;

        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);

        thread::Builder::new()
            .name("nimble-local-fixture".to_string())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = incoming else {
                        break;
                    };
                    let _ = thread::spawn(move || {
                        let _ = handle_connection(stream, addr);
                    });
                }
            })
            .map_err(|err| format!("failed to spawn local fixture thread: {err}"))?;

        Ok(Self { addr, stop })
    }

    pub fn url(&self) -> String {
        format!("http://{}/", self.addr)
    }

    #[cfg(test)]
    pub fn wallpaper_count(&self) -> usize {
        DEFAULT_WALLPAPERS.len()
    }

    #[cfg(test)]
    pub fn read_wallpaper(&self, index: usize) -> Option<Vec<u8>> {
        bundled_wallpaper_by_index(index).map(|entry| entry.bytes.to_vec())
    }
}

impl Drop for LoopbackFixtureServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Unblock listener.incoming() cleanly without busy polling.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(50));
    }
}

fn parse_request_path(request: &str) -> &str {
    request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/")
}

fn parse_wallpaper_index(path: &str) -> Option<usize> {
    let rest = path.strip_prefix("/wallpaper/")?;
    rest.split('?').next()?.parse::<usize>().ok()
}

fn handle_connection(mut stream: TcpStream, addr: SocketAddr) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    let mut request_buf = [0u8; 2048];
    let bytes_read = stream.read(&mut request_buf).unwrap_or(0);
    if bytes_read == 0 {
        return Ok(());
    }
    let request = String::from_utf8_lossy(&request_buf[..bytes_read]);
    let req_path = parse_request_path(&request);

    if req_path.starts_with("/download-small") {
        let payload = "Nimble M1C test download file.\n".repeat(2048);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Disposition: attachment; filename=\"nimble-sample.txt\"\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        stream.write_all(header.as_bytes())?;
        stream.write_all(payload.as_bytes())?;
        return stream.flush();
    }

    if req_path.starts_with("/download-pdf") {
        let payload = build_sample_pdf();
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"Nimble-Document-Sample.pdf\"\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        stream.write_all(header.as_bytes())?;
        stream.write_all(&payload)?;
        return stream.flush();
    }

    if req_path.starts_with("/download-slow") {
        let chunk = vec![b'N'; 16 * 1024];
        let total_chunks = 200usize;
        let total_len = chunk.len() * total_chunks;
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"nimble-slow-test.bin\"\r\nContent-Length: {total_len}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(header.as_bytes())?;
        for _ in 0..total_chunks {
            if stream.write_all(&chunk).is_err() {
                break;
            }
            let _ = stream.flush();
            thread::sleep(Duration::from_millis(45));
        }
        return Ok(());
    }

    if req_path.trim_end_matches('/') == "/new-tab.js" {
        const NEW_TAB_JS: &str = r#"(function () {
  const count = Number(document.body.dataset.wallpaperCount);
  const wallpaper = document.getElementById("wallpaper");
  const picker = document.getElementById("wallpaper-picker");
  const number = document.getElementById("wallpaper-number");
  let index = 0;
  let requestToken = 0;

  function showWallpaper(next) {
    index = (next + count) % count;
    const url = "/wallpaper/" + index;
    number.textContent = (index + 1) + " / " + count;
    const token = ++requestToken;

    const preloader = new Image();
    preloader.decoding = "async";
    preloader.onload = () => {
      if (token !== requestToken) return;
      wallpaper.src = url;
      wallpaper.hidden = false;
      document.body.dataset.wallpaperOpen = "true";
    };
    preloader.onerror = () => {
      if (token !== requestToken) return;
      wallpaper.hidden = true;
      delete document.body.dataset.wallpaperOpen;
    };
    preloader.src = url;
  }

  wallpaper.addEventListener("load", () => {
    wallpaper.hidden = false;
    document.body.dataset.wallpaperOpen = "true";
  });
  wallpaper.addEventListener("error", () => {
    wallpaper.hidden = true;
    delete document.body.dataset.wallpaperOpen;
  });
  if (count > 0) {
    if (!wallpaper.getAttribute("src")) {
      showWallpaper(index);
    } else {
      number.textContent = (index + 1) + " / " + count;
    }
    picker.hidden = count < 2;
    document.getElementById("previous-wallpaper").addEventListener("click", () => showWallpaper(index - 1));
    document.getElementById("next-wallpaper").addEventListener("click", () => showWallpaper(index + 1));
  } else {
    delete document.body.dataset.wallpaperOpen;
  }
})();
"#;
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/javascript; charset=utf-8\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            NEW_TAB_JS.len()
        );
        stream.write_all(header.as_bytes())?;
        stream.write_all(NEW_TAB_JS.as_bytes())?;
        return stream.flush();
    }

    if let Some(index) = parse_wallpaper_index(req_path) {
        if let Some(entry) = bundled_wallpaper_by_index(index) {
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/webp\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\nCache-Control: public, max-age=3600, immutable\r\nConnection: close\r\n\r\n",
                entry.bytes.len()
            );
            stream.write_all(header.as_bytes())?;
            stream.write_all(entry.bytes)?;
            return stream.flush();
        }

        let not_found = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        stream.write_all(not_found.as_bytes())?;
        return stream.flush();
    }

    let is_new_tab = req_path.trim_end_matches('/') == "/new-tab";
    let (body, csp) = if is_new_tab {
        (
            include_str!("new-tab.html")
                .replace("__WALLPAPER_COUNT__", &DEFAULT_WALLPAPERS.len().to_string()),
            "default-src 'none'; script-src 'self'; img-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; object-src 'none'",
        )
    } else {
        let names: Vec<String> = DEFAULT_WALLPAPERS
            .iter()
            .map(|entry| entry.filename.to_string())
            .collect();
        (
            render_fixture_html(addr, &names),
            "default-src 'none'; script-src 'self' 'unsafe-inline'; img-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; object-src 'none'",
        )
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: {csp}\r\nX-Frame-Options: DENY\r\nX-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()
}

fn render_fixture_html(addr: SocketAddr, wallpaper_names: &[String]) -> String {
    let wallpaper_count = wallpaper_names.len();
    let wallpaper_list_json =
        serde_json::to_string(wallpaper_names).unwrap_or_else(|_| "[]".to_string());

    format!(
        r#"<!doctype html>
<html lang="en" data-backdrop="{initial_mode}">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>Nimble Placeholder Surface</title>
    <style>
      :root {{
        font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
        --dock-bg: rgba(16, 18, 22, 0.72);
        --dock-border: rgba(255, 255, 255, 0.16);
        --dock-text: #f3f5f8;
        --dock-muted: #b9c1cc;
        --btn-bg: rgba(255, 255, 255, 0.11);
        --btn-hover: rgba(255, 255, 255, 0.2);
        --btn-active-bg: rgba(246, 246, 246, 0.92);
        --btn-active-text: #11151a;
      }}

      * {{
        box-sizing: border-box;
      }}

      html, body {{
        margin: 0;
        width: 100%;
        height: 100%;
        overflow: hidden;
        background: #0d1117;
        color: var(--dock-text);
      }}

      .wallpaper-stage {{
        position: fixed;
        inset: 0;
        background-color: #0d1117;
        background-position: center;
        background-size: cover;
        background-repeat: no-repeat;
        transition: background-color 140ms ease;
      }}

      html[data-backdrop="bright"] .wallpaper-stage {{
        background-image: none !important;
        background-color: #f6f7f9;
      }}

      html[data-backdrop="dark"] .wallpaper-stage {{
        background-image: none !important;
        background-color: #101419;
      }}

      .hit-pill-left {{
        position: fixed;
        left: 22px;
        bottom: 18px;
        display: inline-flex;
        align-items: center;
        gap: 8px;
        padding: 6px 10px;
        border-radius: 999px;
        background: var(--dock-bg);
        border: 1px solid var(--dock-border);
        box-shadow: 0 4px 14px rgba(0, 0, 0, 0.34);
        font-size: 12px;
      }}

      .review-dock {{
        position: fixed;
        right: 18px;
        bottom: 18px;
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        justify-content: flex-end;
        gap: 6px;
        max-width: calc(100vw - 260px);
        padding: 6px 10px;
        border-radius: 999px;
        background: var(--dock-bg);
        border: 1px solid var(--dock-border);
        box-shadow: 0 4px 14px rgba(0, 0, 0, 0.34);
        font-size: 12px;
      }}

      button {{
        appearance: none;
        border: 1px solid rgba(255, 255, 255, 0.14);
        background: var(--btn-bg);
        color: var(--dock-text);
        border-radius: 999px;
        padding: 5px 10px;
        font-size: 12px;
        font-weight: 600;
        cursor: pointer;
      }}

      button:hover,
      .dl-link:hover {{
        background: var(--btn-hover);
      }}

      .dl-link {{
        text-decoration: none;
        border: 1px solid rgba(255, 255, 255, 0.14);
        background: var(--btn-bg);
        color: var(--dock-text);
        border-radius: 999px;
        padding: 5px 10px;
        font-size: 12px;
        font-weight: 600;
        cursor: pointer;
      }}

      button.is-active {{
        background: var(--btn-active-bg);
        color: var(--btn-active-text);
        border-color: transparent;
      }}

      button:focus-visible {{
        outline: 2px solid #f6f6f6;
        outline-offset: 2px;
      }}

      .sep {{
        width: 1px;
        height: 16px;
        background: rgba(255, 255, 255, 0.16);
        margin: 0 2px;
      }}

      .meta {{
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 11px;
        color: var(--dock-muted);
        white-space: nowrap;
      }}

      .meta.ok {{
        color: #86efac;
        font-weight: 700;
      }}

      .meta.warn {{
        color: #fca5a5;
        font-weight: 700;
      }}
    </style>
  </head>
  <body>
    <div id="stage" class="wallpaper-stage" aria-label="Placeholder wallpaper background"></div>

    <div class="hit-pill-left" role="region" aria-label="Left click-through test">
      <button id="left-hit-btn" type="button">Under drawer: 0</button>
    </div>

    <div class="review-dock" role="region" aria-label="M1A review controls">
      <button type="button" data-mode="wallpaper" class="{wp_active}">Wallpaper</button>
      <button type="button" data-mode="bright">Bright</button>
      <button type="button" data-mode="dark" class="{dark_active}">Dark</button>
      <span class="sep" aria-hidden="true"></span>
      <button id="prev-wp" type="button" title="Previous wallpaper">&lsaquo;</button>
      <span id="wp-label" class="meta"></span>
      <button id="next-wp" type="button" title="Next wallpaper">&rsaquo;</button>
      <span class="sep" aria-hidden="true"></span>
      <a class="dl-link" href="/download-small">Test file</a>
      <a class="dl-link" href="/download-pdf">Test PDF</a>
      <a class="dl-link" href="/download-slow">Slow file</a>
      <span class="sep" aria-hidden="true"></span>
      <button id="right-hit-btn" type="button">Page clicks: 0</button>
      <span id="viewport-metric" class="meta">--</span>
      <span id="ipc-status" class="meta">IPC...</span>
    </div>

    <script>
      const wallpapers = {wallpaper_list_json};
      const stageEl = document.getElementById('stage');
      const wpLabelEl = document.getElementById('wp-label');
      const prevBtn = document.getElementById('prev-wp');
      const nextBtn = document.getElementById('next-wp');
      const modeBtns = Array.from(document.querySelectorAll('[data-mode]'));
      let currentIndex = 0;

      function applyWallpaper() {{
        if (wallpapers.length === 0) {{
          wpLabelEl.textContent = 'No local wallpapers';
          prevBtn.disabled = true;
          nextBtn.disabled = true;
          return;
        }}
        stageEl.style.backgroundImage = `url("/wallpaper/${{currentIndex}}")`;
        wpLabelEl.textContent = `${{currentIndex + 1}}/${{wallpapers.length}}`;
        wpLabelEl.title = `${{wallpapers[currentIndex]}} (http://{addr}/)`;
      }}

      function setMode(mode) {{
        document.documentElement.setAttribute('data-backdrop', mode);
        for (const btn of modeBtns) {{
          btn.classList.toggle('is-active', btn.getAttribute('data-mode') === mode);
        }}
      }}

      for (const btn of modeBtns) {{
        btn.addEventListener('click', () => {{
          const mode = btn.getAttribute('data-mode') || 'wallpaper';
          setMode(mode);
        }});
      }}

      prevBtn.addEventListener('click', () => {{
        if (wallpapers.length === 0) return;
        currentIndex = (currentIndex - 1 + wallpapers.length) % wallpapers.length;
        setMode('wallpaper');
        applyWallpaper();
      }});

      nextBtn.addEventListener('click', () => {{
        if (wallpapers.length === 0) return;
        currentIndex = (currentIndex + 1) % wallpapers.length;
        setMode('wallpaper');
        applyWallpaper();
      }});

      let leftClicks = 0;
      let rightClicks = 0;
      document.getElementById('left-hit-btn').addEventListener('click', (e) => {{
        leftClicks += 1;
        e.currentTarget.textContent = `Under drawer: ${{leftClicks}}`;
      }});
      document.getElementById('right-hit-btn').addEventListener('click', (e) => {{
        rightClicks += 1;
        e.currentTarget.textContent = `Page clicks: ${{rightClicks}}`;
      }});

      function updateMetrics() {{
        document.getElementById('viewport-metric').textContent =
          `${{window.innerWidth}}×${{window.innerHeight}} @${{window.devicePixelRatio.toFixed(1)}}x`;
      }}

      async function checkIsolation() {{
        const el = document.getElementById('ipc-status');
        if (typeof window.__TAURI__ !== 'undefined') {{
          el.textContent = 'IPC EXPOSED';
          el.className = 'meta warn';
          return;
        }}
        if (window.__TAURI_INTERNALS__ && typeof window.__TAURI_INTERNALS__.invoke === 'function') {{
          try {{
            await window.__TAURI_INTERNALS__.invoke('get_shell_state');
            el.textContent = 'IPC EXPOSED';
            el.className = 'meta warn';
          }} catch (err) {{
            el.textContent = 'IPC isolated';
            el.title = String(err);
            el.className = 'meta ok';
          }}
        }} else {{
          el.textContent = 'IPC isolated';
          el.className = 'meta ok';
        }}
      }}

      applyWallpaper();
      updateMetrics();
      window.addEventListener('resize', updateMetrics);
      void checkIsolation();
    </script>
  </body>
</html>
"#,
        initial_mode = if wallpaper_count > 0 {
            "wallpaper"
        } else {
            "dark"
        },
        wp_active = if wallpaper_count > 0 { "is-active" } else { "" },
        dark_active = if wallpaper_count == 0 {
            "is-active"
        } else {
            ""
        },
    )
}

fn build_sample_pdf() -> Vec<u8> {
    let stream_content = b"BT\n/F1 22 Tf\n72 720 Td\n(Nimble Browser Document Viewer) Tj\n0 -32 Td\n/F1 13 Tf\n(Sample downloaded PDF rendered directly inside Nimble.) Tj\n0 -22 Td\n(Page 1 of 1 - M1C Downloads verification document.) Tj\nET\n";
    let objects: Vec<String> = vec![
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n".to_string(),
        format!(
            "4 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n",
            stream_content.len(),
            String::from_utf8_lossy(stream_content)
        ),
        "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
    ];

    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for obj in &objects {
        offsets.push(out.len());
        out.extend_from_slice(obj.as_bytes());
    }
    let xref_offset = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn parses_wallpaper_route_indices() {
        assert_eq!(parse_wallpaper_index("/wallpaper/0"), Some(0));
        assert_eq!(parse_wallpaper_index("/wallpaper/12?v=1"), Some(12));
        assert_eq!(parse_wallpaper_index("/"), None);
        assert_eq!(parse_wallpaper_index("/wallpaper/abc"), None);
    }

    #[test]
    fn serves_placeholder_surface_over_http() {
        let server = LoopbackFixtureServer::start().expect("fixture server starts");
        let url = server.url();
        let host_port = url
            .strip_prefix("http://")
            .and_then(|s| s.strip_suffix('/'))
            .expect("http loopback url");

        let mut stream = TcpStream::connect(host_port).expect("connects to local fixture");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .expect("writes request");
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .expect("reads response");

        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.contains("Nimble Placeholder Surface"));
        assert!(response.contains("Wallpaper"));
        assert!(response.contains("Bright"));

        // Fixture serves only the 10 bundled offline WebP defaults and 404s anything out of range.
        assert_eq!(server.wallpaper_count(), 10);
        assert!(server.read_wallpaper(0).is_some());
        assert!(server.read_wallpaper(10).is_none());

        let mut wp_stream = TcpStream::connect(host_port).expect("connects for wallpaper 0");
        wp_stream
            .write_all(b"GET /wallpaper/0 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut wp_resp = Vec::new();
        wp_stream.read_to_end(&mut wp_resp).unwrap();
        assert!(wp_resp.starts_with(b"HTTP/1.1 200 OK\r\nContent-Type: image/webp\r\n"));

        let mut missing_stream = TcpStream::connect(host_port).expect("connects for wallpaper 10");
        missing_stream
            .write_all(
                b"GET /wallpaper/10 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
        let mut missing_resp = String::new();
        missing_stream.read_to_string(&mut missing_resp).unwrap();
        assert!(missing_resp.starts_with("HTTP/1.1 404 Not Found"));
    }
}
