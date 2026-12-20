import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  buildUpdaterManifest,
  generateChecksumsFile,
  loadTauriUpdaterPubkey,
  readCargoLockBindings,
  REQUIRED_MATRIX_TARGETS,
  REQUIRED_UPDATER_PLATFORMS,
  requiredDistributionFiles,
  requiredVersionedArchives,
  TARGET_OS_FAMILIES,
  updateManifestPolicy,
  validateEngineEvidence,
  verifyMinisignFile,
  verifyReleaseArtifacts,
  verifyTagMatchesRepoVersion,
} from "../scripts/release-signing.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const RELEASE_WORKFLOW = path.join(REPO_ROOT, ".github", "workflows", "release.yml");
const WIN_AUTH_SCRIPT = path.join(REPO_ROOT, "scripts", "windows-authenticode.ps1");
const TAURI_CLI_ENTRY = path.join(REPO_ROOT, "node_modules", "@tauri-apps", "cli", "tauri.js");

function runTauriSigner(args: string[], extraEnv: Record<string, string> = {}) {
  if (!fs.existsSync(TAURI_CLI_ENTRY)) {
    throw new Error(
      `Local locked Tauri CLI entrypoint not found at ${TAURI_CLI_ENTRY}. Run 'npm ci --ignore-scripts' before running signing tests.`,
    );
  }
  const env: NodeJS.ProcessEnv = { ...process.env, CI: "true" };
  delete env.TAURI_SIGNING_PRIVATE_KEY;
  delete env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD;
  Object.assign(env, extraEnv);

  const res = spawnSync(process.execPath, [TAURI_CLI_ENTRY, "signer", ...args], {
    cwd: REPO_ROOT,
    env,
    encoding: "utf8",
    shell: false,
  });
  if (res.error) {
    throw new Error(`Failed to spawn local Tauri CLI (${TAURI_CLI_ENTRY}): ${res.error.message}`);
  }
  if (res.status !== 0) {
    throw new Error(`tauri signer ${args.join(" ")} failed (${res.status}): ${res.stderr || res.stdout}`);
  }
  return res;
}

function generateDisposableTauriKey(dir: string, name: string) {
  const keyPath = path.join(dir, `${name}.key`);
  runTauriSigner(["generate", "--ci", "-p", "", "-w", keyPath]);
  return {
    keyPath,
    pubPath: `${keyPath}.pub`,
    pubkey: fs.readFileSync(`${keyPath}.pub`, "utf8").trim(),
  };
}

