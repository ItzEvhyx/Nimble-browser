import "@fontsource/dm-sans/latin-400.css";
import "@fontsource/dm-sans/latin-500.css";
import "@fontsource/dm-sans/latin-600.css";
import "@fontsource/dm-sans/latin-700.css";
import "@fontsource/rubik/latin-700.css";
import { nimbleExt } from "../client";
import type {
  BetterMarksBookmark,
  BetterMarksCategory,
  BetterMarksShortcutMap,
  BetterMarksState,
  NimbleExtHostEvent,
} from "../types";
import { bgCrop, resetFileInput, saveLocalBackgroundWithCrop } from "./bg-crop";
import {
  ensureFontLoaded,
  isAllowedGoogleFontStylesheetUrl,
  loadFontFromUrl,
  loadFontPanelFonts,
  sanitizeCustomFontFamily,
} from "./fonts";
import {
  type BetterMarksAppearance,
  FAVOURITES_ID,
  NIMBLE_AUTO_BG,
  buildExportPayload,
  createDefaultSettings,
  createDefaultState,
  extractImageUrlFromCssBg,
  hexToRgb,
  isLightColor,
  isSafeBetterMarksBackgroundValue,
  isSafeRasterImageDataUrl,
  isValidHex,
  mergeImportedCategories,
  normalizeHex,
  parseBetterMarksExport,
  resolveNimbleTheme,
} from "./logic";
import { BETTERMARKS_DEFAULT_SHORTCUTS } from "./manifest";

import bgIconUrl from "./assets/icons/bg_icon.png";
import colorIconUrl from "./assets/icons/color_icon.png";
import exportIconUrl from "./assets/icons/export_icon.png";
import fontIconUrl from "./assets/icons/font_icon.png";
import keycapIconUrl from "./assets/icons/keycap_icon.png";
import searchIconUrl from "./assets/icons/search_icon.png";
import logoUrl from "./assets/logo/bettermark_logo.png";

const ASSET_MAP: Record<string, string> = {
  logo: logoUrl,
  bg: bgIconUrl,
  font: fontIconUrl,
  color: colorIconUrl,
  keycap: keycapIconUrl,
  export: exportIconUrl,
  search: searchIconUrl,
};

let state: BetterMarksState = createDefaultState();
let browserAppearance: BetterMarksAppearance =
  new URLSearchParams(window.location.search).get("appearance") === "light" ? "light" : "dark";

let pendingCategoryBg: string | null = null;
let pendingCategoryBgAssetId: string | null = null;

let bgPanelDirty = false;
let colorPanelDirty = false;
let fontPanelDirty = false;

let editingCategoryId: string | null = null;
let editingNameAllowed = true;

let categoriesRow!: HTMLElement;
let bookmarksList!: HTMLElement;
let searchInput!: HTMLInputElement;
let modalAddCategory!: HTMLElement;
let modalAddBookmark!: HTMLElement;
let modalImport!: HTMLElement;
let panelBg!: HTMLElement;
let panelFont!: HTMLElement;
let panelColor!: HTMLElement;
let modalAbout!: HTMLElement;
let modalShortcuts!: HTMLElement;

const faviconCache = new Map<string, string | null>();
const faviconPending = new Map<string, Promise<string | null>>();

let pendingImportFile: { filename: string; content: string } | null = null;

function mountBundledIconMasks(): void {
  document.querySelectorAll<HTMLElement>("[data-asset]").forEach((el) => {
    const key = el.dataset.asset;
    if (!key) return;
    const url = ASSET_MAP[key];
    if (!url) return;
    el.style.webkitMaskImage = `url("${url}")`;
    el.style.maskImage = `url("${url}")`;
  });
}

function hydrateUI(): void {
  applySettings();
  applySidebarState();
  renderCategories();
  renderBookmarks(searchInput.value.trim());
  syncAboutShortcuts();
}

function deferCustomFonts(): void {
  const run = () => restoreCustomFonts();
  if (typeof requestIdleCallback === "function") {
    requestIdleCallback(run, { timeout: 2500 });
  } else {
    window.setTimeout(run, 150);
  }
}

const SAFE_ERROR_NAME_RE = /^(?:[A-Z][A-Za-z]{0,24})?(?:Error|Exception)$/;
const SAFE_ERROR_CODE_RE = /^(?:E[A-Z]{2,15}|ERR_[A-Z0-9_]{1,20})$/;

function summarizeDiagnosticError(err: unknown): string {
  if (err === null) return "null_error";
  if (err === undefined) return "unknown_error";
  if (typeof err === "string") return "ipc_or_string_error";
  if (typeof err === "number" && Number.isInteger(err) && Math.abs(err) < 100_000) {
    return `code=${err}`;
  }
  if (typeof err !== "object") return `${typeof err}_error`;
  const record = err as { name?: unknown; code?: unknown };
  const parts: string[] = [];
  if (typeof record.name === "string" && SAFE_ERROR_NAME_RE.test(record.name)) {
    parts.push(record.name);
  }
  if (
    typeof record.code === "number" &&
    Number.isInteger(record.code) &&
    Math.abs(record.code) < 100_000
  ) {
    parts.push(`code=${record.code}`);
  } else if (typeof record.code === "string" && SAFE_ERROR_CODE_RE.test(record.code)) {
    parts.push(`code=${record.code}`);
  }
  return parts.length > 0 ? parts.join(", ") : "object_error";
}

async function persistState(): Promise<void> {
  try {
    await nimbleExt.bettermarks.saveState(state);
  } catch (err) {
    console.warn(`[BetterMarks] Failed to save state (${summarizeDiagnosticError(err)})`);
  }
}

async function reloadStateFromHost(): Promise<void> {
  try {
    const [loaded, hostAppearance] = await Promise.all([
      nimbleExt.bettermarks.loadState(),
      nimbleExt.ui.getAppearance().catch(() => browserAppearance),
    ]);
    browserAppearance = hostAppearance === "light" ? "light" : "dark";
    state = {
      version: loaded.version || 1,
      selectedCategoryId: loaded.selectedCategoryId ?? null,
      settings: Object.assign(createDefaultSettings(), loaded.settings || {}),
      categories: Array.isArray(loaded.categories) ? loaded.categories : [],
    };
    if (!state.settings.customShortcuts) {
      state.settings.customShortcuts = { ...BETTERMARKS_DEFAULT_SHORTCUTS };
    }
    hydrateUI();
    void ensureFontLoaded(state.settings.font);
    deferCustomFonts();
  } catch (err) {
    console.warn(`[BetterMarks] Failed to load state (${summarizeDiagnosticError(err)})`);
    hydrateUI();
  } finally {
    document.body.style.opacity = "1";
  }
}

// =============================================
// INIT
// =============================================
document.addEventListener("DOMContentLoaded", () => {
  document.documentElement.classList.add("iframe-mode");
  document.body.classList.add("iframe-mode");

  categoriesRow = document.getElementById("categories-row")!;
  bookmarksList = document.getElementById("bookmarks-list")!;
  searchInput = document.getElementById("search-input") as HTMLInputElement;
  modalAddCategory = document.getElementById("modal-add-category")!;
  modalAddBookmark = document.getElementById("modal-add-bookmark")!;
  modalImport = document.getElementById("modal-import")!;
  panelBg = document.getElementById("panel-bg")!;
  panelFont = document.getElementById("panel-font")!;
  panelColor = document.getElementById("panel-color")!;
  modalAbout = document.getElementById("modal-about")!;
  modalShortcuts = document.getElementById("modal-shortcuts")!;

  mountBundledIconMasks();
  bgCrop.init();
  bindEvents();
  bindKeyboardShortcuts();
  initRectSelect();

  window.addEventListener("message", (e: MessageEvent) => {
    if (e.origin !== window.location.origin) return;
    if (e.data && e.data.type === "bm-wheel") {
      bookmarksList.scrollTop += Number(e.data.deltaY || 0);
      return;
    }
    const hostEvent = e.data as NimbleExtHostEvent | undefined;
    if (hostEvent?.channel === "nimble-ext-event" && hostEvent.event === "state-updated") {
      void reloadStateFromHost();
    } else if (
      hostEvent?.channel === "nimble-ext-event" &&
      hostEvent.event === "appearance-changed"
    ) {
      const next = (hostEvent.payload as { appearance?: string } | undefined)?.appearance;
      if (next === "light" || next === "dark") {
        browserAppearance = next;
        applySettings();
      }
    }
  });

  void reloadStateFromHost();
});

// =============================================
// SIDEBAR & MODAL THEMING
// =============================================
function applySidebarState(): void {
  const sidebar = document.getElementById("sidebar")!;
  const fab = document.getElementById("fab-hamburger")!;
  if (state.settings.sidebarHidden) {
    sidebar.classList.add("sidebar-hidden");
    document.body.classList.add("sidebar-collapsed");
    fab.classList.remove("hidden");
    fab.classList.add("visible");
  } else {
    sidebar.classList.remove("sidebar-hidden");
    document.body.classList.remove("sidebar-collapsed");
    fab.classList.add("hidden");
    fab.classList.remove("visible");
  }
}

function toggleSidebar(): void {
  state.settings.sidebarHidden = !state.settings.sidebarHidden;
  void persistState();
  applySidebarState();
}

function resolveModalBg(): string {
  return resolveNimbleTheme(state.settings, browserAppearance).modalBg;
}

function applyModalBg(): void {
  const color = resolveModalBg();
  document.documentElement.style.setProperty("--modal-bg", color);
  document.querySelectorAll<HTMLElement>(".modal").forEach((m) => {
    m.style.background = color;
  });
}

function applyModalTextAdaptation(): void {
  document.documentElement.classList.toggle("modal-light", isLightColor(resolveModalBg()));
}

function applySettings(): void {
  const root = document.documentElement;
  const resolved = resolveNimbleTheme(state.settings, browserAppearance);
  const safeBg = isSafeBetterMarksBackgroundValue(resolved.bg)
    ? resolved.bg
    : browserAppearance === "light"
      ? "#eaeaf0"
      : "#1f1f23";
  root.style.setProperty("--accent", resolved.accent);
  root.style.setProperty("--accent-fg", resolved.accentFg);
  root.style.setProperty("--font", state.settings.font);
  root.dataset.nimbleTheme = browserAppearance;
  root.dataset.nimbleSurface = resolved.isLightSurface ? "light" : "dark";
  void ensureFontLoaded(state.settings.font);

  if (state.settings.bgType === "none" && !resolved.isAdaptive) {
    document.body.style.background = safeBg;
    document.body.style.backgroundImage = "none";
    root.style.background = safeBg;
  } else {
    document.body.style.background = safeBg;
    root.style.background = safeBg;
  }

  document.body.classList.toggle("bg-dimmed", state.settings.bgType === "image");

  const preview = document.getElementById("accent-hex-preview");
  if (preview) preview.style.background = resolved.accent;
  applyModalBg();
  applyModalTextAdaptation();
}

// =============================================
// CUSTOM FONTS
// =============================================
function restoreCustomFonts(): void {
  (state.settings.customFonts || []).forEach((cf) => {
    const safeFamily = sanitizeCustomFontFamily(cf.family);
    if (!safeFamily || !isAllowedGoogleFontStylesheetUrl(cf.url)) return;
    loadFontFromUrl(cf.url);
    appendFontOption(cf.label || safeFamily, safeFamily);
  });
}

function appendFontOption(label: string, family: string, scrollIntoView = false): void {
  const safeFamily = sanitizeCustomFontFamily(family);
  if (!safeFamily) return;
  const fontOptions = document.getElementById("font-options")!;
  const cssFamily = `'${safeFamily}', sans-serif`;
  if (document.querySelector(`.font-opt[data-font="${CSS.escape(cssFamily)}"]`)) return;
  const btn = document.createElement("button");
  btn.className = "font-opt";
  btn.dataset.font = cssFamily;
  btn.style.fontFamily = cssFamily;
  const customBadge = document.createElement("span");
  customBadge.style.cssText = "font-size:10px;opacity:0.5;margin-left:4px";
  customBadge.textContent = "custom";
  btn.append(document.createTextNode(`${label} `), customBadge);
  btn.addEventListener("click", () => selectFont(btn, cssFamily));
  fontOptions.prepend(btn);
  if (scrollIntoView) btn.scrollIntoView({ behavior: "smooth", block: "nearest" });
}

function selectFont(btn: HTMLElement, cssFamily: string): void {
  document.querySelectorAll(".font-opt").forEach((f) => f.classList.remove("selected"));
  btn.classList.add("selected");
  state.settings.font = cssFamily;
  document.documentElement.style.setProperty("--font", cssFamily);
  void persistState();
  window.setTimeout(() => {
    closeModal(panelFont);
    clearSidebarActive();
  }, 120);
}

// =============================================
// FAVICON RESOLUTION (local cache via Rust)
// =============================================
function resolveDomainFavicon(domain: string, imgEl: HTMLImageElement): void {
  if (!domain) {
    imgEl.style.display = "none";
    return;
  }
  if (faviconCache.has(domain)) {
    const cached = faviconCache.get(domain);
    if (cached) {
      imgEl.src = cached;
      imgEl.style.display = "";
    } else {
      imgEl.style.display = "none";
    }
    return;
  }

  let promise = faviconPending.get(domain);
  if (!promise) {
    promise = nimbleExt.bettermarks
      .getFavicon(domain)
      .then((res) => {
        faviconCache.set(domain, res);
        faviconPending.delete(domain);
        return res;
      })
      .catch(() => {
        faviconCache.set(domain, null);
        faviconPending.delete(domain);
        return null;
      });
    faviconPending.set(domain, promise);
  }

  imgEl.style.display = "none";
  void promise.then((dataUrl) => {
    if (!imgEl.isConnected) return;
    if (dataUrl) {
      imgEl.src = dataUrl;
      imgEl.style.display = "";
    }
  });
}

