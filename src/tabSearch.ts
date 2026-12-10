import type { BrowserTab, ClosedTabSummary, ShellSnapshot, TabAction } from "./types";

type TabSearchOptions = {
  state: () => ShellSnapshot | null;
  run: (action: TabAction) => Promise<void>;
  copyTabQr: (url: string) => Promise<void>;
  openTabMenu?: (id: number, x: number, y: number) => void;
  syncInput: (immediate?: boolean) => void;
  restoreContentFocus: () => void;
  beforeOpen?: () => void;
};

function shareableHttpUrl(raw: string | null | undefined): string | null {
  const candidate = (raw ?? "").trim();
  if (!/^https?:\/\//i.test(candidate)) return null;
  try {
    return new URL(candidate).toString();
  } catch {
    return null;
  }
}

function buildQrActionButton(
  url: string | null,
  titleLabel: string,
  onCopy: (url: string) => Promise<void>,
): HTMLButtonElement {
  const qrBtn = document.createElement("button");
  qrBtn.type = "button";
  qrBtn.className = "tab-search-qr";
  qrBtn.tabIndex = -1;
  qrBtn.disabled = !url;
  qrBtn.setAttribute("aria-label", `Turn link into pastable QR for ${titleLabel}`);
  qrBtn.title = url ? "Turn link into pastable QR" : "QR unavailable for internal pages";
  qrBtn.innerHTML =
    '<svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path fill-rule="evenodd" d="M5 3h3.5a2 2 0 0 1 2 2v3.5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Zm1.15 2.4a.75.75 0 0 0-.75.75v1.2c0 .41.34.75.75.75h1.2c.41 0 .75-.34.75-.75v-1.2a.75.75 0 0 0-.75-.75h-1.2ZM15.5 3H19a2 2 0 0 1 2 2v3.5a2 2 0 0 1-2 2h-3.5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Zm1.15 2.4a.75.75 0 0 0-.75.75v1.2c0 .41.34.75.75.75h1.2c.41 0 .75-.34.75-.75v-1.2a.75.75 0 0 0-.75-.75h-1.2ZM5 13.5h3.5a2 2 0 0 1 2 2V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-3.5a2 2 0 0 1 2-2Zm1.15 2.4a.75.75 0 0 0-.75.75v1.2c0 .41.34.75.75.75h1.2c.41 0 .75-.34.75-.75v-1.2a.75.75 0 0 0-.75-.75h-1.2Z" clip-rule="evenodd"/><rect x="13.5" y="13.5" width="3.2" height="3.2" rx="1"/><rect x="17.8" y="13.5" width="3.2" height="7.5" rx="1"/><rect x="13.5" y="17.8" width="3.2" height="3.2" rx="1"/></svg>';
  qrBtn.addEventListener("click", (event) => {
    event.stopPropagation();
    if (url) {
      void onCopy(url);
    }
  });
  return qrBtn;
}

type SearchRowAction =
  | { kind: "open"; id: number }
  | { kind: "closed"; index: number };

function displayHost(url: string, pageKind: string): string {
  if (pageKind === "new-tab") return "nimble://newtab";
  if (pageKind === "downloads") return "nimble://downloads";
  if (pageKind === "history") return "nimble://history";
  if (pageKind === "settings") return "nimble://settings";
  if (pageKind === "privacy-policy") return "nimble://privacy-policy";
  if (pageKind === "legal-terms") return "nimble://legal-terms";
  if (pageKind === "pdf-viewer") return "local PDF";
  if (!url) return "nimble://newtab";
  try {
    const parsed = new URL(url);
    return parsed.hostname || url;
  } catch {
    return url;
  }
}

export function formatRelativeTime(epochMs: number, nowMs = Date.now()): string {
  const diffSec = Math.max(0, Math.floor((nowMs - epochMs) / 1000));
  if (diffSec < 60) return "just now";
  const mins = Math.floor(diffSec / 60);
  if (mins === 1) return "1 min ago";
  if (mins < 60) return `${mins} mins ago`;
  const hours = Math.floor(mins / 60);
  if (hours === 1) return "1 hour ago";
  if (hours < 24) return `${hours} hours ago`;
  const days = Math.floor(hours / 24);
  return days === 1 ? "1 day ago" : `${days} days ago`;
}

function buildFallbackIcon(pageKind: string): Element {
  if (pageKind === "new-tab" || pageKind === "settings") {
    const mark = document.createElement("span");
    mark.className = "tab-search-nimble-mark";
    mark.setAttribute("aria-hidden", "true");
    return mark;
  }
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("width", "15");
  svg.setAttribute("height", "15");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "currentColor");
  svg.setAttribute("aria-hidden", "true");
  if (pageKind === "downloads") {
    svg.innerHTML =
      '<path d="M12 2.8c.7 0 1.25.55 1.25 1.25v6.6l1.9-1.9a1.25 1.25 0 0 1 1.76 1.77l-4.03 4.03a1.25 1.25 0 0 1-1.76 0L7.1 10.52a1.25 1.25 0 1 1 1.76-1.77l1.9 1.9v-6.6c0-.7.55-1.25 1.24-1.25Z"/><path d="M4.5 13H7l2.7 2.8a3.2 3.2 0 0 0 4.6 0L17 13h2.5a2.5 2.5 0 0 1 2.5 2.5v2.8a2.5 2.5 0 0 1-2.5 2.5h-15A2.5 2.5 0 0 1 2 18.3v-2.8A2.5 2.5 0 0 1 4.5 13Z"/>';
  } else if (pageKind === "history") {
    svg.innerHTML =
      '<path fill-rule="evenodd" d="M12 2.5a9.5 9.5 0 1 0 9.5 9.5A9.51 9.51 0 0 0 12 2.5Zm.05 4.2a1.3 1.3 0 0 1 1.3 1.3v3.52l2.46 1.48a1.3 1.3 0 1 1-1.34 2.23l-3.1-1.86a1.3 1.3 0 0 1-.62-1.11V8a1.3 1.3 0 0 1 1.3-1.3Z" clip-rule="evenodd"/>';
  } else {
    svg.innerHTML =
      '<path fill-rule="evenodd" d="M5.2 4h13.6A3.2 3.2 0 0 1 22 7.2v9.6a3.2 3.2 0 0 1-3.2 3.2H5.2A3.2 3.2 0 0 1 2 16.8V7.2A3.2 3.2 0 0 1 5.2 4Zm0 5.6v7.2c0 .44.36.8.8.8h12c.44 0 .8-.36.8-.8V9.6H5.2Z"/>';
  }
  return svg;
}

