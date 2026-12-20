#!/usr/bin/env node
/**
 * Generates an isolated, disposable publisher-to-updater integration fixture
 * using the locked Tauri CLI and scripts/release-signing.mjs.
 *
 * Uses only a freshly generated disposable signing key (deleted before exit),
 * harmless placeholder payloads, and no network or production credentials.
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { REQUIRED_UPDATER_PLATFORMS } from "../../scripts/release-signing.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const TAURI_CLI_JS = path.join(REPO_ROOT, "node_modules", "@tauri-apps", "cli", "tauri.js");
const RELEASE_SIGNING_JS = path.join(REPO_ROOT, "scripts", "release-signing.mjs");

function parseArgs(argv) {
  const flags = {};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (!arg.startsWith("--")) {
      throw new Error(`Unexpected positional argument: ${arg}`);
    }
    const eqIdx = arg.indexOf("=");
    if (eqIdx > 2) {
      flags[arg.slice(2, eqIdx)] = arg.slice(eqIdx + 1);
    } else {
      const key = arg.slice(2);
      const next = argv[i + 1];
      if (next === undefined || next.startsWith("--")) {
        throw new Error(`Missing value for --${key}`);
      }
      flags[key] = next;
      i += 1;
    }
  }
  return flags;
}

function sanitizedEnv() {
  const env = { ...process.env, CI: "true" };
  delete env.TAURI_SIGNING_PRIVATE_KEY;
  delete env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD;
  return env;
}

function runNodeScript(scriptPath, args, label) {
  const res = spawnSync(process.execPath, [scriptPath, ...args], {
    cwd: REPO_ROOT,
    env: sanitizedEnv(),
    encoding: "utf8",
  });
  if (res.error) {
    throw new Error(`${label} failed to spawn: ${res.error.message}`);
  }
  if (res.status !== 0) {
    throw new Error(
      `${label} exited with status ${res.status}:\nstdout: ${res.stdout}\nstderr: ${res.stderr}`,
    );
  }
  return res;
}

function main() {
  const flags = parseArgs(process.argv.slice(2));
  if (!flags["out-dir"]) {
    throw new Error("Required flag --out-dir was not provided");
  }
  if (!fs.existsSync(TAURI_CLI_JS)) {
    throw new Error(`Locked @tauri-apps/cli entrypoint not found at ${TAURI_CLI_JS}; run npm ci first`);
  }

  const outDir = path.resolve(flags["out-dir"]);
  const version = String(flags.version ?? "1.2.0").trim();
  const nextVersion = String(flags["next-version"] ?? "1.2.1").trim();
  const tag = `v${version}`;
  const nextTag = `v${nextVersion}`;
  const repo = String(flags.repo ?? "ItzEvhyx/Nimble-browser").trim();
  const sequence = String(flags.sequence ?? "10").trim();
  const pausedSequence = String(flags["paused-sequence"] ?? "11").trim();
  const resumedSequence = String(flags["resumed-sequence"] ?? "12").trim();
  const renewedSequence = String(flags["renewed-sequence"] ?? "13").trim();
  const nowNum = Number(flags.now ?? "1800000000");
  const now = String(nowNum);
  const pausedNow = String(nowNum + 60);
  const resumedNow = String(nowNum + 120);
  const renewedNow = String(nowNum + 25 * 86400);
  const nextReleaseNow = String(nowNum + 31 * 86400);

  const artifactsDir = path.join(outDir, "artifacts");
  const pausedDir = path.join(outDir, "paused");
  const resumedDir = path.join(outDir, "resumed");
  const renewedDir = path.join(outDir, "renewed");
  const nextReleaseDir = path.join(outDir, "next-release");
  fs.mkdirSync(artifactsDir, { recursive: true });
  fs.mkdirSync(pausedDir, { recursive: true });
  fs.mkdirSync(resumedDir, { recursive: true });
  fs.mkdirSync(renewedDir, { recursive: true });
  fs.mkdirSync(nextReleaseDir, { recursive: true });

  const keyPath = path.join(outDir, "disposable-test.key");
  const pubPath = `${keyPath}.pub`;
  const initialManifestPath = path.join(artifactsDir, "latest.json");
  const pausedManifestPath = path.join(pausedDir, "latest.json");
  const resumedManifestPath = path.join(resumedDir, "latest.json");
  const renewedManifestPath = path.join(renewedDir, "latest.json");
  const nextReleaseManifestPath = path.join(nextReleaseDir, "latest.json");

  try {
    // 1. Generate a disposable minisign keypair using the locked Tauri CLI.
    runNodeScript(
      TAURI_CLI_JS,
      ["signer", "generate", "--ci", "-p", "", "-w", keyPath],
      "tauri signer generate",
    );

    // 2. Create harmless placeholder payloads for all required updater targets
    //    and sign each unique file with --app-version.
    const uniqueFilenames = Array.from(new Set(REQUIRED_UPDATER_PLATFORMS.map((p) => p.filename)));
    for (const filename of uniqueFilenames) {
      const filePath = path.join(artifactsDir, filename);
      fs.writeFileSync(filePath, `harmless-updater-fixture:${filename}:${tag}\n`, "utf8");
      runNodeScript(
        TAURI_CLI_JS,
        ["signer", "sign", "-f", keyPath, "-p", "", "--app-version", version, filePath],
        `tauri signer sign ${filename}`,
      );
    }

    // 3. Build initial latest.json through scripts/release-signing.mjs build-manifest
    //    (which runs buildUpdaterManifest and validates every target signature).
    runNodeScript(
      RELEASE_SIGNING_JS,
      [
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
        sequence,
        "--ttl-days",
        "30",
        "--rollout",
        "100",
        "--paused",
        "false",
        "--now",
        now,
        "--pubkey-file",
        pubPath,
        "--out",
        initialManifestPath,
      ],
      "release-signing build-manifest",
    );

    // 4. Sign exact final bytes of latest.json with --app-version.
    runNodeScript(
      TAURI_CLI_JS,
      ["signer", "sign", "-f", keyPath, "-p", "", "--app-version", version, initialManifestPath],
      "tauri signer sign latest.json",
    );

    // 5. Build a higher-sequence paused policy manifest through update-manifest
    //    (which runs updateManifestPolicy) and sign it with --app-version.
    runNodeScript(
      RELEASE_SIGNING_JS,
      [
        "update-manifest",
        "--manifest",
        initialManifestPath,
        "--sequence",
        pausedSequence,
        "--paused",
        "true",
        "--rollout",
        "0",
        "--ttl-days",
        "30",
        "--now",
        pausedNow,
        "--out",
        pausedManifestPath,
      ],
      "release-signing update-manifest",
    );

    runNodeScript(
      TAURI_CLI_JS,
      ["signer", "sign", "-f", keyPath, "-p", "", "--app-version", version, pausedManifestPath],
      "tauri signer sign paused/latest.json",
    );

    // 6. Build a higher-sequence resumed policy manifest (paused=false, rollout=100)
    //    and sign it with --app-version.
    runNodeScript(
      RELEASE_SIGNING_JS,
      [
        "update-manifest",
        "--manifest",
        pausedManifestPath,
        "--sequence",
        resumedSequence,
        "--paused",
        "false",
        "--rollout",
        "100",
        "--ttl-days",
        "30",
        "--now",
        resumedNow,
        "--out",
        resumedManifestPath,
      ],
      "release-signing update-manifest (resumed)",
    );

    runNodeScript(
      TAURI_CLI_JS,
      ["signer", "sign", "-f", keyPath, "-p", "", "--app-version", version, resumedManifestPath],
      "tauri signer sign resumed/latest.json",
    );

    // 7. Build a renewed policy manifest issued 25 days later (before 30-day expiry)
    //    with a strictly higher sequence and extended 30-day TTL.
    runNodeScript(
      RELEASE_SIGNING_JS,
      [
        "update-manifest",
        "--manifest",
        resumedManifestPath,
        "--sequence",
        renewedSequence,
        "--paused",
        "false",
        "--rollout",
        "100",
        "--ttl-days",
        "30",
        "--now",
        renewedNow,
        "--out",
        renewedManifestPath,
      ],
      "release-signing update-manifest (renewed)",
    );

    runNodeScript(
      TAURI_CLI_JS,
      ["signer", "sign", "-f", keyPath, "-p", "", "--app-version", version, renewedManifestPath],
      "tauri signer sign renewed/latest.json",
    );

    // 8. Build the next automated release (nextVersion) with a simulated github.run_number
    //    lower than renewedSequence, proving --min-sequence enforces strict sequence continuity.
    for (const filename of uniqueFilenames) {
      const filePath = path.join(nextReleaseDir, filename);
      fs.writeFileSync(filePath, `harmless-updater-fixture:${filename}:${nextTag}\n`, "utf8");
      runNodeScript(
        TAURI_CLI_JS,
        ["signer", "sign", "-f", keyPath, "-p", "", "--app-version", nextVersion, filePath],
        `tauri signer sign next-release/${filename}`,
      );
    }

    runNodeScript(
      RELEASE_SIGNING_JS,
      [
        "build-manifest",
        "--artifacts-dir",
        nextReleaseDir,
        "--tag",
        nextTag,
        "--version",
        nextVersion,
        "--repo",
        repo,
        "--sequence",
        resumedSequence,
        "--min-sequence",
        renewedSequence,
        "--ttl-days",
        "30",
        "--rollout",
        "100",
        "--paused",
        "false",
        "--now",
        nextReleaseNow,
        "--pubkey-file",
        pubPath,
        "--out",
        nextReleaseManifestPath,
      ],
      "release-signing build-manifest (next release with min-sequence floor)",
    );

    runNodeScript(
      TAURI_CLI_JS,
      [
        "signer",
        "sign",
        "-f",
        keyPath,
        "-p",
        "",
        "--app-version",
        nextVersion,
        nextReleaseManifestPath,
      ],
      "tauri signer sign next-release/latest.json",
    );
  } finally {
    // Discard disposable private key immediately; consumers only see the public key.
    fs.rmSync(keyPath, { force: true });
  }
}

try {
  main();
} catch (err) {
  console.error(`ERROR: ${err instanceof Error ? err.message : String(err)}`);
  process.exit(1);
}
