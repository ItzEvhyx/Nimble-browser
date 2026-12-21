#!/usr/bin/env python3
"""Fetch and gzip-compress community adblock filter lists and uBO/Brave scriptlet & redirect
resources bundled inside Nimble Browser (src-tauri/assets/shields/).

Usage:
  python3 scripts/update-bundled-filters.py            # refresh all lists + resources
  python3 scripts/update-bundled-filters.py --resources-only
"""

from __future__ import annotations

import base64
import gzip
import hashlib
import json
import re
import sys
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT_DIR = ROOT / "src-tauri" / "assets" / "shields"
USER_AGENT = "Nimble-Filter-Packager/1.0 (+https://github.com/ItzEvhyx/Nimble-browser)"

FILTER_LISTS = [
    {
        "id": "easylist",
        "file": "easylist.txt.gz",
        "urls": [
            "https://easylist.to/easylist/easylist.txt",
        ],
    },
    {
        "id": "easyprivacy",
        "file": "easyprivacy.txt.gz",
        "urls": [
            "https://easylist.to/easylist/easyprivacy.txt",
        ],
    },
    {
        "id": "ublock-filters",
        "file": "ublock-filters.txt.gz",
        "urls": [
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2020.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2021.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2022.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2023.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2024.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2025.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-2026.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters-general.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/badware.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/resource-abuse.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/privacy.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/quick-fixes.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/unbreak.txt",
            "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/brave-specific.txt",
            "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/brave-unbreak.txt",
        ],
    },
    {
        "id": "oisd-small",
        "file": "oisd-small.txt.gz",
        "urls": [
            "https://small.oisd.nl/",
        ],
    },
    {
        "id": "peter-lowe",
        "file": "peter-lowe.txt.gz",
        "urls": [
            "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=0&mimetype=plaintext",
        ],
    },
    {
        "id": "fanboy-annoyances",
        "file": "fanboy-annoyances.txt.gz",
        "urls": [
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/annoyances-cookies.txt",
            "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/annoyances-others.txt",
            "https://secure.fanboy.co.nz/fanboy-annoyance.txt",
        ],
    },
]

BRAVE_RESOURCES_URL = "https://raw.githubusercontent.com/brave/adblock-resources/master/dist/resources.json"
UBO_REDIRECT_INDEX_URL = "https://raw.githubusercontent.com/gorhill/uBlock/master/src/js/redirect-resources.js"
UBO_WAR_BASE_URL = "https://raw.githubusercontent.com/gorhill/uBlock/master/src/web_accessible_resources/"

EXT_TO_MIME = {
    ".js": "application/javascript",
    ".css": "text/css",
    ".gif": "image/gif",
    ".png": "image/png",
    ".html": "text/html",
    ".txt": "text/plain",
    ".xml": "text/xml",
    ".json": "application/json",
    ".mp3": "audio/mp3",
    ".mp4": "video/mp4",
}