function withTempDir(prefix: string, fn: (dir: string) => void) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  try {
    fn(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

function hasCommand(cmd: string, args: string[] = ["--version"]): boolean {
  const res = spawnSync(cmd, args, { encoding: "utf8" });
  return res.status === 0;
}

function resolvePwshBinary(): string | null {
  const envBin = process.env.PWSH_BIN?.trim();
  const candidates = [envBin, "pwsh"].filter((c): c is string => Boolean(c));
  for (const candidate of candidates) {
    const res = spawnSync(candidate, ["--version"], {
      env: { ...process.env, POWERSHELL_TELEMETRY_OPTOUT: "1" },
      encoding: "utf8",
    });
    if (res.status === 0) return candidate;
  }
  return null;
}

function resolvePython3Binary(): string | null {
  const candidates = process.platform === "win32" ? ["python3", "python"] : ["python3"];
  for (const candidate of candidates) {
    const res = spawnSync(candidate, ["--version"], { encoding: "utf8" });
    const verOut = `${res.stdout ?? ""}${res.stderr ?? ""}`.trim();
    if (res.status === 0 && /^Python 3\./.test(verOut)) {
      return candidate;
    }
  }
  return null;
}

function generateDisposableGpgKey(dir: string) {
  const gnupgHome = path.join(dir, "gnupg");
  fs.mkdirSync(gnupgHome, { mode: 0o700 });
  fs.writeFileSync(path.join(gnupgHome, "gpg-agent.conf"), "allow-loopback-pinentry\n", { mode: 0o600 });
  const env: NodeJS.ProcessEnv = { ...process.env, GNUPGHOME: gnupgHome };
  delete env.GPG_AGENT_INFO;
  delete env.GPG_TTY;
  const batch = [
    "%echo Generating disposable test GPG key",
    "Key-Type: eddsa",
    "Key-Curve: ed25519",
    "Key-Usage: sign",
    "Name-Real: Nimble Synthetic Release Test",
    "Name-Email: test-release@nimble.invalid",
    "Expire-Date: 1d",
    "%no-protection",
    "%commit",
    "",
  ].join("\n");

  const gen = spawnSync("gpg", ["--batch", "--no-tty", "--pinentry-mode", "loopback", "--gen-key"], {
    env,
    input: batch,
    encoding: "utf8",
  });
  assert.equal(gen.status, 0, `gpg --gen-key failed: ${gen.stderr}`);

  const list = spawnSync("gpg", ["--batch", "--no-tty", "--with-colons", "--fingerprint"], {
    env,
    encoding: "utf8",
  });
  assert.equal(list.status, 0, list.stderr);
  const fingerprint = list.stdout
    .split(/\r?\n/)
    .find((line) => line.startsWith("fpr:"))
    ?.split(":")[9]
    ?.toUpperCase();
  assert.ok(fingerprint && fingerprint.length === 40, "Expected 40-char GPG fingerprint");

  const pubPath = path.join(dir, "release-test.pub.asc");
  const exp = spawnSync("gpg", ["--batch", "--no-tty", "--armor", "--export", "--output", pubPath, fingerprint], {
    env,
    encoding: "utf8",
  });
  assert.equal(exp.status, 0, exp.stderr);

  return {
    gnupgHome,
    fingerprint,
    pubPath,
    cleanup() {
      spawnSync("gpgconf", ["--homedir", gnupgHome, "--kill", "all"], { env, encoding: "utf8" });
    },
    signFile(filePath: string) {
      const sig = spawnSync(
        "gpg",
        [
          "--batch",
          "--no-tty",
          "--pinentry-mode",
          "loopback",
          "--yes",
          "--armor",
          "--digest-algo",
          "SHA256",
          "--detach-sign",
          "--output",
          `${filePath}.asc`,
          filePath,
        ],
        { env, encoding: "utf8" },
      );
      assert.equal(sig.status, 0, `gpg sign failed for ${filePath}: ${sig.stderr}`);
    },
  };
}

function buildCompleteSyntheticRelease(dir: string, version: string, tauriKey: { keyPath: string; pubkey: string }) {
  const tag = `v${version}`;
  const artDir = path.join(dir, "artifacts");
  fs.mkdirSync(artDir, { recursive: true });

  const distFiles = requiredDistributionFiles(tag);
  for (const file of distFiles) {
    fs.writeFileSync(path.join(artDir, file), `synthetic-release-bytes:${file}:${version}\n`, "utf8");
  }
  fs.writeFileSync(path.join(artDir, `Nimble_${version}_x64_en-US.msi`), `synthetic-msi:${version}\n`, "utf8");

  const filesToTauriSign = Array.from(
    new Set([
      ...REQUIRED_UPDATER_PLATFORMS.map((p) => p.filename),
      ...requiredVersionedArchives(tag),
    ]),
  );
  for (const filename of filesToTauriSign) {
    runTauriSigner(["sign", "-f", tauriKey.keyPath, "-p", "", "--app-version", version, path.join(artDir, filename)]);
  }

  const cargoLockBindings = readCargoLockBindings(path.join(REPO_ROOT, "src-tauri", "Cargo.lock"));
  const sampleRuntimeVersions: Record<string, string> = {
    linux: "2.54.5",
    macos: "620.1.16",
    windows: "136.0.3240.50",
  };
  for (const target of REQUIRED_MATRIX_TARGETS) {
    const osFamily = TARGET_OS_FAMILIES[target as keyof typeof TARGET_OS_FAMILIES];
    fs.writeFileSync(
      path.join(artDir, `engine-${target}.json`),
      JSON.stringify(
        {
          schema_version: 1,
          captured_at: "2026-12-20T12:00:00Z",
          os_family: osFamily,
          app_version: version,
          cargo_lock_bindings: cargoLockBindings,
          runtime: {
            engine: `synthetic-${osFamily}-engine`,
            runtime_version: sampleRuntimeVersions[osFamily],
          },
        },
        null,
        2,
      ),
      "utf8",
    );
  }

  return { artDir, tag, cargoLockBindings };
}

test("verifyTagMatchesRepoVersion passes for matching repo version and fails closed on mismatch", () => {
  const pkg = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, "package.json"), "utf8"));
  const matched = verifyTagMatchesRepoVersion({ tag: `v${pkg.version}`, rootDir: REPO_ROOT });
  assert.equal(matched.version, pkg.version);
  assert.equal(matched.tag, `v${pkg.version}`);

  assert.throws(
    () => verifyTagMatchesRepoVersion({ tag: "v99.99.99", rootDir: REPO_ROOT }),
    /does not match repo manifests/,
  );
  assert.throws(
    () => verifyTagMatchesRepoVersion({ tag: pkg.version, rootDir: REPO_ROOT }),
    /must match vX\.Y\.Z/,
  );

  withTempDir("nimble-tag-mismatch-", (dir) => {
    fs.mkdirSync(path.join(dir, "src-tauri"), { recursive: true });
    fs.writeFileSync(path.join(dir, "package.json"), JSON.stringify({ version: "2.0.0" }));
    fs.writeFileSync(path.join(dir, "src-tauri", "tauri.conf.json"), JSON.stringify({ version: "2.0.0" }));
    fs.writeFileSync(path.join(dir, "src-tauri", "Cargo.toml"), '[package]\nname = "nimble"\nversion = "1.9.9"\n');
    assert.throws(
      () => verifyTagMatchesRepoVersion({ tag: "v2.0.0", rootDir: dir }),
      /Cargo\.toml \(1\.9\.9\)/,
    );
  });
});

