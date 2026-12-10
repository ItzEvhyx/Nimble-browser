export const PDF_ZOOM_STEPS = [75, 100, 125, 150, 175, 200] as const;
export const DEFAULT_PDF_ZOOM = 100;
export const MAX_PDF_RENDER_PAGES = 40;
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

function normalizeZoom(zoomPercent: number): number {
  if ((PDF_ZOOM_STEPS as readonly number[]).includes(zoomPercent)) {
    return zoomPercent;
  }
  return DEFAULT_PDF_ZOOM;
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
    zoomPercent: normalizeZoom(pos.zoomPercent),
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

  get(tabId: number, path: string, zoomPercent: number): PdfRenderCacheEntry<T> | undefined {
    const entry = this.entries.get(tabId);
    if (!entry || entry.path !== path || entry.zoomPercent !== zoomPercent) {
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
