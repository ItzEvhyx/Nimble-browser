import assert from "node:assert/strict";
import test from "node:test";
import {
  formatTrustedAddressDisplay,
  resolveAuthoritativeWebIdentity,
  stripSpoofingChars,
} from "../src/addressDisplay.ts";
import {
  isAllowedGoogleFontStylesheetUrl,
  sanitizeCustomFontFamily,
} from "../src/extensions/bettermarks/fonts.ts";
import {
  isSafeBetterMarksBackgroundValue,
  isSafeRasterImageDataUrl,
} from "../src/extensions/bettermarks/logic.ts";
import {
  isExtensionAccessibleWebUrl,
  isValidRpcRequestEnvelope,
  isWebTabAccessibleToExtensions,
} from "../src/extensions/bridge.ts";
import type { ShellSnapshot } from "../src/types.ts";

// Phase 11 deterministic functional/property regression tests using harmless synthetic
// fixtures and explicit boundary assertions. Distinct from continuous coverage-guided fuzzing.

test("parser contracts (URL display): preserves ordinary valid URLs and enforces deterministic host/length boundaries", () => {
  const ordinaryValid = [
    {
      input: "https://docs.example.org/guide/getting-started?page=2&lang=en#overview",
      origin: "https://docs.example.org",
      asciiHost: "docs.example.org",
      port: "",
      isPunycode: false,
      hadUserinfo: false,
    },
    {
      input: "http://localhost:5173/workspace?tab=settings",
      origin: "http://localhost:5173",
      asciiHost: "localhost",
      port: "5173",
      isPunycode: false,
      hadUserinfo: false,
    },
    {
      input: "http://127.0.0.1:8080/api/status",
      origin: "http://127.0.0.1:8080",
      asciiHost: "127.0.0.1",
      port: "8080",
      isPunycode: false,
      hadUserinfo: false,
    },
    {
      input: "http://[::1]:3000/health",
      origin: "http://[::1]:3000",
      asciiHost: "[::1]",
      port: "3000",
      isPunycode: false,
      hadUserinfo: false,
    },
    {
      input: "https://sub.example.com:8443/",
      origin: "https://sub.example.com:8443",
      asciiHost: "sub.example.com",
      port: "8443",
      isPunycode: false,
      hadUserinfo: false,
    },
  ];

  for (const item of ordinaryValid) {
    const res = formatTrustedAddressDisplay(item.input);
    assert.equal(res.originDisplay, item.origin, `origin mismatch for ${item.input}`);
    assert.equal(res.asciiHost, item.asciiHost, `host mismatch for ${item.input}`);
    assert.equal(res.port, item.port, `port mismatch for ${item.input}`);
    assert.equal(res.isPunycode, item.isPunycode);
    assert.equal(res.hadUserinfo, item.hadUserinfo);
    assert.equal(res.truncated, false, `ordinary URL should not truncate: ${item.input}`);
  }

  // Boundary check around default maxHostChars (64): 64-char host stays intact; 65-char host left-truncates.
  const exact64Host = `${"a".repeat(52)}.example.org`; // 52 + 12 = 64
  assert.equal(exact64Host.length, 64);
  const res64 = formatTrustedAddressDisplay(`https://${exact64Host}/`);
  assert.equal(res64.truncated, false);
  assert.equal(res64.displayText, `https://${exact64Host}`);

  const over65Host = `${"a".repeat(53)}.example.org`; // 65 chars
  assert.equal(over65Host.length, 65);
  const res65 = formatTrustedAddressDisplay(`https://${over65Host}/`);
  assert.equal(res65.truncated, true);
  assert.ok(res65.displayText.endsWith("example.org"), "registrable tail must stay visible");
  assert.ok(res65.displayText.includes("…"), "truncated host must include ellipsis");

  // Boundary check around maxDisplayChars (120 default): long query path truncates while origin remains intact.
  const longPath = `https://example.org/${"p".repeat(150)}`;
  const resLongPath = formatTrustedAddressDisplay(longPath);
  assert.equal(resLongPath.truncated, true);
  assert.ok(resLongPath.displayText.startsWith("https://example.org/"));
  assert.ok(resLongPath.displayText.length <= 120);
  assert.equal(resLongPath.editText, longPath);

  // Userinfo stripping and IDN ASCII punycode preservation.
  const withUserinfo = formatTrustedAddressDisplay("https://alice:token@app.example.org/home");
  assert.equal(withUserinfo.hadUserinfo, true);
  assert.equal(withUserinfo.displayText, "https://app.example.org/home");
  assert.equal(withUserinfo.editText, "https://app.example.org/home");

  const idn = formatTrustedAddressDisplay("https://münchen.example.org/docs");
  assert.equal(idn.isPunycode, true);
  assert.equal(idn.asciiHost, "xn--mnchen-3ya.example.org");
  assert.equal(idn.originDisplay, "https://xn--mnchen-3ya.example.org");

  // Harmless control/Bidi characters stripped deterministically, empty input returns empty record.
  assert.equal(stripSpoofingChars("docs\u202e.example\u200b.org\u0000"), "docs.example.org");
  const empty = formatTrustedAddressDisplay("   \u200b\u0000  ");
  assert.equal(empty.displayText, "");
  assert.equal(empty.originDisplay, "");

  // Provisional navigation preserves committed identity until commit.
  const snapshot = {
    activeTab: 1,
    tabs: [{ id: 1, committedUrl: "http://example.org/current", url: "https://other.example/loading" }],
    navigation: { url: "https://other.example/loading", security: "secure", isLoading: true },
  } as unknown as ShellSnapshot;
  const resolved = resolveAuthoritativeWebIdentity(snapshot);
  assert.equal(resolved.isProvisional, true);
  assert.equal(resolved.rawUrl, "http://example.org/current");
  assert.equal(resolved.security, "insecure");
});

