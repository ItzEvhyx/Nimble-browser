import "@fontsource/montserrat/400.css";
import "@fontsource/montserrat/600.css";
import "@fontsource/montserrat/700.css";
import "./styles.css";
import { alignBackdrop } from "./glassBackdrop";

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import addIconUrl from "./assets/icons/add.svg";
import backIconUrl from "./assets/icons/back.svg";
import clockIconUrl from "./assets/icons/clock.svg";
import downloadIconUrl from "./assets/icons/download.svg";
import forwardIconUrl from "./assets/icons/forward.svg";
import gearIconUrl from "./assets/icons/gear.svg";
import menuDownloadIconUrl from "./assets/icons/menu-download.svg";
import menuIconUrl from "./assets/icons/menu.svg";
import minusIconUrl from "./assets/icons/minus.svg";
import plusIconUrl from "./assets/icons/plus.svg";
import puzzleIconUrl from "./assets/icons/puzzle.svg";
import reloadIconUrl from "./assets/icons/reload.svg";
import searchIconUrl from "./assets/icons/search.svg";
import sidebarIconUrl from "./assets/icons/sidebar.svg";
import stopIconUrl from "./assets/icons/stop.svg";
import { DrawerController } from "./drawerController";
import {
  classifyDownloadFileKind,
  computeDetachSide,
  computeTabDropIndex,
  describeDownloadStatus,
  extractOriginLabel,
  formatBytes,
  formatEta,
  formatSpeed,
  groupDownloadsByDate,
  type DownloadFileKind,
  type TabSlotRect,
} from "./overlayCoordinator";
import type {
  ActiveOverlay,
  ConnectionSecurity,
  DetachSide,
  DownloadRecord,
  FocusDirective,
  LogicalRect,
  ShellPage,
  ShellSnapshot,
  TabPageKind,
} from "./types";

const toolsScrimEl = document.getElementById("tools-scrim") as HTMLElement;
const topRowEl = document.getElementById("top-row") as HTMLElement;
const sidebarToggleBtn = document.getElementById("btn-sidebar-toggle") as HTMLButtonElement;
const downloadsBtn = document.getElementById("btn-downloads") as HTMLButtonElement;
const downloadsProgressFill = document.getElementById("downloads-progress-fill") as HTMLElement;
const extensionsBtn = document.getElementById("btn-extensions") as HTMLButtonElement;
const menuBtn = document.getElementById("btn-menu") as HTMLButtonElement;
const omniboxPill = document.getElementById("omnibox-pill") as HTMLElement;
const backBtn = document.getElementById("btn-back") as HTMLButtonElement;
const forwardBtn = document.getElementById("btn-forward") as HTMLButtonElement;
const reloadBtn = document.getElementById("btn-reload") as HTMLButtonElement;
const reloadIcon = document.getElementById("icon-reload") as HTMLImageElement;
const addressForm = document.getElementById("address-form") as HTMLFormElement;
const addressInput = document.getElementById("address-input") as HTMLInputElement;
const connectionBadge = document.getElementById("connection-badge") as HTMLElement;
const loadProgressBar = document.getElementById("load-progress-bar") as HTMLElement;

const tabBarEl = document.querySelector(".tab-bar") as HTMLElement;
const tabStrip = document.getElementById("tab-strip") as HTMLDivElement;
const tabTemplate = document.getElementById("tab-template") as HTMLTemplateElement;
const newTabBtn = document.getElementById("btn-new-tab") as HTMLButtonElement;
const dragArea = document.getElementById("window-drag") as HTMLElement;
const tabDetachIndicator = document.getElementById("tab-detach-indicator") as HTMLElement;

const newTabStage = document.getElementById("new-tab-stage") as HTMLElement;
const newTabWallpaper = document.getElementById("new-tab-wallpaper") as HTMLImageElement;
const wallpaperPicker = document.getElementById("wallpaper-picker") as HTMLElement;
const prevWallpaperBtn = document.getElementById("previous-wallpaper") as HTMLButtonElement;
const nextWallpaperBtn = document.getElementById("next-wallpaper") as HTMLButtonElement;
const wallpaperNumber = document.getElementById("wallpaper-number") as HTMLOutputElement;

const downloadsPageStage = document.getElementById("downloads-page-stage") as HTMLElement;
const downloadsSearchInput = document.getElementById("downloads-search-input") as HTMLInputElement;
const clearAllDownloadsBtn = document.getElementById("btn-clear-all-downloads") as HTMLButtonElement;
const downloadsPageGroups = document.getElementById("downloads-page-groups") as HTMLElement;
const downloadsPageEmpty = document.getElementById("downloads-page-empty") as HTMLElement;
const downloadsPageEmptyTitle = document.getElementById("downloads-page-empty-title") as HTMLElement;
const downloadsPageEmptyCopy = document.getElementById("downloads-page-empty-copy") as HTMLElement;

const pdfViewerStage = document.getElementById("pdf-viewer-stage") as HTMLElement;
const pdfViewerFilename = document.getElementById("pdf-viewer-filename") as HTMLElement;
const pdfPrevPageBtn = document.getElementById("pdf-prev-page") as HTMLButtonElement;
const pdfNextPageBtn = document.getElementById("pdf-next-page") as HTMLButtonElement;
const pdfPageIndicator = document.getElementById("pdf-page-indicator") as HTMLElement;
const pdfZoomOutBtn = document.getElementById("pdf-zoom-out") as HTMLButtonElement;
const pdfZoomInBtn = document.getElementById("pdf-zoom-in") as HTMLButtonElement;
const pdfZoomLabel = document.getElementById("pdf-zoom-label") as HTMLElement;
const pdfOpenExternalBtn = document.getElementById("pdf-open-external") as HTMLButtonElement;
const pdfViewport = document.getElementById("pdf-viewport") as HTMLElement;
const pdfPagesContainer = document.getElementById("pdf-pages-container") as HTMLElement;
const pdfStatusBanner = document.getElementById("pdf-status-banner") as HTMLElement;

const sidebarDrawerEl = document.getElementById("nimble-sidebar-drawer") as HTMLElement;
const popupPanelEl = document.getElementById("popup-panel") as HTMLElement;
const viewDownloads = document.getElementById("view-downloads") as HTMLElement;
const viewExtensions = document.getElementById("view-extensions") as HTMLElement;
const viewMenu = document.getElementById("view-menu") as HTMLElement;
const downloadsList = document.getElementById("downloads-list") as HTMLElement;
const downloadsEmpty = document.getElementById("downloads-empty") as HTMLElement;
const closeDownloadsBtn = document.getElementById("btn-close-downloads") as HTMLButtonElement;
const fullDownloadsBtn = document.getElementById("btn-full-downloads") as HTMLButtonElement;

const downloadDetailsPopup = document.getElementById("download-details-popup") as HTMLElement;
const closeDownloadDetailsBtn = document.getElementById(
  "btn-close-download-details",
) as HTMLButtonElement;
const detailFilenameEl = document.getElementById("detail-filename") as HTMLElement;
const detailProgressFillEl = document.getElementById("detail-progress-fill") as HTMLElement;
const detailProgressPctEl = document.getElementById("detail-progress-pct") as HTMLElement;
const detailSpeedEl = document.getElementById("detail-speed") as HTMLElement;
const detailEtaEl = document.getElementById("detail-eta") as HTMLElement;
const detailTransferredEl = document.getElementById("detail-transferred") as HTMLElement;
const detailStatusEl = document.getElementById("detail-status") as HTMLElement;
const detailDestinationEl = document.getElementById("detail-destination") as HTMLElement;
const detailSourceEl = document.getElementById("detail-source") as HTMLElement;
const detailCancelBtn = document.getElementById("btn-detail-cancel") as HTMLButtonElement;
const detailOpenBtn = document.getElementById("btn-detail-open") as HTMLButtonElement;

const reducedMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");

type TabAction =
  | { kind: "new" }
  | { kind: "select" | "close"; id: number }
  | { kind: "reorder"; id: number; toIndex: number }
  | { kind: "detach"; id: number; side: DetachSide };

const tabItems = new Map<number, HTMLElement>();

