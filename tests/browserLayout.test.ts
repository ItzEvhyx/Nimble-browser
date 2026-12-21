import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import {
  BROWSER_LAYOUT_PRESETS,
  canCommitBrowserLayout,
  computeChromeTopHeight,
  isDockedBrowserLayout,
  normalizeBrowserLayout,
} from "../src/browserLayout.ts";

test("normalizes valid presets and defaults missing or obsolete values to nimble-floating", () => {
  assert.equal(BROWSER_LAYOUT_PRESETS.length, 6);
  for (const preset of BROWSER_LAYOUT_PRESETS) {
    assert.equal(normalizeBrowserLayout(preset.id), preset.id);
  }
  assert.equal(normalizeBrowserLayout(undefined), "nimble-floating");
  assert.equal(normalizeBrowserLayout(null), "nimble-floating");
  assert.equal(normalizeBrowserLayout("legacy-ribbon"), "nimble-floating");
});

test("computes docked status and chrome heights matching Rust layout.rs", () => {
  assert.equal(isDockedBrowserLayout("nimble-floating"), false);
  assert.equal(isDockedBrowserLayout("compact"), true);
  assert.equal(isDockedBrowserLayout("compact", true), false);

  assert.equal(computeChromeTopHeight("nimble-floating", false, 3), 48);
  assert.equal(computeChromeTopHeight("compact", false, 3), 48);
  assert.equal(computeChromeTopHeight("compact", true, 3), 48);
  assert.equal(computeChromeTopHeight("utility", false, 1), 86);
  assert.equal(computeChromeTopHeight("utility", true, 3), 48);
  assert.equal(computeChromeTopHeight("workspace", false, 2), 86);
  assert.equal(computeChromeTopHeight("classic", false, 2), 94);
  assert.equal(computeChromeTopHeight("classic", true, 2), 48);
  assert.equal(computeChromeTopHeight("centered", false, 1), 50);
  assert.equal(computeChromeTopHeight("centered", false, 2), 82);
  assert.equal(computeChromeTopHeight("centered", true, 4), 50);
  assert.equal(computeChromeTopHeight("utility", false, 4, true), 0);
});

test("Save and restart commit gating disables when draft equals applied or while saving", () => {
  assert.equal(canCommitBrowserLayout("nimble-floating", "nimble-floating", false), false);
  assert.equal(canCommitBrowserLayout("nimble-floating", "compact", false), true);
  assert.equal(canCommitBrowserLayout("nimble-floating", "compact", true), false);
});

test("Compact mode widens the address bar and scrolls tabs horizontally after 7 tabs", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  assert.match(
    css,
    /:root\[data-browser-layout="compact"\] body\[data-tab-layout="horizontal"\]:not\(\[data-fullscreen="true"\]\) #omnibox\s*\{[\s\S]*?clamp\(210px, 24vw, 420px\)/,
  );
  assert.match(
    css,
    /:root\[data-browser-layout="compact"\] body\[data-tab-layout="horizontal"\]:not\(\[data-fullscreen="true"\]\) #tab-strip\s*\{[\s\S]*?container-type: inline-size;/,
  );
  assert.match(
    css,
    /:root\[data-browser-layout="compact"\] body\[data-tab-layout="horizontal"\]:not\(\[data-fullscreen="true"\]\) \.browser-tab:not\(\.is-pinned\)\s*\{[\s\S]*?calc\(\(100cqi - 38px\) \/ 7\)/,
  );
});
