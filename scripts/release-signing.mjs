#!/usr/bin/env node
/**
 * Release signing, manifest generation, and fail-closed verification helpers
 * for Nimble Browser (Phase 1.2 publisher & Phase 1.3 code signing).
 *
 * All verification operations are read-only with respect to signing secrets:
 * they authenticate signatures using ONLY public keys (the embedded Tauri
 * updater public key in src-tauri/tauri.conf.json and the release GPG public
 * key), never reading private key material.
 */

import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

export const DEFAULT_MANIFEST_TTL_DAYS = 30;
export const MAX_MANIFEST_TTL_DAYS = 90;

export const REQUIRED_UPDATER_PLATFORMS = [
  { key: "windows-x86_64", filename: "Nimble-Setup-x64.exe" },
  { key: "windows-x86_64-nsis", filename: "Nimble-Setup-x64.exe" },
  { key: "darwin-aarch64", filename: "Nimble-macOS-AppleSilicon.app.tar.gz" },
  { key: "darwin-x86_64", filename: "Nimble-macOS-Intel.app.tar.gz" },
  { key: "linux-x86_64", filename: "nimble-linux-x64" },
  { key: "linux-aarch64", filename: "nimble-linux-arm64" },
  { key: "linux-x86_64-deb", filename: "Nimble-Linux-x64.deb" },
  { key: "linux-aarch64-deb", filename: "Nimble-Linux-arm64.deb" },
];

export const TARGET_OS_FAMILIES = {
  "x86_64-unknown-linux-gnu": "linux",
  "aarch64-unknown-linux-gnu": "linux",
  "aarch64-apple-darwin": "macos",
  "x86_64-apple-darwin": "macos",
  "universal-apple-darwin": "macos",
  "x86_64-pc-windows-msvc": "windows",
};

export const REQUIRED_MATRIX_TARGETS = Object.keys(TARGET_OS_FAMILIES);

export const TRACKED_CARGO_LOCK_BINDINGS = [
  "tauri",
  "tauri-runtime",
  "tauri-runtime-wry",
  "tauri-plugin-updater",
  "wry",
  "tao",
  "webkit2gtk",
  "webkit2gtk-sys",
  "javascriptcore-rs",
  "javascriptcore-rs-sys",
  "soup3",
  "soup3-sys",
  "gtk",
  "webview2-com",
  "webview2-com-sys",
  "objc2-web-kit",
];

const ED25519_SPKI_PREFIX = Buffer.from("302a300506032b6570032100", "hex");
const SEMVER_TAG_RE = /^v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?)$/;
const REPO_RE = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;
const SHA256_LINE_RE = /^([0-9a-f]{64})  ([^\r\n]+)$/;
const EXTENSION_ID_RE = /^[a-z0-9_-]{1,64}$/;
export const MAX_DISABLED_EXTENSIONS = 64;

export function parseDisabledExtensions(value, { allowString = true } = {}) {
  let rawItems;
  if (Array.isArray(value)) {
    rawItems = value;
  } else if (allowString && typeof value === "string") {
    const trimmed = value.trim();
    if (trimmed === "" || trimmed.toLowerCase() === "none") {
      return [];
    }
    rawItems = trimmed.split(",");
  } else {
    throw new Error(`disabledExtensions must be an array of extension IDs, got: ${JSON.stringify(value)}`);
  }

  if (rawItems.length > MAX_DISABLED_EXTENSIONS) {
    throw new Error(`disabledExtensions exceeds maximum length of ${MAX_DISABLED_EXTENSIONS}`);
  }

  const out = [];
  for (const entry of rawItems) {
    if (typeof entry !== "string") {
      throw new Error(`disabledExtensions contains non-string entry: ${JSON.stringify(entry)}`);
    }
    const normalized = entry.trim().toLowerCase();
    if (!EXTENSION_ID_RE.test(normalized)) {
      throw new Error(`disabledExtensions contains invalid extension id '${entry}'`);
    }
    if (!out.includes(normalized)) {
      out.push(normalized);
    }
  }
  return out;
}

export function parseStrictPositiveInt(value, label) {
  const str = String(value ?? "").trim();
  if (!/^[1-9]\d*$/.test(str)) {
    throw new Error(`${label} must be a positive integer, got: ${JSON.stringify(value)}`);
  }
  const num = Number(str);
  if (!Number.isSafeInteger(num) || num < 1) {
    throw new Error(`${label} must be a safe positive integer, got: ${JSON.stringify(value)}`);
  }
  return num;
}

export function parseRollout(value) {
  const str = String(value ?? "").trim();
  if (!/^(?:0|[1-9]\d*)$/.test(str)) {
    throw new Error(`rollout must be an integer in 0..100, got: ${JSON.stringify(value)}`);
  }
  const num = Number(str);
  if (!Number.isSafeInteger(num) || num < 0 || num > 100) {
    throw new Error(`rollout must be an integer in 0..100, got: ${JSON.stringify(value)}`);
  }
  return num;
}

export function parseBooleanFlag(value, label) {
  if (typeof value === "boolean") return value;
  const normalized = String(value ?? "").trim().toLowerCase();
  if (normalized === "true") return true;
  if (normalized === "false") return false;
  throw new Error(`${label} must be boolean true or false, got: ${JSON.stringify(value)}`);
}

export function parseCargoPackageVersion(cargoTomlText) {
  let inPackage = false;
  for (const rawLine of cargoTomlText.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    if (line.startsWith("[")) {
      inPackage = /^\[package\]$/i.test(line);
      continue;
    }
    if (inPackage) {
      const m = /^version\s*=\s*"([^"]+)"/.exec(line);
      if (m) return m[1];
    }
  }
  throw new Error("Could not find [package].version in src-tauri/Cargo.toml");
}