// =============================================
// PIN / FAVOURITES
// =============================================
function togglePin(catId: string, bmId: string): void {
  const cat = state.categories.find((c) => c.id === catId);
  if (!cat) return;
  const bm = cat.bookmarks.find((b) => b.id === bmId);
  if (!bm) return;
  bm.pinned = !bm.pinned;
  void persistState();
  updateCategoryPinBadge(catId);
  renderBookmarks(searchInput.value.trim());
}

function updateCategoryPinBadge(catId: string): void {
  const catCard = categoriesRow.querySelector<HTMLElement>(`.category-card[data-id="${catId}"]`);
  if (catCard) {
    const cat = state.categories.find((c) => c.id === catId);
    const pinnedCount = cat ? (cat.bookmarks || []).filter((b) => b.pinned).length : 0;
    let badge = catCard.querySelector<HTMLElement>(".cat-pin-badge");
    if (pinnedCount > 0) {
      if (!badge) {
        badge = document.createElement("span");
        badge.className = "cat-pin-badge";
        catCard.appendChild(badge);
      }
      badge.textContent = `★ ${pinnedCount}`;
    } else if (badge) {
      badge.remove();
    }
  }
  const favCard = categoriesRow.querySelector<HTMLElement>(
    `.category-card[data-id="${FAVOURITES_ID}"]`,
  );
  if (favCard) {
    const totalPinned = state.categories.reduce(
      (n, c) => n + (c.bookmarks || []).filter((b) => b.pinned).length,
      0,
    );
    const countEl = favCard.querySelector(".fav-count");
    if (countEl) countEl.textContent = `${totalPinned} saved`;
  }
}

// =============================================
// RENDER CATEGORIES & BOOKMARKS
// =============================================
function buildEditBtn(catId: string, nameAllowed: boolean): HTMLButtonElement {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "category-edit";
  btn.title = nameAllowed ? "Edit category" : "Edit background";
  btn.setAttribute("aria-label", btn.title);
  btn.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 1 1 3 3L7 19l-4 1 1-4Z"/></svg>`;
  btn.addEventListener("click", (e) => {
    e.stopPropagation();
    openEditCategoryModal(catId, nameAllowed);
  });
  return btn;
}

function applyCardBackground(card: HTMLElement, bg: string | null | undefined): void {
  if (!bg || !isSafeBetterMarksBackgroundValue(bg)) return;
  const trimmed = bg.trim();
  if (isSafeRasterImageDataUrl(trimmed)) {
    card.style.backgroundImage = `url('${trimmed}')`;
  } else {
    card.style.background = trimmed;
  }
}

function renderCategories(): void {
  categoriesRow.querySelectorAll(".category-card").forEach((el) => el.remove());
  categoriesRow.querySelectorAll(".drop-indicator").forEach((el) => el.remove());

  const totalPinned = state.categories.reduce(
    (n, c) => n + (c.bookmarks || []).filter((b) => b.pinned).length,
    0,
  );
  const favCard = document.createElement("div");
  favCard.className =
    "category-card favourites-card" + (state.selectedCategoryId === FAVOURITES_ID ? " selected" : "");
  favCard.dataset.id = FAVOURITES_ID;

  if (state.settings.favouritesBg) {
    favCard.classList.add("has-custom-bg");
    applyCardBackground(favCard, state.settings.favouritesBg);
    favCard.style.backgroundSize = "cover";
    favCard.style.backgroundPosition = "center";
  }

  favCard.innerHTML = `
    <div class="favourites-card-body">
      <span class="favourites-star" aria-hidden="true">★</span>
      <span class="category-label favourites-label">Favourites</span>
      <span class="fav-count">${totalPinned} saved</span>
    </div>`;
  favCard.appendChild(buildEditBtn(FAVOURITES_ID, false));
  favCard.addEventListener("click", () => selectCategory(FAVOURITES_ID));
  categoriesRow.appendChild(favCard);

  state.categories.forEach((cat) => {
    const card = document.createElement("div");
    card.className = "category-card" + (state.selectedCategoryId === cat.id ? " selected" : "");
    card.dataset.id = cat.id;
    if (cat.bg) {
      card.classList.add("has-custom-bg");
      applyCardBackground(card, cat.bg);
    }
    const label = document.createElement("span");
    label.className = "category-label";
    label.textContent = cat.name;

    const editBtn = buildEditBtn(cat.id, true);

    const delBtn = document.createElement("button");
    delBtn.className = "category-delete";
    delBtn.textContent = "✕";
    delBtn.title = "Delete category";
    delBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      void deleteCategory(cat.id);
    });

    card.appendChild(label);
    card.appendChild(editBtn);
    card.appendChild(delBtn);

    const pinnedCount = (cat.bookmarks || []).filter((b) => b.pinned).length;
    if (pinnedCount > 0) {
      const badge = document.createElement("span");
      badge.className = "cat-pin-badge";
      badge.textContent = `★ ${pinnedCount}`;
      card.appendChild(badge);
    }

    card.addEventListener("click", () => selectCategory(cat.id));
    bindCardDrag(card);
    categoriesRow.appendChild(card);
  });
}

function renderBookmarks(filterText = ""): void {
  if (filterText) {
    renderSearchResults(filterText);
    return;
  }
  bookmarksList.innerHTML = "";

  if (state.selectedCategoryId === FAVOURITES_ID) {
    const allPinned: Array<{ bm: BetterMarksBookmark; catId: string; catName: string }> = [];
    state.categories.forEach((cat) => {
      (cat.bookmarks || [])
        .filter((b) => b.pinned)
        .forEach((bm) => {
          allPinned.push({ bm, catId: cat.id, catName: cat.name });
        });
    });

    if (allPinned.length === 0) {
      const msg = document.createElement("div");
      msg.className = "empty-state";
      msg.innerHTML = `<span style="font-size:28px">★</span><p>No favourites yet.<br>Pin bookmarks using the ★ button.</p>`;
      bookmarksList.appendChild(msg);
      return;
    }

    allPinned.forEach(({ bm, catId, catName }, index) => {
      bookmarksList.appendChild(buildBookmarkItem(bm, catId, index, catName));
    });
    return;
  }

  const cat = state.categories.find((c) => c.id === state.selectedCategoryId);
  if (!cat) {
    bookmarksList.appendChild(buildEmptyState());
    return;
  }

  const bms = cat.bookmarks || [];
  const pinned = bms.filter((b) => b.pinned);
  const unpinned = bms.filter((b) => !b.pinned);

  if (pinned.length > 0) {
    const label = document.createElement("div");
    label.className = "pinned-section-label";
    label.innerHTML = `<span>★</span> Pinned`;
    bookmarksList.appendChild(label);
    pinned.forEach((bm, i) => bookmarksList.appendChild(buildBookmarkItem(bm, cat.id, i)));
  }

  if (pinned.length > 0 && unpinned.length > 0) {
    const dividerWrap = document.createElement("div");
    dividerWrap.className = "pinned-divider-wrap";
    dividerWrap.innerHTML = `<div class="pinned-divider-line"></div><span class="pinned-divider-label">All Bookmarks</span><div class="pinned-divider-line"></div>`;
    bookmarksList.appendChild(dividerWrap);
  }

  if (unpinned.length === 0 && pinned.length === 0) {
    const msg = document.createElement("div");
    msg.className = "empty-state";
    msg.innerHTML = `<svg width="36" height="36" viewBox="0 0 24 24" fill="none" opacity="0.3"><path d="M5 4H19V21L12 17L5 21V4Z" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/></svg><p>No bookmarks yet. Add one below!</p>`;
    bookmarksList.appendChild(msg);
  } else {
    unpinned.forEach((bm, i) =>
      bookmarksList.appendChild(buildBookmarkItem(bm, cat.id, pinned.length + i)),
    );
  }

  const addRow = document.createElement("button");
  addRow.className = "add-bookmark-row bm-animate";
  addRow.style.animationDelay = `${bms.length * 20}ms`;
  addRow.innerHTML = `<span style="font-size:16px;font-weight:800">+</span> Add Bookmark`;
  addRow.addEventListener("click", () => openModal(modalAddBookmark));
  bookmarksList.appendChild(addRow);
}

function openBookmarkUrl(url: string, active = true): void {
  if (!url) return;
  void nimbleExt.tabs.openUrls([url], active);
  if (active) {
    nimbleExt.ui.closeOverlay();
  }
}

function buildBookmarkItem(
  bm: BetterMarksBookmark,
  catId: string,
  index: number,
  categoryLabel: string | null = null,
): HTMLAnchorElement {
  const item = document.createElement("a");
  item.className = "bookmark-item bm-animate";
  item.style.animationDelay = `${Math.min(index * 20, 200)}ms`;
  item.href = bm.url;
  item.target = "_blank";
  item.rel = "noopener";
  item.setAttribute("tabindex", "0");

  item.addEventListener("click", (e) => {
    e.preventDefault();
    const background = e.ctrlKey || e.metaKey || e.button === 1;
    openBookmarkUrl(bm.url, !background);
  });
  item.addEventListener("auxclick", (e) => {
    if (e.button === 1) {
      e.preventDefault();
      openBookmarkUrl(bm.url, false);
    }
  });

  const favicon = document.createElement("img");
  favicon.className = "bookmark-favicon";
  favicon.alt = "";
  const domain = (() => {
    try {
      return new URL(bm.url).hostname;
    } catch {
      return "";
    }
  })();
  favicon.onerror = () => {
    favicon.style.display = "none";
  };
  resolveDomainFavicon(domain, favicon);

  const nameEl = document.createElement("span");
  nameEl.className = "bookmark-name";
  nameEl.textContent = bm.name;

  const urlEl = document.createElement("span");
  urlEl.className = "bookmark-url";
  urlEl.textContent = categoryLabel ? `from: ${categoryLabel}` : bm.url;
  urlEl.title = bm.url;

  const pinBtn = document.createElement("button");
  pinBtn.className = "bookmark-pin" + (bm.pinned ? " pinned" : "");
  pinBtn.textContent = "★";
  pinBtn.title = bm.pinned ? "Unpin bookmark" : "Pin to Favourites";
  pinBtn.addEventListener("click", (e) => {
    e.preventDefault();
    e.stopPropagation();
    togglePin(catId, bm.id);
  });

  const delBtn = document.createElement("button");
  delBtn.className = "bookmark-delete";
  delBtn.textContent = "✕";
  delBtn.title = "Remove bookmark";
  if (!categoryLabel) {
    delBtn.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      deleteBookmark(catId, bm.id);
    });
  } else {
    delBtn.style.display = "none";
  }

  item.appendChild(favicon);
  item.appendChild(nameEl);
  item.appendChild(urlEl);
  item.appendChild(pinBtn);
  item.appendChild(delBtn);

  if (catId && catId !== FAVOURITES_ID) {
    bindBookmarkDrag(item, catId, bm.id);
  }
  return item;
}

function buildEmptyState(): HTMLDivElement {
  const div = document.createElement("div");
  div.className = "empty-state";
  div.innerHTML = `<svg width="40" height="40" viewBox="0 0 24 24" fill="none" opacity="0.3"><path d="M5 4H19V21L12 17L5 21V4Z" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/></svg><p>Select or create a category to see bookmarks</p>`;
  return div;
}

function renderSearchResults(query: string): void {
  bookmarksList.innerHTML = "";
  if (!query) {
    renderBookmarks();
    return;
  }
  const q = query.toLowerCase();
  let hasResults = false;
  let isFirstResult = true;

  state.categories.forEach((cat) => {
    const matches = (cat.bookmarks || []).filter(
      (b) => b.name.toLowerCase().includes(q) || b.url.toLowerCase().includes(q),
    );
    if (matches.length > 0) {
      hasResults = true;
      const label = document.createElement("div");
      label.className = "search-section-label";
      label.textContent = cat.name;
      bookmarksList.appendChild(label);
      matches.forEach((bm, i) => {
        const item = buildBookmarkItem(bm, cat.id, i);
        if (isFirstResult) {
          item.dataset.searchTopResult = "true";
          item.classList.add("search-top-result");
          isFirstResult = false;
        }
        bookmarksList.appendChild(item);
      });
    }
  });

  if (!hasResults) {
    const msg = document.createElement("div");
    msg.className = "empty-state";
    const p = document.createElement("p");
    const strong = document.createElement("strong");
    strong.textContent = query;
    p.append(document.createTextNode('No results for "'), strong, document.createTextNode('"'));
    msg.appendChild(p);
    bookmarksList.appendChild(msg);
  }
}

// =============================================
// CRUD ACTIONS
// =============================================
function selectCategory(id: string): void {
  state.selectedCategoryId = id;
  void persistState();
  renderCategories();
  renderBookmarks();
}

