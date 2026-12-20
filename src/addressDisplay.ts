/**
 * Trusted address bar & origin display formatter (Phase 5 UI spoofing defenses).
 *
 * Guarantees:
 * - Always derives the displayed hostname from WHATWG URL ASCII/punycode parsing
 *   (`parsed.hostname`), so mixed-script / Cyrillic / Greek / confusable IDNs are
 *   always shown in unambiguous ASCII punycode (`xn--...`).
 * - Strips `@` userinfo (`username`/`password`) from non-editing display so
 *   `https://accounts.google.com:443@evil.example/login` cannot hide `evil.example`.
 * - Strips ASCII control characters (`0x00..0x1F`, `0x7F..0x9F`) and Unicode
 *   Bidi / RTL override / zero-width spoofing characters (`U+202A..U+202E`,
 *   `U+2066..U+2069`, `U+200B..U+200F`, `U+061C`, `U+FEFF`).
 * - Left-truncates overly long deceptive subdomain chains so the true registrable
 *   host tail and explicit port always remain visible, and bounds overly long paths.
 * - Prefers committed navigation URL & security state when a page is already
 *   rendered and a new navigation is still provisional/loading.
 */

import type { ConnectionSecurity, ShellSnapshot } from "./types.ts";

const SPOOF_CONTROL_AND_BIDI_RE =
  /[\u0000-\u001f\u007f-\u009f\u061c\u200b-\u200f\u202a-\u202e\u2066-\u2069\ufeff]/g;

const MAX_DISPLAY_HOST_CHARS = 64;
const DEFAULT_MAX_DISPLAY_CHARS = 120;

export interface TrustedAddressDisplay {
  /** Safe display string shown in the address bar when not focused/editing. */
  displayText: string;
  /** Full sanitized URL shown when the user focuses the address bar to edit/copy. */
  editText: string;
  /** Canonical ASCII origin (`scheme://ascii-host[:port]`) for badges & fullscreen hints. */
  originDisplay: string;
  /** ASCII/punycode hostname (`xn--...` for IDNs), or empty string if non-hierarchical. */
  asciiHost: string;
  /** Explicit non-default port if present. */
  port: string;
  /** True when any hostname label is punycode (`xn--`). */
  isPunycode: boolean;
  /** True when `@` userinfo was present and stripped from the displayed address. */
  hadUserinfo: boolean;
  /** True when the hostname or path was truncated to keep the true origin visible. */
  truncated: boolean;
}

/** Removes control characters, whitespace newlines, and Unicode Bidi/RTL overrides. */
export function stripSpoofingChars(raw: string): string {
  return raw.replace(SPOOF_CONTROL_AND_BIDI_RE, "");
}

/**
 * Left-truncates an excessively long hostname so the registrable domain tail
 * (the rightmost labels) is never pushed off-screen by deceptive prefix subdomains
 * like `www.paypal.com.verify.account.security.session-...evil.example`.
 */
function formatVisibleAsciiHost(asciiHost: string, maxChars = MAX_DISPLAY_HOST_CHARS): {
  host: string;
  truncated: boolean;
} {
  if (asciiHost.length <= maxChars) {
    return { host: asciiHost, truncated: false };
  }
  const labels = asciiHost.split(".");
  if (labels.length >= 2) {
    // Always preserve at least the rightmost 2 labels (e.g. `evil.example`), and
    // include additional right-hand labels that fit within `maxChars`.
    const kept: string[] = [];
    let totalLen = 0;
    for (let i = labels.length - 1; i >= 0; i -= 1) {
      const label = labels[i];
      const added = kept.length === 0 ? label.length : label.length + 1;
      if (kept.length >= 2 && totalLen + added + 1 > maxChars) {
        break;
      }
      kept.unshift(label);
      totalLen += added;
    }
    const tail = kept.join(".");
    if (tail.length < asciiHost.length) {
      return { host: `…${tail}`, truncated: true };
    }
  }
  const sliceLen = Math.max(16, maxChars - 1);
  return { host: `…${asciiHost.slice(-sliceLen)}`, truncated: true };
}

/**
 * Formats any raw URL into a spoof-resistant trusted address display structure.
 */