export function verifyTagMatchesRepoVersion({ tag, rootDir = process.cwd() }) {
  const trimmedTag = String(tag ?? "").trim();
  const tagMatch = SEMVER_TAG_RE.exec(trimmedTag);
  if (!tagMatch) {
    throw new Error(`Release tag must match vX.Y.Z semver format, got: ${JSON.stringify(tag)}`);
  }
  const tagVersion = tagMatch[1];

  const resolvedRoot = path.resolve(rootDir);
  const tauriConfPath = path.join(resolvedRoot, "src-tauri", "tauri.conf.json");
  const cargoTomlPath = path.join(resolvedRoot, "src-tauri", "Cargo.toml");
  const packageJsonPath = path.join(resolvedRoot, "package.json");

  const tauriConf = JSON.parse(fs.readFileSync(tauriConfPath, "utf8"));
  const cargoVersion = parseCargoPackageVersion(fs.readFileSync(cargoTomlPath, "utf8"));
  const packageJson = JSON.parse(fs.readFileSync(packageJsonPath, "utf8"));

  const tauriVersion = String(tauriConf.version ?? "").trim();
  const packageVersion = String(packageJson.version ?? "").trim();

  const mismatches = [];
  if (tauriVersion !== tagVersion) {
    mismatches.push(`src-tauri/tauri.conf.json (${tauriVersion})`);
  }
  if (cargoVersion !== tagVersion) {
    mismatches.push(`src-tauri/Cargo.toml (${cargoVersion})`);
  }
  if (packageVersion !== tagVersion) {
    mismatches.push(`package.json (${packageVersion})`);
  }

  if (mismatches.length > 0) {
    throw new Error(
      `Release tag ${trimmedTag} (version ${tagVersion}) does not match repo manifests: ${mismatches.join(", ")}`,
    );
  }

  return {
    tag: trimmedTag,
    version: tagVersion,
    prerelease: tagVersion.includes("-"),
  };
}

export function loadTauriUpdaterPubkey(tauriConfigPath) {
  const cfg = JSON.parse(fs.readFileSync(tauriConfigPath, "utf8"));
  const pubkey = cfg?.plugins?.updater?.pubkey;
  if (typeof pubkey !== "string" || pubkey.trim().length === 0) {
    throw new Error(`Missing plugins.updater.pubkey in ${tauriConfigPath}`);
  }
  return pubkey.trim();
}

export function parseMinisignPublicKey(pubkeyInput) {
  const trimmed = String(pubkeyInput ?? "").trim();
  if (!trimmed) {
    throw new Error("Minisign public key is empty");
  }

  // Tauri stores the 2-line minisign public key base64-encoded.
  const text = trimmed.startsWith("untrusted comment:")
    ? trimmed
    : Buffer.from(trimmed, "base64").toString("utf8");

  const lines = text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean);

  if (lines.length !== 2 || !lines[0].startsWith("untrusted comment:")) {
    throw new Error("Invalid minisign public key format");
  }

  const raw = Buffer.from(lines[1], "base64");
  if (raw.length !== 42) {
    throw new Error(`Invalid minisign public key payload length: expected 42, got ${raw.length}`);
  }

  const sigAlg = raw.subarray(0, 2).toString("ascii");
  if (sigAlg !== "Ed") {
    throw new Error(`Unsupported minisign public key algorithm: ${sigAlg}`);
  }

  const keyId = raw.subarray(2, 10);
  const rawEd25519 = raw.subarray(10, 42);
  const spki = Buffer.concat([ED25519_SPKI_PREFIX, rawEd25519]);
  const keyObject = crypto.createPublicKey({ key: spki, format: "der", type: "spki" });

  return {
    keyId,
    keyIdHex: keyId.toString("hex"),
    keyObject,
    rawEd25519,
  };
}

export function parseTauriSignature(signatureBase64) {
  const trimmed = String(signatureBase64 ?? "").trim();
  if (!trimmed) {
    throw new Error("Signature content is empty");
  }
  if (!/^[A-Za-z0-9+/=\s]+$/.test(trimmed)) {
    throw new Error("Tauri .sig must be base64-encoded minisign data");
  }

  const decoded = Buffer.from(trimmed, "base64").toString("utf8");
  const lines = decoded
    .split(/\r?\n/)
    .map((l) => l.replace(/\r$/, ""))
    .filter((l) => l.length > 0);

  if (lines.length !== 4) {
    throw new Error(`Invalid minisign signature: expected 4 lines, got ${lines.length}`);
  }
  if (!lines[0].startsWith("untrusted comment:")) {
    throw new Error("Invalid minisign signature: missing untrusted comment header");
  }
  if (!lines[2].startsWith("trusted comment: ")) {
    throw new Error("Invalid minisign signature: missing trusted comment header");
  }

  const sigPayload = Buffer.from(lines[1], "base64");
  if (sigPayload.length !== 74) {
    throw new Error(`Invalid minisign signature payload length: expected 74, got ${sigPayload.length}`);
  }

  const sigAlg = sigPayload.subarray(0, 2).toString("ascii");
  if (sigAlg !== "ED" && sigAlg !== "Ed") {
    throw new Error(`Unsupported minisign signature algorithm: ${sigAlg}`);
  }

  const keyId = sigPayload.subarray(2, 10);
  const signature = sigPayload.subarray(10, 74);
  const trustedComment = lines[2].slice("trusted comment: ".length);
  const globalSignature = Buffer.from(lines[3], "base64");
  if (globalSignature.length !== 64) {
    throw new Error(
      `Invalid minisign global signature length: expected 64, got ${globalSignature.length}`,
    );
  }

  const fields = new Map();
  for (const part of trustedComment.split("\t")) {
    const colonIdx = part.indexOf(":");
    if (colonIdx <= 0) continue;
    const k = part.slice(0, colonIdx);
    const v = part.slice(colonIdx + 1);
    if (fields.has(k)) {
      throw new Error(`Duplicate field '${k}' in minisign trusted comment`);
    }
    fields.set(k, v);
  }

  return {
    sigAlg,
    keyId,
    keyIdHex: keyId.toString("hex"),
    signature,
    trustedComment,
    globalSignature,
    fields,
  };
}

