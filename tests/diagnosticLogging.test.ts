import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  formatDiagnosticLogMessage,
  logDiagnosticError,
  logDiagnosticWarn,
  summarizeDiagnosticError,
} from "../src/privacyControls.ts";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

const OWNED_FRONTEND_FILES = [
  "src/main.ts",
  "src/privacyControls.ts",
  "src/onboarding.ts",
  "src/extensions/bettermarks/popup.ts",
];

test("summarizeDiagnosticError strips raw IPC/provider messages, URLs, cookies, and credentials", () => {
  const fakeSecrets = [
    "alice:fakePass99@portal.example.test",
    "fake_access_token_xyz",
    "session_id=fake_cookie_val",
    "Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxIn0.fakeSig1234567890",
    "AKIAFAKEEXAMPLE12345",
    "ghp_fakeTokenSecret1234567890",
  ];

  const rawStringErr = `IPC failed: Cookie: ${fakeSecrets[2]} for https://${fakeSecrets[0]}/cb?access_token=${fakeSecrets[1]}`;
  const rawErrorObj = new TypeError(`Provider rejected ${fakeSecrets[3]} (${fakeSecrets[5]})`);
  const codedErrorObj = Object.assign(new Error(`Denied for https://${fakeSecrets[0]}`), {
    name: "AbortError",
    code: "EACCES",
  });
  const spoofedErrorObj = {
    name: fakeSecrets[4],
    code: fakeSecrets[4],
    message: rawStringErr,
  };
  const numericCodeObj = {
    code: 403,
    message: `Forbidden https://${fakeSecrets[0]}/dl?sig=fake_sig`,
  };

  assert.equal(summarizeDiagnosticError(rawStringErr), "ipc_or_string_error");
  assert.equal(summarizeDiagnosticError(rawErrorObj), "TypeError");
  assert.equal(summarizeDiagnosticError(codedErrorObj), "AbortError, code=EACCES");
  assert.equal(summarizeDiagnosticError(spoofedErrorObj), "object_error");
  assert.equal(summarizeDiagnosticError(numericCodeObj), "code=403");
  assert.equal(summarizeDiagnosticError(null), "null_error");
  assert.equal(summarizeDiagnosticError(undefined), "unknown_error");

  const formatted = [
    formatDiagnosticLogMessage("delete_site_cookie failed", rawStringErr),
    formatDiagnosticLogMessage("get_site_info failed", rawErrorObj),
    formatDiagnosticLogMessage("navigate_back failed", codedErrorObj),
    formatDiagnosticLogMessage("open_download failed", spoofedErrorObj),
    formatDiagnosticLogMessage("clear_site_data failed", numericCodeObj),
  ];

  assert.equal(formatted[0], "[Nimble] delete_site_cookie failed (ipc_or_string_error)");
  assert.equal(formatted[1], "[Nimble] get_site_info failed (TypeError)");
  assert.equal(formatted[2], "[Nimble] navigate_back failed (AbortError, code=EACCES)");
  assert.equal(formatted[3], "[Nimble] open_download failed (object_error)");
  assert.equal(formatted[4], "[Nimble] clear_site_data failed (code=403)");

  for (const line of formatted) {
    for (const secret of fakeSecrets) {
      assert.ok(!line.includes(secret), `diagnostic output leaked secret: ${secret}`);
    }
  }
});

test("logDiagnosticWarn and logDiagnosticError pass only one redacted string argument to console", () => {
  const warnCalls: unknown[][] = [];
  const errorCalls: unknown[][] = [];
  const origWarn = console.warn;
  const origError = console.error;
  console.warn = (...args: unknown[]) => warnCalls.push(args);
  console.error = (...args: unknown[]) => errorCalls.push(args);

  try {
    logDiagnosticWarn(
      "delete_site_cookie failed",
      new Error("Cookie: sid=fake_secret_cookie https://user:pass@site.test/?token=fake_tok"),
    );
    logDiagnosticError(
      "navigate_back failed",
      "failed on https://user:pass@site.test/oauth?code=fake_code_123",
    );
  } finally {
    console.warn = origWarn;
    console.error = origError;
  }

  assert.equal(warnCalls.length, 1);
  assert.equal(warnCalls[0].length, 1);
  assert.equal(warnCalls[0][0], "[Nimble] delete_site_cookie failed (Error)");

  assert.equal(errorCalls.length, 1);
  assert.equal(errorCalls[0].length, 1);
  assert.equal(errorCalls[0][0], "[Nimble] navigate_back failed (ipc_or_string_error)");
});

test("frontend diagnostic logging avoids raw error forwarding and blanket console overrides", () => {
  for (const relPath of OWNED_FRONTEND_FILES) {
    const content = fs.readFileSync(path.join(REPO_ROOT, relPath), "utf8");

    assert.equal(
      /\bconsole\.(?:log|warn|error|info|debug)\s*=|Object\.(?:assign|defineProperty)\s*\(\s*console\b/.test(
        content,
      ),
      false,
      `${relPath} must not install a blanket console override`,
    );

    assert.equal(
      /\.catch\(\s*console\.(?:error|warn|log)\s*\)/.test(content),
      false,
      `${relPath} must not forward raw rejections directly to console`,
    );

    // Every direct console.warn / console.error call must pass a single redacted message
    // (never a raw error object/string as an argument).
    const callStarts = content.matchAll(/console\.(?:warn|error)\s*\(/g);
    for (const match of callStarts) {
      const openIdx = match.index + match[0].length - 1;
      let depth = 0;
      let topLevelCommas = 0;
      let endIdx = openIdx;
      for (let i = openIdx; i < content.length; i += 1) {
        const ch = content[i];
        if (ch === "(") depth += 1;
        else if (ch === ")") {
          depth -= 1;
          if (depth === 0) {
            endIdx = i;
            break;
          }
        } else if (ch === "," && depth === 1) {
          topLevelCommas += 1;
        }
      }
      const argText = content.slice(openIdx + 1, endIdx).trim();
      assert.equal(
        topLevelCommas,
        0,
        `${relPath} passes multiple arguments to console (possible raw error leak): ${argText}`,
      );
      assert.equal(
        /^(?:err|error)$/.test(argText),
        false,
        `${relPath} passes raw error directly to console: ${argText}`,
      );
      assert.ok(
        argText.includes("formatDiagnosticLogMessage(") ||
          argText.includes("summarizeDiagnosticError("),
        `${relPath} console call must format errors via diagnostic sanitizer: ${argText}`,
      );
    }
  }
});
