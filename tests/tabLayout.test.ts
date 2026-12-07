import assert from "node:assert/strict";
import { test } from "node:test";
import { promptForVerticalTabs, splitPanes } from "../src/tabLayout.ts";

test("offers vertical tabs at ten, including restored sessions, and respects a prior answer", () => {
  assert.equal(promptForVerticalTabs(9, false, false), false);
  assert.equal(promptForVerticalTabs(10, false, false), true);
  assert.equal(promptForVerticalTabs(15, false, false), true);
  assert.equal(promptForVerticalTabs(10, true, false), false);
  assert.equal(promptForVerticalTabs(11, false, true), false);
});

test("uses the same divider and minimum pane width as the native layout", () => {
  const content = { x: 164, y: 48, width: 476, height: 372 };
  const [left, right] = splitPanes(content, 0.9);
  assert.deepEqual(left, { ...content, width: 288 });
  assert.deepEqual(right, { ...content, x: 460, width: 180 });
});
