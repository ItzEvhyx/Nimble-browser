import { lensSamples } from "./glassLens";

const GLASS_SURFACE_SELECTOR = [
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
].join(", ");

const MAX_LENS_DIMENSION = 480;
const controls = new Set(document.querySelectorAll<HTMLElement>(".top-row .floating-glass"));
const observedSurfaces = new WeakSet<HTMLElement>();
const root = document.documentElement;
const wallpaper = document.getElementById("new-tab-wallpaper")!;
const lastOffsets = new WeakMap<HTMLElement, string>();
const lenses = new Map<HTMLElement, {
  canvas: HTMLCanvasElement;
  key: string;
  sampleKey: string;
  samples: Uint32Array;
  image: HTMLImageElement;
}>();
let pageImage: HTMLImageElement | null = null;
let alignQueued = false;

interface Source {
  image: HTMLImageElement;
  left: number;
  top: number;
  width: number;
  height: number;
}

function sourceBounds(): Source | null {
  if (document.body.dataset.internalPage === "true") {
    const image = wallpaper.lastElementChild;
    if (!(image instanceof HTMLImageElement) || !image.naturalWidth) return null;
    const rect = wallpaper.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    // The New Tab wallpaper uses object-fit: cover.
    const scale = Math.max(rect.width / image.naturalWidth, rect.height / image.naturalHeight);
    const width = image.naturalWidth * scale;
    const height = image.naturalHeight * scale;
    return { image, width, height, left: rect.left + (rect.width - width) / 2, top: rect.top + (rect.height - height) / 2 };
  }
  if (!pageImage?.naturalWidth || !root.hasAttribute("data-glass-backdrop")) return null;
  const bleed = parseFloat(root.style.getPropertyValue("--glass-image-bleed"));
  const [width, height] = root.style.getPropertyValue("--glass-image-size").split(" ").map(parseFloat);
  if (!Number.isFinite(width) || !Number.isFinite(height) || !width || !height) return null;
  return { image: pageImage, width, height, left: -bleed, top: -bleed };
}

function removeLens(surface: HTMLElement): void {
  const existing = lenses.get(surface);
  if (!existing) return;
  existing.canvas.remove();
  lenses.delete(surface);
}

function surfaceBevelRadius(surface: HTMLElement, width: number, height: number, isControl: boolean): number | undefined {
  if (isControl) return undefined;
  const raw = parseFloat(getComputedStyle(surface).borderTopLeftRadius);
  const corner = Number.isFinite(raw) && raw > 0 ? raw : 18;
  return Math.min(Math.max(corner + 8, 22), 34, Math.min(width, height) / 2);
}

const buffer = document.createElement("canvas");
const context = buffer.getContext("2d", { willReadFrequently: true });
function paintLens(
  surface: HTMLElement,
  source: Source,
  x: number,
  y: number,
  width: number,
  height: number,
  isControl: boolean,
): void {
  if (!context || !width || !height) return;
  const liquid = root.dataset.glassStyle === "liquid-glass";
  const scale = Math.min(1, MAX_LENS_DIMENSION / Math.max(width, height));
  const cw = Math.max(2, Math.round(width * scale));
  const ch = Math.max(2, Math.round(height * scale));
  const logicalBevel = surfaceBevelRadius(surface, width, height, isControl);
  const bevel = logicalBevel !== undefined ? Math.max(2, Math.round(logicalBevel * scale)) : undefined;
  const sampleKey = [cw, ch, bevel ?? "pill", liquid].join(",");
  const key = [sampleKey, x, y, source.left, source.top, source.width, source.height].join(",");
  const last = lenses.get(surface);
  if (last?.key === key && last.image === source.image) return;
  const canvas = last?.canvas ?? document.createElement("canvas");
  const output = canvas.getContext("2d");
  if (!output) return;
  const samples = last?.sampleKey === sampleKey ? last.samples : lensSamples(cw, ch, liquid, bevel);
  if (!last) {
    canvas.className = "glass-lens";
    canvas.setAttribute("aria-hidden", "true");
  }
  if (canvas.width !== cw) canvas.width = cw;
  if (canvas.height !== ch) canvas.height = ch;
  if (buffer.width !== cw) buffer.width = cw;
  if (buffer.height !== ch) buffer.height = ch;
  context.clearRect(0, 0, cw, ch);
  context.drawImage(
    source.image,
    (source.left - x) * scale,
    (source.top - y) * scale,
    source.width * scale,
    source.height * scale,
  );
  const pixels = new Uint32Array(context.getImageData(0, 0, cw, ch).data.buffer);
  const result = output.createImageData(cw, ch);
  const dest = new Uint32Array(result.data.buffer);
  for (let i = 0; i < samples.length; i++) dest[i] = pixels[samples[i]];
  output.putImageData(result, 0, 0);
  if (!canvas.isConnected || canvas.parentElement !== surface) surface.prepend(canvas);
  lenses.set(surface, { canvas, samples, sampleKey, key, image: source.image });
}

