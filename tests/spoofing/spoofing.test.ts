import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  formatTrustedAddressDisplay,
  resolveAuthoritativeWebIdentity,
  stripSpoofingChars,
} from "../../src/addressDisplay.ts";
import type { ShellSnapshot } from "../../src/types.ts";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");

function makeWebSnapshot(overrides: {
  navUrl: string;
  committedUrl?: string | null;
  isLoading?: boolean;
  security?: ShellSnapshot["navigation"]["security"];
}): ShellSnapshot {
  return {
    activePage: { kind: "web" },
    activeTab: 1,
    tabs: [
      {
        id: 1,
        title: "Test",
        url: overrides.navUrl,
        committedUrl: overrides.committedUrl ?? null,
        favicon: null,
        isLoading: overrides.isLoading ?? false,
        isActive: true,
        isPinned: false,
        isMuted: false,
        isAudible: false,
        isUnloaded: false,
        workspaceId: "default",
      },
    ],
    navigation: {
      url: overrides.navUrl,
      title: "Test",
      isLoading: overrides.isLoading ?? false,
      loadProgress: overrides.isLoading ? 0.25 : 1.0,
      canGoBack: false,
      canGoForward: false,
      security: overrides.security ?? "secure",
      errorSummary: null,
      searchProvider: "google",
    },
  } as unknown as ShellSnapshot;
}

test("spoofing: strips @ userinfo so attacker domain and explicit port are always shown", () => {
  const res = formatTrustedAddressDisplay("https://accounts.google.com:443@evil.example/login");
  assert.equal(res.hadUserinfo, true);
  assert.equal(res.asciiHost, "evil.example");
  assert.equal(res.originDisplay, "https://evil.example");
  assert.equal(res.displayText, "https://evil.example/login");
  assert.ok(!res.displayText.includes("accounts.google.com"));
  assert.ok(!res.displayText.includes("@"));

  const withPort = formatTrustedAddressDisplay("https://bank.com:443@evil.example:8443/pay?x=1");
  assert.equal(withPort.asciiHost, "evil.example");
  assert.equal(withPort.port, "8443");
  assert.equal(withPort.originDisplay, "https://evil.example:8443");
  assert.equal(withPort.displayText, "https://evil.example:8443/pay?x=1");
});

test("spoofing: displays ASCII punycode for IDN, Cyrillic, Greek, and mixed-script homographs", () => {
  const cases = [
    // Cyrillic 'а' (U+0430) + Latin "pple.com"
    { input: "https://\u0430pple.com/login", expectedHost: "xn--pple-43d.com" },
    // Full Cyrillic "аррӏе.com"
    { input: "https://\u0430\u0440\u0440\u04cf\u0435.com/", expectedHost: "xn--80ak6aa92e.com" },
    // Cyrillic 'р'+'а' in "раypal.com"
    { input: "https://\u0440\u0430ypal.com/signin", expectedHost: "xn--ypal-43d9g.com" },
    // Already-punycoded homograph stays punycode (never decoded to confusable Unicode)
    { input: "https://xn--pple-43d.com/verify", expectedHost: "xn--pple-43d.com" },
  ];

  for (const tc of cases) {
    const res = formatTrustedAddressDisplay(tc.input);
    assert.equal(res.asciiHost, tc.expectedHost, `host mismatch for ${tc.input}`);
    assert.equal(res.isPunycode, true, `expected isPunycode for ${tc.input}`);
    assert.ok(
      res.displayText.includes(tc.expectedHost),
      `displayText must show punycode ${tc.expectedHost}, got ${res.displayText}`,
    );
    assert.ok(
      res.originDisplay.includes(tc.expectedHost),
      `originDisplay must show punycode ${tc.expectedHost}, got ${res.originDisplay}`,
    );
    assert.ok(/^[\x20-\x7e…]+$/.test(res.originDisplay), "originDisplay must be pure ASCII");
  }
});

test("spoofing: strips whitespace, control characters, zero-width, and RTL override characters", () => {
  const raw = "https://evil.example/\u202emoc.knab\u2066\u2069\u200b\r\n\t\x00login";
  const res = formatTrustedAddressDisplay(raw);
  assert.equal(res.asciiHost, "evil.example");
  assert.equal(res.originDisplay, "https://evil.example");
  assert.ok(!/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u202a-\u202e\u2066-\u2069]/.test(res.displayText));
  assert.ok(!/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u202a-\u202e\u2066-\u2069]/.test(res.editText));
  assert.equal(stripSpoofingChars("a\u202eb\u200bc\nd"), "abcd");
});