async function deleteCategory(id: string): Promise<void> {
  const cat = state.categories.find((c) => c.id === id);
  if (cat?.bgAssetId) {
    await nimbleExt.bettermarks.deleteBgImage(cat.bgAssetId).catch(() => {});
  }
  state.categories = state.categories.filter((c) => c.id !== id);
  if (state.selectedCategoryId === id) state.selectedCategoryId = null;
  await persistState();
  renderCategories();
  renderBookmarks();
}

function addCategory(name: string, bg: string | null): void {
  const cat: BetterMarksCategory = {
    id: "cat_" + Date.now(),
    name,
    bg: bg || null,
    bgAssetId: pendingCategoryBgAssetId || null,
    bgPublicId: null,
    bookmarks: [],
  };
  state.categories.push(cat);
  state.selectedCategoryId = cat.id;
  pendingCategoryBg = null;
  pendingCategoryBgAssetId = null;
  void persistState();
  renderCategories();
  renderBookmarks();
}

async function applyEditCategory(name: string | null): Promise<void> {
  const id = editingCategoryId;
  if (!id) return;

  if (id === FAVOURITES_ID) {
    if (
      state.settings.favouritesBgAssetId &&
      state.settings.favouritesBgAssetId !== pendingCategoryBgAssetId
    ) {
      await nimbleExt.bettermarks
        .deleteBgImage(state.settings.favouritesBgAssetId)
        .catch(() => {});
    }
    state.settings.favouritesBg = pendingCategoryBg || null;
    state.settings.favouritesBgAssetId = pendingCategoryBgAssetId || null;
  } else {
    const cat = state.categories.find((c) => c.id === id);
    if (!cat) return;
    if (cat.bgAssetId && cat.bgAssetId !== pendingCategoryBgAssetId) {
      await nimbleExt.bettermarks.deleteBgImage(cat.bgAssetId).catch(() => {});
    }
    if (name) cat.name = name;
    cat.bg = pendingCategoryBg || null;
    cat.bgAssetId = pendingCategoryBgAssetId || null;
  }

  pendingCategoryBg = null;
  pendingCategoryBgAssetId = null;
  await persistState();
  renderCategories();
  renderBookmarks();
}

function deleteBookmark(catId: string, bmId: string): void {
  const cat = state.categories.find((c) => c.id === catId);
  if (!cat) return;
  cat.bookmarks = cat.bookmarks.filter((b) => b.id !== bmId);
  void persistState();
  updateCategoryPinBadge(catId);
  renderBookmarks(searchInput.value.trim());
}

