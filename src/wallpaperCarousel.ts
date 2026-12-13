export const CAROUSEL_TRANSITION_MS = 460;
export const CAROUSEL_OPEN_TRAVEL_MS = 480;
export const CAROUSEL_OPEN_FADE_MS = 250;
export const CAROUSEL_CLOSE_MS = 250;
export const CAROUSEL_WHEEL_THROTTLE_MS = 140;
export const CAROUSEL_WHEEL_THRESHOLD = 40;
export const CAROUSEL_DRAG_CLICK_THRESHOLD_PX = 6;
export const CAROUSEL_CARD_STEP_RATIO = 0.29;

export interface CarouselMetrics {
  cardWidth: number;
  cardHeight: number;
  cardStep: number;
}

export interface CardVisualState {
  offset: number;
  distance: number;
  translateX: number;
  translateY: number;
  scaleX: number;
  scaleY: number;
  rotationDeg: number;
  zIndex: number;
  dimOpacity: number;
  isCentered: boolean;
}

export function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.max(min, Math.min(max, value));
}

/** Exact Qt Easing.OutCubic curve: 1 - (1 - t)^3 */
export function easeOutCubic(t: number): number {
  const c = clamp(t, 0, 1);
  return 1 - Math.pow(1 - c, 3);
}

/**
 * Computes responsive 16:10 center card dimensions and 0.29x cardStep
 * adapted from Serpantinum WallpaperPicker.qml (cardStack branch).
 */
export function computeCarouselMetrics(
  viewportWidth: number,
  viewportHeight: number,
): CarouselMetrics {
  const safeW = Math.max(220, Number.isFinite(viewportWidth) ? viewportWidth : 600);
  const safeH = Math.max(140, Number.isFinite(viewportHeight) ? viewportHeight : 280);
  const maxByWidth = safeW * 0.62;
  const maxByHeight = (safeH - 28) * (16 / 10);
  const cardWidth = Math.round(clamp(Math.min(368, maxByWidth, maxByHeight), 156, 368));
  const cardHeight = Math.round((cardWidth * 10) / 16);
  const cardStep = Math.max(1, cardWidth * CAROUSEL_CARD_STEP_RATIO);
  return { cardWidth, cardHeight, cardStep };
}

/**
 * Computes card geometry matching Serpantinum WallpaperPicker.qml cardStack:
 * - center card (d = 0): full size, flat, above neighbors
 * - side cards (d >= 1):
 *     widthScale  = max(0.62, 0.88 - 0.035 * d)
 *     heightScale = max(0.73, 1.0  - 0.055 * d)
 *     rotation    = clamp(-14, offset * 4, 14)
 *     yOffset     = min(d, 5) * 8px (scaled to modal card proportion)
 * Smoothly interpolates 0 < d < 1 so drags and mid-flight retargets stay continuous.
 */
export function computeCardVisualState(
  cardIndex: number,
  trackPosition: number,
  metrics: CarouselMetrics,
): CardVisualState {
  const offset = cardIndex - trackPosition;
  const d = Math.abs(offset);

  let scaleX: number;
  if (d <= 0.0001) {
    scaleX = 1;
  } else if (d < 1) {
    const atOne = Math.max(0.62, 0.88 - 0.035);
    scaleX = 1 + (atOne - 1) * d;
  } else {
    scaleX = Math.max(0.62, 0.88 - 0.035 * d);
  }

  const scaleY = Math.max(0.73, 1 - 0.055 * d);
  const rotationDeg = clamp(offset * 4, -14, 14);
  const uiScale = clamp(metrics.cardWidth / 460, 0.55, 1);
  const translateY = Math.min(d, 5) * 8 * uiScale;
  const translateX = offset * metrics.cardStep;

  const isCentered = d < 0.5;
  const zIndex = isCentered ? 100 : Math.max(1, 50 - Math.round(d));
  const dimOpacity = d <= 0.05 ? 0 : clamp(0.12 + d * 0.1, 0, 0.44);

  return {
    offset,
    distance: d,
    translateX,
    translateY,
    scaleX,
    scaleY,
    rotationDeg,
    zIndex,
    dimOpacity,
    isCentered,
  };
}

export function clampCarouselIndex(index: number, count: number): number {
  if (count <= 0) return 0;
  return Math.max(0, Math.min(count - 1, Math.round(index)));
}

/**
 * Resolves the centered card index after upload list changes (open, upload, remove, clear).
 */
export function reconcileCenteredIndex(
  uploadIds: readonly string[],
  previousCenteredId: string | null,
  previousCenteredIndex: number,
  appliedCustomId: string | null,
  preferApplied: boolean,
): number {
  if (uploadIds.length === 0) return 0;
  if (preferApplied && appliedCustomId) {
    const appliedIdx = uploadIds.indexOf(appliedCustomId);
    if (appliedIdx >= 0) return appliedIdx;
  }
  if (previousCenteredId) {
    const keptIdx = uploadIds.indexOf(previousCenteredId);
    if (keptIdx >= 0) return keptIdx;
  }
  return clampCarouselIndex(previousCenteredIndex, uploadIds.length);
}
