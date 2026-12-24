import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  clampCustomTabWidth,
  computeResizedTabWidth,
  MAX_CUSTOM_TAB_WIDTH,
  MIN_CUSTOM_TAB_WIDTH,
  TabWidthStore,
} from "../src/tabResize.ts";

test("clamps and computes manual tab widths for both start and end edges", () => {
  assert.equal(clampCustomTabWidth(40), MIN_CUSTOM_TAB_WIDTH);
  assert.equal(clampCustomTabWidth(900), MAX_CUSTOM_TAB_WIDTH);
  assert.equal(clampCustomTabWidth(248.4), 248);

  // Dragging right edge outward increases width; dragging inward shrinks it.
  assert.equal(computeResizedTabWidth(196, 64, "end"), 260);
  assert.equal(computeResizedTabWidth(196, -40, "end"), 156);

  // Dragging left edge leftward increases width; dragging rightward shrinks it.
  assert.equal(computeResizedTabWidth(196, -54, "start"), 250);
  assert.equal(computeResizedTabWidth(196, 46, "start"), 150);
});

test("persists custom width until closed/reopened and supports immediate Ctrl+Z undo", () => {
  const store = new TabWidthStore();
  assert.equal(store.get(1), null);
  assert.equal(store.hasPendingUndo(), false);

  store.commitResize(1, null, 280);
  assert.equal(store.get(1), 280);
  assert.equal(store.hasPendingUndo(), true);

  // Immediate undo restores original auto width.
  assert.deepEqual(store.undoLastResize(), { tabId: 1, restoredWidth: null });
  assert.equal(store.get(1), null);
  assert.equal(store.hasPendingUndo(), false);

  // Re-resize twice and undo reverts back to the prior manual width.
  store.commitResize(1, null, 260);
  store.commitResize(1, 260, 320);
  assert.equal(store.get(1), 320);
  assert.deepEqual(store.undoLastResize(), { tabId: 1, restoredWidth: 260 });
  assert.equal(store.get(1), 260);

  // Closing the tab prunes its width; reopening gets a new tab id with default width.
  store.prune(new Set([2, 3]));
  assert.equal(store.get(1), null);
  assert.equal(store.get(4), null);
});

test("tab template and CSS wire resize handles and sleeping Zzz indicator", () => {
  const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

  assert.match(html, /class="tab-resize-handle is-start" data-resize-edge="start"/);
  assert.match(html, /class="tab-resize-handle is-end" data-resize-edge="end"/);
  assert.match(html, /class="tab-sleep-badge"/);
  assert.match(html, /<div class="settings-toggle-row linux-appearance">/);
  assert.match(css, /\.tab-resize-handle\s*\{[\s\S]*?cursor:\s*col-resize;/);
  assert.match(css, /\.browser-tab\.has-custom-width:not\(\.is-pinned\)/);
  assert.match(css, /\.browser-tab\.is-unloaded \.tab-favicon/);
  assert.match(css, /\.tab-sleep-badge/);
});
