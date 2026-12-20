import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import {
  dispatchExtensionRpc,
  isExtensionAccessibleWebUrl,
  isValidRpcRequestEnvelope,
  isWebTabAccessibleToExtensions,
  METHOD_REQUIRED_PERMISSION,
} from "../src/extensions/bridge.ts";
import {
  isAllowedGoogleFontStylesheetUrl,
  sanitizeCustomFontFamily,
} from "../src/extensions/bettermarks/fonts.ts";
import {
  isSafeBetterMarksBackgroundValue,
  isSafeRasterImageDataUrl,
} from "../src/extensions/bettermarks/logic.ts";
import type { BuiltInExtensionManifest } from "../src/extensions/types.ts";
import type { ShellSnapshot } from "../src/types.ts";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");

function makeTestManifest(
  permissions: BuiltInExtensionManifest["permissions"],
): BuiltInExtensionManifest {
  return {
    id: "bettermarks",
    name: "BetterMarks",
    version: "1.4.5",
    description: "Test manifest",
    iconUrl: "/icon.png",
    permissions,
    blockedInternalSchemes: ["about:", "tauri:", "nimble:", "file:", "data:", "javascript:"],
    overlay: { width: 900, height: 675, entryPath: "/src/extensions/bettermarks/popup.html" },
    commands: [],
  };
}

function makeSnapshot(tabs: Array<{ id: number; url: string; title: string; pageKind: string }>): ShellSnapshot {
  return {
    activeTab: tabs[0]?.id ?? 1,
    tabs: tabs.map((t) => ({
      ...t,
      faviconDataUrl: null,
    })),
    navigation: {
      url: tabs[0]?.url ?? "",
      title: tabs[0]?.title ?? "",
    },
  } as unknown as ShellSnapshot;
}

test("extensions: RPC bridge enforces per-extension permissions and kill-switch", async () => {
  const invoked: string[] = [];
  const fakeInvoke = async <T>(cmd: string): Promise<T> => {
    invoked.push(cmd);
    return {} as T;
  };

  // Missing permission must be rejected before invoking Rust IPC.
  await assert.rejects(
    dispatchExtensionRpc("bettermarks.importRemoteBg", { url: "https://example.com/a.jpg" }, {
      getSnapshot: () => null,
      onSnapshot: () => {},
      getActiveManifest: () => makeTestManifest(["bookmarks.storage"]),
      invokeCommand: fakeInvoke,
    }),
    /lacks required permission 'network\.remoteBackgrounds'/,
  );
  assert.equal(invoked.length, 0);

  // Disabled / kill-switched extension must be blocked on every RPC method.
  await assert.rejects(
    dispatchExtensionRpc("bettermarks.loadState", undefined, {
      getSnapshot: () => null,
      onSnapshot: () => {},
      getActiveManifest: () => makeTestManifest(["bookmarks.storage"]),
      isExtensionDisabled: (id) => id === "bettermarks",
      invokeCommand: fakeInvoke,
    }),
    /disabled by security policy/,
  );
  assert.equal(invoked.length, 0);

  // No active extension must fail closed.
  await assert.rejects(
    dispatchExtensionRpc("bettermarks.loadState", undefined, {
      getSnapshot: () => null,
      onSnapshot: () => {},
      getActiveManifest: () => null,
      invokeCommand: fakeInvoke,
    }),
    /No active extension authorized/,
  );

  // Unknown method fails closed.
  await assert.rejects(
    dispatchExtensionRpc("system.exec", undefined, {
      getSnapshot: () => null,
      onSnapshot: () => {},
      getActiveManifest: () => makeTestManifest(["bookmarks.storage"]),
      invokeCommand: fakeInvoke,
    }),
    /Unsupported extension RPC method/,
  );

  // Granted permission succeeds.
  await dispatchExtensionRpc("bettermarks.loadState", undefined, {
    getSnapshot: () => null,
    onSnapshot: () => {},
    getActiveManifest: () => makeTestManifest(["bookmarks.storage"]),
    isExtensionDisabled: () => false,
    invokeCommand: fakeInvoke,
  });
  assert.deepEqual(invoked, ["ext_bettermarks_load_state"]);
  assert.equal(METHOD_REQUIRED_PERMISSION["tabs.getActive"], "tabs.readWeb");
});

