import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { auditReleaseConfig } from "../scripts/audit-release-config.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const AUDIT_SCRIPT = path.join(REPO_ROOT, "scripts", "audit-release-config.mjs");

function writeFile(root: string, rel: string, content: string): void {
  const full = path.join(root, rel);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function createCleanSyntheticWorkspace(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-release-audit-"));

  writeFile(
    dir,
    "src-tauri/tauri.conf.json",
    JSON.stringify(
      {
        productName: "Nimble",
        identifier: "io.github.itzevhyx.nimble",
        app: {
          withGlobalTauri: false,
          windows: [],
          security: {
            csp: "default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'",
          },
        },
        bundle: {
          windows: {
            timestampUrl: "http://timestamp.digicert.com",
          },
        },
        plugins: {
          updater: {
            pubkey: JSON.parse(fs.readFileSync(path.join(REPO_ROOT, "src-tauri/tauri.conf.json"), "utf8")).plugins.updater.pubkey,
            endpoints: ["https://example.invalid/releases/latest/download/latest.json"],
          },
        },
      },
      null,
      2,
    ),
  );

  writeFile(
    dir,
    "src-tauri/capabilities/shell.json",
    JSON.stringify(
      {
        identifier: "shell-trusted",
        local: true,
        webviews: ["shell-topbar", "shell-topbar-*"],
        permissions: ["core:event:default", "allow-get-shell-state"],
      },
      null,
      2,
    ),
  );

  writeFile(
    dir,
    "src-tauri/Info.plist",
    `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>NSCameraUsageDescription</key>
  <string>Camera prompt</string>
</dict></plist>
`,
  );

  writeFile(
    dir,
    "packaging/nimble.desktop",
    `[Desktop Entry]
Type=Application
Name=Nimble
Exec=__NIMBLE_BIN__ %U
Terminal=false
`,
  );

  writeFile(
    dir,
    "src-tauri/windows/hooks.nsh",
    `!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\\Classes\\NimbleHTML\\shell\\open\\command" "" "$\\"$INSTDIR\\nimble.exe$\\" $\\"%1$\\""
!macroend
`,
  );

  writeFile(
    dir,
    "src-tauri/Cargo.toml",
    `[package]
name = "nimble"
version = "1.0.9"

[profile.release]
opt-level = 3
strip = true
`,
  );

  writeFile(
    dir,
    "src-tauri/src/platform/mod.rs",
    `pub fn default_windows_webview2_browser_args() -> &'static str {
    "--renderer-process-limit=4"
}

#[cfg(test)]
mod tests {
    #[test]
    fn mentions_flag_only_in_test() {
        let _ = "--no-sandbox";
    }
}
`,
  );

  writeFile(
    dir,
    "installer.sh",
    `#!/usr/bin/env bash
set -euo pipefail
curl -fsSL "https://example.invalid/nimble.tar.gz" -o nimble.tar.gz
`,
  );

  writeFile(
    dir,
    "installer.ps1",
    `Invoke-WebRequest -Uri "https://example.invalid/nimble.zip" -UseBasicParsing
`,
  );

  return dir;
}

function withSyntheticWorkspace(fn: (dir: string) => void): void {
  const dir = createCleanSyntheticWorkspace();
  try {
    fn(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

function ruleIds(result: { findings: Array<{ rule: string }> }): string[] {
  return result.findings.map((f) => f.rule);
}

test("actual shipping repository passes the release config audit", () => {
  const result = auditReleaseConfig({ rootDir: REPO_ROOT });
  assert.equal(
    result.ok,
    true,
    `Expected repo audit to pass, got findings: ${JSON.stringify(result.findings, null, 2)}`,
  );
  assert.ok(result.auditedFiles.includes("src-tauri/tauri.conf.json"));
  assert.ok(result.auditedFiles.includes("src-tauri/capabilities/shell.json"));
  assert.ok(result.auditedFiles.includes("src-tauri/Info.plist"));
  assert.ok(result.auditedFiles.includes("packaging/nimble.desktop"));
  assert.ok(result.auditedFiles.includes("src-tauri/windows/hooks.nsh"));
  assert.ok(result.auditedFiles.includes(".github/workflows/release.yml"));
});

test("clean synthetic workspace with benign CI override passes", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(dir, "updater-ci.json", JSON.stringify({ bundle: { createUpdaterArtifacts: true } }));
    const result = auditReleaseConfig({
      rootDir: dir,
      extraConfigs: ["updater-ci.json"],
    });
    assert.equal(result.ok, true, JSON.stringify(result.findings, null, 2));
    assert.ok(result.auditedFiles.includes("updater-ci.json"));
  });
});

test("rejects banned browser/WebView flags across base config and platform overrides", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/tauri.windows.conf.json",
      JSON.stringify({
        app: {
          windows: [
            {
              label: "main",
              additionalBrowserArgs:
                "--no-sandbox --disable-web-security --ignore-certificate-errors --remote-debugging-port=9222 --allow-file-access-from-files --disable-features=IsolateOrigins,SitePerProcess",
            },
          ],
        },
      }),
    );
    writeFile(
      dir,
      "src-tauri/tauri.linux.conf.json",
      JSON.stringify({
        bundle: {
          linux: {
            env: "WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1",
          },
        },
      }),
    );

    const result = auditReleaseConfig({ rootDir: dir });
    assert.equal(result.ok, false);
    const rules = ruleIds(result);
    assert.ok(rules.includes("banned-flag/no-sandbox"));
    assert.ok(rules.includes("banned-flag/disable-web-security"));
    assert.ok(rules.includes("banned-flag/ignore-certificate-errors"));
    assert.ok(rules.includes("banned-flag/remote-debugging-port"));
    assert.ok(rules.includes("banned-flag/allow-file-access-from-files"));
    assert.ok(rules.includes("banned-flag/disable-site-isolation-feature"));
    assert.ok(rules.includes("banned-flag/webkit-disable-sandbox"));
  });
});