function addBookmark(catId: string, name: string, url: string): void {
  const cat = state.categories.find((c) => c.id === catId);
  if (!cat) return;
  const trimmed = url.trim();
  const normalizedUrl = /^https?:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`;
  cat.bookmarks.unshift({ id: "bm_" + Date.now(), name, url: normalizedUrl, pinned: false });
  void persistState();
  renderBookmarks();
}

// =============================================
// EDIT CATEGORY MODAL HELPERS
// =============================================
function openEditCategoryModal(catId: string, nameAllowed: boolean): void {
  editingCategoryId = catId;
  editingNameAllowed = nameAllowed;

  const titleEl = document.getElementById("modal-add-category-title")!;
  const confirmBtn = document.getElementById("confirm-add-category")!;
  const nameRow = document.getElementById("modal-name-row")!;
  const nameInput = document.getElementById("category-name-input") as HTMLInputElement;
  const labelText = document.getElementById("upload-label-text")!;

  titleEl.textContent = "Edit Category";
  confirmBtn.textContent = "Save Changes";

  if (!nameAllowed) {
    nameRow.classList.add("modal-name-row-hidden");
  } else {
    nameRow.classList.remove("modal-name-row-hidden");
    const cat = state.categories.find((c) => c.id === catId);
    if (cat) nameInput.value = cat.name;
  }

  let currentBg: string | null = null;
  let currentAssetId: string | null = null;

  if (catId === FAVOURITES_ID) {
    currentBg = state.settings.favouritesBg || null;
    currentAssetId = state.settings.favouritesBgAssetId || null;
  } else {
    const cat = state.categories.find((c) => c.id === catId);
    if (cat) {
      currentBg = cat.bg || null;
      currentAssetId = cat.bgAssetId || null;
    }
  }

  pendingCategoryBg = currentBg;
  pendingCategoryBgAssetId = currentAssetId;
  labelText.textContent = currentBg ? "Change Background" : "Upload Background";

  clearCategoryError();
  openModal(modalAddCategory);
}

function resetAddCategoryModal(): void {
  editingCategoryId = null;
  editingNameAllowed = true;

  document.getElementById("modal-add-category-title")!.textContent = "Add Category";
  document.getElementById("confirm-add-category")!.textContent = "Add";
  document.getElementById("modal-name-row")!.classList.remove("modal-name-row-hidden");
  document.getElementById("upload-label-text")!.textContent = "Upload Background";

  pendingCategoryBg = null;
  pendingCategoryBgAssetId = null;
}

// =============================================
// EXPORT & IMPORT (JSON v1.0, Brave <-> Nimble compatible)
// =============================================
async function exportBookmarks(): Promise<void> {
  const payload = buildExportPayload(state);
  const json = JSON.stringify(payload, null, 2);
  const filename = `bettermarks-export-${new Date().toISOString().slice(0, 10)}.json`;
  try {
    await nimbleExt.bettermarks.exportJson(filename, json);
  } catch (err) {
    console.warn(`[BetterMarks] Export failed (${summarizeDiagnosticError(err)})`);
  }
}

function resetImportModalUI(): void {
  pendingImportFile = null;
  document.getElementById("import-file-label-text")!.textContent = "Choose .json file";
  const confirmBtn = document.getElementById("import-confirm-btn") as HTMLButtonElement;
  const cancelBtn = document.getElementById("import-cancel-btn") as HTMLButtonElement;
  confirmBtn.disabled = true;
  confirmBtn.classList.remove("hidden");
  cancelBtn.disabled = false;
  cancelBtn.textContent = "Cancel";
  document.getElementById("import-btn-row")!.style.display = "flex";
  document.getElementById("import-progress")!.classList.add("hidden");
  document.getElementById("import-error")!.classList.add("hidden");
  document.getElementById("import-success")!.classList.add("hidden");
}

function setImportProgress(pct: number, label: string): void {
  document.getElementById("import-progress")!.classList.remove("hidden");
  (document.getElementById("import-progress-bar") as HTMLElement).style.width = `${pct}%`;
  document.getElementById("import-progress-label")!.textContent = label;
}

function showImportError(msg: string): void {
  const errEl = document.getElementById("import-error")!;
  errEl.textContent = msg;
  errEl.classList.remove("hidden");
  document.getElementById("import-success")!.classList.add("hidden");
  document.getElementById("import-progress")!.classList.add("hidden");
  document.getElementById("import-btn-row")!.style.display = "flex";
  (document.getElementById("import-confirm-btn") as HTMLButtonElement).disabled = false;
  (document.getElementById("import-cancel-btn") as HTMLButtonElement).disabled = false;
}

function showImportSuccess(msg: string): void {
  const okEl = document.getElementById("import-success")!;
  okEl.textContent = msg;
  okEl.classList.remove("hidden");
  document.getElementById("import-error")!.classList.add("hidden");
  document.getElementById("import-progress")!.classList.add("hidden");
  document.getElementById("import-btn-row")!.style.display = "flex";
  document.getElementById("import-confirm-btn")!.classList.add("hidden");
  const cancelBtn = document.getElementById("import-cancel-btn") as HTMLButtonElement;
  cancelBtn.disabled = false;
  cancelBtn.textContent = "Close";
}

async function localizeImportedImage(bg: string | null | undefined): Promise<{ bg: string | null; assetId: string | null }> {
  if (!bg) return { bg: null, assetId: null };
  const rawUrl = extractImageUrlFromCssBg(bg) ?? bg;
  if (rawUrl.startsWith("data:image/") || rawUrl.startsWith("http://") || rawUrl.startsWith("https://")) {
    const saved = await nimbleExt.bettermarks.importRemoteBg(rawUrl).catch(() => null);
    if (saved) {
      return { bg: saved.dataUrl, assetId: saved.assetId };
    }
    return { bg: null, assetId: null };
  }
  return { bg, assetId: null };
}

async function runImportJson(): Promise<void> {
  if (!pendingImportFile) {
    showImportError("Please select a BetterMarks JSON file to import.");
    return;
  }

  const confirmBtn = document.getElementById("import-confirm-btn") as HTMLButtonElement;
  const cancelBtn = document.getElementById("import-cancel-btn") as HTMLButtonElement;
  confirmBtn.disabled = true;
  cancelBtn.disabled = true;
  document.getElementById("import-btn-row")!.style.display = "none";
  document.getElementById("import-error")!.classList.add("hidden");
  document.getElementById("import-success")!.classList.add("hidden");

  setImportProgress(15, "Reading file…");

  try {
    const data = parseBetterMarksExport(pendingImportFile.content);
    setImportProgress(40, "Restoring categories & local backgrounds…");

    const importedCategories: BetterMarksCategory[] = [];
    for (const cat of data.categories) {
      const localized = await localizeImportedImage(cat.bg ?? null);
      importedCategories.push({
        id: "cat_" + Date.now() + "_" + Math.random().toString(36).slice(2, 7),
        name: cat.name,
        bg: localized.bg,
        bgAssetId: localized.assetId,
        bgPublicId: null,
        bookmarks: (cat.bookmarks || []).map((bm) => ({
          id: "bm_" + Date.now() + "_" + Math.random().toString(36).slice(2, 7),
          name: bm.name,
          url: bm.url,
          pinned: Boolean(bm.pinned),
        })),
      });
    }

    setImportProgress(65, "Applying settings…");

    const { merged, importedCatCount, importedBmCount, firstCategoryId } =
      mergeImportedCategories(state.categories, importedCategories);
    state.categories = merged;
    if (firstCategoryId) state.selectedCategoryId = firstCategoryId;

    if (data.settings) {
      if (data.settings.bg) {
        const bgType = data.settings.bgType || "gradient";
        if (bgType === "image") {
          const localizedPopup = await localizeImportedImage(data.settings.bg);
          if (localizedPopup.bg && localizedPopup.assetId) {
            if (state.settings.bgAssetId) {
              await nimbleExt.bettermarks.deleteBgImage(state.settings.bgAssetId).catch(() => {});
            }
            state.settings.bg = `url('${localizedPopup.bg}') center/cover no-repeat`;
            state.settings.bgAssetId = localizedPopup.assetId;
            state.settings.bgType = "image";
          }
        } else {
          state.settings.bg = data.settings.bg;
          state.settings.bgType = bgType;
          state.settings.bgAssetId = null;
        }
      }
      if (data.settings.font) state.settings.font = data.settings.font;
      if (data.settings.accent) state.settings.accent = data.settings.accent;
      if (data.settings.modalBg !== undefined) state.settings.modalBg = data.settings.modalBg;
      if (Array.isArray(data.settings.customFonts)) {
        state.settings.customFonts = data.settings.customFonts;
      }
    }

    setImportProgress(88, "Saving locally…");
    await persistState();
    hydrateUI();
    restoreCustomFonts();

    setImportProgress(100, "Done!");
    window.setTimeout(() => {
      showImportSuccess(
        `Imported ${importedCatCount} ${importedCatCount === 1 ? "category" : "categories"} with ${importedBmCount} ${importedBmCount === 1 ? "bookmark" : "bookmarks"}.`,
      );
    }, 300);
  } catch (err) {
    showImportError(
      err instanceof Error ? err.message : "Invalid file. Please use a valid BetterMarks export file.",
    );
  }
}

// =============================================
// KEYBOARD NAVIGATION & SHORTCUTS INSIDE POPUP
// =============================================
function isTyping(): boolean {
  const active = document.activeElement as HTMLElement | null;
  const tag = active?.tagName?.toLowerCase();
  return tag === "input" || tag === "textarea" || Boolean(active?.isContentEditable);
}

function isAnyModalOpen(): boolean {
  const modals = [
    modalAddCategory,
    modalAddBookmark,
    modalImport,
    panelBg,
    panelFont,
    panelColor,
    modalAbout,
    modalShortcuts,
  ];
  return bgCrop.isOpen() || modals.some((m) => m && !m.classList.contains("hidden"));
}

const kbNav = { focusedIndex: -1 };
let searchNavActive = false;

function getBookmarkItems(): HTMLAnchorElement[] {
  return [...bookmarksList.querySelectorAll<HTMLAnchorElement>("a.bookmark-item")];
}

function getCategoryCards(): HTMLElement[] {
  return [...categoriesRow.querySelectorAll<HTMLElement>(".category-card")];
}

function focusBookmarkItem(index: number): void {
  const items = getBookmarkItems();
  if (items.length === 0) return;
  const clamped = Math.max(0, Math.min(index, items.length - 1));
  items.forEach((el) => el.classList.remove("kb-focused"));
  items[clamped].classList.add("kb-focused");
  items[clamped].focus();
  items[clamped].scrollIntoView({ block: "nearest", behavior: "smooth" });
  kbNav.focusedIndex = clamped;
}

function clearBookmarkFocus(): void {
  getBookmarkItems().forEach((el) => el.classList.remove("kb-focused"));
  kbNav.focusedIndex = -1;
}

function navigateCategories(direction: number): void {
  const allIds = [FAVOURITES_ID, ...state.categories.map((c) => c.id)];
  if (allIds.length === 0) return;
  const currentIndex = allIds.indexOf(state.selectedCategoryId ?? "");
  let nextIndex = currentIndex + direction;
  if (nextIndex < 0) nextIndex = allIds.length - 1;
  if (nextIndex >= allIds.length) nextIndex = 0;
  selectCategory(allIds[nextIndex]);
  const cards = getCategoryCards();
  if (cards[nextIndex]) {
    cards[nextIndex].scrollIntoView({ behavior: "smooth", block: "nearest", inline: "center" });
  }
}

function enterSearchNav(): void {
  searchNavActive = true;
  searchInput.blur();
  const items = getBookmarkItems();
  if (items.length > 0) focusBookmarkItem(0);
}

function exitSearchNav(): void {
  searchNavActive = false;
  clearBookmarkFocus();
  searchInput.focus();
  const len = searchInput.value.length;
  searchInput.setSelectionRange(len, len);
}

function bindKeyboardShortcuts(): void {
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      if (shortcutRecordingAction) {
        cancelShortcutRecording();
        syncShortcutDisplay();
        return;
      }

      if (bgCrop.isOpen()) {
        bgCrop.cancel();
        return;
      }

      if (!modalShortcuts.classList.contains("hidden")) {
        closeShortcutsModal();
        clearSidebarActive();
        return;
      }

      if (!modalAbout.classList.contains("hidden")) {
        closeAboutModal();
        clearSidebarActive();
        return;
      }

      const modals = [modalImport, modalAddCategory, modalAddBookmark, panelBg, panelFont, panelColor];
      for (const m of modals) {
        if (m && !m.classList.contains("hidden")) {
          if (m === modalAddCategory) resetAddCategoryModal();
          closeModal(m);
          clearSidebarActive();
          return;
        }
      }

      if (searchNavActive) {
        exitSearchNav();
        return;
      }

      clearBookmarkFocus();
      if (document.activeElement === searchInput) {
        searchInput.value = "";
        searchNavActive = false;
        renderBookmarks();
        searchInput.blur();
        return;
      }

      nimbleExt.ui.closeOverlay();
      return;
    }

    if (!shortcutRecordingAction) {
      const pressedCombo = buildShortcutCombo(e);
      const toggleCombo = getCustomShortcuts()._execute_action;
      if (pressedCombo && pressedCombo.toLowerCase() === toggleCombo.toLowerCase()) {
        e.preventDefault();
        nimbleExt.ui.closeOverlay();
        return;
      }
    }

    if (e.key === "/" && !isTyping() && !isAnyModalOpen()) {
      e.preventDefault();
      searchNavActive = false;
      clearBookmarkFocus();
      searchInput.focus();
      searchInput.select();
      return;
    }

    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "b") {
      e.preventDefault();
      [panelBg, panelFont, panelColor].forEach((m) => {
        if (!m.classList.contains("hidden")) {
          closeModal(m);
          clearSidebarActive();
        }
      });
      searchNavActive = false;
      clearBookmarkFocus();
      searchInput.focus();
      searchInput.select();
      return;
    }

    if (isAnyModalOpen()) return;

    if (e.key === "ArrowDown" && document.activeElement === searchInput) {
      if (getBookmarkItems().length === 0) return;
      e.preventDefault();
      enterSearchNav();
      return;
    }

    if (e.key === "ArrowUp" && searchNavActive && kbNav.focusedIndex === 0) {
      e.preventDefault();
      exitSearchNav();
      return;
    }

    if ((e.key === "ArrowDown" || e.key === "ArrowUp") && searchNavActive) {
      e.preventDefault();
      const items = getBookmarkItems();
      if (items.length === 0) return;
      let next = kbNav.focusedIndex + (e.key === "ArrowDown" ? 1 : -1);
      if (next < 0) next = items.length - 1;
      if (next >= items.length) next = 0;
      focusBookmarkItem(next);
      return;
    }

    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      if (document.activeElement === searchInput || searchNavActive) return;
      e.preventDefault();
      clearBookmarkFocus();
      navigateCategories(e.key === "ArrowRight" ? 1 : -1);
      return;
    }

    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (document.activeElement === searchInput) return;
      e.preventDefault();
      const items = getBookmarkItems();
      if (items.length === 0) return;
      let next: number;
      if (kbNav.focusedIndex === -1) {
        next = e.key === "ArrowDown" ? 0 : items.length - 1;
      } else {
        next = kbNav.focusedIndex + (e.key === "ArrowDown" ? 1 : -1);
        if (next < 0) next = items.length - 1;
        if (next >= items.length) next = 0;
      }
      focusBookmarkItem(next);
      return;
    }

    if (e.key === "Enter" && kbNav.focusedIndex !== -1 && !isTyping()) {
      const target = getBookmarkItems()[kbNav.focusedIndex];
      if (target) {
        e.preventDefault();
        openBookmarkUrl(target.href, true);
      }
      return;
    }

    if (searchNavActive && !e.ctrlKey && !e.metaKey && !e.altKey && e.key.length === 1) {
      exitSearchNav();
    }
  });

  new MutationObserver(() => {
    kbNav.focusedIndex = -1;
    searchNavActive = false;
  }).observe(bookmarksList, { childList: true });
}

// =============================================
// CATEGORY DRAG & DROP REORDERING
// =============================================
const catDrag = {
  active: false,
  pendingCard: null as HTMLElement | null,
  pendingStart: { x: 0, y: 0 },
  sourceId: null as string | null,
  sourceIndex: -1,
  ghost: null as HTMLElement | null,
  indicator: null as HTMLElement | null,
  offsetX: 0,
  offsetY: 0,
  cardWidth: 0,
  cardHeight: 0,
  dropIndex: -1,
};

function bindCardDrag(card: HTMLElement): void {
  card.addEventListener("mousedown", onCatDragStart);
  card.addEventListener("touchstart", onCatDragStart, { passive: false });
}

function pointerCoords(e: MouseEvent | TouchEvent): { x: number; y: number } {
  if ("touches" in e && e.touches.length > 0) {
    return { x: e.touches[0].clientX, y: e.touches[0].clientY };
  }
  const me = e as MouseEvent;
  return { x: me.clientX, y: me.clientY };
}

function onCatDragStart(e: MouseEvent | TouchEvent): void {
  const target = e.target as HTMLElement | null;
  if (target?.classList.contains("category-delete") || target?.classList.contains("category-edit")) {
    return;
  }
  const { x, y } = pointerCoords(e);
  const card = e.currentTarget as HTMLElement;
  const rect = card.getBoundingClientRect();
  catDrag.pendingCard = card;
  catDrag.pendingStart = { x, y };
  catDrag.offsetX = x - rect.left;
  catDrag.offsetY = y - rect.top;
  catDrag.active = false;
  catDrag.cardWidth = rect.width;
  catDrag.cardHeight = rect.height;
  window.addEventListener("mousemove", onCatDragMoveCheck);
  window.addEventListener("touchmove", onCatDragMoveCheck, { passive: false });
  window.addEventListener("mouseup", onCatDragEnd);
  window.addEventListener("touchend", onCatDragEnd);
  window.addEventListener("touchcancel", onCatDragEnd);
}

function onCatDragMoveCheck(e: MouseEvent | TouchEvent): void {
  const { x, y } = pointerCoords(e);
  const dx = x - catDrag.pendingStart.x;
  const dy = y - catDrag.pendingStart.y;
  if (!catDrag.active && Math.hypot(dx, dy) > 5 && catDrag.pendingCard) {
    activateCatDrag(catDrag.pendingCard);
    window.removeEventListener("mousemove", onCatDragMoveCheck);
    window.removeEventListener("touchmove", onCatDragMoveCheck);
    window.addEventListener("mousemove", onCatDragMove, { passive: false });
    window.addEventListener("touchmove", onCatDragMove, { passive: false });
  }
}

function activateCatDrag(card: HTMLElement): void {
  if (card.dataset.id === FAVOURITES_ID) return;
  catDrag.active = true;
  catDrag.sourceId = card.dataset.id || null;
  catDrag.sourceIndex = state.categories.findIndex((c) => c.id === catDrag.sourceId);
  card.classList.add("drag-source");

  const ghost = document.createElement("div");
  ghost.className = "drag-ghost";
  ghost.style.width = `${catDrag.cardWidth}px`;
  ghost.style.height = `${catDrag.cardHeight}px`;
  if (card.style.backgroundImage && card.style.backgroundImage !== "none") {
    ghost.style.backgroundImage = card.style.backgroundImage;
  } else {
    ghost.style.background = card.style.background;
  }
  const srcLabel = card.querySelector(".category-label");
  if (srcLabel) {
    const lbl = document.createElement("span");
    lbl.className = "category-label";
    lbl.textContent = srcLabel.textContent;
    const overlay = document.createElement("div");
    overlay.style.cssText =
      "position:absolute;inset:0;background:linear-gradient(to top,rgba(0,0,0,0.72) 0%,transparent 60%);";
    ghost.appendChild(overlay);
    ghost.appendChild(lbl);
  }
  document.body.appendChild(ghost);
  catDrag.ghost = ghost;

  const indicator = document.createElement("div");
  indicator.className = "drop-indicator";
  categoriesRow.style.position = "relative";
  categoriesRow.appendChild(indicator);
  catDrag.indicator = indicator;
}

function onCatDragMove(e: MouseEvent | TouchEvent): void {
  if (!catDrag.active || !catDrag.ghost) return;
  if (e.cancelable) e.preventDefault();
  const { x, y } = pointerCoords(e);
  catDrag.ghost.style.left = `${x - catDrag.offsetX}px`;
  catDrag.ghost.style.top = `${y - catDrag.offsetY}px`;
  updateCatDropIndicator(x);
}

function updateCatDropIndicator(clientX: number): void {
  if (!catDrag.indicator) return;
  const allCards = [
    ...categoriesRow.querySelectorAll<HTMLElement>(".category-card:not(.favourites-card)"),
  ];
  const rowRect = categoriesRow.getBoundingClientRect();
  const scrollLeft = categoriesRow.scrollLeft;

  if (allCards.length <= 1) {
    catDrag.dropIndex = 0;
    const addBtn = categoriesRow.querySelector(".add-btn");
    if (addBtn) {
      const r = addBtn.getBoundingClientRect();
      catDrag.indicator.style.left = `${r.right - rowRect.left + scrollLeft + 4}px`;
    }
    catDrag.indicator.classList.add("visible");
    return;
  }

  let bestIndex = -1;
  let bestX: number | null = null;
  for (let i = 0; i <= allCards.length; i++) {
    let gapX: number;
    if (i === 0) {
      gapX = allCards[0].getBoundingClientRect().left - rowRect.left + scrollLeft;
    } else if (i === allCards.length) {
      gapX = allCards[allCards.length - 1].getBoundingClientRect().right - rowRect.left + scrollLeft;
    } else {
      const rPrev = allCards[i - 1].getBoundingClientRect();
      const rNext = allCards[i].getBoundingClientRect();
      gapX = (rPrev.right + rNext.left) / 2 - rowRect.left + scrollLeft;
    }
    const relX = clientX - rowRect.left + scrollLeft;
    if (bestX === null || Math.abs(relX - gapX) < Math.abs(relX - bestX)) {
      bestX = gapX;
      bestIndex = i;
    }
  }
  catDrag.dropIndex = bestIndex;
  catDrag.indicator.style.left = `${(bestX ?? 0) - 2}px`;
  catDrag.indicator.classList.add("visible");
}

function onCatDragEnd(): void {
  window.removeEventListener("mousemove", onCatDragMoveCheck);
  window.removeEventListener("touchmove", onCatDragMoveCheck);
  window.removeEventListener("mousemove", onCatDragMove);
  window.removeEventListener("touchmove", onCatDragMove);
  window.removeEventListener("mouseup", onCatDragEnd);
  window.removeEventListener("touchend", onCatDragEnd);
  window.removeEventListener("touchcancel", onCatDragEnd);

  if (!catDrag.active) {
    catDrag.pendingCard = null;
    return;
  }
  catDrag.ghost?.remove();
  catDrag.ghost = null;
  catDrag.indicator?.remove();
  catDrag.indicator = null;
  categoriesRow.querySelectorAll(".drag-source").forEach((c) => c.classList.remove("drag-source"));

  const fromIndex = catDrag.sourceIndex;
  let toIndex = catDrag.dropIndex;
  const didMove = toIndex !== -1 && toIndex !== fromIndex && toIndex !== fromIndex + 1;
  if (didMove && fromIndex >= 0) {
    const [moved] = state.categories.splice(fromIndex, 1);
    if (toIndex > fromIndex) toIndex--;
    state.categories.splice(toIndex, 0, moved);
    void persistState();
  }
  catDrag.active = false;
  catDrag.sourceId = null;
  catDrag.sourceIndex = -1;
  catDrag.dropIndex = -1;
  catDrag.pendingCard = null;
  renderCategories();
}

// =============================================
// BOOKMARK DRAG & DROP BETWEEN CATEGORIES
// =============================================
const bmDrag = {
  active: false,
  pendingItem: null as HTMLElement | null,
  pendingCatId: null as string | null,
  pendingBmId: null as string | null,
  sourceEl: null as HTMLElement | null,
  sourceCatId: null as string | null,
  sourceBmId: null as string | null,
  placeholder: null as HTMLElement | null,
  targetCatId: null as string | null,
  dropIndex: 0,
  startX: 0,
  startY: 0,
  offsetX: 0,
  offsetY: 0,
};

function bindBookmarkDrag(item: HTMLElement, catId: string, bmId: string): void {
  item.addEventListener("mousedown", (e) => onBmDragStart(e, item, catId, bmId));
  item.addEventListener("touchstart", (e) => onBmDragStart(e, item, catId, bmId), {
    passive: false,
  });
}

function onBmDragStart(
  e: MouseEvent | TouchEvent,
  item: HTMLElement,
  catId: string,
  bmId: string,
): void {
  const target = e.target as HTMLElement | null;
  if (target?.closest(".bookmark-delete") || target?.closest(".bookmark-pin")) return;
  if ("button" in e && e.button !== 0) return;

  const { x, y } = pointerCoords(e);
  const rect = item.getBoundingClientRect();

  bmDrag.pendingItem = item;
  bmDrag.pendingCatId = catId;
  bmDrag.pendingBmId = bmId;
  bmDrag.startX = x;
  bmDrag.startY = y;
  bmDrag.offsetX = x - rect.left;
  bmDrag.offsetY = y - rect.top;
  bmDrag.active = false;

  window.addEventListener("mousemove", onBmDragMoveCheck);
  window.addEventListener("touchmove", onBmDragMoveCheck, { passive: false });
  window.addEventListener("mouseup", onBmDragEnd);
  window.addEventListener("touchend", onBmDragEnd);
  window.addEventListener("touchcancel", onBmDragEnd);
}

function onBmDragMoveCheck(e: MouseEvent | TouchEvent): void {
  if (rectSelect.active) return;
  const { x, y } = pointerCoords(e);
  if (!bmDrag.active && Math.hypot(x - bmDrag.startX, y - bmDrag.startY) > 6) {
    activateBmDrag(x, y);
    window.removeEventListener("mousemove", onBmDragMoveCheck);
    window.removeEventListener("touchmove", onBmDragMoveCheck);
    window.addEventListener("mousemove", onBmDragMove, { passive: false });
    window.addEventListener("touchmove", onBmDragMove, { passive: false });
  }
}

function activateBmDrag(clientX: number, clientY: number): void {
  const item = bmDrag.pendingItem;
  if (!item) return;
  const rect = item.getBoundingClientRect();

  bmDrag.active = true;
  bmDrag.sourceEl = item;
  bmDrag.sourceCatId = bmDrag.pendingCatId;
  bmDrag.sourceBmId = bmDrag.pendingBmId;
  bmDrag.targetCatId = null;
  bmDrag.dropIndex = 0;

  const placeholder = document.createElement("div");
  placeholder.className = "bm-drag-placeholder";
  placeholder.style.height = `${rect.height}px`;
  placeholder.style.borderRadius = "10px";
  placeholder.style.border = "2px dashed rgba(255,255,255,0.15)";
  placeholder.style.margin = "0";
  placeholder.style.boxSizing = "border-box";
  item.parentNode?.insertBefore(placeholder, item);
  bmDrag.placeholder = placeholder;

  item.classList.add("bm-drag-active");
  item.style.position = "fixed";
  item.style.zIndex = "9999";
  item.style.width = `${rect.width}px`;
  item.style.left = `${clientX - bmDrag.offsetX}px`;
  item.style.top = `${clientY - bmDrag.offsetY}px`;
  item.style.pointerEvents = "none";
  item.style.boxShadow = "0 12px 40px rgba(0,0,0,0.5), 0 4px 12px rgba(0,0,0,0.3)";
  item.style.transform = "scale(1.03) rotate(-0.5deg)";
  item.style.transition = "box-shadow 0.15s, transform 0.15s";
  item.style.opacity = "0.95";
  item.style.margin = "0";

  document.body.style.userSelect = "none";
  document.body.style.cursor = "grabbing";
}

function onBmDragMove(e: MouseEvent | TouchEvent): void {
  if (!bmDrag.active || !bmDrag.sourceEl) return;
  if (e.cancelable) e.preventDefault();

  const { x: clientX, y: clientY } = pointerCoords(e);
  bmDrag.sourceEl.style.left = `${clientX - bmDrag.offsetX}px`;
  bmDrag.sourceEl.style.top = `${clientY - bmDrag.offsetY}px`;

  const cards = [...categoriesRow.querySelectorAll<HTMLElement>(".category-card")];
  let hoveredCatId: string | null = null;
  cards.forEach((card) => {
    const rect = card.getBoundingClientRect();
    if (
      clientX >= rect.left &&
      clientX <= rect.right &&
      clientY >= rect.top &&
      clientY <= rect.bottom
    ) {
      hoveredCatId = card.dataset.id || null;
      card.classList.add("bm-drop-target");
    } else {
      card.classList.remove("bm-drop-target");
    }
  });

  if (hoveredCatId && hoveredCatId !== FAVOURITES_ID && hoveredCatId !== bmDrag.targetCatId) {
    bmDrag.targetCatId = hoveredCatId;
    bmDrag.placeholder?.remove();
    bmDrag.placeholder = null;
    document.body.appendChild(bmDrag.sourceEl);
    state.selectedCategoryId = hoveredCatId;
    renderCategories();
    renderBookmarks();
    clearBmDropIndicators();
    bmDrag.dropIndex = 0;
  }

  const listRect = bookmarksList.getBoundingClientRect();
  if (
    clientY >= listRect.top &&
    clientY <= listRect.bottom &&
    clientX >= listRect.left &&
    clientX <= listRect.right
  ) {
    updateBmDropPosition(clientY);
  } else {
    clearBmDropIndicators();
    bmDrag.dropIndex = 0;
  }
}

function updateBmDropPosition(clientY: number): void {
  clearBmDropIndicators();
  const items = [
    ...bookmarksList.querySelectorAll<HTMLElement>("a.bookmark-item:not(.bm-drag-active)"),
  ];
  if (items.length === 0) {
    bmDrag.dropIndex = 0;
    const indicator = document.createElement("div");
    indicator.className = "bookmark-drop-indicator visible";
    bookmarksList.prepend(indicator);
    return;
  }

  let insertIndex = items.length;
  for (let i = 0; i < items.length; i++) {
    const rect = items[i].getBoundingClientRect();
    if (clientY < rect.top + rect.height / 2) {
      insertIndex = i;
      break;
    }
  }
  bmDrag.dropIndex = insertIndex;

  const indicator = document.createElement("div");
  indicator.className = "bookmark-drop-indicator visible";
  if (insertIndex < items.length) {
    items[insertIndex].parentNode?.insertBefore(indicator, items[insertIndex]);
  } else {
    items[items.length - 1].after(indicator);
  }
}

function clearBmDropIndicators(): void {
  document.querySelectorAll(".bookmark-drop-indicator").forEach((el) => el.remove());
}

function onBmDragEnd(): void {
  window.removeEventListener("mousemove", onBmDragMoveCheck);
  window.removeEventListener("touchmove", onBmDragMoveCheck);
  window.removeEventListener("mousemove", onBmDragMove);
  window.removeEventListener("touchmove", onBmDragMove);
  window.removeEventListener("mouseup", onBmDragEnd);
  window.removeEventListener("touchend", onBmDragEnd);
  window.removeEventListener("touchcancel", onBmDragEnd);

  if (!bmDrag.active || !bmDrag.sourceEl) {
    bmDrag.pendingItem = null;
    return;
  }

  bmDrag.sourceEl.remove();
  bmDrag.placeholder?.remove();
  bmDrag.placeholder = null;

  document.querySelectorAll(".bm-drop-target").forEach((c) => c.classList.remove("bm-drop-target"));
  clearBmDropIndicators();
  document.body.style.userSelect = "";
  document.body.style.cursor = "";

  const targetCatId = bmDrag.targetCatId || bmDrag.sourceCatId;
  const sourceCatId = bmDrag.sourceCatId;
  const bmId = bmDrag.sourceBmId;
  let dropIdx = bmDrag.dropIndex;

  if (targetCatId && targetCatId !== FAVOURITES_ID && sourceCatId && bmId) {
    const sourceCat = state.categories.find((c) => c.id === sourceCatId);
    const targetCat = state.categories.find((c) => c.id === targetCatId);

    if (sourceCat && targetCat) {
      const bmIndex = sourceCat.bookmarks.findIndex((b) => b.id === bmId);
      if (bmIndex !== -1) {
        const [bookmark] = sourceCat.bookmarks.splice(bmIndex, 1);
        if (targetCatId === sourceCatId) {
          if (dropIdx > bmIndex) dropIdx--;
          dropIdx = Math.max(0, Math.min(dropIdx, sourceCat.bookmarks.length));
          sourceCat.bookmarks.splice(dropIdx, 0, bookmark);
        } else {
          dropIdx = Math.max(0, Math.min(dropIdx, targetCat.bookmarks.length));
          targetCat.bookmarks.splice(dropIdx, 0, bookmark);
          state.selectedCategoryId = targetCatId;
          renderCategories();
        }
        void persistState();
        renderBookmarks();
      }
    }
  } else if (sourceCatId) {
    state.selectedCategoryId = sourceCatId;
    void persistState();
    renderCategories();
    renderBookmarks();
  }

  bmDrag.active = false;
  bmDrag.sourceEl = null;
  bmDrag.sourceCatId = null;
  bmDrag.sourceBmId = null;
  bmDrag.targetCatId = null;
  bmDrag.dropIndex = 0;
  bmDrag.pendingItem = null;
}

// =============================================
// MULTI-SELECT DRAG RECTANGLE + AUTO-SCROLL
// =============================================
const rectSelect = {
  active: false,
  pending: false,
  startX: 0,
  startY: 0,
  currentX: 0,
  currentY: 0,
  el: null as HTMLDivElement | null,
  scrollRAF: null as number | null,
};

function initRectSelect(): void {
  const mainPanel = document.getElementById("main-panel");
  if (!mainPanel) return;
  mainPanel.addEventListener("mousedown", onRectSelectDown);
  mainPanel.addEventListener("touchstart", onRectSelectDown, { passive: false });
}

function onRectSelectDown(e: MouseEvent | TouchEvent): void {
  if ("button" in e && e.button !== 0) return;
  const target = e.target as HTMLElement | null;
  if (
    target?.closest(
      ".search-input, .search-wrap, .header, .categories-row, .add-bookmark-row, .bookmark-pin, .bookmark-delete, button, input",
    )
  ) {
    return;
  }
  const { x, y } = pointerCoords(e);
  rectSelect.startX = x;
  rectSelect.startY = y;
  rectSelect.currentX = x;
  rectSelect.currentY = y;
  rectSelect.active = false;
  rectSelect.pending = true;

  window.addEventListener("mousemove", onRectSelectMove, true);
  window.addEventListener("touchmove", onRectSelectMove, { passive: false, capture: true });
  window.addEventListener("mouseup", onRectSelectUp, true);
  window.addEventListener("touchend", onRectSelectUp, true);
  window.addEventListener("touchcancel", onRectSelectCancel, true);
  window.addEventListener("keydown", onRectSelectKeyDown, true);
  window.addEventListener("contextmenu", onRectSelectCancel, true);
}

function onRectSelectMove(e: MouseEvent | TouchEvent): void {
  if (!rectSelect.pending) return;
  const { x, y } = pointerCoords(e);
  if (!rectSelect.active && Math.hypot(x - rectSelect.startX, y - rectSelect.startY) < 6) return;

  if (!rectSelect.active) {
    rectSelect.active = true;
    if (bmDrag.pendingItem) {
      bmDrag.pendingItem = null;
      window.removeEventListener("mousemove", onBmDragMoveCheck);
      window.removeEventListener("touchmove", onBmDragMoveCheck);
      window.removeEventListener("mouseup", onBmDragEnd);
      window.removeEventListener("touchend", onBmDragEnd);
      window.removeEventListener("touchcancel", onBmDragEnd);
    }
    const el = document.createElement("div");
    el.className = "rect-select-box";
    document.body.appendChild(el);
    rectSelect.el = el;
    document.body.style.userSelect = "none";
    rectSelect.scrollRAF = requestAnimationFrame(autoScrollTick);
  }

  rectSelect.currentX = x;
  rectSelect.currentY = y;
  if (e.cancelable) e.preventDefault();
  e.stopImmediatePropagation();

  updateRectBox(x, y);
  highlightIntersecting();
}

function onRectSelectUp(): void {
  cleanupRectSelectListeners();
  rectSelect.pending = false;
  stopAutoScroll();

  if (rectSelect.active) {
    openSelectedBookmarks();
    rectSelect.el?.remove();
    rectSelect.el = null;
    bookmarksList
      .querySelectorAll(".bookmark-item.rect-selected")
      .forEach((el) => el.classList.remove("rect-selected"));
    rectSelect.active = false;
    document.body.style.userSelect = "";
  }
}

function onRectSelectCancel(e: Event): void {
  if (e.cancelable) e.preventDefault();
  cleanupRectSelectListeners();
  rectSelect.pending = false;
  stopAutoScroll();
  if (rectSelect.active) {
    rectSelect.el?.remove();
    rectSelect.el = null;
    bookmarksList
      .querySelectorAll(".bookmark-item.rect-selected")
      .forEach((el) => el.classList.remove("rect-selected"));
    rectSelect.active = false;
    document.body.style.userSelect = "";
  }
}

function onRectSelectKeyDown(e: KeyboardEvent): void {
  if (e.key === "Escape") onRectSelectCancel(e);
}

function cleanupRectSelectListeners(): void {
  window.removeEventListener("mousemove", onRectSelectMove, true);
  window.removeEventListener("touchmove", onRectSelectMove, true);
  window.removeEventListener("mouseup", onRectSelectUp, true);
  window.removeEventListener("touchend", onRectSelectUp, true);
  window.removeEventListener("touchcancel", onRectSelectCancel, true);
  window.removeEventListener("keydown", onRectSelectKeyDown, true);
  window.removeEventListener("contextmenu", onRectSelectCancel, true);
}

function stopAutoScroll(): void {
  if (rectSelect.scrollRAF !== null) {
    cancelAnimationFrame(rectSelect.scrollRAF);
    rectSelect.scrollRAF = null;
  }
}

function autoScrollTick(): void {
  if (!rectSelect.active) return;
  const containerRect = bookmarksList.getBoundingClientRect();
  const cursorY = rectSelect.currentY;
  const edgeZone = 40;
  const maxSpeed = 8;
  let scrollDelta = 0;

  if (cursorY > containerRect.bottom - edgeZone) {
    const proximity = Math.min(1, (cursorY - (containerRect.bottom - edgeZone)) / edgeZone);
    scrollDelta = Math.round(maxSpeed * proximity);
  } else if (cursorY < containerRect.top + edgeZone) {
    const proximity = Math.min(1, (containerRect.top + edgeZone - cursorY) / edgeZone);
    scrollDelta = -Math.round(maxSpeed * proximity);
  }

  if (scrollDelta !== 0) {
    bookmarksList.scrollTop += scrollDelta;
    updateRectBox(rectSelect.currentX, rectSelect.currentY);
    highlightIntersecting();
  }
  rectSelect.scrollRAF = requestAnimationFrame(autoScrollTick);
}

function updateRectBox(clientX: number, clientY: number): void {
  if (!rectSelect.el) return;
  const x1 = Math.min(rectSelect.startX, clientX);
  const y1 = Math.min(rectSelect.startY, clientY);
  const x2 = Math.max(rectSelect.startX, clientX);
  const y2 = Math.max(rectSelect.startY, clientY);
  rectSelect.el.style.left = `${x1}px`;
  rectSelect.el.style.top = `${y1}px`;
  rectSelect.el.style.width = `${x2 - x1}px`;
  rectSelect.el.style.height = `${y2 - y1}px`;
}

function rectsIntersect(a: DOMRect, b: DOMRect): boolean {
  return !(a.right < b.left || a.left > b.right || a.bottom < b.top || a.top > b.bottom);
}

function highlightIntersecting(): void {
  if (!rectSelect.el) return;
  const selRect = rectSelect.el.getBoundingClientRect();
  bookmarksList.querySelectorAll<HTMLElement>(".bookmark-item").forEach((item) => {
    item.classList.toggle("rect-selected", rectsIntersect(selRect, item.getBoundingClientRect()));
  });
}

function openSelectedBookmarks(): void {
  const items = [
    ...bookmarksList.querySelectorAll<HTMLAnchorElement>(".bookmark-item.rect-selected"),
  ];
  const urls = items.map((item) => item.href).filter(Boolean);
  if (urls.length === 0) return;
  void nimbleExt.tabs.openUrls(urls, false);
}

// =============================================
// MODALS, ERRORS, PANEL SYNC
// =============================================
let catErrTimer: number | undefined;
function showCategoryError(msg: string): void {
  const el = document.getElementById("category-error");
  if (!el) return;
  el.textContent = msg;
  el.classList.add("visible");
  window.clearTimeout(catErrTimer);
  catErrTimer = window.setTimeout(() => el.classList.remove("visible"), 3000);
}
function clearCategoryError(): void {
  const el = document.getElementById("category-error");
  if (!el) return;
  el.classList.remove("visible");
  window.clearTimeout(catErrTimer);
}

let bmErrTimer: number | undefined;
function showBookmarkError(msg: string): void {
  const el = document.getElementById("bookmark-error");
  if (!el) return;
  el.textContent = msg;
  el.classList.add("visible");
  window.clearTimeout(bmErrTimer);
  bmErrTimer = window.setTimeout(() => el.classList.remove("visible"), 3000);
}
function clearBookmarkError(): void {
  const el = document.getElementById("bookmark-error");
  if (!el) return;
  el.classList.remove("visible");
  window.clearTimeout(bmErrTimer);
}

function openModal(el: HTMLElement): void {
  el.classList.remove("hidden", "closing");
  const modal = el.querySelector<HTMLElement>(".modal");
  if (modal) {
    modal.classList.remove("closing");
    modal.style.animation = "none";
    void modal.offsetHeight;
    modal.style.animation = "";
  }
  applyModalBg();
  applyModalTextAdaptation();
  const firstInput = el.querySelector<HTMLInputElement>('input[type="text"]');
  if (firstInput) window.setTimeout(() => firstInput.focus(), 60);
}

function closeModal(el: HTMLElement): void {
  if (el === modalAddBookmark) clearBookmarkError();
  const modal = el.querySelector<HTMLElement>(".modal");
  if (!modal) {
    el.classList.add("hidden");
    return;
  }
  modal.classList.add("closing");
  el.classList.add("closing");
  window.setTimeout(() => {
    el.classList.add("hidden");
    el.classList.remove("closing");
    modal.classList.remove("closing");
  }, 260);
}

function openAboutModal(): void {
  openModal(modalAbout);
  const modal = modalAbout.querySelector<HTMLElement>(".modal");
  if (modal) modal.scrollTop = 0;
  document.getElementById("about-slide-container")?.classList.remove("show-changelog");
  const btn = document.getElementById("about-whats-new-btn");
  if (btn) {
    btn.textContent = "See what\u2019s new \u2192";
    btn.classList.remove("showing-changelog");
  }
}

function closeAboutModal(): void {
  closeModal(modalAbout);
}

function setSidebarActive(id: string): void {
  document.querySelectorAll(".sidebar-btn").forEach((b) => b.classList.remove("active"));
  document.getElementById(id)?.classList.add("active");
}
function clearSidebarActive(): void {
  document.querySelectorAll(".sidebar-btn").forEach((b) => b.classList.remove("active"));
}

function syncBgPanel(): void {
  document.querySelectorAll<HTMLElement>(".bg-preset").forEach((p) => {
    p.classList.toggle(
      "active",
      p.dataset.bg === state.settings.bg ||
        (p.dataset.bg === "none" && state.settings.bgType === "none"),
    );
  });
  document.querySelectorAll<HTMLElement>(".bg-swatch").forEach((s) => {
    s.classList.toggle("active", s.dataset.color === state.settings.bg);
  });
  const bgHexInput = document.getElementById("bg-hex-input") as HTMLInputElement | null;
  const bgHexPreview = document.getElementById("bg-hex-preview");
  if (state.settings.bgType === "color" && isValidHex(state.settings.bg)) {
    if (bgHexInput) bgHexInput.value = state.settings.bg;
    if (bgHexPreview) bgHexPreview.style.background = state.settings.bg;
  }
}

function syncFontPanel(): void {
  document.querySelectorAll<HTMLElement>(".font-opt").forEach((el) => {
    el.classList.toggle("selected", el.dataset.font === state.settings.font);
  });
}

function syncColorPanel(): void {
  document.querySelectorAll<HTMLElement>(".swatch").forEach((s) => {
    s.classList.toggle("selected", s.dataset.color === state.settings.accent);
  });
  const accentInput = document.getElementById("accent-hex-input") as HTMLInputElement | null;
  const accentPreview = document.getElementById("accent-hex-preview");
  if (accentInput) accentInput.value = state.settings.accent;
  if (accentPreview) accentPreview.style.background = state.settings.accent;

  document.querySelectorAll<HTMLElement>(".modal-swatch").forEach((s) => {
    s.classList.toggle("selected", s.dataset.modalColor === (state.settings.modalBg || ""));
  });
  const modalHexPreview = document.getElementById("modal-hex-preview");
  const modalHexInput = document.getElementById("modal-hex-input") as HTMLInputElement | null;
  if (state.settings.modalBg) {
    const rgbaMatch = state.settings.modalBg.match(/rgba?\(\s*(\d+),\s*(\d+),\s*(\d+)/);
    if (rgbaMatch) {
      const hex =
        "#" +
        parseInt(rgbaMatch[1], 10).toString(16).padStart(2, "0") +
        parseInt(rgbaMatch[2], 10).toString(16).padStart(2, "0") +
        parseInt(rgbaMatch[3], 10).toString(16).padStart(2, "0");
      if (modalHexInput) modalHexInput.value = hex;
      if (modalHexPreview) modalHexPreview.style.background = hex;
    }
  }
}

// =============================================
// SHORTCUTS MODAL (LIVE REMAPPABLE IN NIMBLE)
// =============================================
type ShortcutActionKey = keyof BetterMarksShortcutMap;

let shortcutRecordingAction: ShortcutActionKey | null = null;
let shortcutRecordingKeys: string[] = [];
let shortcutKeydownHandler: ((e: KeyboardEvent) => void) | null = null;

function getCustomShortcuts(): BetterMarksShortcutMap {
  return {
    ...BETTERMARKS_DEFAULT_SHORTCUTS,
    ...(state.settings.customShortcuts || {}),
  };
}

function syncAboutShortcuts(): void {
  const shortcuts = getCustomShortcuts();
  const rows = document.querySelectorAll<HTMLElement>("#modal-about .about-shortcut-row");
  const mapping = [shortcuts.trigger_bookmark, shortcuts._execute_action, shortcuts.bookmark_all_tabs];
  mapping.forEach((combo, idx) => {
    const kbdWrap = rows[idx]?.querySelector(".about-kbd");
    if (!kbdWrap) return;
    const nodes: Node[] = [];
    combo.split("+").forEach((part, partIdx) => {
      if (partIdx > 0) nodes.push(document.createTextNode("+"));
      const kbd = document.createElement("kbd");
      kbd.textContent = part.trim();
      nodes.push(kbd);
    });
    kbdWrap.replaceChildren(...nodes);
  });
}

function openShortcutsModal(): void {
  openModal(modalShortcuts);
  syncShortcutDisplay();
  bindShortcutRows();
}

function closeShortcutsModal(): void {
  cancelShortcutRecording();
  closeModal(modalShortcuts);
}

function syncShortcutDisplay(): void {
  const shortcuts = getCustomShortcuts();
  (Object.keys(BETTERMARKS_DEFAULT_SHORTCUTS) as ShortcutActionKey[]).forEach((action) => {
    const el = document.getElementById(`shortcut-keys-${action}`);
    if (el) el.textContent = shortcuts[action] || BETTERMARKS_DEFAULT_SHORTCUTS[action];
  });
  syncAboutShortcuts();
}

function bindShortcutRows(): void {
  document.querySelectorAll<HTMLElement>(".shortcut-row").forEach((row) => {
    const newRow = row.cloneNode(true) as HTMLElement;
    row.parentNode?.replaceChild(newRow, row);
    newRow.addEventListener("click", () => {
      const action = newRow.dataset.action as ShortcutActionKey | undefined;
      if (action) startShortcutRecording(action);
    });
  });
}

const DEFAULT_SHORTCUT_HINT = "Changes take effect immediately across all Nimble windows.";

function setShortcutHint(text: string): void {
  const hint = document.getElementById("shortcut-hint");
  if (hint) hint.textContent = text;
}

function isModifierOnlyKey(key: string): boolean {
  return ["Control", "Shift", "Alt", "Meta", "AltGraph"].includes(key);
}

function normalizeEventKeyForShortcut(e: KeyboardEvent): string {
  if (/^Key[A-Z]$/.test(e.code)) {
    return e.code.slice(3);
  }
  if (/^Digit[0-9]$/.test(e.code)) {
    return e.code.slice(5);
  }
  const codeMap: Record<string, string> = {
    Slash: "/",
    Period: ".",
    Comma: ",",
    Semicolon: ";",
    Quote: "'",
    Backquote: "`",
    Minus: "-",
    Equal: "=",
    BracketLeft: "[",
    BracketRight: "]",
    Backslash: "\\",
    Space: "Space",
    Tab: "Tab",
    Backspace: "Backspace",
    Delete: "Delete",
    Insert: "Insert",
    Home: "Home",
    End: "End",
    PageUp: "PageUp",
    PageDown: "PageDown",
    ArrowUp: "↑",
    ArrowDown: "↓",
    ArrowLeft: "←",
    ArrowRight: "→",
  };
  if (codeMap[e.code]) return codeMap[e.code];
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(e.key)) return e.key;
  if (e.key.length === 1) return e.key.toUpperCase();
  return e.key;
}

