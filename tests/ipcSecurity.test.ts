import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { METHOD_REQUIRED_PERMISSION } from "../src/extensions/bridge.ts";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");

function readRepoFile(relPath: string): string {
  return fs.readFileSync(path.join(REPO_ROOT, relPath), "utf8");
}

function extractTauriCommandsFromLib(libSrc: string): Array<{ name: string; line: number; hasTrustCheck: boolean }> {
  const lines = libSrc.split(/\r?\n/);
  const commands: Array<{ name: string; line: number; hasTrustCheck: boolean }> = [];
  for (let i = 0; i < lines.length; i += 1) {
    if (lines[i].trim() !== "#[tauri::command]") continue;
    let j = i + 1;
    while (j < lines.length && lines[j].trim().startsWith("#[")) j += 1;
    let sig = "";
    let k = j;
    while (k < lines.length) {
      sig += `${lines[k].trim()} `;
      if (lines[k].includes("{")) break;
      k += 1;
    }
    const match = sig.match(/\bfn\s+([a-z0-9_]+)\s*\(/);
    assert.ok(match, `failed to parse #[tauri::command] signature at lib.rs:${i + 1}`);
    const bodySlice = lines.slice(j, Math.min(lines.length, j + 35)).join("\n");
    const hasTrustCheck =
      bodySlice.includes("trusted_caller_window") || bodySlice.includes("ONBOARDING_WINDOW_LABEL");
    commands.push({ name: match[1], line: i + 1, hasTrustCheck });
  }
  return commands;
}

function extractBuildRsCommands(buildSrc: string): string[] {
  const match = buildSrc.match(/AppManifest::new\(\)\.commands\(&\[([\s\S]*?)\]\)/);
  assert.ok(match, "failed to find AppManifest::new().commands in src-tauri/build.rs");
  return Array.from(match[1].matchAll(/"([a-z0-9_]+)"/g), (m) => m[1]);
}

function extractGenerateHandlerCommands(libSrc: string): string[] {
  const match = libSrc.match(/tauri::generate_handler!\[([\s\S]*?)\]/);
  assert.ok(match, "failed to find tauri::generate_handler! in src-tauri/src/lib.rs");
  return Array.from(match[1].matchAll(/\b([a-z][a-z0-9_]*)\b/g), (m) => m[1]);
}

function extractShellCapabilityCommands(capJson: string): string[] {
  const parsed = JSON.parse(capJson) as { permissions: string[]; webviews: string[] };
  assert.deepEqual(
    parsed.webviews,
    ["shell-topbar", "shell-topbar-*"],
    "shell.json capability must remain restricted to shell-topbar webviews",
  );
  return parsed.permissions
    .filter((p) => p.startsWith("allow-"))
    .map((p) => p.slice("allow-".length).replace(/-/g, "_"));
}

test("ipc-inventory: 1:1 parity across lib.rs, generate_handler!, build.rs, shell.json, and docs/ipc-inventory.md", () => {
  const libSrc = readRepoFile("src-tauri/src/lib.rs");
  const buildSrc = readRepoFile("src-tauri/build.rs");
  const capJson = readRepoFile("src-tauri/capabilities/shell.json");
  const inventoryMd = readRepoFile("docs/ipc-inventory.md");

  const libCommands = extractTauriCommandsFromLib(libSrc);
  const libNames = libCommands.map((c) => c.name).sort();
  const handlerNames = extractGenerateHandlerCommands(libSrc).sort();
  const buildNames = extractBuildRsCommands(buildSrc).sort();
  const capNames = extractShellCapabilityCommands(capJson).sort();

  assert.ok(libNames.length >= 100, `expected >= 100 Tauri commands, found ${libNames.length}`);
  assert.deepEqual(handlerNames, libNames, "generate_handler! drifted from #[tauri::command] list");
  assert.deepEqual(buildNames, libNames, "build.rs AppManifest::commands drifted from #[tauri::command] list");
  assert.deepEqual(capNames, libNames, "capabilities/shell.json allow-* drifted from #[tauri::command] list");

  // 100% of Tauri commands must authenticate their caller webview in Rust.
  const unauthenticated = libCommands.filter((c) => !c.hasTrustCheck);
  assert.deepEqual(
    unauthenticated,
    [],
    `commands missing Rust caller webview check: ${unauthenticated.map((c) => `${c.name}:${c.line}`).join(", ")}`,
  );

  // Every Tauri command must be documented in docs/ipc-inventory.md.
  const missingFromDocs = libNames.filter((name) => !inventoryMd.includes(`\`${name}\``));
  assert.deepEqual(
    missingFromDocs,
    [],
    `Tauri commands missing from docs/ipc-inventory.md: ${missingFromDocs.join(", ")}`,
  );
});

test("ipc-inventory: native script-message handlers, WebKitUserMessages, Tauri events, and extension RPCs have zero drift", () => {
  const libSrc = readRepoFile("src-tauri/src/lib.rs");
  const procnameC = readRepoFile("src-tauri/webext/procname.c");
  const inventoryMd = readRepoFile("docs/ipc-inventory.md");

  // No script message handler may be registered in the default (untrusted page) world.
  assert.doesNotMatch(
    libSrc,
    /register_script_message_handler\s*\(/,
    "content script message handlers must use register_script_message_handler_in_world(..., NIMBLE_INTERNAL_WORLD)",
  );

  const worldHandlers = Array.from(
    libSrc.matchAll(/register_script_message_handler_in_world\(\s*"([^"]+)"\s*,\s*NIMBLE_INTERNAL_WORLD\s*\)/g),
    (m) => m[1],
  ).sort();
  assert.deepEqual(worldHandlers, ["nimbleAuth", "nimbleShields", "nimbleSpell", "nimbleZoom"]);
  for (const h of worldHandlers) {
    assert.ok(inventoryMd.includes(`\`${h}\``), `native handler ${h} missing from docs/ipc-inventory.md`);
  }

  // All 4 hostile-renderer IPC parsers must be wired in lib.rs.
  for (const parser of [
    "parse_hostile_spell_ipc",
    "parse_hostile_zoom_ipc",
    "parse_hostile_auth_ipc",
    "parse_hostile_shields_ipc",
  ]) {
    assert.ok(libSrc.includes(parser), `expected hostile-renderer validator ${parser} in lib.rs`);
  }

  // Native WebExtension user messages in procname.c must match docs.
  for (const msg of ["nimble-tab-mem", "nimble-idle-trim"]) {
    assert.ok(procnameC.includes(`"${msg}"`), `expected ${msg} in procname.c`);
    assert.ok(inventoryMd.includes(`\`${msg}\``), `WebKitUserMessage ${msg} missing from docs/ipc-inventory.md`);
  }

  // Every extension RPC method in METHOD_REQUIRED_PERMISSION must be in docs/ipc-inventory.md.
  for (const method of Object.keys(METHOD_REQUIRED_PERMISSION)) {
    assert.ok(inventoryMd.includes(`\`${method}\``), `extension RPC method ${method} missing from docs/ipc-inventory.md`);
  }
});

test("internal-pages CSP: strict CSP on shell, fixture, and interstitials with zero inline scripts or eval", () => {
  const tauriConf = JSON.parse(readRepoFile("src-tauri/tauri.conf.json")) as {
    app: { security: { csp: string } };
  };
  const csp = tauriConf.app.security.csp;
  assert.match(csp, /script-src\s+'self'(?:;|$)/);
  assert.match(csp, /object-src\s+'none'/);
  assert.match(csp, /base-uri\s+'none'/);
  assert.match(csp, /form-action\s+'none'/);
  assert.match(csp, /frame-ancestors\s+'none'/);
  assert.doesNotMatch(csp, /unsafe-eval/i);

  // Zero inline <script> blocks in internal HTML documents.
  for (const htmlFile of [
    "index.html",
    "onboarding.html",
    "src/extensions/bettermarks/popup.html",
    "src-tauri/src/new-tab.html",
  ]) {
    const html = readRepoFile(htmlFile);
    const lowerHtml = html.toLowerCase();
    let cursor = 0;
    while (true) {
      const openIdx = lowerHtml.indexOf("<script", cursor);
      if (openIdx === -1) break;
      const nextCh = lowerHtml[openIdx + 7];
      if (nextCh && !/[\s>]/.test(nextCh)) {
        cursor = openIdx + 7;
        continue;
      }
      const openEnd = html.indexOf(">", openIdx + 7);
      assert.notEqual(openEnd, -1, `unclosed <script> tag found in ${htmlFile}`);
      const attrs = html.slice(openIdx + 7, openEnd);
      assert.match(
        attrs,
        /\bsrc\s*=/i,
        `inline <script> without src attribute found in ${htmlFile}`,
      );
      const closeIdx = lowerHtml.indexOf("</script", openEnd + 1);
      assert.notEqual(closeIdx, -1, `missing closing script tag in ${htmlFile}`);
      const body = html.slice(openEnd + 1, closeIdx);
      assert.equal(body.trim(), "", `non-empty inline <script> body found in ${htmlFile}`);
      cursor = closeIdx + 8;
    }
  }

  // Fixture server sets CSP + X-Frame-Options: DENY + nosniff + CORP: same-origin.
  const fixtureRs = readRepoFile("src-tauri/src/fixture.rs");
  assert.match(fixtureRs, /X-Frame-Options:\s*DENY/);
  assert.match(fixtureRs, /Content-Security-Policy:/);
  assert.match(fixtureRs, /frame-ancestors 'none'/);
  assert.match(fixtureRs, /X-Content-Type-Options:\s*nosniff/);
  assert.match(fixtureRs, /Cross-Origin-Resource-Policy:\s*same-origin/);

  // Interstitials in navigation.rs use hash-locked CSP with zero inline onclick= handlers.
  const navRs = readRepoFile("src-tauri/src/navigation.rs");
  assert.doesNotMatch(navRs, /\bonclick\s*=/i, "interstitial HTML must not use inline onclick= attributes");
  assert.match(navRs, /http-equiv="Content-Security-Policy"/);
  assert.match(navRs, /script-src 'sha256-/);
});
