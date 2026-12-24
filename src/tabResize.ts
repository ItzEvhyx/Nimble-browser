export const MIN_CUSTOM_TAB_WIDTH = 100;
export const MAX_CUSTOM_TAB_WIDTH = 420;

export type TabResizeEdge = "start" | "end";

export interface TabWidthUndoEntry {
  tabId: number;
  previousWidth: number | null;
}

export function clampCustomTabWidth(width: number): number {
  if (!Number.isFinite(width)) return MIN_CUSTOM_TAB_WIDTH;
  return Math.round(Math.max(MIN_CUSTOM_TAB_WIDTH, Math.min(MAX_CUSTOM_TAB_WIDTH, width)));
}

export function computeResizedTabWidth(
  startWidth: number,
  deltaX: number,
  edge: TabResizeEdge,
): number {
  const signedDelta = edge === "start" ? -deltaX : deltaX;
  return clampCustomTabWidth(startWidth + signedDelta);
}

/**
 * Tracks per-tab manual width overrides in memory so custom widths persist
 * until the tab is closed (closing & reopening assigns a fresh tab id) or
 * undone immediately afterward with Ctrl+Z / Cmd+Z.
 */
export class TabWidthStore {
  private readonly widths = new Map<number, number>();
  private lastUndo: TabWidthUndoEntry | null = null;

  get(tabId: number): number | null {
    return this.widths.get(tabId) ?? null;
  }

  set(tabId: number, width: number): number {
    const clamped = clampCustomTabWidth(width);
    this.widths.set(tabId, clamped);
    return clamped;
  }

  commitResize(tabId: number, previousWidth: number | null, nextWidth: number): number {
    const clamped = clampCustomTabWidth(nextWidth);
    if (previousWidth !== null && clamped === previousWidth) {
      return clamped;
    }
    this.widths.set(tabId, clamped);
    this.lastUndo = { tabId, previousWidth };
    return clamped;
  }

  hasPendingUndo(): boolean {
    return this.lastUndo !== null;
  }

  undoLastResize(): { tabId: number; restoredWidth: number | null } | null {
    const entry = this.lastUndo;
    if (!entry) return null;
    this.lastUndo = null;
    if (entry.previousWidth === null) {
      this.widths.delete(entry.tabId);
    } else {
      this.widths.set(entry.tabId, entry.previousWidth);
    }
    return { tabId: entry.tabId, restoredWidth: entry.previousWidth };
  }

  clearUndo(): void {
    this.lastUndo = null;
  }

  clearTab(tabId: number): void {
    this.widths.delete(tabId);
    if (this.lastUndo?.tabId === tabId) {
      this.lastUndo = null;
    }
  }

  prune(liveTabIds: ReadonlySet<number>): void {
    for (const id of Array.from(this.widths.keys())) {
      if (!liveTabIds.has(id)) {
        this.widths.delete(id);
      }
    }
    if (this.lastUndo && !liveTabIds.has(this.lastUndo.tabId)) {
      this.lastUndo = null;
    }
  }
}