# Core uBlock Origin-compatible templated scriptlets ({{1}}, {{2}}, ... substituted by adblock-rust).
CORE_SCRIPTLETS: list[tuple[str, list[str], str]] = [
    (
        "set-constant.js",
        ["set.js", "set-constant", "set"],
        r"""(function() {
  const chain = '{{1}}';
  if (!chain || chain === '{{' + '1}}') return;
  let cValue = '{{2}}';
  if (cValue === 'undefined') cValue = undefined;
  else if (cValue === 'false') cValue = false;
  else if (cValue === 'true') cValue = true;
  else if (cValue === 'null') cValue = null;
  else if (cValue === "''") cValue = '';
  else if (cValue === '[]') cValue = [];
  else if (cValue === '{}') cValue = {};
  else if (cValue === 'noopFunc') cValue = function() {};
  else if (cValue === 'trueFunc') cValue = function() { return true; };
  else if (cValue === 'falseFunc') cValue = function() { return false; };
  else if (/^-?\d+(\.\d+)?$/.test(cValue)) cValue = Number(cValue);
  else return;
  const props = chain.split('.');
  let owner = window;
  for (let i = 0; i < props.length - 1; i++) {
    const p = props[i];
    if (!(p in owner) || owner[p] == null) {
      owner[p] = {};
    }
    owner = owner[p];
    if (typeof owner !== 'object' && typeof owner !== 'function') return;
  }
  const leaf = props[props.length - 1];
  try {
    Object.defineProperty(owner, leaf, {
      configurable: true,
      get: function() { return cValue; },
      set: function() {},
    });
  } catch (_) {}
})();""",
    ),
    (
        "abort-on-property-read.js",
        ["aopr.js", "abort-on-property-read", "aopr"],
        r"""(function() {
  const chain = '{{1}}';
  if (!chain || chain === '{{' + '1}}') return;
  const magic = String.fromCharCode(Date.now() % 26 + 97) + Math.floor(Math.random() * 1e9).toString(36);
  const abort = function() { throw new ReferenceError(magic); };
  const props = chain.split('.');
  const install = function(owner, idx) {
    if (!owner || (typeof owner !== 'object' && typeof owner !== 'function')) return;
    const prop = props[idx];
    if (idx === props.length - 1) {
      try {
        Object.defineProperty(owner, prop, { configurable: true, get: abort, set: function() {} });
      } catch (_) {}
      return;
    }
    let val = owner[prop];
    if (val && (typeof val === 'object' || typeof val === 'function')) {
      install(val, idx + 1);
      return;
    }
    try {
      Object.defineProperty(owner, prop, {
        configurable: true,
        get: function() { return val; },
        set: function(v) { val = v; if (v) install(v, idx + 1); },
      });
    } catch (_) {}
  };
  const origOnError = window.onerror;
  window.onerror = function(msg) {
    if (typeof msg === 'string' && msg.indexOf(magic) !== -1) return true;
    return origOnError ? origOnError.apply(this, arguments) : false;
  };
  install(window, 0);
})();""",
    ),
    (
        "abort-on-property-write.js",
        ["aopw.js", "abort-on-property-write", "aopw"],
        r"""(function() {
  const chain = '{{1}}';
  if (!chain || chain === '{{' + '1}}') return;
  const magic = String.fromCharCode(Date.now() % 26 + 97) + Math.floor(Math.random() * 1e9).toString(36);
  const props = chain.split('.');
  let owner = window;
  for (let i = 0; i < props.length - 1; i++) {
    owner = owner && owner[props[i]];
    if (!owner) return;
  }
  const origOnError = window.onerror;
  window.onerror = function(msg) {
    if (typeof msg === 'string' && msg.indexOf(magic) !== -1) return true;
    return origOnError ? origOnError.apply(this, arguments) : false;
  };
  try {
    Object.defineProperty(owner, props[props.length - 1], {
      configurable: true,
      get: function() { return undefined; },
      set: function() { throw new ReferenceError(magic); },
    });
  } catch (_) {}
})();""",
    ),
    (
        "abort-current-script.js",
        ["acs.js", "abort-current-script", "acs"],
        r"""(function() {
  const target = '{{1}}';
  const needle = '{{2}}';
  if (!target || target === '{{' + '1}}') return;
  const reNeedle = needle && needle !== '{{' + '2}}' ? (needle.startsWith('/') && needle.lastIndexOf('/') > 0
    ? new RegExp(needle.slice(1, needle.lastIndexOf('/')), needle.slice(needle.lastIndexOf('/') + 1))
    : new RegExp(needle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))) : null;
  const magic = String.fromCharCode(Date.now() % 26 + 97) + Math.floor(Math.random() * 1e9).toString(36);
  const origOnError = window.onerror;
  window.onerror = function(msg) {
    if (typeof msg === 'string' && msg.indexOf(magic) !== -1) return true;
    return origOnError ? origOnError.apply(this, arguments) : false;
  };
  const props = target.split('.');
  let owner = window;
  for (let i = 0; i < props.length - 1; i++) {
    owner = owner && owner[props[i]];
    if (!owner) return;
  }
  const prop = props[props.length - 1];
  let val = owner[prop];
  try {
    Object.defineProperty(owner, prop, {
      configurable: true,
      get: function() {
        const cs = document.currentScript;
        if (cs && (!reNeedle || reNeedle.test(cs.textContent || ''))) {
          throw new ReferenceError(magic);
        }
        return val;
      },
      set: function(v) { val = v; },
    });
  } catch (_) {}
})();""",
    ),
    (
        "json-prune.js",
        ["json-prune"],
        r"""(function() {
  const rawPrune = '{{1}}';
  const rawNeedle = '{{2}}';
  if (!rawPrune || rawPrune === '{{' + '1}}') return;
  const prunePaths = rawPrune.split(/\s+/).filter(Boolean).map(p => p.split('.'));
  const needlePaths = rawNeedle && rawNeedle !== '{{' + '2}}' ? rawNeedle.split(/\s+/).filter(Boolean).map(p => p.split('.')) : [];
  function hasPath(obj, parts) {
    let cur = obj;
    for (const part of parts) {
      if (cur == null || typeof cur !== 'object' || !(part in cur)) return false;
      cur = cur[part];
    }
    return true;
  }
  function delPath(obj, parts, idx) {
    if (obj == null || typeof obj !== 'object') return;
    const part = parts[idx];
    if (idx === parts.length - 1) {
      if (part === '[]' && Array.isArray(obj)) { obj.length = 0; }
      else if (part in obj) { delete obj[part]; }
      return;
    }
    if (part === '[]' && Array.isArray(obj)) {
      for (const item of obj) delPath(item, parts, idx + 1);
    } else if (part === '*') {
      for (const k of Object.keys(obj)) delPath(obj[k], parts, idx + 1);
    } else if (part in obj) {
      delPath(obj[part], parts, idx + 1);
    }
  }
  const origParse = JSON.parse;
  JSON.parse = function() {
    const res = origParse.apply(this, arguments);
    if (res && typeof res === 'object') {
      if (needlePaths.length === 0 || needlePaths.every(np => hasPath(res, np))) {
        for (const pp of prunePaths) delPath(res, pp, 0);
      }
    }
    return res;
  };
})();""",
    ),
    (
        "json-prune-fetch-response.js",
        ["json-prune-fetch-response"],
        r"""(function() {
  const rawPrune = '{{1}}';
  const rawNeedle = '{{2}}';
  if (!rawPrune || rawPrune === '{{' + '1}}') return;
  const prunePaths = rawPrune.split(/\s+/).filter(Boolean).map(p => p.split('.'));
  const needlePaths = rawNeedle && rawNeedle !== '{{' + '2}}' ? rawNeedle.split(/\s+/).filter(Boolean).map(p => p.split('.')) : [];
  function hasPath(obj, parts) {
    let cur = obj;
    for (const part of parts) {
      if (cur == null || typeof cur !== 'object' || !(part in cur)) return false;
      cur = cur[part];
    }
    return true;
  }
  function delPath(obj, parts, idx) {
    if (obj == null || typeof obj !== 'object') return;
    const part = parts[idx];
    if (idx === parts.length - 1) {
      if (part in obj) delete obj[part];
      return;
    }
    if (part === '[]' && Array.isArray(obj)) {
      for (const item of obj) delPath(item, parts, idx + 1);
    } else if (part in obj) {
      delPath(obj[part], parts, idx + 1);
    }
  }
  const origFetch = window.fetch;
  if (typeof origFetch !== 'function') return;
  window.fetch = function() {
    return origFetch.apply(this, arguments).then(res => {
      if (!res || !res.ok) return res;
      const ct = (res.headers.get('content-type') || '').toLowerCase();
      if (!ct.includes('json')) return res;
      const clone = res.clone();
      return clone.json().then(data => {
        if (!data || typeof data !== 'object') return res;
        if (needlePaths.length > 0 && !needlePaths.every(np => hasPath(data, np))) return res;
        for (const pp of prunePaths) delPath(data, pp, 0);
        const headers = new Headers(res.headers);
        headers.delete('content-encoding');
        headers.delete('content-length');
        const patched = new Response(JSON.stringify(data), { status: res.status, statusText: res.statusText, headers });
        try { Object.defineProperty(patched, 'url', { value: res.url }); } catch (_) {}
        return patched;
      }).catch(() => res);
    });
  };
})();""",
    ),
    (
        "nowoif.js",
        ["no-window-open-if.js", "window.open-defuser.js", "nowoif"],
        r"""(function() {
  const raw = '{{1}}';
  const hasPattern = raw && raw !== '{{' + '1}}';
  const invert = hasPattern && raw.startsWith('!');
  const pat = invert ? raw.slice(1) : raw;
  const re = hasPattern ? (pat.startsWith('/') && pat.lastIndexOf('/') > 0
    ? new RegExp(pat.slice(1, pat.lastIndexOf('/')), pat.slice(pat.lastIndexOf('/') + 1))
    : new RegExp(pat.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))) : null;
  const origOpen = window.open;
  if (typeof origOpen !== 'function') return;
  window.open = function(url) {
    const u = String(url || '');
    const matched = re ? re.test(u) : true;
    if (invert ? !matched : matched) return null;
    return origOpen.apply(this, arguments);
  };
})();""",
    ),
    (
        "addEventListener-defuser.js",
        ["aeld.js", "prevent-addEventListener.js", "aeld"],
        r"""(function() {
  const tRaw = '{{1}}';
  const pRaw = '{{2}}';
  const toRe = (s) => {
    if (!s || s.startsWith('{{')) return null;
    if (s.startsWith('/') && s.lastIndexOf('/') > 0) {
      return new RegExp(s.slice(1, s.lastIndexOf('/')), s.slice(s.lastIndexOf('/') + 1));
    }
    return new RegExp(s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  };
  const tRe = toRe(tRaw);
  const pRe = toRe(pRaw);
  const orig = EventTarget.prototype.addEventListener;
  EventTarget.prototype.addEventListener = function(type, listener) {
    try {
      if ((!tRe || tRe.test(String(type))) && (!pRe || pRe.test(String(listener)))) {
        return;
      }
    } catch (_) {}
    return orig.apply(this, arguments);
  };
})();""",
    ),
    (
        "no-setTimeout-if.js",
        ["nostif.js", "setTimeout-defuser.js", "nostif"],
        r"""(function() {
  const needle = '{{1}}';
  const delayStr = '{{2}}';
  const re = needle && !needle.startsWith('{{')
    ? (needle.startsWith('/') && needle.lastIndexOf('/') > 0
        ? new RegExp(needle.slice(1, needle.lastIndexOf('/')), needle.slice(needle.lastIndexOf('/') + 1))
        : new RegExp(needle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')))
    : null;
  const matchDelay = delayStr && !delayStr.startsWith('{{') ? parseInt(delayStr, 10) : NaN;
  const orig = window.setTimeout;
  window.setTimeout = function(fn, delay) {
    try {
      if ((!re || re.test(String(fn))) && (Number.isNaN(matchDelay) || Number(delay) === matchDelay)) {
        return 0;
      }
    } catch (_) {}
    return orig.apply(this, arguments);
  };
})();""",
    ),
    (
        "no-setInterval-if.js",
        ["nosiif.js", "setInterval-defuser.js", "nosiif"],
        r"""(function() {
  const needle = '{{1}}';
  const delayStr = '{{2}}';
  const re = needle && !needle.startsWith('{{')
    ? (needle.startsWith('/') && needle.lastIndexOf('/') > 0
        ? new RegExp(needle.slice(1, needle.lastIndexOf('/')), needle.slice(needle.lastIndexOf('/') + 1))
        : new RegExp(needle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')))
    : null;
  const matchDelay = delayStr && !delayStr.startsWith('{{') ? parseInt(delayStr, 10) : NaN;
  const orig = window.setInterval;
  window.setInterval = function(fn, delay) {
    try {
      if ((!re || re.test(String(fn))) && (Number.isNaN(matchDelay) || Number(delay) === matchDelay)) {
        return 0;
      }
    } catch (_) {}
    return orig.apply(this, arguments);
  };
})();""",
    ),
    (
        "no-fetch-if.js",
        ["prevent-fetch.js", "no-fetch-if"],
        r"""(function() {
  const raw = '{{1}}';
  if (!raw || raw.startsWith('{{')) return;
  const re = raw.startsWith('/') && raw.lastIndexOf('/') > 0
    ? new RegExp(raw.slice(1, raw.lastIndexOf('/')), raw.slice(raw.lastIndexOf('/') + 1))
    : new RegExp(raw.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const orig = window.fetch;
  if (typeof orig !== 'function') return;
  window.fetch = function(input) {
    const url = typeof input === 'string' ? input : (input && input.url) || '';
    if (re.test(url)) return Promise.resolve(new Response('', { status: 200 }));
    return orig.apply(this, arguments);
  };
})();""",
    ),
    (
        "no-xhr-if.js",
        ["prevent-xhr.js", "no-xhr-if"],
        r"""(function() {
  const raw = '{{1}}';
  if (!raw || raw.startsWith('{{')) return;
  const re = raw.startsWith('/') && raw.lastIndexOf('/') > 0
    ? new RegExp(raw.slice(1, raw.lastIndexOf('/')), raw.slice(raw.lastIndexOf('/') + 1))
    : new RegExp(raw.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const origOpen = XMLHttpRequest.prototype.open;
  const origSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function(method, url) {
    this.__nimbleBlockedXhr = re.test(String(url || ''));
    return origOpen.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function() {
    if (this.__nimbleBlockedXhr) return;
    return origSend.apply(this, arguments);
  };
})();""",
    ),
    (
        "noeval-if.js",
        ["prevent-eval-if.js", "noeval-if"],
        r"""(function() {
  const raw = '{{1}}';
  if (!raw || raw.startsWith('{{')) return;
  const re = raw.startsWith('/') && raw.lastIndexOf('/') > 0
    ? new RegExp(raw.slice(1, raw.lastIndexOf('/')), raw.slice(raw.lastIndexOf('/') + 1))
    : new RegExp(raw.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const origEval = window.eval;
  window.eval = function(code) {
    if (re.test(String(code))) return undefined;
    return origEval.apply(this, arguments);
  };
})();""",
    ),
    (
        "remove-attr.js",
        ["ra.js", "remove-attr", "ra"],
        r"""(function() {
  const attrs = '{{1}}'.split('|').filter(Boolean);
  const sel = '{{2}}';
  if (attrs.length === 0 || attrs[0].startsWith('{{')) return;
  const selector = sel && !sel.startsWith('{{') ? sel : attrs.map(a => '[' + a + ']').join(',');
  const clean = () => {
    try {
      document.querySelectorAll(selector).forEach(el => {
        for (const a of attrs) el.removeAttribute(a);
      });
    } catch (_) {}
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', clean, { once: true });
  } else {
    clean();
  }
})();""",
    ),
    (
        "remove-class.js",
        ["rc.js", "remove-class", "rc"],
        r"""(function() {
  const classes = '{{1}}'.split('|').filter(Boolean);
  const sel = '{{2}}';
  if (classes.length === 0 || classes[0].startsWith('{{')) return;
  const selector = sel && !sel.startsWith('{{') ? sel : classes.map(c => '.' + CSS.escape(c)).join(',');
  const clean = () => {
    try {
      document.querySelectorAll(selector).forEach(el => {
        for (const c of classes) el.classList.remove(c);
      });
    } catch (_) {}
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', clean, { once: true });
  } else {
    clean();
  }
})();""",
    ),
    (
        "bab-defuser.js",
        ["nobab.js", "prevent-bab.js", "nobab"],
        r"""(function() {
  const noop = function() {};
  const stub = { on: noop, onDetected: noop, onNotDetected: noop, setOption: noop, check: noop, emitEvent: noop, clearEvent: noop };
  for (const name of ['blockAdBlock', 'fuckAdBlock', 'sniffAdBlock']) {
    try {
      Object.defineProperty(window, name, { configurable: true, get: function() { return stub; }, set: noop });
    } catch (_) {}
  }
})();""",
    ),
]