test("verifyMinisignFile validates --app-version signatures and rejects wrong key, production key, tampered bytes, or missing/wrong version", () => {
  withTempDir("nimble-minisign-test-", (dir) => {
    const keyA = generateDisposableTauriKey(dir, "keyA");
    const keyB = generateDisposableTauriKey(dir, "keyB");
    const prodPubkey = loadTauriUpdaterPubkey(path.join(REPO_ROOT, "src-tauri", "tauri.conf.json"));

    const payload = path.join(dir, "Nimble-Linux-x64.deb");
    fs.writeFileSync(payload, "synthetic-linux-deb-payload-bytes\n", "utf8");
    runTauriSigner(["sign", "-f", keyA.keyPath, "-p", "", "--app-version", "1.2.3", payload]);

    const ok = verifyMinisignFile({
      filePath: payload,
      pubkeyBase64: keyA.pubkey,
      expectedAppVersion: "1.2.3",
    });
    assert.equal(ok.signedVersion, "1.2.3");

    // Reject wrong disposable public key
    assert.throws(
      () =>
        verifyMinisignFile({
          filePath: payload,
          pubkeyBase64: keyB.pubkey,
          expectedAppVersion: "1.2.3",
        }),
      /key ID mismatch/,
    );

    // Reject disposable key signature against embedded production public key
    assert.throws(
      () =>
        verifyMinisignFile({
          filePath: payload,
          pubkeyBase64: prodPubkey,
          expectedAppVersion: "1.2.3",
        }),
      /key ID mismatch/,
    );

    // Reject wrong app version
    assert.throws(
      () =>
        verifyMinisignFile({
          filePath: payload,
          pubkeyBase64: keyA.pubkey,
          expectedAppVersion: "1.2.4",
        }),
      /app version mismatch/,
    );

    // Reject signature generated without --app-version
    const noVerPayload = path.join(dir, "no-version.bin");
    fs.writeFileSync(noVerPayload, "unsigned-version-test\n", "utf8");
    runTauriSigner(["sign", "-f", keyA.keyPath, "-p", "", noVerPayload]);
    assert.throws(
      () =>
        verifyMinisignFile({
          filePath: noVerPayload,
          pubkeyBase64: keyA.pubkey,
          expectedAppVersion: "1.2.3",
        }),
      /missing required 'version:1\.2\.3'/,
    );

    // Reject tampered payload bytes
    fs.appendFileSync(payload, "tampered");
    assert.throws(
      () =>
        verifyMinisignFile({
          filePath: payload,
          pubkeyBase64: keyA.pubkey,
          expectedAppVersion: "1.2.3",
        }),
      /payload Ed25519 signature verification failed/,
    );
  });
});