let latestSnapshot: ShellSnapshot | null = null;
let isEditingAddress = false;
let inlineInputError: string | null = null;
let lastRenderedPopupKind: ActiveOverlay | null = null;
let previousInputRegion = "";

let wallpaperCount = 0;
let wallpaperIndex = 0;
let wallpaperObjectUrl: string | null = null;
let wallpaperLoadSeq = 0;
let newTabRevealFrame: number | null = null;
let newTabRevealTimer: number | null = null;
let lastShellSlashTapMs = 0;

// Tab drag state
let isTabDragging = false;
let suppressClickTabId: number | null = null;

// Download details popover state
let inspectedDownloadId: number | null = null;
let downloadsSearchQuery = "";

// Built-in PDF document viewer state
const PDF_ZOOM_STEPS = [75, 100, 125, 150, 175, 200] as const;
let pdfZoomPercent = 100;
let pdfCurrentPage = 1;
let pdfLoadedKey: string | null = null;
let pdfRenderSeq = 0;
let pdfObjectUrls: string[] = [];

function isInternalPage(page: ShellPage): boolean {
  return page.kind !== "web";
}

function addressDisplayFor(state: ShellSnapshot): string {
  switch (state.activePage.kind) {
    case "new-tab":
      return "";
    case "downloads":
      return "nimble://downloads";
    case "pdf-viewer":
      return state.activePage.filename;
    case "web":
      return state.navigation.url;
  }
}

function cancelNewTabSwitchCue(): void {
  if (newTabRevealFrame !== null) {
    window.cancelAnimationFrame(newTabRevealFrame);
    newTabRevealFrame = null;
  }
  if (newTabRevealTimer !== null) {
    window.clearTimeout(newTabRevealTimer);
    newTabRevealTimer = null;
  }
}

function triggerNewTabSwitchCue(): void {
  cancelNewTabSwitchCue();
  if (reducedMotionQuery.matches) {
    newTabStage.classList.remove("is-switching");
    return;
  }
  newTabStage.classList.add("is-switching");
  newTabRevealFrame = window.requestAnimationFrame(() => {
    newTabRevealFrame = null;
    newTabRevealTimer = window.setTimeout(() => {
      newTabRevealTimer = null;
      newTabStage.classList.remove("is-switching");
    }, 110);
  });
}

function layoutRectOf(el: HTMLElement): LogicalRect | null {
  if (el.hidden) return null;
  let x = 0;
  let y = 0;
  for (let node: HTMLElement | null = el; node && node !== document.body; ) {
    x += node.offsetLeft;
    y += node.offsetTop;
    node = node.offsetParent instanceof HTMLElement ? node.offsetParent : null;
  }
  const width = el.offsetWidth;
  const height = el.offsetHeight;
  if (width <= 0 || height <= 0) return null;
  return { x, y, width, height };
}

function syncChromeInput(force = false): void {
  if (!latestSnapshot || isInternalPage(latestSnapshot.activePage)) {
    previousInputRegion = "";
    return;
  }
  const rects: LogicalRect[] = [];
  if (!topRowEl.hidden && toolsController.isOpen()) {
    const bar = layoutRectOf(topRowEl);
    if (bar) rects.push(bar);
  }
  if (!sidebarDrawerEl.hidden && sidebarController.isOpen()) {
    const sidebar = layoutRectOf(sidebarDrawerEl);
    if (sidebar) rects.push(sidebar);
  }
  if (!popupPanelEl.hidden && popupController.isOpen()) {
    const popup = layoutRectOf(popupPanelEl);
    if (popup) rects.push(popup);
  }
  if (!downloadDetailsPopup.hidden) {
    const details = downloadDetailsPopup.getBoundingClientRect();
    if (details.width > 0 && details.height > 0) {
      rects.push({
        x: details.left,
        y: details.top,
        width: details.width,
        height: details.height,
      });
    }
  }
  const key = JSON.stringify(rects);
  if (!force && key === previousInputRegion) return;
  previousInputRegion = key;
  void invoke("set_chrome_input_region", { rects });
}

const toolsController = new DrawerController({
  prefersReducedMotion: () => reducedMotionQuery.matches,
  closeDurationMs: 180,
  onPhaseChange: (phase, reducedMotion) => {
    if (phase !== "closed") {
      topRowEl.hidden = false;
      toolsScrimEl.hidden = false;
    }
    topRowEl.inert = phase === "closed" || phase === "closing";
    topRowEl.dataset.phase = phase;
    topRowEl.dataset.reducedMotion = String(reducedMotion);
    toolsScrimEl.dataset.phase = phase;
    toolsScrimEl.dataset.reducedMotion = String(reducedMotion);
    if (phase === "closed") {
      topRowEl.hidden = true;
      toolsScrimEl.hidden = true;
    }
    alignBackdrop();
    syncChromeInput();
  },
  onCloseTransitionComplete: () => {
    syncChromeInput();
    void invoke("tools_transition_finished");
  },
});

const sidebarController = new DrawerController({
  prefersReducedMotion: () => reducedMotionQuery.matches,
  onPhaseChange: (phase, reducedMotion) => {
    if (phase !== "closed") {
      sidebarDrawerEl.hidden = false;
    }
    sidebarDrawerEl.dataset.phase = phase;
    sidebarDrawerEl.dataset.reducedMotion = String(reducedMotion);
    sidebarDrawerEl.setAttribute("aria-hidden", String(phase === "closed"));
    if (phase === "closed") {
      sidebarDrawerEl.hidden = true;
    }
    alignBackdrop();
    syncChromeInput();
  },
  onCloseTransitionComplete: () => {
    void invoke("sidebar_transition_finished");
  },
});

const popupController = new DrawerController({
  prefersReducedMotion: () => reducedMotionQuery.matches,
  onPhaseChange: (phase, reducedMotion) => {
    if (phase !== "closed") {
      popupPanelEl.hidden = false;
    }
    popupPanelEl.dataset.phase = phase;
    popupPanelEl.dataset.reducedMotion = String(reducedMotion);
    popupPanelEl.setAttribute("aria-hidden", String(phase === "closed"));
    if (phase === "closed") {
      popupPanelEl.hidden = true;
    }
    alignBackdrop();
    syncChromeInput();
  },
  onCloseTransitionComplete: () => {
    void invoke("popup_transition_finished");
  },
});

async function loadWallpaper(nextIndex: number): Promise<void> {
  if (wallpaperCount <= 0) {
    newTabWallpaper.hidden = true;
    delete newTabStage.dataset.wallpaperOpen;
    wallpaperPicker.hidden = true;
    return;
  }

  wallpaperIndex = ((nextIndex % wallpaperCount) + wallpaperCount) % wallpaperCount;
  wallpaperNumber.textContent = `${wallpaperIndex + 1} / ${wallpaperCount}`;
  wallpaperPicker.hidden = wallpaperCount < 2;

  const seq = ++wallpaperLoadSeq;
  try {
    const bytes = await invoke<ArrayBuffer>("get_wallpaper", { index: wallpaperIndex });
    if (seq !== wallpaperLoadSeq) return;
    if (!(bytes instanceof ArrayBuffer) || bytes.byteLength === 0) {
      newTabWallpaper.hidden = true;
      delete newTabStage.dataset.wallpaperOpen;
      return;
    }
    const nextUrl = URL.createObjectURL(new Blob([bytes]));
    const previousUrl = wallpaperObjectUrl;
    wallpaperObjectUrl = nextUrl;
    newTabWallpaper.onload = () => {
      newTabWallpaper.hidden = false;
      newTabStage.dataset.wallpaperOpen = "true";
      if (previousUrl) {
        URL.revokeObjectURL(previousUrl);
      }
    };
    newTabWallpaper.onerror = () => {
      newTabWallpaper.hidden = true;
      delete newTabStage.dataset.wallpaperOpen;
      if (previousUrl) {
        URL.revokeObjectURL(previousUrl);
      }
    };
    newTabWallpaper.src = nextUrl;
  } catch {
    if (seq === wallpaperLoadSeq) {
      newTabWallpaper.hidden = true;
      delete newTabStage.dataset.wallpaperOpen;
    }
  }
}