export function formatTrustedAddressDisplay(
  rawUrl: string,
  options: { maxDisplayChars?: number; maxHostChars?: number } = {},
): TrustedAddressDisplay {
  const maxDisplayChars = Math.max(48, options.maxDisplayChars ?? DEFAULT_MAX_DISPLAY_CHARS);
  const maxHostChars = Math.max(24, options.maxHostChars ?? MAX_DISPLAY_HOST_CHARS);
  const cleaned = stripSpoofingChars(rawUrl).trim();

  if (!cleaned) {
    return {
      displayText: "",
      editText: "",
      originDisplay: "",
      asciiHost: "",
      port: "",
      isPunycode: false,
      hadUserinfo: false,
      truncated: false,
    };
  }

  let parsed: URL | null = null;
  try {
    parsed = new URL(cleaned);
  } catch {
    parsed = null;
  }

  if (!parsed || (parsed.protocol !== "http:" && parsed.protocol !== "https:")) {
    const truncated = cleaned.length > maxDisplayChars;
    const displayText = truncated ? `${cleaned.slice(0, maxDisplayChars - 1)}…` : cleaned;
    return {
      displayText,
      editText: cleaned,
      originDisplay: displayText,
      asciiHost: parsed?.hostname ?? "",
      port: parsed?.port ?? "",
      isPunycode: Boolean(parsed?.hostname.split(".").some((l) => l.startsWith("xn--"))),
      hadUserinfo: Boolean(parsed && (parsed.username || parsed.password)),
      truncated,
    };
  }

  // WHATWG `URL.hostname` is strictly normalized to ASCII / punycode (`xn--...`) for IDNs.
  const asciiHost = stripSpoofingChars(parsed.hostname).toLowerCase();
  const port = parsed.port;
  const isPunycode = asciiHost.split(".").some((label) => label.startsWith("xn--"));
  const hadUserinfo = parsed.username.length > 0 || parsed.password.length > 0;

  const hostWithPort = port ? `${asciiHost}:${port}` : asciiHost;
  const originDisplay = `${parsed.protocol}//${hostWithPort}`;

  // Build safe editable URL (always ASCII host + port, stripped of Bidi/control chars;
  // omit userinfo when empty and never reintroduce raw Unicode homograph hosts).
  const safePath = stripSpoofingChars(`${parsed.pathname}${parsed.search}${parsed.hash}`);
  const editText = `${originDisplay}${safePath}`;

  const { host: visibleHost, truncated: hostTruncated } = formatVisibleAsciiHost(
    asciiHost,
    maxHostChars,
  );
  const visibleOrigin = `${parsed.protocol}//${port ? `${visibleHost}:${port}` : visibleHost}`;

  // Strip trailing bare "/" on root URLs only if there is no query/hash, keeping origin clear.
  const suffix = safePath === "/" ? "" : safePath;
  const budgetForSuffix = Math.max(0, maxDisplayChars - visibleOrigin.length);
  let visibleSuffix = suffix;
  let pathTruncated = false;
  if (suffix.length > budgetForSuffix) {
    pathTruncated = true;
    visibleSuffix =
      budgetForSuffix >= 4 ? `${suffix.slice(0, budgetForSuffix - 1)}…` : "";
  }

  return {
    displayText: `${visibleOrigin}${visibleSuffix}`,
    editText,
    originDisplay,
    asciiHost,
    port,
    isPunycode,
    hadUserinfo,
    truncated: hostTruncated || pathTruncated,
  };
}

/**
 * Resolves the authoritative identity URL and security badge state from a `ShellSnapshot`.
 *
 * Prevents provisional-navigation spoofing (e.g. an attacker page navigating to
 * `https://bank.example:81/` that stalls while the attacker's page remains visible):
 * while a navigation is still loading and a prior `committedUrl` is rendered on screen,
 * the displayed origin and security badge stay anchored to the committed document until
 * the new navigation commits.
 */
export function resolveAuthoritativeWebIdentity(state: ShellSnapshot): {
  rawUrl: string;
  security: ConnectionSecurity;
  isProvisional: boolean;
} {
  const nav = state.navigation;
  const activeTab = state.tabs.find((t) => t.id === state.activeTab);
  const committed = activeTab?.committedUrl?.trim() || null;

  if (nav.isLoading && committed && committed !== nav.url) {
    // Still rendering the previously committed document — do not show the provisional
    // target's origin or a false "secure" badge until commit.
    let committedSecurity: ConnectionSecurity = nav.security;
    try {
      const parsed = new URL(committed);
      if (parsed.protocol === "http:") {
        const h = parsed.hostname.toLowerCase();
        committedSecurity =
          h === "localhost" || h === "127.0.0.1" || h === "[::1]" ? "local" : "insecure";
      } else if (parsed.protocol === "https:") {
        committedSecurity = nav.security === "tls-error" ? "tls-error" : "secure";
      } else {
        committedSecurity = "neutral";
      }
    } catch {
      committedSecurity = "neutral";
    }
    return { rawUrl: committed, security: committedSecurity, isProvisional: true };
  }

  if (nav.isLoading && !committed && nav.security === "secure") {
    // Never show a "secure" state before the first HTTPS document actually commits.
    return { rawUrl: nav.url, security: "neutral", isProvisional: true };
  }

  return { rawUrl: nav.url, security: nav.security, isProvisional: false };
}