def fetch_bytes(url: str) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=30) as resp:
        return resp.read()


def fetch_text(url: str) -> str:
    return fetch_bytes(url).decode("utf-8", errors="replace")


def write_gz(path: Path, payload: bytes) -> tuple[int, str]:
    compressed = gzip.compress(payload, compresslevel=9, mtime=0)
    path.write_bytes(compressed)
    digest = hashlib.sha256(compressed).hexdigest()
    return len(compressed), digest


def parse_ubo_redirect_index(src: str) -> list[tuple[str, list[str]]]:
    entries: list[tuple[str, list[str]]] = []
    block_re = re.compile(r"\[\s*'([^']+)'\s*,\s*\{(.*?)\}\s*\]", re.DOTALL)
    for m in block_re.finditer(src):
        name = m.group(1)
        body = m.group(2)
        if name.endswith(".html") and name in ("dom-inspector.html", "epicker-ui.html", "click2load.html"):
            continue
        aliases: list[str] = []
        alias_arr = re.search(r"alias\s*:\s*\[([^\]]*)\]", body)
        if alias_arr:
            aliases = re.findall(r"'([^']+)'", alias_arr.group(1))
        else:
            alias_str = re.search(r"alias\s*:\s*'([^']+)'", body)
            if alias_str:
                aliases = [alias_str.group(1)]
        entries.append((name, aliases))
    return entries