test("end-to-end publisher manifest, signing, rollout/halt/renewal, GPG, and fail-closed verification", () => {
  withTempDir("nimble-release-e2e-", (dir) => {
    const { version } = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, "package.json"), "utf8"));
    const repo = "ItzEvhyx/Nimble-browser";
    const now = 1_800_000_000;
    const tauriKey = generateDisposableTauriKey(dir, "publisher");
    const { artDir, tag } = buildCompleteSyntheticRelease(dir, version, tauriKey);

    const built = buildUpdaterManifest({
      artifactsDir: artDir,
      tag,
      version,
      repo,
      sequence: 42,
      ttlDays: 30,
      rollout: 25,
      paused: false,
      pubkeyBase64: tauriKey.pubkey,
      nowSeconds: now,
    });

    assert.equal(built.manifest.version, version);
    assert.equal(built.manifest.sequence, 42);
    assert.equal(built.manifest.expires, now + 30 * 86400);
    assert.equal(built.manifest.rollout, 25);
    assert.equal(built.manifest.paused, false);
    assert.equal(Object.keys(built.manifest.platforms).length, REQUIRED_UPDATER_PLATFORMS.length);

    // Sign final latest.json bytes with --app-version
    const manifestPath = path.join(artDir, "latest.json");
    runTauriSigner(["sign", "-f", tauriKey.keyPath, "-p", "", "--app-version", version, manifestPath]);

    // Include the dependency inventory in the detached checksum signature.
    const sbomPath = path.join(artDir, "nimble.cdx.json");
    const sbom = JSON.stringify({ bomFormat: "CycloneDX", specVersion: "1.6", version: 1 });
    fs.writeFileSync(sbomPath, sbom);
    generateChecksumsFile({ artifactsDir: artDir });
    assert.match(fs.readFileSync(path.join(artDir, "SHA256SUMS.txt"), "utf8"),
      /^[a-f0-9]{64}  nimble\.cdx\.json$/m);

    let gpgOpts: { gpgPubkeyFile?: string; gpgFingerprint?: string } = {};
    let gpgHomeToStop: string | null = null;
    if (process.platform === "linux" && hasCommand("gpg")) {
      const gpg = generateDisposableGpgKey(dir);
      gpgHomeToStop = gpg.gnupgHome;
      const toSign = [
        "SHA256SUMS.txt",
        "Nimble-Linux-x64.deb",
        "Nimble-Linux-arm64.deb",
        "nimble-linux-x64",
        "nimble-linux-arm64",
        `nimble-${tag}-x86_64-unknown-linux-gnu.tar.gz`,
        `nimble-${tag}-aarch64-unknown-linux-gnu.tar.gz`,
      ];
      for (const f of toSign) {
        gpg.signFile(path.join(artDir, f));
      }
      gpgOpts = { gpgPubkeyFile: gpg.pubPath, gpgFingerprint: gpg.fingerprint };
    }

    try {
      // Complete release verifies cleanly against repo Cargo.lock using ONLY public keys
      const verified = verifyReleaseArtifacts({
        artifactsDir: artDir,
        tag,
        repo,
        rootDir: REPO_ROOT,
        pubkeyBase64: tauriKey.pubkey,
        nowSeconds: now,
        ...gpgOpts,
      });
      assert.equal(verified.ok, true);
      assert.equal(verified.sequence, 42);
      assert.equal(verified.rollout, 25);
      assert.equal(verified.paused, false);
      assert.equal(verified.verifiedArchiveSigs.length, 5);
      fs.appendFileSync(sbomPath, " ");
      assert.throws(() => verifyReleaseArtifacts({
        artifactsDir: artDir, tag, repo, rootDir: REPO_ROOT,
        pubkeyBase64: tauriKey.pubkey, nowSeconds: now, ...gpgOpts,
      }), /SHA-256 mismatch for nimble\.cdx\.json/);
      fs.writeFileSync(sbomPath, sbom);
    } finally {
      if (gpgHomeToStop) {
        spawnSync("gpgconf", ["--kill", "gpg-agent"], {
          env: { ...process.env, GNUPGHOME: gpgHomeToStop },
          encoding: "utf8",
        });
      }
    }

    // Sequence continuity via minSequence after policy re-signing
    const continued = buildUpdaterManifest({
      artifactsDir: artDir,
      tag,
      version,
      repo,
      sequence: 43,
      minSequence: 45,
      ttlDays: 30,
      rollout: 100,
      paused: false,
      pubkeyBase64: tauriKey.pubkey,
      nowSeconds: now,
      outPath: path.join(dir, "continued.json"),
    });
    assert.equal(continued.manifest.sequence, 46, "minSequence floor must advance next release sequence monotonically");

    // Rollout update, immediate kill switch, and expiry renewal require strictly higher sequence
    assert.throws(
      () =>
        updateManifestPolicy({
          manifestPath,
          sequence: 42,
          rollout: 100,
          nowSeconds: now,
        }),
      /strictly greater/,
    );

    const halted = updateManifestPolicy({
      manifestPath,
      sequence: 43,
      rollout: 0,
      paused: true,
      ttlDays: 30,
      nowSeconds: now + 3600,
    });
    assert.equal(halted.manifest.sequence, 43);
    assert.equal(halted.manifest.rollout, 0);
    assert.equal(halted.manifest.paused, true);

    // Unsigned modification to latest.json MUST fail verification until re-signed
    assert.throws(
      () =>
        verifyReleaseArtifacts({
          artifactsDir: artDir,
          tag,
          repo,
          pubkeyBase64: tauriKey.pubkey,
          nowSeconds: now + 3600,
          requireChecksums: false,
        }),
      /payload Ed25519 signature verification failed/,
    );

    // Re-signing exact final bytes restores valid verification
    runTauriSigner(["sign", "-f", tauriKey.keyPath, "-p", "", "--app-version", version, manifestPath]);
    const verifiedHalted = verifyReleaseArtifacts({
      artifactsDir: artDir,
      tag,
      repo,
      pubkeyBase64: tauriKey.pubkey,
      nowSeconds: now + 3600,
      requireChecksums: false,
    });
    assert.equal(verifiedHalted.sequence, 43);
    assert.equal(verifiedHalted.paused, true);
    assert.equal(verifiedHalted.rollout, 0);

    // Expired manifest fails closed
    assert.throws(
      () =>
        verifyReleaseArtifacts({
          artifactsDir: artDir,
          tag,
          repo,
          pubkeyBase64: tauriKey.pubkey,
          nowSeconds: halted.manifest.expires + 1,
          requireChecksums: false,
        }),
      /expires must be a future Unix epoch integer/,
    );

    // Missing engine evidence fails closed
    const engPath = path.join(artDir, "engine-x86_64-unknown-linux-gnu.json");
    const engBackup = fs.readFileSync(engPath, "utf8");
    fs.unlinkSync(engPath);
    assert.throws(
      () =>
        verifyReleaseArtifacts({
          artifactsDir: artDir,
          tag,
          repo,
          rootDir: REPO_ROOT,
          pubkeyBase64: tauriKey.pubkey,
          nowSeconds: now + 3600,
          requireChecksums: false,
        }),
      /Missing required engine evidence artifact/,
    );

    // Bad engine evidence: mismatched os_family fails closed
    const badOs = JSON.parse(engBackup);
    badOs.os_family = "windows";
    fs.writeFileSync(engPath, JSON.stringify(badOs), "utf8");
    assert.throws(
      () =>
        verifyReleaseArtifacts({
          artifactsDir: artDir,
          tag,
          repo,
          rootDir: REPO_ROOT,
          pubkeyBase64: tauriKey.pubkey,
          nowSeconds: now + 3600,
          requireChecksums: false,
        }),
      /os_family mismatch/,
    );

    // Bad engine evidence: empty runtime.runtime_version fails closed
    const badRuntime = JSON.parse(engBackup);
    badRuntime.runtime.runtime_version = "   ";
    fs.writeFileSync(engPath, JSON.stringify(badRuntime), "utf8");
    assert.throws(
      () =>
        verifyReleaseArtifacts({
          artifactsDir: artDir,
          tag,
          repo,
          rootDir: REPO_ROOT,
          pubkeyBase64: tauriKey.pubkey,
          nowSeconds: now + 3600,
          requireChecksums: false,
        }),
      /missing or empty runtime\.runtime_version/,
    );

    // Bad engine evidence: mismatched app_version fails closed
    const badAppVer = JSON.parse(engBackup);
    badAppVer.app_version = "1.0.8";
    fs.writeFileSync(engPath, JSON.stringify(badAppVer), "utf8");
    assert.throws(
      () =>
        verifyReleaseArtifacts({
          artifactsDir: artDir,
          tag,
          repo,
          rootDir: REPO_ROOT,
          pubkeyBase64: tauriKey.pubkey,
          nowSeconds: now + 3600,
          requireChecksums: false,
        }),
      /app_version mismatch/,
    );

    // Bad engine evidence: mismatched Cargo.lock binding fails closed
    const badBinding = JSON.parse(engBackup);
    badBinding.cargo_lock_bindings.wry = "0.0.1-wrong";
    fs.writeFileSync(engPath, JSON.stringify(badBinding), "utf8");
    assert.throws(
      () =>
        verifyReleaseArtifacts({
          artifactsDir: artDir,
          tag,
          repo,
          rootDir: REPO_ROOT,
          pubkeyBase64: tauriKey.pubkey,
          nowSeconds: now + 3600,
          requireChecksums: false,
        }),
      /binding 'wry' mismatch/,
    );
    fs.writeFileSync(engPath, engBackup, "utf8");

    // Missing versioned archive signatures (Linux tar.gz, macOS tar.gz, Windows zip) fail closed
    for (const archiveName of [
      `nimble-${tag}-x86_64-unknown-linux-gnu.tar.gz`,
      `nimble-${tag}-aarch64-apple-darwin.tar.gz`,
      `nimble-${tag}-x86_64-pc-windows-msvc.zip`,
    ]) {
      const archiveSigPath = path.join(artDir, `${archiveName}.sig`);
      const sigBackup = fs.readFileSync(archiveSigPath);
      fs.unlinkSync(archiveSigPath);
      assert.throws(
        () =>
          verifyReleaseArtifacts({
            artifactsDir: artDir,
            tag,
            repo,
            rootDir: REPO_ROOT,
            pubkeyBase64: tauriKey.pubkey,
            nowSeconds: now + 3600,
            requireChecksums: false,
          }),
        /Signature file does not exist/,
        `Expected verifyReleaseArtifacts to fail when ${archiveName}.sig is missing`,
      );
      fs.writeFileSync(archiveSigPath, sigBackup);
    }

    // Missing updater signature fails closed in buildUpdaterManifest
    fs.unlinkSync(path.join(artDir, "Nimble-Setup-x64.exe.sig"));
    assert.throws(
      () =>
        buildUpdaterManifest({
          artifactsDir: artDir,
          tag,
          version,
          repo,
          sequence: 44,
          rollout: 100,
          paused: false,
          pubkeyBase64: tauriKey.pubkey,
          nowSeconds: now,
        }),
      /Signature file does not exist/,
    );
  });
});