function isValidShortcutCombo(combo: string): boolean {
  if (!combo) return false;
  const parts = combo.split("+").map((p) => p.trim()).filter(Boolean);
  if (parts.length === 0) return false;
  const modifiers = new Set(["Ctrl", "Alt", "Shift", "Super", "Meta"]);
  const mainKeys = parts.filter((p) => !modifiers.has(p));
  if (mainKeys.length !== 1) return false;
  const hasModifier = parts.length > 1;
  const isFnKey = /^F([1-9]|1[0-9]|2[0-4])$/i.test(mainKeys[0]);
  return hasModifier || isFnKey;
}

function startShortcutRecording(action: ShortcutActionKey): void {
  cancelShortcutRecording();
  shortcutRecordingAction = action;
  shortcutRecordingKeys = [];
  void nimbleExt.bettermarks.setShortcutRecording(true).catch(() => {});

  document.querySelectorAll(".shortcut-row").forEach((r) => r.classList.remove("recording"));
  document.querySelector(`.shortcut-row[data-action="${action}"]`)?.classList.add("recording");

  const keysEl = document.getElementById(`shortcut-keys-${action}`);
  if (keysEl) keysEl.textContent = "Press keys...";
  setShortcutHint("Press your preferred key combination, then press Enter to save or Esc to cancel.");

  shortcutKeydownHandler = (e: KeyboardEvent) => {
    e.preventDefault();
    e.stopPropagation();
    e.stopImmediatePropagation();

    const noMods = !e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey;
    if (e.key === "Escape" && noMods) {
      cancelShortcutRecording();
      syncShortcutDisplay();
      return;
    }
    if (e.key === "Enter" && noMods) {
      confirmShortcutRecording();
      return;
    }
    if (e.repeat) {
      return;
    }

    const combo = buildShortcutCombo(e);
    if (isModifierOnlyKey(e.key)) {
      if (shortcutRecordingKeys.length === 0 && keysEl) {
        keysEl.textContent = combo ? `${combo}+...` : "Press keys...";
      }
      return;
    }

    if (!isValidShortcutCombo(combo)) {
      if (keysEl && shortcutRecordingKeys.length === 0) {
        keysEl.textContent = "Add Ctrl/Alt/Shift";
      }
      setShortcutHint("Include a modifier key (Ctrl, Alt, or Shift) or use a function key (F1–F12).");
      return;
    }

    if (keysEl) keysEl.textContent = combo;
    shortcutRecordingKeys = [combo];
    setShortcutHint(`Captured ${combo} — press Enter to save or Esc to cancel.`);
  };

  document.addEventListener("keydown", shortcutKeydownHandler, true);
}

