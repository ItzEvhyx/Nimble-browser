import { invoke } from "@tauri-apps/api/core";
import { formatBytes } from "./overlayCoordinator";
import type { BrowserTab, LogicalRect, ShellSnapshot, TabHoverPreviewData } from "./types";

const HOVER_DELAY_MS = 350;
const CARD_WIDTH = 304;
const EDGE_GAP = 8;

interface HoverTarget {
  token: number;
  id: number;
  anchor: HTMLElement;
  url: string;
  isUnloaded: boolean;
  vertical: boolean;
}

export function createTabHoverPreview(options: {
  state: () => ShellSnapshot | null;
  canShow: () => boolean;
  onStateChange: () => void;
}) {
  const card = document.getElementById("tab-hover-preview")!;
  const title = card.querySelector<HTMLElement>(".tab-preview-title")!;
  const domain = card.querySelector<HTMLElement>(".tab-preview-domain")!;
  const thumbnail = card.querySelector<HTMLImageElement>(".tab-preview-image")!;
  const placeholder = card.querySelector<HTMLElement>(".tab-preview-placeholder")!;
  const placeholderText = card.querySelector<HTMLElement>(".tab-preview-placeholder-text")!;
  const memory = card.querySelector<HTMLElement>(".tab-preview-memory")!;
  const memoryText = card.querySelector<HTMLElement>(".tab-preview-memory-value")!;
  let target: HoverTarget | null = null;
  let timer = 0;
  let nextToken = 0;

  function close(notify = true): void {
    window.clearTimeout(timer);
    const wasTracking = target !== null;
    target = null;
    if (!card.hidden) {
      card.hidden = true;
      thumbnail.removeAttribute("src");
    }
    if (wasTracking && notify) options.onStateChange();
  }

  function matchingTab(state: ShellSnapshot | null): BrowserTab | undefined {
    if (!target || !state || !target.anchor.isConnected || !options.canShow()
      || (state.preferences.tabHoverPreviews ?? true) === false
      || state.preferences.verticalTabs !== target.vertical) return;
    const tab = state.tabs.find((tab) => tab.id === target!.id);
    if (tab?.url === target.url && tab.isUnloaded === target.isUnloaded) return tab;
  }

  function renderIdentity(tab: BrowserTab): void {
    title.textContent = tab.title || (tab.pageKind === "web" ? tab.url : "New tab");
    let site = "Nimble";
    if (tab.pageKind === "web") {
      try {
        const url = new URL(tab.url);
        site = url.host || url.protocol.replace(":", "");
      } catch {
        site = tab.url;
      }
    }
    domain.textContent = tab.isUnloaded ? `${site} · Sleeping` : site;
  }

  function position(state: ShellSnapshot, anchor: HTMLElement): boolean {
    const rect = anchor.getBoundingClientRect();
    if (!rect.width || !rect.height) return false;
    const { width, height } = state.viewport;
    const vertical = state.preferences.verticalTabs;
    const left = vertical ? rect.right + EDGE_GAP : rect.left;
    const availableWidth = vertical ? width - left - EDGE_GAP : width - 2 * EDGE_GAP;
    const cardWidth = Math.min(CARD_WIDTH, availableWidth);
    const maxHeight = height - (vertical ? 2 * EDGE_GAP : rect.bottom + 2 * EDGE_GAP);
    if (cardWidth < 140 || maxHeight < 95) return false;
    card.style.width = `${cardWidth}px`;
    card.style.maxHeight = `${maxHeight}px`;
    card.style.left = `${Math.max(EDGE_GAP, Math.min(left, width - cardWidth - EDGE_GAP))}px`;
    const top = vertical ? Math.min(rect.top, height - card.offsetHeight - EDGE_GAP) : rect.bottom + EDGE_GAP;
    card.style.top = `${Math.max(EDGE_GAP, top)}px`;
    return true;
  }

  function showPlaceholder(tab: BrowserTab, loading: boolean): void {
    thumbnail.hidden = true;
    thumbnail.removeAttribute("src");
    placeholder.hidden = false;
    placeholderText.textContent = tab.isUnloaded
      ? "Sleeping tab"
      : tab.pageKind !== "web"
        ? tab.title
        : loading ? "Loading preview…" : "Preview unavailable";
  }

  async function show(hover: HoverTarget): Promise<void> {
    if (target !== hover) return;
    const state = options.state();
    const tab = matchingTab(state);
    if (!state || !tab) {
      close();
      return;
    }
    const includeMemory = state.preferences.tabHoverPreviewMemory ?? true;
    renderIdentity(tab);
    showPlaceholder(tab, true);
    memory.hidden = !includeMemory;
    memoryText.textContent = tab.isUnloaded ? "Sleeping" : tab.pageKind !== "web" ? "Shared with browser" : "Measuring…";
    card.dataset.orientation = hover.vertical ? "vertical" : "horizontal";
    card.hidden = false;
    if (!position(state, hover.anchor)) {
      close();
      return;
    }
    options.onStateChange();
    try {
      const data = await invoke<TabHoverPreviewData>("get_tab_hover_preview", {
        tabId: hover.id,
        includeThumbnail: true,
        includeMemory,
      });
      if (target !== hover || !matchingTab(options.state()) || data.tabId !== hover.id) return;
      if (data.thumbnailDataUrl) {
        thumbnail.src = data.thumbnailDataUrl;
        thumbnail.hidden = false;
        placeholder.hidden = true;
      } else {
        showPlaceholder(tab, false);
      }
      if (data.memoryBytes !== null) {
        const estimated = data.memoryIsEstimated || data.memorySharedTabs > 1;
        memoryText.textContent = `${estimated ? "~" : ""}${formatBytes(data.memoryBytes)}`;
        if (data.memorySharedTabs > 1) memoryText.textContent += " (shared)";
      } else if (tab.pageKind === "web" && !data.isSleeping) {
        memoryText.textContent = "Unavailable";
      }
    } catch {
      if (target !== hover) return;
      showPlaceholder(tab, false);
      if (tab.pageKind === "web" && !tab.isUnloaded) memoryText.textContent = "Unavailable";
    }
  }

  function enter(id: number, anchor: HTMLElement, event: PointerEvent): void {
    close();
    const state = options.state();
    if (!state || event.pointerType === "touch" || event.buttons !== 0
      || !(state.preferences.tabHoverPreviews ?? true) || !options.canShow()) return;
    const tab = state.tabs.find((tab) => tab.id === id);
    if (!tab) return;
    const hover = { token: ++nextToken, id, anchor, url: tab.url, isUnloaded: tab.isUnloaded, vertical: state.preferences.verticalTabs };
    target = hover;
    options.onStateChange();
    timer = window.setTimeout(() => void show(hover), HOVER_DELAY_MS);
  }

  function update(): boolean {
    if (!target) return false;
    const tab = matchingTab(options.state());
    if (!tab) {
      close(false);
      return true;
    }
    if (!card.hidden) renderIdentity(tab);
    return false;
  }

  return {
    enter, close, update,
    isOpen: () => !card.hidden,
    tracking: (): { token: number; anchor: LogicalRect } | null => {
      if (!target) return null;
      const rect = target.anchor.getBoundingClientRect();
      return { token: target.token, anchor: { x: rect.left, y: rect.top, width: rect.width, height: rect.height } };
    },
    dismissNative: (token: number) => {
      if (target?.token === token) close();
    },
  };
}