test("release.yml isolates unsigned test builds, enforces least privilege, and keeps secrets out of validation steps", () => {
  const raw = fs.readFileSync(RELEASE_WORKFLOW, "utf8");

  // Top-level least privilege
  assert.match(raw, /^permissions:\s*\{\}\s*$/m, "Workflow root must set permissions: {}");

  // Split workflow by top-level jobs
  const jobsSection = raw.split(/^jobs:\s*$/m)[1];
  assert.ok(jobsSection, "Expected jobs: section in release.yml");

  function extractJobBlock(jobName: string): string {
    const startRe = new RegExp(`^  ${jobName}:\\s*$`, "m");
    const startMatch = startRe.exec(jobsSection);
    assert.ok(startMatch, `Missing job '${jobName}' in release.yml`);
    const rest = jobsSection.slice(startMatch.index);
    const nextMatch = /\n  [a-zA-Z0-9_-]+:\s*\n/.exec(rest.slice(1));
    return nextMatch ? rest.slice(0, nextMatch.index + 1) : rest;
  }

  const auditJob = extractJobBlock("release-config-audit");
  const unsignedJob = extractJobBlock("build-unsigned-test");
  const buildJob = extractJobBlock("build-release");
  const publishJob = extractJobBlock("publish-release");

  // Phase 0 audit preserved and executed strictly before locked npm ci --ignore-scripts and signing tests
  assert.match(auditJob, /node scripts\/audit-release-config\.mjs/);
  assert.match(buildJob, /node scripts\/audit-release-config\.mjs/);
  assert.doesNotMatch(auditJob, /secrets\./, "Audit job must never read secrets");

  const configAuditIdx = auditJob.indexOf("node scripts/audit-release-config.mjs");
  const configAuditTestIdx = auditJob.indexOf("tests/releaseConfigAudit.test.ts");
  const auditNpmCiIdx = auditJob.indexOf("npm ci --ignore-scripts");
  const signingTestIdx = auditJob.indexOf("tests/releaseSigning.test.ts");
  assert.ok(configAuditIdx !== -1, "Expected Phase 0 config audit script in release-config-audit");
  assert.ok(configAuditTestIdx !== -1, "Expected releaseConfigAudit.test.ts in release-config-audit");
  assert.ok(auditNpmCiIdx !== -1, "Expected locked 'npm ci --ignore-scripts' in release-config-audit");
  assert.ok(signingTestIdx !== -1, "Expected releaseSigning.test.ts in release-config-audit");
  assert.ok(
    configAuditIdx < auditNpmCiIdx && configAuditTestIdx < auditNpmCiIdx,
    "Config audit must run before npm ci / package scripts",
  );
  assert.ok(
    auditNpmCiIdx < signingTestIdx,
    "Locked node deps must be installed before running releaseSigning.test.ts",
  );
  assert.match(
    auditJob,
    /NIMBLE_SKIP_NATIVE_ENGINE_TEST:\s*"?1"?/,
    "Audit job without Linux WebKitGTK must skip the native engine test (covered by matrix jobs with WebKitGTK/WKWebView/WebView2)",
  );

  // Unsigned test job completely isolated from production secrets and publishing
  assert.match(unsignedJob, /if:\s*github\.event_name == 'workflow_dispatch'/);
  assert.doesNotMatch(unsignedJob, /^\s+environment:/m, "Unsigned test job must not attach to a protected environment");
  assert.doesNotMatch(unsignedJob, /secrets\./, "Unsigned test job must not reference any secrets");
  assert.match(unsignedJob, /--no-sign/);
  assert.doesNotMatch(unsignedJob, /contents:\s*write/);

  // Production build & publish restricted strictly to v* tag pushes in release-production
  assert.match(buildJob, /if:\s*github\.event_name == 'push' && startsWith\(github\.ref, 'refs\/tags\/v'\)/);
  assert.match(buildJob, /^\s+environment:\s*release-production\s*$/m);
  assert.match(buildJob, /contents:\s*read/);
  assert.doesNotMatch(buildJob, /contents:\s*write/);

  assert.match(publishJob, /if:\s*github\.event_name == 'push' && startsWith\(github\.ref, 'refs\/tags\/v'\)/);
  assert.match(publishJob, /needs:\s*\[release-config-audit,\s*build-release\]/);
  assert.match(publishJob, /^\s+environment:\s*release-production\s*$/m);
  assert.match(publishJob, /contents:\s*write/);
  assert.doesNotMatch(publishJob, /build-unsigned-test/);

  // Engine evidence capture uses --check and runs after pinned actions/setup-python
  const setupPythonIdx = buildJob.search(/uses: actions\/setup-python@[a-f0-9]{40}\b/);
  const engineEvidenceCmd =
    'python3 scripts/engine-version.py --check --output "dist-release/engine-${{ matrix.target }}.json"';
  const engineCaptureIdx = buildJob.indexOf(engineEvidenceCmd);
  assert.ok(setupPythonIdx !== -1, "Expected pinned actions/setup-python in build-release");
  assert.ok(engineCaptureIdx !== -1, `Expected '${engineEvidenceCmd}' in build-release`);
  assert.ok(setupPythonIdx < engineCaptureIdx, "pinned actions/setup-python must precede engine evidence capture");

  // Sequence continuity floor passed to build-manifest and locked deps installed without lifecycle scripts
  assert.match(publishJob, /npm ci --ignore-scripts/);
  assert.match(publishJob, /NIMBLE_MIN_SEQUENCE/);
  assert.match(publishJob, /--min-sequence/);

  // Windows pre-bundle signCommand + final installer verification
  assert.match(buildJob, /signCommand/);
  assert.match(buildJob, /scripts\/windows-authenticode\.ps1/);

  // Never invoke npx tauri (avoids network fetches); use local locked Tauri CLI directly
  assert.doesNotMatch(raw, /\bnpx\s+tauri\b/, "release.yml must not invoke npx tauri");

  // Every Tauri signer sign invocation uses the local locked CLI and binds --app-version (updaters + versioned archives + latest.json)
  const allSignerSignLines = raw.match(/^[^\n]*\bsigner\s+sign\b[^\n]*$/gm) ?? [];
  assert.ok(
    allSignerSignLines.length >= 8,
    `Expected >= 8 Tauri signer invocations (updaters, versioned archives, and latest.json), got ${allSignerSignLines.length}`,
  );
  for (const line of allSignerSignLines) {
    assert.match(
      line,
      /node node_modules\/@tauri-apps\/cli\/tauri\.js signer sign/,
      `Every tauri signer sign call must invoke local locked node_modules/@tauri-apps/cli/tauri.js: ${line}`,
    );
    assert.match(line, /--app-version/, `Every tauri signer sign call must pass --app-version: ${line}`);
  }

  // Verification steps must NEVER reference secrets.*
  const verificationStepNames = [
    "Verify Linux production signatures and checksums",
    "Verify macOS hardened runtime, notarization, and updater signatures",
    "Verify Windows Authenticode, updater signature, and checksums",
    "Generate latest.json updater manifest (validating all signed targets)",
    "Verify complete signed release before publication (no secrets)",
  ];
  for (const stepName of verificationStepNames) {
    const idx = raw.indexOf(`- name: ${stepName}`);
    assert.ok(idx !== -1, `Expected verification step '${stepName}' in release.yml`);
    const nextStepIdx = raw.indexOf("\n      - ", idx + 1);
    const stepBlock = nextStepIdx === -1 ? raw.slice(idx) : raw.slice(idx, nextStepIdx);
    assert.doesNotMatch(
      stepBlock,
      /secrets\./,
      `Verification step '${stepName}' must not reference any secrets`,
    );
  }
});