def build_combined_resources() -> list[dict]:
    by_name: dict[str, dict] = {}

    # 1. Fetch uBO web_accessible_resources (redirect stubs for $redirect / $redirect-rule)
    print(f"Fetching uBO redirect index <- {UBO_REDIRECT_INDEX_URL}", flush=True)
    idx_src = fetch_text(UBO_REDIRECT_INDEX_URL)
    war_entries = parse_ubo_redirect_index(idx_src)
    print(f"  Found {len(war_entries)} uBO redirect resources", flush=True)
    for name, aliases in war_entries:
        url = UBO_WAR_BASE_URL + name
        try:
            raw = fetch_bytes(url)
        except Exception as err:
            print(f"  Skipping uBO WAR {name}: {err}", flush=True)
            continue
        ext = Path(name).suffix.lower()
        mime = EXT_TO_MIME.get(ext, "text/plain")
        by_name[name] = {
            "name": name,
            "aliases": aliases,
            "kind": {"mime": mime},
            "content": base64.b64encode(raw).decode("ascii"),
            "dependencies": [],
            "permission": 0,
        }

    # 2. Add core uBO-compatible templated scriptlets
    for name, aliases, body in CORE_SCRIPTLETS:
        by_name[name] = {
            "name": name,
            "aliases": aliases,
            "kind": "template",
            "content": base64.b64encode(body.encode("utf-8")).decode("ascii"),
            "dependencies": [],
            "permission": 0,
        }

    # 3. Merge Brave's official dist/resources.json (SugarCoat, YouTube fixes, consent rejectors)
    print(f"Fetching Brave resources <- {BRAVE_RESOURCES_URL}", flush=True)
    brave_list = json.loads(fetch_text(BRAVE_RESOURCES_URL))
    if not isinstance(brave_list, list) or len(brave_list) < 20:
        raise RuntimeError("Unexpected Brave resources.json structure")
    for item in brave_list:
        name = item.get("name")
        if isinstance(name, str) and name:
            by_name[name] = item

    return sorted(by_name.values(), key=lambda r: r["name"])


