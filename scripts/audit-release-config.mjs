#!/usr/bin/env node
/**
 * Dependency-free release configuration security audit for Nimble Browser.
 *
 * Audits shipping Tauri configs, platform/CI overrides, Tauri capabilities,
 * Linux/Windows/macOS packaging manifests, runtime WebView flag builders,
 * installer scripts, and release workflows for dangerous switches or insecure
 * release settings.
 *
 * Exit codes:
 *   0 - All checks passed
 *   1 - One or more security findings or invalid/missing required configs
 */

import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

// Installed clients must trust the next release. Change only after a signed
// migration has shipped to clients using the previous key (docs/signing.md).
const INSTALLED_UPDATER_KEY = "RWRNTjtudI8CnfZR69FTrWf7+/RykQCrKtTmyt9LBxcU+kbMCMSiq+PR";

const ALLOWED_SHELL_WEBVIEW_PATTERNS = new Set(["shell-topbar", "shell-topbar-*"]);

export const BANNED_FLAG_RULES = [
  { id: "banned-flag/no-sandbox", regex: /(?:^|[\s"'=,;])--no-sandbox(?=$|[\s"'=,;])/i, label: "--no-sandbox" },
  { id: "banned-flag/disable-gpu-sandbox", regex: /(?:^|[\s"'=,;])--disable-gpu-sandbox(?=$|[\s"'=,;])/i, label: "--disable-gpu-sandbox" },
  { id: "banned-flag/disable-setuid-sandbox", regex: /(?:^|[\s"'=,;])--disable-setuid-sandbox(?=$|[\s"'=,;])/i, label: "--disable-setuid-sandbox" },
  { id: "banned-flag/disable-seccomp-filter-sandbox", regex: /(?:^|[\s"'=,;])--disable-seccomp-filter-sandbox(?=$|[\s"'=,;])/i, label: "--disable-seccomp-filter-sandbox" },
  { id: "banned-flag/no-zygote", regex: /(?:^|[\s"'=,;])--no-zygote(?=$|[\s"'=,;])/i, label: "--no-zygote" },
  { id: "banned-flag/disable-web-security", regex: /(?:^|[\s"'=,;])--disable-web-security(?=$|[\s"'=,;])/i, label: "--disable-web-security" },
  { id: "banned-flag/ignore-certificate-errors", regex: /(?:^|[\s"'=,;])--ignore-certificate-errors(?:-[a-z0-9-]+)?(?=$|[\s"'=,;])/i, label: "--ignore-certificate-errors" },
  { id: "banned-flag/ignore-ssl-errors", regex: /(?:^|[\s"'=,;])--ignore-ssl-errors(?=$|[\s"'=,;])/i, label: "--ignore-ssl-errors" },
  { id: "banned-flag/allow-running-insecure-content", regex: /(?:^|[\s"'=,;])--allow-running-insecure-content(?=$|[\s"'=,;])/i, label: "--allow-running-insecure-content" },
  { id: "banned-flag/disable-certificate-transparency", regex: /(?:^|[\s"'=,;])--disable-certificate-transparency(?=$|[\s"'=,;])/i, label: "--disable-certificate-transparency" },
  { id: "banned-flag/allow-file-access-from-files", regex: /(?:^|[\s"'=,;])--allow-file-access-from-files(?=$|[\s"'=,;])/i, label: "--allow-file-access-from-files" },
  { id: "banned-flag/allow-universal-access-from-files", regex: /(?:^|[\s"'=,;])--allow-universal-access-from-files(?=$|[\s"'=,;])/i, label: "--allow-universal-access-from-files" },
  { id: "banned-flag/remote-debugging-port", regex: /(?:^|[\s"'=,;])--remote-debugging-port(?=$|[\s"'=,;])/i, label: "--remote-debugging-port" },
  { id: "banned-flag/remote-debugging-pipe", regex: /(?:^|[\s"'=,;])--remote-debugging-pipe(?=$|[\s"'=,;])/i, label: "--remote-debugging-pipe" },
  { id: "banned-flag/remote-debugging-address", regex: /(?:^|[\s"'=,;])--remote-debugging-address(?=$|[\s"'=,;])/i, label: "--remote-debugging-address" },
  { id: "banned-flag/remote-allow-origins", regex: /(?:^|[\s"'=,;])--remote-allow-origins(?=$|[\s"'=,;])/i, label: "--remote-allow-origins" },
  { id: "banned-flag/disable-site-isolation-trials", regex: /(?:^|[\s"'=,;])--disable-site-isolation-trials(?=$|[\s"'=,;])/i, label: "--disable-site-isolation-trials" },
  { id: "banned-flag/disable-site-isolation-feature", regex: /--disable-features=[^\s"']*(?:IsolateOrigins|SitePerProcess)/i, label: "--disable-features=IsolateOrigins/SitePerProcess" },
  { id: "banned-flag/unsafely-treat-insecure-origin", regex: /(?:^|[\s"'=,;])--unsafely-treat-insecure-origin-as-secure(?=$|[\s"'=,;])/i, label: "--unsafely-treat-insecure-origin-as-secure" },
  { id: "banned-flag/webkit-disable-sandbox", regex: /\bWEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS\b/, label: "WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS" },
  { id: "banned-flag/webkit-inspector-server", regex: /\bWEBKIT_INSPECTOR_(?:HTTP_)?SERVER\b/, label: "WEBKIT_INSPECTOR_SERVER / WEBKIT_INSPECTOR_HTTP_SERVER" },
  { id: "banned-flag/load-extension", regex: /(?:^|[\s"'=,;])--load-extension(?:=[^\s"'=,;]+)?(?=$|[\s"'=,;])/i, label: "--load-extension (unauthorized extension sideloading)" },
  { id: "banned-flag/disable-extensions-except", regex: /(?:^|[\s"'=,;])--disable-extensions-except(?:=[^\s"'=,;]+)?(?=$|[\s"'=,;])/i, label: "--disable-extensions-except (unauthorized extension sideloading)" },
];

const INSECURE_WEBVIEW_BOOLEAN_KEYS = [
  { key: "nodeIntegration", forbidden: true, id: "insecure-key/node-integration" },
  { key: "nodeIntegrationInWorker", forbidden: true, id: "insecure-key/node-integration-worker" },
  { key: "nodeIntegrationInSubFrames", forbidden: true, id: "insecure-key/node-integration-subframes" },
  { key: "webSecurity", forbidden: false, id: "insecure-key/web-security-disabled" },
  { key: "contextIsolation", forbidden: false, id: "insecure-key/context-isolation-disabled" },
  { key: "sandbox", forbidden: false, id: "insecure-key/sandbox-disabled" },
  { key: "allowRunningInsecureContent", forbidden: true, id: "insecure-key/allow-running-insecure-content" },
  { key: "enableRemoteModule", forbidden: true, id: "insecure-key/enable-remote-module" },
  { key: "dangerousInsecureTransportProtocol", forbidden: true, id: "tauri-updater/insecure-transport" },
  { key: "dangerous-insecure-transport-protocol", forbidden: true, id: "tauri-updater/insecure-transport" },
  { key: "dangerousAcceptInvalidCerts", forbidden: true, id: "tauri-updater/accept-invalid-certs" },
  { key: "dangerous-accept-invalid-certs", forbidden: true, id: "tauri-updater/accept-invalid-certs" },
  { key: "dangerousAcceptInvalidHostnames", forbidden: true, id: "tauri-updater/accept-invalid-hostnames" },
  { key: "dangerous-accept-invalid-hostnames", forbidden: true, id: "tauri-updater/accept-invalid-hostnames" },
  { key: "allowDowngrades", forbidden: true, id: "tauri-updater/allow-downgrades" },
  { key: "allow-downgrades", forbidden: true, id: "tauri-updater/allow-downgrades" },
];

const MACOS_FORBIDDEN_PLIST_TRUE_KEYS = [
  { key: "NSAllowsArbitraryLoads", id: "macos-plist/ats-arbitrary-loads", message: "ATS bypass NSAllowsArbitraryLoads must not be true" },
  { key: "com.apple.security.get-task-allow", id: "macos-entitlement/get-task-allow", message: "Debug entitlement com.apple.security.get-task-allow must not be true in release" },
  { key: "com.apple.security.cs.disable-library-validation", id: "macos-entitlement/disable-library-validation", message: "Hardened runtime bypass disable-library-validation must not be true" },
  { key: "com.apple.security.cs.allow-dyld-environment-variables", id: "macos-entitlement/allow-dyld-env", message: "Hardened runtime bypass allow-dyld-environment-variables must not be true" },
  { key: "com.apple.security.cs.disable-executable-page-protection", id: "macos-entitlement/disable-exec-page-protection", message: "Hardened runtime bypass disable-executable-page-protection must not be true" },
  { key: "com.apple.security.cs.allow-unsigned-executable-memory", id: "macos-entitlement/allow-unsigned-exec-memory", message: "Hardened runtime bypass allow-unsigned-executable-memory must not be true" },
];

function relPath(rootDir, filePath) {
  const rel = path.relative(rootDir, filePath);
  return rel && !rel.startsWith("..") ? rel.split(path.sep).join("/") : filePath;
}

function addFinding(findings, { rule, file, message, detail }) {
  findings.push({
    rule,
    file,
    message,
    ...(detail ? { detail } : {}),
  });
}

function scanTextForBannedFlags(text, fileLabel, findings) {
  for (const rule of BANNED_FLAG_RULES) {
    if (rule.regex.test(text)) {
      addFinding(findings, {
        rule: rule.id,
        file: fileLabel,
        message: `Banned dangerous switch detected: ${rule.label}`,
      });
    }
  }
}

function stripRustTestModules(source) {
  let out = "";
  let i = 0;
  const markerRe = /#\[cfg\([^)]*\btest\b[^)]*\)\]\s*(?:pub\s+)?mod\s+[A-Za-z0-9_]+\s*\{/g;
  while (i < source.length) {
    markerRe.lastIndex = i;
    const match = markerRe.exec(source);
    if (!match) {
      out += source.slice(i);
      break;
    }
    out += source.slice(i, match.index);
    let depth = 1;
    let j = match.index + match[0].length;
    while (j < source.length && depth > 0) {
      const ch = source[j];
      if (ch === "{") depth += 1;
      else if (ch === "}") depth -= 1;
      j += 1;
    }
    i = j;
  }
  return out;
}

function parseCspDirectives(csp) {
  const directives = new Map();
  if (typeof csp === "string") {
    for (const rawPart of csp.split(";")) {
      const part = rawPart.trim();
      if (!part) continue;
      const tokens = part.split(/\s+/);
      const name = tokens[0].toLowerCase();
      directives.set(name, tokens.slice(1));
    }
    return directives;
  }
  if (csp && typeof csp === "object" && !Array.isArray(csp)) {
    for (const [k, v] of Object.entries(csp)) {
      const name = k.toLowerCase();
      if (Array.isArray(v)) {
        directives.set(name, v.map(String));
      } else if (typeof v === "string") {
        directives.set(name, v.trim().split(/\s+/).filter(Boolean));
      }
    }
    return directives;
  }
  return null;
}

function auditCsp(csp, fileLabel, findings) {
  const directives = parseCspDirectives(csp);
  if (!directives || directives.size === 0) {
    addFinding(findings, {
      rule: "tauri-csp/missing",
      file: fileLabel,
      message: "app.security.csp must be a non-empty CSP string or directive map",
    });
    return;
  }

  const hasScriptSrc = (directives.get("script-src") ?? []).length > 0;
  const hasDefaultSrc = (directives.get("default-src") ?? []).length > 0;
  if (!hasScriptSrc && !hasDefaultSrc) {
    addFinding(findings, {
      rule: "tauri-csp/missing-script-policy",
      file: fileLabel,
      message: "app.security.csp must define a non-empty script-src or default-src directive",
    });
  }

  for (const [name, tokens] of directives.entries()) {
    const lowerTokens = tokens.map((t) => t.toLowerCase());
    if (lowerTokens.includes("'unsafe-eval'")) {
      addFinding(findings, {
        rule: "tauri-csp/unsafe-eval",
        file: fileLabel,
        message: `CSP directive '${name}' must not allow 'unsafe-eval'`,
      });
    }
    if (name === "default-src" || name === "script-src") {
      if (lowerTokens.includes("'unsafe-inline'")) {
        addFinding(findings, {
          rule: "tauri-csp/unsafe-inline-script",
          file: fileLabel,
          message: `CSP directive '${name}' must not allow 'unsafe-inline'`,
        });
      }
      if (lowerTokens.includes("*")) {
        addFinding(findings, {
          rule: "tauri-csp/wildcard-source",
          file: fileLabel,
          message: `CSP directive '${name}' must not use wildcard '*'`,
        });
      }
      if (lowerTokens.includes("data:")) {
        addFinding(findings, {
          rule: "tauri-csp/data-script",
          file: fileLabel,
          message: `CSP directive '${name}' must not allow 'data:'`,
        });
      }
      if (lowerTokens.some((t) => t === "http:" || t.startsWith("http://"))) {
        addFinding(findings, {
          rule: "tauri-csp/cleartext-script",
          file: fileLabel,
          message: `CSP directive '${name}' must not allow cleartext HTTP sources`,
        });
      }
    }
    if (name === "connect-src") {
      for (const tok of lowerTokens) {
        if (tok === "http:" || (tok.startsWith("http://") && tok !== "http://ipc.localhost")) {
          addFinding(findings, {
            rule: "tauri-csp/cleartext-connect",
            file: fileLabel,
            message: `CSP connect-src must not allow cleartext HTTP source '${tok}' (only http://ipc.localhost is permitted for Tauri IPC)`,
          });
        }
      }
    }
  }
}

function walkJsonForFlagsAndKeys(value, fileLabel, findings, keyPath = "$") {
  if (typeof value === "string") {
    for (const rule of BANNED_FLAG_RULES) {
      if (rule.regex.test(value)) {
        addFinding(findings, {
          rule: rule.id,
          file: fileLabel,
          message: `Banned dangerous switch '${rule.label}' found at ${keyPath}`,
          detail: value,
        });
      }
    }
    return;
  }
  if (Array.isArray(value)) {
    value.forEach((item, idx) => walkJsonForFlagsAndKeys(item, fileLabel, findings, `${keyPath}[${idx}]`));
    return;
  }
  if (value && typeof value === "object") {
    for (const [k, v] of Object.entries(value)) {
      const childPath = `${keyPath}.${k}`;
      for (const check of INSECURE_WEBVIEW_BOOLEAN_KEYS) {
        if (k === check.key && v === check.forbidden) {
          addFinding(findings, {
            rule: check.id,
            file: fileLabel,
            message: `Insecure setting ${childPath} = ${JSON.stringify(v)} is forbidden in release configs`,
          });
        }
      }
      walkJsonForFlagsAndKeys(v, fileLabel, findings, childPath);
    }
  }
}

function auditTauriJsonConfig(filePath, rootDir, isBase, findings, extraPlistTargets) {
  const fileLabel = relPath(rootDir, filePath);
  let raw;
  try {
    raw = fs.readFileSync(filePath, "utf8");
  } catch (err) {
    addFinding(findings, {
      rule: "config/unreadable",
      file: fileLabel,
      message: `Unable to read Tauri config: ${err instanceof Error ? err.message : String(err)}`,
    });
    return;
  }

  let cfg;
  try {
    cfg = JSON.parse(raw);
  } catch (err) {
    addFinding(findings, {
      rule: "config/invalid-json",
      file: fileLabel,
      message: `Invalid JSON in Tauri config: ${err instanceof Error ? err.message : String(err)}`,
    });
    return;
  }

  if (!cfg || typeof cfg !== "object" || Array.isArray(cfg)) {
    addFinding(findings, {
      rule: "config/invalid-json",
      file: fileLabel,
      message: "Tauri config root must be a JSON object",
    });
    return;
  }

  walkJsonForFlagsAndKeys(cfg, fileLabel, findings);

  const app = cfg.app && typeof cfg.app === "object" ? cfg.app : undefined;
  const withGlobalTauri = app?.withGlobalTauri ?? app?.["with-global-tauri"];
  if (isBase) {
    if (!app || withGlobalTauri !== false) {
      addFinding(findings, {
        rule: "tauri-global-api/enabled",
        file: fileLabel,
        message: "Base tauri.conf.json must explicitly set app.withGlobalTauri to false",
      });
    }
  } else if (withGlobalTauri === true) {
    addFinding(findings, {
      rule: "tauri-global-api/enabled",
      file: fileLabel,
      message: "Override config must not enable app.withGlobalTauri",
    });
  }

  const security = app?.security && typeof app.security === "object" ? app.security : undefined;
  if (isBase) {
    if (!security || security.csp === undefined || security.csp === null) {
      addFinding(findings, {
        rule: "tauri-csp/missing",
        file: fileLabel,
        message: "Base tauri.conf.json must define a non-null app.security.csp",
      });
    } else {
      auditCsp(security.csp, fileLabel, findings);
    }
  } else if (security && Object.prototype.hasOwnProperty.call(security, "csp")) {
    auditCsp(security.csp, fileLabel, findings);
  }

  for (const key of ["dangerousDisableAssetCspModification", "dangerous-disable-asset-csp-modification"]) {
    if (security && Object.prototype.hasOwnProperty.call(security, key)) {
      const val = security[key];
      if (val === true || (Array.isArray(val) && val.length > 0)) {
        addFinding(findings, {
          rule: "tauri-csp/disable-asset-csp-modification",
          file: fileLabel,
          message: `app.security.${key} must not be enabled in release configs`,
        });
      }
    }
  }

  if (security?.assetProtocol?.enable === true) {
    const scope = security.assetProtocol.scope;
    const patterns = Array.isArray(scope)
      ? scope
      : Array.isArray(scope?.allow)
        ? scope.allow
        : [];
    if (patterns.length === 0) {
      addFinding(findings, {
        rule: "tauri-asset-protocol/unscoped",
        file: fileLabel,
        message: "Enabled app.security.assetProtocol must specify a non-empty allow scope",
      });
    } else if (
      patterns.some((p) => {
        const s = String(p).trim();
        return s === "*" || s === "**" || s === "/" || s === "/**" || /^[a-z]:[\\/]\*\*$/i.test(s);
      })
    ) {
      addFinding(findings, {
        rule: "tauri-asset-protocol/wildcard-scope",
        file: fileLabel,
        message: "app.security.assetProtocol scope must not expose wildcard root filesystem access",
      });
    }
  }

  if (Array.isArray(app?.windows)) {
    app.windows.forEach((win, idx) => {
      if (!win || typeof win !== "object") return;
      if (win.devtools === true) {
        addFinding(findings, {
          rule: "tauri-window/devtools-enabled",
          file: fileLabel,
          message: `app.windows[${idx}].devtools must not be true in static release config`,
        });
      }
      if (typeof win.url === "string" && /^http:\/\//i.test(win.url.trim())) {
        addFinding(findings, {
          rule: "tauri-window/cleartext-url",
          file: fileLabel,
          message: `app.windows[${idx}].url must not load a cleartext HTTP URL in release config`,
        });
      }
    });
  }

  const updater = cfg.plugins?.updater;
  if (updater && typeof updater === "object") {
    if (isBase || Object.prototype.hasOwnProperty.call(updater, "pubkey")) {
      if (typeof updater.pubkey !== "string" || updater.pubkey.trim().length === 0) {
        addFinding(findings, {
          rule: "tauri-updater/missing-pubkey",
          file: fileLabel,
          message: "plugins.updater.pubkey must be a non-empty public key",
        });
      } else if (Buffer.from(updater.pubkey, "base64").toString("utf8").trim().split(/\r?\n/)[1] !== INSTALLED_UPDATER_KEY) {
        addFinding(findings, {
          rule: "tauri-updater/key-continuity",
          file: fileLabel,
          message: "Updater key differs from installed clients. Ship a signed migration before rotating keys (docs/signing.md).",
        });
      }
    }
    if (isBase || Object.prototype.hasOwnProperty.call(updater, "endpoints")) {
      if (!Array.isArray(updater.endpoints) || updater.endpoints.length === 0) {
        addFinding(findings, {
          rule: "tauri-updater/missing-endpoints",
          file: fileLabel,
          message: "plugins.updater.endpoints must be a non-empty array of HTTPS URLs",
        });
      } else {
        for (const endpoint of updater.endpoints) {
          if (typeof endpoint !== "string" || !/^https:\/\//i.test(endpoint.trim())) {
            addFinding(findings, {
              rule: "tauri-updater/non-https-endpoint",
              file: fileLabel,
              message: `plugins.updater endpoint must use HTTPS: ${String(endpoint)}`,
            });
          }
        }
      }
    }
  } else if (isBase) {
    addFinding(findings, {
      rule: "tauri-updater/missing-config",
      file: fileLabel,
      message: "Base tauri.conf.json must configure plugins.updater with pubkey and HTTPS endpoints",
    });
  }

  if (cfg.bundle?.macOS?.hardenedRuntime === false) {
    addFinding(findings, {
      rule: "macos-hardening/hardened-runtime-disabled",
      file: fileLabel,
      message: "bundle.macOS.hardenedRuntime must not be false in release config",
    });
  }

  const macEntitlements = cfg.bundle?.macOS?.entitlements;
  if (typeof macEntitlements === "string" && macEntitlements.trim().length > 0) {
    const resolved = path.resolve(path.dirname(filePath), macEntitlements);
    if (!fs.existsSync(resolved)) {
      addFinding(findings, {
        rule: "macos-entitlement/missing-file",
        file: fileLabel,
        message: `Configured bundle.macOS.entitlements file does not exist: ${macEntitlements}`,
      });
    } else {
      extraPlistTargets.add(resolved);
    }
  }
}

function auditTauriTextOverride(filePath, rootDir, findings) {
  const fileLabel = relPath(rootDir, filePath);
  const raw = fs.readFileSync(filePath, "utf8");
  scanTextForBannedFlags(raw, fileLabel, findings);

  const keyChecks = [
    { regex: /(?:^|[\s{,])["']?(?:withGlobalTauri|with-global-tauri)["']?\s*[:=]\s*true\b/m, rule: "tauri-global-api/enabled", message: "Config override must not enable withGlobalTauri" },
    { regex: /(?:^|[\s{,])["']?(?:dangerousDisableAssetCspModification|dangerous-disable-asset-csp-modification)["']?\s*[:=]\s*true\b/m, rule: "tauri-csp/disable-asset-csp-modification", message: "Config override must not enable dangerousDisableAssetCspModification" },
    { regex: /(?:^|[\s{,])["']?(?:dangerousInsecureTransportProtocol|dangerous-insecure-transport-protocol)["']?\s*[:=]\s*true\b/m, rule: "tauri-updater/insecure-transport", message: "Config override must not enable dangerousInsecureTransportProtocol" },
    { regex: /(?:^|[\s{,])["']?(?:dangerousAcceptInvalidCerts|dangerous-accept-invalid-certs)["']?\s*[:=]\s*true\b/m, rule: "tauri-updater/accept-invalid-certs", message: "Config override must not enable dangerousAcceptInvalidCerts" },
    { regex: /(?:^|[\s{,])["']?(?:dangerousAcceptInvalidHostnames|dangerous-accept-invalid-hostnames)["']?\s*[:=]\s*true\b/m, rule: "tauri-updater/accept-invalid-hostnames", message: "Config override must not enable dangerousAcceptInvalidHostnames" },
    { regex: /(?:^|[\s{,])["']?(?:allowDowngrades|allow-downgrades)["']?\s*[:=]\s*true\b/m, rule: "tauri-updater/allow-downgrades", message: "Config override must not enable allowDowngrades" },
    { regex: /(?:^|[\s{,])["']?nodeIntegration["']?\s*[:=]\s*true\b/m, rule: "insecure-key/node-integration", message: "Config override must not enable nodeIntegration" },
    { regex: /(?:^|[\s{,])["']?webSecurity["']?\s*[:=]\s*false\b/m, rule: "insecure-key/web-security-disabled", message: "Config override must not disable webSecurity" },
    { regex: /(?:^|[\s{,])["']?contextIsolation["']?\s*[:=]\s*false\b/m, rule: "insecure-key/context-isolation-disabled", message: "Config override must not disable contextIsolation" },
    { regex: /(?:^|[\s{,])["']?sandbox["']?\s*[:=]\s*false\b/m, rule: "insecure-key/sandbox-disabled", message: "Config override must not disable sandbox" },
    { regex: /(?:^|[\s{,])["']?(?:hardenedRuntime|hardened-runtime)["']?\s*[:=]\s*false\b/m, rule: "macos-hardening/hardened-runtime-disabled", message: "Config override must not disable macOS hardenedRuntime" },
  ];
  for (const check of keyChecks) {
    if (check.regex.test(raw)) {
      addFinding(findings, { rule: check.rule, file: fileLabel, message: check.message });
    }
  }
}

function auditCapabilities(rootDir, findings, auditedFiles) {
  const capDir = path.join(rootDir, "src-tauri", "capabilities");
  if (!fs.existsSync(capDir) || !fs.statSync(capDir).isDirectory()) {
    addFinding(findings, {
      rule: "capability/missing-dir",
      file: "src-tauri/capabilities",
      message: "src-tauri/capabilities directory must exist",
    });
    return;
  }

  const jsonFiles = fs
    .readdirSync(capDir)
    .filter((name) => name.endsWith(".json"))
    .sort()
    .map((name) => path.join(capDir, name));

  if (jsonFiles.length === 0) {
    addFinding(findings, {
      rule: "capability/missing-files",
      file: "src-tauri/capabilities",
      message: "At least one capability JSON file must exist in src-tauri/capabilities",
    });
    return;
  }

  for (const filePath of jsonFiles) {
    const fileLabel = relPath(rootDir, filePath);
    auditedFiles.push(fileLabel);
    let cap;
    try {
      cap = JSON.parse(fs.readFileSync(filePath, "utf8"));
    } catch (err) {
      addFinding(findings, {
        rule: "capability/invalid-json",
        file: fileLabel,
        message: `Invalid JSON in capability file: ${err instanceof Error ? err.message : String(err)}`,
      });
      continue;
    }

    if (Array.isArray(cap.windows) && cap.windows.length > 0) {
      addFinding(findings, {
        rule: "capability/windows-scope",
        file: fileLabel,
        message: "Capabilities must not use 'windows' (grants IPC access to untrusted content child webviews)",
      });
    }

    if (cap.remote !== undefined && cap.remote !== null) {
      addFinding(findings, {
        rule: "capability/remote-urls",
        file: fileLabel,
        message: "Release capabilities must not grant IPC access to remote URLs",
      });
    }

    if (cap.local === false) {
      addFinding(findings, {
        rule: "capability/local-false",
        file: fileLabel,
        message: "Release capabilities must not set local: false",
      });
    }

    if (!Array.isArray(cap.webviews) || cap.webviews.length === 0) {
      addFinding(findings, {
        rule: "capability/missing-webviews",
        file: fileLabel,
        message: "Capability must explicitly scope 'webviews' to trusted shell labels",
      });
    } else {
      for (const pattern of cap.webviews) {
        if (typeof pattern !== "string" || !ALLOWED_SHELL_WEBVIEW_PATTERNS.has(pattern)) {
          addFinding(findings, {
            rule: "capability/untrusted-webview",
            file: fileLabel,
            message: `Capability grants access to non-shell webview pattern '${String(pattern)}'`,
          });
        }
      }
    }

    if (Array.isArray(cap.permissions)) {
      for (const perm of cap.permissions) {
        const permId = typeof perm === "string" ? perm : perm?.identifier;
        if (typeof permId === "string" && permId.includes("*")) {
          addFinding(findings, {
            rule: "capability/wildcard-permission",
            file: fileLabel,
            message: `Capability must not contain wildcard permission '${permId}'`,
          });
        }
      }
    }
  }
}

function auditPlistOrEntitlements(filePath, rootDir, findings) {
  const fileLabel = relPath(rootDir, filePath);
  const raw = fs.readFileSync(filePath, "utf8");
  scanTextForBannedFlags(raw, fileLabel, findings);

  for (const check of MACOS_FORBIDDEN_PLIST_TRUE_KEYS) {
    const escapedKey = check.key.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const regex = new RegExp(`<key>\\s*${escapedKey}\\s*<\\/key>\\s*<true\\s*\\/>`, "i");
    if (regex.test(raw)) {
      addFinding(findings, {
        rule: check.id,
        file: fileLabel,
        message: check.message,
      });
    }
  }
}

function auditCargoToml(filePath, rootDir, findings) {
  const fileLabel = relPath(rootDir, filePath);
  const raw = fs.readFileSync(filePath, "utf8");
  scanTextForBannedFlags(raw, fileLabel, findings);

  let inReleaseProfile = false;
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (trimmed.startsWith("#") || trimmed.length === 0) continue;
    if (trimmed.startsWith("[")) {
      inReleaseProfile = /^\[profile\.release\]$/i.test(trimmed);
      continue;
    }
    if (inReleaseProfile && /^debug-assertions\s*=\s*true(?:\s|#|$)/.test(trimmed)) {
      addFinding(findings, {
        rule: "cargo-profile/release-debug-assertions",
        file: fileLabel,
        message: "[profile.release] must not enable debug-assertions = true",
      });
    }
  }
}

const RUST_TLS_BYPASS_RULES = [
  {
    regex: /\bdanger_accept_invalid_certs\s*\(\s*true\s*\)/,
    rule: "tls-bypass/danger-accept-invalid-certs",
    message: "TLS certificate verification bypass danger_accept_invalid_certs(true) is forbidden",
  },
  {
    regex: /\bdanger_accept_invalid_hostnames\s*\(\s*true\s*\)/,
    rule: "tls-bypass/danger-accept-invalid-hostnames",
    message: "TLS hostname verification bypass danger_accept_invalid_hostnames(true) is forbidden",
  },
  {
    regex: /\bdisable_verification\s*\(\s*true\s*\)/,
    rule: "tls-bypass/ureq-disable-verification",
    message: "ureq TLS bypass disable_verification(true) is forbidden",
  },
  {
    regex: /\bTLSErrorsPolicy::Ignore\b/,
    rule: "tls-bypass/webkit-tls-errors-ignore",
    message: "WebKitGTK TLSErrorsPolicy::Ignore bypass is forbidden",
  },
  {
    regex: /\ballow_tls_certificate_for_host\s*\(/,
    rule: "tls-bypass/webkit-allow-tls-cert",
    message: "WebKitGTK allow_tls_certificate_for_host bypass is forbidden in release code",
  },
  {
    regex: /\bimpl\b[^\n{]*\bServerCertVerifier\b/,
    rule: "tls-bypass/rustls-custom-verifier",
    message: "Custom rustls ServerCertVerifier bypass is forbidden in release code",
  },
  {
    regex: /\bCOREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW\b/,
    rule: "tls-bypass/webview2-cert-allow",
    message: "WebView2 COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW bypass is forbidden",
  },
  {
    regex: /\bNSURLSessionAuthChallengeUseCredential\b/,
    rule: "tls-bypass/wkwebview-cert-allow",
    message: "macOS NSURLSessionAuthChallengeUseCredential TLS bypass is forbidden",
  },
];

function scanRustForTlsBypasses(rawNoTests, fileLabel, findings) {
  for (const check of RUST_TLS_BYPASS_RULES) {
    if (check.regex.test(rawNoTests)) {
      addFinding(findings, {
        rule: check.rule,
        file: fileLabel,
        message: check.message,
      });
    }
  }
}

function collectRustSourceFiles(dir, out = []) {
  if (!fs.existsSync(dir) || !fs.statSync(dir).isDirectory()) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      collectRustSourceFiles(full, out);
    } else if (entry.isFile() && entry.name.endsWith(".rs") && !entry.name.endsWith("_tests.rs")) {
      out.push(full);
    }
  }
  return out;
}

function auditRuntimeAndDistributionText(filePath, rootDir, kind, findings) {
  const fileLabel = relPath(rootDir, filePath);
  let raw = fs.readFileSync(filePath, "utf8");
  if (kind === "rust") {
    raw = stripRustTestModules(raw);
  }
  scanTextForBannedFlags(raw, fileLabel, findings);

  if (kind === "rust") {
    scanRustForTlsBypasses(raw, fileLabel, findings);
  }

  if (kind === "shell" || kind === "workflow") {
    for (const line of raw.split(/\r?\n/)) {
      const trimmed = line.trim();
      if (trimmed.startsWith("#")) continue;
      if (/\bcurl\b/.test(trimmed) && (/(?:^|\s)--insecure(?=\s|$)/.test(trimmed) || /(?:^|\s)-[a-zA-Z]*k[a-zA-Z]*(?=\s|$)/.test(trimmed))) {
        addFinding(findings, {
          rule: "tls-bypass/curl-insecure",
          file: fileLabel,
          message: "curl must not disable TLS certificate verification (-k / --insecure)",
          detail: trimmed,
        });
      }
    }
  }

  if (kind === "powershell" || kind === "workflow") {
    if (/(?:^|\s)-SkipCertificateCheck(?=\s|$)/i.test(raw)) {
      addFinding(findings, {
        rule: "tls-bypass/pwsh-skip-cert-check",
        file: fileLabel,
        message: "PowerShell downloads must not pass -SkipCertificateCheck",
      });
    }
    if (/ServerCertificateValidationCallback/i.test(raw)) {
      addFinding(findings, {
        rule: "tls-bypass/dotnet-cert-callback",
        file: fileLabel,
        message: "PowerShell scripts must not override ServerCertificateValidationCallback",
      });
    }
  }
}

export function auditReleaseConfig({ rootDir = process.cwd(), extraConfigs = [] } = {}) {
  const resolvedRoot = path.resolve(rootDir);
  const findings = [];
  const auditedFiles = [];
  const extraPlistTargets = new Set();

  const srcTauriDir = path.join(resolvedRoot, "src-tauri");
  const baseTauriConfig = path.join(srcTauriDir, "tauri.conf.json");

  if (!fs.existsSync(baseTauriConfig)) {
    addFinding(findings, {
      rule: "config/missing-base",
      file: "src-tauri/tauri.conf.json",
      message: "Required base config src-tauri/tauri.conf.json does not exist",
    });
  } else {
    auditedFiles.push(relPath(resolvedRoot, baseTauriConfig));
    auditTauriJsonConfig(baseTauriConfig, resolvedRoot, true, findings, extraPlistTargets);
  }

  // Auto-discover platform/environment Tauri config overrides in src-tauri/
  if (fs.existsSync(srcTauriDir) && fs.statSync(srcTauriDir).isDirectory()) {
    const entries = fs.readdirSync(srcTauriDir).sort();
    for (const name of entries) {
      const fullPath = path.join(srcTauriDir, name);
      if (!fs.statSync(fullPath).isFile()) continue;

      if (name !== "tauri.conf.json" && /^tauri\..+\.json$/i.test(name)) {
        auditedFiles.push(relPath(resolvedRoot, fullPath));
        auditTauriJsonConfig(fullPath, resolvedRoot, false, findings, extraPlistTargets);
      } else if (/^Tauri(\.[^.]+)?\.toml$/i.test(name) || /^tauri(?:\..+)?\.json5$/i.test(name)) {
        auditedFiles.push(relPath(resolvedRoot, fullPath));
        auditTauriTextOverride(fullPath, resolvedRoot, findings);
      } else if (/\.(plist|entitlements)$/i.test(name)) {
        extraPlistTargets.add(fullPath);
      }
    }
  }

  // Audit explicitly passed --extra-config overrides (e.g., CI-generated updater-ci.json)
  for (const cfgPath of extraConfigs) {
    const resolvedExtra = path.isAbsolute(cfgPath) ? cfgPath : path.resolve(resolvedRoot, cfgPath);
    if (!fs.existsSync(resolvedExtra)) {
      addFinding(findings, {
        rule: "config/missing-extra",
        file: relPath(resolvedRoot, resolvedExtra),
        message: `Specified extra config file does not exist: ${cfgPath}`,
      });
      continue;
    }
    auditedFiles.push(relPath(resolvedRoot, resolvedExtra));
    if (/\.(toml|json5)$/i.test(resolvedExtra)) {
      auditTauriTextOverride(resolvedExtra, resolvedRoot, findings);
    } else {
      auditTauriJsonConfig(resolvedExtra, resolvedRoot, false, findings, extraPlistTargets);
    }
  }

  // Capabilities
  auditCapabilities(resolvedRoot, findings, auditedFiles);

  // macOS plist & entitlements
  for (const plistPath of Array.from(extraPlistTargets).sort()) {
    auditedFiles.push(relPath(resolvedRoot, plistPath));
    auditPlistOrEntitlements(plistPath, resolvedRoot, findings);
  }

  const readRegularFileUtf8 = (filePath) => {
    let fd;
    try {
      fd = fs.openSync(filePath, "r");
    } catch {
      return null;
    }
    try {
      if (!fs.fstatSync(fd).isFile()) return null;
      return fs.readFileSync(fd, "utf8");
    } finally {
      fs.closeSync(fd);
    }
  };

  // Linux .desktop files
  const packagingDir = path.join(resolvedRoot, "packaging");
  if (fs.existsSync(packagingDir) && fs.statSync(packagingDir).isDirectory()) {
    for (const name of fs.readdirSync(packagingDir).sort()) {
      if (!name.endsWith(".desktop")) continue;
      const fullPath = path.join(packagingDir, name);
      const rawDesktop = readRegularFileUtf8(fullPath);
      if (rawDesktop === null) continue;
      const label = relPath(resolvedRoot, fullPath);
      auditedFiles.push(label);
      scanTextForBannedFlags(rawDesktop, label, findings);
    }
  }

  // Windows installer hooks / WiX configs
  const winDir = path.join(srcTauriDir, "windows");
  if (fs.existsSync(winDir) && fs.statSync(winDir).isDirectory()) {
    for (const name of fs.readdirSync(winDir).sort()) {
      if (!/\.(nsh|wxs|nsi)$/i.test(name)) continue;
      const fullPath = path.join(winDir, name);
      const rawWin = readRegularFileUtf8(fullPath);
      if (rawWin === null) continue;
      const label = relPath(resolvedRoot, fullPath);
      auditedFiles.push(label);
      scanTextForBannedFlags(rawWin, label, findings);
    }
  }

  // Cargo.toml
  const cargoToml = path.join(srcTauriDir, "Cargo.toml");
  if (fs.existsSync(cargoToml)) {
    auditedFiles.push(relPath(resolvedRoot, cargoToml));
    auditCargoToml(cargoToml, resolvedRoot, findings);
  }

  // Shipping runtime flag sources, installer scripts, and release workflow
  const runtimeAndDistFiles = [
    { rel: "src-tauri/src/main.rs", kind: "rust" },
    { rel: "src-tauri/src/platform/mod.rs", kind: "rust" },
    { rel: "installer.sh", kind: "shell" },
    { rel: "installer.ps1", kind: "powershell" },
    { rel: "scripts/install-local-release.sh", kind: "shell" },
    { rel: ".github/workflows/release.yml", kind: "workflow" },
  ];
  for (const target of runtimeAndDistFiles) {
    const fullPath = path.join(resolvedRoot, target.rel);
    if (fs.existsSync(fullPath) && fs.statSync(fullPath).isFile()) {
      auditedFiles.push(target.rel);
      auditRuntimeAndDistributionText(fullPath, resolvedRoot, target.kind, findings);
    }
  }

  // Phase 4, 7 & 8: Audit ALL production Rust sources under src-tauri/src/ for TLS validation
  // bypasses, plaintext WebKitGTK cookie jars (which wipe restored encrypted cookies), and
  // unauthorized third-party browser extension sideloading APIs.
  const alreadyAudited = new Set(auditedFiles);
  for (const rsPath of collectRustSourceFiles(path.join(srcTauriDir, "src"))) {
    const label = relPath(resolvedRoot, rsPath);
    if (alreadyAudited.has(label)) continue;
    auditedFiles.push(label);
    const stripped = stripRustTestModules(fs.readFileSync(rsPath, "utf8"));
    scanRustForTlsBypasses(stripped, label, findings);
    if (/\b(?:CookiePersistentStorage::Sqlite|set_persistent_storage\s*\()/.test(stripped)) {
      addFinding(findings, {
        rule: "storage/plaintext-webkit-cookie-jar",
        file: label,
        message:
          "WebKitGTK CookieManager must remain in-memory (plaintext CookiePersistentStorage::Sqlite wipes restored encrypted cookies and leaks plaintext cookies on disk)",
      });
    }
    if (/\b(?:AreBrowserExtensionsEnabled|SetAreBrowserExtensionsEnabled|set_are_browser_extensions_enabled)\s*\(\s*true\s*\)/i.test(stripped)) {
      addFinding(findings, {
        rule: "extensions/sideloading-enabled",
        file: label,
        message: "Third-party browser extension sideloading must remain disabled by default in release builds",
      });
    }
  }

  return {
    ok: findings.length === 0,
    rootDir: resolvedRoot,
    auditedFiles: Array.from(new Set(auditedFiles)),
    findings,
  };
}

function parseCliArgs(argv) {
  let rootDir = process.cwd();
  const extraConfigs = [];
  let jsonOutput = false;

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--root" && argv[i + 1]) {
      rootDir = argv[++i];
    } else if (arg.startsWith("--root=")) {
      rootDir = arg.slice("--root=".length);
    } else if (arg === "--extra-config" && argv[i + 1]) {
      extraConfigs.push(argv[++i]);
    } else if (arg.startsWith("--extra-config=")) {
      extraConfigs.push(arg.slice("--extra-config=".length));
    } else if (arg === "--json") {
      jsonOutput = true;
    } else if (arg === "-h" || arg === "--help") {
      console.log(
        "Usage: node scripts/audit-release-config.mjs [--root <dir>] [--extra-config <path>]... [--json]",
      );
      process.exit(0);
    } else {
      console.error(`Unknown argument: ${arg}`);
      process.exit(2);
    }
  }

  return { rootDir, extraConfigs, jsonOutput };
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  const { rootDir, extraConfigs, jsonOutput } = parseCliArgs(process.argv.slice(2));
  const result = auditReleaseConfig({ rootDir, extraConfigs });

  if (jsonOutput) {
    console.log(JSON.stringify(result, null, 2));
  } else if (result.ok) {
    console.log(
      `Release config audit PASSED (${result.auditedFiles.length} files checked, 0 findings).`,
    );
    for (const file of result.auditedFiles) {
      console.log(`  - ${file}`);
    }
  } else {
    console.error(
      `Release config audit FAILED (${result.findings.length} finding(s) across ${result.auditedFiles.length} checked files):`,
    );
    for (const f of result.findings) {
      console.error(`  [${f.rule}] ${f.file}: ${f.message}`);
      if (f.detail) {
        console.error(`    value: ${f.detail}`);
      }
    }
  }

  process.exit(result.ok ? 0 : 1);
}