test("rejects Electron-style insecure webview keys in configs and TOML overrides", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/tauri.override.json",
      JSON.stringify({
        webPreferences: {
          nodeIntegration: true,
          webSecurity: false,
          contextIsolation: false,
          sandbox: false,
          allowRunningInsecureContent: true,
          enableRemoteModule: true,
        },
      }),
    );
    writeFile(
      dir,
      "src-tauri/Tauri.macos.toml",
      `[app]
withGlobalTauri = true
`,
    );

    const result = auditReleaseConfig({ rootDir: dir });
    assert.equal(result.ok, false);
    const rules = ruleIds(result);
    assert.ok(rules.includes("insecure-key/node-integration"));
    assert.ok(rules.includes("insecure-key/web-security-disabled"));
    assert.ok(rules.includes("insecure-key/context-isolation-disabled"));
    assert.ok(rules.includes("insecure-key/sandbox-disabled"));
    assert.ok(rules.includes("insecure-key/allow-running-insecure-content"));
    assert.ok(rules.includes("insecure-key/enable-remote-module"));
    assert.ok(rules.includes("tauri-global-api/enabled"));
  });
});

test("rejects insecure Tauri CSP, global API, static window, asset protocol, and updater settings", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/tauri.conf.json",
      JSON.stringify({
        app: {
          withGlobalTauri: true,
          windows: [{ label: "main", url: "http://evil.invalid", devtools: true }],
          security: {
            csp: "default-src *; script-src 'self' 'unsafe-eval' 'unsafe-inline' data:; connect-src http://plain.invalid",
            dangerousDisableAssetCspModification: true,
            assetProtocol: { enable: true, scope: ["**"] },
          },
        },
        plugins: {
          updater: {
            dangerousInsecureTransportProtocol: true,
            pubkey: "",
            endpoints: ["http://updates.invalid/latest.json"],
          },
        },
      }),
    );

    const result = auditReleaseConfig({ rootDir: dir });
    assert.equal(result.ok, false);
    const rules = ruleIds(result);
    assert.ok(rules.includes("tauri-global-api/enabled"));
    assert.ok(rules.includes("tauri-window/devtools-enabled"));
    assert.ok(rules.includes("tauri-window/cleartext-url"));
    assert.ok(rules.includes("tauri-csp/wildcard-source"));
    assert.ok(rules.includes("tauri-csp/unsafe-eval"));
    assert.ok(rules.includes("tauri-csp/unsafe-inline-script"));
    assert.ok(rules.includes("tauri-csp/data-script"));
    assert.ok(rules.includes("tauri-csp/cleartext-connect"));
    assert.ok(rules.includes("tauri-csp/disable-asset-csp-modification"));
    assert.ok(rules.includes("tauri-asset-protocol/wildcard-scope"));
    assert.ok(rules.includes("tauri-updater/insecure-transport"));
    assert.ok(rules.includes("tauri-updater/missing-pubkey"));
    assert.ok(rules.includes("tauri-updater/non-https-endpoint"));
  });
});