export function verifyMinisignBytes({ dataBytes, signatureBase64, pubkeyBase64, expectedAppVersion }) {
  const pub = parseMinisignPublicKey(pubkeyBase64);
  const sig = parseTauriSignature(signatureBase64);

  if (!pub.keyId.equals(sig.keyId)) {
    throw new Error(
      `Signature key ID mismatch: signature uses ${sig.keyIdHex}, expected production key ${pub.keyIdHex}`,
    );
  }

  const payloadToVerify =
    sig.sigAlg === "ED"
      ? crypto.createHash("blake2b512").update(dataBytes).digest()
      : dataBytes;

  const payloadOk = crypto.verify(null, payloadToVerify, pub.keyObject, sig.signature);
  if (!payloadOk) {
    throw new Error("Minisign payload Ed25519 signature verification failed");
  }

  const globalInput = Buffer.concat([sig.signature, Buffer.from(sig.trustedComment, "utf8")]);
  const globalOk = crypto.verify(null, globalInput, pub.keyObject, sig.globalSignature);
  if (!globalOk) {
    throw new Error("Minisign trusted comment global signature verification failed");
  }

  if (expectedAppVersion !== undefined && expectedAppVersion !== null) {
    const signedVersion = sig.fields.get("version");
    if (!signedVersion) {
      throw new Error(
        `Signature trusted comment is missing required 'version:${expectedAppVersion}' binding (sign with --app-version)`,
      );
    }
    if (signedVersion !== expectedAppVersion) {
      throw new Error(
        `Signature app version mismatch: signed for '${signedVersion}', expected '${expectedAppVersion}'`,
      );
    }
  }

  return {
    keyIdHex: sig.keyIdHex,
    sigAlg: sig.sigAlg,
    trustedComment: sig.trustedComment,
    signedVersion: sig.fields.get("version") ?? null,
    signedFile: sig.fields.get("file") ?? null,
  };
}

export function verifyMinisignFile({ filePath, sigPath, pubkeyBase64, expectedAppVersion }) {
  if (!fs.existsSync(filePath) || !fs.statSync(filePath).isFile()) {
    throw new Error(`Signed payload file does not exist: ${filePath}`);
  }
  const actualSigPath = sigPath ?? `${filePath}.sig`;
  if (!fs.existsSync(actualSigPath) || !fs.statSync(actualSigPath).isFile()) {
    throw new Error(`Signature file does not exist: ${actualSigPath}`);
  }
  const dataBytes = fs.readFileSync(filePath);
  if (dataBytes.length === 0) {
    throw new Error(`Signed payload file is empty: ${filePath}`);
  }
  const signatureBase64 = fs.readFileSync(actualSigPath, "utf8").trim();
  return verifyMinisignBytes({
    dataBytes,
    signatureBase64,
    pubkeyBase64,
    expectedAppVersion,
  });
}

export function computeSha256File(filePath) {
  const hash = crypto.createHash("sha256");
  hash.update(fs.readFileSync(filePath));
  return hash.digest("hex");
}

export function parseNonNegativeInt(value, label) {
  const str = String(value ?? "").trim();
  if (!/^(?:0|[1-9]\d*)$/.test(str)) {
    throw new Error(`${label} must be a non-negative integer, got: ${JSON.stringify(value)}`);
  }
  const num = Number(str);
  if (!Number.isSafeInteger(num) || num < 0) {
    throw new Error(`${label} must be a safe non-negative integer, got: ${JSON.stringify(value)}`);
  }
  return num;
}

export function readCargoLockBindings(cargoLockPath) {
  if (!fs.existsSync(cargoLockPath) || !fs.statSync(cargoLockPath).isFile()) {
    throw new Error(`Cargo.lock does not exist: ${cargoLockPath}`);
  }
  const text = fs.readFileSync(cargoLockPath, "utf8");
  const wanted = new Set(TRACKED_CARGO_LOCK_BINDINGS);
  const found = {};
  for (const block of text.split("[[package]]").slice(1)) {
    const nameMatch = /^name\s*=\s*"([^"]+)"/m.exec(block);
    const versionMatch = /^version\s*=\s*"([^"]+)"/m.exec(block);
    if (nameMatch && versionMatch && wanted.has(nameMatch[1])) {
      found[nameMatch[1]] = versionMatch[1];
    }
  }
  const result = {};
  for (const crateName of TRACKED_CARGO_LOCK_BINDINGS) {
    if (!found[crateName]) {
      throw new Error(`Missing tracked binding '${crateName}' in ${cargoLockPath}`);
    }
    result[crateName] = found[crateName];
  }
  return result;
}

export function validateEngineEvidence({ evidence, target, expectedVersion, expectedBindings = null }) {
  const expectedOs = TARGET_OS_FAMILIES[target];
  if (!expectedOs) {
    throw new Error(`Unknown release target for engine evidence: ${target}`);
  }
  const label = `engine-${target}.json`;
  if (!evidence || typeof evidence !== "object" || Array.isArray(evidence)) {
    throw new Error(`Engine evidence artifact ${label} must be a JSON object`);
  }
  if (evidence.schema_version !== 1) {
    throw new Error(
      `Engine evidence ${label} has unsupported schema_version: ${JSON.stringify(evidence.schema_version)}`,
    );
  }
  if (evidence.os_family !== expectedOs) {
    throw new Error(
      `Engine evidence ${label} os_family mismatch: got '${evidence.os_family}', expected '${expectedOs}'`,
    );
  }
  if (evidence.app_version !== expectedVersion) {
    throw new Error(
      `Engine evidence ${label} app_version mismatch: got '${evidence.app_version}', expected '${expectedVersion}'`,
    );
  }
  if (!evidence.runtime || typeof evidence.runtime !== "object" || Array.isArray(evidence.runtime)) {
    throw new Error(`Engine evidence ${label} is missing runtime object`);
  }
  const runtimeVer = evidence.runtime.runtime_version;
  if (typeof runtimeVer !== "string" || runtimeVer.trim().length === 0) {
    throw new Error(`Engine evidence ${label} has missing or empty runtime.runtime_version`);
  }
  const bindings = evidence.cargo_lock_bindings;
  if (!bindings || typeof bindings !== "object" || Array.isArray(bindings)) {
    throw new Error(`Engine evidence ${label} is missing cargo_lock_bindings object`);
  }
  for (const crateName of TRACKED_CARGO_LOCK_BINDINGS) {
    const val = bindings[crateName];
    if (typeof val !== "string" || val.trim().length === 0) {
      throw new Error(`Engine evidence ${label} is missing locked binding '${crateName}'`);
    }
    if (expectedBindings && val !== expectedBindings[crateName]) {
      throw new Error(
        `Engine evidence ${label} binding '${crateName}' mismatch: got '${val}', expected Cargo.lock '${expectedBindings[crateName]}'`,
      );
    }
  }
  return { target, os_family: expectedOs, runtime_version: runtimeVer.trim() };
}