function surfacePosition(surface: HTMLElement): { x: number; y: number; width: number; height: number } | null {
  if (surface.hidden) return null;
  if (surface instanceof HTMLDialogElement && !surface.open) return null;
  const width = surface.clientWidth;
  const height = surface.clientHeight;
  if (!width || !height) return null;

  // Layout offsets ignore the toolbar/panel slide animation for anchored chrome surfaces.
  if (controls.has(surface) || surface.classList.contains("sidebar-drawer") || surface.classList.contains("popup-panel")) {
    let x = surface.clientLeft;
    let y = surface.clientTop;
    for (let element = surface; element.offsetParent instanceof HTMLElement;) {
      const parent = element.offsetParent;
      x += element.offsetLeft + parent.clientLeft;
      y += element.offsetTop + parent.clientTop;
      element = parent;
    }
    return { x, y, width, height };
  }

  // Fixed popovers, dropdowns, toasts, and top-layer <dialog> modals use viewport coordinates.
  const rect = surface.getBoundingClientRect();
  if (!rect.width || !rect.height) return null;
  return {
    x: Math.round(rect.left + surface.clientLeft),
    y: Math.round(rect.top + surface.clientTop),
    width,
    height,
  };
}

export function alignBackdrop(): void {
  const source = sourceBounds();
  const docked = root.dataset.dockedChrome === "true";
  const liquid = root.dataset.glassStyle === "liquid-glass";
  if (!source) {
    for (const { canvas } of lenses.values()) canvas.remove();
    lenses.clear();
    if (!root.hasAttribute("data-glass-backdrop")) return;
  }
  // Batch all reads before writes to prevent forced synchronous layout thrashing.
  const surfaces = document.querySelectorAll<HTMLElement>(GLASS_SURFACE_SELECTOR);
  const activeLensSurfaces = new Set<HTMLElement>();
  const updates = [];
  for (const surface of surfaces) {
    if (!observedSurfaces.has(surface)) {
      observedSurfaces.add(surface);
      observer.observe(surface);
    }
    const isControl = controls.has(surface);
    const needsLensCheck = Boolean(source) && (isControl ? !docked : liquid);
    if (!isControl && !pageImage && !needsLensCheck) continue;
    const pos = surfacePosition(surface);
    if (!pos) continue;
    const scrollable = !isControl && surface.scrollHeight > surface.clientHeight + 4;
    const coveredBySource = Boolean(
      source &&
      pos.y + pos.height <= source.top + source.height + 8 &&
      pos.x + pos.width <= source.left + source.width + 8,
    );
    const shouldPaintLens = needsLensCheck && !scrollable && coveredBySource;
    updates.push({ surface, ...pos, isControl, shouldPaintLens });
  }
  for (const { surface, x, y, width, height, isControl, shouldPaintLens } of updates) {
    const key = x + "," + y;
    if (lastOffsets.get(surface) !== key) {
      lastOffsets.set(surface, key);
      surface.style.setProperty("--glass-x", x + "px");
      surface.style.setProperty("--glass-y", y + "px");
    }
    if (source && shouldPaintLens) {
      activeLensSurfaces.add(surface);
      paintLens(surface, source, x, y, width, height, isControl);
    }
  }
  for (const surface of Array.from(lenses.keys())) {
    if (!activeLensSurfaces.has(surface)) removeLens(surface);
  }
}

function scheduleAlign(): void {
  if (alignQueued) return;
  alignQueued = true;
  requestAnimationFrame(() => {
    alignQueued = false;
    alignBackdrop();
  });
}

// Reuse the native sampler's already blurred, throttled frame. No extra page snapshots.
window.addEventListener("nimble-glass-frame", () => {
  const url = root.style.getPropertyValue("--glass-image").match(/url\(["']?([^"')]+)["']?\)/)?.[1];
  pageImage = null;
  if (!url) return alignBackdrop();
  const image = new Image();
  pageImage = image;
  image.onload = () => { if (pageImage === image) alignBackdrop(); };
  image.onerror = () => {
    if (pageImage === image) {
      pageImage = null;
      alignBackdrop();
    }
  };
  image.src = url;
});
const observer = new ResizeObserver(alignBackdrop);
observer.observe(document.body);
observer.observe(wallpaper);
for (const surface of document.querySelectorAll<HTMLElement>(GLASS_SURFACE_SELECTOR)) {
  observedSurfaces.add(surface);
  observer.observe(surface);
}
new MutationObserver(scheduleAlign).observe(wallpaper, { childList: true });
const changes = new MutationObserver(scheduleAlign);
changes.observe(root, { attributes: true, attributeFilter: ["data-glass-style", "data-docked-chrome"] });
changes.observe(document.body, {
  attributes: true,
  subtree: true,
  attributeFilter: ["data-internal-page", "hidden", "open", "data-phase"],
});
alignBackdrop();