test("rejects null CSP override and CSP with neither script-src nor default-src", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/tauri.release.conf.json",
      JSON.stringify({
        app: { security: { csp: null } },
      }),
    );
    const nullResult = auditReleaseConfig({ rootDir: dir });
    assert.equal(nullResult.ok, false);
    assert.ok(ruleIds(nullResult).includes("tauri-csp/missing"));

    writeFile(
      dir,
      "src-tauri/tauri.release.conf.json",
      JSON.stringify({
        app: { security: { csp: "img-src 'self' data:; style-src 'self'" } },
      }),
    );
    const noScriptResult = auditReleaseConfig({ rootDir: dir });
    assert.equal(noScriptResult.ok, false);
    assert.ok(ruleIds(noScriptResult).includes("tauri-csp/missing-script-policy"));

    writeFile(
      dir,
      "src-tauri/tauri.release.conf.json",
      JSON.stringify({
        app: { security: { csp: "script-src 'self'; img-src 'self'" } },
      }),
    );
    const scriptSrcResult = auditReleaseConfig({ rootDir: dir });
    assert.equal(scriptSrcResult.ok, true, JSON.stringify(scriptSrcResult.findings, null, 2));
  });
});

test("rejects dangerous updater flags in camelCase and kebab-case across JSON, TOML, and JSON5", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/tauri.windows.conf.json",
      JSON.stringify({
        plugins: {
          updater: {
            dangerousAcceptInvalidCerts: true,
            dangerousAcceptInvalidHostnames: true,
            allowDowngrades: true,
          },
        },
      }),
    );
    const camelResult = auditReleaseConfig({ rootDir: dir });
    assert.equal(camelResult.ok, false);
    const camelRules = ruleIds(camelResult);
    assert.ok(camelRules.includes("tauri-updater/accept-invalid-certs"));
    assert.ok(camelRules.includes("tauri-updater/accept-invalid-hostnames"));
    assert.ok(camelRules.includes("tauri-updater/allow-downgrades"));
  });

  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/tauri.linux.conf.json",
      JSON.stringify({
        plugins: {
          updater: {
            "dangerous-insecure-transport-protocol": true,
            "dangerous-accept-invalid-certs": true,
            "dangerous-accept-invalid-hostnames": true,
            "allow-downgrades": true,
          },
        },
      }),
    );
    const kebabJsonResult = auditReleaseConfig({ rootDir: dir });
    assert.equal(kebabJsonResult.ok, false);
    const kebabJsonRules = ruleIds(kebabJsonResult);
    assert.ok(kebabJsonRules.includes("tauri-updater/insecure-transport"));
    assert.ok(kebabJsonRules.includes("tauri-updater/accept-invalid-certs"));
    assert.ok(kebabJsonRules.includes("tauri-updater/accept-invalid-hostnames"));
    assert.ok(kebabJsonRules.includes("tauri-updater/allow-downgrades"));
  });

  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/Tauri.release.toml",
      `[plugins.updater]
dangerous-insecure-transport-protocol = true
dangerous-accept-invalid-certs = true
dangerous-accept-invalid-hostnames = true
allow-downgrades = true
`,
    );
    writeFile(
      dir,
      "src-tauri/tauri.macos.json5",
      `{
  // JSON5 override
  plugins: { updater: { allowDowngrades: true } },
}
`,
    );
    const textResult = auditReleaseConfig({ rootDir: dir });
    assert.equal(textResult.ok, false);
    const textRules = ruleIds(textResult);
    assert.ok(textRules.includes("tauri-updater/insecure-transport"));
    assert.ok(textRules.includes("tauri-updater/accept-invalid-certs"));
    assert.ok(textRules.includes("tauri-updater/accept-invalid-hostnames"));
    assert.ok(textRules.includes("tauri-updater/allow-downgrades"));
  });
});