async function runTabAction(action: TabAction): Promise<void> {
  if (action.kind === "select") {
    for (const [id, item] of tabItems) {
      const selected = id === action.id;
      item.classList.toggle("is-selected", selected);
      item.querySelector(".tab-select")?.setAttribute("aria-pressed", String(selected));
    }
  }
  render(await invoke<ShellSnapshot>("tab_action", { action }));
}

function setTabIcon(iconEl: SVGSVGElement, pageKind: TabPageKind): void {
  if (iconEl.dataset.pageKind === pageKind) return;
  iconEl.dataset.pageKind = pageKind;
  if (pageKind === "downloads") {
    iconEl.innerHTML =
      '<path d="M8 2.5v7.5" /><path d="m5 7.2 3 3 3-3" /><path d="M3 13h10" />';
  } else if (pageKind === "pdf-viewer") {
    iconEl.innerHTML =
      '<path d="M4 2.5h5.2L12.5 5.8V13.5H4z" /><path d="M9 2.5V6h3.5" />';
  } else {
    iconEl.innerHTML = '<rect x="2" y="3" width="12" height="10" rx="2" /><path d="M2 6.5h12" />';
  }
}

function attachTabDragHandler(item: HTMLElement, tabId: number): void {
  item.addEventListener("pointerdown", (startEvent: PointerEvent) => {
    if (startEvent.button !== 0) return;
    if ((startEvent.target as HTMLElement | null)?.closest(".tab-close")) return;
    if (!latestSnapshot) return;

    const initialTabs = latestSnapshot.tabs;
    const startIndex = initialTabs.findIndex((t) => t.id === tabId);
    if (startIndex < 0) return;

    const pointerId = startEvent.pointerId;
    const startX = startEvent.clientX;
    const startY = startEvent.clientY;
    const tabBarRect = tabBarEl.getBoundingClientRect();

    const orderedNodes = initialTabs
      .map((t) => ({ id: t.id, el: tabItems.get(t.id) }))
      .filter((entry): entry is { id: number; el: HTMLElement } => Boolean(entry.el));

    const slots: TabSlotRect[] = orderedNodes.map(({ id, el }) => {
      const rect = el.getBoundingClientRect();
      return { id, left: rect.left, width: rect.width };
    });

    const draggedSlot = slots[startIndex];
    const slotStep = draggedSlot ? draggedSlot.width + 6 : 202;
    let dragging = false;
    let targetIndex = startIndex;
    let detachSide: DetachSide | null = null;

    const clearSiblingTransforms = () => {
      for (const { id, el } of orderedNodes) {
        if (id !== tabId) {
          el.style.transform = "";
        }
      }
    };

    const updateSiblingTransforms = (nextTarget: number) => {
      for (let i = 0; i < orderedNodes.length; i += 1) {
        const entry = orderedNodes[i];
        if (entry.id === tabId) continue;
        let shift = 0;
        if (nextTarget > startIndex && i > startIndex && i <= nextTarget) {
          shift = -slotStep;
        } else if (nextTarget < startIndex && i >= nextTarget && i < startIndex) {
          shift = slotStep;
        }
        entry.el.style.transform = shift === 0 ? "" : `translate3d(${shift}px, 0, 0)`;
      }
    };

    const onPointerMove = (moveEvent: PointerEvent) => {
      if (moveEvent.pointerId !== pointerId) return;
      const dx = moveEvent.clientX - startX;
      const dy = moveEvent.clientY - startY;

      if (!dragging) {
        if (Math.hypot(dx, dy) < 6) return;
        dragging = true;
        isTabDragging = true;
        suppressClickTabId = tabId;
        tabStrip.classList.add("is-reordering");
        item.classList.add("is-dragging");
        try {
          item.setPointerCapture(pointerId);
        } catch {
          // Pointer capture may fail in synthetic test events; window listeners still work.
        }
      }

      const canDetach = (latestSnapshot?.tabs.length ?? 0) > 1;
      const outsideVertical =
        moveEvent.clientY > tabBarRect.bottom + 24 || moveEvent.clientY < tabBarRect.top - 18;
      const outsideHorizontal =
        moveEvent.clientX < -10 || moveEvent.clientX > window.innerWidth + 10;

      if (canDetach && (outsideVertical || outsideHorizontal)) {
        detachSide = computeDetachSide(moveEvent.clientX, window.innerWidth);
        item.classList.add("is-detaching");
        item.style.transform = `translate3d(${dx}px, ${Math.max(-6, Math.min(10, dy * 0.25))}px, 0) scale(0.97)`;
        clearSiblingTransforms();
        tabDetachIndicator.hidden = false;
        tabDetachIndicator.textContent =
          detachSide === "left" ? "↖ Open window on left" : "↗ Open window on right";
      } else {
        detachSide = null;
        item.classList.remove("is-detaching");
        tabDetachIndicator.hidden = true;
        const firstLeft = slots[0]?.left ?? 0;
        const lastSlot = slots[slots.length - 1];
        const lastRight = lastSlot ? lastSlot.left + lastSlot.width : window.innerWidth;
        const minDx = draggedSlot ? firstLeft - draggedSlot.left : -500;
        const maxDx = draggedSlot ? lastRight - (draggedSlot.left + draggedSlot.width) : 500;
        const clampedDx = Math.max(minDx - 12, Math.min(maxDx + 12, dx));
        item.style.transform = `translate3d(${clampedDx}px, 0, 0)`;

        const nextTarget = computeTabDropIndex(moveEvent.clientX, slots, tabId);
        if (nextTarget !== targetIndex) {
          targetIndex = nextTarget;
          updateSiblingTransforms(targetIndex);
        }
      }
    };

    const finishDrag = (commit: boolean) => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerCancel);

      if (!dragging) return;

      try {
        if (item.hasPointerCapture(pointerId)) {
          item.releasePointerCapture(pointerId);
        }
      } catch {
        // Ignore release errors.
      }

      isTabDragging = false;
      tabStrip.classList.remove("is-reordering");
      item.classList.remove("is-dragging", "is-detaching");
      item.style.transform = "";
      clearSiblingTransforms();
      tabDetachIndicator.hidden = true;

      window.setTimeout(() => {
        if (suppressClickTabId === tabId) {
          suppressClickTabId = null;
        }
      }, 60);

      if (!commit) return;

      if (detachSide !== null) {
        const sideToOpen = detachSide;
        void runTabAction({ kind: "detach", id: tabId, side: sideToOpen });
      } else if (targetIndex !== startIndex) {
        // Optimistically move DOM element into target slot for instant zero-flicker placement.
        const siblings = Array.from(tabStrip.children).filter((child) => child !== item);
        const anchor = siblings[targetIndex] ?? null;
        tabStrip.insertBefore(item, anchor);
        void runTabAction({ kind: "reorder", id: tabId, toIndex: targetIndex });
      }
    };

    const onPointerUp = (upEvent: PointerEvent) => {
      if (upEvent.pointerId !== pointerId) return;
      finishDrag(true);
    };

    const onPointerCancel = (cancelEvent: PointerEvent) => {
      if (cancelEvent.pointerId !== pointerId) return;
      finishDrag(false);
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
  });
}

