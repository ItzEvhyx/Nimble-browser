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

test("rounded-rectangle liquid glass containers keep the interior clear and warp the outer bevel rim", () => {
  const width = 240;
  const height = 260;
  const bevel = 28;
  const samples = lensSamples(width, height, true, bevel);
  // Interior pixels well inside the bevel remain identity-mapped for clear readability.
  for (const [x, y] of [[120, 130], [60, 80], [180, 190]]) {
    assert.equal(samples[y * width + x], y * width + x);
  }
  // Top, bottom, left, and right perimeter edges refract inward symmetrically.
  assert.ok(samples[120] > 120);
  assert.ok(samples[(height - 1) * width + 120] < (height - 1) * width + 120);
  assert.ok(samples[130 * width] > 130 * width);
  assert.ok(samples[130 * width + (width - 1)] < 130 * width + (width - 1));
  assert.ok(samples.every(index => index < samples.length));
});

test("all popup, dropdown, modal, and floating containers adapt to the active glass style", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  const backdropTs = readFileSync(new URL("../src/glassBackdrop.ts", import.meta.url), "utf8");

  assert.match(css, /:root\[data-glass-style="liquid-glass"\]\s*\{[\s\S]*?--glass-panel-bg:/);
  assert.match(css, /:root\[data-glass-style="liquid-glass"\]\s*\{[\s\S]*?--glass-dialog-bg:/);
  assert.match(css, /:root\[data-glass-style="liquid-glass"\]\s*\{[\s\S]*?--glass-surface-elevation:/);
  assert.match(css, /:root\[data-appearance="light"\]\[data-glass-style="liquid-glass"\]\s*\{[\s\S]*?--glass-panel-bg:/);
  assert.match(css, /--glass-gc:\s*1;/);
  assert.match(css, /--glass-control-bg:[\s\S]*?var\(--glass-gc\)/);
  assert.match(css, /--liquid-tint:[\s\S]*?var\(--glass-gc\)/);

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