test("parser contracts (HTML/CSS/fonts): exact length bounds and valid/invalid schema rules", () => {
  // Exact 64-char font family boundary accepted; 65-char rejected.
  const family64 = "A".repeat(64);
  const family65 = "A".repeat(65);
  assert.equal(sanitizeCustomFontFamily(family64), family64);
  assert.equal(sanitizeCustomFontFamily(family65), null);
  assert.equal(sanitizeCustomFontFamily("  DM   Sans  "), "DM Sans");
  assert.equal(sanitizeCustomFontFamily("Source-Code Pro 3"), "Source-Code Pro 3");
  assert.equal(sanitizeCustomFontFamily(""), null);
  assert.equal(sanitizeCustomFontFamily("   "), null);
  assert.equal(sanitizeCustomFontFamily("-LeadingHyphen"), null);
  assert.equal(sanitizeCustomFontFamily("Font;Name"), null);
  assert.equal(sanitizeCustomFontFamily("Font{Name}"), null);
  assert.equal(sanitizeCustomFontFamily("Font'Name"), null);

  // Exact 512-char Google Fonts stylesheet URL boundary accepted; 513-char rejected.
  const baseFontUrl = "https://fonts.googleapis.com/css2?family=";
  const valid512 = `${baseFontUrl}${"A".repeat(512 - baseFontUrl.length)}`;
  const over513 = `${baseFontUrl}${"A".repeat(513 - baseFontUrl.length)}`;
  assert.equal(valid512.length, 512);
  assert.equal(over513.length, 513);
  assert.equal(isAllowedGoogleFontStylesheetUrl(valid512), true);
  assert.equal(isAllowedGoogleFontStylesheetUrl(over513), false);

  // Ordinary valid Google Fonts URLs accepted; wrong origin/path/scheme/userinfo/fragment/empty family rejected.
  assert.equal(
    isAllowedGoogleFontStylesheetUrl("https://fonts.googleapis.com/css2?family=DM+Sans:wght@400;700&display=swap"),
    true,
  );
  for (const invalidUrl of [
    "",
    "http://fonts.googleapis.com/css2?family=Inter",
    "https://fonts.googleapis.com:8443/css2?family=Inter",
    "https://fonts.googleapis.com/css?family=Inter",
    "https://fonts.googleapis.com/css2?family=",
    "https://fonts.googleapis.com/css2?display=swap",
    "https://fonts.googleapis.com/css2?family=Inter#frag",
    "https://user:pass@fonts.googleapis.com/css2?family=Inter",
    "https://fonts.example.org/css2?family=Inter",
  ]) {
    assert.equal(
      isAllowedGoogleFontStylesheetUrl(invalidUrl),
      false,
      `expected font URL rejection for ${invalidUrl}`,
    );
  }

  // Raster image data URLs and background values preserve valid inputs and reject SVG/remote/CSS delimiters.
  for (const validRaster of [
    "data:image/png;base64,iVBORw0KGgo=",
    "data:image/jpeg;base64,/9j/4AAQ",
    "data:image/webp;base64,UklGRh4AAABXRUJQ",
    "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7",
  ]) {
    assert.equal(isSafeRasterImageDataUrl(validRaster), true);
  }
  for (const invalidRaster of [
    "",
    "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=",
    "data:text/plain;base64,aGVsbG8=",
    "https://example.org/bg.png",
  ]) {
    assert.equal(isSafeRasterImageDataUrl(invalidRaster), false);
  }

  for (const validBg of [
    "#1e293b",
    "linear-gradient(120deg, #0f172a, #1e293b)",
    "url('data:image/png;base64,iVBORw0KGgo=') center/cover no-repeat",
  ]) {
    assert.equal(isSafeBetterMarksBackgroundValue(validBg), true);
  }
  for (const invalidBg of [
    "https://example.org/remote.png",
    "http://example.org/remote.png",
    "data:image/svg+xml;base64,PHN2Zz4=",
    "#111111; color: red",
    "#111111 { color: red }",
  ]) {
    assert.equal(isSafeBetterMarksBackgroundValue(invalidBg), false);
  }
});

