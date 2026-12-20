import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import https from "node:https";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const INSTALLER_SH = path.join(REPO_ROOT, "installer.sh");
const INSTALLER_PS1 = path.join(REPO_ROOT, "installer.ps1");
const README_MD = path.join(REPO_ROOT, "README.md");
const TAURI_CONF = path.join(REPO_ROOT, "src-tauri", "tauri.conf.json");
const IS_LINUX = process.platform === "linux";
const IS_WIN = process.platform === "win32";

function sha256File(filePath: string): string {
  return crypto.createHash("sha256").update(fs.readFileSync(filePath)).digest("hex");
}

function getProvisionedMinisignPubkey(): string {
  const conf = JSON.parse(fs.readFileSync(TAURI_CONF, "utf8")) as {
    plugins?: { updater?: { pubkey?: string } };
  };
  const raw = conf.plugins?.updater?.pubkey ?? "";
  assert.ok(raw.length > 0, "tauri.conf.json must contain updater pubkey");
  const decoded = Buffer.from(raw, "base64").toString("utf8").trim().split(/\r?\n/);
  assert.equal(decoded.length, 2, "decoded minisign pubkey should have 2 lines");
  return decoded[1].trim();
}

function buildSyntheticMinisign(
  trustedComment: string,
  options: { raw?: boolean; untrustedComment?: string; sigLine?: string; globalSigLine?: string } = {},
): string {
  const untrusted = options.untrustedComment ?? "untrusted comment: signature from tauri secret key";
  const sigLine = options.sigLine ?? "RWSigPayloadStub0123456789ABCDEF";
  const globalSigLine = options.globalSigLine ?? "RWGlobalSigStub0123456789ABCDEF";
  const plain = `${untrusted}\n${sigLine}\ntrusted comment: ${trustedComment}\n${globalSigLine}\n`;
  return options.raw ? plain : Buffer.from(plain, "utf8").toString("base64");
}

function resolvePwshBinary(): string | null {
  const candidates = [process.env.PWSH_BIN, "pwsh"].filter((v): v is string => Boolean(v));
  for (const candidate of candidates) {
    const res = spawnSync(candidate, ["-NoProfile", "-NonInteractive", "-Command", "Write-Output ok"], {
      encoding: "utf8",
      env: { ...process.env, POWERSHELL_TELEMETRY_OPTOUT: "1" },
    });
    if (res.status === 0 && res.stdout.trim() === "ok") {
      return candidate;
    }
  }
  return null;
}

function hasOpenSsl(): boolean {
  const res = spawnSync("openssl", ["version"], { encoding: "utf8" });
  return res.status === 0;
}

function createTarGz(
  outPath: string,
  entries: Array<{ name: string; content?: Buffer | string; linkTo?: string; mode?: number }>,
): void {
  const py = `
import io, json, sys, tarfile
out_path, spec_json = sys.argv[1], sys.argv[2]
entries = json.loads(spec_json)
with tarfile.open(out_path, "w:gz") as tf:
    for e in entries:
        info = tarfile.TarInfo(name=e["name"])
        if "linkTo" in e and e["linkTo"] is not None:
            info.type = tarfile.SYMTYPE
            info.linkname = e["linkTo"]
            info.mode = 0o777
            tf.addfile(info)
        else:
            data = bytes(e["data"])
            info.size = len(data)
            info.mode = e.get("mode", 0o644)
            tf.addfile(info, io.BytesIO(data))
`;
  const spec = entries.map((e) => ({
    name: e.name,
    linkTo: e.linkTo ?? null,
    mode: e.mode ?? 0o644,
    data:
      e.content === undefined
        ? []
        : Array.from(Buffer.isBuffer(e.content) ? e.content : Buffer.from(e.content, "utf8")),
  }));
  const res = spawnSync("python3", ["-c", py, outPath, JSON.stringify(spec)], { encoding: "utf8" });
  assert.equal(res.status, 0, `python3 tarfile failed: ${res.stderr}`);
}

interface CurlRoute {
  body?: string;
  file?: string;
  effectiveUrl?: string;
  exitCode?: number;
}

interface ShSandboxOptions {
  args?: string[];
  routes?: Record<string, CurlRoute>;
  unameS?: string;
  unameM?: string;
  omitHashTools?: boolean;
  omitCodesign?: boolean;
  omitSpctl?: boolean;
  codesignVerifyExit?: number;
  codesignDetails?: string;
  spctlExit?: number;
  minisignMode?: "absent" | "valid" | "invalid" | "tampered-stdout";
  preexistingFiles?: Record<string, string>;
}

function runInstallerShSandbox(opts: ShSandboxOptions = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-sh-test-"));
  const home = path.join(root, "home");
  const prefix = path.join(home, ".local");
  const xdgData = path.join(home, ".local", "share");
  const xdgConfig = path.join(home, ".config");
  const xdgCache = path.join(home, ".cache");
  const stubBin = path.join(root, "stub-bin");
  const curlLog = path.join(root, "curl-log.jsonl");
  const routesPath = path.join(root, "routes.json");
  const minisignLog = path.join(root, "minisign.log");
  const xattrLog = path.join(root, "xattr.log");

  fs.mkdirSync(home, { recursive: true });
  fs.mkdirSync(stubBin, { recursive: true });
  fs.writeFileSync(routesPath, JSON.stringify(opts.routes ?? {}), "utf8");

  if (opts.preexistingFiles) {
    for (const [rel, content] of Object.entries(opts.preexistingFiles)) {
      const full = path.join(home, rel);
      fs.mkdirSync(path.dirname(full), { recursive: true });
      fs.writeFileSync(full, content, "utf8");
    }
  }

  const writeExe = (name: string, content: string) => {
    const p = path.join(stubBin, name);
    fs.writeFileSync(p, content, { mode: 0o755 });
  };

  // Stub curl in python3 to assert TLS flags and serve local fixture routes only.
  writeExe(
    "curl",
    `#!/usr/bin/env python3
import json, shutil, sys
args = sys.argv[1:]
with open(${JSON.stringify(curlLog)}, "a", encoding="utf-8") as log:
    log.write(json.dumps(args) + "\\n")
if "-k" in args or "--insecure" in args:
    sys.stderr.write("insecure curl flag forbidden\\n")
    sys.exit(99)
out_file = None
write_out = None
url = args[-1]
i = 0
while i < len(args):
    if args[i] == "-o" and i + 1 < len(args):
        out_file = args[i + 1]
        i += 2
        continue
    if args[i] == "-w" and i + 1 < len(args):
        write_out = args[i + 1]
        i += 2
        continue
    i += 1
routes = json.load(open(${JSON.stringify(routesPath)}, "r", encoding="utf-8"))
route = routes.get(url)
if route is None:
    sys.stderr.write(f"stub curl 404: {url}\\n")
    sys.exit(22)
if route.get("exitCode", 0) != 0:
    sys.exit(route["exitCode"])
if out_file:
    if "file" in route:
        shutil.copyfile(route["file"], out_file)
    else:
        with open(out_file, "w", encoding="utf-8") as fh:
            fh.write(route.get("body", ""))
elif "body" in route:
    sys.stdout.write(route["body"])
if write_out == "%{url_effective}":
    sys.stdout.write(route.get("effectiveUrl", url))
`,
  );

  // Canary stub to fail if anything ever invokes xattr.
  writeExe(
    "xattr",
    `#!/usr/bin/env bash
echo "$*" >> ${JSON.stringify(xattrLog)}
exit 88
`,
  );

  if (opts.unameS || opts.unameM) {
    writeExe(
      "uname",
      `#!/usr/bin/env bash
if [ "\${1:-}" = "-s" ]; then echo ${JSON.stringify(opts.unameS ?? "Linux")}; exit 0; fi
if [ "\${1:-}" = "-m" ]; then echo ${JSON.stringify(opts.unameM ?? "x86_64")}; exit 0; fi
echo ${JSON.stringify(opts.unameS ?? "Linux")}
`,
    );
  }

  if (opts.unameS === "Darwin") {
    writeExe("osascript", "#!/usr/bin/env bash\nexit 0\n");
    if (!opts.omitCodesign) {
      const verifyExit = opts.codesignVerifyExit ?? 0;
      const details =
        opts.codesignDetails ??
        "Executable=Nimble\nCodeDirectory v=20500 size=100 flags=0x10000(runtime) hashes=3+2\nAuthority=Developer ID Application: Test\n";
      writeExe(
        "codesign",
        `#!/usr/bin/env bash
if [ "\${1:-}" = "--verify" ]; then exit ${verifyExit}; fi
if [ "\${1:-}" = "-dvv" ]; then printf '%s' ${JSON.stringify(details)} >&2; exit 0; fi
exit 1
`,
      );
    }
    if (!opts.omitSpctl) {
      writeExe("spctl", `#!/usr/bin/env bash\nexit ${opts.spctlExit ?? 0}\n`);
    }
  }

  const minisignMode = opts.minisignMode ?? "valid";
  if (minisignMode !== "absent") {
    writeExe(
      "minisign",
      `#!/usr/bin/env python3
import json, sys
args = sys.argv[1:]
with open(${JSON.stringify(minisignLog)}, "a", encoding="utf-8") as log:
    log.write(" ".join(args) + "\\n")
mode = ${JSON.stringify(minisignMode)}
if mode == "invalid":
    sys.stderr.write("Signature verification failed\\n")
    sys.exit(1)
sig_path = None
for i, a in enumerate(args):
    if a == "-x" and i + 1 < len(args):
        sig_path = args[i + 1]
if not sig_path:
    sys.stderr.write("missing -x sig path\\n")
    sys.exit(2)
lines = open(sig_path, "r", encoding="utf-8").read().splitlines()
if len(lines) != 4 or not lines[2].startswith("trusted comment: "):
    sys.stderr.write("malformed signature file\\n")
    sys.exit(2)
trusted = lines[2][len("trusted comment: "):]
print("Signature and comment signature verified")
if mode == "tampered-stdout":
    print("Trusted comment: timestamp:1\\tversion:0.0.0")
else:
    print(f"Trusted comment: {trusted}")
sys.exit(0)
`,
    );
  }

  // Build isolated PATH: if omitting tools, symlink only allowed core utilities into a clean bin dir.
  let envPath = `${stubBin}:${process.env.PATH ?? "/usr/bin:/bin"}`;
  if (opts.omitHashTools || opts.omitCodesign || opts.omitSpctl || minisignMode === "absent") {
    const safeBin = path.join(root, "safe-bin");
    fs.mkdirSync(safeBin, { recursive: true });
    const allowed = [
      "bash",
      "sh",
      "tar",
      "gzip",
      "awk",
      "grep",
      "sed",
      "find",
      "mktemp",
      "chmod",
      "mkdir",
      "rm",
      "cp",
      "mv",
      "cat",
      "head",
      "tr",
      "dd",
      "od",
      "base64",
      "sleep",
      "uname",
      "dirname",
      "python3",
      ...(opts.omitHashTools ? [] : ["sha256sum", "shasum"]),
    ];
    for (const cmd of allowed) {
      const found = spawnSync("which", [cmd], { encoding: "utf8" });
      const resolved = found.stdout.trim().split("\n")[0];
      if (resolved && fs.existsSync(resolved)) {
        const dest = path.join(safeBin, cmd);
        if (!fs.existsSync(dest)) fs.symlinkSync(resolved, dest);
      }
    }
    envPath = `${stubBin}:${safeBin}`;
  }

  const res = spawnSync("bash", [INSTALLER_SH, ...(opts.args ?? ["--no-launch"])], {
    encoding: "utf8",
    env: {
      HOME: home,
      NIMBLE_PREFIX: prefix,
      XDG_DATA_HOME: xdgData,
      XDG_CONFIG_HOME: xdgConfig,
      XDG_CACHE_HOME: xdgCache,
      PATH: envPath,
      LANG: "C.UTF-8",
    },
  });

  const curlCalls: string[][] = fs.existsSync(curlLog)
    ? fs
        .readFileSync(curlLog, "utf8")
        .trim()
        .split("\n")
        .filter(Boolean)
        .map((line) => JSON.parse(line) as string[])
    : [];

  return {
    root,
    home,
    prefix,
    xdgData,
    xdgConfig,
    xdgCache,
    res,
    curlCalls,
    minisignLog: fs.existsSync(minisignLog) ? fs.readFileSync(minisignLog, "utf8") : "",
    xattrInvoked: fs.existsSync(xattrLog),
    cleanup: () => fs.rmSync(root, { recursive: true, force: true }),
  };
}

