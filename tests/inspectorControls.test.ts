import assert from "node:assert/strict";
import { test } from "node:test";
import { viewportPreset, VIEWPORT_PRESETS } from "../src/inspectorControls.ts";

test("recognizes the device preset in both orientations and leaves edited dimensions custom", () => {
  for (const { id, width, height } of VIEWPORT_PRESETS) {
    assert.equal(viewportPreset({ width, height }), id);
    assert.equal(viewportPreset({ width: height, height: width }), id);
  }
  assert.equal(viewportPreset({ width: 390, height: 900 }), "custom");
});
