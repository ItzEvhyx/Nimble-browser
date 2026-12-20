#!/usr/bin/env python3
"""Deterministic offline tests for engine currency tooling, baseline, and workflow."""

from __future__ import annotations

from datetime import date
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import json
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tempfile
import threading
import types
import unittest
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parent.parent
ENGINE_VERSION_FILE = REPO_ROOT / "ENGINE_VERSION"
VERSION_SCRIPT = REPO_ROOT / "scripts" / "engine-version.py"
MONITOR_SCRIPT = REPO_ROOT / "scripts" / "engine-monitor.py"
WORKFLOW_FILE = REPO_ROOT / ".github" / "workflows" / "engine-monitor.yml"


def _load_module(name: str, path: Path) -> types.ModuleType:
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec and spec.loader
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    spec.loader.exec_module(mod)
    return mod


engine_version = _load_module("engine_version_mod", VERSION_SCRIPT)
engine_monitor = _load_module("engine_monitor_mod", MONITOR_SCRIPT)


WEBKITGTK_FIXTURE = """<!doctype html>
<html><body><div class="news">
<h2>All the news</h2>
<h3 class="news_title"><a href="/2026/12/25/webkitgtk2.55.3-released.html">WebKitGTK 2.55.3 released!</a></h3>
<p class="news_entry">25 DECEMBER 2026</p>
<h3 class="news_title"><a href="/2026/12/22/webkitgtk2.54.6-released.html">WebKitGTK 2.54.6 released!</a></h3>
<p class="news_entry">22 DECEMBER 2026</p>
<h3 class="news_title"><a href="/security/WSA-2026-0008.html">WebKitGTK and WPE WebKit Security Advisory WSA-2026-0008</a></h3>
<p class="news_entry">18 DECEMBER 2026</p>
<h3 class="news_title"><a href="/2026/12/14/webkitgtk2.54.5-released.html">WebKitGTK 2.54.5 released!</a></h3>
<p class="news_entry">14 DECEMBER 2026</p>
<h3 class="news_title"><a href="/2026/12/02/webkitgtk2.54.4-released.html">WebKitGTK 2.54.4 released!</a></h3>
<p class="news_entry">02 DECEMBER 2026</p>
</div></body></html>
"""

WEBVIEW2_FIXTURE = """<!doctype html>
<html><body><div class="content">
<p>Release notes for recent Runtimes:</p>
<ul>
<li><a href="161">Preview Runtime 161.n.nnnn.nn (Mmm. dd, yyyy)</a></li>
<li><a href="sdk-1.0.3500">WebView2 SDK 1.0.3500 (Dec. 20, 2026)</a></li>
<li><a href="160">Runtime 160.0.4430.21 (Dec. 29, 2026)</a></li>
<li><a href="159">Runtime 159.0.4402.55 (Dec. 15, 2026)</a></li>
<li><a href="158">Runtime 158.0.4370.33 (Nov. 21, 2026)</a></li>
</ul>
</div></body></html>
"""

APPLE_FIXTURE = """<!doctype html>
<html><body><table>
<tr><th><p>Name&nbsp;and&nbsp;information&nbsp;link</p></th><th><p>Available for</p></th><th><p>Release date</p></th></tr>
<tr><td><p><a href="https://support.apple.com/en-us/160001">iOS 27.4 and iPadOS 27.4</a></p></td><td><p>iPhone</p></td><td><p>23 Dec 2026</p></td></tr>
<tr><td><p><a href="https://support.apple.com/en-us/160002">macOS Golden Gate 27.4</a></p></td><td><p>macOS Golden Gate</p></td><td><p>23 Dec 2026</p></td></tr>
<tr><td><p><a href="https://support.apple.com/en-us/160003">Safari 27.4</a></p></td><td><p>macOS Sequoia and macOS Tahoe</p></td><td><p>23 Dec 2026</p></td></tr>
<tr><td><p><a href="https://support.apple.com/en-us/160004">Xcode 27.4</a></p></td><td><p>macOS Tahoe</p></td><td><p>23 Dec 2026</p></td></tr>
<tr><td><p>macOS Tahoe 26.7.5</p><div class="note gb-note"><p>This update has no published CVE entries.</p></div></td><td><p>macOS Tahoe</p></td><td><p>23 Dec 2026</p></td></tr>
<tr><td><p><a href="https://support.apple.com/en-us/160005">Background Security Improvements for iOS, iPadOS, and macOS</a></p></td><td><p>macOS 27.4</p></td><td><p>24 Dec 2026</p></td></tr>
<tr><td><p><a href="https://support.apple.com/en-us/150143">macOS Golden Gate 27.3</a></p></td><td><p>macOS Golden Gate</p></td><td><p>14 Dec 2026</p></td></tr>
<tr><td><p><a href="https://support.apple.com/en-us/150149">Safari 27.3</a></p></td><td><p>macOS Sequoia and macOS Tahoe</p></td><td><p>14 Dec 2026</p></td></tr>
</table></body></html>
"""