function buildValidLinuxFixture(tmpDir: string, tag = "v1.0.9", sigVersion = tag.replace(/^v/, "")) {
  const target = "x86_64-unknown-linux-gnu";
  const archiveName = `nimble-${tag}-${target}.tar.gz`;
  const archivePath = path.join(tmpDir, archiveName);
  const elfPayload = Buffer.concat([Buffer.from([0x7f, 0x45, 0x4c, 0x46]), Buffer.alloc(64, 0x01)]);
  createTarGz(archivePath, [
    { name: "nimble", content: elfPayload, mode: 0o755 },
    { name: "nimble.desktop", content: "[Desktop Entry]\nName=Nimble\nExec=__NIMBLE_BIN__ %U\n" },
    { name: "icons/32x32.png", content: Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) },
  ]);
  const digest = sha256File(archivePath);
  const base = `https://github.com/ItzEvhyx/Nimble-browser/releases/download/${tag}`;
  const archiveUrl = `${base}/${archiveName}`;
  const shaUrl = `${archiveUrl}.sha256`;
  const sigUrl = `${archiveUrl}.sig`;
  const sigBody = buildSyntheticMinisign(`timestamp:1734691200\tfile:${archiveName}\tversion:${sigVersion}`);
  const releaseJson = JSON.stringify({
    tag_name: tag,
    assets: [
      { name: archiveName, browser_download_url: archiveUrl },
      { name: `${archiveName}.sha256`, browser_download_url: shaUrl },
      { name: `${archiveName}.sig`, browser_download_url: sigUrl },
    ],
  });
  return {
    archiveName,
    archivePath,
    digest,
    archiveUrl,
    shaUrl,
    sigUrl,
    sigBody,
    releaseJson,
    routes: {
      "https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/latest": { body: releaseJson },
      [`https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/tags/${tag}`]: { body: releaseJson },
      [archiveUrl]: { file: archivePath },
      [shaUrl]: { body: `${digest}  ${archiveName}\n` },
      [sigUrl]: { body: sigBody },
    } as Record<string, CurlRoute>,
  };
}

function buildValidMacFixture(
  tmpDir: string,
  tag = "v1.0.9",
  plistVersion = tag.replace(/^v/, ""),
  sigVersion = tag.replace(/^v/, ""),
) {
  const target = "aarch64-apple-darwin";
  const archiveName = `nimble-${tag}-${target}.tar.gz`;
  const archivePath = path.join(tmpDir, archiveName);
  const plist = `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>CFBundleShortVersionString</key>
  <string>${plistVersion}</string>
</dict></plist>
`;
  createTarGz(archivePath, [
    { name: "Nimble.app/Contents/Info.plist", content: plist },
    { name: "Nimble.app/Contents/MacOS/Nimble", content: Buffer.from("macho-stub"), mode: 0o755 },
  ]);
  const digest = sha256File(archivePath);
  const base = `https://github.com/ItzEvhyx/Nimble-browser/releases/download/${tag}`;
  const archiveUrl = `${base}/${archiveName}`;
  const shaUrl = `${archiveUrl}.sha256`;
  const sigUrl = `${archiveUrl}.sig`;
  const sigBody = buildSyntheticMinisign(`timestamp:1734691200\tfile:${archiveName}\tversion:${sigVersion}`);
  const releaseJson = JSON.stringify({
    tag_name: tag,
    assets: [
      { name: archiveName, browser_download_url: archiveUrl },
      { name: `${archiveName}.sha256`, browser_download_url: shaUrl },
      { name: `${archiveName}.sig`, browser_download_url: sigUrl },
    ],
  });
  return {
    archiveName,
    archivePath,
    digest,
    archiveUrl,
    shaUrl,
    sigUrl,
    sigBody,
    releaseJson,
    routes: {
      "https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/latest": { body: releaseJson },
      [`https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/tags/${tag}`]: { body: releaseJson },
      [archiveUrl]: { file: archivePath },
      [shaUrl]: { body: `${digest}  ${archiveName}\n` },
      [sigUrl]: { body: sigBody },
    } as Record<string, CurlRoute>,
  };
}

// ---------------------------------------------------------------------------
// 1. Cross-platform static & documentation policy assertions
// ---------------------------------------------------------------------------

test("installer.sh passes bash syntax check and enforces HTTPS, mandatory version-bound minisign, and no quarantine clearing", () => {
  if (!IS_WIN) {
    const syntax = spawnSync("bash", ["-n", INSTALLER_SH], { encoding: "utf8" });
    assert.equal(syntax.status, 0, `bash -n failed: ${syntax.stderr}`);
  }

  const src = fs.readFileSync(INSTALLER_SH, "utf8");
  assert.doesNotMatch(src, /\bxattr\b/, "installer.sh must not clear quarantine via xattr");
  assert.doesNotMatch(src, /com\.apple\.quarantine/, "installer.sh must not reference quarantine clearing");
  assert.doesNotMatch(src, /\bcurl\b[^\n]*(\s-k\b|--insecure\b)/, "installer.sh must never disable TLS verification");
  assert.doesNotMatch(src, /verify_minisign_if_published/, "installer.sh must not keep optional minisign verification");
  assert.match(src, /--proto '=https'/);
  assert.match(src, /--proto-redir '=https'/);
  assert.match(src, /--tlsv1\.2/);
  assert.match(src, /require_cmd minisign/);
  assert.match(src, /verify_minisign_signature/);
  assert.match(src, /trusted comment: /);
  assert.match(src, /codesign --verify --deep --strict/);
  assert.match(src, /spctl --assess --type execute/);
  assert.ok(src.includes(getProvisionedMinisignPubkey()), "installer.sh must match provisioned updater minisign pubkey");
});

test("installer.ps1 is ASCII-only, enforces TLS 1.2+, HTTPS redirects, mandatory version-bound minisign, Authenticode, and provisioned pubkey", () => {
  const src = fs.readFileSync(INSTALLER_PS1, "utf8");
  assert.doesNotMatch(src, /[^\x00-\x7F]/, "installer.ps1 must stay ASCII-only for PowerShell 5.1");
  assert.doesNotMatch(src, /ServerCertificateValidationCallback/, "installer.ps1 must never override TLS certificate validation");
  assert.doesNotMatch(src, /-SkipCertificateCheck/i, "installer.ps1 must never skip certificate checks");
  assert.doesNotMatch(src, /ExecutionPolicy\s+Bypass/i, "installer.ps1 must not advise or use ExecutionPolicy Bypass");
  assert.doesNotMatch(src, /\bcurl(\.exe)?\b[^\n]*(\s-k\b|--insecure\b)/i);
  assert.doesNotMatch(src, /Verify-MinisignIfPublished/, "installer.ps1 must not keep optional minisign verification");
  assert.match(src, /Tls12/);
  assert.match(src, /AllowAutoRedirect\s*=\s*\$false/);
  assert.match(src, /--proto\s+=https/);
  assert.match(src, /--proto-redir\s+=https/);
  assert.match(src, /Assert-MinisignSignatureValid/);
  assert.match(src, /trusted comment: /);
  assert.match(src, /Get-AuthenticodeSignature/);
  assert.ok(src.includes(getProvisionedMinisignPubkey()), "installer.ps1 must match provisioned updater minisign pubkey");
});

test("README.md documents mandatory minisign signatures, legacy limitation, dependencies, trusted native installation, and no bypass advice", () => {
  const doc = fs.readFileSync(README_MD, "utf8");
  assert.doesNotMatch(doc, /xattr\s+-[a-z]*[cd]/i, "README must not advise clearing quarantine via xattr");
  assert.doesNotMatch(doc, /clears the download quarantine/i, "README must not claim installer clears quarantine");
  assert.doesNotMatch(doc, /click \*\*Open Anyway\*\*/i, "README must not advise bypassing Gatekeeper");
  assert.doesNotMatch(doc, /More info.*Run anyway/i, "README must not advise bypassing SmartScreen");
  assert.doesNotMatch(doc, /-ExecutionPolicy\s+Bypass/i, "README must not advise PowerShell ExecutionPolicy Bypass");
  assert.doesNotMatch(doc, /whenever published/i, "README must not describe archive .sig verification as optional");
  assert.match(doc, /codesign --verify --deep --strict/);
  assert.match(doc, /spctl --assess --type execute/);
  assert.match(doc, /Get-AuthenticodeSignature/);
  assert.match(doc, /minisign/i);
  assert.match(doc, /--app-version/);
  assert.match(doc, /legacy.*unsigned|unsigned.*legacy/i);
  assert.match(doc, /trusted native installation/i);
});

