import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { lensSamples } from "../src/glassLens.ts";

test("glass refraction leaves the center stable and bends both edges symmetrically", () => {
  for (const width of [44, 701]) {
    const height = 44;
    const frosted = lensSamples(width, height, false);
    const liquid = lensSamples(width, height, true);
    const center = Math.floor(width / 2);
    assert.ok(liquid[center] > frosted[center] && frosted[center] > center);
    for (const samples of [frosted, liquid]) {
      assert.equal(samples[22 * width + center], 22 * width + center);
      assert.equal(samples[center] + samples[43 * width + center], 43 * width + 2 * center);
      assert.ok(samples[22 * width] > 22 * width);
      assert.ok(samples.every(index => index < samples.length));
    }
  }
});

test("all popup, dropdown, modal, and floating containers adapt to the active glass style", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  const backdropTs = readFileSync(new URL("../src/glassBackdrop.ts", import.meta.url), "utf8");

  assert.match(css, /:root\[data-glass-style="liquid-glass"\]\s*\{[\s\S]*?--glass-panel-bg:/);
  assert.match(css, /:root\[data-glass-style="liquid-glass"\]\s*\{[\s\S]*?--glass-dialog-bg:/);
  assert.match(css, /:root\[data-glass-style="liquid-glass"\]\s*\{[\s\S]*?--glass-surface-elevation:/);
  assert.match(css, /:root\[data-appearance="light"\]\[data-glass-style="liquid-glass"\]\s*\{[\s\S]*?--glass-panel-bg:/);

  const surfaces = [
    ".floating-glass",
    ".sidebar-drawer",
    ".popup-panel",
    ".address-suggestions",
    ".download-details-popup",
    ".find-bar",
    ".tab-search-popover",
    ".tab-context-menu",
    ".tab-hover-preview",
    ".nimble-dialog",
    ".glass-select-popup",
    ".nimble-dropdown-menu",
    ".shell-toast",
    ".tab-action-error",
    ".inspector-status",
    ".default-browser-card",
    ".extension-notice-host",
  ];
  for (const selector of surfaces) {
    assert.ok(backdropTs.includes(`"${selector}"`), `${selector} missing from glassBackdrop.ts`);
    assert.ok(css.includes(selector), `${selector} missing from styles.css`);
  }
});