function renderTabs(state: ShellSnapshot): void {
  const tabIds = new Set(state.tabs.map((tab) => tab.id));
  for (const [id, node] of tabItems) {
    if (!tabIds.has(id)) {
      node.remove();
      tabItems.delete(id);
    }
  }

  for (let i = 0; i < state.tabs.length; i += 1) {
    const tab = state.tabs[i];
    let item = tabItems.get(tab.id);
    if (!item) {
      item = tabTemplate.content.firstElementChild!.cloneNode(true) as HTMLElement;
      item.dataset.tabId = String(tab.id);
      item.querySelector(".tab-select")!.addEventListener("click", () => {
        if (suppressClickTabId === tab.id) return;
        void runTabAction({ kind: "select", id: tab.id });
      });
      item.querySelector(".tab-close")!.addEventListener("click", () => {
        void runTabAction({ kind: "close", id: tab.id });
      });
      attachTabDragHandler(item, tab.id);
      tabStrip.append(item);
      tabItems.set(tab.id, item);
    }

    if (!isTabDragging && tabStrip.children[i] !== item) {
      const refNode = tabStrip.children[i] ?? null;
      tabStrip.insertBefore(item, refNode);
    }

    const active = tab.id === state.activeTab;
    item.classList.toggle("is-selected", active);
    const select = item.querySelector(".tab-select") as HTMLButtonElement;
    const close = item.querySelector(".tab-close") as HTMLButtonElement;
    const icon = item.querySelector(".tab-icon") as SVGSVGElement;
    setTabIcon(icon, tab.pageKind);
    select.setAttribute("aria-pressed", String(active));
    select.title = tab.title;
    close.setAttribute("aria-label", `Close ${tab.title}`);
    close.title = `Close ${tab.title}`;
    const label = item.querySelector(".tab-title")!;
    if (label.textContent !== tab.title) label.textContent = tab.title;
  }

  if (latestSnapshot?.activeTab !== state.activeTab) {
    const active = tabItems.get(state.activeTab);
    if (active) {
      const left = active.offsetLeft;
      const right = left + active.offsetWidth;
      if (left < tabStrip.scrollLeft) tabStrip.scrollLeft = left;
      else if (right > tabStrip.scrollLeft + tabStrip.clientWidth) {
        tabStrip.scrollLeft = right - tabStrip.clientWidth;
      }
    }
  }
}

function createFileTypeIcon(kind: DownloadFileKind, deleted: boolean): HTMLElement {
  const wrap = document.createElement("span");
  wrap.className = "download-file-icon";
  wrap.setAttribute("aria-hidden", "true");

  if (deleted) {
    wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
      <path d="M6 3h8l4 4v14H6V3Z" fill="#52525b" />
      <path d="M14 3v4h4" fill="#71717a" />
    </svg>`;
    return wrap;
  }

  switch (kind) {
    case "pdf":
      wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
        <path d="M5 3a2 2 0 0 1 2-2h7l5 5v15a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V3Z" fill="#e4e4e7" />
        <path d="M14 1v5h5" fill="#a1a1aa" />
        <rect x="7" y="11" width="10" height="5.5" rx="1.4" fill="#ef4444" />
        <path d="M9 14.5h6" stroke="#ffffff" stroke-width="1.4" stroke-linecap="round" />
      </svg>`;
      break;
    case "image":
      wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
        <defs>
          <linearGradient id="nimble-img-grad" x1="3" y1="3" x2="21" y2="21" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stop-color="#8b5cf6" />
            <stop offset="50%" stop-color="#ec4899" />
            <stop offset="100%" stop-color="#f59e0b" />
          </linearGradient>
        </defs>
        <rect x="3" y="4" width="18" height="16" rx="3" fill="url(#nimble-img-grad)" />
        <circle cx="9" cy="9.5" r="1.7" fill="#ffffff" />
        <path d="m5 17 4.2-4.2 3 3 2.6-2.6L19 17H5Z" fill="#ffffff" fill-opacity="0.92" />
      </svg>`;
      break;
    case "archive":
      wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
        <rect x="4" y="4" width="16" height="16" rx="3" fill="#eab308" fill-opacity="0.22" stroke="#facc15" stroke-width="1.5" />
        <path d="M12 4v16M10 8h4M10 12h4M10 16h4" stroke="#fde047" stroke-width="1.4" stroke-linecap="round" />
      </svg>`;
      break;
    case "video":
    case "audio":
      wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
        <rect x="3" y="4" width="18" height="16" rx="3" fill="#38bdf8" fill-opacity="0.22" stroke="#38bdf8" stroke-width="1.5" />
        <path d="m10 9 6 3-6 3V9Z" fill="#7dd3fc" />
      </svg>`;
      break;
    default:
      wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
        <path d="M6 3h8l4 4v14H6V3Z" fill="none" stroke="#d4d4d8" stroke-width="1.7" stroke-linejoin="round" />
        <path d="M14 3v4h4" stroke="#d4d4d8" stroke-width="1.7" stroke-linejoin="round" />
      </svg>`;
      break;
  }

  return wrap;
}

function closeDownloadDetails(): void {
  if (inspectedDownloadId === null && downloadDetailsPopup.hidden) return;
  inspectedDownloadId = null;
  downloadDetailsPopup.hidden = true;
  syncChromeInput();
}

function renderDownloadDetailsPopover(items: DownloadRecord[]): void {
  if (inspectedDownloadId === null) {
    downloadDetailsPopup.hidden = true;
    return;
  }
  const item = items.find((d) => d.id === inspectedDownloadId);
  if (!item) {
    closeDownloadDetails();
    return;
  }

  downloadDetailsPopup.hidden = false;
  detailFilenameEl.textContent = item.filename;
  const pct =
    item.status === "completed"
      ? 100
      : Math.round(Math.max(0, Math.min(1, item.progress)) * 100);
  detailProgressPctEl.textContent = `${pct}%`;
  detailProgressFillEl.style.transform = `scaleX(${Math.max(0.02, pct / 100)})`;

  detailSpeedEl.textContent =
    item.status === "in-progress" ? formatSpeed(item.speedBytesPerSec) : "—";
  detailEtaEl.textContent =
    item.status === "in-progress" ? formatEta(item.etaSeconds) : "—";

  if (item.totalBytes && item.totalBytes > 0) {
    detailTransferredEl.textContent = `${formatBytes(item.receivedBytes)} / ${formatBytes(item.totalBytes)}`;
  } else {
    detailTransferredEl.textContent = formatBytes(item.receivedBytes);
  }

  switch (item.status) {
    case "in-progress":
      detailStatusEl.textContent = "Downloading";
      break;
    case "completed":
      detailStatusEl.textContent = item.fileExists ? "Completed" : "Deleted";
      break;
    case "cancelled":
      detailStatusEl.textContent = "Cancelled";
      break;
    case "failed":
      detailStatusEl.textContent = item.error ? `Failed (${item.error})` : "Failed";
      break;
  }

  detailDestinationEl.textContent = item.destination ?? "Not saved";
  detailDestinationEl.title = item.destination ?? "";
  detailSourceEl.textContent = item.url || "Unknown";
  detailSourceEl.title = item.url || "";

  detailCancelBtn.hidden = item.status !== "in-progress";
  detailOpenBtn.hidden = !(item.status === "completed" && item.fileExists);
}

function openDownloadDetailsAt(id: number, clientX: number, clientY: number): void {
  inspectedDownloadId = id;
  if (latestSnapshot) {
    renderDownloadDetailsPopover(latestSnapshot.downloads);
  } else {
    downloadDetailsPopup.hidden = false;
  }

  // Clamp popover inside viewport with 12px margin.
  const rect = downloadDetailsPopup.getBoundingClientRect();
  const popW = rect.width || 320;
  const popH = rect.height || 260;
  const left = Math.max(12, Math.min(window.innerWidth - popW - 12, clientX - popW + 24));
  const top = Math.max(54, Math.min(window.innerHeight - popH - 12, clientY + 8));
  downloadDetailsPopup.style.left = `${Math.round(left)}px`;
  downloadDetailsPopup.style.top = `${Math.round(top)}px`;
  syncChromeInput(true);
}

async function handleOpenDownload(id: number): Promise<void> {
  try {
    const next = await invoke<ShellSnapshot>("open_download", { id });
    render(next);
  } catch (err) {
    console.warn("Unable to open download:", err);
  }
}

