export const PDF_ZOOM_STEPS = [50, 75, 100, 125, 150, 175, 200, 250, 300] as const;
export const MIN_PDF_ZOOM = PDF_ZOOM_STEPS[0];
export const MAX_PDF_ZOOM = PDF_ZOOM_STEPS[PDF_ZOOM_STEPS.length - 1];
export const DEFAULT_PDF_ZOOM = 100;
export const BASE_PDF_DISPLAY_DPI = 112;
export const MIN_PDF_RENDER_DPI = 72;
export const MAX_PDF_RENDER_DPI = 300;
export const MAX_PDF_RENDER_PAGES = 2000;
export const MAX_CACHED_PDF_DOCS = 4;
export const MAX_PDF_PATH_HISTORY = 64;

export interface PdfReadingPosition {
  path: string;
  page: number;
  scrollTop: number;
  scrollLeft: number;
  pageOffsetRatio: number;
  zoomPercent: number;
  viewportWidth: number;
}

export interface PdfFrameMetric {
  page: number;
  top: number;
  bottom: number;
  left?: number;
  right?: number;
}

export interface PdfZoomAnchor {
  page: number;
  pageRatioY: number;
  pageRatioX: number;
  anchorOffsetY: number;
  anchorOffsetX: number;
}

export interface PdfRenderCacheEntry<T> {
  tabId: number;
  path: string;
  zoomPercent: number;
  renderedPages: number;
  targetPages: number;
  complete: boolean;
  objectUrls: string[];
  container: T;
}

function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.max(min, Math.min(max, value));
}

export function clampPdfZoom(zoomPercent: number): number {
  if (!Number.isFinite(zoomPercent) || zoomPercent <= 0) {
    return DEFAULT_PDF_ZOOM;
  }
  return Math.round(clamp(zoomPercent, MIN_PDF_ZOOM, MAX_PDF_ZOOM) * 100) / 100;
}

export function formatPdfZoomPercent(zoomPercent: number): number {
  return Math.round(clampPdfZoom(zoomPercent));
}