test("windows-authenticode.ps1 passes PowerShell syntax check and fails closed on missing credentials or verify error", (t) => {
  const pwsh = resolvePwshBinary();
  if (!pwsh) {
    t.skip("pwsh is not available on this host");
    return;
  }

  const baseEnv: Record<string, string> = {
    PATH: process.env.PATH ?? "",
    HOME: process.env.HOME ?? os.tmpdir(),
    POWERSHELL_TELEMETRY_OPTOUT: "1",
  };
  if (process.platform === "win32") {
    for (const key of [
      "SystemRoot",
      "WINDIR",
      "ComSpec",
      "PATHEXT",
      "TEMP",
      "TMP",
      "USERPROFILE",
      "LOCALAPPDATA",
      "APPDATA",
    ]) {
      const val = process.env[key];
      if (val) baseEnv[key] = val;
    }
  }

  // 1. Parse-check script syntax with PowerShell AST parser
  const parseCheck = spawnSync(
    pwsh,
    [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      `$errs = $null; [System.Management.Automation.Language.Parser]::ParseFile('${WIN_AUTH_SCRIPT.replace(/'/g, "''")}', [ref]$null, [ref]$errs) | Out-Null; if ($errs.Count -gt 0) { $errs | ForEach-Object { Write-Error $_.Message }; exit 1 }`,
    ],
    { env: baseEnv, encoding: "utf8" },
  );
  assert.equal(parseCheck.status, 0, `PowerShell parse error: ${parseCheck.stderr}`);

  withTempDir("nimble-win-auth-test-", (dir) => {
    // Create synthetic fake signtool executables (pass and fail)
    const fakeOk = path.join(dir, process.platform === "win32" ? "signtool-ok.cmd" : "signtool-ok.sh");
    const fakeFail = path.join(dir, process.platform === "win32" ? "signtool-fail.cmd" : "signtool-fail.sh");
    const sampleExe = path.join(dir, "nimble.exe");
    fs.writeFileSync(sampleExe, "synthetic-pe", "utf8");

    if (process.platform === "win32") {
      fs.writeFileSync(fakeOk, "@echo off\r\nexit /b 0\r\n");
      fs.writeFileSync(fakeFail, "@echo off\r\nexit /b 1\r\n");
    } else {
      fs.writeFileSync(fakeOk, "#!/usr/bin/env sh\nexit 0\n");
      fs.chmodSync(fakeOk, 0o755);
      fs.writeFileSync(fakeFail, "#!/usr/bin/env sh\nexit 1\n");
      fs.chmodSync(fakeFail, 0o755);
    }

    // 2. Preflight fails closed when no signing credentials are set
    const noCreds = spawnSync(
      pwsh,
      ["-NoProfile", "-NonInteractive", "-File", WIN_AUTH_SCRIPT, "-Mode", "preflight", "-SignToolPath", fakeOk],
      { env: baseEnv, encoding: "utf8" },
    );
    assert.notEqual(noCreds.status, 0, "Preflight must fail closed with no credentials");
    assert.match(noCreds.stderr + noCreds.stdout, /docs\/signing\.md/);

    // 3. Preflight fails closed on partial Azure credentials
    const partialAzure = spawnSync(
      pwsh,
      ["-NoProfile", "-NonInteractive", "-File", WIN_AUTH_SCRIPT, "-Mode", "preflight", "-SignToolPath", fakeOk],
      { env: { ...baseEnv, AZURE_TRUSTED_SIGNING_ENDPOINT: "https://example.invalid" }, encoding: "utf8" },
    );
    assert.notEqual(partialAzure.status, 0, "Preflight must fail closed with partial Azure credentials");
    assert.match(partialAzure.stderr + partialAzure.stdout, /Incomplete Azure Trusted Signing/);

    // 4. Preflight passes when complete PFX credentials exist
    const pfxOk = spawnSync(
      pwsh,
      ["-NoProfile", "-NonInteractive", "-File", WIN_AUTH_SCRIPT, "-Mode", "preflight", "-SignToolPath", fakeOk],
      {
        env: { ...baseEnv, WINDOWS_CERT_BASE64: Buffer.from("fake-pfx").toString("base64"), WINDOWS_CERT_PASSWORD: "pw" },
        encoding: "utf8",
      },
    );
    assert.equal(pfxOk.status, 0, `Expected preflight PFX pass, got: ${pfxOk.stderr}`);
    assert.match(pfxOk.stdout, /provider=pfx/);

    // 5. Verify fails closed when signtool returns non-zero (and reads no secrets)
    const verifyFail = spawnSync(
      pwsh,
      [
        "-NoProfile",
        "-NonInteractive",
        "-File",
        WIN_AUTH_SCRIPT,
        "-Mode",
        "verify",
        "-TargetPath",
        sampleExe,
        "-SignToolPath",
        fakeFail,
      ],
      { env: baseEnv, encoding: "utf8" },
    );
    assert.notEqual(verifyFail.status, 0, "Verify must fail closed when signtool verify fails");

    // 6. On non-Windows hosts, verify passes with fake passing signtool and zero secrets
    if (process.platform !== "win32") {
      const verifyOk = spawnSync(
        pwsh,
        [
          "-NoProfile",
          "-NonInteractive",
          "-File",
          WIN_AUTH_SCRIPT,
          "-Mode",
          "verify",
          "-TargetPath",
          sampleExe,
          "-SignToolPath",
          fakeOk,
        ],
        { env: baseEnv, encoding: "utf8" },
      );
      assert.equal(verifyOk.status, 0, `Expected verify pass with fake signtool, got: ${verifyOk.stderr}`);
    }
  });
});