test("parser contracts (extension IPC bridge): validates envelope boundaries and web-vs-internal URL classification", () => {
  // Valid request envelope boundaries (requestId length 1..=128, method length 1..=80).
  assert.equal(
    isValidRpcRequestEnvelope({
      channel: "nimble-ext-rpc",
      requestId: "r".repeat(128),
      method: "m".repeat(80),
      params: { active: true },
    }),
    true,
  );
  assert.equal(
    isValidRpcRequestEnvelope({
      channel: "nimble-ext-rpc",
      requestId: "r".repeat(129),
      method: "bettermarks.loadState",
    }),
    false,
  );
  assert.equal(
    isValidRpcRequestEnvelope({
      channel: "nimble-ext-rpc",
      requestId: "",
      method: "bettermarks.loadState",
    }),
    false,
  );
  assert.equal(
    isValidRpcRequestEnvelope({
      channel: "nimble-ext-rpc",
      requestId: "req-1",
      method: "m".repeat(81),
    }),
    false,
  );
  assert.equal(
    isValidRpcRequestEnvelope({
      channel: "nimble-ext-rpc",
      requestId: "req-1",
      method: "bettermarks.loadState",
      params: "scalar-not-object",
    }),
    false,
  );

  // Ordinary web URLs accepted; non-web and internal schemes rejected.
  assert.equal(isExtensionAccessibleWebUrl("https://example.org/docs?v=1"), true);
  assert.equal(isExtensionAccessibleWebUrl("http://localhost:5173/dev"), true);
  for (const blocked of [
    "",
    "about:settings",
    "about:blank",
    "nimble://settings",
    "tauri://localhost/index.html",
    "file:///tmp/sample.html",
    "data:text/plain,hello",
    "blob:https://example.org/id",
  ]) {
    assert.equal(
      isExtensionAccessibleWebUrl(blocked),
      false,
      `expected extension URL rejection for ${blocked}`,
    );
  }

  assert.equal(
    isWebTabAccessibleToExtensions({ url: "https://example.org/article", pageKind: "web" }),
    true,
  );
  for (const internalKind of ["new-tab", "settings", "history", "downloads", "pdf-viewer", "legal"]) {
    assert.equal(
      isWebTabAccessibleToExtensions({ url: "https://example.org/article", pageKind: internalKind }),
      false,
    );
  }
});