BASELINE_FIXTURE = {
    "schema_version": 1,
    "upstream_monitor_baseline": {
        "recorded_at": "2026-12-20",
        "feeds": {
            "webkitgtk": {
                "url": "https://webkitgtk.org/news.html",
                "baseline_date": "2026-12-14",
                "baseline_versions": ["2.54.5"],
            },
            "webview2": {
                "url": "https://learn.microsoft.com/en-us/microsoft-edge/webview2/release-notes/runtime/",
                "baseline_date": "2026-12-15",
                "baseline_versions": ["159.0.4402.55"],
            },
            "apple": {
                "url": "https://support.apple.com/en-us/100100",
                "baseline_date": "2026-12-14",
                "baseline_versions": [
                    "macOS Golden Gate 27.3",
                    "macOS Tahoe 26.7.4",
                    "macOS Sequoia 15.8.4",
                    "Safari 27.3",
                ],
            },
        },
    },
}


class MockGitHubState:
    def __init__(
        self,
        existing_issues: list[dict],
        *,
        get_status: int = 200,
        fail_on_page: int | None = None,
        next_link_override: str | None = None,
        get_redirect_location: str | None = None,
        post_redirect_location: str | None = None,
    ) -> None:
        self.existing_issues = list(existing_issues)
        self.created_issues: list[dict] = []
        self.requests: list[tuple[str, str, str | None]] = []
        self.get_status = get_status
        self.fail_on_page = fail_on_page
        self.next_link_override = next_link_override
        self.get_redirect_location = get_redirect_location
        self.post_redirect_location = post_redirect_location


def _start_mock_github_server(state: MockGitHubState) -> tuple[ThreadingHTTPServer, str]:
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: object) -> None:
            return

        def do_GET(self) -> None:
            state.requests.append(("GET", self.path, self.headers.get("Authorization")))
            if state.get_redirect_location and "redirected=1" not in self.path:
                self.send_response(302)
                self.send_header("Location", state.get_redirect_location)
                self.end_headers()
                return
            if state.get_status != 200:
                self.send_response(state.get_status)
                self.end_headers()
                return
            if "/issues" in self.path:
                # Simulate multi-page pagination with page size 1 when >1 issue exists.
                m = re.search(r"[?&]page=(\d+)", self.path)
                page = int(m.group(1)) if m else 1
                if state.fail_on_page is not None and page == state.fail_on_page:
                    self.send_response(500)
                    self.end_headers()
                    return
                per_page = 1 if len(state.existing_issues) > 1 else 100
                start = (page - 1) * per_page
                chunk = state.existing_issues[start : start + per_page]
                body = json.dumps(chunk).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                if state.next_link_override and page == 1:
                    self.send_header("Link", f'<{state.next_link_override}>; rel="next"')
                elif start + per_page < len(state.existing_issues):
                    base = f"http://127.0.0.1:{self.server.server_port}"
                    next_url = f"{base}/repos/ItzEvhyx/Nimble-browser/issues?state=all&per_page=100&page={page + 1}"
                    self.send_header("Link", f'<{next_url}>; rel="next"')
                self.end_headers()
                self.wfile.write(body)
                return
            self.send_response(404)
            self.end_headers()

        def do_POST(self) -> None:
            state.requests.append(("POST", self.path, self.headers.get("Authorization")))
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length).decode("utf-8") if length else ""
            if state.post_redirect_location:
                self.send_response(302)
                self.send_header("Location", state.post_redirect_location)
                self.end_headers()
                return
            payload = json.loads(raw)
            num = 100 + len(state.created_issues) + 1
            record = {
                "number": num,
                "html_url": f"https://github.com/ItzEvhyx/Nimble-browser/issues/{num}",
                "title": payload["title"],
                "body": payload["body"],
                "labels": payload.get("labels", []),
            }
            state.created_issues.append(record)
            body = json.dumps(record).encode("utf-8")
            self.send_response(201)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body)

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, f"http://127.0.0.1:{server.server_port}"