test("rejects overly broad Tauri capabilities", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/capabilities/shell.json",
      JSON.stringify({
        identifier: "too-broad",
        local: false,
        windows: ["main"],
        webviews: ["shell-topbar", "content-*"],
        remote: { urls: ["https://untrusted.invalid/*"] },
        permissions: ["core:window:*"],
      }),
    );
    const result = auditReleaseConfig({ rootDir: dir });
    assert.equal(result.ok, false);
    const rules = ruleIds(result);
    assert.ok(rules.includes("capability/local-false"));
    assert.ok(rules.includes("capability/windows-scope"));
    assert.ok(rules.includes("capability/untrusted-webview"));
    assert.ok(rules.includes("capability/remote-urls"));
    assert.ok(rules.includes("capability/wildcard-permission"));
  });
});

test("rejects insecure packaging manifests, entitlements, Cargo profile, and TLS bypasses", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "packaging/nimble.desktop",
      `[Desktop Entry]
Exec=env WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 WEBKIT_INSPECTOR_SERVER=127.0.0.1:9222 nimble --no-sandbox --remote-debugging-pipe %U
`,
    );
    writeFile(
      dir,
      "src-tauri/Info.plist",
      `<plist><dict><key>NSAllowsArbitraryLoads</key><true/></dict></plist>`,
    );
    writeFile(
      dir,
      "src-tauri/Entitlements.plist",
      `<plist><dict>
        <key>com.apple.security.get-task-allow</key><true/>
        <key>com.apple.security.cs.disable-library-validation</key><true/>
      </dict></plist>`,
    );
    writeFile(
      dir,
      "src-tauri/tauri.macos.conf.json",
      JSON.stringify({
        bundle: { macOS: { hardenedRuntime: false, entitlements: "Entitlements.plist" } },
      }),
    );
    writeFile(
      dir,
      "src-tauri/windows/hooks.nsh",
      `WriteRegStr HKCU "Software\\Classes\\NimbleHTML\\shell\\open\\command" "" "nimble.exe --disable-web-security %1"`,
    );
    writeFile(
      dir,
      "src-tauri/Cargo.toml",
      `[profile.release]
debug-assertions = true
`,
    );
    writeFile(
      dir,
      "src-tauri/src/platform/mod.rs",
      `pub fn bad() { let _ = "--ignore-certificate-errors"; let _ = builder.danger_accept_invalid_certs(true); }`,
    );
    writeFile(dir, "installer.sh", `curl -fsSLk https://example.invalid/a.tar.gz`);
    writeFile(
      dir,
      "installer.ps1",
      `Invoke-WebRequest -Uri https://example.invalid/a.zip -SkipCertificateCheck`,
    );

    const result = auditReleaseConfig({ rootDir: dir });
    assert.equal(result.ok, false);
    const rules = ruleIds(result);
    assert.ok(rules.includes("banned-flag/webkit-disable-sandbox"));
    assert.ok(rules.includes("banned-flag/webkit-inspector-server"));
    assert.ok(rules.includes("banned-flag/no-sandbox"));
    assert.ok(rules.includes("banned-flag/remote-debugging-pipe"));
    assert.ok(rules.includes("macos-hardening/hardened-runtime-disabled"));
    assert.ok(rules.includes("macos-plist/ats-arbitrary-loads"));
    assert.ok(rules.includes("macos-entitlement/get-task-allow"));
    assert.ok(rules.includes("macos-entitlement/disable-library-validation"));
    assert.ok(rules.includes("banned-flag/disable-web-security"));
    assert.ok(rules.includes("cargo-profile/release-debug-assertions"));
    assert.ok(rules.includes("banned-flag/ignore-certificate-errors"));
    assert.ok(rules.includes("tls-bypass/danger-accept-invalid-certs"));
    assert.ok(rules.includes("tls-bypass/curl-insecure"));
    assert.ok(rules.includes("tls-bypass/pwsh-skip-cert-check"));
  });
});