test("live scripts/engine-version.py --check output satisfies validateEngineEvidence against Cargo.lock", (t) => {
  if (process.env.NIMBLE_SKIP_NATIVE_ENGINE_TEST === "1") {
    t.skip("Skipping native engine evidence test (NIMBLE_SKIP_NATIVE_ENGINE_TEST=1)");
    return;
  }

  const engineScript = path.join(REPO_ROOT, "scripts", "engine-version.py");
  const pythonBin = resolvePython3Binary();
  if (!fs.existsSync(engineScript) || !pythonBin) {
    t.skip("scripts/engine-version.py or python3 is unavailable");
    return;
  }

  const targetByPlatform: Record<string, string> = {
    linux: process.arch === "arm64" ? "aarch64-unknown-linux-gnu" : "x86_64-unknown-linux-gnu",
    darwin: process.arch === "arm64" ? "aarch64-apple-darwin" : "x86_64-apple-darwin",
    win32: "x86_64-pc-windows-msvc",
  };
  const target = targetByPlatform[process.platform];
  if (!target) {
    t.skip(`Unsupported host platform: ${process.platform}`);
    return;
  }

  withTempDir("nimble-live-engine-", (dir) => {
    const outPath = path.join(dir, `engine-${target}.json`);
    const run = spawnSync(pythonBin, [engineScript, "--check", "--output", outPath], {
      cwd: REPO_ROOT,
      encoding: "utf8",
    });
    assert.equal(run.status, 0, `engine-version.py --check failed: ${run.stderr}`);
    const parsed = JSON.parse(fs.readFileSync(outPath, "utf8"));
    const pkg = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, "package.json"), "utf8"));
    const expectedBindings = readCargoLockBindings(path.join(REPO_ROOT, "src-tauri", "Cargo.lock"));

    const res = validateEngineEvidence({
      evidence: parsed,
      target,
      expectedVersion: pkg.version,
      expectedBindings,
    });
    assert.ok(res.runtime_version.length > 0);
  });
});