test("extensions: blocks internal pages and non-web schemes from tabs.getActive, tabs.listOpen, and tabs.openUrls", async () => {
  const internalTabs = [
    { id: 1, url: "about:settings", title: "Settings", pageKind: "settings" },
    { id: 2, url: "http://127.0.0.1:41234/new-tab", title: "New Tab", pageKind: "new-tab" },
    { id: 3, url: "file:///home/user/secret.pdf", title: "Secret PDF", pageKind: "pdf-viewer" },
    { id: 4, url: "tauri://localhost/index.html", title: "Shell", pageKind: "web" },
    { id: 5, url: "nimble://settings", title: "Internal", pageKind: "web" },
    { id: 6, url: "javascript:alert(1)", title: "XSS", pageKind: "web" },
    { id: 7, url: "data:text/html,<script>alert(1)</script>", title: "Data", pageKind: "web" },
    { id: 8, url: "https://example.org/docs", title: "Docs", pageKind: "web" },
  ];

  const manifest = makeTestManifest(["tabs.readWeb", "tabs.openWeb"]);
  const snap = makeSnapshot(internalTabs);

  // Active tab is `about:settings` -> must return null.
  const active = await dispatchExtensionRpc("tabs.getActive", undefined, {
    getSnapshot: () => snap,
    onSnapshot: () => {},
    getActiveManifest: () => manifest,
  });
  assert.equal(active, null);

  // `tabs.listOpen` must return ONLY the normal web tab (#8).
  const listed = (await dispatchExtensionRpc("tabs.listOpen", undefined, {
    getSnapshot: () => snap,
    onSnapshot: () => {},
    getActiveManifest: () => manifest,
  })) as Array<{ id: number; url: string }>;
  assert.deepEqual(
    listed.map((t) => t.id),
    [8],
  );

  // `tabs.openUrls` filters out non-web schemes before invoking Rust.
  let passedUrls: string[] = [];
  await dispatchExtensionRpc(
    "tabs.openUrls",
    {
      urls: [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "about:settings",
        "tauri://localhost/",
        "nimble://settings",
        "data:text/html,hi",
        "https://example.org/safe",
      ],
      active: true,
    },
    {
      getSnapshot: () => snap,
      onSnapshot: () => {},
      getActiveManifest: () => manifest,
      invokeCommand: async <T>(_cmd: string, args?: Record<string, unknown>): Promise<T> => {
        passedUrls = (args?.urls as string[]) ?? [];
        return snap as unknown as T;
      },
    },
  );
  assert.deepEqual(passedUrls, ["https://example.org/safe"]);
  assert.equal(isExtensionAccessibleWebUrl("https://example.com"), true);
  assert.equal(isExtensionAccessibleWebUrl("file:///etc/passwd"), false);
  assert.equal(isWebTabAccessibleToExtensions({ url: "https://example.com", pageKind: "settings" }), false);
});

test("extensions: validates RPC request envelopes strictly", () => {
  assert.equal(
    isValidRpcRequestEnvelope({
      channel: "nimble-ext-rpc",
      requestId: "ext_1",
      method: "bettermarks.loadState",
    }),
    true,
  );
  assert.equal(isValidRpcRequestEnvelope(null), false);
  assert.equal(isValidRpcRequestEnvelope({ channel: "other", requestId: "1", method: "a" }), false);
  assert.equal(
    isValidRpcRequestEnvelope({
      channel: "nimble-ext-rpc",
      requestId: "x".repeat(200),
      method: "bettermarks.loadState",
    }),
    false,
  );
  assert.equal(
    isValidRpcRequestEnvelope({
      channel: "nimble-ext-rpc",
      requestId: "1",
      method: "bettermarks.loadState",
      params: ["array-not-allowed"],
    }),
    false,
  );
});

test("extensions: custom font URL and family validation blocks external CSS and CSS breakout", () => {
  assert.equal(
    isAllowedGoogleFontStylesheetUrl(
      "https://fonts.googleapis.com/css2?family=Inter:wght@400;700&display=swap",
    ),
    true,
  );
  assert.equal(isAllowedGoogleFontStylesheetUrl("https://evil.example/evil.css?family=X"), false);
  assert.equal(isAllowedGoogleFontStylesheetUrl("http://fonts.googleapis.com/css2?family=Inter"), false);
  assert.equal(isAllowedGoogleFontStylesheetUrl("https://fonts.googleapis.com/evil?family=Inter"), false);
  assert.equal(isAllowedGoogleFontStylesheetUrl("https://user:pass@fonts.googleapis.com/css2?family=Inter"), false);
  assert.equal(isAllowedGoogleFontStylesheetUrl("javascript:alert(1)"), false);

  assert.equal(sanitizeCustomFontFamily("  JetBrains   Mono  "), "JetBrains Mono");
  assert.equal(sanitizeCustomFontFamily("Nunito'; } body { background:red } /*"), null);
  assert.equal(sanitizeCustomFontFamily("Bad\\Font"), null);
  assert.equal(sanitizeCustomFontFamily("A".repeat(80)), null);
});

test("extensions: BetterMarks background validator blocks SVG, remote tracking URLs, and CSS breakout", () => {
  assert.equal(isSafeRasterImageDataUrl("data:image/jpeg;base64,/9j/4AAQ"), true);
  assert.equal(isSafeRasterImageDataUrl("data:image/svg+xml;base64,PHN2Zz4="), false);

  assert.equal(isSafeBetterMarksBackgroundValue("#2563eb"), true);
  assert.equal(isSafeBetterMarksBackgroundValue("linear-gradient(135deg, #1a1a2e, #16213e)"), true);
  assert.equal(
    isSafeBetterMarksBackgroundValue("url('data:image/jpeg;base64,/9j/4AAQ') center/cover no-repeat"),
    true,
  );

  // Attacks must be rejected.
  assert.equal(isSafeBetterMarksBackgroundValue("data:image/svg+xml,<svg onload=alert(1)>"), false);
  assert.equal(isSafeBetterMarksBackgroundValue("https://tracker.example/pixel.png"), false);
  assert.equal(
    isSafeBetterMarksBackgroundValue("data:image/jpeg;base64,AA');background:url('https://evil.example/x"),
    false,
  );
  assert.equal(isSafeBetterMarksBackgroundValue("#fff; background-image: url(https://evil.example)"), false);
});

test("extensions: shipping host.ts sandboxes iframe and verifies postMessage source on close", () => {
  const hostSrc = fs.readFileSync(path.join(REPO_ROOT, "src/extensions/host.ts"), "utf8");
  assert.match(hostSrc, /iframe\.setAttribute\("sandbox",\s*"allow-scripts allow-forms allow-same-origin"\)/);
  assert.match(hostSrc, /event\.source !== activeIframe\.contentWindow/);
  assert.match(hostSrc, /ext_get_disabled_extensions/);
  assert.match(hostSrc, /nimble:\/\/extensions-killswitch-updated/);
});
