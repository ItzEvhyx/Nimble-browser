import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { runEmergencyPatchDryRun } from "../scripts/dry-run-emergency-patch.mjs";
import {
  MAX_DISABLED_EXTENSIONS,
  parseDisabledExtensions,
} from "../scripts/release-signing.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

test("Phase 12: parseDisabledExtensions matches Rust extension ID rules and bounds", () => {
  assert.deepEqual(parseDisabledExtensions("BetterMarks, bettermarks , ext_2-test"), [
    "bettermarks",
    "ext_2-test",
  ]);
  assert.deepEqual(parseDisabledExtensions(""), []);
  assert.deepEqual(parseDisabledExtensions("none"), []);
  assert.deepEqual(parseDisabledExtensions([]), []);

  assert.throws(() => parseDisabledExtensions(["../bettermarks"]), /invalid extension id/i);
  assert.throws(() => parseDisabledExtensions(["bad/id"]), /invalid extension id/i);
  assert.throws(() => parseDisabledExtensions(["bad space"]), /invalid extension id/i);
  assert.throws(() => parseDisabledExtensions("bettermarks,"), /invalid extension id/i);
  assert.throws(() => parseDisabledExtensions(["a".repeat(65)]), /invalid extension id/i);

  const tooMany = Array.from({ length: MAX_DISABLED_EXTENSIONS + 1 }, (_, i) => `ext_${i}`);
  assert.throws(() => parseDisabledExtensions(tooMany), /maximum length/i);
});

test("Phase 12: end-to-end emergency-patch dry run verifies containment, patch signing, SBOM, GPG, and tamper rejection", () => {
  const outDir = fs.mkdtempSync(path.join(os.tmpdir(), "nimble-p12-dryrun-test-"));
  try {
    const summary = runEmergencyPatchDryRun({ outDir });
    assert.equal(summary.ok, true);
    assert.equal(summary.baseVersion, "1.0.9");
    assert.equal(summary.patchVersion, "1.0.10");
    assert.equal(summary.baselineSequence, 20);
    assert.equal(summary.containmentSequence, 21);
    assert.deepEqual(summary.containmentDisabledExtensions, ["bettermarks"]);
    assert.equal(summary.patchEffectiveSequence, 22);
    assert.deepEqual(summary.patchDisabledExtensions, []);
    assert.ok(summary.sbomComponentCount >= 600, "Expected full CycloneDX SBOM component count");
    if (process.platform === "linux") {
      assert.ok(summary.gpgVerifiedCount >= 6, "Expected detached GPG signatures verified on Linux");
    }
    assert.equal(summary.tamperChecksPassed.length, 4);

    // Confirm disposable private keys were destroyed before returning.
    assert.equal(fs.existsSync(path.join(outDir, ".disposable-minisign.key")), false);
    assert.equal(fs.existsSync(path.join(outDir, ".disposable-gnupg")), false);
    assert.equal(fs.existsSync(path.join(outDir, "disposable.pub")), true);
    assert.equal(fs.existsSync(path.join(outDir, "containment", "latest.json.sig")), true);
    assert.equal(fs.existsSync(path.join(outDir, "patch", "latest.json.sig")), true);
    assert.equal(fs.existsSync(path.join(outDir, "patch", "nimble.cdx.json")), true);
  } finally {
    fs.rmSync(outDir, { recursive: true, force: true });
  }
});

test("Phase 12: SECURITY.md and emergency-patch runbook exist with required disclosure and response sections", () => {
  const securityMd = fs.readFileSync(path.join(REPO_ROOT, "SECURITY.md"), "utf8");
  assert.match(securityMd, /subayhvhan@gmail\.com/);
  assert.match(securityMd, /Do not open public GitHub issues/i);
  assert.match(securityMd, /48 hours/i);
  assert.match(securityMd, /7 days/i);
  assert.match(securityMd, /Supported Versions/i);

  const runbookMd = fs.readFileSync(
    path.join(REPO_ROOT, "docs", "emergency-patch-runbook.md"),
    "utf8",
  );
  assert.match(runbookMd, /NIMBLE_MIN_SEQUENCE/);
  assert.match(runbookMd, /--disabled-extensions/);
  assert.match(runbookMd, /dry-run-emergency-patch\.mjs/);
  assert.match(runbookMd, /Legacy/i);

  const readinessMd = fs.readFileSync(
    path.join(REPO_ROOT, "docs", "release-readiness.md"),
    "utf8",
  );
  assert.match(readinessMd, /Current Release Decision:\*\*\s+\*\*NO-GO\*\*/);
  assert.match(readinessMd, /Limited Beta Program Plan/i);
  assert.match(readinessMd, /Private Vulnerability Reporting/i);
  assert.match(readinessMd, /Go\/No-Go Release Gate Review/i);
});