function buildShortcutCombo(e: KeyboardEvent): string {
  const parts: string[] = [];
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  if (e.metaKey) parts.push("Super");

  if (!isModifierOnlyKey(e.key)) {
    parts.push(normalizeEventKeyForShortcut(e));
  }
  return parts.join("+");
}

function confirmShortcutRecording(): void {
  if (!shortcutRecordingAction || shortcutRecordingKeys.length === 0) {
    cancelShortcutRecording();
    syncShortcutDisplay();
    return;
  }
  const combo = shortcutRecordingKeys[0];
  if (!isValidShortcutCombo(combo)) {
    cancelShortcutRecording();
    syncShortcutDisplay();
    return;
  }

  state.settings.customShortcuts = {
    ...getCustomShortcuts(),
    [shortcutRecordingAction]: combo,
  };
  void persistState();
  cancelShortcutRecording();
  syncShortcutDisplay();
}

function cancelShortcutRecording(): void {
  const wasRecording = shortcutRecordingAction !== null || shortcutKeydownHandler !== null;
  if (shortcutKeydownHandler) {
    document.removeEventListener("keydown", shortcutKeydownHandler, true);
    shortcutKeydownHandler = null;
  }
  shortcutRecordingAction = null;
  shortcutRecordingKeys = [];
  document.querySelectorAll(".shortcut-row").forEach((r) => r.classList.remove("recording"));
  setShortcutHint(DEFAULT_SHORTCUT_HINT);
  if (wasRecording) {
    void nimbleExt.bettermarks.setShortcutRecording(false).catch(() => {});
  }
}

