#!/usr/bin/env node
/**
 * Reproducible, isolated end-to-end emergency-patch dry run (Phase 12).
 *
 * Exercises the complete emergency response lifecycle using ONLY freshly
 * generated disposable Ed25519 minisign and GPG keys (deleted in `finally`),
 * synthetic release payloads, and zero network/git/production-secret access:
 *
 *   1. Signed baseline release (`v1.0.9`, sequence 20) + SBOM + GPG + engine evidence
 *   2. Immediate containment manifest (`v1.0.9`, sequence 21, paused=true, rollout=0,
 *      disabledExtensions=["bettermarks"]) + preservation check across policy renewals
 *   3. Emergency patch release (`v1.0.10`, raw sequence 19 + --min-sequence 21 => 22,
 *      paused=false, rollout=100, disabledExtensions=[]) + SBOM + GPG + full verify-release
 *   4. Fail-closed tamper & rollback checks (SBOM tamper, payload tamper, invalid extension ID,
 *      sequence regression)
 *
 * Pass `--out-dir <dir>` to retain the public artifacts (with all private keys
 * already destroyed) for downstream Rust updater client verification.
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import {
  generateChecksumsFile,
  parseDisabledExtensions,
  readCargoLockBindings,
  REQUIRED_MATRIX_TARGETS,
  REQUIRED_UPDATER_PLATFORMS,
  requiredDistributionFiles,
  requiredVersionedArchives,
  TARGET_OS_FAMILIES,
  updateManifestPolicy,
  verifyMinisignFile,
  verifyReleaseArtifacts,
} from "./release-signing.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const TAURI_CLI_JS = path.join(REPO_ROOT, "node_modules", "@tauri-apps", "cli", "tauri.js");
const RELEASE_SIGNING_JS = path.join(REPO_ROOT, "scripts", "release-signing.mjs");
const SBOM_SCRIPT_PY = path.join(REPO_ROOT, "scripts", "release-sbom.py");

function sanitizedEnv() {
  const env = { ...process.env, CI: "true" };
  delete env.TAURI_SIGNING_PRIVATE_KEY;
  delete env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD;
  delete env.GPG_PRIVATE_KEY;
  delete env.GPG_PASSPHRASE;
  delete env.GPG_AGENT_INFO;
  delete env.GPG_TTY;
  return env;
}

function runProcess(cmd, args, { label, env = sanitizedEnv(), input } = {}) {
  const res = spawnSync(cmd, args, {
    cwd: REPO_ROOT,
    env,
    input,
    encoding: "utf8",
    shell: false,
  });
  if (res.error) {
    throw new Error(`${label ?? cmd} failed to spawn: ${res.error.message}`);
  }
  if (res.status !== 0) {
    throw new Error(
      `${label ?? cmd} exited with status ${res.status}:\nstdout: ${res.stdout}\nstderr: ${res.stderr}`,
    );
  }
  return res;
}

function resolvePython3() {
  for (const candidate of process.platform === "win32" ? ["python3", "python"] : ["python3"]) {
    const res = spawnSync(candidate, ["--version"], { encoding: "utf8" });
    const out = `${res.stdout ?? ""}${res.stderr ?? ""}`.trim();
    if (res.status === 0 && /^Python 3\./.test(out)) {
      return candidate;
    }
  }
  throw new Error("Python 3 is required to generate the CycloneDX SBOM during dry run");
}

function generateDisposableGpgKey(baseDir) {
  // Detached GPG release signing is Linux-only (release.yml signs Linux targets on ubuntu-latest).
  if (process.platform !== "linux") {
    return null;
  }
  const gpgCheck = spawnSync("gpg", ["--version"], { encoding: "utf8" });
  if (gpgCheck.status !== 0) {
    return null;
  }

  const gnupgHome = path.join(baseDir, ".disposable-gnupg");
  fs.mkdirSync(gnupgHome, { mode: 0o700, recursive: true });
  fs.writeFileSync(path.join(gnupgHome, "gpg-agent.conf"), "allow-loopback-pinentry\n", {
    mode: 0o600,
  });

  const env = { ...sanitizedEnv(), GNUPGHOME: gnupgHome };
  const batch = [
    "%echo Generating disposable emergency-patch dry-run GPG key",
    "Key-Type: eddsa",
    "Key-Curve: ed25519",
    "Key-Usage: sign",
    "Name-Real: Nimble Emergency Dry Run",
    "Name-Email: dry-run@nimble.invalid",
    "Expire-Date: 1d",
    "%no-protection",
    "%commit",
    "",
  ].join("\n");

  runProcess("gpg", ["--batch", "--no-tty", "--pinentry-mode", "loopback", "--gen-key"], {
    label: "gpg --gen-key",
    env,
    input: batch,
  });

  const list = runProcess("gpg", ["--batch", "--no-tty", "--with-colons", "--fingerprint"], {
    label: "gpg --fingerprint",
    env,
  });
  const fingerprint = list.stdout
    .split(/\r?\n/)
    .find((line) => line.startsWith("fpr:"))
    ?.split(":")[9]
    ?.toUpperCase();
  if (!fingerprint || fingerprint.length !== 40) {
    throw new Error("Failed to extract 40-char disposable GPG fingerprint");
  }

  const pubPath = path.join(baseDir, "disposable-gpg.pub.asc");
  runProcess(
    "gpg",
    ["--batch", "--no-tty", "--armor", "--export", "--output", pubPath, fingerprint],
    { label: "gpg --export", env },
  );

  return {
    gnupgHome,
    fingerprint,
    pubPath,
    signFile(filePath) {
      runProcess(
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
        { label: `gpg detach-sign ${path.basename(filePath)}`, env },
      );
    },
    destroyPrivateKey() {
      spawnSync("gpgconf", ["--homedir", gnupgHome, "--kill", "all"], { env, encoding: "utf8" });
      fs.rmSync(gnupgHome, { recursive: true, force: true });
    },
  };
}

function writeEngineEvidenceFiles(artifactsDir, version, bindings) {
  for (const target of REQUIRED_MATRIX_TARGETS) {
    const osFamily = TARGET_OS_FAMILIES[target];
    const runtimeVersion =
      osFamily === "linux"
        ? "2.54.5"
        : osFamily === "windows"
          ? "146.0.3856.0"
          : "620.1.16.11.6";
    const evidence = {
      schema_version: 1,
      os_family: osFamily,
      app_version: version,
      target,
      runtime: {
        runtime_version: runtimeVersion,
      },
      cargo_lock_bindings: bindings,
    };
    fs.writeFileSync(
      path.join(artifactsDir, `engine-${target}.json`),
      `${JSON.stringify(evidence, null, 2)}\n`,
      "utf8",
    );
  }
}

function buildSignedSyntheticRelease({
  artifactsDir,
  version,
  repo,
  sequence,
  minSequence = 0,
  rollout = 100,
  paused = false,
  disabledExtensions,
  notes,
  nowSeconds,
  keyPath,
  pubPath,
  bindings,
  sbomText,
  gpgKey,
}) {
  const tag = `v${version}`;
  fs.mkdirSync(artifactsDir, { recursive: true });

  for (const filename of requiredDistributionFiles(tag)) {
    fs.writeFileSync(
      path.join(artifactsDir, filename),
      `nimble-emergency-dry-run:${tag}:${filename}\n`,
      "utf8",
    );
  }
  fs.writeFileSync(
    path.join(artifactsDir, `Nimble_${version}_x64_en-US.msi`),
    `nimble-emergency-dry-run-msi:${tag}\n`,
    "utf8",
  );

  const filesToMinisign = Array.from(
    new Set([
      ...REQUIRED_UPDATER_PLATFORMS.map((p) => p.filename),
      ...requiredVersionedArchives(tag),
    ]),
  );
  for (const filename of filesToMinisign) {
    runProcess(
      process.execPath,
      [
        TAURI_CLI_JS,
        "signer",
        "sign",
        "-f",
        keyPath,
        "-p",
        "",
        "--app-version",
        version,
        path.join(artifactsDir, filename),
      ],
      { label: `tauri signer sign ${tag}/${filename}` },
    );
  }

  writeEngineEvidenceFiles(artifactsDir, version, bindings);
  fs.writeFileSync(path.join(artifactsDir, "nimble.cdx.json"), sbomText, "utf8");

  const manifestPath = path.join(artifactsDir, "latest.json");
  const buildArgs = [
    RELEASE_SIGNING_JS,
    "build-manifest",
    "--artifacts-dir",
    artifactsDir,
    "--tag",
    tag,
    "--version",
    version,
    "--repo",
    repo,
    "--sequence",
    String(sequence),
    "--min-sequence",
    String(minSequence),
    "--ttl-days",
    "30",
    "--rollout",
    String(rollout),
    "--paused",
    String(paused),
    "--notes",
    notes,
    "--now",
    String(nowSeconds),
    "--pubkey-file",
    pubPath,
    "--out",
    manifestPath,
  ];
  if (disabledExtensions !== undefined) {
    if (Array.isArray(disabledExtensions) && disabledExtensions.length === 0) {
      buildArgs.push("--clear-disabled-extensions");
    } else {
      buildArgs.push(
        "--disabled-extensions",
        Array.isArray(disabledExtensions) ? disabledExtensions.join(",") : String(disabledExtensions),
      );
    }
  }
  runProcess(process.execPath, buildArgs, { label: `build-manifest ${tag}` });

  runProcess(
    process.execPath,
    [TAURI_CLI_JS, "signer", "sign", "-f", keyPath, "-p", "", "--app-version", version, manifestPath],
    { label: `tauri signer sign ${tag}/latest.json` },
  );

  generateChecksumsFile({ artifactsDir });

  if (gpgKey) {
    const linuxTargets = [
      "SHA256SUMS.txt",
      "Nimble-Linux-x64.deb",
      "Nimble-Linux-arm64.deb",
      "nimble-linux-x64",
      "nimble-linux-arm64",
      `nimble-${tag}-x86_64-unknown-linux-gnu.tar.gz`,
      `nimble-${tag}-aarch64-unknown-linux-gnu.tar.gz`,
    ];
    for (const name of linuxTargets) {
      gpgKey.signFile(path.join(artifactsDir, name));
    }
  }

  return { tag, manifestPath };
}

function assertThrows(fn, expectedPattern, label) {
  let threw = false;
  try {
    fn();
  } catch (err) {
    threw = true;
    const msg = err instanceof Error ? err.message : String(err);
    if (expectedPattern && !expectedPattern.test(msg)) {
      throw new Error(`${label} failed with unexpected error: ${msg}`);
    }
  }
  if (!threw) {
    throw new Error(`${label} unexpectedly succeeded instead of failing closed`);
  }
}

export function runEmergencyPatchDryRun({
  outDir,
  baseVersion = "1.0.9",
  patchVersion = "1.0.10",
  baseSequence = 20,
  repo = "ItzEvhyx/Nimble-browser",
  nowSeconds = 1800000000,
} = {}) {
  if (!fs.existsSync(TAURI_CLI_JS)) {
    throw new Error(`Locked Tauri CLI not found at ${TAURI_CLI_JS}; run npm ci --ignore-scripts first`);
  }

  const retainOutDir = Boolean(outDir);
  const workDir = retainOutDir
    ? path.resolve(outDir)
    : fs.mkdtempSync(path.join(os.tmpdir(), "nimble-emergency-dryrun-"));
  fs.mkdirSync(workDir, { recursive: true });

  const keyPath = path.join(workDir, ".disposable-minisign.key");
  const rawPubPath = `${keyPath}.pub`;
  const exportedPubPath = path.join(workDir, "disposable.pub");
  const baselineDir = path.join(workDir, "baseline");
  const containmentDir = path.join(workDir, "containment");
  const patchDir = path.join(workDir, "patch");
  const scratchDir = path.join(workDir, ".scratch");
  fs.mkdirSync(containmentDir, { recursive: true });
  fs.mkdirSync(scratchDir, { recursive: true });

  let gpgKey = null;

  try {
    // 1. Generate disposable Ed25519 minisign + GPG keys.
    runProcess(
      process.execPath,
      [TAURI_CLI_JS, "signer", "generate", "--ci", "-p", "", "-w", keyPath],
      { label: "tauri signer generate" },
    );
    const pubkeyBase64 = fs.readFileSync(rawPubPath, "utf8").trim();
    fs.writeFileSync(exportedPubPath, `${pubkeyBase64}\n`, "utf8");

    gpgKey = generateDisposableGpgKey(workDir);
    if (!gpgKey && process.platform === "linux") {
      throw new Error("gpg is required on Linux for emergency-patch dry-run detached signature verification");
    }

    const bindings = readCargoLockBindings(path.join(REPO_ROOT, "src-tauri", "Cargo.lock"));
    const python3 = resolvePython3();
    const sbomRes = runProcess(python3, ["-B", SBOM_SCRIPT_PY], { label: "release-sbom.py" });
    const sbomText = sbomRes.stdout;
    const sbomJson = JSON.parse(sbomText);
    if (sbomJson.bomFormat !== "CycloneDX" || !Array.isArray(sbomJson.components) || sbomJson.components.length === 0) {
      throw new Error("Generated CycloneDX SBOM is invalid or empty");
    }

    // 2. Stage 1: Build and verify signed baseline release (v1.0.9, seq=20).
    buildSignedSyntheticRelease({
      artifactsDir: baselineDir,
      version: baseVersion,
      repo,
      sequence: baseSequence,
      rollout: 100,
      paused: false,
      notes: `Baseline signed release v${baseVersion}`,
      nowSeconds,
      keyPath,
      pubPath: exportedPubPath,
      bindings,
      sbomText,
      gpgKey,
    });

    const baselineVerify = verifyReleaseArtifacts({
      artifactsDir: baselineDir,
      tag: `v${baseVersion}`,
      repo,
      pubkeyBase64,
      nowSeconds: nowSeconds + 30,
      requireChecksums: true,
      requireEngineEvidence: true,
      gpgPubkeyFile: gpgKey?.pubPath,
      gpgFingerprint: gpgKey?.fingerprint,
    });

    // 3. Stage 2: Immediate emergency containment (pause rollout + disable bettermarks, seq=21).
    const containmentSequence = baseSequence + 1;
    const containmentNow = nowSeconds + 300;
    const containmentManifestPath = path.join(containmentDir, "latest.json");
    runProcess(
      process.execPath,
      [
        RELEASE_SIGNING_JS,
        "update-manifest",
        "--manifest",
        path.join(baselineDir, "latest.json"),
        "--sequence",
        String(containmentSequence),
        "--paused",
        "true",
        "--rollout",
        "0",
        "--disabled-extensions",
        "bettermarks",
        "--ttl-days",
        "30",
        "--now",
        String(containmentNow),
        "--out",
        containmentManifestPath,
      ],
      { label: "update-manifest containment" },
    );
    runProcess(
      process.execPath,
      [
        TAURI_CLI_JS,
        "signer",
        "sign",
        "-f",
        keyPath,
        "-p",
        "",
        "--app-version",
        baseVersion,
        containmentManifestPath,
      ],
      { label: "tauri signer sign containment/latest.json" },
    );
    verifyMinisignFile({
      filePath: containmentManifestPath,
      sigPath: `${containmentManifestPath}.sig`,
      pubkeyBase64,
      expectedAppVersion: baseVersion,
    });
    const containmentManifest = JSON.parse(fs.readFileSync(containmentManifestPath, "utf8"));
    if (
      containmentManifest.sequence !== containmentSequence ||
      containmentManifest.paused !== true ||
      containmentManifest.rollout !== 0 ||
      JSON.stringify(containmentManifest.disabledExtensions) !== JSON.stringify(["bettermarks"])
    ) {
      throw new Error(`Containment manifest mismatch: ${JSON.stringify(containmentManifest)}`);
    }

    // Verify renewal without --disabled-extensions preserves existing kill-switch.
    const preservedPath = path.join(scratchDir, "preserved-renewal.json");
    const preserved = updateManifestPolicy({
      manifestPath: containmentManifestPath,
      sequence: containmentSequence + 1,
      ttlDays: 30,
      nowSeconds: containmentNow + 60,
      outPath: preservedPath,
    });
    if (JSON.stringify(preserved.manifest.disabledExtensions) !== JSON.stringify(["bettermarks"])) {
      throw new Error("updateManifestPolicy failed to preserve existing disabledExtensions");
    }

    // 4. Stage 3: Emergency patch release (v1.0.10) with simulated lower github.run_number
    //    protected by NIMBLE_MIN_SEQUENCE = containmentSequence (21) -> effective sequence 22,
    //    resuming rollout=100, paused=false, and clearing disabledExtensions=[].
    const simulatedLowerRunNumber = baseSequence - 1;
    const expectedPatchSequence = containmentSequence + 1;
    const patchNow = nowSeconds + 3600;
    buildSignedSyntheticRelease({
      artifactsDir: patchDir,
      version: patchVersion,
      repo,
      sequence: simulatedLowerRunNumber,
      minSequence: containmentSequence,
      rollout: 100,
      paused: false,
      disabledExtensions: [],
      notes: `Emergency security patch v${patchVersion}`,
      nowSeconds: patchNow,
      keyPath,
      pubPath: exportedPubPath,
      bindings,
      sbomText,
      gpgKey,
    });

    const patchVerify = verifyReleaseArtifacts({
      artifactsDir: patchDir,
      tag: `v${patchVersion}`,
      repo,
      pubkeyBase64,
      nowSeconds: patchNow + 30,
      requireChecksums: true,
      requireEngineEvidence: true,
      gpgPubkeyFile: gpgKey?.pubPath,
      gpgFingerprint: gpgKey?.fingerprint,
    });
    if (
      patchVerify.sequence !== expectedPatchSequence ||
      patchVerify.paused !== false ||
      patchVerify.rollout !== 100 ||
      JSON.stringify(patchVerify.disabledExtensions) !== JSON.stringify([])
    ) {
      throw new Error(`Patch verification mismatch: ${JSON.stringify(patchVerify)}`);
    }

    // Confirm SBOM is covered inside SHA256SUMS.txt.
    const sumsText = fs.readFileSync(path.join(patchDir, "SHA256SUMS.txt"), "utf8");
    if (!sumsText.includes("  nimble.cdx.json\n")) {
      throw new Error("SHA256SUMS.txt is missing nimble.cdx.json coverage");
    }

    // 5. Stage 4: Negative tamper & rollback fail-closed checks.
    const tamperSbomDir = path.join(scratchDir, "tamper-sbom");
    fs.cpSync(patchDir, tamperSbomDir, { recursive: true });
    fs.appendFileSync(path.join(tamperSbomDir, "nimble.cdx.json"), "\n");
    assertThrows(
      () =>
        verifyReleaseArtifacts({
          artifactsDir: tamperSbomDir,
          tag: `v${patchVersion}`,
          repo,
          pubkeyBase64,
          nowSeconds: patchNow + 30,
          requireChecksums: true,
          requireEngineEvidence: true,
        }),
      /SHA-256 mismatch for nimble\.cdx\.json/i,
      "Tampered SBOM check",
    );

    const tamperPayloadDir = path.join(scratchDir, "tamper-payload");
    fs.cpSync(patchDir, tamperPayloadDir, { recursive: true });
    fs.appendFileSync(path.join(tamperPayloadDir, "nimble-linux-x64"), "tampered\n");
    assertThrows(
      () =>
        verifyReleaseArtifacts({
          artifactsDir: tamperPayloadDir,
          tag: `v${patchVersion}`,
          repo,
          pubkeyBase64,
          nowSeconds: patchNow + 30,
          requireChecksums: false,
          requireEngineEvidence: true,
        }),
      /signature verification failed/i,
      "Tampered payload check",
    );

    assertThrows(
      () => parseDisabledExtensions(["../evil/ext"]),
      /invalid extension id/i,
      "Invalid disabledExtensions ID check",
    );

    assertThrows(
      () =>
        updateManifestPolicy({
          manifestPath: containmentManifestPath,
          sequence: containmentSequence,
          nowSeconds: containmentNow + 60,
          outPath: path.join(scratchDir, "regressed.json"),
        }),
      /strictly greater/i,
      "Sequence regression check",
    );

    const summary = {
      ok: true,
      baseVersion,
      patchVersion,
      baselineSequence: baselineVerify.sequence,
      containmentSequence,
      containmentDisabledExtensions: containmentManifest.disabledExtensions,
      patchSimulatedRunNumber: simulatedLowerRunNumber,
      patchMinSequenceFloor: containmentSequence,
      patchEffectiveSequence: patchVerify.sequence,
      patchDisabledExtensions: patchVerify.disabledExtensions,
      sbomComponentCount: sbomJson.components.length,
      gpgVerifiedCount: patchVerify.gpgVerifiedCount,
      tamperChecksPassed: [
        "sbom_sha256_mismatch_rejected",
        "payload_minisign_tamper_rejected",
        "invalid_disabled_extension_id_rejected",
        "sequence_regression_rejected",
      ],
      outDir: retainOutDir ? workDir : null,
    };

    if (retainOutDir) {
      fs.writeFileSync(
        path.join(workDir, "summary.json"),
        `${JSON.stringify(summary, null, 2)}\n`,
        "utf8",
      );
    }

    return summary;
  } finally {
    // Always destroy disposable private keys and scratch copies immediately.
    fs.rmSync(keyPath, { force: true });
    fs.rmSync(rawPubPath, { force: true });
    fs.rmSync(scratchDir, { recursive: true, force: true });
    if (gpgKey) {
      gpgKey.destroyPrivateKey();
    }
    if (!retainOutDir) {
      fs.rmSync(workDir, { recursive: true, force: true });
    }
  }
}

function parseCliArgs(argv) {
  const flags = {};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (!arg.startsWith("--")) {
      throw new Error(`Unexpected argument: ${arg}`);
    }
    const eq = arg.indexOf("=");
    if (eq > 2) {
      flags[arg.slice(2, eq)] = arg.slice(eq + 1);
    } else {
      const key = arg.slice(2);
      const next = argv[i + 1];
      if (next === undefined || next.startsWith("--")) {
        flags[key] = true;
      } else {
        flags[key] = next;
        i += 1;
      }
    }
  }
  return flags;
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  try {
    const flags = parseCliArgs(process.argv.slice(2));
    const summary = runEmergencyPatchDryRun({
      outDir: flags["out-dir"] ? String(flags["out-dir"]) : undefined,
      baseVersion: flags["base-version"] ? String(flags["base-version"]) : undefined,
      patchVersion: flags["patch-version"] ? String(flags["patch-version"]) : undefined,
      baseSequence: flags["base-sequence"] ? Number(flags["base-sequence"]) : undefined,
      nowSeconds: flags.now ? Number(flags.now) : undefined,
    });
    console.log(JSON.stringify(summary, null, 2));
    process.exit(0);
  } catch (err) {
    console.error(`ERROR: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  }
}
