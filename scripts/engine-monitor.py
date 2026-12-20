#!/usr/bin/env python3
"""Monitor upstream webview engine stable releases and create deduplicated GitHub issues.

Monitored feeds:
  - WebKitGTK (Linux): https://webkitgtk.org/news.html (even-minor stable releases only)
  - WebView2 Runtime (Windows): https://learn.microsoft.com/en-us/microsoft-edge/webview2/release-notes/runtime/ (stable Runtime only; excludes Preview/SDK)
  - Apple Security Releases (macOS/Safari): https://support.apple.com/en-us/100100 (macOS and Safari)

Uses Python standard library only. Defaults to --dry-run (read-only).
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
from datetime import date, datetime
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import re
import sys
import time
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.parse import urljoin, urlsplit
from urllib.request import HTTPRedirectHandler, OpenerDirector, Request, build_opener, urlopen

FEEDS: dict[str, str] = {
    "webkitgtk": "https://webkitgtk.org/news.html",
    "webview2": "https://learn.microsoft.com/en-us/microsoft-edge/webview2/release-notes/runtime/",
    "apple": "https://support.apple.com/en-us/100100",
}

VENDOR_META: dict[str, dict[str, str]] = {
    "webkitgtk": {
        "display": "WebKitGTK",
        "platform": "Linux (WebKitGTK 4.1)",
        "channel": "OS distribution security updates (keep enabled)",
    },
    "webview2": {
        "display": "WebView2 Runtime",
        "platform": "Windows (Microsoft Edge WebView2 Evergreen)",
        "channel": "WebView2 Evergreen automatic updates (keep enabled)",
    },
    "apple": {
        "display": "Apple WKWebView",
        "platform": "macOS (WKWebView / Safari)",
        "channel": "macOS Software Update and Background Security Improvements (keep enabled)",
    },
}

USER_AGENT = "Nimble-Engine-Monitor/1.0 (+https://github.com/ItzEvhyx/Nimble-browser)"
KEY_MARKER_RE = re.compile(r"<!--\s*nimble-engine-key:\s*([^\s]+)\s*-->")
TRUSTED_AUTHOR_ASSOCIATIONS = frozenset({"OWNER", "MEMBER", "COLLABORATOR"})
GITHUB_ACTIONS_BOT_LOGIN = "github-actions[bot]"
LOOPBACK_HOSTS = frozenset({"127.0.0.1", "localhost", "::1"})


class FeedFetchError(RuntimeError):
    """Raised when an upstream vendor feed cannot be fetched."""


class FeedParseError(RuntimeError):
    """Raised when an upstream vendor feed structure changes or yields invalid data."""


class GitHubApiError(RuntimeError):
    """Raised when GitHub issue query or creation fails."""


@dataclass(frozen=True)
class UpstreamRelease:
    vendor: str
    version: str
    release_date: str  # ISO YYYY-MM-DD
    url: str
    summary: str = ""

    @property
    def tracking_key(self) -> str:
        slug = re.sub(r"[^a-z0-9._-]+", "-", self.version.strip().lower()).strip("-")
        if not re.search(r"\d", self.version):
            return f"engine-release:{self.vendor}:{slug}:{self.release_date}"
        return f"engine-release:{self.vendor}:{slug}"

    @property
    def issue_title(self) -> str:
        display = VENDOR_META[self.vendor]["display"]
        return f"[Engine] {display} {self.version} ({self.release_date})"


def _parse_date_flexible(raw: str, formats: tuple[str, ...], context: str) -> str:
    cleaned = re.sub(r"\s+", " ", raw).strip()
    # Normalize abbreviated months with trailing period: "Dec. 15, 2026" -> "Dec 15, 2026"
    normalized = re.sub(r"\b([A-Za-z]{3,4})\.", r"\1", cleaned)
    # Normalize "Sept " -> "Sep "
    normalized = re.sub(r"\bSept\b", "Sep", normalized)
    for fmt in formats:
        try:
            return datetime.strptime(normalized, fmt).date().isoformat()
        except ValueError:
            continue
    raise FeedParseError(f"Unparseable release date {raw!r} for {context}")


def _validate_iso_date(value: str, label: str) -> str:
    try:
        date.fromisoformat(value)
    except ValueError as exc:
        raise FeedParseError(f"Invalid ISO date {value!r} for {label}") from exc
    return value


class _WebKitGtkNewsParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self._in_title_h3 = False
        self._in_entry_p = False
        self._cur_text: list[str] = []
        self._cur_href: str | None = None
        self._pending: tuple[str, str | None] | None = None
        self.items: list[tuple[str, str | None, str | None]] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        d = dict(attrs)
        cls = (d.get("class") or "").split()
        if tag == "h3" and "news_title" in cls:
            if self._pending is not None:
                self.items.append((self._pending[0], self._pending[1], None))
                self._pending = None
            self._in_title_h3 = True
            self._cur_text = []
            self._cur_href = None
        elif self._in_title_h3 and tag == "a" and d.get("href"):
            self._cur_href = d["href"]
        elif tag == "p" and "news_entry" in cls and self._pending is not None:
            self._in_entry_p = True
            self._cur_text = []

    def handle_endtag(self, tag: str) -> None:
        if tag == "h3" and self._in_title_h3:
            self._in_title_h3 = False
            title = re.sub(r"\s+", " ", "".join(self._cur_text)).strip()
            self._pending = (title, self._cur_href)
            self._cur_text = []
        elif tag == "p" and self._in_entry_p:
            self._in_entry_p = False
            dt_text = re.sub(r"\s+", " ", "".join(self._cur_text)).strip()
            if self._pending is not None:
                self.items.append((self._pending[0], self._pending[1], dt_text))
                self._pending = None
            self._cur_text = []

    def handle_data(self, data: str) -> None:
        if self._in_title_h3 or self._in_entry_p:
            self._cur_text.append(data)

    def finalize(self) -> None:
        if self._pending is not None:
            self.items.append((self._pending[0], self._pending[1], None))
            self._pending = None


def parse_webkitgtk_news(html: str, source_url: str = FEEDS["webkitgtk"]) -> list[UpstreamRelease]:
    """Parse even-minor stable WebKitGTK releases from webkitgtk.org/news.html."""
    parser = _WebKitGtkNewsParser()
    parser.feed(html)
    parser.finalize()

    if not parser.items:
        raise FeedParseError("WebKitGTK news feed yielded 0 news_title entries (feed format changed?).")

    release_re = re.compile(r"^WebKitGTK\+?\s+(\d+)\.(\d+)\.(\d+(?:\.\d+)?)\s+released!?$", re.I)
    date_formats = ("%d %B %Y", "%d %b %Y", "%B %d, %Y", "%Y-%m-%d")

    releases: list[UpstreamRelease] = []
    seen_versions: set[str] = set()
    for title, href, dt_text in parser.items:
        m = release_re.match(title)
        if not m:
            continue
        major, minor, micro = int(m.group(1)), int(m.group(2)), m.group(3)
        if minor % 2 != 0:
            continue  # Odd minor versions are unstable/development releases.
        version = f"{major}.{minor}.{micro}"
        if not dt_text:
            raise FeedParseError(f"WebKitGTK stable release {version} is missing its date entry.")
        iso_date = _parse_date_flexible(dt_text, date_formats, f"WebKitGTK {version}")
        if version in seen_versions:
            continue
        seen_versions.add(version)
        releases.append(
            UpstreamRelease(
                vendor="webkitgtk",
                version=version,
                release_date=iso_date,
                url=urljoin(source_url, href) if href else source_url,
                summary=title,
            )
        )

    if not releases:
        raise FeedParseError("WebKitGTK news feed parsed 0 stable (even-minor) releases.")
    return releases


class _AnchorListParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self._in_a = False
        self._href: str | None = None
        self._text: list[str] = []
        self.anchors: list[tuple[str, str]] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if tag == "a":
            d = dict(attrs)
            href = d.get("href")
            if href:
                self._in_a = True
                self._href = href
                self._text = []

    def handle_endtag(self, tag: str) -> None:
        if tag == "a" and self._in_a:
            self._in_a = False
            text = re.sub(r"\s+", " ", "".join(self._text)).strip()
            if self._href is not None:
                self.anchors.append((text, self._href))
            self._href = None
            self._text = []

    def handle_data(self, data: str) -> None:
        if self._in_a:
            self._text.append(data)


def parse_webview2_runtime(html: str, source_url: str = FEEDS["webview2"]) -> list[UpstreamRelease]:
    """Parse stable WebView2 Runtime releases (excluding Preview and SDK entries)."""
    parser = _AnchorListParser()
    parser.feed(html)

    runtime_re = re.compile(r"^Runtime\s+(\d+\.\d+\.\d+\.\d+)\s*\(([^)]+)\)$", re.I)
    date_formats = ("%b %d, %Y", "%B %d, %Y", "%Y-%m-%d", "%d %b %Y")

    releases: list[UpstreamRelease] = []
    seen_versions: set[str] = set()
    for text, href in parser.anchors:
        low = text.lower()
        if "preview" in low or "sdk" in low:
            continue
        m = runtime_re.match(text)
        if not m:
            continue
        version, raw_date = m.group(1), m.group(2)
        iso_date = _parse_date_flexible(raw_date, date_formats, f"WebView2 Runtime {version}")
        if version in seen_versions:
            continue
        seen_versions.add(version)
        releases.append(
            UpstreamRelease(
                vendor="webview2",
                version=version,
                release_date=iso_date,
                url=urljoin(source_url, href),
                summary=text,
            )
        )

    if not releases:
        raise FeedParseError("WebView2 Runtime feed parsed 0 stable Runtime releases (feed format changed?).")
    return releases


class _AppleTableParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self._in_tr = False
        self._in_cell = False
        self._note_depth = 0
        self._cell_text: list[str] = []
        self._cell_links: list[str] = []
        self._cur_row: list[tuple[str, list[str]]] = []
        self.rows: list[list[tuple[str, list[str]]]] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        d = dict(attrs)
        if tag == "tr":
            self._in_tr = True
            self._cur_row = []
        elif self._in_tr and tag in ("td", "th"):
            self._in_cell = True
            self._note_depth = 0
            self._cell_text = []
            self._cell_links = []
        elif self._in_cell:
            cls = (d.get("class") or "").split()
            if tag == "div" and ("note" in cls or "gb-note" in cls):
                self._note_depth += 1
            elif self._note_depth > 0 and tag == "div":
                self._note_depth += 1
            elif self._note_depth == 0 and tag == "a" and d.get("href"):
                self._cell_links.append(d["href"])

    def handle_endtag(self, tag: str) -> None:
        if self._in_cell and tag == "div" and self._note_depth > 0:
            self._note_depth -= 1
        elif tag in ("td", "th") and self._in_cell:
            self._in_cell = False
            text = re.sub(r"\s+", " ", "".join(self._cell_text)).strip()
            self._cur_row.append((text, list(self._cell_links)))
        elif tag == "tr" and self._in_tr:
            self._in_tr = False
            if self._cur_row:
                self.rows.append(self._cur_row)

    def handle_data(self, data: str) -> None:
        if self._in_cell and self._note_depth == 0:
            self._cell_text.append(data)


def parse_apple_security_releases(html: str, source_url: str = FEEDS["apple"]) -> list[UpstreamRelease]:
    """Parse macOS and Safari security releases from support.apple.com/en-us/100100."""
    parser = _AppleTableParser()
    parser.feed(html)

    header_found = False
    for row in parser.rows:
        if len(row) >= 3:
            c0 = row[0][0].lower()
            c2 = row[2][0].lower()
            if "name" in c0 and "release date" in c2:
                header_found = True
                break
    if not header_found:
        raise FeedParseError("Apple security releases table header not found (feed format changed?).")

    target_re = re.compile(r"\b(macOS|Safari)\b")
    date_formats = ("%d %b %Y", "%d %B %Y", "%b %d, %Y", "%B %d, %Y", "%Y-%m-%d")

    releases: list[UpstreamRelease] = []
    seen_keys: set[tuple[str, str]] = set()
    for row in parser.rows:
        if len(row) < 3:
            continue
        name, links = row[0]
        available_for = row[1][0]
        raw_date = row[2][0]
        if name.lower().startswith("name") and "release date" in raw_date.lower():
            continue
        if not target_re.search(name):
            continue
        iso_date = _parse_date_flexible(raw_date, date_formats, f"Apple release {name}")
        dedup_pair = (name.lower(), iso_date)
        if dedup_pair in seen_keys:
            continue
        seen_keys.add(dedup_pair)
        href = links[0] if links else source_url
        releases.append(
            UpstreamRelease(
                vendor="apple",
                version=name,
                release_date=iso_date,
                url=urljoin(source_url, href),
                summary=f"{name} ({available_for})" if available_for else name,
            )
        )

    if not releases:
        raise FeedParseError("Apple security releases feed parsed 0 macOS/Safari entries.")
    return releases


PARSERS = {
    "webkitgtk": parse_webkitgtk_news,
    "webview2": parse_webview2_runtime,
    "apple": parse_apple_security_releases,
}


def fetch_url(url: str, timeout: int = 25, retries: int = 2) -> str:
    last_err: Exception | None = None
    for attempt in range(retries + 1):
        req = Request(
            url,
            headers={
                "User-Agent": USER_AGENT,
                "Accept": "text/html,application/xhtml+xml;q=0.9,*/*;q=0.8",
            },
        )
        try:
            with urlopen(req, timeout=timeout) as resp:
                status = getattr(resp, "status", 200)
                if status != 200:
                    raise FeedFetchError(f"HTTP {status} fetching {url}")
                body = resp.read().decode("utf-8", errors="replace")
                if not body.strip():
                    raise FeedFetchError(f"Empty response body from {url}")
                return body
        except (HTTPError, URLError, TimeoutError, OSError, FeedFetchError) as exc:
            last_err = exc
            if attempt < retries:
                time.sleep(1.5 * (attempt + 1))
                continue
    raise FeedFetchError(f"Failed to fetch {url}: {last_err}")


def load_monitor_baselines(engine_version_path: Path) -> dict[str, dict[str, Any]]:
    if not engine_version_path.is_file():
        raise FeedParseError(f"Baseline file not found: {engine_version_path}")
    try:
        data = json.loads(engine_version_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise FeedParseError(f"Invalid JSON in {engine_version_path}: {exc}") from exc

    feeds_cfg = data.get("upstream_monitor_baseline", {}).get("feeds")
    if not isinstance(feeds_cfg, dict):
        raise FeedParseError(f"Missing upstream_monitor_baseline.feeds in {engine_version_path}")

    baselines: dict[str, dict[str, Any]] = {}
    for vendor in FEEDS:
        entry = feeds_cfg.get(vendor)
        if not isinstance(entry, dict):
            raise FeedParseError(f"Missing baseline entry for {vendor} in {engine_version_path}")
        b_date = entry.get("baseline_date")
        b_versions = entry.get("baseline_versions")
        if not isinstance(b_date, str) or not isinstance(b_versions, list):
            raise FeedParseError(f"Malformed baseline for {vendor} in {engine_version_path}")
        _validate_iso_date(b_date, f"{vendor}.baseline_date")
        baselines[vendor] = {
            "baseline_date": b_date,
            "baseline_versions": {str(v).strip().lower() for v in b_versions},
        }
    return baselines


def filter_new_releases(
    releases: list[UpstreamRelease],
    baseline_date: str,
    baseline_versions: set[str],
) -> list[UpstreamRelease]:
    """Return releases strictly newer than baseline_date, or same-day releases not in baseline_versions."""
    new_items: list[UpstreamRelease] = []
    for rel in releases:
        if rel.release_date > baseline_date:
            new_items.append(rel)
        elif rel.release_date == baseline_date and rel.version.strip().lower() not in baseline_versions:
            new_items.append(rel)
    return new_items


def build_issue_body(release: UpstreamRelease) -> str:
    meta = VENDOR_META[release.vendor]
    return "\n".join(
        [
            f"<!-- nimble-engine-key: {release.tracking_key} -->",
            f"## Upstream Engine Release: {meta['display']} {release.version}",
            "",
            f"- **Platform / Engine:** {meta['platform']}",
            f"- **Release date:** {release.release_date}",
            f"- **Upstream reference:** {release.url}",
            f"- **Summary:** {release.summary or release.version}",
            f"- **Update channel policy:** {meta['channel']}",
            "",
            "## Patch SLA",
            "- **Standard stable security release:** requalify and update `ENGINE_VERSION` within **7 days**.",
            "- **Critical or actively exploited (in-the-wild) vulnerability:** triage and requalify within **48 hours** and apply the `release-blocker` label.",
            "- If a vendor runtime fix is unavailable, suspend affected platform distribution and document the limitation.",
            "",
            "## Qualification Checklist",
            "- [ ] Review upstream release notes and CVEs; add `release-blocker` if critical or actively exploited.",
            "- [ ] Verify patched runtime availability via OS/Evergreen updates (keep OS security updates enabled).",
            "- [ ] Capture native runtime evidence on the target OS: `python3 scripts/engine-version.py --output engine-evidence.json --check`.",
            "- [ ] Update `ENGINE_VERSION` (`runtimes` and `upstream_monitor_baseline`) and run release qualification tests.",
        ]
    )


def _is_trusted_issue_author(item: dict[str, Any]) -> bool:
    """Return True only for GitHub Actions bot or repo owners/members/collaborators."""
    association = item.get("author_association")
    if isinstance(association, str) and association.strip().upper() in TRUSTED_AUTHOR_ASSOCIATIONS:
        return True
    user = item.get("user")
    if isinstance(user, dict):
        login = user.get("login")
        user_type = user.get("type")
        if (
            isinstance(login, str)
            and login.strip().lower() == GITHUB_ACTIONS_BOT_LOGIN
            and isinstance(user_type, str)
            and user_type.strip().lower() == "bot"
        ):
            return True
    return False


def _parse_api_origin(url: str) -> tuple[str, str, int]:
    parsed = urlsplit(url)
    scheme = parsed.scheme.lower()
    if scheme not in ("http", "https"):
        raise GitHubApiError(f"Unsupported GitHub API URL scheme: {url!r}")
    if parsed.username is not None or parsed.password is not None:
        raise GitHubApiError(f"Userinfo is not allowed in GitHub API URL: {url!r}")
    host = (parsed.hostname or "").lower()
    if not host:
        raise GitHubApiError(f"Missing host in GitHub API URL: {url!r}")
    try:
        port = parsed.port
    except ValueError as exc:
        raise GitHubApiError(f"Invalid port in GitHub API URL: {url!r}") from exc
    if port is None:
        port = 443 if scheme == "https" else 80
    return scheme, host, port


def _parse_api_base(api_base: str, *, has_auth: bool = False) -> tuple[tuple[str, str, int], str]:
    origin = _parse_api_origin(api_base)
    scheme, host, _ = origin
    if has_auth and scheme != "https" and host not in LOOPBACK_HOSTS:
        raise GitHubApiError(f"Refusing to send Authorization over non-HTTPS remote API base: {api_base!r}")
    base_path = urlsplit(api_base).path.rstrip("/")
    return origin, base_path


def _ensure_same_api_origin(
    url: str,
    expected_origin: tuple[str, str, int],
    base_path: str = "",
    *,
    context: str,
) -> None:
    actual_origin = _parse_api_origin(url)
    if actual_origin != expected_origin:
        raise GitHubApiError(
            f"Refusing GitHub API {context} to untrusted origin {actual_origin!r} "
            f"(expected {expected_origin!r}): {url!r}"
        )
    if base_path:
        actual_path = urlsplit(url).path
        if actual_path != base_path and not actual_path.startswith(base_path + "/"):
            raise GitHubApiError(
                f"Refusing GitHub API {context} outside base path {base_path!r}: {url!r}"
            )


class _SameOriginRedirectHandler(HTTPRedirectHandler):
    """Restrict HTTP redirects on GitHub API calls to the intended API origin."""

    def __init__(self, expected_origin: tuple[str, str, int], base_path: str = "") -> None:
        super().__init__()
        self._expected_origin = expected_origin
        self._base_path = base_path

    def redirect_request(self, req: Request, fp: Any, code: int, msg: str, headers: Any, newurl: str) -> Request | None:
        try:
            _ensure_same_api_origin(newurl, self._expected_origin, self._base_path, context="redirect")
        except GitHubApiError:
            fp.close()
            raise
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def _build_github_opener(expected_origin: tuple[str, str, int], base_path: str = "") -> OpenerDirector:
    return build_opener(_SameOriginRedirectHandler(expected_origin, base_path))


def _extract_next_link(link_header: str | None) -> str | None:
    if not link_header:
        return None
    for part in link_header.split(","):
        if re.search(r';\s*rel\s*=\s*(?:"next"|next(?:\s*;|\s*$))', part):
            m = re.search(r"<([^>]+)>", part)
            if m:
                return m.group(1).strip()
    return None


def fetch_existing_issues(
    repo: str,
    api_base: str = "https://api.github.com",
    token: str | None = None,
    timeout: int = 20,
) -> tuple[set[str], set[str]]:
    """Fetch open and closed issue tracking keys and normalized titles for deduplication."""
    expected_origin, base_path = _parse_api_base(api_base, has_auth=bool(token))
    opener = _build_github_opener(expected_origin, base_path)

    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": USER_AGENT,
        "X-GitHub-Api-Version": "2022-11-28",
    }
    if token:
        headers["Authorization"] = f"Bearer {token}"

    keys: set[str] = set()
    titles: set[str] = set()
    next_url: str | None = f"{api_base.rstrip('/')}/repos/{repo}/issues?state=all&per_page=100"
    _ensure_same_api_origin(next_url, expected_origin, base_path, context="request")
    visited_urls: set[str] = set()

    while next_url:
        if next_url in visited_urls:
            raise GitHubApiError(f"Detected pagination loop while listing issues for {repo}: {next_url!r}")
        visited_urls.add(next_url)
        req = Request(next_url, headers=headers)
        try:
            with opener.open(req, timeout=timeout) as resp:
                if getattr(resp, "status", 200) != 200:
                    raise GitHubApiError(f"Unexpected HTTP {resp.status} listing issues")
                final_url = resp.geturl() or next_url
                _ensure_same_api_origin(final_url, expected_origin, base_path, context="response")
                items = json.loads(resp.read().decode("utf-8"))
                raw_next = _extract_next_link(resp.headers.get("Link"))
                if raw_next is not None:
                    resolved_next = urljoin(final_url, raw_next)
                    _ensure_same_api_origin(resolved_next, expected_origin, base_path, context="pagination Link")
                    next_url = resolved_next
                else:
                    next_url = None
        except GitHubApiError:
            raise
        except HTTPError as exc:
            exc.close()
            raise GitHubApiError(f"Failed to list existing issues for {repo}: {exc}") from exc
        except (URLError, TimeoutError, OSError, json.JSONDecodeError) as exc:
            raise GitHubApiError(f"Failed to list existing issues for {repo}: {exc}") from exc

        if not isinstance(items, list):
            raise GitHubApiError("GitHub issues API returned non-list payload.")

        for item in items:
            if not isinstance(item, dict) or "pull_request" in item:
                continue
            if not _is_trusted_issue_author(item):
                continue
            title = item.get("title")
            if isinstance(title, str) and title.strip():
                titles.add(title.strip().lower())
            body = item.get("body") or ""
            if isinstance(body, str):
                for key in KEY_MARKER_RE.findall(body):
                    keys.add(key.strip().lower())
    return keys, titles


def create_github_issue(
    repo: str,
    release: UpstreamRelease,
    token: str,
    api_base: str = "https://api.github.com",
    timeout: int = 20,
) -> dict[str, Any]:
    expected_origin, base_path = _parse_api_base(api_base, has_auth=True)
    opener = _build_github_opener(expected_origin, base_path)

    url = f"{api_base.rstrip('/')}/repos/{repo}/issues"
    _ensure_same_api_origin(url, expected_origin, base_path, context="request")
    payload = json.dumps(
        {
            "title": release.issue_title,
            "body": build_issue_body(release),
            "labels": ["security"],
        }
    ).encode("utf-8")
    req = Request(
        url,
        data=payload,
        method="POST",
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {token}",
            "Content-Type": "application/json",
            "User-Agent": USER_AGENT,
            "X-GitHub-Api-Version": "2022-11-28",
        },
    )
    try:
        with opener.open(req, timeout=timeout) as resp:
            status = getattr(resp, "status", 201)
            if status not in (200, 201):
                raise GitHubApiError(f"Unexpected HTTP {status} creating issue for {release.tracking_key}")
            final_url = resp.geturl() or url
            _ensure_same_api_origin(final_url, expected_origin, base_path, context="response")
            created = json.loads(resp.read().decode("utf-8"))
            if not isinstance(created, dict):
                raise GitHubApiError(f"GitHub create issue returned non-object payload for {release.tracking_key}")
            return created
    except GitHubApiError:
        raise
    except HTTPError as exc:
        exc.close()
        raise GitHubApiError(f"Failed to create issue for {release.tracking_key}: {exc}") from exc
    except (URLError, TimeoutError, OSError, json.JSONDecodeError) as exc:
        raise GitHubApiError(f"Failed to create issue for {release.tracking_key}: {exc}") from exc


def _parse_feed_file_overrides(entries: list[str]) -> dict[str, Path]:
    overrides: dict[str, Path] = {}
    for item in entries:
        if "=" not in item:
            raise ValueError(f"--feed-file expects vendor=path, got {item!r}")
        vendor, path_str = item.split("=", 1)
        vendor = vendor.strip().lower()
        if vendor not in FEEDS:
            raise ValueError(f"Unknown vendor {vendor!r}; expected one of {sorted(FEEDS)}")
        overrides[vendor] = Path(path_str)
    return overrides


def run_monitor(
    engine_version_path: Path,
    repo: str | None = None,
    create_issues: bool = False,
    skip_github: bool = False,
    api_base: str = "https://api.github.com",
    token: str | None = None,
    feed_files: dict[str, Path] | None = None,
    fetcher: Any = fetch_url,
) -> dict[str, Any]:
    baselines = load_monitor_baselines(engine_version_path)
    overrides = feed_files or {}

    report: dict[str, Any] = {
        "mode": "create-issues" if create_issues else "dry-run",
        "feeds": {},
        "candidates": [],
        "created": [],
        "skipped_duplicate": [],
        "errors": [],
    }

    candidates: list[UpstreamRelease] = []
    for vendor, url in FEEDS.items():
        try:
            if vendor in overrides:
                html = overrides[vendor].read_text(encoding="utf-8")
            else:
                html = fetcher(url)
            parsed = PARSERS[vendor](html, url)
            b = baselines[vendor]
            new_releases = filter_new_releases(parsed, b["baseline_date"], b["baseline_versions"])
            report["feeds"][vendor] = {
                "status": "ok",
                "url": url,
                "parsed_count": len(parsed),
                "latest": {
                    "version": parsed[0].version,
                    "release_date": parsed[0].release_date,
                    "url": parsed[0].url,
                },
                "new_count": len(new_releases),
            }
            candidates.extend(new_releases)
        except (FeedFetchError, FeedParseError, OSError) as exc:
            report["feeds"][vendor] = {"status": "error", "url": url, "error": str(exc)}
            report["errors"].append(f"{vendor}: {exc}")

    existing_keys: set[str] = set()
    existing_titles: set[str] = set()
    github_listing_ok = False
    if skip_github:
        if create_issues:
            report["errors"].append("github: cannot create issues when --skip-github is set.")
    elif not repo:
        report["errors"].append("github: --repo OWNER/REPO is required unless --skip-github is set.")
    else:
        try:
            existing_keys, existing_titles = fetch_existing_issues(
                repo=repo,
                api_base=api_base,
                token=token,
            )
            github_listing_ok = True
        except GitHubApiError as exc:
            report["errors"].append(f"github: {exc}")

    # Fail closed: never create issues or report deduplicated candidates if GitHub listing failed.
    if (not skip_github or create_issues) and not github_listing_ok:
        return report

    # Deduplicate across open + closed GitHub issues and within this batch.
    seen_batch_keys: set[str] = set()
    for rel in candidates:
        key_low = rel.tracking_key.lower()
        title_low = rel.issue_title.strip().lower()
        if key_low in seen_batch_keys:
            continue
        seen_batch_keys.add(key_low)

        if key_low in existing_keys or title_low in existing_titles:
            report["skipped_duplicate"].append(
                {"key": rel.tracking_key, "title": rel.issue_title, "vendor": rel.vendor}
            )
            continue

        entry = {
            "key": rel.tracking_key,
            "title": rel.issue_title,
            "vendor": rel.vendor,
            "version": rel.version,
            "release_date": rel.release_date,
            "url": rel.url,
        }
        report["candidates"].append(entry)

        if create_issues:
            if not repo or not token:
                report["errors"].append(
                    f"github: GITHUB_TOKEN and --repo required to create issue for {rel.tracking_key}"
                )
                continue
            try:
                created = create_github_issue(
                    repo=repo,
                    release=rel,
                    token=token,
                    api_base=api_base,
                )
                report["created"].append(
                    {
                        "key": rel.tracking_key,
                        "title": rel.issue_title,
                        "number": created.get("number"),
                        "html_url": created.get("html_url"),
                    }
                )
                existing_keys.add(key_low)
                existing_titles.add(title_low)
            except GitHubApiError as exc:
                report["errors"].append(f"github: {exc}")

    return report


def _write_step_summary(report: dict[str, Any]) -> None:
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary_path:
        return
    lines = [
        "## Engine Release Monitor",
        f"- Mode: `{report['mode']}`",
        f"- New unfiled releases: **{len(report['candidates'])}**",
        f"- Created issues: **{len(report['created'])}**",
        f"- Deduplicated (already open/closed): **{len(report['skipped_duplicate'])}**",
        f"- Errors: **{len(report['errors'])}**",
        "",
        "| Vendor | Status | Parsed | Latest | New |",
        "| --- | --- | ---: | --- | ---: |",
    ]
    for vendor, info in report["feeds"].items():
        if info["status"] == "ok":
            latest = f"{info['latest']['version']} ({info['latest']['release_date']})"
            lines.append(f"| {vendor} | ok | {info['parsed_count']} | {latest} | {info['new_count']} |")
        else:
            lines.append(f"| {vendor} | ERROR | 0 | {info.get('error', '')} | 0 |")
    if report["errors"]:
        lines.append("\n### Errors")
        for err in report["errors"]:
            lines.append(f"- {err}")
    Path(summary_path).write_text("\n".join(lines) + "\n", encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Monitor upstream WebKitGTK, WebView2 Runtime, and Apple security releases."
    )
    parser.add_argument(
        "--engine-version",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "ENGINE_VERSION",
        help="Path to ENGINE_VERSION baseline file.",
    )
    parser.add_argument(
        "--repo",
        default=os.environ.get("GITHUB_REPOSITORY"),
        help="GitHub repository (OWNER/REPO).",
    )
    parser.add_argument(
        "--api-base",
        default="https://api.github.com",
        help="GitHub API base URL (override for local tests).",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Read-only check; do not create issues (default unless --create-issues is passed).",
    )
    parser.add_argument(
        "--create-issues",
        action="store_true",
        help="Create deduplicated GitHub issues for new stable upstream releases.",
    )
    parser.add_argument(
        "--skip-github",
        action="store_true",
        help="Skip GitHub API calls (for offline or feed-only dry runs).",
    )
    parser.add_argument(
        "--feed-file",
        action="append",
        default=[],
        help="Read feed HTML from local file instead of network (format: vendor=path).",
    )
    parser.add_argument("--json", action="store_true", help="Print JSON report to stdout.")
    args = parser.parse_args(argv)

    if args.create_issues and args.dry_run:
        parser.error("Cannot combine --create-issues and --dry-run.")
    if args.create_issues and args.skip_github:
        parser.error("Cannot combine --create-issues and --skip-github.")

    try:
        feed_files = _parse_feed_file_overrides(args.feed_file)
    except ValueError as exc:
        parser.error(str(exc))

    token = os.environ.get("GITHUB_TOKEN")
    report = run_monitor(
        engine_version_path=args.engine_version,
        repo=args.repo,
        create_issues=args.create_issues,
        skip_github=args.skip_github,
        api_base=args.api_base,
        token=token,
        feed_files=feed_files,
    )
    _write_step_summary(report)

    if args.json:
        sys.stdout.write(json.dumps(report, indent=2) + "\n")
    else:
        print(f"Engine monitor ({report['mode']}):")
        for vendor, info in report["feeds"].items():
            if info["status"] == "ok":
                lat = info["latest"]
                print(
                    f"  - {vendor}: ok ({info['parsed_count']} parsed, latest {lat['version']} "
                    f"on {lat['release_date']}, {info['new_count']} new)"
                )
            else:
                print(f"  - {vendor}: ERROR — {info['error']}", file=sys.stderr)
        print(
            f"Summary: {len(report['candidates'])} new candidate(s), "
            f"{len(report['created'])} created, "
            f"{len(report['skipped_duplicate'])} deduplicated, "
            f"{len(report['errors'])} error(s)."
        )
        for err in report["errors"]:
            print(f"ERROR: {err}", file=sys.stderr)

    return 1 if report["errors"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