test("spoofing: keeps true registrable host and port visible under very long URLs and deceptive subdomains", () => {
  const deceptiveSubdomain =
    "https://www.paypal.com.login.verify.account.security.session-0123456789abcdef.evil.example:8443/checkout";
  const res = formatTrustedAddressDisplay(deceptiveSubdomain, { maxHostChars: 40, maxDisplayChars: 80 });
  assert.equal(res.truncated, true);
  assert.equal(res.asciiHost, "www.paypal.com.login.verify.account.security.session-0123456789abcdef.evil.example");
  assert.ok(
    res.displayText.includes("evil.example:8443"),
    `true registrable domain and port must stay visible, got: ${res.displayText}`,
  );
  assert.ok(res.displayText.startsWith("https://…"), `expected left-truncation, got: ${res.displayText}`);

  const hugePath = `https://evil.example/${"a".repeat(12000)}?token=${"b".repeat(4000)}`;
  const longRes = formatTrustedAddressDisplay(hugePath, { maxDisplayChars: 120 });
  assert.equal(longRes.truncated, true);
  assert.ok(longRes.displayText.startsWith("https://evil.example/"));
  assert.ok(longRes.displayText.length <= 120, `displayText too long: ${longRes.displayText.length}`);
});

test("spoofing: provisional/stalled navigation never overrides committed origin or fakes a secure indicator", () => {
  // Scenario A: Attacker page `http://evil.example/` is committed on screen and initiates a
  // stalled navigation to `https://bank.example:81/` (classic provisional-load address spoof).
  const stalled = makeWebSnapshot({
    navUrl: "https://bank.example:81/login",
    committedUrl: "http://evil.example/phish",
    isLoading: true,
    security: "secure",
  });
  const idA = resolveAuthoritativeWebIdentity(stalled);
  assert.equal(idA.isProvisional, true);
  assert.equal(idA.rawUrl, "http://evil.example/phish");
  assert.equal(idA.security, "insecure");

  // Scenario B: Brand-new tab loading an HTTPS URL before commit must not claim "secure" yet.
  const initialLoad = makeWebSnapshot({
    navUrl: "https://bank.example/",
    committedUrl: null,
    isLoading: true,
    security: "secure",
  });
  const idB = resolveAuthoritativeWebIdentity(initialLoad);
  assert.equal(idB.isProvisional, true);
  assert.equal(idB.security, "neutral");

  // Scenario C: Once committed, HTTPS shows secure and committed origin.
  const committed = makeWebSnapshot({
    navUrl: "https://bank.example/dashboard",
    committedUrl: "https://bank.example/dashboard",
    isLoading: false,
    security: "secure",
  });
  const idC = resolveAuthoritativeWebIdentity(committed);
  assert.equal(idC.isProvisional, false);
  assert.equal(idC.rawUrl, "https://bank.example/dashboard");
  assert.equal(idC.security, "secure");
});

test("spoofing: shipping HTML/CSS/Rust enforce LTR address input, persistent fullscreen exit hint, and pointer-lock guard", () => {
  const indexHtml = fs.readFileSync(path.join(REPO_ROOT, "index.html"), "utf8");
  const mainTs = fs.readFileSync(path.join(REPO_ROOT, "src", "main.ts"), "utf8");
  const stylesCss = fs.readFileSync(path.join(REPO_ROOT, "src", "styles.css"), "utf8");
  const libRs = fs.readFileSync(path.join(REPO_ROOT, "src-tauri", "src", "lib.rs"), "utf8");
  const fixtureHtml = fs.readFileSync(path.join(REPO_ROOT, "tests", "spoofing", "index.html"), "utf8");

  assert.match(indexHtml, /id="address-input"[\s\S]{0,160}dir="ltr"/);
  assert.match(indexHtml, /id="fullscreen-exit-hint"/);
  assert.match(indexHtml, /Press Esc or F11 to exit full screen/);
  assert.match(stylesCss, /\.address-input\s*\{[\s\S]*?direction:\s*ltr;/);
  assert.match(stylesCss, /\.fullscreen-exit-hint\s*\{/);
  assert.match(mainTs, /formatTrustedAddressDisplay/);
  assert.match(mainTs, /resolveAuthoritativeWebIdentity/);
  assert.match(mainTs, /fullscreenExitHint\.hidden\s*=\s*!showFsHint/);
  assert.match(libRs, /PointerLockPermissionRequest/);
  assert.match(libRs, /connect_enter_fullscreen/);
  assert.match(libRs, /connect_leave_fullscreen/);
  assert.match(fixtureHtml, /Userinfo/);
  assert.match(fixtureHtml, /Punycode/);
  assert.match(fixtureHtml, /requestFullscreen/);
  assert.match(fixtureHtml, /requestPointerLock/);
});