test("CLI exits non-zero when a banned flag is added via --extra-config", () => {
  withSyntheticWorkspace((dir) => {
    const extraPath = path.join(dir, "bad-ci-override.json");
    fs.writeFileSync(
      extraPath,
      JSON.stringify({ app: { windows: [{ additionalBrowserArgs: "--no-sandbox" }] } }),
      "utf8",
    );

    const proc = spawnSync(
      process.execPath,
      [AUDIT_SCRIPT, "--root", dir, "--extra-config", extraPath],
      { encoding: "utf8" },
    );
    assert.equal(proc.status, 1, `expected exit code 1, got ${proc.status}: ${proc.stdout} ${proc.stderr}`);
    assert.match(proc.stderr, /banned-flag\/no-sandbox/);
  });
});

test("rejects TLS certificate validation bypasses across all Rust production sources", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/src/custom_tls.rs",
      `
pub fn bad() {
    let _ = builder.disable_verification(true);
    let _ = dm.set_tls_errors_policy(TLSErrorsPolicy::Ignore);
    let _ = ctx.allow_tls_certificate_for_host(&cert, "example.com");
    let _ = COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW;
    let _ = NSURLSessionAuthChallengeUseCredential;
}
struct BadVerifier;
impl ServerCertVerifier for BadVerifier {}
`,
    );

    const result = auditReleaseConfig({ rootDir: dir });
    assert.equal(result.ok, false);
    const rules = ruleIds(result);
    assert.ok(rules.includes("tls-bypass/ureq-disable-verification"));
    assert.ok(rules.includes("tls-bypass/webkit-tls-errors-ignore"));
    assert.ok(rules.includes("tls-bypass/webkit-allow-tls-cert"));
    assert.ok(rules.includes("tls-bypass/rustls-custom-verifier"));
    assert.ok(rules.includes("tls-bypass/webview2-cert-allow"));
    assert.ok(rules.includes("tls-bypass/wkwebview-cert-allow"));
  });
});

test("rejects unauthorized third-party extension sideloading flags and APIs", () => {
  withSyntheticWorkspace((dir) => {
    writeFile(
      dir,
      "src-tauri/src/custom_ext.rs",
      `
pub fn bad_ext() {
    let _ = settings.SetAreBrowserExtensionsEnabled(true);
}
`,
    );
    writeFile(
      dir,
      "src-tauri/tauri.conf.json",
      JSON.stringify({
        app: {
          security: {
            csp: "default-src 'self'; script-src 'self'",
          },
          windows: [
            {
              additionalBrowserArgs: "--load-extension=/tmp/evil-ext",
            },
          ],
        },
        plugins: {
          updater: {
            pubkey: "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk=",
            endpoints: ["https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json"],
            requireSignedVersion: true,
          },
        },
      }),
    );

    const result = auditReleaseConfig({ rootDir: dir });
    assert.equal(result.ok, false);
    const rules = ruleIds(result);
    assert.ok(rules.includes("banned-flag/load-extension"));
    assert.ok(rules.includes("extensions/sideloading-enabled"));
  });
});

test("release audit prevents unintended signing key changes in platform overrides", () => {
  withSyntheticWorkspace((dir) => {
    const pubkey = Buffer.from("untrusted comment: old key\nRWQ3wLDfjKAeUxV6KUoR1AdK/Ph6jvqogOyLGmfgrHgImK0AP7zStdZ+\n").toString("base64");
    writeFile(dir, "src-tauri/tauri.windows.conf.json", JSON.stringify({ plugins: { updater: { pubkey } } }));
    assert.ok(ruleIds(auditReleaseConfig({ rootDir: dir })).includes("tauri-updater/key-continuity"));
  });
});