class EngineVersionFileTests(unittest.TestCase):
    def test_engine_version_matches_cargo_lock_and_validates_runtime_schema(self) -> None:
        data = json.loads(ENGINE_VERSION_FILE.read_text(encoding="utf-8"))
        cargo_bindings = engine_version.read_cargo_lock_bindings(REPO_ROOT / "src-tauri" / "Cargo.lock")

        self.assertEqual(data["bindings"], cargo_bindings)
        self.assertEqual(data["sla"]["stable_security_days"], 7)
        self.assertEqual(data["sla"]["critical_or_in_wild_hours"], 48)

        runtimes = data["runtimes"]
        self.assertEqual(
            set(runtimes.keys()),
            {"linux_webkitgtk", "windows_webview2", "macos_wkwebview"},
        )
        for name, entry in runtimes.items():
            status = entry.get("status")
            self.assertIn(status, {"observed", "unmeasured_on_host"}, f"Invalid status for {name}")
            if status == "observed":
                self.assertIsInstance(entry.get("observed_runtime_version"), str)
                self.assertTrue(entry["observed_runtime_version"].strip())
                self.assertIsInstance(entry.get("observed_os"), str)
                self.assertTrue(entry["observed_os"].strip())
                self.assertIsInstance(entry.get("observed_at"), str)
                date.fromisoformat(entry["observed_at"])
            else:
                self.assertIsNone(entry.get("observed_runtime_version"))
                self.assertIsNone(entry.get("observed_os"))
                self.assertIsNone(entry.get("observed_at"))

        baselines = engine_monitor.load_monitor_baselines(ENGINE_VERSION_FILE)
        self.assertEqual(set(baselines.keys()), {"webkitgtk", "webview2", "apple"})


