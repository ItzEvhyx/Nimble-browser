import assert from "node:assert/strict";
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