function renderRecentDownloadsPopup(items: DownloadRecord[]): void {
  const recent = items.slice(0, 8);
  if (recent.length === 0) {
    downloadsEmpty.hidden = false;
    downloadsList.hidden = true;
    downloadsList.replaceChildren();
    return;
  }

  downloadsEmpty.hidden = true;
  downloadsList.hidden = false;
  const now = Date.now();

  const nodes: HTMLElement[] = recent.map((item) => {
    const row = document.createElement("div");
    row.className = "download-row";
    row.dataset.status = item.status;
    row.dataset.downloadId = String(item.id);
    const isDeleted = item.status === "completed" && !item.fileExists;
    row.dataset.deleted = String(isDeleted);
    row.setAttribute("role", "listitem");

    const canOpen = item.status === "completed" && item.fileExists;
    if (canOpen) {
      row.classList.add("is-clickable");
      row.title = `Open ${item.filename}`;
      row.addEventListener("click", (event) => {
        if ((event.target as HTMLElement | null)?.closest("button")) return;
        void handleOpenDownload(item.id);
      });
    }

    if (item.status === "in-progress") {
      row.title = "Right-click for live download details";
      row.addEventListener("contextmenu", (event) => {
        event.preventDefault();
        event.stopPropagation();
        openDownloadDetailsAt(item.id, event.clientX, event.clientY);
      });
    }

    const top = document.createElement("div");
    top.className = "download-row-top";

    const icon = createFileTypeIcon(classifyDownloadFileKind(item.filename), isDeleted);

    const info = document.createElement("div");
    info.className = "download-info";

    const name = document.createElement("div");
    name.className = "download-name";
    name.textContent = item.filename;

    const status = document.createElement("div");
    status.className = "download-status";
    status.textContent = describeDownloadStatus(item, now);
    if (item.error) {
      status.title = item.error;
    }

    info.append(name, status);
    top.append(icon, info);

    if (item.status === "in-progress") {
      const cancelBtn = document.createElement("button");
      cancelBtn.className = "download-cancel-btn";
      cancelBtn.type = "button";
      cancelBtn.textContent = "Cancel";
      cancelBtn.setAttribute("aria-label", `Cancel download ${item.filename}`);
      cancelBtn.addEventListener("click", (event) => {
        event.stopPropagation();
        void invoke<ShellSnapshot>("cancel_download", { id: item.id }).then(render);
      });
      top.append(cancelBtn);
    }

    row.append(top);

    if (item.status === "in-progress") {
      const track = document.createElement("div");
      track.className = "download-progress-track";
      const fill = document.createElement("div");
      fill.className = "download-progress-fill";
      const pct = Math.max(0.04, Math.min(1, item.progress));
      fill.style.transform = `scaleX(${pct})`;
      track.append(fill);
      row.append(track);
    }

    return row;
  });

  downloadsList.replaceChildren(...nodes);
}

function createActionIconButton(
  ariaLabel: string,
  title: string,
  svgMarkup: string,
  onClick: (event: MouseEvent) => void,
): HTMLButtonElement {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "downloads-card-action";
  btn.setAttribute("aria-label", ariaLabel);
  btn.title = title;
  btn.innerHTML = svgMarkup;
  btn.addEventListener("click", onClick);
  return btn;
}

function renderDownloadsHistoryPage(items: DownloadRecord[]): void {
  const hasFinished = items.some((item) => item.status !== "in-progress");
  clearAllDownloadsBtn.disabled = !hasFinished;

  const query = downloadsSearchQuery.trim().toLowerCase();
  const filtered = query
    ? items.filter(
        (item) =>
          item.filename.toLowerCase().includes(query) ||
          item.url.toLowerCase().includes(query),
      )
    : items;

  if (filtered.length === 0) {
    downloadsPageGroups.replaceChildren();
    downloadsPageEmpty.hidden = false;
    if (query) {
      downloadsPageEmptyTitle.textContent = "No matching downloads";
      downloadsPageEmptyCopy.textContent = `No downloads matched "${downloadsSearchQuery.trim()}".`;
    } else {
      downloadsPageEmptyTitle.textContent = "No downloads in the past 31 days";
      downloadsPageEmptyCopy.textContent =
        "Files you download are kept here for 31 days so you can reopen or locate them quickly.";
    }
    return;
  }

  downloadsPageEmpty.hidden = true;
  const now = Date.now();
  const groups = groupDownloadsByDate(filtered, now);

  const groupNodes = groups.map((group) => {
    const section = document.createElement("section");
    section.className = "downloads-date-group";

    const heading = document.createElement("h2");
    heading.className = "downloads-date-heading";
    heading.textContent = group.label;
    section.append(heading);

    for (const item of group.items) {
      const card = document.createElement("article");
      card.className = "downloads-page-card";
      card.dataset.status = item.status;
      card.dataset.downloadId = String(item.id);
      const isDeleted = item.status === "completed" && !item.fileExists;

      if (item.status === "in-progress") {
        card.title = "Right-click for live download details";
        card.addEventListener("contextmenu", (event) => {
          event.preventDefault();
          openDownloadDetailsAt(item.id, event.clientX, event.clientY);
        });
      }

      const mainRow = document.createElement("div");
      mainRow.className = "downloads-card-main";

      const iconWrap = createFileTypeIcon(classifyDownloadFileKind(item.filename), isDeleted);
      iconWrap.classList.add("downloads-card-icon");

      const info = document.createElement("div");
      info.className = "downloads-card-info";

      const titleRow = document.createElement("div");
      titleRow.className = "downloads-card-title-row";

      if (item.status === "completed" && item.fileExists) {
        const linkBtn = document.createElement("button");
        linkBtn.type = "button";
        linkBtn.className = "downloads-card-link";
        linkBtn.textContent = item.filename;
        linkBtn.title = item.destination ?? item.filename;
        linkBtn.addEventListener("click", () => void handleOpenDownload(item.id));
        titleRow.append(linkBtn);
      } else {
        const nameSpan = document.createElement("span");
        nameSpan.className = isDeleted ? "downloads-card-deleted-name" : "download-name";
        nameSpan.textContent = item.filename;
        titleRow.append(nameSpan);

        if (isDeleted || item.status === "cancelled" || item.status === "failed") {
          const tag = document.createElement("span");
          tag.className = "downloads-card-state-tag";
          tag.textContent = isDeleted
            ? "Deleted"
            : item.status === "cancelled"
              ? "Cancelled"
              : "Failed";
          titleRow.append(tag);
        }
      }

      info.append(titleRow);

      const originLabel = extractOriginLabel(item.url);
      if (originLabel) {
        const originEl = document.createElement("div");
        originEl.className = "downloads-card-origin";
        originEl.textContent = originLabel;
        originEl.title = item.url;
        info.append(originEl);
      }

      if (item.status === "in-progress" || item.status === "failed") {
        const meta = document.createElement("div");
        meta.className = "downloads-card-meta";
        meta.textContent =
          item.status === "in-progress"
            ? `${describeDownloadStatus(item, now)} · ${formatSpeed(item.speedBytesPerSec)} · ${formatEta(item.etaSeconds)}`
            : describeDownloadStatus(item, now);
        info.append(meta);
      }

      const actions = document.createElement("div");
      actions.className = "downloads-card-actions";

      if (item.status === "in-progress") {
        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "download-cancel-btn";
        cancelBtn.textContent = "Cancel";
        cancelBtn.addEventListener("click", () => {
          void invoke<ShellSnapshot>("cancel_download", { id: item.id }).then(render);
        });
        actions.append(cancelBtn);
      } else {
        if (item.url) {
          const copyBtn = createActionIconButton(
            `Copy download link for ${item.filename}`,
            "Copy download link",
            `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M10 13a5 5 0 0 0 7.54.54l2.92-2.92a5 5 0 0 0-7.07-7.07l-1.72 1.71" />
              <path d="M14 11a5 5 0 0 0-7.54-.54l-2.92 2.92a5 5 0 0 0 7.07 7.07l1.71-1.71" />
            </svg>`,
            () => {
              void navigator.clipboard?.writeText(item.url);
              copyBtn.title = "Copied!";
              window.setTimeout(() => {
                copyBtn.title = "Copy download link";
              }, 1200);
            },
          );
          actions.append(copyBtn);
        }

        if (item.destination && item.fileExists) {
          actions.append(
            createActionIconButton(
              `Show ${item.filename} in folder`,
              "Show in folder",
              `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z" />
              </svg>`,
              () => {
                void invoke<ShellSnapshot>("show_download_in_folder", { id: item.id })
                  .then(render)
                  .catch((err) => console.warn("Show in folder failed:", err));
              },
            ),
          );
        }

        actions.append(
          createActionIconButton(
            `Remove ${item.filename} from history`,
            "Remove from history",
            `<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true">
              <path d="M4 4 12 12M12 4 4 12" />
            </svg>`,
            () => {
              void invoke<ShellSnapshot>("remove_download", { id: item.id }).then(render);
            },
          ),
        );
      }

      mainRow.append(iconWrap, info, actions);
      card.append(mainRow);

      if (item.status === "in-progress") {
        const track = document.createElement("div");
        track.className = "download-progress-track";
        const fill = document.createElement("div");
        fill.className = "download-progress-fill";
        fill.style.transform = `scaleX(${Math.max(0.04, Math.min(1, item.progress))})`;
        track.append(fill);
        card.append(track);
      }

      section.append(card);
    }

    return section;
  });

  downloadsPageGroups.replaceChildren(...groupNodes);
}