export function requiredVersionedArchives(tag) {
  return [
    `nimble-${tag}-x86_64-unknown-linux-gnu.tar.gz`,
    `nimble-${tag}-aarch64-unknown-linux-gnu.tar.gz`,
    `nimble-${tag}-aarch64-apple-darwin.tar.gz`,
    `nimble-${tag}-x86_64-apple-darwin.tar.gz`,
    `nimble-${tag}-x86_64-pc-windows-msvc.zip`,
  ];
}

export function requiredDistributionFiles(tag) {
  return [
    // Updater targets
    "Nimble-Setup-x64.exe",
    "Nimble-macOS-AppleSilicon.app.tar.gz",
    "Nimble-macOS-Intel.app.tar.gz",
    "nimble-linux-x64",
    "nimble-linux-arm64",
    "Nimble-Linux-x64.deb",
    "Nimble-Linux-arm64.deb",
    // macOS DMGs
    "Nimble-macOS.dmg",
    "Nimble-macOS-AppleSilicon.dmg",
    "Nimble-macOS-Intel.dmg",
    // Standalone versioned archives for installer.sh and installer.ps1
    ...requiredVersionedArchives(tag),
  ];
}

export function buildUpdaterManifest({
  artifactsDir,
  tag,
  version,
  repo,
  sequence,
  minSequence = 0,
  expires,
  ttlDays = DEFAULT_MANIFEST_TTL_DAYS,
  rollout = 100,
  paused = false,
  disabledExtensions,
  notes,
  pubkeyBase64,
  nowSeconds = Math.floor(Date.now() / 1000),
  outPath,
}) {
  const trimmedTag = String(tag ?? "").trim();
  const trimmedVersion = String(version ?? "").trim();
  if (trimmedTag !== `v${trimmedVersion}`) {
    throw new Error(`Tag '${trimmedTag}' must equal 'v${trimmedVersion}'`);
  }
  if (!REPO_RE.test(String(repo ?? "").trim())) {
    throw new Error(`Invalid GitHub repository '${repo}'`);
  }

  const baseSeq = parseStrictPositiveInt(sequence, "sequence");
  const floorSeq =
    minSequence !== undefined && minSequence !== null && String(minSequence).trim() !== ""
      ? parseNonNegativeInt(minSequence, "minSequence")
      : 0;
  const seq = floorSeq > 0 ? Math.max(baseSeq, floorSeq + 1) : baseSeq;
  const rolloutInt = parseRollout(rollout);
  const pausedBool = parseBooleanFlag(paused, "paused");

  let expiresInt;
  if (expires !== undefined && expires !== null && String(expires).trim() !== "") {
    expiresInt = parseStrictPositiveInt(expires, "expires");
  } else {
    const ttl = parseStrictPositiveInt(ttlDays, "ttlDays");
    if (ttl > MAX_MANIFEST_TTL_DAYS) {
      throw new Error(`ttlDays must be <= ${MAX_MANIFEST_TTL_DAYS}, got ${ttl}`);
    }
    expiresInt = nowSeconds + ttl * 86400;
  }
  if (expiresInt <= nowSeconds) {
    throw new Error(`expires (${expiresInt}) must be strictly in the future (> ${nowSeconds})`);
  }

  const artDir = path.resolve(artifactsDir);
  const base = `https://github.com/${repo.trim()}/releases/download/${trimmedTag}`;
  const verifiedFiles = new Map();
  const platforms = {};

  for (const { key, filename } of REQUIRED_UPDATER_PLATFORMS) {
    const binPath = path.join(artDir, filename);
    const sigPath = path.join(artDir, `${filename}.sig`);

    if (!verifiedFiles.has(filename)) {
      verifyMinisignFile({
        filePath: binPath,
        sigPath,
        pubkeyBase64,
        expectedAppVersion: trimmedVersion,
      });
      verifiedFiles.set(filename, fs.readFileSync(sigPath, "utf8").trim());
    }

    platforms[key] = {
      signature: verifiedFiles.get(filename),
      url: `${base}/${filename}`,
    };
  }

  const pubDate = new Date(nowSeconds * 1000).toISOString().replace(/\.\d{3}Z$/, "Z");
  const manifest = {
    version: trimmedVersion,
    notes: notes ? String(notes) : `Nimble ${trimmedTag}`,
    pub_date: pubDate,
    sequence: seq,
    expires: expiresInt,
    rollout: rolloutInt,
    paused: pausedBool,
    ...(disabledExtensions !== undefined
      ? { disabledExtensions: parseDisabledExtensions(disabledExtensions) }
      : {}),
    platforms,
  };

  const jsonBytes = `${JSON.stringify(manifest, null, 2)}\n`;
  const targetOut = outPath ? path.resolve(outPath) : path.join(artDir, "latest.json");
  fs.writeFileSync(targetOut, jsonBytes, "utf8");

  return { manifest, outPath: targetOut, verifiedCount: verifiedFiles.size };
}