function buildIconTile(faviconDataUrl: string | null, pageKind: string): HTMLElement {
  const tile = document.createElement("span");
  tile.className = "tab-search-icon-tile";
  if (pageKind === "web" && faviconDataUrl) {
    const img = document.createElement("img");
    img.src = faviconDataUrl;
    img.width = 16;
    img.height = 16;
    img.alt = "";
    img.decoding = "async";
    tile.append(img);
  } else {
    tile.append(buildFallbackIcon(pageKind));
  }
  return tile;
}

export function createTabSearch(options: TabSearchOptions) {
  const trigger = document.getElementById("btn-tab-search") as HTMLButtonElement;
  const layer = document.getElementById("tab-search-layer") as HTMLElement;
  const popover = document.getElementById("tab-search-popover") as HTMLElement;
  const input = document.getElementById("tab-search-input") as HTMLInputElement;
  const openSection = document.getElementById("tab-search-open-section") as HTMLElement;
  const openList = document.getElementById("tab-search-open-list") as HTMLElement;
  const closedSection = document.getElementById("tab-search-closed-section") as HTMLElement;
  const closedToggle = document.getElementById("tab-search-closed-toggle") as HTMLButtonElement;
  const closedList = document.getElementById("tab-search-closed-list") as HTMLElement;
  const emptyMsg = document.getElementById("tab-search-empty") as HTMLElement;

  let openState = false;
  let closedCollapsed = false;
  let highlightedIndex = 0;
  let rowActions: SearchRowAction[] = [];
  let rowElements: HTMLElement[] = [];
  const lastActiveByTab = new Map<number, number>();
  let lastObservedActiveTab: number | null = null;

  function trackTabActivity(state: ShellSnapshot): void {
    const now = Date.now();
    const alive = new Set<number>();
    for (const tab of state.tabs) {
      alive.add(tab.id);
      if (!lastActiveByTab.has(tab.id)) {
        lastActiveByTab.set(tab.id, now);
      }
    }
    if (lastObservedActiveTab !== state.activeTab) {
      if (lastObservedActiveTab !== null && alive.has(lastObservedActiveTab)) {
        lastActiveByTab.set(lastObservedActiveTab, now);
      }
      lastActiveByTab.set(state.activeTab, now);
      lastObservedActiveTab = state.activeTab;
    }
    for (const id of Array.from(lastActiveByTab.keys())) {
      if (!alive.has(id)) lastActiveByTab.delete(id);
    }
  }

  function applyHighlight(nextIndex: number): void {
    if (rowElements.length === 0) {
      highlightedIndex = -1;
      return;
    }
    highlightedIndex = ((nextIndex % rowElements.length) + rowElements.length) % rowElements.length;
    rowElements.forEach((el, idx) => {
      const selected = idx === highlightedIndex;
      el.classList.toggle("is-highlighted", selected);
      el.setAttribute("aria-selected", String(selected));
      if (selected) {
        el.scrollIntoView({ block: "nearest" });
      }
    });
  }

  function activateRow(action: SearchRowAction): void {
    close(false);
    if (action.kind === "open") {
      void options.run({ kind: "select", id: action.id });
    } else {
      void options.run({ kind: "reopen-closed-at", index: action.index });
    }
  }

  function renderRows(state: ShellSnapshot): void {
    const query = input.value.trim().toLowerCase();
    const now = Date.now();

    const matches = (title: string, url: string) => {
      if (!query) return true;
      return title.toLowerCase().includes(query) || url.toLowerCase().includes(query);
    };

    const openTabs: BrowserTab[] = state.tabs.filter((t) => matches(t.title, t.url));
    const closedTabs: Array<{ item: ClosedTabSummary; index: number }> = (state.closedTabs ?? [])
      .map((item, index) => ({ item, index }))
      .filter(({ item }) => matches(item.title, item.url));

    openList.replaceChildren();
    closedList.replaceChildren();
    rowActions = [];
    rowElements = [];

    for (const tab of openTabs) {
      const rowIndex = rowElements.length;
      const row = document.createElement("div");
      row.className = "tab-search-row";
      row.setAttribute("role", "option");
      if (tab.id === state.activeTab) row.classList.add("is-current");

      const mainBtn = document.createElement("button");
      mainBtn.type = "button";
      mainBtn.className = "tab-search-row-btn";
      mainBtn.tabIndex = -1;

      const iconTile = buildIconTile(tab.faviconDataUrl, tab.pageKind);
      const meta = document.createElement("span");
      meta.className = "tab-search-meta";

      const titleEl = document.createElement("span");
      titleEl.className = "tab-search-title";
      titleEl.textContent = tab.title || "New tab";

      const subEl = document.createElement("span");
      subEl.className = "tab-search-sub";
      const host = displayHost(tab.url, tab.pageKind);
      const timeLabel = tab.id === state.activeTab
        ? "Active now"
        : formatRelativeTime(lastActiveByTab.get(tab.id) ?? now, now);
      subEl.textContent = `${host} · ${timeLabel}`;

      meta.append(titleEl, subEl);
      mainBtn.append(iconTile, meta);
      mainBtn.addEventListener("click", () => activateRow({ kind: "open", id: tab.id }));

      const shareUrl = shareableHttpUrl(tab.committedUrl || tab.url);
      const qrBtn = buildQrActionButton(shareUrl, tab.title || "tab", options.copyTabQr);

      const closeBtn = document.createElement("button");
      closeBtn.type = "button";
      closeBtn.className = "tab-search-close";
      closeBtn.tabIndex = -1;
      closeBtn.setAttribute("aria-label", `Close ${tab.title}`);
      closeBtn.title = `Close ${tab.title}`;
      closeBtn.innerHTML =
        '<svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M6.4 6.4a1.4 1.4 0 0 1 2 0L12 10l3.6-3.6a1.4 1.4 0 0 1 2 2L14 12l3.6 3.6a1.4 1.4 0 0 1-2 2L12 14l-3.6 3.6a1.4 1.4 0 0 1-2-2L10 12 6.4 8.4a1.4 1.4 0 0 1 0-2Z"/></svg>';
      closeBtn.addEventListener("click", (event) => {
        event.stopPropagation();
        void options.run({ kind: "close", id: tab.id });
      });

      row.addEventListener("pointerenter", () => applyHighlight(rowIndex));
      row.addEventListener("contextmenu", (event) => {
        event.preventDefault();
        event.stopPropagation();
        options.openTabMenu?.(tab.id, event.clientX, event.clientY);
      });
      row.append(mainBtn, qrBtn, closeBtn);
      openList.append(row);
      rowElements.push(row);
      rowActions.push({ kind: "open", id: tab.id });
    }

    openSection.hidden = openTabs.length === 0;

    const showClosed = closedTabs.length > 0;
    closedSection.hidden = !showClosed;
    closedToggle.setAttribute("aria-expanded", String(!closedCollapsed));
    closedList.hidden = closedCollapsed;

    if (showClosed && !closedCollapsed) {
      for (const { item, index } of closedTabs) {
        const rowIndex = rowElements.length;
        const row = document.createElement("div");
        row.className = "tab-search-row";
        row.setAttribute("role", "option");

        const mainBtn = document.createElement("button");
        mainBtn.type = "button";
        mainBtn.className = "tab-search-row-btn";
        mainBtn.tabIndex = -1;

        const iconTile = buildIconTile(item.faviconDataUrl, item.pageKind);
        const meta = document.createElement("span");
        meta.className = "tab-search-meta";

        const titleEl = document.createElement("span");
        titleEl.className = "tab-search-title";
        titleEl.textContent = item.title || item.url || "Closed tab";

        const subEl = document.createElement("span");
        subEl.className = "tab-search-sub";
        const host = displayHost(item.url, item.pageKind);
        const rel = item.closedAtMs ? formatRelativeTime(item.closedAtMs, now) : "recently";
        subEl.textContent = `${host} · ${rel}`;

        meta.append(titleEl, subEl);
        mainBtn.append(iconTile, meta);
        mainBtn.addEventListener("click", () => activateRow({ kind: "closed", index }));
        row.addEventListener("pointerenter", () => applyHighlight(rowIndex));

        const closedShareUrl = shareableHttpUrl(item.url);
        const qrBtn = buildQrActionButton(
          closedShareUrl,
          item.title || item.url || "closed tab",
          options.copyTabQr,
        );
        row.append(mainBtn, qrBtn);
        closedList.append(row);
        rowElements.push(row);
        rowActions.push({ kind: "closed", index });
      }
    }

    emptyMsg.hidden = openTabs.length > 0 || closedTabs.length > 0;
    applyHighlight(Math.min(highlightedIndex < 0 ? 0 : highlightedIndex, Math.max(0, rowElements.length - 1)));
  }

  function open(): void {
    const state = options.state();
    if (!state) return;
    if (openState) {
      input.focus();
      input.select();
      return;
    }
    options.beforeOpen?.();
    openState = true;
    highlightedIndex = 0;
    input.value = "";
    layer.hidden = false;
    trigger.classList.add("is-active");
    trigger.setAttribute("aria-expanded", "true");
    renderRows(state);
    options.syncInput(true);
    window.requestAnimationFrame(() => {
      if (openState) input.focus({ preventScroll: true });
    });
  }

  function close(restoreFocus = true): void {
    if (!openState) return;
    openState = false;
    layer.hidden = true;
    trigger.classList.remove("is-active");
    trigger.setAttribute("aria-expanded", "false");
    options.syncInput(true);
    if (restoreFocus) {
      const state = options.state();
      if (state && state.activePage.kind === "web") {
        options.restoreContentFocus();
      } else {
        trigger.focus({ preventScroll: true });
      }
    }
  }

  function toggle(): void {
    if (openState) close(true);
    else open();
  }

  trigger.addEventListener("click", (event) => {
    event.stopPropagation();
    toggle();
  });

  layer.addEventListener("pointerdown", (event) => {
    if (event.target === layer) {
      close(true);
    }
  });
  layer.addEventListener("contextmenu", (event) => {
    if (event.target !== input) event.preventDefault();
  });

  closedToggle.addEventListener("click", () => {
    closedCollapsed = !closedCollapsed;
    const state = options.state();
    if (state) renderRows(state);
    input.focus({ preventScroll: true });
  });

  input.addEventListener("input", () => {
    highlightedIndex = 0;
    const state = options.state();
    if (state) renderRows(state);
  });

  popover.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close(true);
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      applyHighlight(highlightedIndex + 1);
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      applyHighlight(highlightedIndex - 1);
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      const action = rowActions[highlightedIndex];
      if (action) activateRow(action);
    }
  });

  return {
    isOpen: () => openState,
    open,
    close,
    toggle,
    render(state: ShellSnapshot, workspaceChanged: boolean) {
      trackTabActivity(state);
      if (workspaceChanged && openState) {
        close(false);
        return;
      }
      if (openState) {
        renderRows(state);
      }
    },
  };
}
