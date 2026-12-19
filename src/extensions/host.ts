import { invoke } from "@tauri-apps/api/core";
import type { ShellSnapshot } from "../types";
import { bindExtensionBridge } from "./bridge";
import { CategorizeOverlayController } from "./bettermarks/categorize-overlay";
import { BETTERMARKS_DEFAULT_SHORTCUTS, BETTERMARKS_EXTENSION_ID } from "./bettermarks/manifest";
import { getBuiltInExtension, renderExtensionsPopupList } from "./registry";
import type { BetterMarksShortcutMap, BetterMarksState, NimbleExtHostEvent } from "./types";

export interface ExtensionHostOptions {
  getSnapshot: () => ShellSnapshot | null;
  onSnapshot: (snapshot: ShellSnapshot) => void;
  syncInput: (force?: boolean) => void;
  restoreContentFocus: () => void;
  dismissToolbarOverlays: () => Promise<void>;
}

export function createExtensionHost(options: ExtensionHostOptions) {
  const extensionsListEl = document.getElementById("extensions-list") as HTMLElement;
  const backdropEl = document.getElementById("extension-overlay-backdrop") as HTMLElement;
  const hostEl = document.getElementById("extension-overlay-host") as HTMLElement;
  const noticeEl = document.getElementById("extension-notice-host") as HTMLElement;

  let activeExtensionId: string | null = null;
  let activeIframe: HTMLIFrameElement | null = null;
  let closeTimer: number | undefined;
  let noticeTimer: number | undefined;
  let cachedShortcuts: BetterMarksShortcutMap = { ...BETTERMARKS_DEFAULT_SHORTCUTS };
  let currentAppearance: "dark" | "light" =
    document.documentElement.dataset.appearance === "light" ? "light" : "dark";

  const categorizeOverlay = new CategorizeOverlayController();

  function refreshExtensionsMenu(): void {
    renderExtensionsPopupList(extensionsListEl, {
      shortcutHints: {
        [BETTERMARKS_EXTENSION_ID]: cachedShortcuts._execute_action,
      },
      onLaunch: (extensionId) => {
        void (async () => {
          await options.dismissToolbarOverlays();
          openExtension(extensionId);
        })();
      },
    });
  }

  void invoke<BetterMarksShortcutMap>("ext_bettermarks_shortcuts")
    .then((shortcuts) => {
      cachedShortcuts = { ...BETTERMARKS_DEFAULT_SHORTCUTS, ...shortcuts };
      refreshExtensionsMenu();
    })
    .catch(() => {
      refreshExtensionsMenu();
    });

  bindExtensionBridge(() => activeIframe?.contentWindow ?? null, {
    getSnapshot: options.getSnapshot,
    onSnapshot: options.onSnapshot,
    getAppearance: () => currentAppearance,
    onShortcutsUpdated: (next) => {
      if (next) {
        cachedShortcuts = { ...BETTERMARKS_DEFAULT_SHORTCUTS, ...next };
        refreshExtensionsMenu();
      }
    },
  });

  function syncAppearance(appearance: "dark" | "light"): void {
    const next = appearance === "light" ? "light" : "dark";
    if (next === currentAppearance) return;
    currentAppearance = next;
    categorizeOverlay.setAppearance(next);
    if (activeIframe?.contentWindow) {
      const msg: NimbleExtHostEvent = {
        channel: "nimble-ext-event",
        event: "appearance-changed",
        payload: { appearance: next },
      };
      activeIframe.contentWindow.postMessage(msg, window.location.origin);
    }
  }

  function notifyIframeStateUpdated(): void {
    if (!activeIframe?.contentWindow) return;
    const msg: NimbleExtHostEvent = {
      channel: "nimble-ext-event",
      event: "state-updated",
    };
    activeIframe.contentWindow.postMessage(msg, window.location.origin);
  }

  function isOpen(): boolean {
    return activeExtensionId !== null || categorizeOverlay.isOpen();
  }

  function openExtension(extensionId: string): void {
    const manifest = getBuiltInExtension(extensionId);
    if (!manifest) return;

    if (categorizeOverlay.isOpen()) {
      categorizeOverlay.close();
    }
    hideNoticeImmediate();

    if (activeExtensionId === extensionId && activeIframe) {
      activeIframe.focus();
      try {
        activeIframe.contentWindow?.focus();
      } catch {
        // ignore focus errors
      }
      return;
    }

    window.clearTimeout(closeTimer);
    hostEl.classList.remove("is-closing");
    hostEl.replaceChildren();

    const iframe = document.createElement("iframe");
    iframe.className = "extension-overlay-iframe";
    const entrySep = manifest.overlay.entryPath.includes("?") ? "&" : "?";
    iframe.src = `${manifest.overlay.entryPath}${entrySep}appearance=${currentAppearance}`;
    iframe.title = manifest.name;
    iframe.addEventListener("load", () => {
      const msg: NimbleExtHostEvent = {
        channel: "nimble-ext-event",
        event: "appearance-changed",
        payload: { appearance: currentAppearance },
      };
      iframe.contentWindow?.postMessage(msg, window.location.origin);
      iframe.focus();
      try {
        iframe.contentWindow?.focus();
      } catch {
        // ignore focus errors
      }
    });

    hostEl.append(iframe);
    backdropEl.hidden = false;
    hostEl.hidden = false;
    activeExtensionId = extensionId;
    activeIframe = iframe;
    options.syncInput(true);
  }

  function closeExtension(): void {
    if (!activeExtensionId) return;
    activeExtensionId = null;
    void invoke<void>("ext_bettermarks_set_shortcut_recording", { recording: false }).catch(
      () => {},
    );
    backdropEl.hidden = true;
    hostEl.classList.add("is-closing");
    options.syncInput(true);
    options.restoreContentFocus();

    window.clearTimeout(closeTimer);
    closeTimer = window.setTimeout(() => {
      hostEl.hidden = true;
      hostEl.classList.remove("is-closing");
      hostEl.replaceChildren();
      activeIframe = null;
      options.syncInput(true);
    }, 200);
  }

  function toggleExtension(extensionId: string): void {
    if (activeExtensionId === extensionId) {
      closeExtension();
    } else {
      void options.dismissToolbarOverlays().then(() => {
        openExtension(extensionId);
      });
    }
  }

  function hideNoticeImmediate(): void {
    window.clearTimeout(noticeTimer);
    noticeEl.hidden = true;
    noticeEl.classList.remove("is-closing");
    noticeEl.replaceChildren();
  }

  function showRestrictedNotice(): void {
    hideNoticeImmediate();
    noticeEl.innerHTML = `
      <p class="extension-notice-title">Can't bookmark this page</p>
      <p class="extension-notice-reason">Browser internal pages (settings, downloads, history, new tab, etc.) can't be bookmarked by extensions.</p>
    `;
    noticeEl.hidden = false;
    options.syncInput(true);
    noticeTimer = window.setTimeout(() => {
      noticeEl.classList.add("is-closing");
      window.setTimeout(() => {
        hideNoticeImmediate();
        options.syncInput(true);
      }, 190);
    }, 2600);
  }

  async function triggerCategorizeCurrentTab(): Promise<void> {
    if (activeExtensionId) {
      closeExtension();
    }
    await options.dismissToolbarOverlays();

    const snap = options.getSnapshot();
    const activeTab = snap?.tabs.find((t) => t.id === snap.activeTab);
    const url = activeTab?.url || snap?.navigation.url || "";
    const title = activeTab?.title || snap?.navigation.title || url;

    if (!url || !/^https?:\/\//i.test(url)) {
      showRestrictedNotice();
      return;
    }

    backdropEl.hidden = false;
    await categorizeOverlay.open({
      url,
      title,
      fullscreen: Boolean(snap?.fullscreen),
      appearance: currentAppearance,
      onSaved: () => {
        notifyIframeStateUpdated();
      },
      onClosed: () => {
        if (!activeExtensionId) {
          backdropEl.hidden = true;
        }
        options.syncInput(true);
        options.restoreContentFocus();
      },
    });
    options.syncInput(true);
  }

  async function triggerBookmarkAllTabs(): Promise<void> {
    const snap = options.getSnapshot();
    if (!snap) return;

    const validTabs = snap.tabs.filter((t) => /^https?:\/\//i.test(t.url));
    if (validTabs.length === 0) {
      showRestrictedNotice();
      return;
    }

    const now = Date.now();
    const dateStr = new Date().toLocaleDateString("en-US", {
      month: "short",
      day: "numeric",
      year: "numeric",
    });

    const state = await invoke<BetterMarksState>("ext_bettermarks_load_state");
    const categoryId = `cat_${now}`;
    state.categories.push({
      id: categoryId,
      name: `Auto bookmarks - ${dateStr}`,
      bg: null,
      bgAssetId: null,
      bgPublicId: null,
      bookmarks: validTabs.map((t) => ({
        id: `bm_${now}_${Math.random().toString(36).slice(2, 8)}`,
        name: t.title || t.url,
        url: t.url,
        pinned: false,
      })),
    });
    state.selectedCategoryId = categoryId;

    await invoke<void>("ext_bettermarks_save_state", { nextState: state });
    await options.dismissToolbarOverlays();
    if (activeExtensionId === BETTERMARKS_EXTENSION_ID) {
      notifyIframeStateUpdated();
    } else {
      openExtension(BETTERMARKS_EXTENSION_ID);
    }
  }

  backdropEl.addEventListener("mousedown", () => {
    if (categorizeOverlay.isOpen()) {
      categorizeOverlay.close();
    } else if (activeExtensionId) {
      closeExtension();
    }
  });

  window.addEventListener("message", (event: MessageEvent) => {
    if (event.origin !== window.location.origin) return;
    if (event.data && event.data.type === "bm-close-overlay") {
      closeExtension();
    }
  });

  document.addEventListener("visibilitychange", () => {
    if (document.hidden && activeExtensionId) {
      closeExtension();
    }
  });

  return {
    isOpen,
    noticeEl,
    syncAppearance,
    refreshExtensionsMenu,
    openExtension,
    closeExtension,
    toggleExtension,
    triggerCategorizeCurrentTab,
    triggerBookmarkAllTabs,
    getShortcuts: () => ({ ...cachedShortcuts }),
  };
}