export function updateManifestPolicy({
  manifestPath,
  sequence,
  rollout,
  paused,
  disabledExtensions,
  expires,
  ttlDays,
  nowSeconds = Math.floor(Date.now() / 1000),
  outPath,
}) {
  const existing = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  if (!existing || typeof existing !== "object" || Array.isArray(existing)) {
    throw new Error("Existing manifest must be a JSON object");
  }
  const prevSeq = parseStrictPositiveInt(existing.sequence, "existing.sequence");
  const nextSeq = parseStrictPositiveInt(sequence, "sequence");
  if (nextSeq <= prevSeq) {
    throw new Error(
      `New sequence (${nextSeq}) must be strictly greater than existing sequence (${prevSeq})`,
    );
  }

  const nextRollout =
    rollout !== undefined && rollout !== null && String(rollout).trim() !== ""
      ? parseRollout(rollout)
      : parseRollout(existing.rollout);

  const nextPaused =
    paused !== undefined && paused !== null && String(paused).trim() !== ""
      ? parseBooleanFlag(paused, "paused")
      : parseBooleanFlag(existing.paused, "existing.paused");

  let nextExpires;
  if (expires !== undefined && expires !== null && String(expires).trim() !== "") {
    nextExpires = parseStrictPositiveInt(expires, "expires");
  } else if (ttlDays !== undefined && ttlDays !== null && String(ttlDays).trim() !== "") {
    const ttl = parseStrictPositiveInt(ttlDays, "ttlDays");
    if (ttl > MAX_MANIFEST_TTL_DAYS) {
      throw new Error(`ttlDays must be <= ${MAX_MANIFEST_TTL_DAYS}, got ${ttl}`);
    }
    nextExpires = nowSeconds + ttl * 86400;
  } else {
    nextExpires = parseStrictPositiveInt(existing.expires, "existing.expires");
  }
  if (nextExpires <= nowSeconds) {
    throw new Error(`expires (${nextExpires}) must be strictly in the future (> ${nowSeconds})`);
  }

  if (!existing.version || typeof existing.version !== "string") {
    throw new Error("Existing manifest is missing string version");
  }
  if (!existing.platforms || typeof existing.platforms !== "object") {
    throw new Error("Existing manifest is missing platforms object");
  }

  let nextDisabledExtensions;
  if (disabledExtensions !== undefined) {
    nextDisabledExtensions = parseDisabledExtensions(disabledExtensions);
  } else if (existing.disabledExtensions !== undefined) {
    nextDisabledExtensions = parseDisabledExtensions(existing.disabledExtensions, {
      allowString: false,
    });
  }

  const updated = {
    version: existing.version,
    notes: existing.notes ?? `Nimble v${existing.version}`,
    pub_date: existing.pub_date,
    sequence: nextSeq,
    expires: nextExpires,
    rollout: nextRollout,
    paused: nextPaused,
    ...(nextDisabledExtensions !== undefined
      ? { disabledExtensions: nextDisabledExtensions }
      : {}),
    platforms: existing.platforms,
  };

  const targetOut = outPath ? path.resolve(outPath) : path.resolve(manifestPath);
  fs.writeFileSync(targetOut, `${JSON.stringify(updated, null, 2)}\n`, "utf8");
  return { manifest: updated, outPath: targetOut };
}

export function generateChecksumsFile({ artifactsDir, outPath }) {
  const artDir = path.resolve(artifactsDir);
  const checksumName = path.basename(outPath ?? "SHA256SUMS.txt");
  const entries = fs
    .readdirSync(artDir)
    .filter((name) => {
      if (
        name === checksumName ||
        name === `${checksumName}.asc` ||
        name.endsWith(".sha256") ||
        name.endsWith(".asc")
      ) {
        return false;
      }
      const full = path.join(artDir, name);
      if (!fs.statSync(full).isFile()) return false;
      return (
        /\.(?:exe|msi|dmg|deb|tar\.gz|zip|json|sig)$/i.test(name) ||
        /^nimble-linux-(?:x64|arm64)$/.test(name)
      );
    })
    .sort();

  if (entries.length === 0) {
    throw new Error(`No release artifacts found in ${artDir} for checksum generation`);
  }

  const lines = entries.map((name) => `${computeSha256File(path.join(artDir, name))}  ${name}`);
  const targetOut = outPath ? path.resolve(outPath) : path.join(artDir, "SHA256SUMS.txt");
  fs.writeFileSync(targetOut, `${lines.join("\n")}\n`, "utf8");
  return { outPath: targetOut, count: lines.length, files: entries };
}

export function verifyGpgDetachedSignatures({
  artifactsDir,
  files,
  gpgPubkeyFile,
  expectedFingerprint,
}) {
  if (!fs.existsSync(gpgPubkeyFile) || !fs.statSync(gpgPubkeyFile).isFile()) {
    throw new Error(`GPG public key file does not exist: ${gpgPubkeyFile}`);
  }
  const gpgCheck = spawnSync("gpg", ["--version"], { encoding: "utf8" });
  if (gpgCheck.status !== 0) {
    throw new Error("gpg binary is unavailable for detached signature verification");
  }

  const gnupgHome = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-gpg-verify-"));
  fs.chmodSync(gnupgHome, 0o700);

  try {
    const env = { ...process.env, GNUPGHOME: gnupgHome };
    const imp = spawnSync("gpg", ["--batch", "--import", gpgPubkeyFile], {
      env,
      encoding: "utf8",
    });
    if (imp.status !== 0) {
      throw new Error(`Failed to import GPG public key: ${imp.stderr || imp.stdout}`);
    }

    const list = spawnSync("gpg", ["--batch", "--with-colons", "--fingerprint"], {
      env,
      encoding: "utf8",
    });
    if (list.status !== 0) {
      throw new Error(`Failed to inspect imported GPG public key: ${list.stderr || list.stdout}`);
    }

    const fingerprints = list.stdout
      .split(/\r?\n/)
      .filter((line) => line.startsWith("fpr:"))
      .map((line) => line.split(":")[9]?.toUpperCase())
      .filter(Boolean);

    if (fingerprints.length === 0) {
      throw new Error("Imported GPG public key contains no valid fingerprint");
    }

    const normalizedExpected = expectedFingerprint
      ? expectedFingerprint.replace(/\s+/g, "").toUpperCase()
      : null;

    if (normalizedExpected && !fingerprints.includes(normalizedExpected)) {
      throw new Error(
        `GPG public key fingerprint mismatch: expected ${normalizedExpected}, found ${fingerprints.join(", ")}`,
      );
    }

    for (const filename of files) {
      const targetPath = path.join(artifactsDir, filename);
      const ascPath = `${targetPath}.asc`;
      if (!fs.existsSync(targetPath) || !fs.statSync(targetPath).isFile()) {
        throw new Error(`Missing GPG-signed artifact file: ${filename}`);
      }
      if (!fs.existsSync(ascPath) || !fs.statSync(ascPath).isFile()) {
        throw new Error(`Missing detached GPG signature: ${filename}.asc`);
      }

      const ver = spawnSync("gpg", ["--batch", "--status-fd", "1", "--verify", ascPath, targetPath], {
        env,
        encoding: "utf8",
      });
      if (ver.status !== 0) {
        throw new Error(`GPG verification failed for ${filename}: ${ver.stderr || ver.stdout}`);
      }
      const validSigLine = ver.stdout
        .split(/\r?\n/)
        .find((line) => line.startsWith("[GNUPG:] VALIDSIG "));
      if (!validSigLine) {
        throw new Error(`GPG did not emit VALIDSIG for ${filename}`);
      }
      const parts = validSigLine.trim().split(/\s+/);
      const sigFpr = parts[2]?.toUpperCase();
      const primaryFpr = parts[11]?.toUpperCase();
      if (
        normalizedExpected &&
        sigFpr !== normalizedExpected &&
        primaryFpr !== normalizedExpected
      ) {
        throw new Error(
          `GPG signature for ${filename} used unexpected key ${sigFpr} (primary ${primaryFpr}), expected ${normalizedExpected}`,
        );
      }
    }

    return { verifiedFiles: files, fingerprints };
  } finally {
    fs.rmSync(gnupgHome, { recursive: true, force: true });
  }
}

