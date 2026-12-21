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

const controls = new Set(document.querySelectorAll<HTMLElement>(".top-row .floating-glass"));
const observedSurfaces = new WeakSet<HTMLElement>();
const root = document.documentElement;
const wallpaper = document.getElementById("new-tab-wallpaper")!;
const lastOffsets = new WeakMap<HTMLElement, string>();
const lenses = new Map<HTMLElement, {
  canvas: HTMLCanvasElement;
  key: string;
  samples: Uint32Array;
  image: HTMLImageElement;
}>();
let pageImage: HTMLImageElement | null = null;

interface Source {
  image: HTMLImageElement;
  left: number;
  top: number;
  width: number;
  height: number;
}

function sourceBounds(): Source | null {
  if (root.dataset.dockedChrome === "true") return null;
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
  return { image: pageImage, width, height, left: -bleed, top: -bleed };
}

const buffer = document.createElement("canvas");
const context = buffer.getContext("2d", { willReadFrequently: true });
function paintLens(surface: HTMLElement, source: Source, x: number, y: number, width: number, height: number): void {
  if (!context || !width || !height) return;
  const liquid = root.dataset.glassStyle === "liquid-glass";
  const key = [width, height, liquid, x, y, source.left, source.top, source.width, source.height].join(",");
  const last = lenses.get(surface);
  if (last?.key === key && last.image === source.image) return;
  const canvas = last?.canvas ?? document.createElement("canvas");
  const output = canvas.getContext("2d");
  if (!output) return;
  const samples = last?.key === key ? last.samples : lensSamples(width, height, liquid);
  if (!last) {
    canvas.className = "glass-lens";
    canvas.setAttribute("aria-hidden", "true");
  }
  if (canvas.width !== width) canvas.width = width;
  if (canvas.height !== height) canvas.height = height;
  if (buffer.width !== width) buffer.width = width;
  if (buffer.height !== height) buffer.height = height;
  context.clearRect(0, 0, width, height);
  context.drawImage(source.image, source.left - x, source.top - y, source.width, source.height);
  const pixels = new Uint32Array(context.getImageData(0, 0, width, height).data.buffer);
  const result = output.createImageData(width, height);
  const dest = new Uint32Array(result.data.buffer);
  for (let i = 0; i < samples.length; i++) dest[i] = pixels[samples[i]];
  output.putImageData(result, 0, 0);
  if (!last) surface.prepend(canvas);
  lenses.set(surface, { canvas, samples, key, image: source.image });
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
  if (!source) {
    for (const { canvas } of lenses.values()) canvas.remove();
    lenses.clear();
    if (!root.hasAttribute("data-glass-backdrop")) return;
  }
  // Batch all reads before writes to prevent forced synchronous layout thrashing.
  const surfaces = document.querySelectorAll<HTMLElement>(GLASS_SURFACE_SELECTOR);
  const updates = [];
  for (const surface of surfaces) {
    if (!observedSurfaces.has(surface)) {
      observedSurfaces.add(surface);
      observer.observe(surface);
    }
    if (!controls.has(surface) && !pageImage) continue;
    const pos = surfacePosition(surface);
    if (!pos) continue;
    updates.push({ surface, ...pos });
  }
  for (const { surface, x, y, width, height } of updates) {
    const key = x + "," + y;
    if (lastOffsets.get(surface) !== key) {
      lastOffsets.set(surface, key);
      surface.style.setProperty("--glass-x", x + "px");
      surface.style.setProperty("--glass-y", y + "px");
    }
    if (source && controls.has(surface)) paintLens(surface, source, x, y, width, height);
  }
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
new MutationObserver(alignBackdrop).observe(wallpaper, { childList: true });
const changes = new MutationObserver(alignBackdrop);
changes.observe(root, { attributes: true, attributeFilter: ["data-glass-style", "data-docked-chrome"] });
changes.observe(document.body, { attributes: true, attributeFilter: ["data-internal-page"] });
alignBackdrop();