window.addEventListener("beforeunload", () => {
  if (shortcutRecordingAction !== null) {
    void nimbleExt.bettermarks.setShortcutRecording(false).catch(() => {});
  }
});

// =============================================
// BIND ALL UI EVENTS
// =============================================
function bindEvents(): void {
  searchInput.addEventListener("input", () => {
    searchNavActive = false;
    clearBookmarkFocus();
    renderSearchResults(searchInput.value.trim());
  });

  searchInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      const query = searchInput.value.trim();
      if (!query) return;
      if (searchNavActive && kbNav.focusedIndex !== -1) {
        const target = getBookmarkItems()[kbNav.focusedIndex];
        if (target) {
          e.preventDefault();
          openBookmarkUrl(target.href, true);
        }
        return;
      }
      const topResult = bookmarksList.querySelector<HTMLAnchorElement>(
        'a.bookmark-item[data-search-top-result="true"]',
      );
      if (topResult) {
        e.preventDefault();
        openBookmarkUrl(topResult.href, true);
      }
    }
  });

  // Sidebar toggle
  document.getElementById("btn-toggle-sidebar")!.addEventListener("click", toggleSidebar);
  document.getElementById("fab-hamburger")!.addEventListener("click", toggleSidebar);

  // About modal
  document.getElementById("btn-about")!.addEventListener("click", () => {
    setSidebarActive("btn-about");
    openAboutModal();
  });
  document.getElementById("close-about")!.addEventListener("click", () => {
    closeAboutModal();
    clearSidebarActive();
  });
  modalAbout.addEventListener("click", (e) => {
    if (e.target === modalAbout) {
      closeAboutModal();
      clearSidebarActive();
    }
  });
  modalAbout.querySelectorAll<HTMLAnchorElement>(".about-social-icon").forEach((a) => {
    a.addEventListener("click", (e) => {
      try {
        const parsed = new URL(a.href);
        if (parsed.protocol === "http:" || parsed.protocol === "https:") {
          e.preventDefault();
          openBookmarkUrl(parsed.toString(), true);
        }
      } catch {
        // Ignore malformed links.
      }
    });
  });

  document.getElementById("about-whats-new-btn")!.addEventListener("click", () => {
    const container = document.getElementById("about-slide-container")!;
    const btn = document.getElementById("about-whats-new-btn")!;
    if (container.classList.contains("show-changelog")) {
      container.classList.remove("show-changelog");
      btn.textContent = "See what's new \u2192";
      btn.classList.remove("showing-changelog");
    } else {
      container.classList.add("show-changelog");
      btn.textContent = "\u2190 Back to details";
      btn.classList.add("showing-changelog");
    }
  });
  document.getElementById("about-back-btn")!.addEventListener("click", () => {
    const container = document.getElementById("about-slide-container")!;
    const btn = document.getElementById("about-whats-new-btn")!;
    container.classList.remove("show-changelog");
    btn.textContent = "See what's new \u2192";
    btn.classList.remove("showing-changelog");
  });

  // Import modal
  document.getElementById("btn-import")!.addEventListener("click", () => {
    setSidebarActive("btn-import");
    resetImportModalUI();
    openModal(modalImport);
  });
  document.getElementById("close-import")!.addEventListener("click", () => {
    closeModal(modalImport);
    clearSidebarActive();
  });
  document.getElementById("import-cancel-btn")!.addEventListener("click", () => {
    closeModal(modalImport);
    clearSidebarActive();
  });
  modalImport.addEventListener("click", (e) => {
    if (e.target === modalImport) {
      closeModal(modalImport);
      clearSidebarActive();
    }
  });
  document.getElementById("import-pick-file-btn")!.addEventListener("click", async () => {
    try {
      const picked = await nimbleExt.bettermarks.importJson();
      if (!picked) return;
      pendingImportFile = picked;
      document.getElementById("import-file-label-text")!.textContent = picked.filename;
      (document.getElementById("import-confirm-btn") as HTMLButtonElement).disabled = false;
      document.getElementById("import-error")!.classList.add("hidden");
    } catch (err) {
      showImportError(err instanceof Error ? err.message : "Could not open file picker.");
    }
  });
  document.getElementById("import-confirm-btn")!.addEventListener("click", () => {
    void runImportJson();
  });

  // Add / Edit category
  document.getElementById("open-add-category")!.addEventListener("click", () => {
    resetAddCategoryModal();
    (document.getElementById("category-name-input") as HTMLInputElement).value = "";
    clearCategoryError();
    openModal(modalAddCategory);
  });
  document.getElementById("close-add-category")!.addEventListener("click", () => {
    clearCategoryError();
    resetAddCategoryModal();
    closeModal(modalAddCategory);
  });
  modalAddCategory.addEventListener("click", (e) => {
    if (e.target === modalAddCategory) {
      clearCategoryError();
      resetAddCategoryModal();
      closeModal(modalAddCategory);
    }
  });
  document.getElementById("category-name-input")!.addEventListener("input", clearCategoryError);

  document.getElementById("upload-bg-input")!.addEventListener("change", (e) => {
    const input = e.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    const labelText = document.getElementById("upload-label-text")!;
    const originalText = labelText.textContent || "Upload Background";

    saveLocalBackgroundWithCrop(file, {
      mode: "category",
      oldAssetId: pendingCategoryBgAssetId,
      input,
      onStart: () => {
        labelText.textContent = "Saving locally...";
      },
      onSuccess: (saved) => {
        pendingCategoryBg = saved.dataUrl;
        pendingCategoryBgAssetId = saved.assetId;
        labelText.textContent = file.name;
      },
      onFail: () => {
        resetFileInput(input);
        labelText.textContent = "Save Failed";
        window.setTimeout(() => {
          labelText.textContent = originalText;
        }, 2000);
      },
    });
  });

  async function doAddCategory(): Promise<void> {
    const nameInput = document.getElementById("category-name-input") as HTMLInputElement;
    const name = nameInput.value.trim();

    if (editingCategoryId) {
      if (editingNameAllowed && !name) {
        showCategoryError("Please enter a name for the category.");
        nameInput.style.borderColor = "#f87171";
        nameInput.focus();
        window.setTimeout(() => {
          nameInput.style.borderColor = "";
        }, 1500);
        return;
      }
      clearCategoryError();
      await applyEditCategory(editingNameAllowed ? name : null);
      resetAddCategoryModal();
      closeModal(modalAddCategory);
      return;
    }

    if (!name) {
      showCategoryError("Please enter a name for the category.");
      nameInput.style.borderColor = "#f87171";
      nameInput.focus();
      window.setTimeout(() => {
        nameInput.style.borderColor = "";
      }, 1500);
      return;
    }
    clearCategoryError();
    addCategory(name, pendingCategoryBg);
    closeModal(modalAddCategory);
  }

  document.getElementById("confirm-add-category")!.addEventListener("click", () => {
    void doAddCategory();
  });
  document.getElementById("category-name-input")!.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void doAddCategory();
    }
  });

  // Add bookmark
  document
    .getElementById("close-add-bookmark")!
    .addEventListener("click", () => closeModal(modalAddBookmark));
  modalAddBookmark.addEventListener("click", (e) => {
    if (e.target === modalAddBookmark) closeModal(modalAddBookmark);
  });
  ["bookmark-name-input", "bookmark-url-input"].forEach((id) => {
    document.getElementById(id)!.addEventListener("input", clearBookmarkError);
  });

  function doAddBookmark(): void {
    const nameInput = document.getElementById("bookmark-name-input") as HTMLInputElement;
    const urlInput = document.getElementById("bookmark-url-input") as HTMLInputElement;
    const name = nameInput.value.trim();
    const url = urlInput.value.trim();
    if (!name || !url) {
      showBookmarkError("Please fill in both name and link for the bookmark.");
      if (!name) {
        nameInput.style.borderColor = "#f87171";
        nameInput.focus();
      } else {
        urlInput.style.borderColor = "#f87171";
        urlInput.focus();
      }
      window.setTimeout(() => {
        nameInput.style.borderColor = "";
        urlInput.style.borderColor = "";
      }, 1500);
      return;
    }
    if (!state.selectedCategoryId || state.selectedCategoryId === FAVOURITES_ID) return;
    addBookmark(state.selectedCategoryId, name, url);
    nameInput.value = "";
    urlInput.value = "";
    clearBookmarkError();
    closeModal(modalAddBookmark);
  }

  document.getElementById("confirm-add-bookmark")!.addEventListener("click", doAddBookmark);
  ["bookmark-name-input", "bookmark-url-input"].forEach((id) => {
    document.getElementById(id)!.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        doAddBookmark();
      }
    });
  });

  // Sidebar panel triggers
  document.getElementById("btn-bg")!.addEventListener("click", () => {
    bgPanelDirty = false;
    setSidebarActive("btn-bg");
    syncBgPanel();
    openModal(panelBg);
  });
  document.getElementById("btn-font")!.addEventListener("click", () => {
    fontPanelDirty = false;
    setSidebarActive("btn-font");
    syncFontPanel();
    void loadFontPanelFonts();
    openModal(panelFont);
  });
  document.getElementById("btn-color")!.addEventListener("click", () => {
    colorPanelDirty = false;
    setSidebarActive("btn-color");
    syncColorPanel();
    openModal(panelColor);
  });
  document.getElementById("btn-shortcuts")!.addEventListener("click", () => {
    setSidebarActive("btn-shortcuts");
    openShortcutsModal();
  });
  document.getElementById("close-shortcuts")!.addEventListener("click", () => {
    closeShortcutsModal();
    clearSidebarActive();
  });
  modalShortcuts.addEventListener("click", (e) => {
    if (e.target === modalShortcuts) {
      closeShortcutsModal();
      clearSidebarActive();
    }
  });
  document.getElementById("reset-shortcuts-btn")!.addEventListener("click", () => {
    cancelShortcutRecording();
    state.settings.customShortcuts = { ...BETTERMARKS_DEFAULT_SHORTCUTS };
    void persistState();
    syncShortcutDisplay();
  });

  document.getElementById("btn-export")!.addEventListener("click", () => {
    void exportBookmarks();
  });

  document.getElementById("close-panel-bg")!.addEventListener("click", () => {
    closeModal(panelBg);
    clearSidebarActive();
  });
  document.getElementById("close-panel-font")!.addEventListener("click", () => {
    closeModal(panelFont);
    clearSidebarActive();
  });
  document.getElementById("close-panel-color")!.addEventListener("click", () => {
    closeModal(panelColor);
    clearSidebarActive();
  });
  panelBg.addEventListener("click", (e) => {
    if (e.target === panelBg) {
      closeModal(panelBg);
      clearSidebarActive();
    }
  });
  panelFont.addEventListener("click", (e) => {
    if (e.target === panelFont) {
      closeModal(panelFont);
      clearSidebarActive();
    }
  });
  panelColor.addEventListener("click", (e) => {
    if (e.target === panelColor) {
      closeModal(panelColor);
      clearSidebarActive();
    }
  });

  panelBg.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && bgPanelDirty) {
      e.preventDefault();
      void persistState();
      closeModal(panelBg);
      clearSidebarActive();
    }
  });
  panelFont.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && fontPanelDirty) {
      e.preventDefault();
      void persistState();
      closeModal(panelFont);
      clearSidebarActive();
    }
  });
  panelColor.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && colorPanelDirty) {
      e.preventDefault();
      void persistState();
      closeModal(panelColor);
      clearSidebarActive();
    }
  });

  // Panel tabs
  document.querySelectorAll<HTMLElement>(".tab-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tabId = btn.dataset.tab;
      const modalEl = btn.closest(".modal");
      if (!tabId || !modalEl) return;
      modalEl.querySelectorAll(".tab-btn").forEach((b) => b.classList.remove("active"));
      btn.classList.add("active");
      modalEl.querySelectorAll(".tab-content").forEach((tc) => tc.classList.add("hidden"));
      document.getElementById(tabId)?.classList.remove("hidden");
    });
  });

  // Background presets
  document.querySelectorAll<HTMLElement>(".bg-preset").forEach((el) => {
    el.addEventListener("click", () => {
      document.querySelectorAll(".bg-preset").forEach((p) => p.classList.remove("active"));
      el.classList.add("active");
      const bg = el.dataset.bg || "none";
      if (state.settings.bgAssetId) {
        void nimbleExt.bettermarks.deleteBgImage(state.settings.bgAssetId).catch(() => {});
        state.settings.bgAssetId = null;
      }
      if (bg === "auto") {
        state.settings.bgType = "auto";
        state.settings.bg = NIMBLE_AUTO_BG;
      } else if (bg === "none") {
        state.settings.bgType = "none";
        state.settings.bg = "#1f1f23";
      } else {
        state.settings.bgType = "gradient";
        state.settings.bg = bg;
      }
      void persistState();
      applySettings();
      window.setTimeout(() => {
        closeModal(panelBg);
        clearSidebarActive();
      }, 120);
    });
  });

  // Upload custom popup background (local-only with interactive cropper!)
  document.getElementById("upload-bg-main")!.addEventListener("change", (e) => {
    const input = e.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    const labelSpan = input.closest(".upload-area")?.querySelector("span");
    const originalText = labelSpan?.textContent || "Upload Custom Image";

    saveLocalBackgroundWithCrop(file, {
      mode: "popup",
      oldAssetId: state.settings.bgAssetId,
      input,
      onStart: () => {
        if (labelSpan) labelSpan.textContent = "Saving locally...";
      },
      onSuccess: (saved) => {
        state.settings.bg = `url('${saved.dataUrl}') center/cover no-repeat`;
        state.settings.bgAssetId = saved.assetId;
        state.settings.bgType = "image";
        void persistState();
        applySettings();
        window.setTimeout(() => {
          closeModal(panelBg);
          clearSidebarActive();
          if (labelSpan) labelSpan.textContent = originalText;
        }, 120);
      },
      onFail: () => {
        resetFileInput(input);
        if (labelSpan) {
          labelSpan.textContent = "Save Failed";
          window.setTimeout(() => {
            labelSpan.textContent = originalText;
          }, 2000);
        }
      },
    });
  });

  // Background solid swatches & hex
  document.querySelectorAll<HTMLElement>(".bg-swatch").forEach((el) => {
    el.addEventListener("click", () => {
      document.querySelectorAll(".bg-swatch").forEach((s) => s.classList.remove("active"));
      el.classList.add("active");
      if (state.settings.bgAssetId) {
        void nimbleExt.bettermarks.deleteBgImage(state.settings.bgAssetId).catch(() => {});
        state.settings.bgAssetId = null;
      }
      const color = el.dataset.color || "#1a1a2e";
      state.settings.bg = color;
      state.settings.bgType = "color";
      void persistState();
      applySettings();
      const bgHexInput = document.getElementById("bg-hex-input") as HTMLInputElement | null;
      const bgHexPreview = document.getElementById("bg-hex-preview");
      if (bgHexInput) bgHexInput.value = color;
      if (bgHexPreview) bgHexPreview.style.background = color;
      window.setTimeout(() => {
        closeModal(panelBg);
        clearSidebarActive();
      }, 120);
    });
  });

  const bgHexInput = document.getElementById("bg-hex-input") as HTMLInputElement;
  const bgHexPreview = document.getElementById("bg-hex-preview")!;
  bgHexInput.addEventListener("input", () => {
    const val = normalizeHex(bgHexInput.value);
    if (isValidHex(val)) bgHexPreview.style.background = val;
  });
  function applyBgHex(): boolean {
    const val = normalizeHex(bgHexInput.value);
    if (!isValidHex(val)) {
      bgHexInput.style.borderColor = "#f87171";
      window.setTimeout(() => {
        bgHexInput.style.borderColor = "";
      }, 1200);
      return false;
    }
    if (state.settings.bgAssetId) {
      void nimbleExt.bettermarks.deleteBgImage(state.settings.bgAssetId).catch(() => {});
      state.settings.bgAssetId = null;
    }
    state.settings.bg = val;
    state.settings.bgType = "color";
    bgHexPreview.style.background = val;
    document.querySelectorAll(".bg-swatch").forEach((s) => s.classList.remove("active"));
    applySettings();
    bgPanelDirty = true;
    return true;
  }
  document.getElementById("bg-hex-apply")!.addEventListener("click", () => {
    if (applyBgHex()) {
      void persistState();
      closeModal(panelBg);
      clearSidebarActive();
    }
  });
  bgHexInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      if (applyBgHex()) {
        void persistState();
        closeModal(panelBg);
        clearSidebarActive();
      }
    }
  });

  // Fonts
  document.querySelectorAll<HTMLElement>(".font-opt").forEach((el) => {
    el.addEventListener("click", () => {
      if (el.dataset.font) selectFont(el, el.dataset.font);
    });
  });

  const fontEmbedInput = document.getElementById("font-embed-input") as HTMLInputElement;
  const fontEmbedStatus = document.getElementById("font-embed-status")!;
  function doFontEmbed(): void {
    const raw = fontEmbedInput.value.trim();
    if (!raw) return;
    const safeRaw = sanitizeCustomFontFamily(raw);
    if (!safeRaw) {
      fontEmbedStatus.style.color = "#f87171";
      fontEmbedStatus.textContent =
        "Font name may only contain letters, numbers, spaces, and hyphens.";
      return;
    }
    const words = safeRaw.split(/\s+/).map((w) => w.charAt(0).toUpperCase() + w.slice(1));
    const encoded = words.map((w) => encodeURIComponent(w)).join("+");
    const family = words.join(" ");
    const url = `https://fonts.googleapis.com/css2?family=${encoded}:wght@400;700&display=swap`;
    fontEmbedStatus.style.color = "var(--subtext)";
    fontEmbedStatus.textContent = "Loading…";
    loadFontFromUrl(url);
    window.setTimeout(() => {
      void document.fonts.ready.then(() => {
        const cssFamily = `'${family}', sans-serif`;
        state.settings.font = cssFamily;
        document.documentElement.style.setProperty("--font", cssFamily);
        const alreadyExists = (state.settings.customFonts || []).find((cf) => cf.family === family);
        if (!alreadyExists) {
          state.settings.customFonts = [
            ...(state.settings.customFonts || []),
            { label: raw, family, url },
          ];
        }
        appendFontOption(family, family, true);
        document.querySelectorAll(".font-opt").forEach((f) => f.classList.remove("selected"));
        document
          .querySelector(`.font-opt[data-font="${CSS.escape(cssFamily)}"]`)
          ?.classList.add("selected");
        fontEmbedStatus.style.color = "#4ade80";
        fontEmbedStatus.textContent = `✓ Previewing "${family}" — press Enter to confirm`;
        fontEmbedInput.value = "";
        fontPanelDirty = true;
      });
    }, 800);
  }
  document.getElementById("font-embed-btn")!.addEventListener("click", doFontEmbed);
  fontEmbedInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      if (fontEmbedInput.value.trim()) {
        doFontEmbed();
      } else if (fontPanelDirty) {
        void persistState();
        closeModal(panelFont);
        clearSidebarActive();
        fontEmbedStatus.textContent = "";
      }
    }
  });

  // Accent colors
  document.querySelectorAll<HTMLElement>(".swatch").forEach((el) => {
    el.addEventListener("click", () => {
      document.querySelectorAll(".swatch").forEach((s) => s.classList.remove("selected"));
      el.classList.add("selected");
      const color = el.dataset.color || "#ffffff";
      state.settings.accent = color;
      const hexInput = document.getElementById("accent-hex-input") as HTMLInputElement | null;
      if (hexInput) hexInput.value = color;
      void persistState();
      applySettings();
      window.setTimeout(() => {
        closeModal(panelColor);
        clearSidebarActive();
      }, 120);
    });
  });

  const accentHexInput = document.getElementById("accent-hex-input") as HTMLInputElement;
  const accentHexPreview = document.getElementById("accent-hex-preview")!;
  accentHexInput.addEventListener("input", () => {
    const val = normalizeHex(accentHexInput.value);
    if (isValidHex(val)) accentHexPreview.style.background = val;
  });
  function applyAccentHex(): boolean {
    const val = normalizeHex(accentHexInput.value);
    if (!isValidHex(val)) {
      accentHexInput.style.borderColor = "#f87171";
      window.setTimeout(() => {
        accentHexInput.style.borderColor = "";
      }, 1200);
      return false;
    }
    document.querySelectorAll(".swatch").forEach((s) => s.classList.remove("selected"));
    state.settings.accent = val;
    accentHexPreview.style.background = val;
    applySettings();
    colorPanelDirty = true;
    return true;
  }
  document.getElementById("accent-hex-apply")!.addEventListener("click", () => {
    if (applyAccentHex()) {
      void persistState();
      closeModal(panelColor);
      clearSidebarActive();
    }
  });
  accentHexInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      if (applyAccentHex()) {
        void persistState();
        closeModal(panelColor);
        clearSidebarActive();
      }
    }
  });

  // Modal colors
  document.querySelectorAll<HTMLElement>(".modal-swatch").forEach((el) => {
    el.addEventListener("click", () => {
      document.querySelectorAll(".modal-swatch").forEach((s) => s.classList.remove("selected"));
      el.classList.add("selected");
      state.settings.modalBg = el.dataset.modalColor || null;
      void persistState();
      applyModalBg();
      applyModalTextAdaptation();
      const previewHex = el.dataset.preview;
      const modalHexInput = document.getElementById("modal-hex-input") as HTMLInputElement | null;
      const modalHexPreview = document.getElementById("modal-hex-preview");
      if (modalHexInput && previewHex) modalHexInput.value = previewHex;
      if (modalHexPreview && previewHex) modalHexPreview.style.background = previewHex;
      window.setTimeout(() => {
        closeModal(panelColor);
        clearSidebarActive();
      }, 120);
    });
  });

  const modalHexInput = document.getElementById("modal-hex-input") as HTMLInputElement;
  const modalHexPreview = document.getElementById("modal-hex-preview")!;
  modalHexInput.addEventListener("input", () => {
    const val = normalizeHex(modalHexInput.value);
    if (isValidHex(val)) modalHexPreview.style.background = val;
  });
  function applyModalHex(): boolean {
    const val = normalizeHex(modalHexInput.value);
    if (!isValidHex(val)) {
      modalHexInput.style.borderColor = "#f87171";
      window.setTimeout(() => {
        modalHexInput.style.borderColor = "";
      }, 1200);
      return false;
    }
    const { r, g, b } = hexToRgb(val);
    state.settings.modalBg = `rgba(${r}, ${g}, ${b}, 0.97)`;
    modalHexPreview.style.background = val;
    document.querySelectorAll(".modal-swatch").forEach((s) => s.classList.remove("selected"));
    applyModalBg();
    applyModalTextAdaptation();
    colorPanelDirty = true;
    return true;
  }
  document.getElementById("modal-hex-apply")!.addEventListener("click", () => {
    if (applyModalHex()) {
      void persistState();
      closeModal(panelColor);
      clearSidebarActive();
    }
  });
  modalHexInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      if (applyModalHex()) {
        void persistState();
        closeModal(panelColor);
        clearSidebarActive();
      }
    }
  });
}