export function verifyReleaseArtifacts({
  artifactsDir,
  tag,
  repo,
  rootDir,
  pubkeyBase64,
  nowSeconds = Math.floor(Date.now() / 1000),
  requireChecksums = true,
  requireEngineEvidence = true,
  gpgPubkeyFile,
  gpgFingerprint,
}) {
  const artDir = path.resolve(artifactsDir);
  if (!fs.existsSync(artDir) || !fs.statSync(artDir).isDirectory()) {
    throw new Error(`Artifacts directory does not exist: ${artDir}`);
  }

  let version;
  if (rootDir) {
    ({ version } = verifyTagMatchesRepoVersion({ tag, rootDir }));
  } else {
    const m = SEMVER_TAG_RE.exec(String(tag ?? "").trim());
    if (!m) throw new Error(`Invalid release tag: ${tag}`);
    version = m[1];
  }

  if (!REPO_RE.test(String(repo ?? "").trim())) {
    throw new Error(`Invalid repository name: ${repo}`);
  }

  // 1. Verify latest.json.sig over the exact final bytes of latest.json
  const manifestPath = path.join(artDir, "latest.json");
  const manifestSigPath = path.join(artDir, "latest.json.sig");
  const manifestSigInfo = verifyMinisignFile({
    filePath: manifestPath,
    sigPath: manifestSigPath,
    pubkeyBase64,
    expectedAppVersion: version,
  });

  // 2. Validate latest.json schema, rollout policy, sequence, expiry, and platforms
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  if (!manifest || typeof manifest !== "object" || Array.isArray(manifest)) {
    throw new Error("latest.json must be a JSON object");
  }
  if (manifest.version !== version) {
    throw new Error(`latest.json version (${manifest.version}) does not match tag version (${version})`);
  }
  if (!Number.isSafeInteger(manifest.sequence) || manifest.sequence < 1) {
    throw new Error(`latest.json sequence must be a positive integer, got: ${JSON.stringify(manifest.sequence)}`);
  }
  if (!Number.isSafeInteger(manifest.expires) || manifest.expires <= nowSeconds) {
    throw new Error(
      `latest.json expires must be a future Unix epoch integer (> ${nowSeconds}), got: ${JSON.stringify(manifest.expires)}`,
    );
  }
  if (!Number.isSafeInteger(manifest.rollout) || manifest.rollout < 0 || manifest.rollout > 100) {
    throw new Error(`latest.json rollout must be an integer in 0..100, got: ${JSON.stringify(manifest.rollout)}`);
  }
  if (typeof manifest.paused !== "boolean") {
    throw new Error(`latest.json paused must be a boolean, got: ${JSON.stringify(manifest.paused)}`);
  }
  const validatedDisabledExtensions =
    manifest.disabledExtensions !== undefined
      ? parseDisabledExtensions(manifest.disabledExtensions, { allowString: false })
      : [];
  if (typeof manifest.pub_date !== "string" || Number.isNaN(Date.parse(manifest.pub_date))) {
    throw new Error(`latest.json pub_date must be a valid timestamp, got: ${JSON.stringify(manifest.pub_date)}`);
  }
  if (!manifest.platforms || typeof manifest.platforms !== "object" || Array.isArray(manifest.platforms)) {
    throw new Error("latest.json must contain a platforms object");
  }

  const base = `https://github.com/${repo.trim()}/releases/download/${tag.trim()}`;
  const verifiedPayloadFiles = new Set();

  for (const { key, filename } of REQUIRED_UPDATER_PLATFORMS) {
    const entry = manifest.platforms[key];
    if (!entry || typeof entry !== "object") {
      throw new Error(`latest.json is missing required updater platform '${key}'`);
    }
    const expectedUrl = `${base}/${filename}`;
    if (entry.url !== expectedUrl) {
      throw new Error(
        `latest.json platforms.${key}.url mismatch: got '${entry.url}', expected '${expectedUrl}'`,
      );
    }
    if (!entry.url.startsWith("https://")) {
      throw new Error(`latest.json platforms.${key}.url must use HTTPS`);
    }

    const binPath = path.join(artDir, filename);
    const sigPath = path.join(artDir, `${filename}.sig`);
    if (!fs.existsSync(sigPath)) {
      throw new Error(`Missing detached signature file for ${filename}`);
    }
    const diskSig = fs.readFileSync(sigPath, "utf8").trim();
    if (entry.signature !== diskSig) {
      throw new Error(`latest.json platforms.${key}.signature does not match ${filename}.sig`);
    }

    if (!verifiedPayloadFiles.has(filename)) {
      verifyMinisignFile({
        filePath: binPath,
        sigPath,
        pubkeyBase64,
        expectedAppVersion: version,
      });
      verifiedPayloadFiles.add(filename);
    }
  }

  for (const [k, entry] of Object.entries(manifest.platforms)) {
    if (!entry || typeof entry.url !== "string" || !entry.url.startsWith("https://")) {
      throw new Error(`latest.json platform '${k}' has invalid or non-HTTPS URL`);
    }
  }

  // 3. Verify all required distribution artifacts exist and are non-empty,
  //    and verify Tauri --app-version signatures for all versioned standalone archives
  //    consumed by installer.sh and installer.ps1.
  const requiredFiles = requiredDistributionFiles(tag.trim());
  for (const filename of requiredFiles) {
    const full = path.join(artDir, filename);
    if (!fs.existsSync(full) || !fs.statSync(full).isFile() || fs.statSync(full).size === 0) {
      throw new Error(`Missing or empty required release artifact: ${filename}`);
    }
  }

  const versionedArchives = requiredVersionedArchives(tag.trim());
  const verifiedArchiveSigs = [];
  for (const archiveName of versionedArchives) {
    const archivePath = path.join(artDir, archiveName);
    const sigPath = path.join(artDir, `${archiveName}.sig`);
    verifyMinisignFile({
      filePath: archivePath,
      sigPath,
      pubkeyBase64,
      expectedAppVersion: version,
    });
    verifiedArchiveSigs.push(archiveName);
  }

  const allEntries = fs.readdirSync(artDir);
  const msiFiles = allEntries.filter(
    (name) => name.endsWith(".msi") && fs.statSync(path.join(artDir, name)).size > 0,
  );
  if (msiFiles.length === 0) {
    throw new Error("Missing required Windows .msi installer artifact");
  }

  // 4. Verify engine runtime evidence per matrix target (OS, runtime_version, app_version, Cargo.lock bindings)
  const expectedBindings = rootDir
    ? readCargoLockBindings(path.join(path.resolve(rootDir), "src-tauri", "Cargo.lock"))
    : null;
  if (requireEngineEvidence) {
    for (const target of REQUIRED_MATRIX_TARGETS) {
      const evidenceName = `engine-${target}.json`;
      const evidencePath = path.join(artDir, evidenceName);
      if (!fs.existsSync(evidencePath) || !fs.statSync(evidencePath).isFile()) {
        throw new Error(`Missing required engine evidence artifact: ${evidenceName}`);
      }
      const parsed = JSON.parse(fs.readFileSync(evidencePath, "utf8"));
      validateEngineEvidence({
        evidence: parsed,
        target,
        expectedVersion: version,
        expectedBindings,
      });
    }
  }

  // 5. Verify SHA256SUMS.txt
  if (requireChecksums) {
    const sumsPath = path.join(artDir, "SHA256SUMS.txt");
    if (!fs.existsSync(sumsPath) || !fs.statSync(sumsPath).isFile()) {
      throw new Error("Missing required SHA256SUMS.txt");
    }
    const rawLines = fs
      .readFileSync(sumsPath, "utf8")
      .split(/\r?\n/)
      .filter((l) => l.length > 0);
    if (rawLines.length === 0) {
      throw new Error("SHA256SUMS.txt is empty");
    }

    const covered = new Map();
    for (const line of rawLines) {
      const match = SHA256_LINE_RE.exec(line);
      if (!match) {
        throw new Error(`Malformed line in SHA256SUMS.txt: ${line}`);
      }
      const [, expectedHex, filename] = match;
      if (covered.has(filename)) {
        throw new Error(`Duplicate entry in SHA256SUMS.txt: ${filename}`);
      }
      const full = path.join(artDir, filename);
      if (!fs.existsSync(full) || !fs.statSync(full).isFile()) {
        throw new Error(`SHA256SUMS.txt references missing file: ${filename}`);
      }
      const actualHex = computeSha256File(full);
      if (actualHex !== expectedHex) {
        throw new Error(`SHA-256 mismatch for ${filename}: expected ${expectedHex}, got ${actualHex}`);
      }
      covered.set(filename, expectedHex);
    }

    const mustCover = [
      ...requiredFiles,
      ...versionedArchives.map((f) => `${f}.sig`),
      ...msiFiles,
      ...(requireEngineEvidence ? REQUIRED_MATRIX_TARGETS.map((t) => `engine-${t}.json`) : []),
      "latest.json",
      "latest.json.sig",
    ];
    for (const filename of mustCover) {
      if (!covered.has(filename)) {
        throw new Error(`SHA256SUMS.txt is missing required entry: ${filename}`);
      }
    }
  }

  // 6. Verify GPG detached signatures (SHA256SUMS.txt + all Linux packages & archives)
  let gpgVerified = null;
  if (gpgPubkeyFile) {
    const linuxDebs = allEntries.filter((n) => n.endsWith(".deb")).sort();
    const gpgTargets = Array.from(
      new Set([
        "SHA256SUMS.txt",
        ...linuxDebs,
        "nimble-linux-x64",
        "nimble-linux-arm64",
        `nimble-${tag.trim()}-x86_64-unknown-linux-gnu.tar.gz`,
        `nimble-${tag.trim()}-aarch64-unknown-linux-gnu.tar.gz`,
      ]),
    );
    gpgVerified = verifyGpgDetachedSignatures({
      artifactsDir: artDir,
      files: gpgTargets,
      gpgPubkeyFile,
      expectedFingerprint: gpgFingerprint,
    });
  }

  return {
    ok: true,
    tag: tag.trim(),
    version,
    sequence: manifest.sequence,
    expires: manifest.expires,
    rollout: manifest.rollout,
    paused: manifest.paused,
    disabledExtensions: validatedDisabledExtensions,
    manifestKeyId: manifestSigInfo.keyIdHex,
    verifiedUpdaterPayloads: Array.from(verifiedPayloadFiles).sort(),
    verifiedArchiveSigs: verifiedArchiveSigs.sort(),
    gpgVerifiedCount: gpgVerified ? gpgVerified.verifiedFiles.length : 0,
  };
}