function revokePdfObjectUrls(): void {
  for (const url of pdfObjectUrls) {
    URL.revokeObjectURL(url);
  }
  pdfObjectUrls = [];
}

function updatePdfToolbar(pageCount: number): void {
  pdfCurrentPage = Math.max(1, Math.min(pageCount, pdfCurrentPage));
  pdfPageIndicator.textContent = `${pdfCurrentPage} / ${pageCount}`;
  pdfPrevPageBtn.disabled = pdfCurrentPage <= 1;
  pdfNextPageBtn.disabled = pdfCurrentPage >= pageCount;
  pdfZoomLabel.textContent = `${pdfZoomPercent}%`;
  pdfZoomOutBtn.disabled = pdfZoomPercent <= PDF_ZOOM_STEPS[0];
  pdfZoomInBtn.disabled = pdfZoomPercent >= PDF_ZOOM_STEPS[PDF_ZOOM_STEPS.length - 1];
}

async function renderPdfDocument(
  path: string,
  filename: string,
  pageCount: number,
  forceReload = false,
): Promise<void> {
  pdfViewerFilename.textContent = filename;
  pdfViewerFilename.title = path;
  const key = `${path}::${pdfZoomPercent}`;
  if (!forceReload && pdfLoadedKey === key) {
    updatePdfToolbar(pageCount);
    return;
  }

  pdfLoadedKey = key;
  const seq = ++pdfRenderSeq;
  revokePdfObjectUrls();
  pdfPagesContainer.replaceChildren();
  pdfStatusBanner.hidden = false;
  pdfStatusBanner.textContent = "Rendering document…";
  updatePdfToolbar(pageCount);

  const dpi = Math.round((136 * pdfZoomPercent) / 100);
  const maxPages = Math.min(pageCount, 40);

  for (let page = 1; page <= maxPages; page += 1) {
    if (seq !== pdfRenderSeq) return;
    try {
      const bytes = await invoke<ArrayBuffer>("render_pdf_page", { path, page, dpi });
      if (seq !== pdfRenderSeq) return;
      const url = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
      pdfObjectUrls.push(url);

      const frame = document.createElement("div");
      frame.className = "pdf-page-frame";
      frame.dataset.page = String(page);

      const img = document.createElement("img");
      img.className = "pdf-page-img";
      img.alt = `${filename} — page ${page}`;
      img.src = url;
      frame.append(img);

      pdfPagesContainer.append(frame);
      if (page === 1) {
        pdfStatusBanner.hidden = true;
      }
    } catch (err) {
      if (seq !== pdfRenderSeq) return;
      pdfStatusBanner.hidden = false;
      pdfStatusBanner.textContent = `Unable to render PDF document: ${String(err)}`;
      break;
    }
  }

  if (seq === pdfRenderSeq && pageCount > maxPages) {
    pdfStatusBanner.hidden = false;
    pdfStatusBanner.textContent = `Showing first ${maxPages} of ${pageCount} pages. Use "Open externally" to view all pages.`;
  }
}

function scrollToPdfPage(pageNum: number): void {
  const frame = pdfPagesContainer.querySelector<HTMLElement>(`[data-page="${pageNum}"]`);
  if (frame) {
    frame.scrollIntoView({ behavior: reducedMotionQuery.matches ? "auto" : "smooth", block: "start" });
  }
}

function renderPopupKind(kind: ActiveOverlay | null): void {
  const effectiveKind = kind ?? lastRenderedPopupKind;
  if (kind !== null) {
    lastRenderedPopupKind = kind;
  }

  popupPanelEl.dataset.kind = effectiveKind ?? "none";
  viewDownloads.hidden = effectiveKind !== "downloads";
  viewExtensions.hidden = effectiveKind !== "extensions";
  viewMenu.hidden = effectiveKind !== "menu";

  switch (effectiveKind) {
    case "downloads":
      popupPanelEl.setAttribute("aria-label", "Recent download history");
      break;
    case "extensions":
      popupPanelEl.setAttribute("aria-label", "Extensions");
      break;
    case "menu":
      popupPanelEl.setAttribute("aria-label", "Quick settings");
      break;
    default:
      popupPanelEl.setAttribute("aria-label", "Toolbar popup");
      break;
  }
}

function mountIcons(): void {
  const bindings: Array<[string, string]> = [
    ["icon-sidebar", sidebarIconUrl],
    ["icon-back", backIconUrl],
    ["icon-forward", forwardIconUrl],
    ["icon-reload", reloadIconUrl],
    ["icon-search", searchIconUrl],
    ["icon-download", downloadIconUrl],
    ["icon-puzzle", puzzleIconUrl],
    ["icon-menu", menuIconUrl],
    ["icon-menu-plus", plusIconUrl],
    ["icon-menu-download", menuDownloadIconUrl],
    ["icon-menu-history", clockIconUrl],
    ["icon-menu-minus", minusIconUrl],
    ["icon-menu-add", addIconUrl],
    ["icon-menu-gear", gearIconUrl],
  ];

  for (const [id, src] of bindings) {
    const img = document.getElementById(id) as HTMLImageElement | null;
    if (img) {
      img.src = src;
    }
  }
}

function renderConnectionBadge(
  security: ConnectionSecurity,
  errorSummary: string | null,
  inputError: string | null,
): void {
  if (inputError) {
    connectionBadge.hidden = false;
    connectionBadge.dataset.variant = "error";
    connectionBadge.textContent = "Invalid address";
    connectionBadge.title = inputError;
    return;
  }

  switch (security) {
    case "tls-error":
      connectionBadge.hidden = false;
      connectionBadge.dataset.variant = "danger";
      connectionBadge.textContent = "Cert error";
      connectionBadge.title = errorSummary ?? "TLS certificate validation failed";
      break;
    case "load-error":
      connectionBadge.hidden = false;
      connectionBadge.dataset.variant = "error";
      connectionBadge.textContent = "Load error";
      connectionBadge.title = errorSummary ?? "Page failed to load";
      break;
    case "insecure":
      connectionBadge.hidden = false;
      connectionBadge.dataset.variant = "warn";
      connectionBadge.textContent = "Not secure";
      connectionBadge.title = "Connection is unencrypted HTTP";
      break;
    case "local":
      connectionBadge.hidden = false;
      connectionBadge.dataset.variant = "local";
      connectionBadge.textContent = "Local";
      connectionBadge.title = "Local loopback development address";
      break;
    case "secure":
    case "neutral":
    default:
      connectionBadge.hidden = true;
      connectionBadge.textContent = "";
      connectionBadge.removeAttribute("data-variant");
      connectionBadge.title = security === "secure" ? "Encrypted HTTPS connection" : "";
      break;
  }
}

function resetAddressEditing(state: ShellSnapshot | null): void {
  isEditingAddress = false;
  inlineInputError = null;
  omniboxPill.classList.remove("is-focused");
  if (document.activeElement === addressInput) {
    addressInput.blur();
  }
  if (state) {
    addressInput.value = addressDisplayFor(state);
  }
}