export function formatPdfFileUrl(rawPath: string): string {
  const trimmed = rawPath.trim();
  if (!trimmed) return "";
  if (/^file:\/\//i.test(trimmed)) return trimmed;

  const encodeSegment = (segment: string): string =>
    segment
      .replace(/%/g, "%25")
      .replace(/#/g, "%23")
      .replace(/\?/g, "%3F")
      .replace(/ /g, "%20")
      .replace(/[\x00-\x1f\x7f"<>\\^`{|}]/g, (ch) => encodeURIComponent(ch));

  let normalized = trimmed;
  if (/^\\\\\?\\UNC\\/i.test(normalized)) {
    normalized = `\\\\${normalized.slice(8)}`;
  } else if (normalized.startsWith("\\\\?\\")) {
    normalized = normalized.slice(4);
  }

  if (normalized.startsWith("\\\\")) {
    const rest = normalized.slice(2).replace(/\\/g, "/");
    const slashIdx = rest.indexOf("/");
    if (slashIdx === -1) {
      return `file://${rest}`;
    }
    const host = rest.slice(0, slashIdx);
    const tail = rest
      .slice(slashIdx + 1)
      .split("/")
      .map(encodeSegment)
      .join("/");
    return `file://${host}/${tail}`;
  }

  if (/^[a-zA-Z]:[\\/]/.test(normalized)) {
    const drive = normalized.slice(0, 2);
    const tail = normalized
      .slice(2)
      .replace(/\\/g, "/")
      .replace(/^\/+/, "")
      .split("/")
      .map(encodeSegment)
      .join("/");
    return `file:///${drive}/${tail}`;
  }

  const posix = normalized.replace(/\\/g, "/");
  const leading = posix.startsWith("/") ? posix.slice(1) : posix;
  const encoded = leading.split("/").map(encodeSegment).join("/");
  return `file:///${encoded}`;
}

export function stepPdfZoom(
  currentZoom: number,
  action: "in" | "out" | "reset",
): number {
  if (action === "reset") {
    return DEFAULT_PDF_ZOOM;
  }
  const normalized = clampPdfZoom(currentZoom);
  const eps = 0.25;
  if (action === "in") {
    for (const step of PDF_ZOOM_STEPS) {
      if (step > normalized + eps) {
        return step;
      }
    }
    return MAX_PDF_ZOOM;
  }
  for (let i = PDF_ZOOM_STEPS.length - 1; i >= 0; i -= 1) {
    if (PDF_ZOOM_STEPS[i] < normalized - eps) {
      return PDF_ZOOM_STEPS[i];
    }
  }
  return MIN_PDF_ZOOM;
}

export function computePinchZoomPercent(startZoom: number, scale: number): number {
  const safeStart = clampPdfZoom(startZoom);
  if (!Number.isFinite(scale) || scale <= 0) {
    return safeStart;
  }
  return clampPdfZoom(safeStart * scale);
}

export function computeWheelZoomPercent(currentZoom: number, deltaY: number): number {
  const safeCurrent = clampPdfZoom(currentZoom);
  if (!Number.isFinite(deltaY) || Math.abs(deltaY) < 0.01) {
    return safeCurrent;
  }
  const clampedDelta = clamp(deltaY, -120, 120);
  const factor = Math.exp(-clampedDelta * 0.0022);
  return clampPdfZoom(safeCurrent * factor);
}

export function computePdfRenderDpi(
  zoomPercent: number,
  devicePixelRatio = 1,
): number {
  const safeZoom = clampPdfZoom(zoomPercent);
  const dpr = clamp(
    Number.isFinite(devicePixelRatio) && devicePixelRatio > 0 ? devicePixelRatio : 1,
    1,
    2,
  );
  // Supersample slightly on 1x displays so small PDF text stays crisp.
  const supersample = dpr < 1.25 ? 1.2 : dpr;
  const raw = Math.round(BASE_PDF_DISPLAY_DPI * (safeZoom / 100) * supersample);
  return Math.round(clamp(raw, MIN_PDF_RENDER_DPI, MAX_PDF_RENDER_DPI));
}

export function computePdfPageRenderOrder(
  targetPages: number,
  focusPage = 1,
): number[] {
  const total = Math.max(0, Math.floor(targetPages));
  if (total === 0) return [];
  const center = Math.floor(clamp(focusPage, 1, total));
  const order: number[] = [center];
  for (let offset = 1; order.length < total; offset += 1) {
    const next = center + offset;
    const prev = center - offset;
    if (next <= total) order.push(next);
    if (prev >= 1) order.push(prev);
  }
  return order;
}

export function computePdfVisibleWindowOrder(
  targetPages: number,
  focusPage = 1,
  radius = 2,
): number[] {
  const total = Math.max(0, Math.floor(targetPages));
  if (total === 0) return [];
  const center = Math.floor(clamp(focusPage, 1, total));
  const safeRadius = Math.max(0, Math.floor(radius));
  const order: number[] = [center];
  for (let offset = 1; offset <= safeRadius; offset += 1) {
    const next = center + offset;
    const prev = center - offset;
    if (next <= total) order.push(next);
    if (prev >= 1) order.push(prev);
  }
  return order;
}

export function normalizePdfPosition(
  pos: PdfReadingPosition,
  pageCount?: number,
): PdfReadingPosition {
  const maxPage = pageCount !== undefined ? Math.max(1, Math.floor(pageCount)) : Number.MAX_SAFE_INTEGER;
  return {
    path: pos.path,
    page: Math.floor(clamp(pos.page, 1, maxPage)),
    scrollTop: Math.max(0, Number.isFinite(pos.scrollTop) ? pos.scrollTop : 0),
    scrollLeft: Math.max(0, Number.isFinite(pos.scrollLeft) ? pos.scrollLeft : 0),
    pageOffsetRatio: clamp(pos.pageOffsetRatio, 0, 0.99),
    zoomPercent: clampPdfZoom(pos.zoomPercent),
    viewportWidth: Math.max(0, Number.isFinite(pos.viewportWidth) ? pos.viewportWidth : 0),
  };
}

export function createDefaultPdfPosition(path: string): PdfReadingPosition {
  return {
    path,
    page: 1,
    scrollTop: 0,
    scrollLeft: 0,
    pageOffsetRatio: 0,
    zoomPercent: DEFAULT_PDF_ZOOM,
    viewportWidth: 0,
  };
}

export function computeVisiblePdfPage(
  frames: readonly PdfFrameMetric[],
  viewportTop: number,
  viewportHeight: number,
): { page: number; pageOffsetRatio: number } | null {
  if (viewportHeight <= 0 || frames.length === 0) return null;
  const midY = viewportTop + viewportHeight * 0.35;

  let chosen = frames[frames.length - 1];
  for (const frame of frames) {
    if (frame.bottom >= midY) {
      chosen = frame;
      break;
    }
  }

  if (!Number.isFinite(chosen.page) || chosen.page < 1) return null;
  const frameHeight = Math.max(1, chosen.bottom - chosen.top);
  const pageOffsetRatio = clamp((viewportTop - chosen.top) / frameHeight, 0, 0.99);
  return {
    page: Math.floor(chosen.page),
    pageOffsetRatio,
  };
}

export function computeZoomAnchorFromFrames(
  frames: readonly PdfFrameMetric[],
  viewportTop: number,
  viewportLeft: number,
  viewportHeight: number,
  viewportWidth: number,
  anchorOffsetX?: number,
  anchorOffsetY?: number,
): PdfZoomAnchor | null {
  if (viewportHeight <= 0 || viewportWidth <= 0 || frames.length === 0) {
    return null;
  }
  const offsetX = clamp(
    anchorOffsetX !== undefined && Number.isFinite(anchorOffsetX)
      ? anchorOffsetX
      : viewportWidth / 2,
    0,
    viewportWidth,
  );
  const offsetY = clamp(
    anchorOffsetY !== undefined && Number.isFinite(anchorOffsetY)
      ? anchorOffsetY
      : viewportHeight * 0.35,
    0,
    viewportHeight,
  );

  const probeY = viewportTop + offsetY;
  const probeX = viewportLeft + offsetX;

  let chosen = frames[frames.length - 1];
  for (const frame of frames) {
    if (frame.bottom >= probeY) {
      chosen = frame;
      break;
    }
  }

  if (!Number.isFinite(chosen.page) || chosen.page < 1) return null;
  const frameHeight = Math.max(1, chosen.bottom - chosen.top);
  const frameLeft = chosen.left ?? viewportLeft;
  const frameRight = chosen.right ?? frameLeft + viewportWidth;
  const frameWidth = Math.max(1, frameRight - frameLeft);

  return {
    page: Math.floor(chosen.page),
    pageRatioY: clamp((probeY - chosen.top) / frameHeight, -0.5, 1.5),
    pageRatioX: clamp((probeX - frameLeft) / frameWidth, -0.5, 1.5),
    anchorOffsetY: offsetY,
    anchorOffsetX: offsetX,
  };
}

export function computeAnchoredScrollPosition(
  newFrameTopInScroll: number,
  newFrameLeftInScroll: number,
  newFrameHeight: number,
  newFrameWidth: number,
  anchor: PdfZoomAnchor,
): { scrollTop: number; scrollLeft: number } {
  const safeHeight = Math.max(1, newFrameHeight);
  const safeWidth = Math.max(1, newFrameWidth);
  const scrollTop = Math.max(
    0,
    Math.round(newFrameTopInScroll + safeHeight * anchor.pageRatioY - anchor.anchorOffsetY),
  );
  const scrollLeft = Math.max(
    0,
    Math.round(newFrameLeftInScroll + safeWidth * anchor.pageRatioX - anchor.anchorOffsetX),
  );
  return { scrollTop, scrollLeft };
}

export function computeTargetScrollTopForPage(
  frameTopInScrollContent: number,
  frameHeight: number,
  pageOffsetRatio: number,
  paddingTop = 24,
): number {
  const ratio = clamp(pageOffsetRatio, 0, 0.99);
  if (ratio <= 0.001) {
    return Math.max(0, Math.round(frameTopInScrollContent - paddingTop));
  }
  return Math.max(0, Math.round(frameTopInScrollContent + Math.max(0, frameHeight) * ratio));
}

export class PdfSessionStore {
  private readonly tabPositions = new Map<number, PdfReadingPosition>();
  private readonly pathPositions = new Map<string, PdfReadingPosition>();
  private readonly maxPathHistory: number;

  constructor(maxPathHistory = MAX_PDF_PATH_HISTORY) {
    this.maxPathHistory = Math.max(1, maxPathHistory);
  }

  getOrCreate(tabId: number, path: string, pageCount: number): PdfReadingPosition {
    const existing = this.tabPositions.get(tabId);
    if (existing && existing.path === path) {
      const normalized = normalizePdfPosition(existing, pageCount);
      this.tabPositions.set(tabId, normalized);
      return { ...normalized };
    }

    const fromPath = this.pathPositions.get(path);
    if (fromPath) {
      this.touchPath(path, fromPath);
      const restored = normalizePdfPosition(fromPath, pageCount);
      this.tabPositions.set(tabId, restored);
      return { ...restored };
    }

    const fresh = createDefaultPdfPosition(path);
    this.tabPositions.set(tabId, fresh);
    this.touchPath(path, fresh);
    return { ...fresh };
  }

  save(tabId: number, position: PdfReadingPosition, pageCount?: number): PdfReadingPosition {
    const normalized = normalizePdfPosition(position, pageCount);
    this.tabPositions.set(tabId, normalized);
    this.touchPath(normalized.path, normalized);
    return { ...normalized };
  }

  getForTab(tabId: number): PdfReadingPosition | undefined {
    const pos = this.tabPositions.get(tabId);
    return pos ? { ...pos } : undefined;
  }

  pruneClosedTabs(openTabIds: ReadonlySet<number>): number[] {
    const pruned: number[] = [];
    for (const tabId of this.tabPositions.keys()) {
      if (!openTabIds.has(tabId)) {
        this.tabPositions.delete(tabId);
        pruned.push(tabId);
      }
    }
    return pruned;
  }

  private touchPath(path: string, position: PdfReadingPosition): void {
    this.pathPositions.delete(path);
    this.pathPositions.set(path, { ...position });
    while (this.pathPositions.size > this.maxPathHistory) {
      const oldestKey = this.pathPositions.keys().next().value;
      if (oldestKey === undefined) break;
      this.pathPositions.delete(oldestKey);
    }
  }
}

export class PdfRenderCache<T> {
  private readonly entries = new Map<number, PdfRenderCacheEntry<T>>();
  private readonly maxEntries: number;

  constructor(maxEntries = MAX_CACHED_PDF_DOCS) {
    this.maxEntries = Math.max(1, maxEntries);
  }

  get(tabId: number, path: string, zoomPercent?: number): PdfRenderCacheEntry<T> | undefined {
    const entry = this.entries.get(tabId);
    if (
      !entry ||
      entry.path !== path ||
      (zoomPercent !== undefined && entry.zoomPercent !== zoomPercent)
    ) {
      return undefined;
    }
    // Refresh LRU order.
    this.entries.delete(tabId);
    this.entries.set(tabId, entry);
    return entry;
  }

  set(
    entry: PdfRenderCacheEntry<T>,
    onEvict: (evicted: PdfRenderCacheEntry<T>) => void,
  ): void {
    const replaced = this.entries.get(entry.tabId);
    if (replaced && replaced !== entry) {
      this.entries.delete(entry.tabId);
      onEvict(replaced);
    }
    this.entries.delete(entry.tabId);
    this.entries.set(entry.tabId, entry);

    while (this.entries.size > this.maxEntries) {
      let evictedKey: number | undefined;
      for (const candidateKey of this.entries.keys()) {
        if (candidateKey !== entry.tabId) {
          evictedKey = candidateKey;
          break;
        }
      }
      if (evictedKey === undefined) break;
      const evicted = this.entries.get(evictedKey);
      this.entries.delete(evictedKey);
      if (evicted) onEvict(evicted);
    }
  }

  evictTab(tabId: number, onEvict: (evicted: PdfRenderCacheEntry<T>) => void): void {
    const existing = this.entries.get(tabId);
    if (!existing) return;
    this.entries.delete(tabId);
    onEvict(existing);
  }

  pruneClosedTabs(
    openTabIds: ReadonlySet<number>,
    onEvict: (evicted: PdfRenderCacheEntry<T>) => void,
  ): void {
    for (const [tabId, entry] of [...this.entries.entries()]) {
      if (!openTabIds.has(tabId)) {
        this.entries.delete(tabId);
        onEvict(entry);
      }
    }
  }

  size(): number {
    return this.entries.size;
  }
}
