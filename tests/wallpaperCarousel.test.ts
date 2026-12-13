import test from "node:test";
import assert from "node:assert/strict";
import {
  CAROUSEL_CARD_STEP_RATIO,
  clampCarouselIndex,
  computeCardVisualState,
  computeCarouselMetrics,
  easeOutCubic,
  reconcileCenteredIndex,
} from "../src/wallpaperCarousel.ts";

test("computes 16:10 card metrics with 0.29x step and shrinks cleanly for small viewports", () => {
  const full = computeCarouselMetrics(620, 290);
  assert.ok(full.cardWidth >= 300 && full.cardWidth <= 368);
  assert.equal(full.cardHeight, Math.round((full.cardWidth * 10) / 16));
  assert.ok(Math.abs(full.cardStep - full.cardWidth * CAROUSEL_CARD_STEP_RATIO) < 1e-6);

  const small = computeCarouselMetrics(320, 180);
  assert.ok(small.cardWidth < full.cardWidth);
  assert.equal(small.cardHeight, Math.round((small.cardWidth * 10) / 16));
});

test("reproduces Serpantinum QML cardStack scales, tilt, stacking order, and dimming", () => {
  const metrics = computeCarouselMetrics(620, 290);

  const center = computeCardVisualState(2, 2, metrics);
  assert.equal(center.scaleX, 1);
  assert.equal(center.scaleY, 1);
  assert.equal(center.rotationDeg, 0);
  assert.equal(center.translateX, 0);
  assert.equal(center.translateY, 0);
  assert.equal(center.zIndex, 100);
  assert.equal(center.dimOpacity, 0);
  assert.equal(center.isCentered, true);

  const right1 = computeCardVisualState(3, 2, metrics);
  assert.ok(Math.abs(right1.scaleX - (0.88 - 0.035)) < 1e-6);
  assert.ok(Math.abs(right1.scaleY - (1 - 0.055)) < 1e-6);
  assert.equal(right1.rotationDeg, 4);
  assert.ok(right1.translateX > 0);
  assert.ok(right1.translateY > 0);
  assert.equal(right1.zIndex, 49);
  assert.ok(right1.dimOpacity > 0);

  const left2 = computeCardVisualState(0, 2, metrics);
  assert.ok(Math.abs(left2.scaleX - (0.88 - 0.07)) < 1e-6);
  assert.ok(Math.abs(left2.scaleY - (1 - 0.11)) < 1e-6);
  assert.equal(left2.rotationDeg, -8);
  assert.ok(left2.zIndex < right1.zIndex);

  const far = computeCardVisualState(10, 2, metrics);
  assert.equal(far.rotationDeg, 14);
  assert.equal(far.scaleX, 0.62);
  assert.equal(far.scaleY, 0.73);
});

test("eases with exact OutCubic and reconciles centered index on open, upload, and removal", () => {
  assert.equal(easeOutCubic(0), 0);
  assert.equal(easeOutCubic(1), 1);
  assert.ok(Math.abs(easeOutCubic(0.5) - 0.875) < 1e-6);

  assert.equal(clampCarouselIndex(-3, 4), 0);
  assert.equal(clampCarouselIndex(9, 4), 3);

  // Open centers applied custom wallpaper when present
  assert.equal(reconcileCenteredIndex(["a", "b", "c"], null, 0, "b", true), 1);
  // Otherwise centers first upload
  assert.equal(reconcileCenteredIndex(["a", "b", "c"], null, 0, null, true), 0);
  // Keeps browsed card when another card changes
  assert.equal(reconcileCenteredIndex(["a", "b", "c"], "c", 2, "a", false), 2);
  // Removing centered last card centers nearest remaining card
  assert.equal(reconcileCenteredIndex(["a", "b"], "c", 2, "a", false), 1);
  // Empty list returns 0
  assert.equal(reconcileCenteredIndex([], "a", 0, null, false), 0);
});