function parseFlags(argv) {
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
        flags[key] = true;
      } else {
        flags[key] = next;
        i += 1;
      }
    }
  }
  return flags;
}

function resolvePubkey(flags) {
  if (flags.pubkey) return String(flags.pubkey).trim();
  if (flags["pubkey-file"]) return fs.readFileSync(String(flags["pubkey-file"]), "utf8").trim();
  const tauriConf = flags["tauri-config"]
    ? String(flags["tauri-config"])
    : path.join(flags.root ? String(flags.root) : process.cwd(), "src-tauri", "tauri.conf.json");
  return loadTauriUpdaterPubkey(tauriConf);
}

function runCli(argv) {
  const [command, ...rest] = argv;
  if (!command || command === "-h" || command === "--help") {
    console.log(
      [
        "Usage: node scripts/release-signing.mjs <command> [options]",
        "",
        "Commands:",
        "  verify-tag         Verify vX.Y.Z tag matches Cargo.toml, tauri.conf.json, and package.json",
        "  verify-minisign    Verify a Tauri .sig against file, public key, and --app-version",
        "  build-manifest     Verify all updater targets and generate latest.json",
        "  update-manifest    Bump sequence and update rollout/paused/expires in latest.json",
        "  generate-checksums Generate SHA256SUMS.txt for release artifacts",
        "  verify-release     Fail-closed end-to-end verification of signed release artifacts",
      ].join("\n"),
    );
    return 0;
  }

  const flags = parseFlags(rest);

  if (command === "verify-tag") {
    const res = verifyTagMatchesRepoVersion({
      tag: flags.tag,
      rootDir: flags.root ? String(flags.root) : process.cwd(),
    });
    console.log(JSON.stringify(res));
    return 0;
  }

  if (command === "verify-minisign") {
    const pubkeyBase64 = resolvePubkey(flags);
    const res = verifyMinisignFile({
      filePath: String(flags.file ?? ""),
      sigPath: flags.sig ? String(flags.sig) : undefined,
      pubkeyBase64,
      expectedAppVersion: flags["app-version"] ? String(flags["app-version"]) : undefined,
    });
    console.log(JSON.stringify(res));
    return 0;
  }

  if (command === "build-manifest") {
    const pubkeyBase64 = resolvePubkey(flags);
    const disabledExtFlag = flags["clear-disabled-extensions"]
      ? []
      : flags["disabled-extensions"];
    const res = buildUpdaterManifest({
      artifactsDir: String(flags["artifacts-dir"] ?? ""),
      tag: flags.tag,
      version: flags.version,
      repo: flags.repo,
      sequence: flags.sequence,
      minSequence: flags["min-sequence"] ?? 0,
      expires: flags.expires,
      ttlDays: flags["ttl-days"] ?? DEFAULT_MANIFEST_TTL_DAYS,
      rollout: flags.rollout ?? 100,
      paused: flags.paused ?? false,
      disabledExtensions: disabledExtFlag,
      notes: flags.notes,
      pubkeyBase64,
      nowSeconds: flags.now ? parseStrictPositiveInt(flags.now, "now") : undefined,
      outPath: flags.out ? String(flags.out) : undefined,
    });
    console.log(
      `Generated ${res.outPath} (version=${res.manifest.version}, sequence=${res.manifest.sequence}, expires=${res.manifest.expires}, rollout=${res.manifest.rollout}, paused=${res.manifest.paused}, verifiedPayloads=${res.verifiedCount})`,
    );
    return 0;
  }

  if (command === "update-manifest") {
    const disabledExtFlag = flags["clear-disabled-extensions"]
      ? []
      : flags["disabled-extensions"];
    const res = updateManifestPolicy({
      manifestPath: String(flags.manifest ?? ""),
      sequence: flags.sequence,
      rollout: flags.rollout,
      paused: flags.paused,
      disabledExtensions: disabledExtFlag,
      expires: flags.expires,
      ttlDays: flags["ttl-days"],
      nowSeconds: flags.now ? parseStrictPositiveInt(flags.now, "now") : undefined,
      outPath: flags.out ? String(flags.out) : undefined,
    });
    console.log(
      `Updated ${res.outPath} (version=${res.manifest.version}, sequence=${res.manifest.sequence}, expires=${res.manifest.expires}, rollout=${res.manifest.rollout}, paused=${res.manifest.paused})`,
    );
    return 0;
  }

  if (command === "generate-checksums") {
    const res = generateChecksumsFile({
      artifactsDir: String(flags["artifacts-dir"] ?? ""),
      outPath: flags.out ? String(flags.out) : undefined,
    });
    console.log(`Generated ${res.outPath} (${res.count} files)`);
    return 0;
  }

  if (command === "verify-release") {
    const pubkeyBase64 = resolvePubkey(flags);
    const res = verifyReleaseArtifacts({
      artifactsDir: String(flags["artifacts-dir"] ?? ""),
      tag: flags.tag,
      repo: flags.repo,
      rootDir: flags.root ? String(flags.root) : undefined,
      pubkeyBase64,
      nowSeconds: flags.now ? parseStrictPositiveInt(flags.now, "now") : undefined,
      requireChecksums: !flags["skip-checksums"],
      requireEngineEvidence: !flags["skip-engine-evidence"],
      gpgPubkeyFile: flags["gpg-pubkey-file"] ? String(flags["gpg-pubkey-file"]) : undefined,
      gpgFingerprint: flags["gpg-fingerprint"] ? String(flags["gpg-fingerprint"]) : undefined,
    });
    console.log(JSON.stringify(res, null, 2));
    return 0;
  }

  throw new Error(`Unknown command: ${command}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  try {
    process.exit(runCli(process.argv.slice(2)));
  } catch (err) {
    console.error(`ERROR: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  }
}