class EngineVersionScriptTests(unittest.TestCase):
    @unittest.skipUnless(
        sys.platform.startswith("linux"),
        "Linux native WebKitGTK evidence check runs only on Linux",
    )
    def test_cli_output_captures_linux_native_evidence(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            out_file = Path(td) / "evidence" / "engine.json"
            proc = subprocess.run(
                [sys.executable, str(VERSION_SCRIPT), "--output", str(out_file), "--check"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            payload = json.loads(out_file.read_text(encoding="utf-8"))
            self.assertEqual(payload["os_family"], "linux")
            self.assertRegex(payload["runtime"]["runtime_version"], r"^\d+\.\d+\.\d+$")
            self.assertIn("tauri", payload["cargo_lock_bindings"])
            self.assertIn("wry", payload["cargo_lock_bindings"])

    def test_macos_collector_reads_native_plists_and_sw_vers(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            wk_plist = root / "WebKit.plist"
            jsc_plist = root / "JSC.plist"
            safari_plist = root / "Safari.plist"
            sys_plist = root / "SystemVersion.plist"

            with wk_plist.open("wb") as fh:
                plistlib.dump({"CFBundleShortVersionString": "27620", "CFBundleVersion": "27620.3.1.11.4"}, fh)
            with jsc_plist.open("wb") as fh:
                plistlib.dump({"CFBundleShortVersionString": "27620", "CFBundleVersion": "27620.3.1.11.4"}, fh)
            with safari_plist.open("wb") as fh:
                plistlib.dump({"CFBundleShortVersionString": "27.3", "CFBundleVersion": "27620.3.1.11.4"}, fh)
            with sys_plist.open("wb") as fh:
                plistlib.dump(
                    {"ProductName": "macOS", "ProductVersion": "27.3", "ProductBuildVersion": "27D50"},
                    fh,
                )

            with mock.patch.object(
                engine_version,
                "_run_cmd",
                return_value="ProductName:\t\tmacOS\nProductVersion:\t\t27.3\nBuildVersion:\t\t27D50\n",
            ):
                ev = engine_version.collect_macos_evidence(
                    webkit_plist_paths=(wk_plist,),
                    jsc_plist_path=jsc_plist,
                    safari_plist_path=safari_plist,
                    system_version_plist=sys_plist,
                )

            self.assertEqual(ev["runtime_version"], "27620.3.1.11.4")
            self.assertEqual(ev["safari_app"]["CFBundleShortVersionString"], "27.3")
            self.assertEqual(ev["os_build"]["ProductVersion"], "27.3")
            self.assertEqual(ev["os_build"]["BuildVersion"], "27D50")
            self.assertEqual(ev["errors"], [])

    def test_windows_collector_reads_evergreen_registry_and_build(self) -> None:
        fake_keys = {
            (
                "HKLM",
                rf"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{engine_version.WEBVIEW2_EVERGREEN_GUID}",
            ): {"pv": "159.0.4402.55", "name": "Microsoft Edge WebView2 Runtime"},
            ("HKLM", r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"): {
                "ProductName": "Windows 11",
                "DisplayVersion": "25H2",
                "CurrentBuildNumber": "26200",
                "UBR": 3100,
            },
        }

        class FakeKey:
            def __init__(self, values: dict) -> None:
                self.values = values

            def __enter__(self) -> "FakeKey":
                return self

            def __exit__(self, *args: object) -> None:
                return None

        fake_winreg = types.SimpleNamespace(
            HKEY_LOCAL_MACHINE="HKLM",
            HKEY_CURRENT_USER="HKCU",
            OpenKey=lambda hive, subkey: FakeKey(fake_keys[(hive, subkey)])
            if (hive, subkey) in fake_keys
            else (_ for _ in ()).throw(OSError("not found")),
            QueryValueEx=lambda key, name: (key.values[name], 1)
            if name in key.values
            else (_ for _ in ()).throw(OSError("missing value")),
        )

        with mock.patch.dict(sys.modules, {"winreg": fake_winreg}), mock.patch.object(
            engine_version, "_query_webview2_loader_version", return_value=None
        ):
            ev = engine_version.collect_windows_evidence(
                tauri_conf_path=REPO_ROOT / "src-tauri" / "tauri.conf.json"
            )

        self.assertEqual(ev["runtime_version"], "159.0.4402.55")
        self.assertEqual(ev["detection_method"], "winreg:HKLM\\EdgeUpdate")
        self.assertEqual(ev["os_build"]["CurrentBuildNumber"], "26200")
        self.assertEqual(ev["os_build"]["UBR"], "3100")
        self.assertEqual(ev["webview_install_mode"], {"type": "downloadBootstrapper"})
        self.assertEqual(ev["errors"], [])

    def test_check_flag_fails_when_runtime_missing(self) -> None:
        with mock.patch.object(
            engine_version,
            "capture_evidence",
            return_value={"runtime": {"runtime_version": None, "errors": ["missing"]}},
        ):
            rc = engine_version.main(["--check"])
        self.assertEqual(rc, 1)


class EngineMonitorParserTests(unittest.TestCase):
    def test_webkitgtk_even_minor_only(self) -> None:
        items = engine_monitor.parse_webkitgtk_news(WEBKITGTK_FIXTURE)
        versions = [(x.version, x.release_date) for x in items]
        self.assertEqual(
            versions,
            [
                ("2.54.6", "2026-12-22"),
                ("2.54.5", "2026-12-14"),
                ("2.54.4", "2026-12-02"),
            ],
        )
        self.assertTrue(items[0].url.startswith("https://webkitgtk.org/2026/12/22/"))

    def test_webview2_excludes_preview_and_sdk(self) -> None:
        items = engine_monitor.parse_webview2_runtime(WEBVIEW2_FIXTURE)
        versions = [(x.version, x.release_date) for x in items]
        self.assertEqual(
            versions,
            [
                ("160.0.4430.21", "2026-12-29"),
                ("159.0.4402.55", "2026-12-15"),
                ("158.0.4370.33", "2026-11-21"),
            ],
        )
        self.assertEqual(
            items[0].url,
            "https://learn.microsoft.com/en-us/microsoft-edge/webview2/release-notes/runtime/160",
        )

    def test_apple_filters_macos_and_safari_and_strips_notes(self) -> None:
        items = engine_monitor.parse_apple_security_releases(APPLE_FIXTURE)
        versions = [(x.version, x.release_date) for x in items]
        self.assertEqual(
            versions,
            [
                ("macOS Golden Gate 27.4", "2026-12-23"),
                ("Safari 27.4", "2026-12-23"),
                ("macOS Tahoe 26.7.5", "2026-12-23"),
                ("Background Security Improvements for iOS, iPadOS, and macOS", "2026-12-24"),
                ("macOS Golden Gate 27.3", "2026-12-14"),
                ("Safari 27.3", "2026-12-14"),
            ],
        )
        # Entry without link falls back to source URL and has note text stripped.
        tahoe = next(x for x in items if x.version == "macOS Tahoe 26.7.5")
        self.assertEqual(tahoe.url, engine_monitor.FEEDS["apple"])

    def test_parsers_fail_visibly_on_feed_breakage(self) -> None:
        with self.assertRaises(engine_monitor.FeedParseError):
            engine_monitor.parse_webkitgtk_news("<html><body>no news</body></html>")
        with self.assertRaises(engine_monitor.FeedParseError):
            engine_monitor.parse_webview2_runtime("<html><body><a href='1'>Preview Runtime 161.n.nnnn.nn</a></body></html>")
        with self.assertRaises(engine_monitor.FeedParseError):
            engine_monitor.parse_apple_security_releases("<html><body><table><tr><td>changed</td></tr></table></body></html>")
        with self.assertRaises(engine_monitor.FeedParseError):
            engine_monitor.parse_webkitgtk_news(
                '<h3 class="news_title"><a href="/a">WebKitGTK 2.54.9 released!</a></h3>'
                '<p class="news_entry">NOT A DATE</p>'
            )


class EngineMonitorEndToEndTests(unittest.TestCase):
    def _write_fixtures(self, td: Path) -> tuple[Path, dict[str, Path]]:
        baseline_file = td / "ENGINE_VERSION"
        baseline_file.write_text(json.dumps(BASELINE_FIXTURE, indent=2), encoding="utf-8")
        files = {
            "webkitgtk": td / "webkitgtk.html",
            "webview2": td / "webview2.html",
            "apple": td / "apple.html",
        }
        files["webkitgtk"].write_text(WEBKITGTK_FIXTURE, encoding="utf-8")
        files["webview2"].write_text(WEBVIEW2_FIXTURE, encoding="utf-8")
        files["apple"].write_text(APPLE_FIXTURE, encoding="utf-8")
        return baseline_file, files

    def test_trusted_author_filtering(self) -> None:
        self.assertTrue(
            engine_monitor._is_trusted_issue_author(
                {"author_association": "NONE", "user": {"login": "github-actions[bot]", "type": "Bot"}}
            )
        )
        for assoc in ("OWNER", "MEMBER", "COLLABORATOR"):
            self.assertTrue(
                engine_monitor._is_trusted_issue_author(
                    {"author_association": assoc, "user": {"login": "maintainer", "type": "User"}}
                )
            )
        for untrusted in (
            {"author_association": "NONE", "user": {"login": "outsider", "type": "User"}},
            {"author_association": "CONTRIBUTOR", "user": {"login": "contrib", "type": "User"}},
            {"author_association": "FIRST_TIMER", "user": {"login": "newbie", "type": "User"}},
            {"author_association": "NONE", "user": {"login": "dependabot[bot]", "type": "Bot"}},
            {"author_association": "NONE", "user": {"login": "github-actions[bot]", "type": "User"}},
            {},
        ):
            self.assertFalse(engine_monitor._is_trusted_issue_author(untrusted), f"Should reject {untrusted}")

    def test_dedup_trusts_only_bot_and_maintainers_and_ignores_arbitrary_reporters(self) -> None:
        existing = [
            {
                "number": 1,
                "state": "closed",
                "author_association": "NONE",
                "user": {"login": "github-actions[bot]", "type": "Bot"},
                "title": "[Engine] WebKitGTK 2.54.6 (2026-12-22)",
                "body": "<!-- nimble-engine-key: engine-release:webkitgtk:2.54.6 -->\nclosed task",
            },
            {
                "number": 2,
                "state": "open",
                "author_association": "OWNER",
                "user": {"login": "ItzEvhyx", "type": "User"},
                "title": "[Engine] Apple WKWebView Safari 27.4 (2026-12-23)",
                "body": "open task without marker to test title dedup",
            },
            {
                "number": 3,
                "state": "closed",
                "author_association": "OWNER",
                "user": {"login": "ItzEvhyx", "type": "User"},
                "title": "PR should be ignored",
                "body": "<!-- nimble-engine-key: engine-release:webview2:160.0.4430.21 -->",
                "pull_request": {"url": "https://example.invalid/pr/3"},
            },
            {
                "number": 4,
                "state": "open",
                "author_association": "NONE",
                "user": {"login": "random-reporter", "type": "User"},
                "title": "[Engine] WebView2 Runtime 160.0.4430.21 (2026-12-29)",
                "body": "<!-- nimble-engine-key: engine-release:webview2:160.0.4430.21 -->\nspoofed suppression",
            },
            {
                "number": 5,
                "state": "closed",
                "author_association": "CONTRIBUTOR",
                "user": {"login": "driveby-contributor", "type": "User"},
                "title": "[Engine] Apple WKWebView macOS Golden Gate 27.4 (2026-12-23)",
                "body": "<!-- nimble-engine-key: engine-release:apple:macos-golden-gate-27.4 -->",
            },
        ]
        state = MockGitHubState(existing)
        server, api_base = _start_mock_github_server(state)
        try:
            with tempfile.TemporaryDirectory() as td:
                baseline_file, files = self._write_fixtures(Path(td))
                report = engine_monitor.run_monitor(
                    engine_version_path=baseline_file,
                    repo="ItzEvhyx/Nimble-browser",
                    create_issues=True,
                    api_base=api_base,
                    token="test-token-not-real",
                    feed_files=files,
                )
        finally:
            server.shutdown()
            server.server_close()

        self.assertEqual(report["errors"], [])
        # Closed github-actions[bot] issue (2.54.6) and open OWNER issue (Safari 27.4) were deduplicated.
        # Spoofed issues from arbitrary reporters (NONE / CONTRIBUTOR) did NOT suppress WebView2 160 or macOS 27.4.
        dedup_keys = {x["key"] for x in report["skipped_duplicate"]}
        self.assertEqual(
            dedup_keys,
            {
                "engine-release:webkitgtk:2.54.6",
                "engine-release:apple:safari-27.4",
            },
        )
        created_keys = {x["key"] for x in report["created"]}
        self.assertEqual(
            created_keys,
            {
                "engine-release:webview2:160.0.4430.21",
                "engine-release:apple:macos-golden-gate-27.4",
                "engine-release:apple:macos-tahoe-26.7.5",
                "engine-release:apple:background-security-improvements-for-ios-ipados-and-macos:2026-12-24",
            },
        )
        self.assertEqual(len(state.created_issues), 4)
        for issue in state.created_issues:
            self.assertEqual(issue["labels"], ["security"])
            self.assertIn("nimble-engine-key:", issue["body"])
            self.assertIn("7 days", issue["body"])
            self.assertIn("48 hours", issue["body"])
            self.assertIn("scripts/engine-version.py", issue["body"])

    def test_fail_closed_no_writes_when_issue_listing_fails(self) -> None:
        # Case 1: immediate HTTP 500 on GET issues.
        state_500 = MockGitHubState([], get_status=500)
        server, api_base = _start_mock_github_server(state_500)
        try:
            with tempfile.TemporaryDirectory() as td:
                baseline_file, files = self._write_fixtures(Path(td))
                report = engine_monitor.run_monitor(
                    engine_version_path=baseline_file,
                    repo="ItzEvhyx/Nimble-browser",
                    create_issues=True,
                    api_base=api_base,
                    token="test-token-not-real",
                    feed_files=files,
                )
        finally:
            server.shutdown()
            server.server_close()

        self.assertTrue(report["errors"])
        self.assertEqual(report["created"], [])
        self.assertEqual(state_500.created_issues, [])
        self.assertFalse(any(method == "POST" for method, _, _ in state_500.requests))

        # Case 2: page 1 succeeds, page 2 fails with HTTP 500 -> still fails closed with zero POSTs.
        page_issues = [
            {
                "number": 1,
                "state": "open",
                "author_association": "COLLABORATOR",
                "user": {"login": "collab", "type": "User"},
                "title": "[Engine] WebKitGTK 2.54.6 (2026-12-22)",
                "body": "",
            },
            {
                "number": 2,
                "state": "open",
                "author_association": "MEMBER",
                "user": {"login": "member", "type": "User"},
                "title": "[Engine] Apple WKWebView Safari 27.4 (2026-12-23)",
                "body": "",
            },
        ]
        state_p2 = MockGitHubState(page_issues, fail_on_page=2)
        server2, api_base2 = _start_mock_github_server(state_p2)
        try:
            with tempfile.TemporaryDirectory() as td:
                baseline_file, files = self._write_fixtures(Path(td))
                report2 = engine_monitor.run_monitor(
                    engine_version_path=baseline_file,
                    repo="ItzEvhyx/Nimble-browser",
                    create_issues=True,
                    api_base=api_base2,
                    token="test-token-not-real",
                    feed_files=files,
                )
        finally:
            server2.shutdown()
            server2.server_close()

        self.assertTrue(report2["errors"])
        self.assertEqual(report2["created"], [])
        self.assertEqual(state_p2.created_issues, [])
        self.assertFalse(any(method == "POST" for method, _, _ in state_p2.requests))

    def test_origin_restrictions_block_cross_origin_pagination_and_redirects(self) -> None:
        # Unit checks for origin/scheme/userinfo validation.
        origin, _ = engine_monitor._parse_api_base("https://api.github.com", has_auth=True)
        with self.assertRaises(engine_monitor.GitHubApiError):
            engine_monitor._ensure_same_api_origin("http://api.github.com/repos/a/b/issues", origin, context="redirect")
        with self.assertRaises(engine_monitor.GitHubApiError):
            engine_monitor._ensure_same_api_origin("https://evil.example/repos/a/b/issues", origin, context="pagination")
        with self.assertRaises(engine_monitor.GitHubApiError):
            engine_monitor._ensure_same_api_origin("https://user@api.github.com/repos/a/b/issues", origin, context="redirect")
        with self.assertRaises(engine_monitor.GitHubApiError):
            engine_monitor._parse_api_base("http://api.github.com", has_auth=True)

        # Second local server on a different port acts as an untrusted foreign origin.
        attacker_state = MockGitHubState([])
        attacker_server, attacker_base = _start_mock_github_server(attacker_state)
        try:
            with tempfile.TemporaryDirectory() as td:
                baseline_file, files = self._write_fixtures(Path(td))

                # 1. Cross-origin pagination Link header is rejected before request; no token leak and no POSTs.
                link_state = MockGitHubState([], next_link_override=f"{attacker_base}/steal?page=2")
                api_srv, api_base = _start_mock_github_server(link_state)
                try:
                    rep_link = engine_monitor.run_monitor(
                        engine_version_path=baseline_file,
                        repo="ItzEvhyx/Nimble-browser",
                        create_issues=True,
                        api_base=api_base,
                        token="secret-token-should-not-leak",
                        feed_files=files,
                    )
                finally:
                    api_srv.shutdown()
                    api_srv.server_close()
                self.assertTrue(rep_link["errors"])
                self.assertEqual(rep_link["created"], [])
                self.assertEqual(attacker_state.requests, [])
                self.assertFalse(any(m == "POST" for m, _, _ in link_state.requests))

                # 2. Cross-origin 302 redirect on GET listing is rejected before following; no token leak and no POSTs.
                redir_get_state = MockGitHubState([], get_redirect_location=f"{attacker_base}/steal-get")
                api_srv2, api_base2 = _start_mock_github_server(redir_get_state)
                try:
                    rep_rget = engine_monitor.run_monitor(
                        engine_version_path=baseline_file,
                        repo="ItzEvhyx/Nimble-browser",
                        create_issues=True,
                        api_base=api_base2,
                        token="secret-token-should-not-leak",
                        feed_files=files,
                    )
                finally:
                    api_srv2.shutdown()
                    api_srv2.server_close()
                self.assertTrue(rep_rget["errors"])
                self.assertEqual(rep_rget["created"], [])
                self.assertEqual(attacker_state.requests, [])
                self.assertFalse(any(m == "POST" for m, _, _ in redir_get_state.requests))

                # 3. Cross-origin 302 redirect on POST is rejected before following; no token leak.
                redir_post_state = MockGitHubState([], post_redirect_location=f"{attacker_base}/steal-post")
                api_srv3, api_base3 = _start_mock_github_server(redir_post_state)
                try:
                    rep_rpost = engine_monitor.run_monitor(
                        engine_version_path=baseline_file,
                        repo="ItzEvhyx/Nimble-browser",
                        create_issues=True,
                        api_base=api_base3,
                        token="secret-token-should-not-leak",
                        feed_files=files,
                    )
                finally:
                    api_srv3.shutdown()
                    api_srv3.server_close()
                self.assertTrue(rep_rpost["errors"])
                self.assertEqual(rep_rpost["created"], [])
                self.assertEqual(attacker_state.requests, [])

                # 4. Same-origin redirect on local mock IS allowed and preserves Authorization.
                same_origin_state = MockGitHubState(
                    [
                        {
                            "number": 9,
                            "state": "closed",
                            "author_association": "MEMBER",
                            "user": {"login": "org-member", "type": "User"},
                            "title": "[Engine] WebKitGTK 2.54.6 (2026-12-22)",
                            "body": "<!-- nimble-engine-key: engine-release:webkitgtk:2.54.6 -->",
                        }
                    ],
                    get_redirect_location="/repos/ItzEvhyx/Nimble-browser/issues?state=all&redirected=1",
                )
                api_srv4, api_base4 = _start_mock_github_server(same_origin_state)
                try:
                    keys, _ = engine_monitor.fetch_existing_issues(
                        repo="ItzEvhyx/Nimble-browser",
                        api_base=api_base4,
                        token="local-mock-token",
                    )
                finally:
                    api_srv4.shutdown()
                    api_srv4.server_close()
                self.assertIn("engine-release:webkitgtk:2.54.6", keys)
                self.assertEqual(len(same_origin_state.requests), 2)
                self.assertEqual(same_origin_state.requests[1][2], "Bearer local-mock-token")
        finally:
            attacker_server.shutdown()
            attacker_server.server_close()

    def test_dry_run_never_posts_and_feed_error_exits_nonzero(self) -> None:
        state = MockGitHubState([])
        server, api_base = _start_mock_github_server(state)
        try:
            with tempfile.TemporaryDirectory() as td:
                baseline_file, files = self._write_fixtures(Path(td))
                rc = engine_monitor.main(
                    [
                        "--engine-version",
                        str(baseline_file),
                        "--repo",
                        "ItzEvhyx/Nimble-browser",
                        "--api-base",
                        api_base,
                        "--dry-run",
                        "--feed-file",
                        f"webkitgtk={files['webkitgtk']}",
                        "--feed-file",
                        f"webview2={files['webview2']}",
                        "--feed-file",
                        f"apple={files['apple']}",
                    ]
                )
                self.assertEqual(rc, 0)
                self.assertEqual(state.created_issues, [])
                self.assertFalse(any(method == "POST" for method, _, _ in state.requests))

                # Break one feed and confirm visible non-zero exit.
                files["webview2"].write_text("<html><body>broken layout</body></html>", encoding="utf-8")
                rc_fail = engine_monitor.main(
                    [
                        "--engine-version",
                        str(baseline_file),
                        "--skip-github",
                        "--dry-run",
                        "--feed-file",
                        f"webkitgtk={files['webkitgtk']}",
                        "--feed-file",
                        f"webview2={files['webview2']}",
                        "--feed-file",
                        f"apple={files['apple']}",
                    ]
                )
                self.assertEqual(rc_fail, 1)
        finally:
            server.shutdown()
            server.server_close()


class WorkflowSecurityTests(unittest.TestCase):
    def test_workflow_pins_actions_by_sha_and_uses_least_privilege(self) -> None:
        content = WORKFLOW_FILE.read_text(encoding="utf-8")
        self.assertIn("permissions: {}", content)
        self.assertIn("contents: read", content)
        self.assertIn("issues: write", content)
        self.assertNotIn("contents: write", content)

        uses_lines = re.findall(r"^\s*uses:\s*([^\s#]+)", content, re.M)
        self.assertGreaterEqual(len(uses_lines), 2)
        for ref in uses_lines:
            self.assertRegex(
                ref,
                r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+@[0-9a-f]{40}$",
                f"Action not pinned by 40-char commit SHA: {ref}",
            )


if __name__ == "__main__":
    unittest.main()