function render(state: ShellSnapshot): void {
  if (latestSnapshot && state.revision < latestSnapshot.revision) return;
  const previousTabIds = latestSnapshot ? new Set(latestSnapshot.tabs.map((t) => t.id)) : null;
  const isNewlyCreatedTab = previousTabIds !== null && !previousTabIds.has(state.activeTab);
  const changedTab = latestSnapshot !== null && latestSnapshot.activeTab !== state.activeTab;
  const prevInternal = latestSnapshot ? isInternalPage(latestSnapshot.activePage) : null;
  const nextInternal = isInternalPage(state.activePage);
  const changedInternal = prevInternal === null || prevInternal !== nextInternal;
  const toolsHiddenNow = latestSnapshot?.toolsVisible === true && !state.toolsVisible;

  renderTabs(state);
  latestSnapshot = state;
  const nav = state.navigation;
  if (changedTab) {
    inlineInputError = null;
    closeDownloadDetails();
  }
  if (toolsHiddenNow) {
    resetAddressEditing(state);
    if (state.activePage.kind !== "downloads") {
      closeDownloadDetails();
    }
  }

  document.body.dataset.newTab = String(state.isNewTab);
  document.body.dataset.internalPage = String(nextInternal);
  document.body.dataset.pageKind = state.activePage.kind;

  newTabStage.hidden = state.activePage.kind !== "new-tab";
  downloadsPageStage.hidden = state.activePage.kind !== "downloads";
  pdfViewerStage.hidden = state.activePage.kind !== "pdf-viewer";

  if (isNewlyCreatedTab && state.activePage.kind === "new-tab") {
    triggerNewTabSwitchCue();
  } else {
    cancelNewTabSwitchCue();
    newTabStage.classList.remove("is-switching");
  }

  if (state.activePage.kind === "pdf-viewer") {
    if (changedTab) {
      pdfCurrentPage = 1;
    }
    void renderPdfDocument(
      state.activePage.path,
      state.activePage.filename,
      state.activePage.pageCount,
    );
  } else if (pdfLoadedKey !== null) {
    pdfLoadedKey = null;
    pdfRenderSeq += 1;
    revokePdfObjectUrls();
    pdfPagesContainer.replaceChildren();
  }

  if (state.wallpaperCount !== wallpaperCount) {
    wallpaperCount = state.wallpaperCount;
    if (wallpaperCount > 0 && !wallpaperObjectUrl) {
      void loadWallpaper(0);
    } else if (wallpaperCount === 0) {
      wallpaperPicker.hidden = true;
    }
  }

  const toolsVisibilityChanged = toolsController.isOpen() !== state.toolsVisible;
  toolsController.setOpen(state.toolsVisible);

  const setTriggerState = (btn: HTMLButtonElement, active: boolean) => {
    btn.setAttribute("aria-expanded", String(active));
    btn.classList.toggle("is-active", active);
  };

  setTriggerState(sidebarToggleBtn, state.activeOverlay === "sidebar");
  setTriggerState(downloadsBtn, state.activeOverlay === "downloads");
  setTriggerState(extensionsBtn, state.activeOverlay === "extensions");
  setTriggerState(menuBtn, state.activeOverlay === "menu");

  // Blue bottom-to-top background fill inside Downloads button while downloading.
  downloadsBtn.classList.toggle("is-downloading", state.hasActiveDownload);
  const fillScale = state.hasActiveDownload
    ? Math.max(0.14, Math.min(1, state.aggregateDownloadProgress))
    : 0;
  downloadsProgressFill.style.transform = `scaleY(${fillScale})`;

  renderPopupKind(state.activePopup);
  renderRecentDownloadsPopup(state.downloads);
  if (state.activePage.kind === "downloads") {
    renderDownloadsHistoryPage(state.downloads);
  }
  renderDownloadDetailsPopover(state.downloads);

  sidebarController.setOpen(state.sidebarOpen);
  popupController.setOpen(state.activePopup !== null);

  backBtn.disabled = nextInternal || !nav.canGoBack;
  forwardBtn.disabled = nextInternal || !nav.canGoForward;

  const isLoading = !nextInternal && nav.isLoading;
  reloadIcon.src = isLoading ? stopIconUrl : reloadIconUrl;
  reloadIcon.width = isLoading ? 10 : 12;
  reloadIcon.height = isLoading ? 10 : 11;
  reloadBtn.setAttribute("aria-label", isLoading ? "Stop loading" : "Reload");
  reloadBtn.title = isLoading ? "Stop loading" : "Reload";

  omniboxPill.dataset.security = inlineInputError
    ? "input-error"
    : nextInternal
      ? "neutral"
      : nav.security;
  omniboxPill.dataset.loading = String(isLoading);

  const address = addressDisplayFor(state);
  if ((changedTab || !isEditingAddress) && addressInput.value !== address) {
    addressInput.value = address;
  }

  renderConnectionBadge(
    nextInternal ? "neutral" : nav.security,
    nextInternal ? null : nav.errorSummary,
    inlineInputError,
  );

  const clampedProgress = Math.max(0, Math.min(1, nav.loadProgress));
  loadProgressBar.style.transform = `scaleX(${isLoading ? Math.max(0.08, clampedProgress) : 0})`;
  loadProgressBar.classList.toggle("is-visible", isLoading);

  if (toolsVisibilityChanged || changedInternal) {
    alignBackdrop();
    syncChromeInput(changedInternal);
  }
}

function focusAndSelectAddress(): void {
  if (latestSnapshot && !isEditingAddress) {
    addressInput.value = addressDisplayFor(latestSnapshot);
  }
  addressInput.focus();
  addressInput.select();
  window.requestAnimationFrame(() => {
    if (!topRowEl.hidden) {
      addressInput.focus();
      addressInput.select();
    }
  });
}

async function triggerOverlay(overlay: ActiveOverlay): Promise<void> {
  closeDownloadDetails();
  const next = await invoke<ShellSnapshot>("toggle_overlay", { overlay });
  render(next);
}

