// Nimble Shields v2 — Isolated-World Cosmetic, Procedural & Dynamic Class/ID Runner.
//
// Modeled directly on Brave Shields' two-pass cosmetic engine:
//   Pass 1: Applies domain-specific CSS selectors and evaluates adblock-rust procedural
//           filters (:has-text, :upward, :matches-css, :matches-attr, :matches-path,
//           :min-text-length, :xpath, :style, :remove, :remove-attr, :remove-class).
//   Pass 2: Batches newly observed DOM classes/IDs via a throttled MutationObserver
//           (with polling fallback under SPA mutation storms) and queries Rust's
//           `adblock::Engine::hidden_class_id_selectors()` over the isolated IPC bridge.
(function(cfg) {
  if (!cfg || typeof cfg !== 'object') return;
  const host = (location.hostname || '').toLowerCase();
  const hrefLower = (location.href || '').toLowerCase();

  // Never touch CAPTCHA / anti-bot verification frames or pages.
  const isCaptchaContext =
    /(?:^|\.)(?:challenges\.cloudflare\.com|recaptcha\.net|hcaptcha\.com|arkoselabs\.com|funcaptcha\.com|captcha-delivery\.com|datadome\.co|awswaf\.com|geetest\.com|mtcaptcha\.com|friendlycaptcha\.(?:com|eu))$/.test(host) ||
    ((host === 'google.com' || host.endsWith('.google.com')) && (location.pathname || '').toLowerCase().startsWith('/recaptcha')) ||
    hrefLower.indexOf('/cdn-cgi/challenge-platform') !== -1 ||
    hrefLower.indexOf('__cf_chl_') !== -1;
  if (isCaptchaContext) return;

  if (window.__nimbleCosmeticRunnerInstalled) return;
  window.__nimbleCosmeticRunnerInstalled = true;

  const STYLE_ID = '__nimble-shields-cosmetic-v2';
  const injectedSelectors = new Set();
  const seenClasses = new Set();
  const seenIds = new Set();
  const pendingClasses = new Set();
  const pendingIds = new Set();
  const MAX_SEEN_TOKENS = 12000;
  const MAX_BATCH_TOKENS = 120;

  let styleEl = null;
  function ensureStyleEl() {
    if (styleEl && styleEl.isConnected) return styleEl;
    const existing = document.getElementById(STYLE_ID);
    if (existing) {
      styleEl = existing;
      return styleEl;
    }
    const root = document.head || document.documentElement;
    if (!root) return null;
    const el = document.createElement('style');
    el.id = STYLE_ID;
    el.setAttribute('data-nimble-shields', '1');
    root.appendChild(el);
    styleEl = el;
    return styleEl;
  }

  function appendHideSelectors(selectors) {
    if (!Array.isArray(selectors) || selectors.length === 0) return;
    const fresh = [];
    for (let i = 0; i < selectors.length; i++) {
      const sel = selectors[i];
      if (typeof sel !== 'string' || !sel || injectedSelectors.has(sel)) continue;
      injectedSelectors.add(sel);
      fresh.push(sel);
    }
    if (fresh.length === 0) return;
    const el = ensureStyleEl();
    if (!el) return;
    // Chunk comma-separated selectors so one bad selector never invalidates the whole block.
    const CHUNK = 40;
    let css = '';
    for (let i = 0; i < fresh.length; i += CHUNK) {
      css += fresh.slice(i, i + CHUNK).join(',') + '{display:none !important;}\n';
    }
    el.appendChild(document.createTextNode(css));
  }

  function appendRawCss(cssText) {
    if (!cssText) return;
    const el = ensureStyleEl();
    if (!el) return;
    el.appendChild(document.createTextNode(cssText + '\n'));
  }

  // Expose callback for Rust to deliver dynamic hidden_class_id_selectors responses.
  window.__nimbleApplyCosmeticSelectors = function(selectors) {
    try { appendHideSelectors(selectors); } catch (_) {}
  };

  function postBridge(payload) {
    try {
      const wk = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nimbleShields;
      if (wk) {
        wk.postMessage(payload);
        return;
      }
      if (window.chrome && window.chrome.webview && typeof window.chrome.webview.postMessage === 'function') {
        window.chrome.webview.postMessage('__nimble_shields__:' + payload);
      }
    } catch (_) {}
  }

  // Pass 1a: Inject static domain-specific hide selectors & pure-CSS :style() rules.
  const initialHide = Array.isArray(cfg.hideSelectors) ? cfg.hideSelectors : [];
  const initialCss = typeof cfg.rawCss === 'string' ? cfg.rawCss : '';
  function applyInitialCss() {
    if (initialHide.length > 0) appendHideSelectors(initialHide);
    if (initialCss) appendRawCss(initialCss);
  }
  applyInitialCss();
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', applyInitialCss, { once: true });
  }

  // Pass 1b: Procedural cosmetic filter evaluator matching adblock-rust ProceduralOrActionFilter JSON.
  function parsePattern(raw) {
    if (typeof raw !== 'string') return null;
    if (raw.length >= 2 && raw.startsWith('/')) {
      const lastSlash = raw.lastIndexOf('/');
      if (lastSlash > 0) {
        try {
          return new RegExp(raw.slice(1, lastSlash), raw.slice(lastSlash + 1));
        } catch (_) {
          return null;
        }
      }
    }
    return raw;
  }

  function testPattern(pat, text) {
    if (pat === null) return false;
    if (pat instanceof RegExp) return pat.test(text);
    return text.indexOf(pat) !== -1;
  }

  function parseProceduralRules(rawList) {
    const out = [];
    if (!Array.isArray(rawList)) return out;
    for (let i = 0; i < rawList.length; i++) {
      try {
        const obj = typeof rawList[i] === 'string' ? JSON.parse(rawList[i]) : rawList[i];
        if (obj && Array.isArray(obj.selector) && obj.selector.length > 0) {
          out.push(obj);
        }
      } catch (_) {}
    }
    return out;
  }

  const proceduralRules = parseProceduralRules(cfg.proceduralActions);

  function evalProceduralRule(rule) {
    const ops = rule.selector;
    let nodes = [document];
    for (let i = 0; i < ops.length; i++) {
      const op = ops[i];
      if (!op || !op.type) return;
      const arg = typeof op.arg === 'string' ? op.arg : '';
      const next = [];
      const seen = new Set();

      if (op.type === 'css-selector') {
        for (const n of nodes) {
          if (!n || typeof n.querySelectorAll !== 'function') continue;
          try {
            const matched = n.querySelectorAll(arg);
            for (const m of matched) {
              if (!seen.has(m)) { seen.add(m); next.push(m); }
            }
          } catch (_) {}
        }
      } else if (op.type === 'has-text') {
        const pat = parsePattern(arg);
        for (const n of nodes) {
          if (n && n.nodeType === 1 && testPattern(pat, n.textContent || '')) {
            next.push(n);
          }
        }
      } else if (op.type === 'min-text-length') {
        const minLen = parseInt(arg, 10) || 0;
        for (const n of nodes) {
          if (n && n.nodeType === 1 && (n.textContent || '').trim().length >= minLen) {
            next.push(n);
          }
        }
      } else if (op.type === 'matches-path') {
        const pat = parsePattern(arg);
        const pathAndQuery = (location.pathname || '') + (location.search || '');
        if (!testPattern(pat, pathAndQuery)) return;
        for (const n of nodes) next.push(n);
      } else if (op.type === 'matches-attr') {
        const eqIdx = arg.indexOf('=');
        const attrName = (eqIdx === -1 ? arg : arg.slice(0, eqIdx)).trim().replace(/^["']|["']$/g, '');
        const attrValPat = eqIdx === -1 ? null : parsePattern(arg.slice(eqIdx + 1).trim().replace(/^["']|["']$/g, ''));
        for (const n of nodes) {
          if (!n || n.nodeType !== 1 || !n.hasAttribute || !n.hasAttribute(attrName)) continue;
          if (attrValPat === null || testPattern(attrValPat, n.getAttribute(attrName) || '')) {
            next.push(n);
          }
        }
      } else if (op.type === 'matches-css' || op.type === 'matches-css-before' || op.type === 'matches-css-after') {
        const colon = arg.indexOf(':');
        if (colon === -1) return;
        const prop = arg.slice(0, colon).trim();
        const valPat = parsePattern(arg.slice(colon + 1).trim());
        const pseudo = op.type === 'matches-css-before' ? '::before' : op.type === 'matches-css-after' ? '::after' : null;
        for (const n of nodes) {
          if (!n || n.nodeType !== 1) continue;
          try {
            const val = window.getComputedStyle(n, pseudo).getPropertyValue(prop);
            if (testPattern(valPat, val || '')) next.push(n);
          } catch (_) {}
        }
      } else if (op.type === 'upward') {
        const depth = /^\d+$/.test(arg) ? parseInt(arg, 10) : 0;
        for (const n of nodes) {
          if (!n || n.nodeType !== 1) continue;
          let target = null;
          if (depth > 0) {
            let cur = n;
            for (let d = 0; d < depth && cur; d++) cur = cur.parentElement;
            target = cur;
          } else if (arg) {
            try { target = n.parentElement ? n.parentElement.closest(arg) : null; } catch (_) {}
          }
          if (target && target !== document.body && target !== document.documentElement && !seen.has(target)) {
            seen.add(target);
            next.push(target);
          }
        }
      } else if (op.type === 'xpath') {
        for (const n of nodes) {
          try {
            const snap = document.evaluate(arg, n, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
            for (let k = 0; k < snap.snapshotLength; k++) {
              const item = snap.snapshotItem(k);
              if (item && item.nodeType === 1 && !seen.has(item)) {
                seen.add(item);
                next.push(item);
              }
            }
          } catch (_) {}
        }
      } else {
        return;
      }

      nodes = next;
      if (nodes.length === 0) return;
    }

    const action = rule.action;
    for (const el of nodes) {
      if (!el || el.nodeType !== 1 || el === document.body || el === document.documentElement) continue;
      if (!action) {
        if (el.style && el.style.getPropertyValue('display') !== 'none') {
          el.style.setProperty('display', 'none', 'important');
        }
      } else if (action.type === 'remove') {
        try { el.remove(); } catch (_) {}
      } else if (action.type === 'style' && typeof action.arg === 'string') {
        const decls = action.arg.split(';');
        for (const decl of decls) {
          const idx = decl.indexOf(':');
          if (idx === -1) continue;
          const prop = decl.slice(0, idx).trim();
          let val = decl.slice(idx + 1).trim();
          let prio = '';
          if (val.toLowerCase().endsWith('!important')) {
            prio = 'important';
            val = val.slice(0, -10).trim();
          }
          if (prop && val) {
            try { el.style.setProperty(prop, val, prio); } catch (_) {}
          }
        }
      } else if (action.type === 'remove-attr' && typeof action.arg === 'string') {
        try { el.removeAttribute(action.arg); } catch (_) {}
      } else if (action.type === 'remove-class' && typeof action.arg === 'string') {
        try { el.classList.remove(action.arg); } catch (_) {}
      }
    }
  }

  function runProceduralPass() {
    if (proceduralRules.length === 0 || !document.body) return;
    for (let i = 0; i < proceduralRules.length; i++) {
      try { evalProceduralRule(proceduralRules[i]); } catch (_) {}
    }
  }

  // Pass 2: Dynamic generic class/id collector + throttled MutationObserver (with storm fallback).
  const enableGenericHiding = !cfg.generichide && cfg.dynamicGeneric !== false;
  let flushSeq = 0;
  let flushTimer = 0;
  let procTimer = 0;
  let stormCount = 0;
  let stormWindowStart = Date.now();
  let pollingFallback = false;

  function isSafeToken(tok) {
    if (!tok || tok.length > 96) return false;
    for (let i = 0; i < tok.length; i++) {
      const c = tok.charCodeAt(i);
      if (c < 0x21 || c > 0x7e) return false;
    }
    return true;
  }

  function collectNodeTokens(node) {
    if (!enableGenericHiding || !node || node.nodeType !== 1) return;
    if (seenIds.size < MAX_SEEN_TOKENS) {
      const id = node.id;
      if (typeof id === 'string' && id && !seenIds.has(id) && isSafeToken(id)) {
        seenIds.add(id);
        pendingIds.add(id);
      }
    }
    if (seenClasses.size < MAX_SEEN_TOKENS && node.classList && node.classList.length > 0) {
      const list = node.classList;
      for (let i = 0; i < list.length; i++) {
        const cls = list[i];
        if (cls && !seenClasses.has(cls) && isSafeToken(cls)) {
          seenClasses.add(cls);
          pendingClasses.add(cls);
          if (seenClasses.size >= MAX_SEEN_TOKENS) break;
        }
      }
    }
  }

  function scanSubtreeTokens(root) {
    if (!enableGenericHiding || !root || root.nodeType !== 1) return;
    collectNodeTokens(root);
    const descendants = root.querySelectorAll ? root.querySelectorAll('[class],[id]') : [];
    const limit = Math.min(descendants.length, 1500);
    for (let i = 0; i < limit; i++) {
      collectNodeTokens(descendants[i]);
    }
  }

  function flushTokens() {
    flushTimer = 0;
    if (!enableGenericHiding || (pendingClasses.size === 0 && pendingIds.size === 0)) return;
    const classes = [];
    for (const c of pendingClasses) {
      classes.push(c);
      pendingClasses.delete(c);
      if (classes.length >= MAX_BATCH_TOKENS) break;
    }
    const ids = [];
    for (const id of pendingIds) {
      ids.push(id);
      pendingIds.delete(id);
      if (ids.length >= MAX_BATCH_TOKENS) break;
    }
    if (classes.length > 0 || ids.length > 0) {
      flushSeq += 1;
      postBridge('cosmetic:' + JSON.stringify({ seq: flushSeq, classes, ids }));
    }
    if (pendingClasses.size > 0 || pendingIds.size > 0) {
      flushTimer = window.setTimeout(flushTokens, 160);
    }
  }

  function scheduleFlush(delayMs) {
    if (!flushTimer && (pendingClasses.size > 0 || pendingIds.size > 0)) {
      flushTimer = window.setTimeout(flushTokens, delayMs);
    }
  }

  function scheduleProcedural(delayMs) {
    if (!procTimer && proceduralRules.length > 0) {
      procTimer = window.setTimeout(function() {
        procTimer = 0;
        runProceduralPass();
      }, delayMs);
    }
  }

  let observer = null;
  function startObserver() {
    const root = document.documentElement;
    if (!root) return;
    if (enableGenericHiding) {
      scanSubtreeTokens(root);
      flushTokens();
    }
    if (proceduralRules.length > 0) {
      runProceduralPass();
    }
    if (!enableGenericHiding && proceduralRules.length === 0) return;

    observer = new MutationObserver(function(mutations) {
      const now = Date.now();
      if (now - stormWindowStart > 2000) {
        stormWindowStart = now;
        stormCount = 0;
      }
      stormCount += mutations.length;
      if (stormCount > 2500 && !pollingFallback) {
        // Brave-style storm circuit breaker: switch temporarily to throttled polling.
        pollingFallback = true;
        observer.disconnect();
        window.setTimeout(function() {
          pollingFallback = false;
          stormCount = 0;
          if (document.documentElement) {
            scanSubtreeTokens(document.documentElement);
            scheduleFlush(200);
            scheduleProcedural(250);
            try {
              observer.observe(document.documentElement, {
                childList: true,
                subtree: true,
                attributes: enableGenericHiding,
                attributeFilter: enableGenericHiding ? ['class', 'id'] : undefined,
              });
            } catch (_) {}
          }
        }, 1200);
        return;
      }

      if (enableGenericHiding) {
        for (let i = 0; i < mutations.length; i++) {
          const m = mutations[i];
          if (m.type === 'attributes') {
            collectNodeTokens(m.target);
          } else if (m.addedNodes && m.addedNodes.length > 0) {
            for (let j = 0; j < m.addedNodes.length; j++) {
              const n = m.addedNodes[j];
              if (n.nodeType === 1) scanSubtreeTokens(n);
            }
          }
        }
        scheduleFlush(180);
      }
      if (proceduralRules.length > 0) {
        scheduleProcedural(220);
      }
    });

    try {
      observer.observe(root, {
        childList: true,
        subtree: true,
        attributes: enableGenericHiding,
        attributeFilter: enableGenericHiding ? ['class', 'id'] : undefined,
      });
    } catch (_) {}
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', startObserver, { once: true });
  } else {
    startObserver();
  }
})
