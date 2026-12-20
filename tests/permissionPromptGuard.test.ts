import test from "node:test";
import assert from "node:assert/strict";
import {
  PERMISSION_PROMPT_ACTIVATION_DELAY_MS,
  createPermissionPromptGuard,
  formatPermissionPromptOrigin,
} from "../src/permissionPromptGuard.ts";

test("permission prompt guard enforces anti-clickjacking activation delay", () => {
  const guard = createPermissionPromptGuard();
  assert.equal(PERMISSION_PROMPT_ACTIVATION_DELAY_MS, 500);

  // Showing prompt 1 at t=1000 arms a 500ms input delay for Allow/Block.
  assert.equal(guard.onPromptShown(1, 1000), 500);
  assert.equal(guard.canAcceptDecision("allow", 1000, { isTrusted: true }), false);
  assert.equal(guard.canAcceptDecision("block", 1250, { isTrusted: true }), false);
  assert.equal(guard.canAcceptDecision("allow", 1499, { isTrusted: true }), false);

  // Dismiss/close is always allowed immediately (safe fail-closed denial).
  assert.equal(guard.canAcceptDecision("dismiss", 1000, { isTrusted: true }), true);

  // Synthetic untrusted clicks are rejected even after the delay elapses.
  assert.equal(guard.canAcceptDecision("allow", 1600, { isTrusted: false }), false);

  // Trusted user click succeeds at >= 500ms.
  assert.equal(guard.canAcceptDecision("allow", 1500, { isTrusted: true }), true);
  assert.equal(guard.canAcceptDecision("block", 1500, { isTrusted: true }), true);
});

test("permission prompt guard re-arms on prompt swap, blur/focus, and modal occlusion", () => {
  const guard = createPermissionPromptGuard(500);
  guard.onPromptShown(10, 1000);
  assert.equal(guard.canAcceptDecision("allow", 1600, { isTrusted: true }), true);

  // Swapping to a new prompt ID (e.g. second site request) immediately re-arms the delay.
  assert.equal(guard.onPromptShown(11, 1600), 500);
  assert.equal(guard.canAcceptDecision("allow", 1900, { isTrusted: true }), false);
  assert.equal(guard.canAcceptDecision("allow", 2100, { isTrusted: true }), true);

  // Window blur blocks Allow immediately; regaining focus re-arms a fresh 500ms delay.
  assert.equal(
    guard.onEnvironmentChange(
      { windowFocused: false, documentVisible: true, occluded: false },
      2200,
    ),
    Number.POSITIVE_INFINITY,
  );
  assert.equal(guard.canAcceptDecision("allow", 3000, { isTrusted: true }), false);
  assert.equal(
    guard.onEnvironmentChange(
      { windowFocused: true, documentVisible: true, occluded: false },
      3000,
    ),
    500,
  );
  assert.equal(guard.canAcceptDecision("allow", 3499, { isTrusted: true }), false);
  assert.equal(guard.canAcceptDecision("allow", 3500, { isTrusted: true }), true);

  // An occluding modal/dialog blocks Allow and re-arms once dismissed.
  assert.equal(
    guard.onEnvironmentChange(
      { windowFocused: true, documentVisible: true, occluded: true },
      3600,
    ),
    Number.POSITIVE_INFINITY,
  );
  assert.equal(guard.canAcceptDecision("allow", 5000, { isTrusted: true }), false);
  assert.equal(
    guard.onEnvironmentChange(
      { windowFocused: true, documentVisible: true, occluded: false },
      5000,
    ),
    500,
  );
  assert.equal(guard.canAcceptDecision("allow", 5499, { isTrusted: true }), false);
  assert.equal(guard.canAcceptDecision("allow", 5500, { isTrusted: true }), true);
});

test("formatPermissionPromptOrigin strips spoofing characters and punycodes IDN origins", () => {
  assert.equal(
    formatPermissionPromptOrigin("https://accounts.google.com@evil.example:8443/login"),
    "https://evil.example:8443",
  );
  assert.equal(
    formatPermissionPromptOrigin("https://\u0430pple.com"),
    "https://xn--pple-43d.com",
  );
  assert.equal(
    formatPermissionPromptOrigin("https://evil.example/\u202emoc.knab"),
    "https://evil.example",
  );
});

test("missing input provenance and invalid origins fail closed", () => {
  const guard = createPermissionPromptGuard();
  guard.onPromptShown(7, 0);
  assert.equal(guard.canAcceptDecision("allow", 501), false);
  assert.equal(guard.canAcceptDecision("block", 501, {}), false);
  assert.equal(formatPermissionPromptOrigin("example.org"), "");
  assert.equal(formatPermissionPromptOrigin("file:///tmp/a"), "");
  assert.equal(formatPermissionPromptOrigin("https://example.org:9443/"), "https://example.org:9443");
  guard.onPromptShown(null, 502);
  assert.equal(guard.canAcceptDecision("allow", 600, { isTrusted: true }), false);
});