async function init(): Promise<void> {
  mountIcons();
  newTabBtn.addEventListener("click", () => void runTabAction({ kind: "new" }));
  prevWallpaperBtn.addEventListener("click", () => void loadWallpaper(wallpaperIndex - 1));
  nextWallpaperBtn.addEventListener("click", () => void loadWallpaper(wallpaperIndex + 1));

  for (const button of document.querySelectorAll<HTMLButtonElement>("[data-window-action]")) {
    button.addEventListener("click", () => {
      void invoke("window_action", { action: button.dataset.windowAction });
    });
  }
  dragArea.addEventListener("mousedown", (event) => {
    if (event.button === 0 && event.detail === 1) {
      void invoke("window_action", { action: "drag" });
    }
  });
  dragArea.addEventListener("dblclick", () => void invoke("window_action", { action: "maximize" }));

  topRowEl.addEventListener("transitionend", (event) => {
    if (event.target === topRowEl) {
      toolsController.handleTransitionEnd(event.propertyName);
    }
  });

  sidebarDrawerEl.addEventListener("transitionend", (event) => {
    if (event.target === sidebarDrawerEl) {
      sidebarController.handleTransitionEnd(event.propertyName);
    }
  });

  popupPanelEl.addEventListener("transitionend", (event) => {
    if (event.target === popupPanelEl) {
      popupController.handleTransitionEnd(event.propertyName);
    }
  });

  closeDownloadsBtn.addEventListener("click", async () => {
    closeDownloadDetails();
    const next = await invoke<ShellSnapshot>("dismiss_popup_outside");
    render(next);
  });

  fullDownloadsBtn.addEventListener("click", async () => {
    closeDownloadDetails();
    const next = await invoke<ShellSnapshot>("open_downloads_tab");
    render(next);
  });

  downloadsSearchInput.addEventListener("input", () => {
    downloadsSearchQuery = downloadsSearchInput.value;
    if (latestSnapshot && latestSnapshot.activePage.kind === "downloads") {
      renderDownloadsHistoryPage(latestSnapshot.downloads);
    }
  });

  clearAllDownloadsBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("clear_finished_downloads");
    render(next);
  });

  closeDownloadDetailsBtn.addEventListener("click", () => closeDownloadDetails());
  detailCancelBtn.addEventListener("click", async () => {
    if (inspectedDownloadId === null) return;
    const next = await invoke<ShellSnapshot>("cancel_download", { id: inspectedDownloadId });
    render(next);
  });
  detailOpenBtn.addEventListener("click", async () => {
    if (inspectedDownloadId === null) return;
    const id = inspectedDownloadId;
    closeDownloadDetails();
    await handleOpenDownload(id);
  });

  pdfPrevPageBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    if (pdfCurrentPage > 1) {
      pdfCurrentPage -= 1;
      updatePdfToolbar(latestSnapshot.activePage.pageCount);
      scrollToPdfPage(pdfCurrentPage);
    }
  });

  pdfNextPageBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    if (pdfCurrentPage < latestSnapshot.activePage.pageCount) {
      pdfCurrentPage += 1;
      updatePdfToolbar(latestSnapshot.activePage.pageCount);
      scrollToPdfPage(pdfCurrentPage);
    }
  });

  pdfZoomOutBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    const idx = PDF_ZOOM_STEPS.indexOf(pdfZoomPercent as (typeof PDF_ZOOM_STEPS)[number]);
    if (idx > 0) {
      pdfZoomPercent = PDF_ZOOM_STEPS[idx - 1];
      void renderPdfDocument(
        latestSnapshot.activePage.path,
        latestSnapshot.activePage.filename,
        latestSnapshot.activePage.pageCount,
        true,
      );
    }
  });

  pdfZoomInBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    const idx = PDF_ZOOM_STEPS.indexOf(pdfZoomPercent as (typeof PDF_ZOOM_STEPS)[number]);
    if (idx >= 0 && idx < PDF_ZOOM_STEPS.length - 1) {
      pdfZoomPercent = PDF_ZOOM_STEPS[idx + 1];
      void renderPdfDocument(
        latestSnapshot.activePage.path,
        latestSnapshot.activePage.filename,
        latestSnapshot.activePage.pageCount,
        true,
      );
    }
  });

  pdfOpenExternalBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    void invoke("open_download_externally", { path: latestSnapshot.activePage.path });
  });

  pdfViewport.addEventListener(
    "scroll",
    () => {
      if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
      const frames = pdfPagesContainer.querySelectorAll<HTMLElement>(".pdf-page-frame");
      const midY = pdfViewport.getBoundingClientRect().top + pdfViewport.clientHeight * 0.35;
      for (const frame of frames) {
        const rect = frame.getBoundingClientRect();
        if (rect.bottom >= midY) {
          const p = Number(frame.dataset.page);
          if (Number.isFinite(p) && p !== pdfCurrentPage) {
            pdfCurrentPage = p;
            updatePdfToolbar(latestSnapshot.activePage.pageCount);
          }
          break;
        }
      }
    },
    { passive: true },
  );

  // Outside-click handling inside the unified shell:
  document.addEventListener("pointerdown", (event) => {
    if (!latestSnapshot) return;
    const target = event.target as HTMLElement | null;
    if (!target) return;

    const inDetails = Boolean(target.closest("#download-details-popup"));
    if (!downloadDetailsPopup.hidden && !inDetails) {
      closeDownloadDetails();
    }

    const inPopup = Boolean(target.closest("#popup-panel"));
    const inSidebar = Boolean(target.closest("#nimble-sidebar-drawer"));
    const inTopRow = Boolean(target.closest("#top-row"));
    const inTabBar = Boolean(target.closest(".tab-bar"));
    const inPicker = Boolean(target.closest("#wallpaper-picker"));
    const inOverlayTrigger = Boolean(
      target.closest("#btn-downloads") ||
        target.closest("#btn-extensions") ||
        target.closest("#btn-menu") ||
        target.closest("#btn-sidebar-toggle"),
    );

    if (isInternalPage(latestSnapshot.activePage)) {
      if (!inTopRow && !inTabBar && !inSidebar && !inPopup && !inDetails && !inPicker) {
        if (latestSnapshot.toolsVisible || latestSnapshot.activeOverlay !== null) {
          resetAddressEditing(latestSnapshot);
          void invoke<ShellSnapshot>("dismiss_tools_outside").then(render);
        }
        return;
      }
    }

    if (latestSnapshot.activePopup && !inPopup && !inDetails && !inOverlayTrigger) {
      void invoke<ShellSnapshot>("dismiss_popup_outside").then(render);
    }
  });

  await listen<ShellSnapshot>("shell:state", (event) => {
    render(event.payload);
  });

  await listen<FocusDirective>("shell:focus", (event) => {
    switch (event.payload.target) {
      case "sidebar-toggle":
        sidebarToggleBtn.focus();
        break;
      case "sidebar-drawer":
        sidebarDrawerEl.focus({ preventScroll: true });
        break;
      case "popup-panel":
        popupPanelEl.focus({ preventScroll: true });
        break;
      case "downloads-btn":
        downloadsBtn.focus();
        break;
      case "extensions-btn":
        extensionsBtn.focus();
        break;
      case "menu-btn":
        menuBtn.focus();
        break;
      case "address-bar":
        focusAndSelectAddress();
        break;
      default:
        break;
    }
  });

  sidebarToggleBtn.addEventListener("click", () => void triggerOverlay("sidebar"));
  downloadsBtn.addEventListener("click", () => void triggerOverlay("downloads"));
  extensionsBtn.addEventListener("click", () => void triggerOverlay("extensions"));
  menuBtn.addEventListener("click", () => void triggerOverlay("menu"));

  backBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("navigate_back");
    render(next);
  });

  forwardBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("navigate_forward");
    render(next);
  });

  reloadBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("reload_or_stop");
    render(next);
  });

  addressInput.addEventListener("focus", () => {
    isEditingAddress = true;
    omniboxPill.classList.add("is-focused");
    addressInput.select();
  });

  addressInput.addEventListener("input", () => {
    if (inlineInputError) {
      inlineInputError = null;
      if (latestSnapshot) {
        render(latestSnapshot);
      }
    }
  });

  addressInput.addEventListener("blur", () => {
    isEditingAddress = false;
    inlineInputError = null;
    omniboxPill.classList.remove("is-focused");
    if (latestSnapshot) {
      addressInput.value = addressDisplayFor(latestSnapshot);
      render(latestSnapshot);
    }
  });

  addressForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const raw = addressInput.value;
    try {
      inlineInputError = null;
      const next = await invoke<ShellSnapshot>("navigate_address", { input: raw });
      isEditingAddress = false;
      addressInput.blur();
      render(next);
    } catch (err) {
      inlineInputError = String(err);
      if (latestSnapshot) {
        render(latestSnapshot);
      }
      addressInput.focus();
    }
  });

  window.addEventListener("keydown", async (event) => {
    const activeTag = document.activeElement?.tagName;
    const isTypingInInput = activeTag === "INPUT" || activeTag === "TEXTAREA";

    if (
      latestSnapshot?.toolsVisible &&
      !isTypingInInput &&
      event.key === "/" &&
      !event.ctrlKey &&
      !event.altKey &&
      !event.metaKey &&
      !event.repeat
    ) {
      const now = performance.now();
      if (now - lastShellSlashTapMs <= 350) {
        lastShellSlashTapMs = 0;
        event.preventDefault();
        const next = await invoke<ShellSnapshot>("dismiss_tools_outside");
        render(next);
        return;
      }
      lastShellSlashTapMs = now;
      return;
    }
    lastShellSlashTapMs = 0;

    if (
      latestSnapshot?.toolsVisible &&
      event.ctrlKey &&
      !event.altKey &&
      event.key.toLowerCase() === "l"
    ) {
      event.preventDefault();
      focusAndSelectAddress();
      return;
    }

    if (event.key === "Escape") {
      event.preventDefault();
      if (!downloadDetailsPopup.hidden) {
        closeDownloadDetails();
        return;
      }
      if (document.activeElement === addressInput) {
        resetAddressEditing(latestSnapshot);
        if (latestSnapshot) render(latestSnapshot);
      }

      const next = await invoke<ShellSnapshot>("dismiss_active_overlay");
      render(next);
    }
  });

  const initial = await invoke<ShellSnapshot>("get_shell_state");
  render(initial);
  document.body.hidden = false;

  const observer = new ResizeObserver(() => {
    alignBackdrop();
    syncChromeInput();
  });
  observer.observe(document.body);
  observer.observe(topRowEl);
  observer.observe(sidebarDrawerEl);
  observer.observe(popupPanelEl);
  syncChromeInput(true);
}

void init();