def main() -> int:
    resources_only = "--resources-only" in sys.argv
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    manifest_path = OUT_DIR / "manifest.json"
    manifest: dict[str, object] = (
        json.loads(manifest_path.read_text(encoding="utf-8"))
        if resources_only and manifest_path.exists()
        else {}
    )
    manifest["updatedAt"] = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    if not resources_only:
        lists_meta: dict[str, object] = {}
        for entry in FILTER_LISTS:
            parts: list[str] = []
            rule_lines = 0
            for url in entry["urls"]:
                print(f"Fetching {entry['id']} <- {url}", flush=True)
                txt = fetch_text(url)
                parts.append(f"! Source: {url}\n{txt.strip()}\n")
            combined = "\n".join(parts)
            for line in combined.splitlines():
                s = line.strip()
                if s and not s.startswith("!") and not s.startswith("["):
                    rule_lines += 1
            out_path = OUT_DIR / entry["file"]
            gz_bytes, sha = write_gz(out_path, combined.encode("utf-8"))
            lists_meta[entry["id"]] = {
                "file": entry["file"],
                "urls": entry["urls"],
                "rawBytes": len(combined.encode("utf-8")),
                "gzBytes": gz_bytes,
                "sha256": sha,
                "approxRules": rule_lines,
            }
            print(
                f"  -> {entry['file']}: {rule_lines:,} rules, {gz_bytes / 1024:.1f} KiB gzip",
                flush=True,
            )
        manifest["lists"] = lists_meta

    combined_resources = build_combined_resources()
    res_bytes = json.dumps(combined_resources, separators=(",", ":")).encode("utf-8")
    out_path = OUT_DIR / "resources.json.gz"
    gz_bytes, sha = write_gz(out_path, res_bytes)
    manifest["resources"] = {
        "resources": {
            "file": "resources.json.gz",
            "count": len(combined_resources),
            "rawBytes": len(res_bytes),
            "gzBytes": gz_bytes,
            "sha256": sha,
        }
    }
    print(
        f"  -> resources.json.gz: {len(combined_resources)} resources, {gz_bytes / 1024:.1f} KiB gzip",
        flush=True,
    )

    manifest_path.write_text(
        json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    print(f"Wrote manifest to {manifest_path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