// ---------------------------------------------------------------------------
// 2. installer.sh end-to-end synthetic tests (Linux-only shell sandbox)
// ---------------------------------------------------------------------------

test(
  "installer.sh installs a valid Linux archive with full mandatory approvals, verifies HTTPS flags, and preserves uninstall/purge without minisign",
  { skip: !IS_LINUX },
  () => {
    const work = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-fix-linux-"));
    try {
      const fix = buildValidLinuxFixture(work);
      const run = runInstallerShSandbox({
        routes: fix.routes,
        unameS: "Linux",
        unameM: "x86_64",
        minisignMode: "valid",
        preexistingFiles: {
          ".local/share/io.github.itzevhyx.nimble/profile.txt": "keep-unless-purged",
        },
      });
      try {
        assert.equal(run.res.status, 0, `expected install success, stderr:\n${run.res.stderr}`);
        assert.equal(run.xattrInvoked, false);
        assert.ok(run.curlCalls.length >= 4, "expected release, archive, sha256, and sig downloads");
        for (const call of run.curlCalls) {
          assert.ok(call.includes("--proto") && call.includes("=https"), `missing --proto =https: ${call.join(" ")}`);
          assert.ok(call.includes("--proto-redir") && call.includes("=https"), `missing --proto-redir =https: ${call.join(" ")}`);
          assert.ok(call.includes("--tlsv1.2"), `missing --tlsv1.2: ${call.join(" ")}`);
        }
        assert.ok(run.minisignLog.includes("-Vm"), "minisign must run in verify mode");
        assert.ok(run.minisignLog.includes(getProvisionedMinisignPubkey()), "minisign must use provisioned pubkey");

        const installedBin = path.join(run.prefix, "bin", "nimble");
        const desktop = path.join(run.xdgData, "applications", "nimble.desktop");
        const icon = path.join(run.xdgData, "icons", "hicolor", "32x32", "apps", "nimble.png");
        const profile = path.join(run.xdgData, "io.github.itzevhyx.nimble", "profile.txt");
        assert.ok(fs.existsSync(installedBin), "nimble binary should be installed");
        assert.ok(fs.readFileSync(desktop, "utf8").includes(`Exec=${installedBin} %U`));
        assert.ok(fs.existsSync(icon), "icon should be installed");

        // Uninstall without --purge preserves profile data (even when minisign is absent).
        const uninst = spawnSync("bash", [INSTALLER_SH, "--uninstall"], {
          encoding: "utf8",
          env: {
            HOME: run.home,
            NIMBLE_PREFIX: run.prefix,
            XDG_DATA_HOME: run.xdgData,
            XDG_CONFIG_HOME: run.xdgConfig,
            XDG_CACHE_HOME: run.xdgCache,
            PATH: process.env.PATH ?? "/usr/bin:/bin",
          },
        });
        assert.equal(uninst.status, 0, uninst.stderr);
        assert.equal(fs.existsSync(installedBin), false);
        assert.equal(fs.existsSync(desktop), false);
        assert.equal(fs.existsSync(icon), false);
        assert.equal(fs.existsSync(profile), true, "profile must remain intact without --purge");

        // Uninstall with --purge removes profile data.
        const purge = spawnSync("bash", [INSTALLER_SH, "--uninstall", "--purge"], {
          encoding: "utf8",
          env: {
            HOME: run.home,
            NIMBLE_PREFIX: run.prefix,
            XDG_DATA_HOME: run.xdgData,
            XDG_CONFIG_HOME: run.xdgConfig,
            XDG_CACHE_HOME: run.xdgCache,
            PATH: process.env.PATH ?? "/usr/bin:/bin",
          },
        });
        assert.equal(purge.status, 0, purge.stderr);
        assert.equal(fs.existsSync(profile), false, "profile must be removed with --purge");
      } finally {
        run.cleanup();
      }
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  },
);

test("installer.sh rejects invalid version tags, mismatched release tags, and unresolved latest version", { skip: !IS_LINUX }, () => {
  for (const badVersion of ["1.0.9", "../v1.0.9", "v1.0.9/evil", "v1.0.9;id", ""]) {
    const run = runInstallerShSandbox({
      args: ["--version", badVersion, "--no-launch"],
      unameS: "Linux",
      unameM: "x86_64",
    });
    try {
      assert.notEqual(run.res.status, 0, `expected failure for --version '${badVersion}'`);
      assert.equal(run.curlCalls.length, 0, "must fail before network calls");
    } finally {
      run.cleanup();
    }
  }

  // API tag mismatch against requested --version fails closed.
  const mismatch = runInstallerShSandbox({
    args: ["--version", "v1.0.9", "--no-launch"],
    unameS: "Linux",
    unameM: "x86_64",
    routes: {
      "https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/tags/v1.0.9": {
        body: JSON.stringify({ tag_name: "v1.0.8", assets: [] }),
      },
    },
  });
  try {
    assert.notEqual(mismatch.res.status, 0);
    assert.match(mismatch.res.stderr, /does not match requested version/i);
  } finally {
    mismatch.cleanup();
  }

  // Unresolvable latest version fails closed (no silent fallback downgrade).
  const offline = runInstallerShSandbox({ unameS: "Linux", unameM: "x86_64", routes: {} });
  try {
    assert.notEqual(offline.res.status, 0);
    assert.match(offline.res.stderr, /could not resolve latest release tag/i);
  } finally {
    offline.cleanup();
  }
});

test("installer.sh rejects non-HTTPS URLs, untrusted hosts, and HTTPS-to-HTTP redirect downgrades", { skip: !IS_LINUX }, () => {
  const work = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-fix-https-"));
  try {
    const fix = buildValidLinuxFixture(work);

    // 1) HTTP asset URL in release JSON.
    const httpJson = fix.releaseJson.replace(fix.archiveUrl, fix.archiveUrl.replace("https://", "http://"));
    const httpRun = runInstallerShSandbox({
      unameS: "Linux",
      unameM: "x86_64",
      routes: {
        ...fix.routes,
        "https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/latest": { body: httpJson },
      },
    });
    try {
      assert.notEqual(httpRun.res.status, 0);
      assert.match(httpRun.res.stderr, /non-HTTPS/i);
    } finally {
      httpRun.cleanup();
    }

    // 2) Untrusted host for .sig URL in release JSON.
    const evilSigJson = fix.releaseJson.replace(
      fix.sigUrl,
      `https://evil.example/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/${fix.archiveName}.sig`,
    );
    const evilRun = runInstallerShSandbox({
      unameS: "Linux",
      unameM: "x86_64",
      routes: {
        ...fix.routes,
        "https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/latest": { body: evilSigJson },
      },
    });
    try {
      assert.notEqual(evilRun.res.status, 0);
      assert.match(evilRun.res.stderr, /untrusted URL/i);
    } finally {
      evilRun.cleanup();
    }

    // 3) Redirect downgrading archive download to HTTP.
    const redirRun = runInstallerShSandbox({
      unameS: "Linux",
      unameM: "x86_64",
      routes: {
        ...fix.routes,
        [fix.archiveUrl]: {
          file: fix.archivePath,
          effectiveUrl: "http://downgraded.example/nimble.tar.gz",
        },
      },
    });
    try {
      assert.notEqual(redirRun.res.status, 0);
      assert.match(redirRun.res.stderr, /redirect left HTTPS/i);
    } finally {
      redirRun.cleanup();
    }

    // 4) Redirect downgrading .sig download to HTTP.
    const redirSigRun = runInstallerShSandbox({
      unameS: "Linux",
      unameM: "x86_64",
      routes: {
        ...fix.routes,
        [fix.sigUrl]: {
          body: fix.sigBody,
          effectiveUrl: "http://downgraded.example/nimble.tar.gz.sig",
        },
      },
    });
    try {
      assert.notEqual(redirSigRun.res.status, 0);
      assert.match(redirSigRun.res.stderr, /redirect left HTTPS/i);
    } finally {
      redirSigRun.cleanup();
    }
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
});

test("installer.sh fails closed on missing, malformed, mismatched SHA-256, or missing hash tool", { skip: !IS_LINUX }, () => {
  const work = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-fix-sha-"));
  try {
    const fix = buildValidLinuxFixture(work);

    // 1) Missing .sha256 asset in release metadata.
    const noShaJson = JSON.stringify({
      tag_name: "v1.0.9",
      assets: [
        { name: fix.archiveName, browser_download_url: fix.archiveUrl },
        { name: `${fix.archiveName}.sig`, browser_download_url: fix.sigUrl },
      ],
    });
    const noShaRun = runInstallerShSandbox({
      unameS: "Linux",
      unameM: "x86_64",
      routes: {
        ...fix.routes,
        "https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/latest": { body: noShaJson },
      },
    });
    try {
      assert.notEqual(noShaRun.res.status, 0);
      assert.match(noShaRun.res.stderr, /missing required checksum asset/i);
    } finally {
      noShaRun.cleanup();
    }

    // 2) Malformed / wrong-filename / wrong-digest .sha256 contents.
    const badShaBodies = [
      { label: "empty", body: "", pattern: /empty/i },
      { label: "short hex", body: `deadbeef  ${fix.archiveName}\n`, pattern: /malformed SHA-256/i },
      {
        label: "multi-line",
        body: `${fix.digest}  ${fix.archiveName}\n${fix.digest}  other.tar.gz\n`,
        pattern: /expected 1 entry/i,
      },
      { label: "wrong filename", body: `${fix.digest}  other-file.tar.gz\n`, pattern: /expected/i },
      { label: "mismatch", body: `${"0".repeat(64)}  ${fix.archiveName}\n`, pattern: /checksum mismatch/i },
    ];
    for (const tc of badShaBodies) {
      const run = runInstallerShSandbox({
        unameS: "Linux",
        unameM: "x86_64",
        routes: { ...fix.routes, [fix.shaUrl]: { body: tc.body } },
      });
      try {
        assert.notEqual(run.res.status, 0, `expected fail-closed for ${tc.label}`);
        assert.match(run.res.stderr, tc.pattern, `unexpected stderr for ${tc.label}: ${run.res.stderr}`);
        assert.equal(fs.existsSync(path.join(run.prefix, "bin", "nimble")), false);
      } finally {
        run.cleanup();
      }
    }

    // 3) Missing sha256sum and shasum fails closed.
    const noToolRun = runInstallerShSandbox({
      unameS: "Linux",
      unameM: "x86_64",
      routes: fix.routes,
      omitHashTools: true,
    });
    try {
      assert.notEqual(noToolRun.res.status, 0);
      assert.match(noToolRun.res.stderr, /neither sha256sum nor shasum/i);
    } finally {
      noToolRun.cleanup();
    }
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
});

test(
  "installer.sh validates archive integrity and rejects tar-slip, symlinks, and non-ELF Linux binaries",
  { skip: !IS_LINUX },
  () => {
    const work = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-fix-tar-"));
    try {
      const baseFix = buildValidLinuxFixture(work);
      const elf = Buffer.concat([Buffer.from([0x7f, 0x45, 0x4c, 0x46]), Buffer.alloc(64, 0x02)]);

      const cases: Array<{ label: string; build: (p: string) => void; pattern: RegExp }> = [
        {
          label: "corrupt archive",
          build: (p) => fs.writeFileSync(p, "not-a-gzip-tar"),
          pattern: /invalid or corrupt gzip tar/i,
        },
        {
          label: "path traversal",
          build: (p) =>
            createTarGz(p, [
              { name: "../escaped.txt", content: "pwned" },
              { name: "nimble", content: elf, mode: 0o755 },
            ]),
          pattern: /unsafe entry path/i,
        },
        {
          label: "absolute path",
          build: (p) =>
            createTarGz(p, [
              { name: "/tmp/nimble-abs-evil", content: "pwned" },
              { name: "nimble", content: elf, mode: 0o755 },
            ]),
          pattern: /unsafe entry path/i,
        },
        {
          label: "linux symlink entry",
          build: (p) => createTarGz(p, [{ name: "nimble", linkTo: "/bin/sh" }]),
          pattern: /symlink entry/i,
        },
        {
          label: "non-ELF payload",
          build: (p) => createTarGz(p, [{ name: "nimble", content: "#!/bin/sh\necho fake\n", mode: 0o755 }]),
          pattern: /not a valid Linux ELF/i,
        },
      ];

      for (const tc of cases) {
        const badTar = path.join(work, `${tc.label.replace(/\s+/g, "-")}.tar.gz`);
        tc.build(badTar);
        const digest = sha256File(badTar);
        const run = runInstallerShSandbox({
          unameS: "Linux",
          unameM: "x86_64",
          routes: {
            ...baseFix.routes,
            [baseFix.archiveUrl]: { file: badTar },
            [baseFix.shaUrl]: { body: `${digest}  ${baseFix.archiveName}\n` },
          },
        });
        try {
          assert.notEqual(run.res.status, 0, `expected rejection for ${tc.label}`);
          assert.match(run.res.stderr, tc.pattern, `stderr mismatch for ${tc.label}: ${run.res.stderr}`);
          assert.equal(fs.existsSync(path.join(run.prefix, "bin", "nimble")), false);
        } finally {
          run.cleanup();
        }
      }
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  },
);

test(
  "installer.sh mandates version-bound .sig verification with provisioned pubkey across metadata and explicit-tag fallback paths",
  { skip: !IS_LINUX },
  () => {
    const work = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-fix-sig-"));
    try {
      const fix = buildValidLinuxFixture(work, "v1.0.9", "1.0.9");

      // 1) Valid base64 .sig with matching trusted version succeeds.
      const okRun = runInstallerShSandbox({
        unameS: "Linux",
        unameM: "x86_64",
        routes: fix.routes,
        minisignMode: "valid",
      });
      try {
        assert.equal(okRun.res.status, 0, okRun.res.stderr);
        assert.ok(okRun.minisignLog.includes(getProvisionedMinisignPubkey()));
        assert.ok(fs.existsSync(path.join(okRun.prefix, "bin", "nimble")));
      } finally {
        okRun.cleanup();
      }

      // 2) Valid raw 4-line minisign .sig with matching trusted version succeeds.
      const rawSigRun = runInstallerShSandbox({
        unameS: "Linux",
        unameM: "x86_64",
        routes: {
          ...fix.routes,
          [fix.sigUrl]: {
            body: buildSyntheticMinisign(`timestamp:1734691200\tfile:${fix.archiveName}\tversion:1.0.9`, { raw: true }),
          },
        },
        minisignMode: "valid",
      });
      try {
        assert.equal(rawSigRun.res.status, 0, rawSigRun.res.stderr);
      } finally {
        rawSigRun.cleanup();
      }

      // 3) Legacy unsigned release (metadata omits .sig) fails closed with no fallback.
      const legacyJson = JSON.stringify({
        tag_name: "v1.0.9",
        assets: [
          { name: fix.archiveName, browser_download_url: fix.archiveUrl },
          { name: `${fix.archiveName}.sha256`, browser_download_url: fix.shaUrl },
        ],
      });
      const legacyRun = runInstallerShSandbox({
        unameS: "Linux",
        unameM: "x86_64",
        routes: {
          ...fix.routes,
          "https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/latest": { body: legacyJson },
        },
      });
      try {
        assert.notEqual(legacyRun.res.status, 0);
        assert.match(legacyRun.res.stderr, /missing required signature asset/i);
        assert.equal(fs.existsSync(path.join(legacyRun.prefix, "bin", "nimble")), false);
      } finally {
        legacyRun.cleanup();
      }

      // 4) Missing minisign tool fails closed upfront before network downloads.
      const missingToolRun = runInstallerShSandbox({
        unameS: "Linux",
        unameM: "x86_64",
        routes: fix.routes,
        minisignMode: "absent",
      });
      try {
        assert.notEqual(missingToolRun.res.status, 0);
        assert.match(missingToolRun.res.stderr, /minisign/i);
        assert.equal(missingToolRun.curlCalls.length, 0, "missing minisign should fail before downloading");
      } finally {
        missingToolRun.cleanup();
      }

      // 5) Cryptographic verification failure rejects even if trusted comment version matches.
      const invalidCryptoRun = runInstallerShSandbox({
        unameS: "Linux",
        unameM: "x86_64",
        routes: fix.routes,
        minisignMode: "invalid",
      });
      try {
        assert.notEqual(invalidCryptoRun.res.status, 0);
        assert.match(invalidCryptoRun.res.stderr, /minisign signature verification failed/i);
        assert.equal(fs.existsSync(path.join(invalidCryptoRun.prefix, "bin", "nimble")), false);
      } finally {
        invalidCryptoRun.cleanup();
      }

      // 6) Tampered minisign stdout trusted comment mismatch fails closed.
      const tamperedStdoutRun = runInstallerShSandbox({
        unameS: "Linux",
        unameM: "x86_64",
        routes: fix.routes,
        minisignMode: "tampered-stdout",
      });
      try {
        assert.notEqual(tamperedStdoutRun.res.status, 0);
        assert.match(tamperedStdoutRun.res.stderr, /reported trusted comment does not match/i);
      } finally {
        tamperedStdoutRun.cleanup();
      }

      // 7) Malformed .sig, missing version:, wrong version:, v-prefixed version:, duplicate version: all fail closed.
      const badSigCases: Array<{ label: string; route: CurlRoute; pattern: RegExp }> = [
        { label: "unavailable 404 sig", route: { exitCode: 22 }, pattern: /failed to download required minisign signature/i },
        { label: "empty sig", route: { body: "" }, pattern: /empty/i },
        { label: "invalid base64", route: { body: "!!!not-base64!!!" }, pattern: /malformed published minisign signature/i },
        {
          label: "wrong line count",
          route: { body: Buffer.from("untrusted comment: x\nRWSig\n", "utf8").toString("base64") },
          pattern: /expected 4 lines/i,
        },
        {
          label: "missing trusted comment header",
          route: { body: Buffer.from("untrusted comment: x\nRWSig\nnot-trusted: version:1.0.9\nRWGlobal\n", "utf8").toString("base64") },
          pattern: /missing trusted comment header/i,
        },
        {
          label: "missing version field",
          route: { body: buildSyntheticMinisign(`timestamp:1734691200\tfile:${fix.archiveName}`) },
          pattern: /missing required 'version:1\.0\.9' field/i,
        },
        {
          label: "mismatched version",
          route: { body: buildSyntheticMinisign(`timestamp:1734691200\tfile:${fix.archiveName}\tversion:1.0.8`) },
          pattern: /does not match requested release tag/i,
        },
        {
          label: "v-prefixed version",
          route: { body: buildSyntheticMinisign(`timestamp:1734691200\tfile:${fix.archiveName}\tversion:v1.0.9`) },
          pattern: /does not match requested release tag/i,
        },
        {
          label: "duplicate version fields",
          route: { body: buildSyntheticMinisign(`timestamp:1734691200\tversion:1.0.9\tversion:1.0.8`) },
          pattern: /duplicate 'version:' fields/i,
        },
      ];
      for (const tc of badSigCases) {
        const run = runInstallerShSandbox({
          unameS: "Linux",
          unameM: "x86_64",
          routes: { ...fix.routes, [fix.sigUrl]: tc.route },
          minisignMode: "valid",
        });
        try {
          assert.notEqual(run.res.status, 0, `expected rejection for ${tc.label}`);
          assert.match(run.res.stderr, tc.pattern, `stderr mismatch for ${tc.label}: ${run.res.stderr}`);
          assert.equal(fs.existsSync(path.join(run.prefix, "bin", "nimble")), false);
        } finally {
          run.cleanup();
        }
      }

      // 8) Explicit --version tag fallback path when GitHub API metadata lookup fails:
      //    only direct asset URLs exist (API tag route omitted / returns 404).
      const fallbackRoutes: Record<string, CurlRoute> = {
        [fix.archiveUrl]: { file: fix.archivePath },
        [fix.shaUrl]: { body: `${fix.digest}  ${fix.archiveName}\n` },
        [fix.sigUrl]: { body: fix.sigBody },
      };

      // 8a) Fallback succeeds when archive + .sha256 + valid version-bound .sig are all present.
      const fbOk = runInstallerShSandbox({
        args: ["--version", "v1.0.9", "--no-launch"],
        unameS: "Linux",
        unameM: "x86_64",
        routes: fallbackRoutes,
        minisignMode: "valid",
      });
      try {
        assert.equal(fbOk.res.status, 0, `expected fallback success, stderr:\n${fbOk.res.stderr}`);
        assert.ok(fbOk.minisignLog.includes(getProvisionedMinisignPubkey()));
        assert.ok(fs.existsSync(path.join(fbOk.prefix, "bin", "nimble")));
      } finally {
        fbOk.cleanup();
      }

      // 8b) Fallback rejects missing/unavailable .sig (no legacy unsigned bypass when API is down!).
      const fbNoSig = runInstallerShSandbox({
        args: ["--version", "v1.0.9", "--no-launch"],
        unameS: "Linux",
        unameM: "x86_64",
        routes: {
          [fix.archiveUrl]: { file: fix.archivePath },
          [fix.shaUrl]: { body: `${fix.digest}  ${fix.archiveName}\n` },
        },
        minisignMode: "valid",
      });
      try {
        assert.notEqual(fbNoSig.res.status, 0);
        assert.match(fbNoSig.res.stderr, /failed to download required minisign signature/i);
        assert.equal(fs.existsSync(path.join(fbNoSig.prefix, "bin", "nimble")), false);
      } finally {
        fbNoSig.cleanup();
      }

      // 8c) Fallback rejects missing minisign tool.
      const fbNoTool = runInstallerShSandbox({
        args: ["--version", "v1.0.9", "--no-launch"],
        unameS: "Linux",
        unameM: "x86_64",
        routes: fallbackRoutes,
        minisignMode: "absent",
      });
      try {
        assert.notEqual(fbNoTool.res.status, 0);
        assert.match(fbNoTool.res.stderr, /minisign/i);
      } finally {
        fbNoTool.cleanup();
      }

      // 8d) Fallback rejects mismatched trusted version in .sig (downgrade/replay attack).
      const fbWrongVer = runInstallerShSandbox({
        args: ["--version", "v1.0.9", "--no-launch"],
        unameS: "Linux",
        unameM: "x86_64",
        routes: {
          ...fallbackRoutes,
          [fix.sigUrl]: {
            body: buildSyntheticMinisign(`timestamp:1734691200\tfile:${fix.archiveName}\tversion:1.0.8`),
          },
        },
        minisignMode: "valid",
      });
      try {
        assert.notEqual(fbWrongVer.res.status, 0);
        assert.match(fbWrongVer.res.stderr, /does not match requested release tag/i);
        assert.equal(fs.existsSync(path.join(fbWrongVer.prefix, "bin", "nimble")), false);
      } finally {
        fbWrongVer.cleanup();
      }

      // 8e) Fallback rejects invalid cryptographic signature.
      const fbBadCrypto = runInstallerShSandbox({
        args: ["--version", "v1.0.9", "--no-launch"],
        unameS: "Linux",
        unameM: "x86_64",
        routes: fallbackRoutes,
        minisignMode: "invalid",
      });
      try {
        assert.notEqual(fbBadCrypto.res.status, 0);
        assert.match(fbBadCrypto.res.stderr, /minisign signature verification failed/i);
      } finally {
        fbBadCrypto.cleanup();
      }
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  },
);

test(
  "installer.sh enforces full macOS mandatory approvals (SHA-256, version-bound minisign, codesign, hardened runtime, spctl, Info.plist) and preserves quarantine",
  { skip: !IS_LINUX },
  () => {
    const work = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-fix-mac-"));
    try {
      const fix = buildValidMacFixture(work, "v1.0.9", "1.0.9", "1.0.9");

      // 1) Valid signed/notarized bundle + valid version-bound .sig succeeds without calling xattr.
      const okRun = runInstallerShSandbox({
        unameS: "Darwin",
        unameM: "arm64",
        routes: fix.routes,
        minisignMode: "valid",
      });
      try {
        assert.equal(okRun.res.status, 0, okRun.res.stderr);
        assert.equal(okRun.xattrInvoked, false, "installer.sh must never invoke xattr");
        assert.ok(okRun.minisignLog.includes(getProvisionedMinisignPubkey()));
        assert.ok(fs.existsSync(path.join(okRun.home, "Applications", "Nimble.app", "Contents", "Info.plist")));
        assert.ok(fs.existsSync(path.join(okRun.prefix, "bin", "nimble")));
      } finally {
        okRun.cleanup();
      }

      // 2) Explicit --version fallback path on macOS enforces full mandatory approvals too.
      const macFallbackOk = runInstallerShSandbox({
        args: ["--version", "v1.0.9", "--no-launch"],
        unameS: "Darwin",
        unameM: "arm64",
        routes: {
          [fix.archiveUrl]: { file: fix.archivePath },
          [fix.shaUrl]: { body: `${fix.digest}  ${fix.archiveName}\n` },
          [fix.sigUrl]: { body: fix.sigBody },
        },
        minisignMode: "valid",
      });
      try {
        assert.equal(macFallbackOk.res.status, 0, macFallbackOk.res.stderr);
        assert.ok(macFallbackOk.minisignLog.includes(getProvisionedMinisignPubkey()));
      } finally {
        macFallbackOk.cleanup();
      }

      // 3) Negative cases fail closed and do NOT delete a preexisting Nimble.app.
      const legacyMacJson = JSON.stringify({
        tag_name: "v1.0.9",
        assets: [
          { name: fix.archiveName, browser_download_url: fix.archiveUrl },
          { name: `${fix.archiveName}.sha256`, browser_download_url: fix.shaUrl },
        ],
      });
      const negCases: Array<{
        label: string;
        opts: Partial<ShSandboxOptions>;
        pattern: RegExp;
        plistVersion?: string;
        sigVersion?: string;
        routeOverrides?: Record<string, CurlRoute>;
      }> = [
        { label: "missing minisign", opts: { minisignMode: "absent" }, pattern: /minisign/i },
        {
          label: "missing .sig asset",
          opts: {},
          routeOverrides: {
            "https://api.github.com/repos/ItzEvhyx/Nimble-browser/releases/latest": { body: legacyMacJson },
          },
          pattern: /missing required signature asset/i,
        },
        { label: "invalid minisign crypto", opts: { minisignMode: "invalid" }, pattern: /minisign signature verification failed/i },
        { label: "mismatched .sig trusted version", opts: {}, sigVersion: "1.0.8", pattern: /does not match requested release tag/i },
        { label: "missing codesign", opts: { omitCodesign: true }, pattern: /codesign/i },
        { label: "missing spctl", opts: { omitSpctl: true }, pattern: /spctl/i },
        { label: "codesign verify fails", opts: { codesignVerifyExit: 1 }, pattern: /code signature verification failed/i },
        {
          label: "ad-hoc signature",
          opts: { codesignDetails: "Signature=adhoc\nCodeDirectory flags=0x10000(runtime)\n" },
          pattern: /ad-hoc/i,
        },
        {
          label: "missing hardened runtime",
          opts: { codesignDetails: "CodeDirectory v=20500 flags=0x0(none)\nAuthority=Developer ID\n" },
          pattern: /hardened runtime/i,
        },
        { label: "spctl fails", opts: { spctlExit: 3 }, pattern: /Gatekeeper assessment failed/i },
        { label: "Info.plist version mismatch", opts: {}, pattern: /does not match release tag/i, plistVersion: "1.0.8" },
      ];

      for (const tc of negCases) {
        const tcWork = tc.plistVersion || tc.sigVersion ? fs.mkdtempSync(path.join(work, "mac-tc-")) : work;
        const f =
          tc.plistVersion || tc.sigVersion
            ? buildValidMacFixture(tcWork, "v1.0.9", tc.plistVersion ?? "1.0.9", tc.sigVersion ?? "1.0.9")
            : fix;
        const run = runInstallerShSandbox({
          unameS: "Darwin",
          unameM: "arm64",
          routes: { ...f.routes, ...(tc.routeOverrides ?? {}) },
          preexistingFiles: { "Applications/Nimble.app/sentinel": "keep-existing" },
          ...tc.opts,
        });
        try {
          assert.notEqual(run.res.status, 0, `expected macOS rejection for ${tc.label}`);
          assert.match(run.res.stderr, tc.pattern, `stderr mismatch for ${tc.label}: ${run.res.stderr}`);
          assert.equal(run.xattrInvoked, false);
          assert.equal(
            fs.readFileSync(path.join(run.home, "Applications", "Nimble.app", "sentinel"), "utf8"),
            "keep-existing",
            `existing Nimble.app must remain intact when ${tc.label} fails`,
          );
        } finally {
          run.cleanup();
        }
      }
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  },
);

// ---------------------------------------------------------------------------
// 3. installer.ps1 PowerShell AST parsing & cross-platform synthetic tests
// ---------------------------------------------------------------------------

const PWSH_BIN = resolvePwshBinary();
const HAS_OPENSSL = hasOpenSsl();

function runPwshAsync(script: string, extraEnv: Record<string, string> = {}) {
  assert.ok(PWSH_BIN, "pwsh binary must be resolved");
  return new Promise<{ status: number | null; stdout: string; stderr: string }>((resolve, reject) => {
    const child = spawn(PWSH_BIN, ["-NoProfile", "-NonInteractive", "-Command", script], {
      env: { ...process.env, POWERSHELL_TELEMETRY_OPTOUT: "1", ...extraEnv },
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (d) => {
      stdout += d.toString("utf8");
    });
    child.stderr.on("data", (d) => {
      stderr += d.toString("utf8");
    });
    child.on("error", reject);
    child.on("close", (status) => resolve({ status, stdout, stderr }));
  });
}

function runPwsh(script: string, extraEnv: Record<string, string> = {}) {
  assert.ok(PWSH_BIN, "pwsh binary must be resolved");
  return spawnSync(PWSH_BIN, ["-NoProfile", "-NonInteractive", "-Command", script], {
    encoding: "utf8",
    env: { ...process.env, POWERSHELL_TELEMETRY_OPTOUT: "1", ...extraEnv },
  });
}

test("installer.ps1 parses cleanly under pwsh with zero syntax errors", { skip: !PWSH_BIN }, () => {
  const res = runPwsh(`
    $tokens = $null
    $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile(${JSON.stringify(INSTALLER_PS1)}, [ref]$tokens, [ref]$errors)
    if ($errors.Count -gt 0) {
      $errors | ForEach-Object { Write-Error $_.Message }
      exit 1
    }
    Write-Output "PARSE_OK"
  `);
  assert.equal(res.status, 0, `pwsh parse failed: ${res.stderr}`);
  assert.equal(res.stdout.trim(), "PARSE_OK");
});

test(
  "installer.ps1 exercises mandatory version-bound minisign, explicit-tag fallback, checksum, ZIP safety, PE, version, and Authenticode approvals",
  { skip: !PWSH_BIN },
  () => {
    const work = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-ps1-test-"));
    try {
      const provisionedPubkey = getProvisionedMinisignPubkey();
      const expectedArchiveName = "nimble-v1.0.9-x86_64-pc-windows-msvc.zip";
      const validB64Sig = buildSyntheticMinisign(
        `timestamp:1734691200\tfile:${expectedArchiveName}\tversion:1.0.9`,
      );
      const validRawSig = buildSyntheticMinisign(
        `timestamp:1734691200\tfile:${expectedArchiveName}\tversion:1.0.9`,
        { raw: true },
      );
      const missingVersionSig = buildSyntheticMinisign(
        `timestamp:1734691200\tfile:${expectedArchiveName}`,
      );
      const wrongVersionSig = buildSyntheticMinisign(
        `timestamp:1734691200\tfile:${expectedArchiveName}\tversion:1.0.8`,
      );
      const vPrefixedVersionSig = buildSyntheticMinisign(
        `timestamp:1734691200\tfile:${expectedArchiveName}\tversion:v1.0.9`,
      );
      const dupVersionSig = buildSyntheticMinisign(
        `timestamp:1734691200\tversion:1.0.9\tversion:1.0.8`,
      );
      const wrongCasePrereleaseSig = buildSyntheticMinisign(
        `timestamp:1734691200\tfile:${expectedArchiveName}\tversion:1.0.9-RC.1`,
      );
      const shortLineSig = Buffer.from("untrusted comment: test\nRWSig\n", "utf8").toString("base64");
      const badTrustedHeaderSig = Buffer.from(
        "untrusted comment: test\nRWSig\nnot-trusted: version:1.0.9\nRWGlobal\n",
        "utf8",
      ).toString("base64");

      // Pure PowerShell/.NET test harness (no python3 dependency -> runs cleanly on Windows/macOS/Linux).
      const harness = `
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$WorkDir = ${JSON.stringify(work)}
$ProvisionedPubkey = ${JSON.stringify(provisionedPubkey)}
$ExpectedArchiveName = ${JSON.stringify(expectedArchiveName)}
$Prefix = "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/"

function New-SyntheticZip {
  param([string]$Path, [array]$Entries)
  if (Test-Path -LiteralPath $Path) { Remove-Item -LiteralPath $Path -Force }
  $fs = [System.IO.File]::Open($Path, [System.IO.FileMode]::Create)
  try {
    $zip = New-Object System.IO.Compression.ZipArchive($fs, [System.IO.Compression.ZipArchiveMode]::Create, $false)
    try {
      foreach ($item in $Entries) {
        $entry = $zip.CreateEntry($item.Name)
        $es = $entry.Open()
        try {
          [byte[]]$bytes = $item.Bytes
          if ($bytes.Length -gt 0) { $es.Write($bytes, 0, $bytes.Length) }
        } finally {
          $es.Dispose()
        }
      }
    } finally {
      $zip.Dispose()
    }
  } finally {
    $fs.Dispose()
  }
}

$FakePe = New-Object byte[] 66
$FakePe[0] = 0x4D; $FakePe[1] = 0x5A
$HelloBytes = [System.Text.Encoding]::UTF8.GetBytes("hello")

$ValidZip = Join-Path $WorkDir "valid.zip"
$TraversalZip = Join-Path $WorkDir "traversal.zip"
$RootedZip = Join-Path $WorkDir "rooted.zip"
$DriveZip = Join-Path $WorkDir "drive.zip"
$MissingExeZip = Join-Path $WorkDir "noexe.zip"
$EmptyZip = Join-Path $WorkDir "empty.zip"
$CorruptZip = Join-Path $WorkDir "corrupt.zip"
$PePath = Join-Path $WorkDir "good.exe"
$BadPePath = Join-Path $WorkDir "bad.exe"

New-SyntheticZip -Path $ValidZip -Entries @(@{ Name = "nimble.exe"; Bytes = $FakePe })
New-SyntheticZip -Path $TraversalZip -Entries @(@{ Name = "../escape.exe"; Bytes = $FakePe }, @{ Name = "nimble.exe"; Bytes = $FakePe })
New-SyntheticZip -Path $RootedZip -Entries @(@{ Name = "/tmp/evil.exe"; Bytes = $FakePe }, @{ Name = "nimble.exe"; Bytes = $FakePe })
New-SyntheticZip -Path $DriveZip -Entries @(@{ Name = "C:\\evil.exe"; Bytes = $FakePe }, @{ Name = "nimble.exe"; Bytes = $FakePe })
New-SyntheticZip -Path $MissingExeZip -Entries @(@{ Name = "readme.txt"; Bytes = $HelloBytes })
New-SyntheticZip -Path $EmptyZip -Entries @()
[System.IO.File]::WriteAllText($CorruptZip, "not-a-zip")
[System.IO.File]::WriteAllBytes($PePath, $FakePe)
[System.IO.File]::WriteAllText($BadPePath, "not-a-pe-executable")

# Load only the FunctionDefinitionAst blocks from installer.ps1 (no top-level install run).
$tokens = $null; $errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile(${JSON.stringify(INSTALLER_PS1)}, [ref]$tokens, [ref]$errors)
if ($errors.Count -gt 0) { throw "Parse errors" }
foreach ($fn in $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] }, $true)) {
  . ([ScriptBlock]::Create($fn.Extent.Text))
}

# Verify top-level $MinisignPubkey assignment in installer.ps1 matches provisioned key and bind it.
$PubkeyAssign = $ast.Find({
  param($n)
  $n -is [System.Management.Automation.Language.AssignmentStatementAst] -and
  $n.Left.Extent.Text -eq '$MinisignPubkey'
}, $true)
if (-not $PubkeyAssign) { throw "Missing MinisignPubkey assignment in installer.ps1" }
$MinisignPubkey = $PubkeyAssign.Right.Extent.Text.Trim('"')
if ($MinisignPubkey -cne $ProvisionedPubkey) { throw "MinisignPubkey mismatch in installer.ps1" }

function Expect-Throws {
  param([string]$Label, [scriptblock]$Action, [string]$Pattern = "")
  $threw = $false
  $errMsg = ""
  try { & $Action | Out-Null } catch { $threw = $true; $errMsg = $_.Exception.Message }
  if (-not $threw) { throw "Expected failure for: $Label" }
  if ($Pattern -and ($errMsg -notmatch $Pattern)) {
    throw "Unexpected error for '$Label': got '$errMsg', expected pattern '$Pattern'"
  }
}

# Repo and version validation
Assert-ValidRepo -RepoName "ItzEvhyx/Nimble-browser"
Expect-Throws "bad repo traversal" { Assert-ValidRepo -RepoName "../evil" }
Expect-Throws "bad repo slash" { Assert-ValidRepo -RepoName "a/b/c" }

Assert-ValidVersionTag -TagValue "v1.0.9"
Assert-ValidVersionTag -TagValue "v1.0.9-rc.1"
Expect-Throws "bad tag no v" { Assert-ValidVersionTag -TagValue "1.0.9" }
Expect-Throws "bad tag traversal" { Assert-ValidVersionTag -TagValue "v1.0.9/../x" }
Expect-Throws "bad tag shell" { Assert-ValidVersionTag -TagValue "v1.0.9;calc" }

# Trusted HTTPS URL validation
[void](Assert-TrustedHttpsUrl -Url ($Prefix + $ExpectedArchiveName) -RequiredPrefix $Prefix)
Expect-Throws "http url" { Assert-TrustedHttpsUrl -Url "http://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/a.zip" -RequiredPrefix $Prefix }
Expect-Throws "untrusted host" { Assert-TrustedHttpsUrl -Url "https://evil.example/a.zip" -RequiredPrefix $Prefix }
Expect-Throws "userinfo url" { Assert-TrustedHttpsUrl -Url "https://user@github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/a.zip" -RequiredPrefix $Prefix }
Expect-Throws "dotdot url" { Assert-TrustedHttpsUrl -Url ($Prefix + "../v1.0.8/a.zip") -RequiredPrefix $Prefix }
Expect-Throws "http direct request" { Invoke-SecureHttpsRequest -Url "http://127.0.0.1/test" }

# SHA-256 parsing and hashing
$ValidZipSha = Get-FileSha256Hex -FilePath $ValidZip
$parsed = Parse-Sha256Checksum -Content ($ValidZipSha + "  *" + $ExpectedArchiveName + "\`r\`n") -ExpectedFileName $ExpectedArchiveName
if ($parsed -cne $ValidZipSha) { throw "Parsed SHA mismatch" }
Expect-Throws "empty sha" { Parse-Sha256Checksum -Content "   " -ExpectedFileName $ExpectedArchiveName }
Expect-Throws "short sha" { Parse-Sha256Checksum -Content ("deadbeef  " + $ExpectedArchiveName) -ExpectedFileName $ExpectedArchiveName }
Expect-Throws "multiline sha" { Parse-Sha256Checksum -Content ($ValidZipSha + " a\`n" + $ValidZipSha + " b") -ExpectedFileName $ExpectedArchiveName }
Expect-Throws "filename mismatch sha" { Parse-Sha256Checksum -Content ($ValidZipSha + "  other.zip") -ExpectedFileName $ExpectedArchiveName }

# ZIP archive safety checks
$stage = Join-Path $WorkDir "stage"
Test-ZipArchiveSafety -ZipPath $ValidZip -DestinationDir $stage -RequiredLeafFile "nimble.exe"
Expect-Throws "traversal zip" { Test-ZipArchiveSafety -ZipPath $TraversalZip -DestinationDir $stage -RequiredLeafFile "nimble.exe" }
Expect-Throws "rooted zip" { Test-ZipArchiveSafety -ZipPath $RootedZip -DestinationDir $stage -RequiredLeafFile "nimble.exe" }
Expect-Throws "drive zip" { Test-ZipArchiveSafety -ZipPath $DriveZip -DestinationDir $stage -RequiredLeafFile "nimble.exe" }
Expect-Throws "missing exe zip" { Test-ZipArchiveSafety -ZipPath $MissingExeZip -DestinationDir $stage -RequiredLeafFile "nimble.exe" }
Expect-Throws "empty zip" { Test-ZipArchiveSafety -ZipPath $EmptyZip -DestinationDir $stage -RequiredLeafFile "nimble.exe" }
Expect-Throws "corrupt zip" { Test-ZipArchiveSafety -ZipPath $CorruptZip -DestinationDir $stage -RequiredLeafFile "nimble.exe" }

# PE header & binary version matching
if (-not (Test-PeHeader -FilePath $PePath)) { throw "Expected valid PE header" }
if (Test-PeHeader -FilePath $BadPePath) { throw "Expected invalid PE header" }
Assert-BinaryVersionMatchesTag -ProductVersion "1.0.9" -ExpectedTag "v1.0.9"
Assert-BinaryVersionMatchesTag -ProductVersion "1.0.9.0" -ExpectedTag "v1.0.9"
Expect-Throws "version mismatch" { Assert-BinaryVersionMatchesTag -ProductVersion "1.0.8" -ExpectedTag "v1.0.9" }

# Release asset URL resolution: metadata path AND explicit -Version fallback path
$FullRelease = [pscustomobject]@{
  tag_name = "v1.0.9"
  assets = @(
    [pscustomobject]@{ name = $ExpectedArchiveName; browser_download_url = ($Prefix + $ExpectedArchiveName); size = 128 },
    [pscustomobject]@{ name = ($ExpectedArchiveName + ".sha256"); browser_download_url = ($Prefix + $ExpectedArchiveName + ".sha256") },
    [pscustomobject]@{ name = ($ExpectedArchiveName + ".sig"); browser_download_url = ($Prefix + $ExpectedArchiveName + ".sig") }
  )
}
$ResolvedMeta = Resolve-ReleaseAssetUrls -Release $FullRelease -Tag "v1.0.9" -AssetTarget "x86_64-pc-windows-msvc" -RepoName "ItzEvhyx/Nimble-browser"
if ($ResolvedMeta.SigUrl -cne ($Prefix + $ExpectedArchiveName + ".sig")) { throw "Metadata SigUrl mismatch" }

# Metadata missing .sig (legacy unsigned release) MUST fail closed
$LegacyRelease = [pscustomobject]@{
  tag_name = "v1.0.9"
  assets = @(
    [pscustomobject]@{ name = $ExpectedArchiveName; browser_download_url = ($Prefix + $ExpectedArchiveName); size = 128 },
    [pscustomobject]@{ name = ($ExpectedArchiveName + ".sha256"); browser_download_url = ($Prefix + $ExpectedArchiveName + ".sha256") }
  )
}
Expect-Throws "legacy release missing .sig" {
  Resolve-ReleaseAssetUrls -Release $LegacyRelease -Tag "v1.0.9" -AssetTarget "x86_64-pc-windows-msvc" -RepoName "ItzEvhyx/Nimble-browser"
} "missing required signature asset"

# Metadata with untrusted .sig host MUST fail closed
$EvilSigRelease = [pscustomobject]@{
  tag_name = "v1.0.9"
  assets = @(
    [pscustomobject]@{ name = $ExpectedArchiveName; browser_download_url = ($Prefix + $ExpectedArchiveName); size = 128 },
    [pscustomobject]@{ name = ($ExpectedArchiveName + ".sha256"); browser_download_url = ($Prefix + $ExpectedArchiveName + ".sha256") },
    [pscustomobject]@{ name = ($ExpectedArchiveName + ".sig"); browser_download_url = ("https://evil.example/" + $ExpectedArchiveName + ".sig") }
  )
}
Expect-Throws "untrusted .sig host" {
  Resolve-ReleaseAssetUrls -Release $EvilSigRelease -Tag "v1.0.9" -AssetTarget "x86_64-pc-windows-msvc" -RepoName "ItzEvhyx/Nimble-browser"
} "untrusted URL"

# Explicit -Version fallback path ($Release = $null when metadata lookup fails) MUST construct mandatory .sig URL
$ResolvedFallback = Resolve-ReleaseAssetUrls -Release $null -Tag "v1.0.9" -AssetTarget "x86_64-pc-windows-msvc" -RepoName "ItzEvhyx/Nimble-browser"
if ($ResolvedFallback.AssetUrl -cne ($Prefix + $ExpectedArchiveName)) { throw "Fallback AssetUrl mismatch" }
if ($ResolvedFallback.ShaUrl -cne ($Prefix + $ExpectedArchiveName + ".sha256")) { throw "Fallback ShaUrl mismatch" }
if ($ResolvedFallback.SigUrl -cne ($Prefix + $ExpectedArchiveName + ".sig")) { throw "Fallback SigUrl mismatch" }

# Deterministic synthetic stubs for Get-AuthenticodeSignature, Invoke-SecureHttpsRequest, and minisign
$script:MockAuthResult = [pscustomobject]@{
  Status = "Valid"
  StatusMessage = "Signature verified."
  SignerCertificate = [pscustomobject]@{ Subject = "CN=Microsoft Corporation, O=Microsoft Corporation" }
}
function Get-AuthenticodeSignature { param([string]$FilePath) return $script:MockAuthResult }

Assert-AuthenticodeValid -FilePath $PePath
Assert-AuthenticodeValid -FilePath $PePath -RequiredSubjectPattern "O=Microsoft Corporation"
Expect-Throws "wrong signer subject" { Assert-AuthenticodeValid -FilePath $PePath -RequiredSubjectPattern "O=Other Corp" }
foreach ($badStatus in @("NotSigned", "HashMismatch", "UnknownError")) {
  $script:MockAuthResult = [pscustomobject]@{ Status = $badStatus; StatusMessage = "bad"; SignerCertificate = $null }
  Expect-Throws ("authenticode " + $badStatus) { Assert-AuthenticodeValid -FilePath $PePath }
}
$script:MockAuthResult = [pscustomobject]@{ Status = "Valid"; StatusMessage = "missing cert"; SignerCertificate = $null }
Expect-Throws "authenticode valid without cert" { Assert-AuthenticodeValid -FilePath $PePath }

# Mock HTTPS responses + minisign command (completely isolated from network and host minisign)
$script:MockHttpRoutes = @{}
$script:MockMinisignPresent = $true
$script:MockMinisignMode = "valid"
$script:MockMinisignCalls = @()

function Invoke-SecureHttpsRequest {
  param([string]$Url, [string]$RequiredPrefix = "", [string]$OutFile = "", [int]$MaxRedirects = 5)
  Assert-TrustedHttpsUrl -Url $Url -RequiredPrefix $RequiredPrefix | Out-Null
  if (-not $script:MockHttpRoutes.ContainsKey($Url)) {
    throw "HTTPS request failed with HTTP status 404 for $Url"
  }
  return $script:MockHttpRoutes[$Url]
}

function Invoke-MockMinisign {
  $argList = @($args)
  $script:MockMinisignCalls += ,$argList
  if ($script:MockMinisignMode -eq "invalid") {
    $global:LASTEXITCODE = 1
    return
  }
  $sigFile = ""
  for ($i = 0; $i -lt $argList.Count; $i++) {
    if ($argList[$i] -eq "-x" -and ($i + 1) -lt $argList.Count) {
      $sigFile = $argList[$i + 1]
    }
  }
  $lines = [System.IO.File]::ReadAllLines($sigFile)
  $trusted = $lines[2].Substring("trusted comment: ".Length)
  $global:LASTEXITCODE = 0
  Write-Output "Signature and comment signature verified"
  if ($script:MockMinisignMode -eq "tampered-stdout") {
    Write-Output "Trusted comment: timestamp:1\`tversion:0.0.0"
  } else {
    Write-Output ("Trusted comment: " + $trusted)
  }
}

$script:RealGetCommand = Get-Command -Name "Get-Command" -CommandType Cmdlet
function Get-Command {
  param([string]$Name, [System.Management.Automation.ActionPreference]$ErrorAction)
  if ($Name -eq "minisign") {
    if (-not $script:MockMinisignPresent) { return $null }
    return (& $script:RealGetCommand -Name "Invoke-MockMinisign" -CommandType Function)
  }
  return (& $script:RealGetCommand @PSBoundParameters)
}

$SigUrl = $ResolvedFallback.SigUrl
$ShaUrl = $ResolvedFallback.ShaUrl
$ValidB64Sig = ${JSON.stringify(validB64Sig)}
$ValidRawSig = [System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String(${JSON.stringify(Buffer.from(validRawSig, "utf8").toString("base64"))}))

# 1) Valid base64 .sig with matching trusted version passes and uses exact provisioned pubkey
$script:MockHttpRoutes[$SigUrl] = $ValidB64Sig
$script:MockMinisignPresent = $true
$script:MockMinisignMode = "valid"
$script:MockMinisignCalls = @()
Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl $SigUrl -RequiredPrefix $Prefix -ExpectedTag "v1.0.9" -WorkDir $WorkDir
if ($script:MockMinisignCalls.Count -ne 1) { throw "Expected 1 minisign invocation" }
$lastArgs = $script:MockMinisignCalls[0]
if (($lastArgs -notcontains "-Vm") -or ($lastArgs -notcontains $ProvisionedPubkey)) {
  throw "minisign was not invoked with -Vm and provisioned pubkey"
}

# 2) Valid raw 4-line .sig also passes
$script:MockHttpRoutes[$SigUrl] = $ValidRawSig
Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl $SigUrl -RequiredPrefix $Prefix -ExpectedTag "v1.0.9" -WorkDir $WorkDir

# 3) Missing minisign tool fails closed
$script:MockMinisignPresent = $false
Expect-Throws "missing minisign tool" {
  Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl $SigUrl -RequiredPrefix $Prefix -ExpectedTag "v1.0.9" -WorkDir $WorkDir
} "minisign"
$script:MockMinisignPresent = $true

# 4) Empty / untrusted / unavailable .sig fails closed
Expect-Throws "empty sig url" {
  Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl "" -RequiredPrefix $Prefix -ExpectedTag "v1.0.9" -WorkDir $WorkDir
} "Legacy unsigned archives"
Expect-Throws "untrusted sig url" {
  Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl "https://evil.example/a.sig" -RequiredPrefix $Prefix -ExpectedTag "v1.0.9" -WorkDir $WorkDir
} "untrusted URL"
$script:MockHttpRoutes.Remove($SigUrl)
Expect-Throws "unavailable 404 sig" {
  Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl $SigUrl -RequiredPrefix $Prefix -ExpectedTag "v1.0.9" -WorkDir $WorkDir
} "404"

# 5) Cryptographic failure rejects even when trusted version matches
$script:MockHttpRoutes[$SigUrl] = $ValidB64Sig
$script:MockMinisignMode = "invalid"
Expect-Throws "minisign crypto failure" {
  Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl $SigUrl -RequiredPrefix $Prefix -ExpectedTag "v1.0.9" -WorkDir $WorkDir
} "signature verification failed"

# 6) Tampered minisign stdout trusted comment fails closed
$script:MockMinisignMode = "tampered-stdout"
Expect-Throws "tampered stdout comment" {
  Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl $SigUrl -RequiredPrefix $Prefix -ExpectedTag "v1.0.9" -WorkDir $WorkDir
} "reported trusted comment does not match"
$script:MockMinisignMode = "valid"

# 7) Malformed / missing version / wrong version / v-prefixed / case mismatch / duplicate version all fail closed
$BadSigs = @(
  @{ Label = "empty sig body"; Body = ""; Pattern = "empty" },
  @{ Label = "invalid base64"; Body = "!!!not-base64!!!"; Pattern = "Malformed published minisign" },
  @{ Label = "wrong line count"; Body = ${JSON.stringify(shortLineSig)}; Pattern = "expected 4 lines" },
  @{ Label = "missing trusted header"; Body = ${JSON.stringify(badTrustedHeaderSig)}; Pattern = "missing trusted comment header" },
  @{ Label = "missing version field"; Body = ${JSON.stringify(missingVersionSig)}; Pattern = "missing required 'version:1\\.0\\.9'" },
  @{ Label = "mismatched version"; Body = ${JSON.stringify(wrongVersionSig)}; Pattern = "does not match requested release tag" },
  @{ Label = "v-prefixed version"; Body = ${JSON.stringify(vPrefixedVersionSig)}; Pattern = "does not match requested release tag" },
  @{ Label = "duplicate version"; Body = ${JSON.stringify(dupVersionSig)}; Pattern = "duplicate 'version:' fields" }
)
foreach ($tc in $BadSigs) {
  $script:MockHttpRoutes[$SigUrl] = $tc.Body
  Expect-Throws $tc.Label {
    Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl $SigUrl -RequiredPrefix $Prefix -ExpectedTag "v1.0.9" -WorkDir $WorkDir
  } $tc.Pattern
}

# Case-sensitive prerelease mismatch
$script:MockHttpRoutes[$SigUrl] = ${JSON.stringify(wrongCasePrereleaseSig)}
Expect-Throws "case-sensitive prerelease mismatch" {
  Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl $SigUrl -RequiredPrefix $Prefix -ExpectedTag "v1.0.9-rc.1" -WorkDir $WorkDir
} "does not match requested release tag"

# 8) Full mandatory approval pipeline on explicit -Version fallback path (metadata absent)
$script:MockHttpRoutes[$ShaUrl] = ($ValidZipSha + "  " + $ExpectedArchiveName + "\`n")
$script:MockHttpRoutes[$SigUrl] = $ValidB64Sig
$script:MockAuthResult = [pscustomobject]@{
  Status = "Valid"
  StatusMessage = "Signature verified."
  SignerCertificate = [pscustomobject]@{ Subject = "CN=ItzEvhyx" }
}
$fb = Resolve-ReleaseAssetUrls -Release $null -Tag "v1.0.9" -AssetTarget "x86_64-pc-windows-msvc" -RepoName "ItzEvhyx/Nimble-browser"
$expSha = Get-ExpectedSha256 -ShaUrl $fb.ShaUrl -RequiredPrefix $fb.ReleaseBaseUrl -ExpectedFileName $fb.ExpectedArchiveName
$actSha = Get-FileSha256Hex -FilePath $ValidZip
if ($expSha -cne $actSha) { throw "Pipeline SHA mismatch" }
Assert-MinisignSignatureValid -FilePath $ValidZip -SigUrl $fb.SigUrl -RequiredPrefix $fb.ReleaseBaseUrl -ExpectedTag "v1.0.9" -WorkDir $WorkDir
$ExtractStage = Join-Path $WorkDir "extract-fb"
Test-ZipArchiveSafety -ZipPath $ValidZip -DestinationDir $ExtractStage -RequiredLeafFile "nimble.exe"
New-Item -ItemType Directory -Path $ExtractStage -Force | Out-Null
Expand-Archive -LiteralPath $ValidZip -DestinationPath $ExtractStage -Force
$ExtractedExe = Join-Path $ExtractStage "nimble.exe"
if (-not (Test-PeHeader -FilePath $ExtractedExe)) { throw "Extracted exe failed PE check" }
Assert-BinaryVersionMatchesTag -ProductVersion "1.0.9" -ExpectedTag "v1.0.9"
Assert-AuthenticodeValid -FilePath $ExtractedExe

Expect-Throws "empty sha url" { Get-ExpectedSha256 -ShaUrl "" -RequiredPrefix $Prefix -ExpectedFileName $ExpectedArchiveName }
Expect-Throws "http sha url" { Get-ExpectedSha256 -ShaUrl "http://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/a.sha256" -RequiredPrefix $Prefix -ExpectedFileName $ExpectedArchiveName }

Write-Output "PS1_HELPERS_OK"
`;
      const res = runPwsh(harness);
      assert.equal(res.status, 0, `pwsh helper suite failed:\nSTDOUT:\n${res.stdout}\nSTDERR:\n${res.stderr}`);
      assert.equal(res.stdout.trim(), "PS1_HELPERS_OK");
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  },
);

test(
  "installer.ps1 rejects untrusted TLS certificates in Invoke-SecureHttpsRequest",
  { skip: !PWSH_BIN || !HAS_OPENSSL },
  async () => {
    const work = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-ps1-tls-"));
    const keyPath = path.join(work, "key.pem");
    const certPath = path.join(work, "cert.pem");
    const gen = spawnSync(
      "openssl",
      [
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-keyout",
        keyPath,
        "-out",
        certPath,
        "-days",
        "1",
        "-subj",
        "/CN=127.0.0.1",
      ],
      { encoding: "utf8" },
    );
    assert.equal(gen.status, 0, gen.stderr);

    const server = https.createServer(
      { key: fs.readFileSync(keyPath), cert: fs.readFileSync(certPath) },
      (_req, res) => {
        res.writeHead(200);
        res.end("ok");
      },
    );
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
    const addr = server.address();
    assert.ok(addr && typeof addr === "object");
    const url = `https://127.0.0.1:${addr.port}/test`;

    try {
      const res = await runPwshAsync(`
        $tokens = $null; $errors = $null
        $ast = [System.Management.Automation.Language.Parser]::ParseFile(${JSON.stringify(INSTALLER_PS1)}, [ref]$tokens, [ref]$errors)
        foreach ($fn in $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] }, $true)) {
          . ([ScriptBlock]::Create($fn.Extent.Text))
        }
        try {
          Invoke-SecureHttpsRequest -Url ${JSON.stringify(url)} | Out-Null
          exit 2
        } catch {
          Write-Output "TLS_REJECTED"
          exit 0
        }
      `);
      assert.equal(res.status, 0, `expected self-signed TLS rejection, got stderr: ${res.stderr}`);
      assert.equal(res.stdout.trim(), "TLS_REJECTED");
    } finally {
      await new Promise<void>((resolve) => server.close(() => resolve()));
      fs.rmSync(work, { recursive: true, force: true });
    }
  },
);

test(
  "installer.ps1 preserves -Uninstall and -Uninstall -Purge behavior in isolated sandbox without requiring minisign",
  { skip: !PWSH_BIN },
  () => {
    const work = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-ps1-uninst-"));
    const userProfile = path.join(work, "user");
    const appData = path.join(work, "appdata");
    const localAppData = path.join(work, "localappdata");
    const exePath = path.join(userProfile, ".local", "bin", "nimble.exe");
    const profileFile = path.join(appData, "io.github.itzevhyx.nimble", "profile.dat");

    try {
      fs.mkdirSync(path.dirname(exePath), { recursive: true });
      fs.mkdirSync(path.dirname(profileFile), { recursive: true });
      fs.writeFileSync(exePath, "MZ-stub");
      fs.writeFileSync(profileFile, "user-profile");

      const env = { USERPROFILE: userProfile, APPDATA: appData, LOCALAPPDATA: localAppData };
      const r1 = spawnSync(
        PWSH_BIN!,
        ["-NoProfile", "-NonInteractive", "-File", INSTALLER_PS1, "-Uninstall"],
        { encoding: "utf8", env: { ...process.env, POWERSHELL_TELEMETRY_OPTOUT: "1", ...env } },
      );
      assert.equal(r1.status, 0, r1.stderr);
      assert.equal(fs.existsSync(exePath), false, "nimble.exe should be removed");
      assert.equal(fs.existsSync(profileFile), true, "profile should be kept without -Purge");

      const r2 = spawnSync(
        PWSH_BIN!,
        ["-NoProfile", "-NonInteractive", "-File", INSTALLER_PS1, "-Uninstall", "-Purge"],
        { encoding: "utf8", env: { ...process.env, POWERSHELL_TELEMETRY_OPTOUT: "1", ...env } },
      );
      assert.equal(r2.status, 0, r2.stderr);
      assert.equal(fs.existsSync(profileFile), false, "profile should be removed with -Purge");
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  },
);
