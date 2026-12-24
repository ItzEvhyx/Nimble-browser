import "@fontsource/dm-sans/latin-400.css";
import "@fontsource/rubik/latin-700.css";
import { version as appVersion } from "../package.json";
import "./styles.css";
import { createPdfSearch } from "./pdfSearchController";
import { binaryPayloadLength, imageSrcFromBytes } from "./binaryImage";
import { computeInlineAutocomplete, type InlineAutocompleteMatch } from "./addressAutocomplete";
import {
  formatTrustedAddressDisplay,
  resolveAuthoritativeWebIdentity,
} from "./addressDisplay";
import {
  canCommitBrowserLayout,
  computeChromeTopHeight,
  isDockedBrowserLayout,
  normalizeBrowserLayout,
} from "./browserLayout";
import { enhanceNativeSelect } from "./customDropdown";
import { alignBackdrop } from "./glassBackdrop";
import { createInspectorControls } from "./inspectorControls";
import { createAppLifecycle } from "./appLifecycle";
import { isBackdropClick } from "./dialog";
import { createPowerControls } from "./powerControls";
import {
  createPrivacyControls,
  logDiagnosticError,
  logDiagnosticWarn,
} from "./privacyControls";
import {
  type BrowserShortcutActionId,
  getEffectiveShortcut,
  isShortcutCustomized,
  matchesBrowserShortcut,
  matchesFloatingControlsShortcut,
} from "./shortcuts";
import { createQrDialog } from "./qrDialog";
import { createTabLayout } from "./tabLayout";
import { createTabHoverPreview } from "./tabHoverPreview";
import {
  computeResizedTabWidth,
  type TabResizeEdge,
  TabWidthStore,
} from "./tabResize";
import { createTabSearch } from "./tabSearch";
import {
  extractShortcutDigit,
  TAB_SWITCH_CHORD_TIMEOUT_MS,
  TabSwitchChordState,
} from "./tabSwitchShortcut";
import { createWallpaperControls } from "./wallpaper";
import {
  BASE_PDF_DISPLAY_DPI,
  clampPdfZoom,
  computeAnchoredScrollPosition,
  computePdfVisibleWindowOrder,
  computePdfRenderDpi,
  computePinchZoomPercent,
  computeTargetScrollTopForPage,
  computeVisiblePdfPage,
  computeWheelZoomPercent,
  computeZoomAnchorFromFrames,
  DEFAULT_PDF_ZOOM,
  formatPdfFileUrl,
  formatPdfZoomPercent,
  MAX_CACHED_PDF_DOCS,
  MAX_PDF_RENDER_PAGES,
  MAX_PDF_ZOOM,
  MIN_PDF_ZOOM,
  PdfRenderCache,
  PdfSessionStore,
  stepPdfZoom,
  type PdfFrameMetric,
  type PdfReadingPosition,
  type PdfRenderCacheEntry,
  type PdfZoomAnchor,
} from "./pdfViewerState";
import { createExtensionHost } from "./extensions/host";
import { BETTERMARKS_EXTENSION_ID } from "./extensions/bettermarks/manifest";

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";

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
  computeTabReorderIndex,
  describeDownloadStatus,
  extractOriginLabel,
  formatBytes,
  formatClockTime,
  formatEta,
  formatFindMatchLabel,
  formatSpeed,
  groupDownloadsByDate,
  groupHistoryByDate,
  inferWorkspaceIcon,
  type DownloadFileKind,
  type TabSlotRect,
} from "./overlayCoordinator";
import type {
  ActiveOverlay,
  AddressSuggestion,
  AddressSuggestionsResult,
  AppearanceMode,
  BlockingLevel,
  BrowserTab,
  ConnectionSecurity,
  DownloadBehavior,
  DownloadRecord,
  FindAction,
  FindInPageState,
  FocusDirective,
  HistoryEntry,
  LogicalRect,
  PlatformInfo,
  QuickSiteRecord,
  SearchProvider,
  ShellPage,
  ShellSnapshot,
  ShieldsSnapshot,
  SiteShieldsPatch,
  StartupPreference,
  TabAction,
  TabPageKind,
  UserPreferences,
  ZoomAction,
} from "./types";

const toolsScrimEl = document.getElementById("tools-scrim") as HTMLElement;
const topRowEl = document.getElementById("top-row") as HTMLElement;
const sidebarToggleBtn = document.getElementById("btn-sidebar-toggle") as HTMLButtonElement;
const downloadsBtn = document.getElementById("btn-downloads") as HTMLButtonElement;
const downloadsProgressFill = document.getElementById("downloads-progress-fill") as HTMLElement;
const extensionsBtn = document.getElementById("btn-extensions") as HTMLButtonElement;
const menuBtn = document.getElementById("btn-menu") as HTMLButtonElement;
const omnibox = document.getElementById("omnibox") as HTMLElement;
const omniboxPill = document.getElementById("omnibox-pill") as HTMLElement;
const backBtn = document.getElementById("btn-back") as HTMLButtonElement;
const forwardBtn = document.getElementById("btn-forward") as HTMLButtonElement;
const reloadBtn = document.getElementById("btn-reload") as HTMLButtonElement;
const reloadIcon = document.getElementById("icon-reload") as HTMLImageElement;
const addressForm = document.getElementById("address-form") as HTMLFormElement;
const addressInput = document.getElementById("address-input") as HTMLInputElement;
const addressLeadingIcon = document.getElementById("icon-search") as HTMLImageElement;
const addressSuggestions = document.getElementById("address-suggestions") as HTMLElement;
const connectionBadge = document.getElementById("connection-badge") as HTMLElement;
const loadProgressBar = document.getElementById("load-progress-bar") as HTMLElement;

const tabBarEl = document.querySelector(".tab-bar") as HTMLElement;
const tabStrip = document.getElementById("tab-strip") as HTMLDivElement;
const tabDropMarker = document.getElementById("tab-drop-marker") as HTMLElement;
const tabTemplate = document.getElementById("tab-template") as HTMLTemplateElement;
const toggleTabNames = document.getElementById("btn-toggle-tab-names") as HTMLButtonElement;
const newTabBtn = document.getElementById("btn-new-tab") as HTMLButtonElement;
const dragArea = document.getElementById("window-drag") as HTMLElement;
const tabDetachIndicator = document.getElementById("tab-detach-indicator") as HTMLElement;
const workspaceStatus = document.getElementById("workspace-status") as HTMLElement;
const workspaceStatusMessage = document.getElementById("workspace-status-message") as HTMLElement;

const newTabStage = document.getElementById("new-tab-stage") as HTMLElement;

const downloadsPageStage = document.getElementById("downloads-page-stage") as HTMLElement;
const downloadsSearchInput = document.getElementById("downloads-search-input") as HTMLInputElement;
const clearAllDownloadsBtn = document.getElementById("btn-clear-all-downloads") as HTMLButtonElement;
const downloadsPageGroups = document.getElementById("downloads-page-groups") as HTMLElement;
const downloadsPageEmpty = document.getElementById("downloads-page-empty") as HTMLElement;
const downloadsPageEmptyTitle = document.getElementById("downloads-page-empty-title") as HTMLElement;
const downloadsPageEmptyCopy = document.getElementById("downloads-page-empty-copy") as HTMLElement;

const historyPageStage = document.getElementById("history-page-stage") as HTMLElement;
const historySearchInput = document.getElementById("history-search-input") as HTMLInputElement;
const clearHistoryBtn = document.getElementById("btn-clear-history") as HTMLButtonElement;
const historyPageGroups = document.getElementById("history-page-groups") as HTMLElement;
const historyPageEmpty = document.getElementById("history-page-empty") as HTMLElement;
const historyPageEmptyTitle = document.getElementById("history-page-empty-title") as HTMLElement;
const historyPageEmptyCopy = document.getElementById("history-page-empty-copy") as HTMLElement;

const DEFAULT_GLASS_STYLE = "liquid-glass";
const DEFAULT_GLASS_GRADIENT_CONTRAST = 100;
const tabSwitchHud = document.getElementById("tab-switch-hud") as HTMLElement | null;
const glassContrastSlider = document.getElementById("pref-glass-gradient-contrast") as HTMLInputElement | null;
const glassContrastValueEl = document.getElementById("pref-glass-gradient-contrast-value") as HTMLElement | null;
const resetGlassContrastBtn = document.getElementById("btn-reset-glass-contrast") as HTMLButtonElement | null;
const tabWidthStore = new TabWidthStore();
const tabSwitchChord = new TabSwitchChordState();
let tabSwitchChordTimer = 0;
let isTabResizing = false;
const uiScaleSelect = document.getElementById("pref-ui-scale-select") as HTMLSelectElement;
const uiScaleDropdown = enhanceNativeSelect(uiScaleSelect);
const settingsPageStage = document.getElementById("settings-page-stage") as HTMLElement;
const settingsSavedPill = document.getElementById("settings-saved-pill") as HTMLElement;
const settingsDlDirForm = document.getElementById("settings-dl-dir-form") as HTMLFormElement;
const settingsDlDirInput = document.getElementById("settings-dl-dir-input") as HTMLInputElement;
const resetDlDirBtn = document.getElementById("btn-reset-dl-dir") as HTMLButtonElement;
const settingsDlDirError = document.getElementById("settings-dl-dir-error") as HTMLElement;

const quickSettingsMenu = document.getElementById("quick-settings-menu") as HTMLElement;
const menuPrivateBtn = document.getElementById("btn-menu-private") as HTMLButtonElement;
const privateStart = document.getElementById("private-start") as HTMLElement;
const privateIndicator = document.getElementById("private-indicator") as HTMLElement;
const privateCookieSwitch = document.getElementById("private-cookie-switch") as HTMLButtonElement;
const privateCookieStatus = document.getElementById("private-cookie-status") as HTMLElement;
const menuNewTabBtn = document.getElementById("btn-menu-new-tab") as HTMLButtonElement;
const menuDownloadsBtn = document.getElementById("btn-menu-downloads") as HTMLButtonElement;
const menuWorkspacesBtn = document.getElementById("btn-menu-workspaces") as HTMLButtonElement;
const menuExtensionsBtn = document.getElementById("btn-menu-extensions") as HTMLButtonElement;
const menuHistoryBtn = document.getElementById("btn-menu-history") as HTMLButtonElement;
const menuDeleteDataBtn = document.getElementById("btn-menu-delete-data") as HTMLButtonElement;
const menuZoomRow = document.getElementById("menu-zoom-row") as HTMLElement;
const zoomOutBtn = document.getElementById("btn-zoom-out") as HTMLButtonElement;
const zoomResetBtn = document.getElementById("btn-zoom-reset") as HTMLButtonElement;
const zoomValueLabel = document.getElementById("zoom-value-label") as HTMLElement;
const zoomInBtn = document.getElementById("btn-zoom-in") as HTMLButtonElement;
const fullscreenBtn = document.getElementById("btn-fullscreen") as HTMLButtonElement;
const fullscreenExitHint = document.getElementById("fullscreen-exit-hint") as HTMLElement | null;
const fullscreenExitOrigin = document.getElementById("fullscreen-exit-origin") as HTMLElement | null;
const exitFullscreenBtn = document.getElementById("btn-exit-fullscreen") as HTMLButtonElement | null;
const menuSavePageBtn = document.getElementById("btn-menu-save-page") as HTMLButtonElement;
const menuPageQrBtn = document.getElementById("btn-menu-page-qr") as HTMLButtonElement;
const menuWebappBtn = document.getElementById("btn-menu-webapp") as HTMLButtonElement;
const menuTaskManagerBtn = document.getElementById("btn-menu-task-manager") as HTMLButtonElement;
const pageQrBtn = document.getElementById("btn-page-qr") as HTMLButtonElement;
const webappDialog = document.getElementById("webapp-dialog") as HTMLDialogElement;
const closeConfirmDialog = document.getElementById("close-confirm-dialog") as HTMLDialogElement;
const closeConfirmTitle = document.getElementById("close-confirm-title") as HTMLElement;
const closeConfirmBody = document.getElementById("close-confirm-body") as HTMLElement;
const closeConfirmDontAskRow = document.getElementById("close-confirm-dont-ask-row") as HTMLElement;
const closeConfirmDontAsk = document.getElementById("close-confirm-dont-ask") as HTMLInputElement;
const closeConfirmCancelBtn = document.getElementById("btn-close-confirm-cancel") as HTMLButtonElement;
const closeConfirmOkBtn = document.getElementById("btn-close-confirm-ok") as HTMLButtonElement;
const prefConfirmCloseTabsBtn = document.getElementById("pref-confirm-close-tabs") as HTMLButtonElement;
const browserLayoutGrid = document.getElementById("browser-layout-grid") as HTMLElement;
const saveBrowserLayoutBtn = document.getElementById("btn-save-browser-layout") as HTMLButtonElement;
const browserLayoutStatus = document.getElementById("browser-layout-status") as HTMLElement;
const browserLayoutStatusText = document.getElementById("browser-layout-status-text") as HTMLElement;
const retryBrowserLayoutBtn = document.getElementById("btn-retry-browser-layout") as HTMLButtonElement;
const closeWebappBtn = document.getElementById("btn-close-webapp") as HTMLButtonElement;
const cancelWebappBtn = document.getElementById("btn-cancel-webapp") as HTMLButtonElement;
const webappForm = document.getElementById("webapp-form") as HTMLFormElement;
const webappNameInput = document.getElementById("webapp-name-input") as HTMLInputElement;
const chkWebappStandalone = document.getElementById("chk-webapp-standalone") as HTMLInputElement;
const chkWebappDesktop = document.getElementById("chk-webapp-desktop") as HTMLInputElement;
const webappStatus = document.getElementById("webapp-status") as HTMLElement;
const confirmWebappBtn = document.getElementById("btn-confirm-webapp") as HTMLButtonElement;
const shellToastEl = document.getElementById("shell-toast") as HTMLElement;
const menuInspectBtn = document.getElementById("btn-menu-inspect") as HTMLButtonElement;
const menuInspectorLabel = document.getElementById("menu-inspector-label")!;
const menuSettingsBtn = document.getElementById("btn-menu-settings") as HTMLButtonElement;

const findBarEl = document.getElementById("find-bar") as HTMLElement;
const findInput = document.getElementById("find-input") as HTMLInputElement;
const findCountEl = document.getElementById("find-count") as HTMLElement;
const findPrevBtn = document.getElementById("btn-find-prev") as HTMLButtonElement;
const findNextBtn = document.getElementById("btn-find-next") as HTMLButtonElement;
const findCloseBtn = document.getElementById("btn-find-close") as HTMLButtonElement;

// Quick sites grid and sidebar controls

const legalPageStage = document.getElementById("legal-page-stage") as HTMLElement;
const legalDocPrivacy = document.getElementById("legal-doc-privacy") as HTMLElement;
const legalDocTerms = document.getElementById("legal-doc-terms") as HTMLElement;

const pdfViewerStage = document.getElementById("pdf-viewer-stage") as HTMLElement;
const pdfViewerFilename = document.getElementById("pdf-viewer-filename") as HTMLElement;
const pdfPrevPageBtn = document.getElementById("pdf-prev-page") as HTMLButtonElement;
const pdfNextPageBtn = document.getElementById("pdf-next-page") as HTMLButtonElement;
const pdfPageIndicator = document.getElementById("pdf-page-indicator") as HTMLElement;
const pdfZoomOutBtn = document.getElementById("pdf-zoom-out") as HTMLButtonElement;
const pdfZoomInBtn = document.getElementById("pdf-zoom-in") as HTMLButtonElement;
const pdfZoomLabel = document.getElementById("pdf-zoom-label") as HTMLElement;
const pdfSaveCopyBtn = document.getElementById("pdf-save-copy") as HTMLButtonElement;
const pdfOpenExternalBtn = document.getElementById("pdf-open-external") as HTMLButtonElement;
const pdfViewport = document.getElementById("pdf-viewport") as HTMLElement;
const pdfPagesContainer = document.getElementById("pdf-pages-container") as HTMLElement;
const pdfStatusBanner = document.getElementById("pdf-status-banner") as HTMLElement;

const tabEndedStage = document.getElementById("tab-ended-stage") as HTMLElement;
const tabEndedTitle = document.getElementById("tab-ended-title") as HTMLElement;
const tabEndedUrl = document.getElementById("tab-ended-url") as HTMLElement;
const reloadEndedTabBtn = document.getElementById("btn-reload-ended-tab") as HTMLButtonElement;

const sidebarDrawerEl = document.getElementById("nimble-sidebar-drawer") as HTMLElement;
const quickSitesGrid = document.getElementById("quick-sites-grid") as HTMLElement;
const newWorkspaceBtn = document.getElementById("btn-new-workspace") as HTMLButtonElement;
const newWorkspaceForm = document.getElementById("new-workspace-form") as HTMLFormElement;
const newWorkspaceInput = document.getElementById("new-workspace-input") as HTMLInputElement;
const newWorkspaceIconPreview = document.getElementById("new-workspace-icon-preview") as HTMLElement;
const workspaceListEl = document.getElementById("workspace-list") as HTMLElement;
const disposableModeBtn = document.getElementById("btn-disposable-mode") as HTMLButtonElement;
const workspaceDeleteConfirm = document.getElementById("workspace-delete-confirm") as HTMLElement;
const workspaceDeletePrompt = document.getElementById("workspace-delete-prompt") as HTMLElement;
const workspaceMoveWrap = document.getElementById("workspace-move-wrap") as HTMLElement;
const workspaceMoveSelect = document.getElementById("workspace-move-select") as HTMLSelectElement;
const cancelDeleteWsBtn = document.getElementById("btn-cancel-delete-ws") as HTMLButtonElement;
const confirmDeleteWsBtn = document.getElementById("btn-confirm-delete-ws") as HTMLButtonElement;
const popupPanelEl = document.getElementById("popup-panel") as HTMLElement;
const viewShields = document.getElementById("view-shields") as HTMLElement;
const viewDownloads = document.getElementById("view-downloads") as HTMLElement;
const viewExtensions = document.getElementById("view-extensions") as HTMLElement;
const viewMenu = document.getElementById("view-menu") as HTMLElement;
const shieldsBtn = document.getElementById("btn-shields") as HTMLButtonElement;
const shieldsBadge = document.getElementById("shields-badge") as HTMLElement;
const shieldsHostLabel = document.getElementById("shields-host-label") as HTMLElement;
const shieldsSiteToggle = document.getElementById("shields-site-toggle") as HTMLButtonElement;
const shieldsBlockedCountEl = document.getElementById("shields-blocked-count") as HTMLElement;
const shieldsStatusLineEl = document.getElementById("shields-status-line") as HTMLElement;
const shieldsLifetimePill = document.getElementById("shields-lifetime-pill") as HTMLElement;
const shieldsControlsBody = document.getElementById("shields-controls-body") as HTMLElement;
const shieldsHttpsToggle = document.getElementById("shields-https-toggle") as HTMLButtonElement;
const shieldsScriptsToggle = document.getElementById("shields-scripts-toggle") as HTMLButtonElement;
const shieldsCookiesToggle = document.getElementById("shields-cookies-toggle") as HTMLButtonElement;
const shieldsBlockedDetails = document.getElementById("shields-blocked-details") as HTMLDetailsElement;
const shieldsBlockedSummary = document.getElementById("shields-blocked-summary") as HTMLElement;
const shieldsBlockedList = document.getElementById("shields-blocked-list") as HTMLUListElement;
const shieldsSettingsBtn = document.getElementById("btn-shields-settings") as HTMLButtonElement;
const prefShieldsHttpsBtn = document.getElementById("pref-shields-https") as HTMLButtonElement;
const prefShields3pCookiesBtn = document.getElementById("pref-shields-3p-cookies") as HTMLButtonElement;
const prefShieldsScriptsBtn = document.getElementById("pref-shields-scripts") as HTMLButtonElement;
const prefShieldsAutoUpdateBtn = document.getElementById("pref-shields-auto-update") as HTMLButtonElement;
const shieldsActiveRulesEl = document.getElementById("settings-shields-active-rules") as HTMLElement;
const shieldsLastUpdatedEl = document.getElementById("settings-shields-last-updated") as HTMLElement;
const updateFilterListsBtn = document.getElementById("btn-update-filter-lists") as HTMLButtonElement;
const filterListsErrorEl = document.getElementById("settings-filter-lists-error") as HTMLElement;
const filterListsContainerEl = document.getElementById("settings-filter-lists-container") as HTMLElement;
const settingsCustomFiltersForm = document.getElementById("settings-custom-filters-form") as HTMLFormElement;
const settingsCustomFiltersInput = document.getElementById("settings-custom-filters-input") as HTMLTextAreaElement;
const settingsCustomFiltersCount = document.getElementById("settings-custom-filters-count") as HTMLElement;
const settingsCustomFiltersError = document.getElementById("settings-custom-filters-error") as HTMLElement;
const customFiltersHelpBtn = document.getElementById("btn-custom-filters-help") as HTMLButtonElement;
const customFiltersGuide = document.getElementById("settings-custom-filters-guide") as HTMLElement;
const insertExampleFiltersBtn = document.getElementById("btn-insert-example-filters") as HTMLButtonElement;
const openPrivacyPolicyBtn = document.getElementById("btn-open-privacy-policy") as HTMLButtonElement;
const openLegalTermsBtn = document.getElementById("btn-open-legal-terms") as HTMLButtonElement;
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

type WorkspaceAction =
  | { kind: "create"; name: string }
  | { kind: "switch"; id: string | null }
  | { kind: "rename"; id: string; name: string }
  | { kind: "remove"; id: string; moveTabsTo: string | null };

const tabItems = new Map<number, HTMLElement>();

let latestSnapshot: ShellSnapshot | null = null;
let isEditingAddress = false;
let inlineInputError: string | null = null;
let addressCompositionStartValue: string | null = null;
let addressQueryGeneration = 0;
let currentAddressQuery: string | null = null;
let addressSuggestionItems: AddressSuggestion[] = [];
let activeAddressSuggestion = -1;
let addressTypedPrefix = "";
let addressAllowInlineAutocomplete = false;
let inlineAutocomplete: InlineAutocompleteMatch | null = null;
let lastRenderedPopupKind: ActiveOverlay | null = null;
let previousInputRegion = "";
let chromeInputUpdate = Promise.resolve();

const wallpaperControls = createWallpaperControls(reducedMotionQuery, async () => {
  if (latestSnapshot?.toolsVisible || latestSnapshot?.activeOverlay) {
    render(await invoke<ShellSnapshot>("dismiss_tools_outside"));
  }
}, render, syncChromeInput);
const qrDialog = createQrDialog(render);
const privacyControls = createPrivacyControls({
  state: () => latestSnapshot,
  render,
  isEditingAddress: () => isEditingAddress,
  syncInput: syncChromeInput,
  alignBackdrop,
  restoreContentFocus: () => { void invoke("focus_content").catch(() => {}); },
  onDismissPopup: () => {
    void invoke<ShellSnapshot>("dismiss_active_overlay").then(render).catch(() => {});
  },
  onBeforeOpenModal: () => {
    if (tabSearch.isOpen()) tabSearch.close(false);
    if (latestSnapshot?.toolsVisible || latestSnapshot?.activeOverlay) {
      void invoke<ShellSnapshot>("dismiss_tools_outside").then(render).catch(() => {});
    }
  },
});
let shellToastTimer = 0;
function showShellToast(message: string): void {
  shellToastEl.textContent = message;
  shellToastEl.hidden = false;
  window.clearTimeout(shellToastTimer);
  shellToastTimer = window.setTimeout(() => {
    shellToastEl.hidden = true;
  }, 2400);
}

const extensionHost = createExtensionHost({
  getSnapshot: () => latestSnapshot,
  onSnapshot: render,
  syncInput: syncChromeInput,
  restoreContentFocus: () => {
    void invoke("focus_content").catch(() => {});
  },
  dismissToolbarOverlays: async () => {
    if (tabSearch.isOpen()) tabSearch.close(false);
    if (latestSnapshot?.activeOverlay || latestSnapshot?.toolsVisible) {
      try {
        render(await invoke<ShellSnapshot>("dismiss_tools_outside"));
      } catch {
        // ignore if already dismissed
      }
    }
  },
});

const powerControls = createPowerControls({
  state: () => latestSnapshot,
  render,
  patchPreferences,
  flashSettingsSaved,
  showToast: showShellToast,
  switchTab: (id) => runTabAction({ kind: "select", id }),
  syncInput: syncChromeInput,
  alignBackdrop,
  restoreContentFocus: () => { void invoke("focus_content").catch(() => {}); },
  onBeforeOpenModal: () => {
    if (tabSearch.isOpen()) tabSearch.close(false);
    if (latestSnapshot?.toolsVisible || latestSnapshot?.activeOverlay) {
      void invoke<ShellSnapshot>("dismiss_tools_outside").then(render).catch(() => {});
    }
  },
  onResetLayoutRestart: async () => {
    await commitBrowserLayoutRestart("nimble-floating", { resetAllPreferences: true });
  },
});

const appLifecycle = createAppLifecycle({
  state: () => latestSnapshot,
  platform: () => {
    const rawOs = document.documentElement.dataset.os;
    const os: PlatformInfo["os"] =
      rawOs === "macos" || rawOs === "windows" ? rawOs : "linux";
    return {
      os,
      arch: "",
      primaryModifier: os === "macos" ? "⌘" : "Ctrl",
      supportsDockedInspector: os === "linux",
      supportsNativeGlass: os === "macos",
    };
  },
  patchPreferences,
  showToast: showShellToast,
  syncInput: syncChromeInput,
  restoreContentFocus: () => {
    void invoke("focus_content").catch(() => {});
  },
  onBeforeOpenModal: () => {
    if (tabSearch.isOpen()) tabSearch.close(false);
    if (latestSnapshot?.toolsVisible || latestSnapshot?.activeOverlay) {
      void invoke<ShellSnapshot>("dismiss_tools_outside").then(render).catch(() => {});
    }
  },
  onDefaultBrowserChanged: () => {
    powerControls.onSettingsOpened();
  },
});
async function copyUrlAsQr(url: string): Promise<void> {
  try {
    await invoke<string>("copy_url_as_qr_to_clipboard", { url });
    showShellToast("QR image copied to clipboard — ready to paste");
  } catch (err) {
    showShellToast(String(err));
  }
}

const tabLayout = createTabLayout({
  state: () => latestSnapshot,
  tabButton: (id) => tabItems.get(id)?.querySelector<HTMLButtonElement>(".tab-select") ?? null,
  run: runTabAction,
  reload: async (tabId, bypassCache) => render(await invoke<ShellSnapshot>("reload_tab", { tabId, bypassCache })),
  copyTabQr: copyUrlAsQr,
  syncInput: syncChromeInput,
  focusAddress: focusAndSelectAddress,
  restoreContentFocus: () => { void invoke("focus_content").catch(() => {}); },
  anotherDialogOpen: () =>
    wallpaperControls.isOpen()
    || qrDialog.isOpen()
    || webappDialog.open
    || closeConfirmDialog.open
    || privacyControls.isDeleteDataOpen()
    || powerControls.isTaskManagerOpen()
    || powerControls.isTranslateOpen()
    || Boolean(latestSnapshot?.qrDialog),
});
const tabSearch = createTabSearch({
  state: () => latestSnapshot,
  run: runTabAction,
  copyTabQr: copyUrlAsQr,
  openTabMenu: (id, x, y) => tabLayout.openMenu(id, x, y),
  syncInput: syncChromeInput,
  restoreContentFocus: () => { void invoke("focus_content").catch(() => {}); },
  beforeOpen: () => {
    if (latestSnapshot?.toolsVisible || latestSnapshot?.activeOverlay) {
      void invoke<ShellSnapshot>("dismiss_tools_outside").then(render).catch(() => {});
    }
  },
});
const inspectorControls = createInspectorControls({
  run: async (action) => {
    if ((action.kind === "toggle" && latestSnapshot?.activeOverlay === "menu") ||
      (action.kind === "toggle-responsive" && latestSnapshot?.toolsVisible && !latestSnapshot.inspector?.responsive)) {
      render(await invoke<ShellSnapshot>("dismiss_tools_outside"));
    }
    render(await invoke<ShellSnapshot>("inspector_action", { action }));
  },
  focusPage: () => { void invoke("focus_content").catch(() => {}); },
});

const tabHoverPreview = createTabHoverPreview({
  state: () => latestSnapshot,
  canShow: () => Boolean(latestSnapshot && !latestSnapshot.fullscreen && !latestSnapshot.appMode
    && !isTabDragging && !pendingTabSelection && addressSuggestions.hidden
    && !latestSnapshot.activeOverlay && !latestSnapshot.permissionPrompt
    && !latestSnapshot.savePasswordPrompt && !latestSnapshot.findInPage.visible
    && !tabLayout.surface() && !tabSearch.isOpen() && !extensionHost.isOpen()
    && !appLifecycle.isDefaultBrowserCardOpen() && !document.querySelector("dialog[open]")),
  onStateChange: syncChromeInput,
});

// Tab drag & animation state
let isTabDragging = false;
let hasRenderedTabs = false;
let suppressClickTabId: number | null = null;
let pointerSelectedTabId: number | null = null;
let pendingTabSelection: { id: number } | null = null;

// Sidebar workspace inline editing state
let isCreatingWorkspace = false;
let renamingWorkspaceId: string | null = null;
let pendingDeleteWorkspaceId: string | null = null;
let workspaceStatusTimer: number | undefined;

// Download details popover & history search state
let inspectedDownloadId: number | null = null;
let downloadsSearchQuery = "";
let historySearchQuery = "";
let settingsSavedTimer: number | undefined;

// Built-in PDF document viewer state
interface PdfTextWord {
  xMin: number;
  yMin: number;
  xMax: number;
  yMax: number;
  text: string;
}

interface PdfTextLine {
  words: PdfTextWord[];
}

interface PdfPageTextLayer {
  pageWidth: number;
  pageHeight: number;
  lines: PdfTextLine[];
}

interface PdfPageSlot {
  page: number;
  frame: HTMLDivElement;
  img: HTMLImageElement | null;
  textLayer: HTMLDivElement | null;
  textLoaded: boolean;
  baseWidth: number;
  baseHeight: number;
  renderedDpi: number;
  objectUrl: string | null;
  hasCustomSize: boolean;
}

interface PdfCachedDom {
  root: HTMLDivElement;
  slots: PdfPageSlot[];
  defaultBaseWidth: number;
  defaultBaseHeight: number;
  fallbackCount?: number;
}

interface PdfPinchSession {
  startZoom: number;
  anchor: PdfZoomAnchor | null;
  fallbackPage: number;
}

type NativePdfZoomEvent =
  | {
      kind: "pinch";
      phase: "begin" | "update" | "end" | "cancel";
      scale: number;
      x: number;
      y: number;
    }
  | {
      kind: "wheel";
      deltaY: number;
      x: number;
      y: number;
    }
  | {
      kind: "step";
      action: ZoomAction;
      x?: number;
      y?: number;
    };

const pdfSessionStore = new PdfSessionStore();
const pdfRenderCache = new PdfRenderCache<PdfCachedDom>(MAX_CACHED_PDF_DOCS);
let pdfZoomPercent: number = DEFAULT_PDF_ZOOM;
let pdfCurrentPage = 1;
let activePdfTabId: number | null = null;
let activePdfPath: string | null = null;
let activePdfPageCount = 1;
let pdfSearch: ReturnType<typeof createPdfSearch> | null = null;

function revealPdfHit(page: number, mark: HTMLElement): void {
  if (latestSnapshot?.activePage.kind !== "pdf-viewer") return;
  cancelPdfScrollRestore();
  pdfCurrentPage = page;
  updatePdfToolbar(activePdfPageCount);
  guardPdfProgrammaticScroll();
  mark.scrollIntoView({ block: "center", inline: "nearest" });
  const { path, filename } = latestSnapshot.activePage;
  void renderPdfDocument(latestSnapshot.activeTab, path, filename, activePdfPageCount, true);
}

function syncPdfSearch(): void {
  if (!pdfSearch || !latestSnapshot || !mountedPdfEntry) return;
  const status = pdfSearch.sync(latestSnapshot.findInPage, mountedPdfEntry.container.slots);
  if (status) {
    findCountEl.textContent = status;
    findCountEl.classList.toggle("is-empty", status !== "Searching…");
  }
}
let mountedPdfEntry: PdfRenderCacheEntry<PdfCachedDom> | null = null;
let renderingPdfFocus = 0;
let renderingPdfEntry: PdfRenderCacheEntry<PdfCachedDom> | null = null;
let pdfRenderSeq = 0;
let pdfZoomRerenderTimer: number | undefined;
let pdfZoomRafId: number | undefined;
let pdfPendingZoomFrame: {
  nextZoom: number;
  clientX?: number;
  clientY?: number;
  lockedAnchor?: PdfZoomAnchor | null;
  fallbackPage?: number;
  isPinching?: boolean;
} | null = null;
let pdfWheelZoomSession: {
  anchor: PdfZoomAnchor | null;
  fallbackPage: number;
  lastEventMs: number;
} | null = null;
let pdfScrollRafId: number | undefined;
let pdfScrollRerenderTimer: number | undefined;
let pdfActivePinch: PdfPinchSession | null = null;
let pdfTouchPinchStartDist: number | null = null;

interface PendingPdfRestore {
  tabId: number;
  path: string;
  zoomPercent: number;
  mode: "exact-scroll" | "page-anchor";
  page: number;
  scrollTop: number;
  scrollLeft: number;
  pageOffsetRatio: number;
}

let pdfPendingRestore: PendingPdfRestore | null = null;
let pdfRestoringScroll = false;
let pdfScrollRestoreToken = 0;
let pdfProgrammaticScrolling = false;
let pdfScrollGuardToken = 0;

function isInternalPage(page: ShellPage): boolean {
  return page.kind !== "web";
}

function addressDisplayFor(state: ShellSnapshot, mode: "display" | "edit" = "display"): string {
  switch (state.activePage.kind) {
    case "new-tab":
      return "";
    case "downloads":
      return "nimble://downloads";
    case "history":
      return "nimble://history";
    case "settings":
      return "nimble://settings";
    case "privacy-policy":
      return "nimble://privacy-policy";
    case "legal-terms":
      return "nimble://legal-terms";
    case "pdf-viewer":
      return formatPdfFileUrl(state.activePage.path) || state.activePage.filename;
    case "web": {
      const identity = resolveAuthoritativeWebIdentity(state);
      const formatted = formatTrustedAddressDisplay(identity.rawUrl);
      return mode === "edit" ? formatted.editText : formatted.displayText;
    }
  }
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

function syncChromeBelowDataset(): void {
  const state = latestSnapshot;
  if (!state) return;
  const effectiveBrowserLayout = normalizeBrowserLayout(
    state.browserLayout ?? state.preferences.browserLayout,
  );
  const isDockedChrome = isDockedBrowserLayout(effectiveBrowserLayout, Boolean(state.appMode));
  const isFullscreen = Boolean(state.fullscreen);
  const nextInternal = isInternalPage(state.activePage);
  const activeTabInfo = state.tabs.find((t) => t.id === state.activeTab);
  const hasVisibleSplit = Boolean(
    state.splitView &&
    (state.splitView.left === state.activeTab || state.splitView.right === state.activeTab),
  );
  const hasBlockingChromeOverlay =
    state.sidebarOpen ||
    Boolean(state.activePopup) ||
    Boolean(state.activeOverlay) ||
    Boolean(state.qrDialog) ||
    Boolean(state.permissionPrompt) ||
    Boolean(state.savePasswordPrompt) ||
    Boolean(state.closeWindowPrompt) ||
    state.findInPage.visible ||
    !addressSuggestions.hidden ||
    Boolean(tabLayout.surface()) ||
    tabHoverPreview.isOpen() ||
    tabSearch.isOpen() ||
    extensionHost.isOpen() ||
    appLifecycle.isDefaultBrowserCardOpen();
  const chromeSitsBelowContent =
    document.documentElement.dataset.os !== "linux" &&
    ((!nextInternal && !activeTabInfo?.isUnloaded) || hasVisibleSplit) &&
    !hasBlockingChromeOverlay &&
    (isDockedChrome && !isFullscreen ? true : !state.toolsVisible);
  setDatasetIfChanged(document.body, "chromeBelow", String(chromeSitsBelowContent));
}

function syncChromeInput(force = false): void {
  if (!latestSnapshot) return;
  tabHoverPreview.update();
  syncChromeBelowDataset();
  const rects: LogicalRect[] = [];
  const suggestionsOpen = !addressSuggestions.hidden;
  setDatasetIfChanged(document.body, "suggestionsOpen", String(suggestionsOpen));
  const dockedNow =
    isDockedBrowserLayout(latestSnapshot.browserLayout, Boolean(latestSnapshot.appMode)) &&
    !latestSnapshot.fullscreen;
  if (!isInternalPage(latestSnapshot.activePage)) {
    if (!topRowEl.hidden && (dockedNow || toolsController.isOpen())) {
      if (!dockedNow) {
        const bar = layoutRectOf(topRowEl);
        if (bar) rects.push(bar);
      }
      const suggestions = layoutRectOf(addressSuggestions);
      if (suggestions) rects.push(suggestions);
    }
    if (!sidebarDrawerEl.hidden && sidebarController.isOpen()) {
      const sidebar = layoutRectOf(sidebarDrawerEl);
      if (sidebar) rects.push(sidebar);
    }
    if (!popupPanelEl.hidden && popupController.isOpen()) {
      const popup = layoutRectOf(popupPanelEl);
      if (popup) rects.push(popup);
    }
    for (const popover of [
      downloadDetailsPopup,
      findBarEl,
      privacyControls.permissionPromptEl,
      powerControls.savePwPromptEl,
      extensionHost.noticeEl,
      appLifecycle.defaultBrowserCardEl,
      ...(fullscreenExitHint ? [fullscreenExitHint] : []),
    ]) {
      if (popover.hidden) continue;
      // Prefer untransformed layout bounds so pop-in scale/translate animations
      // (e.g. #permission-prompt) register their full resting hit-test area immediately.
      const rect = layoutRectOf(popover);
      if (rect) {
        rects.push(rect);
      } else {
        const { left: x, top: y, width, height } = popover.getBoundingClientRect();
        if (width > 0 && height > 0) rects.push({ x, y, width, height });
      }
    }
  }
  const vertical = latestSnapshot.preferences.verticalTabs;
  const strip = tabStrip.getBoundingClientRect();
  const tabDropSlots = latestSnapshot.tabs.flatMap(({ id }, index) => {
    const box = tabItems.get(id)?.getBoundingClientRect();
    if (!box) return [];
    const start = vertical ? box.top : box.left;
    const end = vertical ? box.bottom : box.right;
    const visibleStart = vertical ? strip.top : strip.left;
    const visibleEnd = vertical ? strip.bottom : strip.right;
    const low = Math.max(start, visibleStart);
    const high = Math.min(end, visibleEnd);
    return low < high ? [{ index, midpoint: Math.round((low + high) / 2) }] : [];
  });
  const region = {
    rects,
    suggestionsOpen,
    hoverPreviewOpen: tabHoverPreview.isOpen(),
    hoverPreviewTracking: tabHoverPreview.tracking(),
    tabUi: closeConfirmDialog.open
      ? "close-confirm"
      : appLifecycle.isSetupGuideOpen()
        ? "setup-guide"
        : appLifecycle.isUninstallModalOpen()
          ? "uninstall-modal"
          : extensionHost.isOpen()
            ? "extension"
            : powerControls.isTaskManagerOpen()
              ? "task-manager"
              : powerControls.isTranslateOpen()
                ? "translate"
                : powerControls.isPasswordModalOpen()
                  ? "password-modal"
                  : privacyControls.isDeleteDataOpen() || webappDialog.open
                    ? "delete-data"
                    : wallpaperControls.isOpen()
                      ? "wallpaper"
                      : tabSearch.isOpen()
                        ? "search"
                        : tabLayout.surface() ??
                          (appLifecycle.isDefaultBrowserCardOpen() ? "default-browser-prompt" : null),
    tabDropSlots,
  };
  const key = JSON.stringify(region);
  if (!force && key === previousInputRegion) return;
  previousInputRegion = key;
  // Keep native Escape handling in sync when the list opens and closes rapidly.
  chromeInputUpdate = chromeInputUpdate
    .then(() => invoke<void>("set_chrome_input_region", region))
    .catch(() => {
      if (previousInputRegion === key) previousInputRegion = "";
    });
}

const toolsController = new DrawerController({
  prefersReducedMotion: () => reducedMotionQuery.matches,
  closeDurationMs: 140,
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
    if ((phase === "opening" || (phase === "open" && reducedMotion)) && popupPanelEl.dataset.kind === "menu") {
      quickSettingsMenu.querySelector(".menu-scroll")?.scrollTo(0, 0);
    }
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

async function runTabAction(action: TabAction): Promise<void> {
  tabHoverPreview.close();
  if (action.kind !== "select") {
    render(await invoke<ShellSnapshot>("tab_action", { action }));
    return;
  }

  if (!pendingTabSelection && latestSnapshot?.activeTab === action.id) {
    return;
  }

  const previousId = pendingTabSelection?.id ?? latestSnapshot?.activeTab;
  pendingTabSelection = action;
  try {
    // Only touch the two changed tabs on pointerdown. Leave the content swap to the compositor.
    for (const id of [previousId, action.id]) {
      const item = id === undefined ? undefined : tabItems.get(id);
      if (!item) continue;
      const active = id === action.id;
      item.classList.toggle("is-active", active);
      tabItemRefs.get(item)?.select.setAttribute("aria-current", active ? "page" : "false");
    }
    const state = await invoke<ShellSnapshot>("tab_action", { action });
    if (pendingTabSelection === action) pendingTabSelection = null;
    render(state);
  } catch (error) {
    if (pendingTabSelection === action) {
      pendingTabSelection = null;
      if (latestSnapshot) renderTabs(latestSnapshot);
    }
    throw error;
  }
}

async function runWorkspaceAction(action: WorkspaceAction): Promise<void> {
  const previous = latestSnapshot;
  const next = await invoke<ShellSnapshot>("workspace_action", { action });
  render(next);

  if (!previous || next.activeWorkspaceId !== latestSnapshot?.activeWorkspaceId) return;
  const changedWorkspace = next.activeWorkspaceId !== previous.activeWorkspaceId;
  const restoredSession = action.kind === "switch" && next.activeTab !== previous.activeTab;
  if (!changedWorkspace && !restoredSession) return;

  const workspace = next.workspaces.find((item) => item.id === next.activeWorkspaceId);
  workspaceStatusMessage.textContent = workspace
    ? `Workspace loaded · ${workspace.name}`
    : "Disposable mode active";
  workspaceStatus.classList.add("is-visible");
  window.clearTimeout(workspaceStatusTimer);
  workspaceStatusTimer = window.setTimeout(() => {
    workspaceStatus.classList.remove("is-visible");
  }, 2600);
}

function setTabIcon(iconEl: SVGSVGElement, pageKind: TabPageKind): void {
  if (iconEl.dataset.pageKind === pageKind) return;
  iconEl.dataset.pageKind = pageKind;
  if (pageKind === "downloads") {
    iconEl.innerHTML =
      '<path d="M12 2.8c.7 0 1.25.55 1.25 1.25v6.6l1.9-1.9a1.25 1.25 0 0 1 1.76 1.77l-4.03 4.03a1.25 1.25 0 0 1-1.76 0L7.1 10.52a1.25 1.25 0 1 1 1.76-1.77l1.9 1.9v-6.6c0-.7.55-1.25 1.24-1.25Z"/><path d="M4.5 13H7l2.7 2.8a3.2 3.2 0 0 0 4.6 0L17 13h2.5a2.5 2.5 0 0 1 2.5 2.5v2.8a2.5 2.5 0 0 1-2.5 2.5h-15A2.5 2.5 0 0 1 2 18.3v-2.8A2.5 2.5 0 0 1 4.5 13Z"/>';
  } else if (pageKind === "history") {
    iconEl.innerHTML =
      '<path fill-rule="evenodd" d="M12 2.5a9.5 9.5 0 1 0 9.5 9.5A9.51 9.51 0 0 0 12 2.5Zm.05 4.2a1.3 1.3 0 0 1 1.3 1.3v3.52l2.46 1.48a1.3 1.3 0 1 1-1.34 2.23l-3.1-1.86a1.3 1.3 0 0 1-.62-1.11V8a1.3 1.3 0 0 1 1.3-1.3Z" clip-rule="evenodd"/>';
  } else if (pageKind === "settings" || pageKind === "new-tab") {
    iconEl.replaceChildren();
  } else if (pageKind === "privacy-policy" || pageKind === "legal-terms") {
    iconEl.innerHTML =
      '<path fill-rule="evenodd" d="M12 2.4 4.5 5.4v5.8c0 4.9 3.2 9.2 7.5 10.4 4.3-1.2 7.5-5.5 7.5-10.4V5.4L12 2.4Zm-1.2 12.1-2.8-2.8 1.5-1.5 1.3 1.3 3.7-3.7 1.5 1.5-5.2 5.2Z" clip-rule="evenodd"/>';
  } else if (pageKind === "pdf-viewer") {
    iconEl.innerHTML =
      '<path fill-rule="evenodd" d="M6.2 2.5h6.8l5.8 5.8v11.2a2 2 0 0 1-2 2H6.2a2 2 0 0 1-2-2v-15a2 2 0 0 1 2-2Zm6.3 2.3v4h4l-4-4Z"/>';
  } else {
    iconEl.innerHTML =
      '<path fill-rule="evenodd" d="M5.2 4h13.6A3.2 3.2 0 0 1 22 7.2v9.6a3.2 3.2 0 0 1-3.2 3.2H5.2A3.2 3.2 0 0 1 2 16.8V7.2A3.2 3.2 0 0 1 5.2 4Zm0 5.6v7.2c0 .44.36.8.8.8h12c.44 0 .8-.36.8-.8V9.6H5.2Z"/>';
  }
}

function applyTabFaviconOrFallback(
  spinnerEl: HTMLElement | null,
  faviconEl: HTMLImageElement,
  iconEl: SVGSVGElement,
  tab: BrowserTab,
  loading: boolean,
): void {
  setTabIcon(iconEl, tab.pageKind);
  if (loading) {
    if (spinnerEl) spinnerEl.hidden = false;
    faviconEl.hidden = true;
    iconEl.toggleAttribute("hidden", true);
    return;
  }
  if (spinnerEl) spinnerEl.hidden = true;
  if (tab.pageKind === "web" && tab.faviconDataUrl) {
    if (faviconEl.src !== tab.faviconDataUrl) {
      faviconEl.src = tab.faviconDataUrl;
    }
    faviconEl.hidden = false;
    iconEl.toggleAttribute("hidden", true);
  } else {
    faviconEl.hidden = true;
    iconEl.toggleAttribute("hidden", false);
  }
}

function applyTabCustomWidth(item: HTMLElement, tabId: number, pinned: boolean): void {
  if (pinned) {
    tabWidthStore.clearTab(tabId);
    item.classList.remove("has-custom-width");
    item.style.removeProperty("--tab-custom-width");
    return;
  }
  const width = tabWidthStore.get(tabId);
  if (width !== null) {
    item.classList.add("has-custom-width");
    item.style.setProperty("--tab-custom-width", `${width}px`);
  } else {
    item.classList.remove("has-custom-width");
    item.style.removeProperty("--tab-custom-width");
  }
}

function attachTabResizeHandlers(item: HTMLElement, tabId: number): void {
  const handles = item.querySelectorAll<HTMLElement>(".tab-resize-handle");
  for (const handle of handles) {
    const edge: TabResizeEdge = handle.dataset.resizeEdge === "start" ? "start" : "end";
    handle.addEventListener("pointerdown", (startEvent: PointerEvent) => {
      if (startEvent.button !== 0) return;
      if (!latestSnapshot || latestSnapshot.preferences.verticalTabs) return;
      const tab = latestSnapshot.tabs.find((t) => t.id === tabId);
      if (!tab || tab.pinned) return;

      startEvent.preventDefault();
      startEvent.stopPropagation();
      tabHoverPreview.close();

      const pointerId = startEvent.pointerId;
      const startX = startEvent.clientX;
      const startWidth = Math.round(item.getBoundingClientRect().width);
      const previousWidth = tabWidthStore.get(tabId);
      let currentWidth = startWidth;
      let moved = false;

      isTabResizing = true;
      item.classList.add("is-resizing");
      handle.classList.add("is-active-edge");
      document.body.classList.add("is-resizing-tab");
      try {
        handle.setPointerCapture(pointerId);
      } catch {
        // Synthetic pointer events may not support capture.
      }

      const onPointerMove = (moveEvent: PointerEvent) => {
        if (moveEvent.pointerId !== pointerId) return;
        const dx = moveEvent.clientX - startX;
        if (!moved && Math.abs(dx) < 2) return;
        moved = true;
        currentWidth = computeResizedTabWidth(startWidth, dx, edge);
        item.classList.add("has-custom-width");
        item.style.setProperty("--tab-custom-width", `${currentWidth}px`);
      };

      const finishResize = (commit: boolean) => {
        window.removeEventListener("pointermove", onPointerMove);
        window.removeEventListener("pointerup", onPointerUp);
        window.removeEventListener("pointercancel", onPointerCancel);
        try {
          if (handle.hasPointerCapture(pointerId)) {
            handle.releasePointerCapture(pointerId);
          }
        } catch {
          // Ignore release failures.
        }
        isTabResizing = false;
        item.classList.remove("is-resizing");
        handle.classList.remove("is-active-edge");
        document.body.classList.remove("is-resizing-tab");

        if (commit && moved && currentWidth !== startWidth) {
          const committed = tabWidthStore.commitResize(tabId, previousWidth, currentWidth);
          item.classList.add("has-custom-width");
          item.style.setProperty("--tab-custom-width", `${committed}px`);
          suppressClickTabId = tabId;
          window.setTimeout(() => {
            if (suppressClickTabId === tabId) suppressClickTabId = null;
          }, 80);
        } else {
          applyTabCustomWidth(item, tabId, false);
        }
      };

      const onPointerUp = (upEvent: PointerEvent) => {
        if (upEvent.pointerId !== pointerId) return;
        finishResize(true);
      };

      const onPointerCancel = (cancelEvent: PointerEvent) => {
        if (cancelEvent.pointerId !== pointerId) return;
        finishResize(false);
      };

      window.addEventListener("pointermove", onPointerMove);
      window.addEventListener("pointerup", onPointerUp);
      window.addEventListener("pointercancel", onPointerCancel);
    });
  }
}

function attachTabDragHandler(item: HTMLElement, tabId: number): void {
  item.addEventListener("pointerdown", (startEvent: PointerEvent) => {
    if (startEvent.button !== 0) return;
    if ((startEvent.target as HTMLElement | null)?.closest(".tab-close, .tab-resize-handle")) return;
    if (isTabResizing) return;
    if (!latestSnapshot) return;
    tabWidthStore.clearUndo();

    // Activate immediately on pointerdown (like Brave/Chrome) instead of waiting for mouseup/click.
    const currentDisplayed = pendingTabSelection?.id ?? latestSnapshot.activeTab;
    if (tabId !== currentDisplayed) {
      pointerSelectedTabId = tabId;
      void runTabAction({ kind: "select", id: tabId });
    } else {
      pointerSelectedTabId = null;
    }

    const initialTabs = latestSnapshot.tabs;
    const vertical = latestSnapshot.preferences.verticalTabs;
    const axis = (x: number, y: number) => vertical ? y : x;
    const transform = (offset: number) => vertical
      ? `translate3d(0, ${offset}px, 0)`
      : `translate3d(${offset}px, 0, 0)`;
    const startIndex = initialTabs.findIndex((t) => t.id === tabId);
    if (startIndex < 0) return;

    const pointerId = startEvent.pointerId;
    const startX = startEvent.clientX;
    const startY = startEvent.clientY;
    let tabBarRect: DOMRect;
    let orderedNodes: { id: number; el: HTMLElement }[] = [];
    let slots: TabSlotRect[] = [];
    let draggedSlot: TabSlotRect | undefined;
    let slotStep = 202;
    let dragging = false;
    let handedOffToNative = false;
    let targetIndex = startIndex;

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
        entry.el.style.transform = shift === 0 ? "" : transform(shift);
      }
    };

    const onPointerMove = (moveEvent: PointerEvent) => {
      if (moveEvent.pointerId !== pointerId || handedOffToNative) return;
      const dx = moveEvent.clientX - startX;
      const dy = moveEvent.clientY - startY;

      if (!dragging) {
        if (Math.hypot(dx, dy) < 4) return;
        tabBarRect = tabBarEl.getBoundingClientRect();
        orderedNodes = initialTabs.flatMap(({ id }) => {
          const el = tabItems.get(id);
          return el ? [{ id, el }] : [];
        });
        slots = orderedNodes.map(({ id, el }) => {
          const rect = el.getBoundingClientRect();
          return { id, left: axis(rect.left, rect.top), width: axis(rect.width, rect.height) };
        });
        draggedSlot = slots.find(({ id }) => id === tabId);
        const tabGap = 6;
        slotStep = draggedSlot ? draggedSlot.width + tabGap : (vertical ? 44 : 202);
        void invoke("prepare_tab_drag", { id: tabId }).catch(() => {});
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

      // Generous Brave-like tear-out threshold so dragging inside the tab row stays fluid
      // and never accidentally snaps or auto-detaches on slight perpendicular pointer drift.
      const outsideVertical = vertical
        ? moveEvent.clientY > tabBarRect.bottom + 42 || moveEvent.clientY < tabBarRect.top - 36
        : moveEvent.clientY > tabBarRect.bottom + 48 || moveEvent.clientY < tabBarRect.top - 36;
      const outsideHorizontal = vertical
        ? moveEvent.clientX < -24 || moveEvent.clientX > tabBarRect.right + 48
        : moveEvent.clientX < -24 || moveEvent.clientX > window.innerWidth + 24;

      if (outsideVertical || outsideHorizontal) {
        // Hand off to native GTK3 cross-window drag with live miniature page preview ghost!
        handedOffToNative = true;
        const exitX = moveEvent.clientX;
        const exitY = moveEvent.clientY;
        const fallbackSide = computeDetachSide(exitX, window.innerWidth);
        const canDetach = (latestSnapshot?.tabs.length ?? 0) > 1;
        finishDrag(false);
        item.classList.add("is-native-dragging");
        void invoke<boolean>("begin_native_tab_drag", {
          id: tabId,
          clientX: exitX,
          clientY: exitY,
        })
          .then((started) => {
            if (!started) {
              item.classList.remove("is-native-dragging");
              if (canDetach) {
                void runTabAction({ kind: "detach", id: tabId, side: fallbackSide });
              }
            }
          })
          .catch(() => {
            item.classList.remove("is-native-dragging");
          });
        return;
      }

      item.classList.remove("is-detaching");
      tabDetachIndicator.hidden = true;
      const pinnedCount = initialTabs.filter((tab) => tab.pinned).length;
      const isPinned = initialTabs[startIndex].pinned;
      const groupStart = isPinned ? 0 : pinnedCount;
      const groupEnd = isPinned ? Math.max(0, pinnedCount - 1) : slots.length - 1;
      const firstBound = slots[groupStart]?.left ?? 0;
      const lastSlot = slots[groupEnd];
      const lastBound = lastSlot ? lastSlot.left + lastSlot.width : axis(window.innerWidth, window.innerHeight);
      const minDelta = draggedSlot ? firstBound - draggedSlot.left : -500;
      const maxDelta = draggedSlot ? lastBound - (draggedSlot.left + draggedSlot.width) : 500;
      const offset = Math.max(minDelta - 8, Math.min(maxDelta + 8, axis(dx, dy)));
      item.style.transform = transform(offset);

      // Auto-snap as soon as the dragged tab slides 50% into the neighbor to its left or right.
      const destination = draggedSlot
        ? computeTabReorderIndex(
            draggedSlot.left + offset,
            draggedSlot.left + draggedSlot.width + offset,
            startIndex,
            slots,
            tabId,
          )
        : computeTabDropIndex(axis(moveEvent.clientX, moveEvent.clientY), slots, tabId);
      const nextTarget = isPinned
        ? Math.min(pinnedCount - 1, destination)
        : Math.max(pinnedCount, destination);
      if (nextTarget !== targetIndex) {
        targetIndex = nextTarget;
        updateSiblingTransforms(targetIndex);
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

      // Measure live visual position before clearing transforms so the dropped tab can
      // smoothly glide into its settled slot instead of snapping abruptly.
      const beforeRect = commit && !reducedMotionQuery.matches ? item.getBoundingClientRect() : null;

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

      if (targetIndex !== startIndex) {
        const siblings = Array.from(tabStrip.querySelectorAll<HTMLElement>(".browser-tab")).filter(
          (child) => child !== item,
        );
        const anchor = siblings[targetIndex] ?? null;
        tabStrip.insertBefore(item, anchor);
        void runTabAction({ kind: "reorder", id: tabId, toIndex: targetIndex });
      }

      if (beforeRect) {
        const afterRect = item.getBoundingClientRect();
        const settleDx = beforeRect.left - afterRect.left;
        const settleDy = beforeRect.top - afterRect.top;
        if (Math.abs(settleDx) > 0.5 || Math.abs(settleDy) > 0.5) {
          item.animate(
            [
              { transform: `translate3d(${settleDx}px, ${settleDy}px, 0)` },
              { transform: "translate3d(0, 0, 0)" },
            ],
            { duration: 165, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
          );
        }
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

interface TabItemRefs {
  muted: HTMLElement | null;
  select: HTMLButtonElement;
  close: HTMLButtonElement;
  spinner: HTMLElement | null;
  sleepBadge: HTMLElement | null;
  favicon: HTMLImageElement;
  icon: SVGSVGElement;
  label: Element;
}

const tabItemRefs = new WeakMap<HTMLElement, TabItemRefs>();

function setDatasetIfChanged(el: HTMLElement, key: string, value: string): void {
  if (el.dataset[key] !== value) {
    el.dataset[key] = value;
  }
}

function setRootStyleVarIfChanged(name: string, value: string): void {
  const style = document.documentElement.style;
  if (style.getPropertyValue(name) !== value) {
    style.setProperty(name, value);
  }
}

function renderTabs(state: ShellSnapshot, animateChanges = false): void {
  const tabIds = new Set(state.tabs.map((tab) => tab.id));
  const pendingId = pendingTabSelection?.id;
  const displayedActiveTab = pendingId !== undefined && tabIds.has(pendingId) ? pendingId : state.activeTab;
  const shouldAnimate = animateChanges && hasRenderedTabs && !isTabDragging && !reducedMotionQuery.matches;
  const vertical = state.preferences.verticalTabs;

  // Only insertions and removals use FLIP below. Map iteration follows creation
  // order, so comparing it with reordered tabs forced layout on every update.
  const membershipChanged = state.tabs.length !== tabItems.size ||
    state.tabs.some((tab) => !tabItems.has(tab.id));
  const beforeRects = new Map<number, DOMRect>();
  if (shouldAnimate && membershipChanged) {
    for (const [id, node] of tabItems) {
      if (tabIds.has(id)) {
        beforeRects.set(id, node.getBoundingClientRect());
      }
    }
  }

  for (const [id, node] of tabItems) {
    if (!tabIds.has(id)) {
      node.remove();
      tabItems.delete(id);
    }
  }
  tabWidthStore.prune(tabIds);

  const newlyCreated: HTMLElement[] = [];
  let nextNode = tabDropMarker.nextElementSibling;
  for (const tab of state.tabs) {
    let item = tabItems.get(tab.id);
    if (!item) {
      item = tabTemplate.content.firstElementChild!.cloneNode(true) as HTMLElement;
      item.dataset.tabId = String(tab.id);
      const tabButton = item.querySelector<HTMLButtonElement>(".tab-select")!;
      const closeButton = item.querySelector<HTMLButtonElement>(".tab-close")!;
      tabItemRefs.set(item, {
        muted: item.querySelector<HTMLElement>(".tab-muted"),
        select: tabButton,
        close: closeButton,
        spinner: item.querySelector<HTMLElement>(".tab-spinner"),
        sleepBadge: item.querySelector<HTMLElement>(".tab-sleep-badge"),
        favicon: item.querySelector<HTMLImageElement>(".tab-favicon")!,
        icon: item.querySelector<SVGSVGElement>(".tab-icon")!,
        label: item.querySelector(".tab-title")!,
      });
      tabButton.addEventListener("click", () => {
        if (suppressClickTabId === tab.id) return;
        if (pointerSelectedTabId === tab.id) {
          pointerSelectedTabId = null;
          return;
        }
        const currentDisplayed = pendingTabSelection?.id ?? latestSnapshot?.activeTab;
        if (currentDisplayed === tab.id) return;
        void runTabAction({ kind: "select", id: tab.id });
      });
      closeButton.addEventListener("click", () => {
        void runTabAction({ kind: "close", id: tab.id });
      });
      tabButton.setAttribute("aria-haspopup", "menu");
      tabButton.setAttribute("aria-expanded", "false");
      item.addEventListener("contextmenu", (event) => {
        event.preventDefault();
        tabLayout.openMenu(tab.id, event.clientX, event.clientY);
      });
      item.addEventListener("keydown", (event) => {
        if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
        event.preventDefault();
        const rect = tabButton.getBoundingClientRect();
        tabLayout.openMenu(tab.id, rect.left, rect.bottom + 4);
      });
      item.addEventListener("pointerenter", (event) => {
        if (!isTabResizing) tabHoverPreview.enter(tab.id, event.currentTarget as HTMLElement, event);
      });
      item.addEventListener("pointerleave", () => tabHoverPreview.close());
      attachTabResizeHandlers(item, tab.id);
      attachTabDragHandler(item, tab.id);
      tabItems.set(tab.id, item);
      if (shouldAnimate) {
        newlyCreated.push(item);
      }
    }

    if (!isTabDragging) {
      if (item !== nextNode) tabStrip.insertBefore(item, nextNode);
      nextNode = item.nextElementSibling;
    } else if (item.parentElement !== tabStrip) {
      tabStrip.append(item);
    }

    const active = tab.id === displayedActiveTab;
    const loading = tab.pageKind === "web" && tab.isLoading;
    item.classList.toggle("is-active", active);
    item.classList.toggle("is-loading", loading);
    item.classList.toggle("is-unloaded", tab.isUnloaded);
    item.classList.toggle("is-pinned", tab.pinned);
    item.classList.toggle("is-split-member", state.splitView?.left === tab.id || state.splitView?.right === tab.id);
    if (!isTabResizing) {
      applyTabCustomWidth(item, tab.id, tab.pinned);
    }
    const refs = tabItemRefs.get(item)!;
    const hideMuted = !tab.muted && !tab.siteMuted;
    if (refs.muted && refs.muted.hidden !== hideMuted) {
      refs.muted.hidden = hideMuted;
    }
    const hideSleepBadge = !tab.isUnloaded || loading;
    if (refs.sleepBadge && refs.sleepBadge.hidden !== hideSleepBadge) {
      refs.sleepBadge.hidden = hideSleepBadge;
    }
    applyTabFaviconOrFallback(refs.spinner, refs.favicon, refs.icon, tab, loading);
    const nextAriaCurrent = active ? "page" : "false";
    if (refs.select.getAttribute("aria-current") !== nextAriaCurrent) {
      refs.select.setAttribute("aria-current", nextAriaCurrent);
    }
    const nextAriaLabel = [
      tab.title,
      tab.pinned && "Pinned",
      tab.isUnloaded && "Sleeping",
      (tab.muted || tab.siteMuted) && "Muted",
    ]
      .filter(Boolean)
      .join(", ");
    if (refs.select.getAttribute("aria-label") !== nextAriaLabel) {
      refs.select.setAttribute("aria-label", nextAriaLabel);
    }
    const nextSelectTitle = (state.preferences.tabHoverPreviews ?? true)
      ? ""
      : tab.isUnloaded ? `${tab.title}\n(Sleeping — click to wake)` : tab.title;
    if (refs.select.title !== nextSelectTitle) refs.select.title = nextSelectTitle;
    const nextCloseLabel = `Close ${tab.title}`;
    if (refs.close.getAttribute("aria-label") !== nextCloseLabel) {
      refs.close.setAttribute("aria-label", nextCloseLabel);
    }
    if (refs.close.title !== nextCloseLabel) refs.close.title = nextCloseLabel;
    if (refs.label.textContent !== tab.title) refs.label.textContent = tab.title;
  }

  const scrollTabIntoView = (tabEl: HTMLElement, smooth = false) => {
    if (!tabEl.isConnected) return;
    if (vertical) {
      tabEl.scrollIntoView({ block: "nearest", inline: "nearest", behavior: smooth ? "smooth" : "auto" });
      return;
    }
    const stripWidth = tabStrip.clientWidth;
    if (stripWidth <= 0) return;
    const tabLeft = tabEl.offsetLeft;
    const tabWidth = Math.max(tabEl.offsetWidth, 132);
    const tabRight = tabLeft + tabWidth;
    const viewLeft = tabStrip.scrollLeft;
    const viewRight = viewLeft + stripWidth;
    if (tabRight > viewRight) {
      tabStrip.scrollTo({
        left: Math.max(0, tabRight - stripWidth + 8),
        behavior: smooth ? "smooth" : "auto",
      });
    } else if (tabLeft < viewLeft) {
      tabStrip.scrollTo({
        left: Math.max(0, tabLeft - 8),
        behavior: smooth ? "smooth" : "auto",
      });
    }
  };

  const activeChanged =
    latestSnapshot?.activeTab !== state.activeTab ||
    latestSnapshot.preferences.verticalTabs !== state.preferences.verticalTabs ||
    latestSnapshot.preferences.collapsedVerticalTabs !== state.preferences.collapsedVerticalTabs;
  const activeTabEl = tabItems.get(state.activeTab) ?? null;
  const activeWasNewlyCreated = Boolean(activeTabEl && newlyCreated.includes(activeTabEl));

  if (shouldAnimate && membershipChanged) {
    for (const item of newlyCreated) {
      const targetRect = item.getBoundingClientRect();
      item.classList.add("is-entering");
      const keyframes = vertical
        ? [
            { height: "0px", flexBasis: "0px", opacity: 0, transform: "translate3d(0, -10px, 0)" },
            { height: `${Math.max(30, targetRect.height)}px`, flexBasis: `${Math.max(30, targetRect.height)}px`, opacity: 1, transform: "translate3d(0, 0, 0)" },
          ]
        : [
            { maxWidth: "0px", minWidth: "0px", flexBasis: "0px", opacity: 0, transform: "translate3d(-14px, 0, 0)" },
            { maxWidth: `${Math.max(39, targetRect.width)}px`, minWidth: `${Math.min(132, targetRect.width)}px`, flexBasis: `${Math.max(39, targetRect.width)}px`, opacity: 1, transform: "translate3d(0, 0, 0)" },
          ];
      const anim = item.animate(keyframes, {
        duration: 155,
        easing: "cubic-bezier(0.22, 1, 0.36, 1)",
      });
      const cleanup = () => {
        item.classList.remove("is-entering");
        if (item === tabItems.get(latestSnapshot?.activeTab ?? state.activeTab)) {
          scrollTabIntoView(item, false);
        }
      };
      anim.addEventListener("finish", cleanup, { once: true });
      anim.addEventListener("cancel", cleanup, { once: true });
    }

    for (const [id, before] of beforeRects) {
      const node = tabItems.get(id);
      if (!node) continue;
      const after = node.getBoundingClientRect();
      const dx = before.left - after.left;
      const dy = before.top - after.top;
      if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
        node.animate(
          [
            { transform: `translate3d(${dx}px, ${dy}px, 0)` },
            { transform: "translate3d(0, 0, 0)" },
          ],
          { duration: 145, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
        );
      }
    }
  }
  hasRenderedTabs = true;

  if (activeTabEl && (activeChanged || activeWasNewlyCreated)) {
    // Measure once after the DOM changes. Rapid switches can supersede this frame.
    requestAnimationFrame(() => {
      if ((pendingTabSelection?.id ?? latestSnapshot?.activeTab) === state.activeTab) {
        scrollTabIntoView(activeTabEl, false);
      }
    });
  }
}

function workspaceIconSvg(iconKind: string): string {
  switch (iconKind) {
    case "code":
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path d="M8.6 6.3a1.3 1.3 0 0 1 0 1.84L4.75 12l3.85 3.86a1.3 1.3 0 1 1-1.84 1.84l-4.78-4.78a1.3 1.3 0 0 1 0-1.84L6.76 6.3a1.3 1.3 0 0 1 1.84 0Zm6.8 0a1.3 1.3 0 0 1 1.84 0l4.78 4.78a1.3 1.3 0 0 1 0 1.84l-4.78 4.78a1.3 1.3 0 1 1-1.84-1.84L19.25 12l-3.85-3.86a1.3 1.3 0 0 1 0-1.84Zm-1.7-2.2a1.25 1.25 0 0 1 .93 1.5l-3.05 13.4a1.25 1.25 0 1 1-2.44-.56l3.05-13.4a1.25 1.25 0 0 1 1.51-.94Z" />
      </svg>`;
    case "academics":
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path d="M11.4 3.4a1.4 1.4 0 0 1 1.2 0l9.2 4.3a1.1 1.1 0 0 1 0 2l-9.2 4.3a1.4 1.4 0 0 1-1.2 0L2.2 9.7a1.1 1.1 0 0 1 0-2l9.2-4.3ZM5.5 12.6l5.9 2.75a1.5 1.5 0 0 0 1.2 0l5.9-2.75v4.1c0 1.8-2.9 3.3-6.5 3.3s-6.5-1.5-6.5-3.3v-4.1Zm15.3-1.4a1 1 0 0 1 1 1v4.6a1 1 0 1 1-2 0v-4.6a1 1 0 0 1 1-1Z" />
      </svg>`;
    case "work":
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path fill-rule="evenodd" d="M9.5 3.2A2.5 2.5 0 0 0 7 5.7V7H4.8A2.8 2.8 0 0 0 2 9.8v8.4A2.8 2.8 0 0 0 4.8 21h14.4a2.8 2.8 0 0 0 2.8-2.8V9.8A2.8 2.8 0 0 0 19.2 7H17V5.7a2.5 2.5 0 0 0-2.5-2.5h-5Zm0 2.3h5c.14 0 .2.08.2.2V7H9.3V5.7c0-.12.06-.2.2-.2Z" />
      </svg>`;
    case "reading":
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path d="M2 5.6C2 4.7 2.7 4 3.6 4h3.6c1.5 0 2.8.5 3.8 1.4V20c-1-.8-2.3-1.2-3.8-1.2H3.6c-.9 0-1.6-.7-1.6-1.6V5.6Zm20 0c0-.9-.7-1.6-1.6-1.6h-3.6c-1.5 0-2.8.5-3.8 1.4V20c1-.8 2.3-1.2 3.8-1.2h3.6c.9 0 1.6-.7 1.6-1.6V5.6Z" />
      </svg>`;
    case "design":
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path d="M16.2 3.2a2.6 2.6 0 0 1 3.68 0l.92.92a2.6 2.6 0 0 1 0 3.68l-9.9 9.9a2.5 2.5 0 0 1-1.24.67l-4.5.9a1.1 1.1 0 0 1-1.3-1.3l.9-4.5a2.5 2.5 0 0 1 .67-1.24l9.9-9.9Z" />
      </svg>`;
    case "media":
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path d="M19.3 3.2a1.4 1.4 0 0 1 1.7 1.37v11.1a3.7 3.7 0 1 1-2.4-3.46V7.6l-7.6 1.7v7.87a3.7 3.7 0 1 1-2.4-3.46V6.6c0-.66.46-1.23 1.1-1.37l9.6-2.03Z" />
      </svg>`;
    case "gaming":
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path fill-rule="evenodd" d="M6.8 6h10.4a5.5 5.5 0 0 1 5.4 6.5l-.8 4.2a2.8 2.8 0 0 1-4.8 1.4l-2-2.1H9l-2 2.1a2.8 2.8 0 0 1-4.8-1.4l-.8-4.2A5.5 5.5 0 0 1 6.8 6Zm.7 3a1 1 0 0 0-1 1v1h-1a1 1 0 1 0 0 2h1v1a1 1 0 1 0 2 0v-1h1a1 1 0 1 0 0-2h-1v-1a1 1 0 0 0-1-1Zm8.2 1a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4Zm2.4 2.1a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4Z" />
      </svg>`;
    case "finance":
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path d="M4.2 14.5A1.8 1.8 0 0 1 6 12.7h1.6a1.8 1.8 0 0 1 1.8 1.8V20H4.2v-5.5Zm5.7-4.7a1.8 1.8 0 0 1 1.8-1.8h1.6a1.8 1.8 0 0 1 1.8 1.8V20H9.9V9.8Zm5.7-4a1.8 1.8 0 0 1 1.8-1.8H19a1.8 1.8 0 0 1 1.8 1.8V20h-5.2V5.8Z" />
      </svg>`;
    case "social":
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path d="M12 3a4.6 4.6 0 1 0 0 9.2A4.6 4.6 0 0 0 12 3Zm-7.6 16.4c0-3.2 3.4-5.4 7.6-5.4s7.6 2.2 7.6 5.4c0 .9-.7 1.6-1.6 1.6H6c-.9 0-1.6-.7-1.6-1.6Z" />
      </svg>`;
    default:
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <rect x="3" y="3" width="8" height="8" rx="2.4" />
        <rect x="13" y="3" width="8" height="8" rx="2.4" />
        <rect x="3" y="13" width="8" height="8" rx="2.4" />
        <rect x="13" y="13" width="8" height="8" rx="2.4" />
      </svg>`;
  }
}

function shortQuickSiteName(site: QuickSiteRecord): string {
  try {
    const parsed = new URL(site.url);
    const host = parsed.hostname.toLowerCase();
    if (host === "127.0.0.1" || host === "localhost" || host === "::1") {
      return parsed.port ? `:${parsed.port}` : "Localhost";
    }
    const labels = host.split(".").filter(Boolean);
    const secondLevelTlds = new Set(["co", "com", "org", "net", "edu", "gov", "ac"]);
    let brand = labels[0] || host;
    if (labels.length >= 3) {
      const first = labels[0];
      const secondLast = labels[labels.length - 2];
      const hasSecondLevelTld = secondLevelTlds.has(secondLast) && labels.length >= 4;
      const isGenericPrefix =
        first === "www" ||
        first === "m" ||
        first === "mobile" ||
        first === "web" ||
        first === "app" ||
        (first.length === 2 && /^[a-z]{2}$/.test(first));
      if (isGenericPrefix && (labels.length >= 4 || !secondLevelTlds.has(secondLast))) {
        brand = hasSecondLevelTld ? labels[labels.length - 3] : labels[1];
      }
    }
    return brand.charAt(0).toUpperCase() + brand.slice(1);
  } catch {
    return site.title.slice(0, 10);
  }
}

let lastQuickSitesKey = "";

function renderQuickSites(sites: QuickSiteRecord[]): void {
  const key = JSON.stringify(sites);
  if (key === lastQuickSitesKey) return;
  lastQuickSitesKey = key;

  const slots: HTMLElement[] = [];
  for (let i = 0; i < 6; i += 1) {
    const site = sites[i];
    const slot = document.createElement("div");
    slot.setAttribute("role", "listitem");

    if (!site) {
      slot.className = "quick-site-slot is-empty";
      slot.setAttribute("aria-hidden", "true");
      slots.push(slot);
      continue;
    }

    slot.className = "quick-site-slot";
    const link = document.createElement("a");
    link.href = site.url;
    link.className = "quick-site-btn";
    link.draggable = false;
    link.title = `${site.title}\n${site.url}`;
    link.setAttribute("aria-label", `Open ${site.title}`);
    link.addEventListener("click", (event) => {
      event.preventDefault();
      const background = event.ctrlKey || event.metaKey;
      void invoke<ShellSnapshot>("open_quick_site", { url: site.url, background }).then(render);
    });
    link.addEventListener("auxclick", (event) => {
      if (event.button !== 1) return;
      event.preventDefault();
      void invoke<ShellSnapshot>("open_quick_site", { url: site.url, background: true }).then(
        render,
      );
    });

    if (site.faviconDataUrl) {
      const img = document.createElement("img");
      img.className = "quick-site-favicon";
      img.src = site.faviconDataUrl;
      img.width = 38;
      img.height = 38;
      img.decoding = "async";
      img.draggable = false;
      img.alt = "";
      img.setAttribute("aria-hidden", "true");
      img.addEventListener("error", () => {
        const mono = document.createElement("span");
        mono.className = "quick-site-monogram";
        mono.setAttribute("aria-hidden", "true");
        mono.textContent = shortQuickSiteName(site).charAt(0).toUpperCase();
        img.replaceWith(mono);
      });
      link.append(img);
    } else {
      const mono = document.createElement("span");
      mono.className = "quick-site-monogram";
      mono.setAttribute("aria-hidden", "true");
      mono.textContent = shortQuickSiteName(site).charAt(0).toUpperCase();
      link.append(mono);
    }

    const removeBtn = document.createElement("button");
    removeBtn.type = "button";
    removeBtn.className = "quick-site-remove";
    removeBtn.setAttribute("aria-label", `Remove ${site.title} from Quick sites`);
    removeBtn.title = "Remove from Quick sites";
    removeBtn.innerHTML = `<svg width="9" height="9" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <path d="M6.34 4.93a1.4 1.4 0 0 0-1.98 1.98L9.45 12l-5.09 5.09a1.4 1.4 0 1 0 1.98 1.98L12 13.98l5.09 5.09a1.4 1.4 0 1 0 1.98-1.98L13.98 12l5.09-5.09a1.4 1.4 0 1 0-1.98-1.98L12 10.02 6.34 4.93Z" />
    </svg>`;
    removeBtn.addEventListener("click", (event) => {
      event.stopPropagation();
      void invoke<ShellSnapshot>("remove_quick_site", { origin: site.origin }).then(render);
    });

    slot.append(link, removeBtn);
    slots.push(slot);
  }
  quickSitesGrid.replaceChildren(...slots);
}

function setCreatingWorkspace(active: boolean): void {
  isCreatingWorkspace = active;
  newWorkspaceBtn.hidden = active;
  newWorkspaceForm.hidden = !active;
  if (active) {
    renamingWorkspaceId = null;
    pendingDeleteWorkspaceId = null;
    workspaceDeleteConfirm.hidden = true;
    newWorkspaceInput.value = "";
    newWorkspaceIconPreview.innerHTML = workspaceIconSvg("workspace");
    window.requestAnimationFrame(() => {
      newWorkspaceInput.focus();
    });
  } else {
    newWorkspaceInput.value = "";
  }
}

function openWorkspaceDeleteConfirm(wsId: string): void {
  if (!latestSnapshot) return;
  const target = latestSnapshot.workspaces.find((w) => w.id === wsId);
  if (!target) return;

  pendingDeleteWorkspaceId = wsId;
  setCreatingWorkspace(false);
  renamingWorkspaceId = null;
  workspaceDeletePrompt.textContent = `Remove "${target.name}"?`;

  const others = latestSnapshot.workspaces.filter((w) => w.id !== wsId);
  if (others.length > 0) {
    workspaceMoveWrap.hidden = false;
    workspaceMoveSelect.replaceChildren();
    for (const other of others) {
      const opt = document.createElement("option");
      opt.value = other.id;
      opt.textContent = other.name;
      workspaceMoveSelect.append(opt);
    }
    const discardOpt = document.createElement("option");
    discardOpt.value = "";
    discardOpt.textContent = "Don't move (close tabs)";
    workspaceMoveSelect.append(discardOpt);
  } else {
    workspaceMoveWrap.hidden = true;
  }

  workspaceDeleteConfirm.hidden = false;
  syncChromeInput();
}

function closeWorkspaceDeleteConfirm(): void {
  pendingDeleteWorkspaceId = null;
  workspaceDeleteConfirm.hidden = true;
  syncChromeInput();
}

function renderWorkspaces(state: ShellSnapshot): void {
  if (!state.sidebarOpen) {
    if (isCreatingWorkspace) setCreatingWorkspace(false);
    renamingWorkspaceId = null;
    if (pendingDeleteWorkspaceId !== null) closeWorkspaceDeleteConfirm();
  }

  const isDisposable = state.activeWorkspaceId === null;
  disposableModeBtn.classList.toggle("is-active", isDisposable);
  disposableModeBtn.setAttribute("aria-pressed", String(isDisposable));

  // Avoid clobbering active inline rename input while typing.
  if (
    renamingWorkspaceId &&
    state.workspaces.some((w) => w.id === renamingWorkspaceId) &&
    document.activeElement?.classList.contains("workspace-rename-input")
  ) {
    return;
  }

  const nodes: HTMLElement[] = state.workspaces.map((ws) => {
    const active = state.activeWorkspaceId === ws.id;
    const card = document.createElement("div");
    card.className = "workspace-card";
    card.classList.toggle("is-active", active);
    card.dataset.workspaceId = ws.id;
    card.setAttribute("role", "listitem");

    if (renamingWorkspaceId === ws.id) {
      const form = document.createElement("form");
      form.className = "workspace-rename-form";
      form.noValidate = true;

      const input = document.createElement("input");
      input.type = "text";
      input.className = "workspace-rename-input";
      input.maxLength = 48;
      input.value = ws.name;
      input.setAttribute("aria-label", `Rename ${ws.name}`);

      const liveIcon = document.createElement("span");
      liveIcon.className = "workspace-card-icon";
      liveIcon.innerHTML = workspaceIconSvg(inferWorkspaceIcon(ws.name));

      input.addEventListener("input", () => {
        liveIcon.innerHTML = workspaceIconSvg(inferWorkspaceIcon(input.value));
      });
      input.addEventListener("keydown", (event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          renamingWorkspaceId = null;
          if (latestSnapshot) renderWorkspaces(latestSnapshot);
        }
      });
      input.addEventListener("blur", () => {
        renamingWorkspaceId = null;
        if (latestSnapshot) renderWorkspaces(latestSnapshot);
      });
      form.addEventListener("submit", (event) => {
        event.preventDefault();
        const nextName = input.value.trim();
        renamingWorkspaceId = null;
        if (nextName && nextName !== ws.name) {
          void runWorkspaceAction({ kind: "rename", id: ws.id, name: nextName });
        } else if (latestSnapshot) {
          renderWorkspaces(latestSnapshot);
        }
      });

      form.append(input, liveIcon);
      card.append(form);
      window.requestAnimationFrame(() => {
        input.focus();
        input.select();
      });
      return card;
    }

    const selectBtn = document.createElement("button");
    selectBtn.type = "button";
    selectBtn.className = "workspace-card-btn";
    selectBtn.setAttribute("aria-pressed", String(active));
    selectBtn.title = `${ws.name} (${ws.tabCount} ${ws.tabCount === 1 ? "tab" : "tabs"})`;
    selectBtn.addEventListener("click", () => {
      closeWorkspaceDeleteConfirm();
      void runWorkspaceAction({ kind: "switch", id: ws.id });
    });

    const nameSpan = document.createElement("span");
    nameSpan.className = "workspace-card-name";
    nameSpan.textContent = ws.name;

    const right = document.createElement("span");
    right.className = "workspace-card-right";
    const iconSpan = document.createElement("span");
    iconSpan.className = "workspace-card-icon";
    iconSpan.innerHTML = workspaceIconSvg(ws.icon);
    right.append(iconSpan);

    selectBtn.append(nameSpan, right);

    const actions = document.createElement("div");
    actions.className = "workspace-card-actions";

    const renameBtn = document.createElement("button");
    renameBtn.type = "button";
    renameBtn.className = "workspace-card-action";
    renameBtn.setAttribute("aria-label", `Rename ${ws.name}`);
    renameBtn.title = `Rename ${ws.name}`;
    renameBtn.innerHTML = `<svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <path d="M16.29 3.29a2.4 2.4 0 0 1 3.39 0l1.03 1.03a2.4 2.4 0 0 1 0 3.39L9.88 18.54a2.4 2.4 0 0 1-1.08.62l-3.98 1.07a1.1 1.1 0 0 1-1.35-1.35l1.07-3.98a2.4 2.4 0 0 1 .62-1.08L16.29 3.29Z" />
    </svg>`;
    renameBtn.addEventListener("click", (event) => {
      event.stopPropagation();
      setCreatingWorkspace(false);
      closeWorkspaceDeleteConfirm();
      renamingWorkspaceId = ws.id;
      if (latestSnapshot) renderWorkspaces(latestSnapshot);
    });

    const deleteBtn = document.createElement("button");
    deleteBtn.type = "button";
    deleteBtn.className = "workspace-card-action";
    deleteBtn.setAttribute("aria-label", `Remove ${ws.name}`);
    deleteBtn.title = `Remove ${ws.name}`;
    deleteBtn.innerHTML = `<svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <path d="M6.34 4.93a1.4 1.4 0 0 0-1.98 1.98L9.45 12l-5.09 5.09a1.4 1.4 0 1 0 1.98 1.98L12 13.98l5.09 5.09a1.4 1.4 0 1 0 1.98-1.98L13.98 12l5.09-5.09a1.4 1.4 0 1 0-1.98-1.98L12 10.02 6.34 4.93Z" />
    </svg>`;
    deleteBtn.addEventListener("click", (event) => {
      event.stopPropagation();
      openWorkspaceDeleteConfirm(ws.id);
    });

    actions.append(renameBtn, deleteBtn);
    card.append(selectBtn, actions);
    return card;
  });

  workspaceListEl.replaceChildren(...nodes);
}

function createFileTypeIcon(kind: DownloadFileKind, deleted: boolean): HTMLElement {
  const wrap = document.createElement("span");
  wrap.className = "download-file-icon";
  wrap.setAttribute("aria-hidden", "true");

  if (deleted) {
    wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
      <path d="M7.2 2.5h6.2c.72 0 1.41.29 1.92.8l3.38 3.38c.51.51.8 1.2.8 1.92v10.1a2.8 2.8 0 0 1-2.8 2.8H7.2a2.8 2.8 0 0 1-2.8-2.8V5.3a2.8 2.8 0 0 1 2.8-2.8Z" fill="#52525b" />
      <path d="M14 2.7v3.6c0 .94.76 1.7 1.7 1.7h3.6" fill="#71717a" />
    </svg>`;
    return wrap;
  }

  switch (kind) {
    case "pdf":
      wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
        <path d="M5 3a2 2 0 0 1 2-2h7l5 5v15a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V3Z" fill="#e4e4e7" />
        <path d="M14 1v5h5" fill="#a1a1aa" />
        <rect x="7" y="11" width="10" height="5.5" rx="1.6" fill="#ef4444" />
        <rect x="8.8" y="13.1" width="6.4" height="1.4" rx="0.7" fill="#ffffff" />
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
        <rect x="3" y="4" width="18" height="16" rx="3.2" fill="url(#nimble-img-grad)" />
        <circle cx="9" cy="9.5" r="1.7" fill="#ffffff" />
        <path d="m5 17 4.2-4.2 3 3 2.6-2.6L19 17H5Z" fill="#ffffff" fill-opacity="0.92" />
      </svg>`;
      break;
    case "archive":
      wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
        <rect x="3.5" y="3.5" width="17" height="17" rx="3.5" fill="#eab308" />
        <rect x="10.4" y="6.2" width="3.2" height="2.4" rx="1" fill="#18181b" fill-opacity="0.7" />
        <rect x="10.4" y="10.8" width="3.2" height="2.4" rx="1" fill="#18181b" fill-opacity="0.7" />
        <rect x="10.4" y="15.4" width="3.2" height="2.4" rx="1" fill="#18181b" fill-opacity="0.7" />
      </svg>`;
      break;
    case "video":
    case "audio":
      wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
        <rect x="3" y="4" width="18" height="16" rx="3.5" fill="#38bdf8" />
        <path d="M10.4 8.7a1 1 0 0 1 1.52-.85l5.1 3.3a1 1 0 0 1 0 1.7l-5.1 3.3a1 1 0 0 1-1.52-.85V8.7Z" fill="#0f172a" fill-opacity="0.85" />
      </svg>`;
      break;
    default:
      wrap.innerHTML = `<svg width="20" height="20" viewBox="0 0 24 24" fill="none">
        <path d="M7.2 2.5h6.2c.72 0 1.41.29 1.92.8l3.38 3.38c.51.51.8 1.2.8 1.92v10.1a2.8 2.8 0 0 1-2.8 2.8H7.2a2.8 2.8 0 0 1-2.8-2.8V5.3a2.8 2.8 0 0 1 2.8-2.8Z" fill="#d4d4d8" />
        <path d="M14 2.7v3.6c0 .94.76 1.7 1.7 1.7h3.6" fill="#a1a1aa" />
        <rect x="8" y="11.4" width="8" height="1.8" rx="0.9" fill="#3f3f46" />
        <rect x="8" y="15.2" width="5.5" height="1.8" rx="0.9" fill="#3f3f46" />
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
    const item = latestSnapshot?.downloads.find((d) => d.id === id);
    let confirmDangerous = false;
    if (item?.isDangerous) {
      const reason = item.dangerReason || "This file type can run code on your computer.";
      const proceed = window.confirm(
        `Warning: "${item.filename}" may be dangerous.\n\n${reason}\n\nOnly open files from sources you trust. Open anyway?`,
      );
      if (!proceed) return;
      confirmDangerous = true;
    }
    const next = await invoke<ShellSnapshot>("open_download", { id, confirmDangerous });
    render(next);
  } catch (err) {
    logDiagnosticWarn("open_download failed", err);
  }
}

let lastRecentDownloadsKey = "";

function renderRecentDownloadsPopup(items: DownloadRecord[]): void {
  const recent = items.slice(0, 8);
  const key = JSON.stringify(recent);
  if (key === lastRecentDownloadsKey) return;
  lastRecentDownloadsKey = key;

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

const DOWNLOAD_HISTORY_RETENTION_MS = 7 * 24 * 60 * 60 * 1000;
let lastDownloadsPageKey = "";

function isWithinRecentDownloadWindow(item: DownloadRecord, nowMs: number): boolean {
  if (item.status === "in-progress") return true;
  const stamp = item.completedAtMs ?? item.startedAtMs;
  if (!stamp || stamp <= 0) return true;
  return nowMs - stamp <= DOWNLOAD_HISTORY_RETENTION_MS;
}

function renderDownloadsHistoryPage(items: DownloadRecord[]): void {
  const now = Date.now();
  const recentItems = items.filter((item) => isWithinRecentDownloadWindow(item, now));
  const key = `${downloadsSearchQuery}\0${JSON.stringify(recentItems)}`;
  if (key === lastDownloadsPageKey) return;
  lastDownloadsPageKey = key;

  const hasFinished = recentItems.some((item) => item.status !== "in-progress");
  clearAllDownloadsBtn.disabled = !hasFinished;

  const query = downloadsSearchQuery.trim().toLowerCase();
  const filtered = query
    ? recentItems.filter(
        (item) =>
          item.filename.toLowerCase().includes(query) ||
          item.url.toLowerCase().includes(query),
      )
    : recentItems;

  if (filtered.length === 0) {
    downloadsPageGroups.replaceChildren();
    downloadsPageEmpty.hidden = false;
    if (query) {
      downloadsPageEmptyTitle.textContent = "No matching downloads";
      downloadsPageEmptyCopy.textContent = `No downloads matched "${downloadsSearchQuery.trim()}".`;
    } else {
      downloadsPageEmptyTitle.textContent = "No downloads in the past 7 days";
      downloadsPageEmptyCopy.textContent =
        "Files you download are kept here for 7 days so you can reopen or locate them quickly.";
    }
    return;
  }

  downloadsPageEmpty.hidden = true;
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
            `<svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
              <path d="M14.7 4.3a4.9 4.9 0 0 1 6.93 6.93l-2.55 2.55a4.9 4.9 0 0 1-7.43-.57 1.35 1.35 0 0 1 2.13-1.66 2.2 2.2 0 0 0 3.39.32l2.55-2.55a2.2 2.2 0 1 0-3.11-3.11l-1.36 1.36a1.35 1.35 0 1 1-1.91-1.91l1.36-1.36Z" />
              <path d="M9.3 19.7a4.9 4.9 0 0 1-6.93-6.93l2.55-2.55a4.9 4.9 0 0 1 7.43.57 1.35 1.35 0 1 1-2.13 1.66 2.2 2.2 0 0 0-3.39-.32l-2.55 2.55a2.2 2.2 0 1 0 3.11 3.11l1.36-1.36a1.35 1.35 0 1 1 1.91 1.91l-1.36 1.36Z" />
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
              `<svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                <path d="M4.8 4.5h4.3c.72 0 1.4.34 1.84.91l1.06 1.39h7.2A2.8 2.8 0 0 1 22 9.6v7.6a2.8 2.8 0 0 1-2.8 2.8H4.8A2.8 2.8 0 0 1 2 17.2V7.3a2.8 2.8 0 0 1 2.8-2.8Z" />
              </svg>`,
              () => {
                void invoke<ShellSnapshot>("show_download_in_folder", { id: item.id })
                  .then(render)
                  .catch((err) => logDiagnosticWarn("show_download_in_folder failed", err));
              },
            ),
          );
        }

        actions.append(
          createActionIconButton(
            `Remove ${item.filename} from history`,
            "Remove from history",
            `<svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
              <path d="M6.4 6.4a1.4 1.4 0 0 1 2 0L12 10l3.6-3.6a1.4 1.4 0 0 1 2 2L14 12l3.6 3.6a1.4 1.4 0 0 1-2 2L12 14l-3.6 3.6a1.4 1.4 0 0 1-2-2L10 12 6.4 8.4a1.4 1.4 0 0 1 0-2Z" />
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

function disposePdfCacheEntry(entry: PdfRenderCacheEntry<PdfCachedDom>): void {
  const revoked = new Set<string>();
  for (const slot of entry.container.slots) {
    if (slot.objectUrl && !revoked.has(slot.objectUrl)) {
      URL.revokeObjectURL(slot.objectUrl);
      revoked.add(slot.objectUrl);
    }
    slot.objectUrl = null;
  }
  for (const url of entry.objectUrls) {
    if (!revoked.has(url)) {
      URL.revokeObjectURL(url);
      revoked.add(url);
    }
  }
  entry.objectUrls = [];
  entry.container.slots = [];
  entry.container.root.remove();
  if (mountedPdfEntry === entry) {
    mountedPdfEntry = null;
  }
  if (renderingPdfEntry === entry) {
    pdfRenderSeq += 1;
    renderingPdfEntry = null;
  }
}

function clearPdfZoomRerenderTimer(): void {
  if (pdfZoomRerenderTimer !== undefined) {
    window.clearTimeout(pdfZoomRerenderTimer);
    pdfZoomRerenderTimer = undefined;
  }
}

function cancelPdfScrollRestore(): void {
  pdfPendingRestore = null;
  pdfRestoringScroll = false;
  pdfScrollRestoreToken += 1;
}

function guardPdfProgrammaticScroll(): void {
  const token = ++pdfScrollGuardToken;
  pdfProgrammaticScrolling = true;
  window.requestAnimationFrame(() => {
    if (token !== pdfScrollGuardToken) return;
    window.requestAnimationFrame(() => {
      if (token !== pdfScrollGuardToken) return;
      pdfProgrammaticScrolling = false;
    });
  });
}

let pdfTextMeasureCtx: CanvasRenderingContext2D | null = null;
function measurePdfWordRatio(text: string, boxAspect: number): number {
  if (!text || !Number.isFinite(boxAspect) || boxAspect <= 0) return 1;
  if (!pdfTextMeasureCtx) {
    const canvas = document.createElement("canvas");
    pdfTextMeasureCtx = canvas.getContext("2d");
  }
  if (!pdfTextMeasureCtx) return 1;
  pdfTextMeasureCtx.font = "100px sans-serif";
  const measured = pdfTextMeasureCtx.measureText(text).width;
  if (!Number.isFinite(measured) || measured <= 0) return 1;
  const targetWidthAt100 = boxAspect * 100;
  return Math.max(0.45, Math.min(2.4, targetWidthAt100 / measured));
}

function buildPdfTextLayerElement(layer: PdfPageTextLayer): HTMLDivElement | null {
  if (!layer.pageWidth || !layer.pageHeight || layer.lines.length === 0) {
    return null;
  }
  const container = document.createElement("div");
  container.className = "pdf-text-layer";
  const frag = document.createDocumentFragment();
  const pw = layer.pageWidth;
  const ph = layer.pageHeight;

  for (let li = 0; li < layer.lines.length; li += 1) {
    const line = layer.lines[li];
    if (!line.words.length) continue;
    const lineEl = document.createElement("span");
    lineEl.className = "pdf-text-line";
    for (let wi = 0; wi < line.words.length; wi += 1) {
      const w = line.words[wi];
      const boxW = Math.max(0.5, w.xMax - w.xMin);
      const boxH = Math.max(1, w.yMax - w.yMin);
      const fontSizeRatio = (boxH * 0.86) / ph;
      const boxAspect = boxW / (boxH * 0.86);
      const scaleX = measurePdfWordRatio(w.text, boxAspect);

      const wordEl = document.createElement("span");
      wordEl.className = "pdf-text-word";
      wordEl.textContent = wi < line.words.length - 1 ? `${w.text} ` : w.text;
      wordEl.style.left = `${(w.xMin / pw) * 100}%`;
      wordEl.style.top = `${(w.yMin / ph) * 100}%`;
      wordEl.style.width = `${(boxW / pw) * 100}%`;
      wordEl.style.height = `${(boxH / ph) * 100}%`;
      wordEl.style.fontSize = `calc(var(--pdf-page-h) * ${fontSizeRatio.toFixed(6)})`;
      if (Math.abs(scaleX - 1) > 0.04) {
        wordEl.style.transform = `scaleX(${scaleX.toFixed(3)})`;
      }
      lineEl.append(wordEl);
    }
    if (li < layer.lines.length - 1) {
      const nl = document.createElement("span");
      nl.className = "pdf-text-nl";
      nl.textContent = "\n";
      lineEl.append(nl);
    }
    frag.append(lineEl);
  }
  container.append(frag);
  return container;
}

function loadPdfSlotTextLayer(
  slot: PdfPageSlot,
  path: string,
  entry: PdfRenderCacheEntry<PdfCachedDom>,
): void {
  if (slot.textLoaded) return;
  slot.textLoaded = true;
  void invoke<PdfPageTextLayer>("extract_pdf_page_text", {
    path,
    page: slot.page,
  })
    .then((layer) => {
      if (!slot.img || !entry.container.root.contains(slot.frame)) return;
      const el = buildPdfTextLayerElement(layer);
      if (!el) return;
      if (slot.textLayer) {
        slot.textLayer.replaceWith(el);
      } else {
        slot.frame.append(el);
      }
      slot.textLayer = el;
    })
    .catch(() => {
      // Non-fatal: PDF image remains visible even if pdftotext is unavailable.
    });
}

function applyPdfSlotSize(slot: PdfPageSlot, zoomPercent: number): void {
  const scale = clampPdfZoom(zoomPercent) / 100;
  const w = Math.max(1, Math.round(slot.baseWidth * scale));
  const h = Math.max(1, Math.round(slot.baseHeight * scale));
  slot.frame.style.width = `${w}px`;
  slot.frame.style.height = `${h}px`;
  slot.frame.style.setProperty("--pdf-page-w", `${w}px`);
  slot.frame.style.setProperty("--pdf-page-h", `${h}px`);
}

function applyPdfEntryZoomLayout(
  entry: PdfRenderCacheEntry<PdfCachedDom>,
  zoomPercent: number,
): void {
  const clamped = clampPdfZoom(zoomPercent);
  entry.zoomPercent = clamped;
  for (const slot of entry.container.slots) {
    applyPdfSlotSize(slot, clamped);
  }
}

function ensurePdfSlots(
  entry: PdfRenderCacheEntry<PdfCachedDom>,
  targetPages: number,
  baseWidth: number,
  baseHeight: number,
  zoomPercent: number,
): void {
  if (entry.container.slots.length > 0) return;
  entry.container.defaultBaseWidth = baseWidth;
  entry.container.defaultBaseHeight = baseHeight;
  const fragment = document.createDocumentFragment();
  for (let page = 1; page <= targetPages; page += 1) {
    const frame = document.createElement("div");
    frame.className = "pdf-page-frame is-placeholder";
    frame.dataset.page = String(page);
    const slot: PdfPageSlot = {
      page,
      frame,
      img: null,
      textLayer: null,
      textLoaded: false,
      baseWidth,
      baseHeight,
      renderedDpi: 0,
      objectUrl: null,
      hasCustomSize: false,
    };
    applyPdfSlotSize(slot, zoomPercent);
    entry.container.slots.push(slot);
    fragment.append(frame);
  }
  entry.container.root.replaceChildren(fragment);
  entry.zoomPercent = clampPdfZoom(zoomPercent);
}

function slotNeedsPdfRender(slot: PdfPageSlot, desiredDpi: number): boolean {
  if (slot.renderedDpi <= 0 || !slot.img) return true;
  const ratio = desiredDpi / slot.renderedDpi;
  return ratio > 1.15 || ratio < 0.65 || (desiredDpi >= 280 && slot.renderedDpi < desiredDpi - 16);
}

function collectPdfFrameMetrics(container: HTMLElement): PdfFrameMetric[] {
  const frames = container.querySelectorAll<HTMLElement>(".pdf-page-frame");
  const metrics: PdfFrameMetric[] = [];
  for (const frame of frames) {
    const page = Number(frame.dataset.page);
    if (!Number.isFinite(page) || page < 1) continue;
    const rect = frame.getBoundingClientRect();
    if (rect.height <= 0 || rect.width <= 0) continue;
    metrics.push({
      page,
      top: rect.top,
      bottom: rect.bottom,
      left: rect.left,
      right: rect.right,
    });
  }
  return metrics;
}

function captureCurrentPdfPosition(
  tabId: number,
  path: string,
  pageCount = activePdfPageCount,
): PdfReadingPosition | null {
  if (
    pdfRestoringScroll ||
    (pdfPendingRestore &&
      pdfPendingRestore.tabId === tabId &&
      pdfPendingRestore.path === path)
  ) {
    return pdfSessionStore.getForTab(tabId) ?? null;
  }
  if (pdfViewerStage.hidden || pdfViewport.clientHeight <= 0) {
    return pdfSessionStore.getForTab(tabId) ?? null;
  }
  const container = mountedPdfEntry?.container.root ?? pdfPagesContainer;
  const visible = computeVisiblePdfPage(
    collectPdfFrameMetrics(container),
    pdfViewport.getBoundingClientRect().top,
    pdfViewport.clientHeight,
  );
  if (!visible) {
    return pdfSessionStore.getForTab(tabId) ?? null;
  }
  return pdfSessionStore.save(
    tabId,
    {
      path,
      page: visible.page,
      scrollTop: pdfViewport.scrollTop,
      scrollLeft: pdfViewport.scrollLeft,
      pageOffsetRatio: visible.pageOffsetRatio,
      zoomPercent: pdfZoomPercent,
      viewportWidth: pdfViewport.clientWidth,
    },
    pageCount,
  );
}

function resolveRestoreScrollTop(
  restore: PendingPdfRestore,
  container: HTMLElement,
): number | null {
  if (restore.mode === "exact-scroll") {
    return restore.scrollTop;
  }
  const maxRendered = Math.min(activePdfPageCount, MAX_PDF_RENDER_PAGES);
  const clampedPage = Math.max(1, Math.min(maxRendered, restore.page));
  const frame = container.querySelector<HTMLElement>(`[data-page="${clampedPage}"]`);
  if (!frame) return null;
  const frameRect = frame.getBoundingClientRect();
  const viewportRect = pdfViewport.getBoundingClientRect();
  const frameTopInScrollContent = frameRect.top - viewportRect.top + pdfViewport.scrollTop;
  const paddingTop = Number.parseFloat(window.getComputedStyle(pdfViewport).paddingTop) || 24;
  return computeTargetScrollTopForPage(
    frameTopInScrollContent,
    frameRect.height,
    restore.pageOffsetRatio,
    paddingTop,
  );
}

function applyPdfScrollRestore(
  restore: PendingPdfRestore,
  container: HTMLElement,
): boolean {
  if (pdfViewerStage.hidden || pdfViewport.clientHeight <= 0) {
    return false;
  }
  const initialTop = resolveRestoreScrollTop(restore, container);
  if (initialTop === null) return false;

  const token = ++pdfScrollRestoreToken;
  pdfRestoringScroll = true;
  guardPdfProgrammaticScroll();
  pdfViewport.scrollTop = initialTop;
  pdfViewport.scrollLeft = restore.scrollLeft;

  window.requestAnimationFrame(() => {
    if (
      token !== pdfScrollRestoreToken ||
      activePdfTabId !== restore.tabId ||
      activePdfPath !== restore.path ||
      pdfViewerStage.hidden
    ) {
      return;
    }
    const settledTop = resolveRestoreScrollTop(restore, container);
    if (settledTop !== null) {
      guardPdfProgrammaticScroll();
      pdfViewport.scrollTop = settledTop;
      pdfViewport.scrollLeft = restore.scrollLeft;
    }
    window.requestAnimationFrame(() => {
      if (token !== pdfScrollRestoreToken) return;
      pdfRestoringScroll = false;
      if (pdfPendingRestore === restore) {
        pdfPendingRestore = null;
      }
    });
  });

  return true;
}

function updatePdfToolbar(pageCount: number): void {
  const maxNavPage = Math.max(1, Math.min(pageCount, MAX_PDF_RENDER_PAGES));
  pdfCurrentPage = Math.max(1, Math.min(pageCount, pdfCurrentPage));
  pdfPageIndicator.textContent = `${pdfCurrentPage} / ${pageCount}`;
  pdfPrevPageBtn.disabled = pdfCurrentPage <= 1;
  pdfNextPageBtn.disabled = pdfCurrentPage >= maxNavPage;
  const displayZoom = formatPdfZoomPercent(pdfZoomPercent);
  pdfZoomLabel.textContent = `${displayZoom}%`;
  pdfZoomOutBtn.disabled = pdfZoomPercent <= MIN_PDF_ZOOM + 0.25;
  pdfZoomInBtn.disabled = pdfZoomPercent >= MAX_PDF_ZOOM - 0.25;
}

function capturePdfZoomAnchor(
  clientX?: number,
  clientY?: number,
): PdfZoomAnchor | null {
  if (pdfViewerStage.hidden || pdfViewport.clientHeight <= 0 || pdfViewport.clientWidth <= 0) {
    return null;
  }
  const container = mountedPdfEntry?.container.root ?? pdfPagesContainer;
  const metrics = collectPdfFrameMetrics(container);
  if (metrics.length === 0) return null;
  const viewportRect = pdfViewport.getBoundingClientRect();
  const offsetX =
    clientX !== undefined && Number.isFinite(clientX)
      ? clientX - viewportRect.left
      : undefined;
  const offsetY =
    clientY !== undefined && Number.isFinite(clientY)
      ? clientY - viewportRect.top
      : undefined;
  return computeZoomAnchorFromFrames(
    metrics,
    viewportRect.top,
    viewportRect.left,
    viewportRect.height,
    viewportRect.width,
    offsetX,
    offsetY,
  );
}

function schedulePdfZoomRerender(
  tabId: number,
  path: string,
  filename: string,
  pageCount: number,
  delayMs = 220,
): void {
  clearPdfZoomRerenderTimer();
  pdfZoomRerenderTimer = window.setTimeout(() => {
    pdfZoomRerenderTimer = undefined;
    if (
      pdfActivePinch !== null ||
      activePdfTabId !== tabId ||
      activePdfPath !== path ||
      pdfViewerStage.hidden
    ) {
      return;
    }
    void renderPdfDocument(tabId, path, filename, pageCount, true);
  }, delayMs);
}

function flushPendingPdfZoomFrame(): void {
  pdfZoomRafId = undefined;
  const pending = pdfPendingZoomFrame;
  pdfPendingZoomFrame = null;
  if (!pending) return;
  applyPdfZoomValue(pending.nextZoom, {
    clientX: pending.clientX,
    clientY: pending.clientY,
    lockedAnchor: pending.lockedAnchor,
    fallbackPage: pending.fallbackPage,
    isPinching: pending.isPinching,
  });
}

function schedulePdfZoomFrame(
  nextZoom: number,
  options: {
    clientX?: number;
    clientY?: number;
    lockedAnchor?: PdfZoomAnchor | null;
    fallbackPage?: number;
    isPinching?: boolean;
  } = {},
): void {
  // Immediately abort any background high-DPI PDF rasterization so zoom stays 60fps.
  if (renderingPdfEntry !== null) {
    pdfRenderSeq += 1;
    renderingPdfEntry = null;
  }
  clearPdfZoomRerenderTimer();
  pdfPendingZoomFrame = {
    nextZoom: clampPdfZoom(nextZoom),
    ...options,
  };
  if (pdfZoomRafId === undefined) {
    pdfZoomRafId = window.requestAnimationFrame(flushPendingPdfZoomFrame);
  }
}

function applyPdfWheelZoomDelta(deltaY: number, clientX?: number, clientY?: number): void {
  if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
  const now = performance.now();
  if (!pdfWheelZoomSession || now - pdfWheelZoomSession.lastEventMs > 260) {
    const anchor = capturePdfZoomAnchor(clientX, clientY);
    pdfWheelZoomSession = {
      anchor,
      fallbackPage: anchor?.page ?? pdfCurrentPage,
      lastEventMs: now,
    };
  } else {
    pdfWheelZoomSession.lastEventMs = now;
  }
  const baseZoom = pdfPendingZoomFrame ? pdfPendingZoomFrame.nextZoom : pdfZoomPercent;
  const nextZoom = computeWheelZoomPercent(baseZoom, deltaY);
  schedulePdfZoomFrame(nextZoom, {
    clientX,
    clientY,
    lockedAnchor: pdfWheelZoomSession.anchor,
    fallbackPage: pdfWheelZoomSession.fallbackPage,
    isPinching: false,
  });
}

function applyPdfZoomValue(
  nextZoom: number,
  options: {
    clientX?: number;
    clientY?: number;
    lockedAnchor?: PdfZoomAnchor | null;
    fallbackPage?: number;
    isPinching?: boolean;
  } = {},
): void {
  if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
  const tabId = latestSnapshot.activeTab;
  const { path, filename } = latestSnapshot.activePage;
  const pageCount = activePdfPageCount;
  const clampedZoom = clampPdfZoom(nextZoom);

  // Cancel any background PDF render in flight so zoom layout isn't competing with decode.
  if (renderingPdfEntry !== null) {
    pdfRenderSeq += 1;
    renderingPdfEntry = null;
  }

  const hasPendingForCurrent = Boolean(
    pdfPendingRestore &&
      pdfPendingRestore.tabId === tabId &&
      pdfPendingRestore.path === path,
  );
  const entry = mountedPdfEntry && mountedPdfEntry.tabId === tabId && mountedPdfEntry.path === path
    ? mountedPdfEntry
    : pdfRenderCache.get(tabId, path);

  let anchor: PdfZoomAnchor | null = null;
  if (!hasPendingForCurrent) {
    if (options.lockedAnchor) {
      const viewportRect = pdfViewport.getBoundingClientRect();
      anchor = {
        ...options.lockedAnchor,
        anchorOffsetX:
          options.clientX !== undefined && Number.isFinite(options.clientX)
            ? Math.max(0, Math.min(pdfViewport.clientWidth, options.clientX - viewportRect.left))
            : options.lockedAnchor.anchorOffsetX,
        anchorOffsetY:
          options.clientY !== undefined && Number.isFinite(options.clientY)
            ? Math.max(0, Math.min(pdfViewport.clientHeight, options.clientY - viewportRect.top))
            : options.lockedAnchor.anchorOffsetY,
      };
    } else {
      anchor = capturePdfZoomAnchor(options.clientX, options.clientY);
    }
  }

  const preservedPage = hasPendingForCurrent
    ? pdfPendingRestore!.page
    : anchor?.page ??
      options.fallbackPage ??
      pdfSessionStore.getForTab(tabId)?.page ??
      pdfCurrentPage;

  pdfZoomPercent = clampedZoom;
  pdfCurrentPage = Math.max(1, Math.min(pageCount, preservedPage));

  const savedPrev = pdfSessionStore.getForTab(tabId);
  let pageOffsetRatio = savedPrev?.pageOffsetRatio ?? 0;

  if (entry && entry.container.slots.length > 0) {
    applyPdfEntryZoomLayout(entry, pdfZoomPercent);
    if (anchor) {
      const anchorSlot = entry.container.slots[anchor.page - 1];
      const anchorFrame = anchorSlot?.frame ?? null;
      if (anchorFrame) {
        const frameRect = anchorFrame.getBoundingClientRect();
        const viewportRect = pdfViewport.getBoundingClientRect();
        const frameTopInScroll = frameRect.top - viewportRect.top + pdfViewport.scrollTop;
        const frameLeftInScroll = frameRect.left - viewportRect.left + pdfViewport.scrollLeft;
        const target = computeAnchoredScrollPosition(
          frameTopInScroll,
          frameLeftInScroll,
          frameRect.height,
          frameRect.width,
          anchor,
        );
        guardPdfProgrammaticScroll();
        pdfViewport.scrollTop = target.scrollTop;
        pdfViewport.scrollLeft = target.scrollLeft;
        if (frameRect.height > 0 && anchor.page === pdfCurrentPage) {
          pageOffsetRatio = Math.max(
            0,
            Math.min(0.99, (target.scrollTop - frameTopInScroll) / frameRect.height),
          );
        }
      }
    } else if (hasPendingForCurrent && pdfPendingRestore) {
      pdfPendingRestore.zoomPercent = pdfZoomPercent;
      pdfPendingRestore.mode = "page-anchor";
      applyPdfScrollRestore(pdfPendingRestore, entry.container.root);
    }
  } else if (hasPendingForCurrent && pdfPendingRestore) {
    pdfPendingRestore.zoomPercent = pdfZoomPercent;
    pdfPendingRestore.mode = "page-anchor";
  }

  pdfSessionStore.save(
    tabId,
    {
      path,
      page: pdfCurrentPage,
      scrollTop: pdfViewport.scrollTop,
      scrollLeft: pdfViewport.scrollLeft,
      pageOffsetRatio,
      zoomPercent: pdfZoomPercent,
      viewportWidth: pdfViewport.clientWidth,
    },
    pageCount,
  );
  updatePdfToolbar(pageCount);

  if (options.isPinching) {
    clearPdfZoomRerenderTimer();
  } else {
    schedulePdfZoomRerender(tabId, path, filename, pageCount);
  }
}

function isPointInPdfArea(clientX?: number, clientY?: number): boolean {
  if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer" || pdfViewerStage.hidden) {
    return false;
  }
  if (clientX === undefined || clientY === undefined) {
    return true;
  }
  const el = document.elementFromPoint(clientX, clientY);
  if (
    el &&
    (el.closest("#popup-panel") ||
      el.closest("#nimble-sidebar-drawer") ||
      el.closest("#download-details-popup") ||
      el.closest("#find-bar"))
  ) {
    return false;
  }
  return true;
}

function beginPdfPinch(clientX?: number, clientY?: number): void {
  if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
  clearPdfZoomRerenderTimer();
  const anchor = capturePdfZoomAnchor(clientX, clientY);
  pdfActivePinch = {
    startZoom: pdfZoomPercent,
    anchor,
    fallbackPage: anchor?.page ?? pdfCurrentPage,
  };
}

function updatePdfPinch(scale: number, clientX?: number, clientY?: number): void {
  if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
  if (!pdfActivePinch) {
    beginPdfPinch(clientX, clientY);
  }
  const session = pdfActivePinch;
  if (!session) return;
  const nextZoom = computePinchZoomPercent(session.startZoom, scale);
  schedulePdfZoomFrame(nextZoom, {
    clientX,
    clientY,
    lockedAnchor: session.anchor,
    fallbackPage: session.fallbackPage,
    isPinching: true,
  });
}

function endPdfPinch(
  clientX?: number,
  clientY?: number,
): void {
  const session = pdfActivePinch;
  pdfActivePinch = null;
  if (pdfZoomRafId !== undefined) {
    window.cancelAnimationFrame(pdfZoomRafId);
    pdfZoomRafId = undefined;
  }
  const finalZoom = pdfPendingZoomFrame ? pdfPendingZoomFrame.nextZoom : pdfZoomPercent;
  pdfPendingZoomFrame = null;
  if (!session || !latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
  applyPdfZoomValue(finalZoom, {
    clientX,
    clientY,
    lockedAnchor: session.anchor,
    fallbackPage: session.fallbackPage,
    isPinching: false,
  });
}

function handleNativePdfZoomEvent(event: NativePdfZoomEvent): void {
  if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
  if (event.kind === "pinch") {
    if (event.phase === "begin") {
      if (isPointInPdfArea(event.x, event.y)) {
        beginPdfPinch(event.x, event.y);
      }
    } else if (event.phase === "update") {
      if (pdfActivePinch || isPointInPdfArea(event.x, event.y)) {
        updatePdfPinch(event.scale, event.x, event.y);
      }
    } else if (event.phase === "end" || event.phase === "cancel") {
      endPdfPinch(event.x, event.y);
    }
    return;
  }
  if (event.kind === "wheel") {
    if (!isPointInPdfArea(event.x, event.y)) return;
    applyPdfWheelZoomDelta(event.deltaY, event.x, event.y);
    return;
  }
  if (event.kind === "step") {
    if (!isPointInPdfArea(event.x, event.y)) return;
    applyPdfZoomValue(stepPdfZoom(pdfZoomPercent, event.action), {
      clientX: event.x,
      clientY: event.y,
    });
  }
}

async function renderPdfDocument(
  tabId: number,
  path: string,
  filename: string,
  pageCount: number,
  forceRerender = false,
): Promise<void> {
  pdfViewerFilename.textContent = filename;
  pdfViewerFilename.title = path;
  updatePdfToolbar(pageCount);

  let targetPages = Math.min(pageCount, MAX_PDF_RENDER_PAGES);
  let entry = pdfRenderCache.get(tabId, path);
  if (!entry) {
    const root = document.createElement("div");
    root.className = "pdf-pages-container";
    entry = {
      tabId,
      path,
      zoomPercent: pdfZoomPercent,
      renderedPages: 0,
      targetPages,
      complete: false,
      objectUrls: [],
      container: {
        root,
        slots: [],
        defaultBaseWidth: 0,
        defaultBaseHeight: 0,
      },
    };
    pdfRenderCache.set(entry, disposePdfCacheEntry);
  }

  if (mountedPdfEntry !== entry) {
    pdfPagesContainer.replaceChildren(entry.container.root);
    mountedPdfEntry = entry;
  }

  if (entry.container.slots.length > 0 && entry.zoomPercent !== pdfZoomPercent) {
    applyPdfEntryZoomLayout(entry, pdfZoomPercent);
  }

  if (entry.renderedPages === 0 && entry.container.slots.length === 0) {
    pdfStatusBanner.hidden = false;
    pdfStatusBanner.textContent = "Rendering document…";
  } else if (entry.complete && pageCount > targetPages) {
    pdfStatusBanner.hidden = false;
    pdfStatusBanner.textContent = `Showing first ${targetPages} of ${pageCount} pages. Use "Open externally" to view all pages.`;
  } else {
    pdfStatusBanner.hidden = true;
  }

  if (
    pdfPendingRestore &&
    pdfPendingRestore.tabId === tabId &&
    pdfPendingRestore.path === path &&
    entry.container.slots.length > 0
  ) {
    applyPdfScrollRestore(pdfPendingRestore, entry.container.root);
  }

  const desiredDpi = computePdfRenderDpi(pdfZoomPercent, window.devicePixelRatio || 1);
  const focusPage =
    pdfPendingRestore &&
    pdfPendingRestore.tabId === tabId &&
    pdfPendingRestore.path === path
      ? pdfPendingRestore.page
      : pdfCurrentPage;

  // Keep searchable page anchors, but only retain nearby decoded bitmaps.
  const renderOrder = computePdfVisibleWindowOrder(targetPages, focusPage, 2);
  for (const slot of entry.container.slots) {
    if (!slot.img || Math.abs(slot.page - focusPage) <= 3) continue;
    slot.img.remove();
    slot.img = null;
    slot.renderedDpi = 0;
    slot.frame.classList.add("is-placeholder");
    slot.textLayer?.remove();
    slot.textLayer = null;
    slot.textLoaded = false;
    if (slot.objectUrl) {
      URL.revokeObjectURL(slot.objectUrl);
      entry.objectUrls = entry.objectUrls.filter(url => url !== slot.objectUrl);
      slot.objectUrl = null;
    }
  }

  const needsRender =
    entry.container.slots.length === 0 ||
    renderOrder.some((page) => {
      const slot = entry.container.slots[page - 1];
      return !slot || slotNeedsPdfRender(slot, desiredDpi);
    });

  if (!needsRender) {
    entry.complete =
      entry.container.slots.length >= targetPages &&
      entry.container.slots.every((slot) => !slotNeedsPdfRender(slot, desiredDpi));
    if (pageCount > targetPages) {
      pdfStatusBanner.hidden = false;
      pdfStatusBanner.textContent = `Showing first ${targetPages} of ${pageCount} pages. Use "Open externally" to view all pages.`;
    }
    return;
  }

  if (pdfActivePinch !== null && entry.container.slots.length > 0) {
    return;
  }

  if (renderingPdfEntry === entry && !forceRerender && renderingPdfFocus === focusPage) {
    return;
  }

  const seq = ++pdfRenderSeq;
  renderingPdfEntry = entry;
  renderingPdfFocus = focusPage;

  try {
    for (const page of renderOrder) {
      if (seq !== pdfRenderSeq) return;
      const existingSlot = entry.container.slots[page - 1];
      if (existingSlot && !slotNeedsPdfRender(existingSlot, desiredDpi)) {
        continue;
      }
      try {
        let bytes: ArrayBuffer | Uint8Array | number[] | null = null;
        if (!entry.container.fallbackCount) {
          bytes = await invoke<ArrayBuffer>("render_pdf_page", { path, page, dpi: desiredDpi })
            .catch(() => null);
        }
        if (!bytes) {
          if (!pdfSearch || seq !== pdfRenderSeq) return;
          const fallback = await pdfSearch.renderPage(page, desiredDpi);
          if (seq !== pdfRenderSeq) return;
          entry.container.fallbackCount = fallback.count;
          bytes = fallback.bytes;
          activePdfPageCount = pageCount = fallback.count;
          entry.targetPages = targetPages = Math.min(pageCount, MAX_PDF_RENDER_PAGES);
          updatePdfToolbar(pageCount);
        }
        if (seq !== pdfRenderSeq) return;
        if (binaryPayloadLength(bytes) === 0) {
          continue;
        }
        const { src: url, isObjectUrl } = await imageSrcFromBytes(bytes);
        if (seq !== pdfRenderSeq) {
          if (isObjectUrl) URL.revokeObjectURL(url);
          return;
        }

        const img = document.createElement("img");
        img.className = "pdf-page-img";
        img.alt = `${filename} — page ${page}`;
        img.src = url;
        await img.decode().catch(() => undefined);
        if (seq !== pdfRenderSeq) {
          if (isObjectUrl) URL.revokeObjectURL(url);
          return;
        }

        const baseWidth =
          img.naturalWidth > 0
            ? img.naturalWidth * (BASE_PDF_DISPLAY_DPI / desiredDpi)
            : 952;
        const baseHeight =
          img.naturalHeight > 0
            ? img.naturalHeight * (BASE_PDF_DISPLAY_DPI / desiredDpi)
            : 1232;

        if (entry.container.slots.length === 0) {
          ensurePdfSlots(entry, targetPages, baseWidth, baseHeight, pdfZoomPercent);
          pdfStatusBanner.hidden = true;
        }

        const slot = entry.container.slots[page - 1];
        if (!slot) {
          if (isObjectUrl) URL.revokeObjectURL(url);
          continue;
        }

        const sizeChanged =
          Math.abs(slot.baseWidth - baseWidth) > 1 ||
          Math.abs(slot.baseHeight - baseHeight) > 1;
        if (sizeChanged) {
          const oldRect = slot.frame.getBoundingClientRect();
          const viewportRect = pdfViewport.getBoundingClientRect();
          slot.baseWidth = baseWidth;
          slot.baseHeight = baseHeight;
          slot.hasCustomSize = true;
          applyPdfSlotSize(slot, pdfZoomPercent);
          if (
            !pdfPendingRestore &&
            mountedPdfEntry === entry &&
            oldRect.height > 0 &&
            oldRect.bottom < viewportRect.top
          ) {
            const newRect = slot.frame.getBoundingClientRect();
            const delta = newRect.height - oldRect.height;
            if (Math.abs(delta) >= 1) {
              guardPdfProgrammaticScroll();
              pdfViewport.scrollTop = Math.max(0, pdfViewport.scrollTop + delta);
            }
          }
        }

        const previousUrl = slot.objectUrl;
        if (slot.img && slot.img.parentElement === slot.frame) {
          slot.img.replaceWith(img);
        } else if (slot.textLayer && slot.textLayer.parentElement === slot.frame) {
          slot.frame.insertBefore(img, slot.textLayer);
        } else {
          slot.frame.prepend(img);
        }
        slot.frame.classList.remove("is-placeholder");
        slot.img = img;
        slot.renderedDpi = desiredDpi;
        slot.objectUrl = isObjectUrl ? url : null;
        if (!entry.container.fallbackCount) loadPdfSlotTextLayer(slot, path, entry);
        syncPdfSearch();
        if (isObjectUrl) {
          entry.objectUrls.push(url);
        }
        if (previousUrl) {
          URL.revokeObjectURL(previousUrl);
          const idx = entry.objectUrls.indexOf(previousUrl);
          if (idx >= 0) entry.objectUrls.splice(idx, 1);
        }

        entry.renderedPages = entry.container.slots.filter((s) => s.renderedDpi > 0).length;
        pdfStatusBanner.hidden = true;

        if (
          pdfPendingRestore &&
          pdfPendingRestore.tabId === tabId &&
          pdfPendingRestore.path === path &&
          !pdfRestoringScroll
        ) {
          applyPdfScrollRestore(pdfPendingRestore, entry.container.root);
        }
      } catch (err) {
        if (seq !== pdfRenderSeq) return;
        pdfStatusBanner.hidden = false;
        pdfStatusBanner.textContent = `Unable to render PDF document: ${String(err)}`;
        return;
      }
    }

    if (seq === pdfRenderSeq) {
      const latestDesiredDpi = computePdfRenderDpi(pdfZoomPercent, window.devicePixelRatio || 1);
      entry.complete =
        entry.renderedPages >= targetPages &&
        entry.container.slots.every((slot) => !slotNeedsPdfRender(slot, latestDesiredDpi));
      if (pageCount > targetPages) {
        pdfStatusBanner.hidden = false;
        pdfStatusBanner.textContent = `Showing first ${targetPages} of ${pageCount} pages. Use "Open externally" to view all pages.`;
      }
      if (
        pdfPendingRestore &&
        pdfPendingRestore.tabId === tabId &&
        pdfPendingRestore.path === path
      ) {
        applyPdfScrollRestore(pdfPendingRestore, entry.container.root);
      }
    }
  } finally {
    if (renderingPdfEntry === entry && seq === pdfRenderSeq) {
      renderingPdfEntry = null;
    }
  }
}

function scrollToPdfPage(pageNum: number): void {
  const container = mountedPdfEntry?.container.root ?? pdfPagesContainer;
  const frame = container.querySelector<HTMLElement>(`[data-page="${pageNum}"]`);
  if (!frame) return;
  const frameRect = frame.getBoundingClientRect();
  const viewportRect = pdfViewport.getBoundingClientRect();
  const frameTopInScrollContent = frameRect.top - viewportRect.top + pdfViewport.scrollTop;
  const paddingTop = Number.parseFloat(window.getComputedStyle(pdfViewport).paddingTop) || 24;
  const targetTop = computeTargetScrollTopForPage(
    frameTopInScrollContent,
    frameRect.height,
    0,
    paddingTop,
  );
  guardPdfProgrammaticScroll();
  pdfViewport.scrollTop = targetTop;
}

function renderQuickSettingsMenu(state: ShellSnapshot): void {
  const webPage = state.activePage.kind === "web";
  const responsive = Boolean(state.inspector?.responsive);
  const canZoom = webPage && !responsive;
  menuZoomRow.title = responsive ? "Page zoom pauses in Responsive view." : "";
  const zoomPct = state.activeZoomPercent || 100;
  menuZoomRow.setAttribute("aria-disabled", String(!canZoom));
  zoomValueLabel.textContent = `${zoomPct}%`;
  zoomOutBtn.disabled = !canZoom || zoomPct <= 50;
  zoomInBtn.disabled = !canZoom || zoomPct >= 300;
  zoomResetBtn.disabled = !canZoom || zoomPct === 100;
  const inspecting = state.inspector?.tabId === state.activeTab;
  menuInspectBtn.disabled = !webPage;
  menuInspectorLabel.textContent = inspecting ? "Close Web Inspector" : "Web Inspector";
}

function renderFindBar(find: FindInPageState): boolean {
  const visibilityChanged = findBarEl.hidden === find.visible;
  findBarEl.hidden = !find.visible;
  if (!find.visible) {
    return visibilityChanged;
  }
  if (document.activeElement !== findInput && findInput.value !== find.query) {
    findInput.value = find.query;
  }
  const label = formatFindMatchLabel(find.activeMatch, find.matchCount, find.query, find.failed);
  findCountEl.textContent = label;
  findCountEl.classList.toggle("is-empty", Boolean(find.query) && (find.failed || find.matchCount === 0));
  const hasMatches = Boolean(find.query) && find.matchCount > 0 && !find.failed;
  findPrevBtn.disabled = !hasMatches;
  findNextBtn.disabled = !hasMatches;
  return visibilityChanged;
}

async function runFindAction(action: FindAction): Promise<void> {
  try {
    const next = await invoke<ShellSnapshot>("find_in_page", { action });
    render(next);
  } catch (error) {
    logDiagnosticWarn("find_in_page failed", error);
  }
}

function focusFindInput(): void {
  findInput.focus();
  findInput.select();
  window.requestAnimationFrame(() => {
    if (!findBarEl.hidden) {
      findInput.focus();
      findInput.select();
    }
  });
}

let renderedHistory: HistoryEntry[] | null = null;
let renderedHistoryQuery = "";

function renderHistoryPage(entries: HistoryEntry[]): void {
  // Compare the immutable snapshot directly. Stringifying all 500 entries
  // would make another copy of every base64 favicon on each shell update.
  const previous = renderedHistory;
  if (previous && historySearchQuery === renderedHistoryQuery &&
      entries.length === previous.length && entries.every((entry, index) => {
        const old = previous[index];
        return entry.id === old.id && entry.visitedAtMs === old.visitedAtMs &&
          entry.url === old.url && entry.title === old.title && entry.faviconDataUrl === old.faviconDataUrl;
      })) return;
  renderedHistory = entries;
  renderedHistoryQuery = historySearchQuery;

  const query = historySearchQuery.trim().toLowerCase();
  const filtered = query
    ? entries.filter(
        (entry) =>
          entry.title.toLowerCase().includes(query) || entry.url.toLowerCase().includes(query),
      )
    : entries;

  clearHistoryBtn.disabled = false;

  if (filtered.length === 0) {
    historyPageGroups.replaceChildren();
    historyPageEmpty.hidden = false;
    if (query) {
      historyPageEmptyTitle.textContent = `No history matching "${historySearchQuery.trim()}"`;
      historyPageEmptyCopy.textContent = "Try a different site name or URL keyword.";
    } else {
      historyPageEmptyTitle.textContent = "No browsing history yet";
      historyPageEmptyCopy.textContent =
        "Websites you visit are saved locally on this device so you can reopen them anytime.";
    }
    return;
  }

  historyPageEmpty.hidden = true;
  const groups = groupHistoryByDate(filtered);
  const groupNodes = groups.map((group) => {
    const section = document.createElement("section");
    section.className = "downloads-date-group";

    const heading = document.createElement("h2");
    heading.className = "downloads-date-heading";
    heading.textContent = group.label;

    const list = document.createElement("div");
    list.className = "downloads-page-list";
    list.setAttribute("role", "list");

    for (const entry of group.items) {
      const card = document.createElement("div");
      card.className = "history-entry-card";
      card.setAttribute("role", "listitem");

      const openBtn = document.createElement("button");
      openBtn.type = "button";
      openBtn.className = "history-entry-open";
      openBtn.title = `${entry.title}\n${entry.url}`;
      openBtn.addEventListener("click", () => {
        void invoke<ShellSnapshot>("open_history_entry", { url: entry.url }).then(render);
      });

      const timeEl = document.createElement("span");
      timeEl.className = "history-entry-time";
      timeEl.textContent = formatClockTime(entry.visitedAtMs);

      let iconNode: HTMLElement;
      if (entry.faviconDataUrl) {
        const img = document.createElement("img");
        img.className = "history-entry-favicon";
        img.src = entry.faviconDataUrl;
        img.alt = "";
        img.setAttribute("aria-hidden", "true");
        iconNode = img;
      } else {
        const mono = document.createElement("span");
        mono.className = "history-entry-monogram";
        mono.setAttribute("aria-hidden", "true");
        mono.textContent = (entry.title.trim().charAt(0) || "W").toUpperCase();
        iconNode = mono;
      }

      const textWrap = document.createElement("div");
      textWrap.className = "history-entry-text";

      const titleEl = document.createElement("span");
      titleEl.className = "history-entry-title";
      titleEl.textContent = entry.title;

      const urlEl = document.createElement("span");
      urlEl.className = "history-entry-url";
      urlEl.textContent = entry.url;

      textWrap.append(titleEl, urlEl);
      openBtn.append(timeEl, iconNode, textWrap);

      const removeBtn = document.createElement("button");
      removeBtn.type = "button";
      removeBtn.className = "history-entry-remove";
      removeBtn.setAttribute("aria-label", `Remove ${entry.title} from history`);
      removeBtn.title = "Remove from history";
      removeBtn.innerHTML = `<svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path d="M6.34 4.93a1.4 1.4 0 0 0-1.98 1.98L9.45 12l-5.09 5.09a1.4 1.4 0 1 0 1.98 1.98L12 13.98l5.09 5.09a1.4 1.4 0 1 0 1.98-1.98L13.98 12l5.09-5.09a1.4 1.4 0 1 0-1.98-1.98L12 10.02 6.34 4.93Z" />
      </svg>`;
      removeBtn.addEventListener("click", (event) => {
        event.stopPropagation();
        void invoke<ShellSnapshot>("remove_history_entry", { id: entry.id }).then(render);
      });

      card.append(openBtn, removeBtn);
      list.append(card);
    }

    section.append(heading, list);
    return section;
  });

  historyPageGroups.replaceChildren(...groupNodes);
}

let browserLayoutDraft: import("./types").BrowserLayout | null = null;
let browserLayoutSaving = false;
let browserLayoutError = "";
let pendingLayoutRestartConfirm: {
  layout: import("./types").BrowserLayout;
  resetAllPreferences: boolean;
} | null = null;

function renderBrowserLayoutSettings(state: ShellSnapshot): void {
  const applied = normalizeBrowserLayout(state.browserLayout ?? state.preferences.browserLayout);
  const draft = browserLayoutDraft ?? applied;
  const isPrivate = Boolean(state.privateMode);

  for (const btn of browserLayoutGrid.querySelectorAll<HTMLButtonElement>("[data-pref-layout]")) {
    const presetId = normalizeBrowserLayout(btn.dataset.prefLayout);
    const isApplied = presetId === applied;
    const isDraft = presetId === draft;
    btn.setAttribute("aria-checked", String(isDraft));
    btn.tabIndex = isDraft ? 0 : -1;
    btn.disabled = browserLayoutSaving || isPrivate;
    btn.classList.toggle("is-applied", isApplied);
    btn.classList.toggle("is-draft", isDraft && !isApplied);
    const badge = btn.querySelector<HTMLElement>("[data-layout-badge]");
    if (badge) {
      if (isApplied) {
        badge.textContent = "Current";
        badge.dataset.badgeKind = "current";
        badge.hidden = false;
      } else if (isDraft) {
        badge.textContent = "Selected";
        badge.dataset.badgeKind = "draft";
        badge.hidden = false;
      } else {
        badge.textContent = "";
        badge.dataset.badgeKind = "";
        badge.hidden = true;
      }
    }
  }

  saveBrowserLayoutBtn.disabled =
    isPrivate || !canCommitBrowserLayout(applied, draft, browserLayoutSaving);
  saveBrowserLayoutBtn.textContent = browserLayoutSaving
    ? "Restarting Nimble…"
    : "Save and restart";

  if (browserLayoutError) {
    browserLayoutStatus.hidden = false;
    browserLayoutStatus.classList.add("is-error");
    browserLayoutStatusText.textContent = browserLayoutError;
    retryBrowserLayoutBtn.hidden = false;
    retryBrowserLayoutBtn.disabled = browserLayoutSaving;
  } else if (browserLayoutSaving) {
    browserLayoutStatus.hidden = false;
    browserLayoutStatus.classList.remove("is-error");
    browserLayoutStatusText.textContent = "Saving layout and restarting Nimble…";
    retryBrowserLayoutBtn.hidden = true;
  } else if (isPrivate) {
    browserLayoutStatus.hidden = false;
    browserLayoutStatus.classList.remove("is-error");
    browserLayoutStatusText.textContent = "Switch to a regular window to change Browser layout.";
    retryBrowserLayoutBtn.hidden = true;
  } else {
    browserLayoutStatus.hidden = true;
    browserLayoutStatus.classList.remove("is-error");
    browserLayoutStatusText.textContent = "";
    retryBrowserLayoutBtn.hidden = true;
  }
}

async function commitBrowserLayoutRestart(
  targetLayout: import("./types").BrowserLayout,
  opts: { confirmSafeguards?: boolean; resetAllPreferences?: boolean } = {},
): Promise<void> {
  if (browserLayoutSaving) return;
  browserLayoutSaving = true;
  browserLayoutError = "";
  if (latestSnapshot) renderBrowserLayoutSettings(latestSnapshot);
  try {
    const res = await invoke<import("./types").LayoutRestartResponse>(
      "save_browser_layout_and_restart",
      {
        layout: targetLayout,
        confirmSafeguards: opts.confirmSafeguards ?? false,
        resetAllPreferences: opts.resetAllPreferences ?? false,
      },
    );
    if (res.status === "unchanged") {
      browserLayoutSaving = false;
      browserLayoutDraft = null;
      if (latestSnapshot) renderBrowserLayoutSettings(latestSnapshot);
      return;
    }
    if (res.status === "needs-confirmation") {
      browserLayoutSaving = false;
      pendingLayoutRestartConfirm = {
        layout: targetLayout,
        resetAllPreferences: opts.resetAllPreferences ?? false,
      };
      if (latestSnapshot) renderBrowserLayoutSettings(latestSnapshot);
      openLayoutRestartSafeguardDialog(res.activeDownloads, res.privateWindows);
      return;
    }
    // status === "restarting" — keep controls disabled while Tauri restarts the process.
    showShellToast("Restarting Nimble…");
  } catch (err) {
    browserLayoutSaving = false;
    browserLayoutError = String(err);
    if (latestSnapshot) renderBrowserLayoutSettings(latestSnapshot);
    showShellToast(browserLayoutError);
  }
}

function openLayoutRestartSafeguardDialog(activeDownloads: number, privateWindows: number): void {
  closeConfirmSubmitting = false;
  closeConfirmDontAsk.checked = false;
  closeConfirmDontAskRow.hidden = true;
  closeConfirmCancelBtn.disabled = false;
  closeConfirmOkBtn.disabled = false;

  const parts: string[] = [];
  if (activeDownloads > 0) {
    parts.push(
      `${activeDownloads} active ${activeDownloads === 1 ? "download" : "downloads"} will be canceled`,
    );
  }
  if (privateWindows > 0) {
    parts.push(
      `${privateWindows} private ${privateWindows === 1 ? "window" : "windows"} and private browsing data will be cleared`,
    );
  }
  closeConfirmTitle.textContent = "Restart Nimble to apply layout?";
  closeConfirmBody.textContent = `${parts.join(", and ")}. Your regular tabs and workspaces will be saved before restarting.`;
  closeConfirmOkBtn.textContent = "Save and restart";
  if (!closeConfirmDialog.open) {
    closeConfirmDialog.showModal();
    closeConfirmCancelBtn.focus({ preventScroll: true });
    alignBackdrop();
    syncChromeInput(true);
  }
}

let lastRenderedFilterListsKey = "";

function formatFilterListsUpdatedLabel(tsMs: number | null | undefined): string {
  if (!tsMs) return "Bundled snapshot";
  try {
    return `Updated ${new Date(tsMs).toLocaleDateString(undefined, { month: "short", day: "numeric" })}`;
  } catch {
    return "Updated";
  }
}

function renderFilterLists(shields: ShieldsSnapshot): void {
  const activeCount = shields.activeRuleCount ?? 0;
  shieldsActiveRulesEl.textContent = `${activeCount.toLocaleString()} active rules`;
  shieldsLastUpdatedEl.textContent = formatFilterListsUpdatedLabel(shields.lastListsUpdateMs);
  prefShieldsAutoUpdateBtn.setAttribute("aria-checked", String(shields.autoUpdateLists ?? true));

  const lists = shields.filterLists ?? [];
  const key = JSON.stringify(lists);
  if (key === lastRenderedFilterListsKey) return;
  lastRenderedFilterListsKey = key;

  filterListsContainerEl.replaceChildren(
    ...lists.map((entry) => {
      const row = document.createElement("div");
      row.className = "settings-filter-list-row";

      const meta = document.createElement("div");
      meta.className = "settings-filter-list-meta";

      const titleRow = document.createElement("div");
      titleRow.className = "settings-filter-list-title-row";

      const title = document.createElement("span");
      title.className = "settings-filter-list-title";
      title.textContent = entry.title;

      const countBadge = document.createElement("span");
      countBadge.className = "settings-filter-list-badge";
      countBadge.textContent = `${entry.ruleCount.toLocaleString()} rules`;

      titleRow.append(title, countBadge);

      const desc = document.createElement("p");
      desc.className = "settings-filter-list-desc";
      desc.textContent = entry.description;

      meta.append(titleRow, desc);

      const toggle = document.createElement("button");
      toggle.type = "button";
      toggle.className = "nimble-switch is-compact";
      toggle.setAttribute("role", "switch");
      toggle.setAttribute("aria-checked", String(entry.enabled));
      toggle.setAttribute("aria-label", `Toggle ${entry.title}`);
      const knob = document.createElement("span");
      knob.setAttribute("aria-hidden", "true");
      toggle.append(knob);
      toggle.addEventListener("click", async () => {
        toggle.disabled = true;
        try {
          const next = await invoke<ShellSnapshot>("toggle_shields_filter_list", {
            listId: entry.id,
            enabled: !entry.enabled,
          });
          render(next);
          flashSettingsSaved("Filter lists updated");
        } catch (err) {
          logDiagnosticWarn("toggle_shields_filter_list failed", err);
        } finally {
          toggle.disabled = false;
        }
      });

      row.append(meta, toggle);
      return row;
    }),
  );
}

function renderSettingsPage(prefs: UserPreferences, shields?: ShieldsSnapshot): void {
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-pref-appearance]")) {
    btn.setAttribute("aria-checked", String(btn.dataset.prefAppearance === prefs.appearance));
  }
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-pref-search]")) {
    btn.setAttribute("aria-checked", String(btn.dataset.prefSearch === prefs.searchProvider));
  }
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-pref-startup]")) {
    btn.setAttribute("aria-checked", String(btn.dataset.prefStartup === prefs.startup));
  }
  uiScaleSelect.value = String(prefs.uiScalePercent ?? 100);
  uiScaleDropdown.sync();
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-control-style]")) {
    btn.setAttribute("aria-checked", String(btn.dataset.controlStyle === (prefs.glassStyle ?? DEFAULT_GLASS_STYLE)));
  }
  const glassContrast = Math.max(0, Math.min(200, Math.round(prefs.glassGradientContrast ?? DEFAULT_GLASS_GRADIENT_CONTRAST)));
  if (glassContrastSlider && document.activeElement !== glassContrastSlider) {
    glassContrastSlider.value = String(glassContrast);
  }
  if (glassContrastValueEl) {
    glassContrastValueEl.textContent = `${glassContrast}%`;
  }
  if (resetGlassContrastBtn) {
    resetGlassContrastBtn.hidden = glassContrast === DEFAULT_GLASS_GRADIENT_CONTRAST;
  }
  document.getElementById("pref-prefer-dark-sites")!.setAttribute("aria-checked", String(!!prefs.preferDarkSites));
  const previewsEnabled = prefs.tabHoverPreviews ?? true;
  const previewsToggle = document.getElementById("pref-tab-hover-previews") as HTMLButtonElement;
  const memoryToggle = document.getElementById("pref-tab-hover-preview-memory") as HTMLButtonElement;
  previewsToggle.setAttribute("aria-checked", String(previewsEnabled));
  memoryToggle.setAttribute("aria-checked", String(prefs.tabHoverPreviewMemory ?? true));
  memoryToggle.disabled = !previewsEnabled;
  prefConfirmCloseTabsBtn.setAttribute(
    "aria-checked",
    String(prefs.confirmCloseMultipleTabs ?? true),
  );
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-pref-download]")) {
    btn.setAttribute("aria-checked", String(btn.dataset.prefDownload === prefs.downloadBehavior));
  }
  if (document.activeElement !== settingsDlDirInput) {
    settingsDlDirInput.value = prefs.downloadDir ?? "";
  }
  if (shields) {
    const defs = shields.defaults;
    for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-default-shields-level]")) {
      btn.setAttribute("aria-checked", String(btn.dataset.defaultShieldsLevel === defs.level));
    }
    prefShieldsHttpsBtn.setAttribute("aria-checked", String(defs.httpsUpgrade));
    prefShields3pCookiesBtn.setAttribute("aria-checked", String(defs.blockThirdPartyCookies));
    prefShieldsScriptsBtn.setAttribute("aria-checked", String(defs.blockScripts));
    settingsCustomFiltersCount.textContent =
      shields.customRuleCount === 1 ? "1 active rule" : `${shields.customRuleCount} active rules`;
    if (document.activeElement !== settingsCustomFiltersInput) {
      settingsCustomFiltersInput.value = shields.customRules;
    }
    renderFilterLists(shields);
  }
}

function renderShieldsTrigger(state: ShellSnapshot): void {
  const shields = state.shields;
  const show = state.activePage.kind === "web" && Boolean(shields?.host);
  shieldsBtn.hidden = !show;
  if (!show || !shields) return;

  const isUp = shields.effective.enabled && shields.effective.level !== "off";
  shieldsBtn.classList.toggle("is-shields-down", !isUp);
  shieldsBtn.title = isUp
    ? `Nimble Shields UP · ${shields.blockedCount} blocked on ${shields.host}`
    : `Nimble Shields DOWN on ${shields.host}`;
  shieldsBtn.setAttribute(
    "aria-label",
    isUp
      ? `Nimble Shields up, ${shields.blockedCount} items blocked`
      : "Nimble Shields down for this site",
  );
  if (shields.blockedCount > 0 && isUp) {
    shieldsBadge.textContent = shields.blockedCount > 99 ? "99+" : String(shields.blockedCount);
    shieldsBadge.hidden = false;
  } else {
    shieldsBadge.hidden = true;
  }
}

let lastShieldsPopupKey = "";

function renderShieldsPopup(state: ShellSnapshot): void {
  const shields = state.shields;
  if (!shields) return;
  const key = JSON.stringify({
    host: shields.host,
    effective: shields.effective,
    blockedCount: shields.blockedCount,
    blockedDomains: shields.blockedDomains,
    totalBlocked: shields.totalBlocked,
    privateMode: state.privateMode,
  });
  if (key === lastShieldsPopupKey) return;
  lastShieldsPopupKey = key;

  const hasHost = Boolean(shields.host);
  const eff = shields.effective;
  const isUp = eff.enabled && eff.level !== "off";

  shieldsHostLabel.textContent = shields.host ?? "Internal page";
  shieldsSiteToggle.disabled = !hasHost;
  shieldsSiteToggle.setAttribute("aria-checked", String(eff.enabled));
  shieldsBlockedCountEl.textContent = String(shields.blockedCount);
  shieldsStatusLineEl.textContent = !hasHost
    ? "Navigate to a website to customize Shields"
    : isUp
      ? `Shields UP (${eff.level})`
      : "Shields are DOWN for this site";
  shieldsLifetimePill.textContent = `${shields.totalBlocked.toLocaleString()} total`;
  shieldsLifetimePill.hidden = Boolean(state.privateMode);

  shieldsControlsBody.classList.toggle("is-disabled", !hasHost || !eff.enabled);
  for (const btn of viewShields.querySelectorAll<HTMLButtonElement>("[data-site-shields-level]")) {
    btn.setAttribute("aria-checked", String(btn.dataset.siteShieldsLevel === eff.level));
    btn.disabled = !hasHost || !eff.enabled;
  }
  shieldsHttpsToggle.setAttribute("aria-checked", String(eff.httpsUpgrade));
  shieldsHttpsToggle.disabled = !hasHost || !eff.enabled;
  shieldsScriptsToggle.setAttribute("aria-checked", String(eff.blockScripts));
  shieldsScriptsToggle.disabled = !hasHost || !eff.enabled;
  shieldsCookiesToggle.setAttribute("aria-checked", String(eff.blockThirdPartyCookies));
  shieldsCookiesToggle.disabled = !hasHost || !eff.enabled;

  shieldsSettingsBtn.hidden = Boolean(state.privateMode);

  if (shields.blockedDomains.length > 0) {
    shieldsBlockedDetails.hidden = false;
    shieldsBlockedSummary.textContent = `Blocked domains (${shields.blockedDomains.length})`;
    const items = shields.blockedDomains.map((domain) => {
      const li = document.createElement("li");
      li.textContent = domain;
      li.title = domain;
      return li;
    });
    shieldsBlockedList.replaceChildren(...items);
  } else {
    shieldsBlockedDetails.hidden = true;
    shieldsBlockedDetails.open = false;
    shieldsBlockedList.replaceChildren();
  }
}

async function patchSiteShields(patch: SiteShieldsPatch): Promise<void> {
  const host = latestSnapshot?.shields?.host;
  if (!host) return;
  try {
    const next = await invoke<ShellSnapshot>("update_site_shields", { host, patch });
    render(next);
  } catch (err) {
    logDiagnosticWarn("update_site_shields failed", err);
  }
}

async function patchDefaultShields(patch: SiteShieldsPatch): Promise<void> {
  try {
    const next = await invoke<ShellSnapshot>("update_shields_defaults", { patch });
    render(next);
    flashSettingsSaved();
  } catch (err) {
    logDiagnosticWarn("update_shields_defaults failed", err);
  }
}

function flashSettingsSaved(label = "Saved"): void {
  settingsSavedPill.textContent = label;
  window.clearTimeout(settingsSavedTimer);
  settingsSavedTimer = window.setTimeout(() => {
    settingsSavedPill.textContent = "Saved locally";
  }, 1600);
}

async function patchPreferences(update: {
  searchProvider?: SearchProvider;
  appearance?: AppearanceMode;
  startup?: StartupPreference;
  downloadBehavior?: DownloadBehavior;
  downloadDir?: string;
  confirmCloseMultipleTabs?: boolean;
  tabHoverPreviews?: boolean;
  tabHoverPreviewMemory?: boolean;
  uiScalePercent?: number;
  glassStyle?: UserPreferences["glassStyle"];
  glassGradientContrast?: number;
  preferDarkSites?: boolean;
}): Promise<boolean> {
  try {
    settingsDlDirError.hidden = true;
    settingsDlDirError.textContent = "";
    const next = await invoke<ShellSnapshot>("update_preferences", { update });
    render(next);
    flashSettingsSaved();
    return true;
  } catch (err) {
    settingsDlDirError.textContent = String(err);
    settingsDlDirError.hidden = false;
    return false;
  }
}

async function runZoom(action: ZoomAction): Promise<void> {
  if (latestSnapshot?.activePage.kind === "pdf-viewer") {
    applyPdfZoomValue(stepPdfZoom(pdfZoomPercent, action));
    return;
  }
  const next = await invoke<ShellSnapshot>("set_page_zoom", { action });
  render(next);
}

function renderPopupKind(kind: ActiveOverlay | null): void {
  const effectiveKind = kind ?? lastRenderedPopupKind;
  if (kind !== null) {
    lastRenderedPopupKind = kind;
  }

  popupPanelEl.dataset.kind = effectiveKind ?? "none";
  privacyControls.viewSiteInfo.hidden = effectiveKind !== "site-info";
  viewShields.hidden = effectiveKind !== "shields";
  viewDownloads.hidden = effectiveKind !== "downloads";
  viewExtensions.hidden = effectiveKind !== "extensions";
  viewMenu.hidden = effectiveKind !== "menu";

  switch (effectiveKind) {
    case "site-info":
      popupPanelEl.setAttribute("aria-label", "Site information");
      break;
    case "shields":
      popupPanelEl.setAttribute("aria-label", "Nimble Shields");
      break;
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

let lastConnectionBadgeKey = "";

function renderConnectionBadge(
  security: ConnectionSecurity,
  errorSummary: string | null,
  inputError: string | null,
): void {
  const key = `${security}\0${errorSummary ?? ""}\0${inputError ?? ""}`;
  if (key === lastConnectionBadgeKey) return;
  lastConnectionBadgeKey = key;

  if (inputError) {
    connectionBadge.hidden = false;
    connectionBadge.classList.remove("is-clickable");
    connectionBadge.dataset.variant = "error";
    connectionBadge.textContent = "Invalid address";
    connectionBadge.title = inputError;
    return;
  }

  connectionBadge.classList.toggle("is-clickable", security !== "neutral" && security !== "secure");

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

function setAddressIcon(icon: HTMLImageElement, faviconDataUrl?: string | null): void {
  const favicon = faviconDataUrl &&
    (faviconDataUrl.startsWith("data:image/png;base64,") ||
      faviconDataUrl.startsWith("data:image/webp;base64,") ||
      faviconDataUrl.startsWith("data:image/svg+xml;base64,"))
    ? faviconDataUrl
    : null;
  const src = favicon ?? searchIconUrl;
  icon.classList.toggle("icon-img", !favicon);
  if (icon.getAttribute("src") !== src) icon.src = src;
}

function useAddressIconFallback(icon: HTMLImageElement): void {
  icon.addEventListener("error", () => setAddressIcon(icon));
}

function selectAddressSuggestion(index: number): void {
  addressSuggestions.children[activeAddressSuggestion]?.setAttribute("aria-selected", "false");
  activeAddressSuggestion = index;
  const option = addressSuggestions.children[index];
  if (option) {
    option.setAttribute("aria-selected", "true");
    addressInput.setAttribute("aria-activedescendant", option.id);
    option.scrollIntoView({ block: "nearest" });
  } else {
    addressInput.removeAttribute("aria-activedescendant");
  }
  const suggestion = addressSuggestionItems[index] ?? addressSuggestionItems[0];
  setAddressIcon(addressLeadingIcon, suggestion?.faviconDataUrl);
}

function renderAddressSuggestions(items: AddressSuggestion[]): void {
  addressSuggestionItems = items;
  addressSuggestions.replaceChildren(
    ...items.map((item, index) => {
      const option = document.createElement("div");
      option.id = `address-suggestion-${index}`;
      option.className = "address-suggestion";
      option.dataset.kind = item.kind;
      option.setAttribute("role", "option");
      option.setAttribute("aria-selected", "false");
      option.title = item.displayUrl || item.title;

      const icon = document.createElement("img");
      icon.className = "address-suggestion-icon";
      icon.width = 16;
      icon.height = 16;
      icon.alt = "";
      useAddressIconFallback(icon);
      setAddressIcon(icon, item.faviconDataUrl);

      const copy = document.createElement("span");
      copy.className = "address-suggestion-copy";
      const title = document.createElement("span");
      title.className = "address-suggestion-title";
      title.textContent = item.title;
      copy.append(title);

      if (item.displayUrl && item.displayUrl !== item.title) {
        const destination = document.createElement("span");
        destination.className = "address-suggestion-destination";
        destination.textContent = item.displayUrl;
        copy.append(destination);
      }

      option.append(icon, copy);
      if (item.kind === "open-tab") {
        const action = document.createElement("span");
        action.className = "address-suggestion-action";
        action.textContent = "Switch to tab";
        option.append(action);
      }
      option.addEventListener("click", () => void submitAddress(item));
      return option;
    }),
  );
  addressSuggestions.hidden = items.length === 0;
  addressInput.setAttribute("aria-expanded", String(!addressSuggestions.hidden));
  selectAddressSuggestion(-1);
  alignBackdrop();
  syncChromeInput();
}

function hasActiveInlineAutocomplete(): boolean {
  if (!inlineAutocomplete) return false;
  const start = addressInput.selectionStart ?? -1;
  const end = addressInput.selectionEnd ?? -1;
  return (
    addressInput.value === inlineAutocomplete.completedText &&
    start === inlineAutocomplete.typedPrefix.length &&
    end === inlineAutocomplete.completedText.length &&
    end > start
  );
}

function clearInlineAutocomplete(restoreTyped = false): void {
  if (restoreTyped && hasActiveInlineAutocomplete() && inlineAutocomplete) {
    const typed = inlineAutocomplete.typedPrefix;
    addressInput.value = typed;
    addressInput.setSelectionRange(typed.length, typed.length);
  }
  inlineAutocomplete = null;
}

function acceptInlineAutocomplete(): boolean {
  if (!hasActiveInlineAutocomplete() || !inlineAutocomplete) return false;
  const accepted = inlineAutocomplete.completedText;
  inlineAutocomplete = null;
  addressAllowInlineAutocomplete = false;
  addressTypedPrefix = accepted;
  addressInput.value = accepted;
  addressInput.setSelectionRange(accepted.length, accepted.length);
  void queryAddressSuggestions();
  return true;
}

function applyInlineAutocomplete(typed: string, items: AddressSuggestion[]): void {
  if (!addressAllowInlineAutocomplete) return;
  if (document.activeElement !== addressInput) return;
  if (addressInput.value !== typed) return;
  const caret = addressInput.selectionStart ?? -1;
  if (caret !== typed.length || addressInput.selectionEnd !== typed.length) return;

  const match = computeInlineAutocomplete(typed, items);
  if (!match) {
    inlineAutocomplete = null;
    return;
  }
  inlineAutocomplete = match;
  addressInput.value = match.completedText;
  addressInput.setSelectionRange(typed.length, match.completedText.length);
  setAddressIcon(addressLeadingIcon, match.suggestion.faviconDataUrl);
}

function closeAddressSuggestions(): void {
  addressQueryGeneration += 1;
  currentAddressQuery = null;
  inlineAutocomplete = null;
  if (!addressSuggestions.hidden) renderAddressSuggestions([]);
}

async function queryAddressSuggestions(): Promise<void> {
  const draft = addressInput.value;
  if (draft === currentAddressQuery) return;
  closeAddressSuggestions();
  const query = draft.trim();
  if (!query || !latestSnapshot?.toolsVisible || document.activeElement !== addressInput) return;

  currentAddressQuery = draft;
  addressTypedPrefix = draft;
  const generation = addressQueryGeneration;
  try {
    const result = await invoke<AddressSuggestionsResult>("query_address_suggestions", {
      query,
      generation,
    });
    if (result.generation === generation
      && generation === addressQueryGeneration
      && draft === addressInput.value
      && document.activeElement === addressInput
      && latestSnapshot?.toolsVisible
      && latestSnapshot.activeTab === result.tabId
      && latestSnapshot.activeWorkspaceId === result.workspaceId) {
      renderAddressSuggestions(result.items);
      applyInlineAutocomplete(draft, result.items);
    }
  } catch {
    // Address navigation remains available if local suggestions could not be loaded.
  }
}

async function submitAddress(suggestion?: AddressSuggestion): Promise<void> {
  const inlineMatch = !suggestion && hasActiveInlineAutocomplete() ? inlineAutocomplete : null;
  const input =
    suggestion?.url ??
    suggestion?.searchQuery ??
    inlineMatch?.resolvedUrl ??
    inlineMatch?.completedText ??
    addressInput.value;
  closeAddressSuggestions();
  const generation = addressQueryGeneration;
  try {
    inlineInputError = null;
    if (suggestion?.kind === "open-tab" && suggestion.tabId !== null) {
      await runTabAction({ kind: "select", id: suggestion.tabId });
      return;
    }
    const next = await invoke<ShellSnapshot>("navigate_address", { input });
    if (generation === addressQueryGeneration) {
      isEditingAddress = false;
      addressInput.blur();
    }
    render(next);
  } catch (err) {
    if (generation !== addressQueryGeneration) return;
    inlineInputError = String(err);
    if (latestSnapshot) render(latestSnapshot);
    addressInput.focus();
  }
}

function resetAddressEditing(state: ShellSnapshot | null): void {
  closeAddressSuggestions();
  addressCompositionStartValue = null;
  isEditingAddress = false;
  inlineInputError = null;
  omniboxPill.classList.remove("is-focused");
  if (document.activeElement === addressInput) {
    addressInput.blur();
  }
  if (state) {
    addressInput.value = addressDisplayFor(state);
    privacyControls.renderSiteInfoTrigger(state);
  }
}

let lastCloseConfirmKey = "";
let closeConfirmSubmitting = false;

function renderCloseConfirmDialog(prompt: import("./types").CloseWindowPrompt | null): boolean {
  const wasOpen = closeConfirmDialog.open;
  if (!prompt) {
    if (pendingLayoutRestartConfirm) {
      return false;
    }
    lastCloseConfirmKey = "";
    closeConfirmSubmitting = false;
    if (wasOpen) {
      closeConfirmDialog.close();
      return true;
    }
    return false;
  }
  pendingLayoutRestartConfirm = null;

  const key = `${prompt.tabCount}:${prompt.activeDownloads}:${prompt.isPrivate}:${prompt.restoresSession}`;
  if (key !== lastCloseConfirmKey) {
    lastCloseConfirmKey = key;
    closeConfirmDontAsk.checked = false;
    closeConfirmDontAskRow.hidden = !prompt.canDisablePrompt;
    closeConfirmCancelBtn.disabled = false;
    closeConfirmOkBtn.disabled = false;

    if (prompt.activeDownloads > 0) {
      const dlPlural = prompt.activeDownloads === 1 ? "download" : "downloads";
      closeConfirmTitle.textContent = "Exit Nimble with active downloads?";
      const tabNote =
        prompt.tabCount > 1 ? ` You also have ${prompt.tabCount} open tabs in this window.` : "";
      closeConfirmBody.textContent = `${prompt.activeDownloads} active ${dlPlural} will be canceled if you close now.${tabNote}`;
      closeConfirmOkBtn.textContent = "Close & cancel downloads";
    } else if (prompt.isPrivate) {
      closeConfirmTitle.textContent = "Close private window?";
      const tabWord = prompt.tabCount === 1 ? "1 private tab" : `${prompt.tabCount} private tabs`;
      closeConfirmBody.textContent = `Leaving now will close ${tabWord} and immediately clear this private session's cookies and browsing data.`;
      closeConfirmOkBtn.textContent = "Close private window";
    } else {
      closeConfirmTitle.textContent = `Close all ${prompt.tabCount} tabs?`;
      closeConfirmBody.textContent = prompt.restoresSession
        ? `You have ${prompt.tabCount} tabs open in this window. Your session will be saved so you can continue where you left off.`
        : `You have ${prompt.tabCount} tabs open in this window. Leaving now will close all of them.`;
      closeConfirmOkBtn.textContent = "Close all tabs";
    }
  }

  if (!wasOpen) {
    closeConfirmDialog.showModal();
    closeConfirmOkBtn.focus({ preventScroll: true });
    return true;
  }
  if (
    document.activeElement !== closeConfirmCancelBtn &&
    document.activeElement !== closeConfirmOkBtn &&
    document.activeElement !== closeConfirmDontAsk
  ) {
    closeConfirmOkBtn.focus({ preventScroll: true });
  }
  return false;
}

async function submitCloseConfirmResponse(confirm: boolean): Promise<void> {
  if (pendingLayoutRestartConfirm) {
    const pending = pendingLayoutRestartConfirm;
    pendingLayoutRestartConfirm = null;
    if (closeConfirmDialog.open) {
      closeConfirmDialog.close();
    }
    if (confirm) {
      await commitBrowserLayoutRestart(pending.layout, {
        confirmSafeguards: true,
        resetAllPreferences: pending.resetAllPreferences,
      });
    }
    return;
  }
  if (closeConfirmSubmitting) return;
  closeConfirmSubmitting = true;
  closeConfirmCancelBtn.disabled = true;
  closeConfirmOkBtn.disabled = true;
  try {
    const next = await invoke<ShellSnapshot>("respond_close_window_prompt", {
      confirm,
      dontAskAgain: confirm && !closeConfirmDontAskRow.hidden ? closeConfirmDontAsk.checked : false,
    });
    render(next);
  } catch (err) {
    closeConfirmSubmitting = false;
    closeConfirmCancelBtn.disabled = false;
    closeConfirmOkBtn.disabled = false;
    logDiagnosticError("respond_close_window_prompt failed", err);
  }
}

let lastSiteInfoRefreshKey = "";

function applyGlassGradientContrast(percent: number): void {
  const clamped = Math.max(0, Math.min(200, Math.round(percent)));
  setRootStyleVarIfChanged("--glass-gc", String(clamped / 100));
  if (glassContrastValueEl) {
    glassContrastValueEl.textContent = `${clamped}%`;
  }
  if (resetGlassContrastBtn) {
    resetGlassContrastBtn.hidden = clamped === DEFAULT_GLASS_GRADIENT_CONTRAST;
  }
}

function updateTabSwitchHud(buffer: string): void {
  if (!tabSwitchHud) return;
  if (!buffer) {
    tabSwitchHud.hidden = true;
    tabSwitchHud.textContent = "";
    return;
  }
  tabSwitchHud.textContent = `Tab ${buffer}…`;
  tabSwitchHud.hidden = false;
}

function clearTabSwitchChord(): void {
  if (tabSwitchChordTimer) {
    window.clearTimeout(tabSwitchChordTimer);
    tabSwitchChordTimer = 0;
  }
  tabSwitchChord.cancel();
  updateTabSwitchHud("");
}

function selectTabByOneBasedIndex(tabIndex: number): void {
  const target = latestSnapshot?.tabs[tabIndex];
  if (!target) return;
  tabWidthStore.clearUndo();
  void runTabAction({ kind: "select", id: target.id });
}

function flushTabSwitchChord(): void {
  if (tabSwitchChordTimer) {
    window.clearTimeout(tabSwitchChordTimer);
    tabSwitchChordTimer = 0;
  }
  const tabCount = latestSnapshot?.tabs.length ?? 0;
  const committed = tabSwitchChord.flushPending(tabCount);
  updateTabSwitchHud("");
  if (committed) {
    selectTabByOneBasedIndex(committed.tabIndex);
  }
}

function render(state: ShellSnapshot): void {
  if (latestSnapshot && state !== latestSnapshot && state.revision <= latestSnapshot.revision) return;
  const previous = latestSnapshot;
  const changedTab = latestSnapshot !== null && latestSnapshot.activeTab !== state.activeTab;
  const uiScaleChanged = previous?.preferences.uiScalePercent !== state.preferences.uiScalePercent;
  const tabGeometryChanged = !latestSnapshot || uiScaleChanged || state.preferences.verticalTabs !== latestSnapshot.preferences.verticalTabs
    || state.preferences.collapsedVerticalTabs !== latestSnapshot.preferences.collapsedVerticalTabs
    || state.tabs.length !== latestSnapshot.tabs.length
    || state.tabs.some((tab, index) => latestSnapshot?.tabs[index]?.id !== tab.id || latestSnapshot.tabs[index].pinned !== tab.pinned);
  const changedWorkspace = latestSnapshot !== null
    && latestSnapshot.activeWorkspaceId !== state.activeWorkspaceId;
  const prevInternal = latestSnapshot ? isInternalPage(latestSnapshot.activePage) : null;
  const nextInternal = isInternalPage(state.activePage);
  const changedInternal = prevInternal === null || prevInternal !== nextInternal;
  const toolsHiddenNow = latestSnapshot?.toolsVisible === true && !state.toolsVisible;
  const popupMoved = latestSnapshot?.popupRect.x !== state.popupRect.x;
  const sidebarMoved = latestSnapshot?.sidebarRect.x !== state.sidebarRect.x;

  setDatasetIfChanged(document.body, "tabLayout", state.preferences.verticalTabs ? "vertical" : "horizontal");
  const collapsed = state.preferences.verticalTabs && !!state.preferences.collapsedVerticalTabs;
  setDatasetIfChanged(document.body, "tabsCollapsed", String(collapsed));
  if (tabGeometryChanged) {
    toggleTabNames.title = collapsed ? "Show tab names" : "Hide tab names";
    toggleTabNames.setAttribute("aria-label", toggleTabNames.title);
    toggleTabNames.setAttribute("aria-expanded", String(!collapsed));
  }
  const layoutChanged = latestSnapshot !== null && latestSnapshot.preferences.verticalTabs !== state.preferences.verticalTabs;
  renderTabs(state, !changedWorkspace && !layoutChanged);
  if (state.sidebarOpen) {
    renderQuickSites(state.quickSites);
  }
  if (state.sidebarOpen || latestSnapshot?.sidebarOpen) renderWorkspaces(state);
  latestSnapshot = state;
  if (changedTab || changedWorkspace || tabGeometryChanged || state.fullscreen
    || previous?.viewport.width !== state.viewport.width || previous?.viewport.height !== state.viewport.height
    || previous?.preferences.tabHoverPreviews !== state.preferences.tabHoverPreviews
    || previous?.preferences.tabHoverPreviewMemory !== state.preferences.tabHoverPreviewMemory) {
    tabHoverPreview.close();
  } else if (tabHoverPreview.update()) {
    // Reconcile native layering when navigation or overlays invalidate a visible card.
    syncChromeInput();
  }
  const nav = state.navigation;
  if (changedTab || changedWorkspace) {
    closeAddressSuggestions();
    addressCompositionStartValue = null;
    inlineInputError = null;
    closeDownloadDetails();
  }
  if (toolsHiddenNow) {
    resetAddressEditing(state);
    if (state.activePage.kind !== "downloads") {
      closeDownloadDetails();
    }
  }

  const privateMode = Boolean(state.privateMode);
  const effectiveBrowserLayout = normalizeBrowserLayout(
    state.browserLayout ?? state.preferences.browserLayout,
  );
  const isDockedChrome = isDockedBrowserLayout(effectiveBrowserLayout, Boolean(state.appMode));
  const centeredShelfCollapsed =
    effectiveBrowserLayout === "centered" &&
    (state.preferences.verticalTabs || state.tabs.length <= 1);
  const nextAppearance = privateMode ? "dark" : state.preferences.appearance;
  const nextShelf = centeredShelfCollapsed ? "collapsed" : "visible";
  const nextDockedStr = String(isDockedChrome);
  setDatasetIfChanged(document.documentElement, "appearance", nextAppearance);
  setDatasetIfChanged(document.documentElement, "glassStyle", state.preferences.glassStyle ?? DEFAULT_GLASS_STYLE);
  applyGlassGradientContrast(state.preferences.glassGradientContrast ?? DEFAULT_GLASS_GRADIENT_CONTRAST);
  if (previous && (previous.activeTab !== state.activeTab || previous.activeWorkspaceId !== state.activeWorkspaceId)) {
    tabWidthStore.clearUndo();
  }
  extensionHost.syncAppearance(nextAppearance);
  setDatasetIfChanged(document.documentElement, "browserLayout", effectiveBrowserLayout);
  setDatasetIfChanged(document.documentElement, "dockedChrome", nextDockedStr);
  setDatasetIfChanged(document.documentElement, "centeredShelf", nextShelf);
  setDatasetIfChanged(document.body, "browserLayout", effectiveBrowserLayout);
  setDatasetIfChanged(document.body, "dockedChrome", nextDockedStr);
  setDatasetIfChanged(document.body, "centeredShelf", nextShelf);
  setDatasetIfChanged(document.body, "private", String(privateMode));
  setDatasetIfChanged(document.body, "appMode", String(Boolean(state.appMode)));
  const wasFullscreen = Boolean(previous?.fullscreen);
  const isFullscreen = Boolean(state.fullscreen);
  setDatasetIfChanged(document.body, "fullscreen", String(isFullscreen));
  const baseChromeTopPx = computeChromeTopHeight(
    effectiveBrowserLayout,
    state.preferences.verticalTabs,
    state.tabs.length,
    isFullscreen,
    Boolean(state.appMode),
  );
  const bannerHeightPx = isFullscreen ? 0 : Math.max(0, Math.round(state.bannerHeight ?? 0));
  const chromeTopPx = baseChromeTopPx + bannerHeightPx;
  setRootStyleVarIfChanged("--chrome-base-top", `${baseChromeTopPx}px`);
  setRootStyleVarIfChanged("--chrome-banner-height", `${bannerHeightPx}px`);
  setRootStyleVarIfChanged("--chrome-page-top", `${chromeTopPx}px`);
  const panelTopPx = isDockedChrome
    ? isFullscreen
      ? 60
      : chromeTopPx + 12
    : isFullscreen
      ? 88
      : 136 + bannerHeightPx;
  setRootStyleVarIfChanged("--floating-panel-top", `${panelTopPx}px`);
  fullscreenBtn.setAttribute("aria-pressed", String(isFullscreen));
  if (!wasFullscreen && isFullscreen) {
    showShellToast("Fullscreen — press Alt+F to exit");
  }
  const isWebPage = state.activePage.kind === "web" && Boolean(state.navigation.url);
  pageQrBtn.hidden = !isWebPage || isEditingAddress;
  menuSavePageBtn.disabled = !isWebPage;
  menuPageQrBtn.disabled = !isWebPage;
  menuWebappBtn.disabled = !isWebPage;
  powerControls.renderAutofillTrigger(state, isEditingAddress);
  privateStart.hidden = !privateMode;
  privateIndicator.hidden = !privateMode;
  privateCookieSwitch.setAttribute("aria-checked", String(state.blockThirdPartyCookies ?? true));
  setDatasetIfChanged(document.body, "newTab", String(state.isNewTab));
  setDatasetIfChanged(document.body, "internalPage", String(nextInternal));
  setDatasetIfChanged(document.body, "pageKind", state.activePage.kind);
  setDatasetIfChanged(document.body, "toolsVisible", String(state.toolsVisible));
  syncChromeBelowDataset();

  addressInput.placeholder =
    state.preferences.searchProvider === "brave"
      ? "Search Brave or enter a URL"
      : state.preferences.searchProvider === "duckduckgo"
        ? "Search DuckDuckGo or enter a URL"
        : state.preferences.searchProvider === "bing"
          ? "Search Bing or enter a URL"
          : "Search or enter a URL";

  const outgoingPdfTabId =
    previous?.activePage.kind === "pdf-viewer" ? previous.activeTab : null;
  const outgoingPdfPath =
    previous?.activePage.kind === "pdf-viewer" ? previous.activePage.path : null;
  const leavingCurrentPdfView =
    outgoingPdfTabId !== null &&
    (state.activePage.kind !== "pdf-viewer" ||
      state.activeTab !== outgoingPdfTabId ||
      state.activePage.path !== outgoingPdfPath);

  if (leavingCurrentPdfView && outgoingPdfTabId !== null && outgoingPdfPath !== null) {
    captureCurrentPdfPosition(outgoingPdfTabId, outgoingPdfPath);
    pdfSearch?.destroy();
    pdfSearch = null;
  }

  const openTabIds = new Set(state.tabs.map((tab) => tab.id));
  pdfSessionStore.pruneClosedTabs(openTabIds);
  pdfRenderCache.pruneClosedTabs(openTabIds, disposePdfCacheEntry);

  newTabStage.hidden = state.activePage.kind !== "new-tab";
  downloadsPageStage.hidden = state.activePage.kind !== "downloads";
  historyPageStage.hidden = state.activePage.kind !== "history";
  settingsPageStage.hidden = state.activePage.kind !== "settings";
  const isPrivacyPolicy = state.activePage.kind === "privacy-policy";
  const isLegalTerms = state.activePage.kind === "legal-terms";
  legalPageStage.hidden = !isPrivacyPolicy && !isLegalTerms;
  legalDocPrivacy.hidden = !isPrivacyPolicy;
  legalDocTerms.hidden = !isLegalTerms;
  pdfViewerStage.hidden = state.activePage.kind !== "pdf-viewer";

  const activeTabInfo = state.tabs.find((t) => t.id === state.activeTab);
  const showEndedStage = state.activePage.kind === "web" && Boolean(activeTabInfo?.isUnloaded);
  tabEndedStage.hidden = !showEndedStage;
  if (showEndedStage && activeTabInfo) {
    tabEndedTitle.textContent = activeTabInfo.title || "Tab process ended";
    tabEndedUrl.textContent = activeTabInfo.url || state.navigation.url || "";
  }

  if (state.activePage.kind === "pdf-viewer") {
    const tabId = state.activeTab;
    const { path, filename } = state.activePage;
    const pageCount = pdfRenderCache.get(tabId, path)?.container.fallbackCount ?? state.activePage.pageCount;
    const enteredPdfView = activePdfTabId !== tabId || activePdfPath !== path;
    activePdfTabId = tabId;
    activePdfPath = path;
    activePdfPageCount = pageCount;

    if (enteredPdfView) {
      pdfSearch = createPdfSearch(tabId, (query, count) => {
        void runFindAction({ kind: "pdf-results", tab: tabId, query, count });
      }, revealPdfHit);
      clearPdfZoomRerenderTimer();
      pdfActivePinch = null;
      pdfTouchPinchStartDist = null;
      cancelPdfScrollRestore();
      const saved = pdfSessionStore.getOrCreate(tabId, path, pageCount);
      pdfZoomPercent = saved.zoomPercent;
      pdfCurrentPage = saved.page;

      const hasSavedOffset = saved.scrollTop > 0 || saved.scrollLeft > 0 || saved.page > 1;
      if (hasSavedOffset) {
        const cached = pdfRenderCache.get(tabId, path);
        const currentWidth = pdfViewport.clientWidth;
        const widthMatches =
          saved.viewportWidth <= 0 ||
          currentWidth <= 0 ||
          Math.abs(currentWidth - saved.viewportWidth) <= 2;
        const zoomMatches = Boolean(
          cached && Math.abs(cached.zoomPercent - pdfZoomPercent) < 0.01,
        );
        const mode: PendingPdfRestore["mode"] =
          cached && zoomMatches && widthMatches && saved.scrollTop > 0
            ? "exact-scroll"
            : "page-anchor";
        pdfPendingRestore = {
          tabId,
          path,
          zoomPercent: pdfZoomPercent,
          mode,
          page: saved.page,
          scrollTop: saved.scrollTop,
          scrollLeft: saved.scrollLeft,
          pageOffsetRatio: saved.pageOffsetRatio,
        };
      } else {
        guardPdfProgrammaticScroll();
        pdfViewport.scrollTop = 0;
        pdfViewport.scrollLeft = 0;
      }
    }

    void renderPdfDocument(tabId, path, filename, pageCount);
  } else if (activePdfTabId !== null || renderingPdfEntry !== null) {
    pdfRenderSeq += 1;
    renderingPdfEntry = null;
    clearPdfZoomRerenderTimer();
    pdfActivePinch = null;
    pdfTouchPinchStartDist = null;
    cancelPdfScrollRestore();
    activePdfTabId = null;
    activePdfPath = null;
  }

  wallpaperControls.render(
    newTabStage.hidden ? null : state.wallpaper ?? null,
    newTabStage.hidden ? null : state.activeTab,
    !privateMode,
  );
  qrDialog.render(state.qrDialog ?? null);

  const toolsVisibilityChanged = isDockedChrome && !isFullscreen
    ? false
    : toolsController.isOpen() !== state.toolsVisible;
  if (isDockedChrome && !isFullscreen) {
    topRowEl.hidden = false;
    topRowEl.inert = false;
    topRowEl.dataset.phase = "open";
    toolsScrimEl.hidden = true;
    toolsScrimEl.dataset.phase = "closed";
  } else {
    // When entering fullscreen from a docked layout, `topRowEl` was kept visible directly
    // outside `toolsController` (which still had phase "closed"). Reset DOM state cleanly
    // so the toolbar never stays stuck visible or flickers in fullscreen mode.
    if (!state.toolsVisible && !toolsController.isOpen()) {
      topRowEl.hidden = true;
      topRowEl.inert = true;
      topRowEl.dataset.phase = "closed";
      toolsScrimEl.hidden = true;
      toolsScrimEl.dataset.phase = "closed";
    }
    toolsController.setOpen(state.toolsVisible);
  }

  const setTriggerState = (btn: HTMLButtonElement, active: boolean) => {
    btn.setAttribute("aria-expanded", String(active));
    btn.classList.toggle("is-active", active);
  };

  setTriggerState(sidebarToggleBtn, state.activeOverlay === "sidebar");
  setTriggerState(shieldsBtn, state.activeOverlay === "shields");
  setTriggerState(downloadsBtn, state.activeOverlay === "downloads");
  setTriggerState(extensionsBtn, state.activeOverlay === "extensions");
  setTriggerState(menuBtn, state.activeOverlay === "menu");
  privacyControls.renderSiteInfoTrigger(state);
  renderShieldsTrigger(state);

  // Blue bottom-to-top background fill inside Downloads button while downloading.
  downloadsBtn.classList.toggle("is-downloading", state.hasActiveDownload);
  const fillScale = state.hasActiveDownload
    ? Math.max(0.14, Math.min(1, state.aggregateDownloadProgress))
    : 0;
  downloadsProgressFill.style.transform = `scaleY(${fillScale})`;

  const positionDockedOverlays = (snap: ShellSnapshot): void => {
    const pad = 22;
    const vw = window.innerWidth || snap.viewport.width;
    const clampLeft = (anchorRect: DOMRect, panelWidth: number, alignRight: boolean): number => {
      const preferred = alignRight
        ? anchorRect.right - panelWidth
        : anchorRect.left;
      return Math.round(Math.max(10, Math.min(vw - panelWidth - 10, preferred)));
    };
    const visibleRect = (el: HTMLElement | null): DOMRect | null => {
      if (!el || el.hidden) return null;
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0 ? r : null;
    };

    if (snap.sidebarOpen) {
      const anchor = visibleRect(sidebarToggleBtn) ?? visibleRect(menuBtn);
      if (anchor) {
        const left = clampLeft(anchor, 252, anchor.left > vw / 2);
        sidebarDrawerEl.style.setProperty("--sidebar-surface-x", `${left - pad}px`);
      }
    }

    if (snap.activePopup) {
      const widthMap: Record<string, number> = {
        "site-info": 404,
        shields: 336,
        downloads: 338,
        extensions: 292,
        menu: 324,
      };
      const panelWidth = widthMap[snap.activePopup] ?? 324;
      let anchor: DOMRect | null = null;
      let alignRight = true;
      switch (snap.activePopup) {
        case "site-info":
          anchor =
            visibleRect(document.getElementById("btn-site-info")) ?? visibleRect(omniboxPill);
          alignRight = false;
          break;
        case "shields":
          anchor = visibleRect(shieldsBtn) ?? visibleRect(omniboxPill);
          alignRight = true;
          break;
        case "downloads":
          anchor = visibleRect(downloadsBtn) ?? visibleRect(menuBtn);
          alignRight = true;
          break;
        case "extensions":
          anchor = visibleRect(extensionsBtn) ?? visibleRect(menuBtn);
          alignRight = true;
          break;
        case "menu":
          anchor = visibleRect(menuBtn);
          alignRight = true;
          break;
      }
      if (anchor) {
        const left = clampLeft(anchor, panelWidth, alignRight);
        popupPanelEl.style.setProperty("--popup-surface-x", `${left - pad}px`);
      }
    }
  };

  if (isDockedChrome) {
    positionDockedOverlays(state);
  } else {
    if (popupMoved) {
      popupPanelEl.style.setProperty("--popup-surface-x", `${state.popupRect.x}px`);
    }
    if (sidebarMoved) {
      sidebarDrawerEl.style.setProperty("--sidebar-surface-x", `${state.sidebarRect.x}px`);
    }
  }
  renderPopupKind(state.activePopup);
  if (state.activePopup === "site-info") {
    const infoKey = `${state.activeTab}\0${state.navigation.url}\0${state.navigation.security}\0${state.navigation.isLoading}`;
    if (infoKey !== lastSiteInfoRefreshKey) {
      lastSiteInfoRefreshKey = infoKey;
      void privacyControls.refreshSiteInfo();
    }
  } else {
    lastSiteInfoRefreshKey = "";
  }
  if (state.activePopup === "shields") {
    renderShieldsPopup(state);
  } else {
    lastShieldsPopupKey = "";
  }
  if (state.activePopup === "menu") {
    renderQuickSettingsMenu(state);
  }
  const findVisibilityChanged = renderFindBar(state.findInPage);
  syncPdfSearch();
  if (pdfSearch && findVisibilityChanged && state.findInPage.visible) focusFindInput();
  const permissionChanged = privacyControls.renderPermissionPrompt(state.permissionPrompt ?? null);
  const passwordChanged = powerControls.renderSavePasswordPrompt(state.savePasswordPrompt ?? null);
  const closeChanged = renderCloseConfirmDialog(state.closeWindowPrompt ?? null);
  const promptVisibilityChanged = permissionChanged || passwordChanged || closeChanged;
  if (state.activePopup === "downloads") {
    renderRecentDownloadsPopup(state.downloads);
  } else {
    lastRecentDownloadsKey = "";
  }
  if (state.activePage.kind === "downloads") {
    renderDownloadsHistoryPage(state.downloads);
  } else if (lastDownloadsPageKey) {
    lastDownloadsPageKey = "";
    downloadsPageGroups.replaceChildren();
  }
  if (state.activePage.kind === "history") {
    renderHistoryPage(state.history);
  } else if (renderedHistory) {
    renderedHistory = null;
    historyPageGroups.replaceChildren();
  }
  if (state.activePage.kind === "settings") {
    renderSettingsPage(state.preferences, state.shields);
    renderBrowserLayoutSettings(state);
    privacyControls.renderSettingsPrivacy(state.sitePermissions);
    powerControls.renderSettingsControls(state.preferences);
    if (previous?.activePage.kind !== "settings") {
      powerControls.onSettingsOpened();
    }
  }
  renderDownloadDetailsPopover(state.downloads);
  appLifecycle.onStateRendered(state);

  sidebarController.setOpen(state.sidebarOpen);
  popupController.setOpen(state.activePopup !== null);

  backBtn.disabled = nextInternal || !nav.canGoBack;
  forwardBtn.disabled = nextInternal || !nav.canGoForward;

  const isLoading = !nextInternal && nav.isLoading;
  const nextReloadSrc = isLoading ? stopIconUrl : reloadIconUrl;
  if (reloadIcon.getAttribute("src") !== nextReloadSrc) {
    reloadIcon.src = nextReloadSrc;
  }
  reloadBtn.disabled = nextInternal;
  reloadBtn.setAttribute("aria-label", isLoading ? "Stop loading" : "Reload");
  reloadBtn.title = nextInternal
    ? "Reload"
    : `${isLoading ? "Stop loading\n" : ""}Reload (Ctrl+R)\nForce Reload (Ctrl+Shift+R)`;
  if (nextInternal || isLoading) {
    reloadBtn.removeAttribute("aria-keyshortcuts");
  } else {
    reloadBtn.setAttribute("aria-keyshortcuts", "Control+R");
  }

  const authoritativeWeb = nextInternal ? null : resolveAuthoritativeWebIdentity(state);
  const effectiveSecurity = nextInternal ? "neutral" : (authoritativeWeb?.security ?? nav.security);
  const trustedAddress = authoritativeWeb
    ? formatTrustedAddressDisplay(authoritativeWeb.rawUrl)
    : null;

  omniboxPill.dataset.security = inlineInputError
    ? "input-error"
    : effectiveSecurity;
  omniboxPill.dataset.loading = String(isLoading);

  const address = addressDisplayFor(state, "display");
  if ((changedTab || changedWorkspace || !isEditingAddress) && addressInput.value !== address) {
    addressInput.value = address;
    addressInput.scrollLeft = 0;
  }
  addressInput.title = trustedAddress?.originDisplay || address;

  if (fullscreenExitHint) {
    const showFsHint = Boolean(state.fullscreen) && !nextInternal;
    fullscreenExitHint.hidden = !showFsHint;
    if (showFsHint && fullscreenExitOrigin) {
      fullscreenExitOrigin.textContent = trustedAddress?.originDisplay || address || "Full screen";
    }
  }

  renderConnectionBadge(
    effectiveSecurity,
    nextInternal ? null : nav.errorSummary,
    inlineInputError,
  );

  inspectorControls.render(state.inspector ?? null, state.viewport.width);
  const clampedProgress = Math.max(0, Math.min(1, nav.loadProgress));
  loadProgressBar.style.transform = `scaleX(${isLoading ? Math.max(0.08, clampedProgress) : 0})`;
  loadProgressBar.classList.toggle("is-visible", isLoading);

  if (
    toolsVisibilityChanged ||
    changedInternal ||
    popupMoved ||
    sidebarMoved ||
    findVisibilityChanged ||
    promptVisibilityChanged
  ) {
    alignBackdrop();
    syncChromeInput(changedInternal || findVisibilityChanged || promptVisibilityChanged);
  }
  tabLayout.render(state, changedWorkspace);
  tabSearch.render(state, changedWorkspace);
  if (tabGeometryChanged && !isTabDragging) syncChromeInput(uiScaleChanged);
  if (uiScaleChanged) requestAnimationFrame(() => {
    alignBackdrop();
    syncChromeInput(true);
  });
}

function focusAndSelectAddress(): void {
  closeAddressSuggestions();
  if (latestSnapshot && !isEditingAddress) {
    addressInput.value = addressDisplayFor(latestSnapshot, "edit");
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
  useAddressIconFallback(addressLeadingIcon);
  toggleTabNames.addEventListener("click", () => void runTabAction({ kind: "toggle-collapsed-tabs" }));
  newTabBtn.addEventListener("click", () => void runTabAction({ kind: "new" }));
  tabStrip.addEventListener("scroll", () => {
    tabHoverPreview.close();
    syncChromeInput();
  }, { passive: true });
  tabStrip.addEventListener("wheel", (event) => {
    if (event.ctrlKey || document.body.dataset.tabLayout !== "horizontal") return;
    if (tabStrip.scrollWidth <= tabStrip.clientWidth + 1) return;
    const delta = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY;
    if (!delta) return;
    event.preventDefault();
    tabStrip.scrollLeft += delta;
  }, { passive: false });
  document.addEventListener("pointerdown", () => tabHoverPreview.close(), true);
  document.addEventListener("keydown", () => tabHoverPreview.close(), true);
  document.addEventListener("contextmenu", () => tabHoverPreview.close(), true);
  window.addEventListener("blur", () => tabHoverPreview.close());
  newWorkspaceBtn.addEventListener("click", () => setCreatingWorkspace(true));
  newWorkspaceInput.addEventListener("input", () => {
    newWorkspaceIconPreview.innerHTML = workspaceIconSvg(
      inferWorkspaceIcon(newWorkspaceInput.value),
    );
  });
  newWorkspaceInput.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setCreatingWorkspace(false);
    }
  });
  newWorkspaceForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const name = newWorkspaceInput.value.trim();
    if (!name) {
      setCreatingWorkspace(false);
      return;
    }
    setCreatingWorkspace(false);
    await runWorkspaceAction({ kind: "create", name });
  });
  disposableModeBtn.addEventListener("click", () => {
    setCreatingWorkspace(false);
    closeWorkspaceDeleteConfirm();
    void runWorkspaceAction({ kind: "switch", id: null });
  });
  cancelDeleteWsBtn.addEventListener("click", () => closeWorkspaceDeleteConfirm());
  confirmDeleteWsBtn.addEventListener("click", () => {
    if (!pendingDeleteWorkspaceId) return;
    const id = pendingDeleteWorkspaceId;
    const moveTabsTo =
      !workspaceMoveWrap.hidden && workspaceMoveSelect.value ? workspaceMoveSelect.value : null;
    closeWorkspaceDeleteConfirm();
    void runWorkspaceAction({ kind: "remove", id, moveTabsTo });
  });
  for (const button of document.querySelectorAll<HTMLButtonElement>("[data-window-action]")) {
    button.addEventListener("click", () => {
      void invoke("window_action", { action: button.dataset.windowAction });
    });
  }
  const tabBrandMark = document.querySelector<HTMLElement>(".tab-brand-mark");
  if (tabBrandMark) {
    tabBrandMark.title = "Toggle toolbar (Alt+S or Ctrl+L)";
    tabBrandMark.addEventListener("click", () => {
      if (!latestSnapshot) return;
      if (latestSnapshot.toolsVisible || latestSnapshot.activeOverlay !== null) {
        resetAddressEditing(latestSnapshot);
        void invoke<ShellSnapshot>("dismiss_tools_outside")
          .then(render)
          .catch((err) => logDiagnosticError("dismiss_tools_outside failed", err));
      } else {
        void runTabAction({ kind: "focus-address" });
      }
    });
  }
  const handleWindowTitlebarDrag = (event: MouseEvent): void => {
    if (event.button !== 0) return;
    const target = event.target as HTMLElement | null;
    if (
      target &&
      target.closest(
        "button, input, textarea, select, a, .browser-tab, .tab-brand-mark, .window-controls, .inspector-header-controls, .private-indicator, .workspace-status",
      )
    ) {
      return;
    }
    event.preventDefault();
    if (event.detail === 2) {
      void invoke("window_action", { action: "maximize" });
    } else if (event.detail === 1) {
      void invoke("window_action", { action: "drag" });
    }
  };
  dragArea.addEventListener("mousedown", handleWindowTitlebarDrag);
  tabBarEl.addEventListener("mousedown", handleWindowTitlebarDrag);
  topRowEl.addEventListener("mousedown", (event) => {
    if (event.target === topRowEl) {
      handleWindowTitlebarDrag(event);
    }
  });
  const browserChromeEl = document.getElementById("browser-chrome");
  browserChromeEl?.addEventListener("mousedown", (event) => {
    if (event.target === browserChromeEl) {
      handleWindowTitlebarDrag(event);
    }
  });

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
      cancelPdfScrollRestore();
      pdfCurrentPage -= 1;
      updatePdfToolbar(activePdfPageCount);
      scrollToPdfPage(pdfCurrentPage);
      pdfSessionStore.save(
        latestSnapshot.activeTab,
        {
          path: latestSnapshot.activePage.path,
          page: pdfCurrentPage,
          scrollTop: pdfViewport.scrollTop,
          scrollLeft: pdfViewport.scrollLeft,
          pageOffsetRatio: 0,
          zoomPercent: pdfZoomPercent,
          viewportWidth: pdfViewport.clientWidth,
        },
        activePdfPageCount,
      );
      void renderPdfDocument(
        latestSnapshot.activeTab,
        latestSnapshot.activePage.path,
        latestSnapshot.activePage.filename,
        activePdfPageCount,
      );
    }
  });

  pdfNextPageBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    const maxNavPage = Math.max(1, Math.min(activePdfPageCount, MAX_PDF_RENDER_PAGES));
    if (pdfCurrentPage < maxNavPage) {
      cancelPdfScrollRestore();
      pdfCurrentPage += 1;
      updatePdfToolbar(activePdfPageCount);
      scrollToPdfPage(pdfCurrentPage);
      pdfSessionStore.save(
        latestSnapshot.activeTab,
        {
          path: latestSnapshot.activePage.path,
          page: pdfCurrentPage,
          scrollTop: pdfViewport.scrollTop,
          scrollLeft: pdfViewport.scrollLeft,
          pageOffsetRatio: 0,
          zoomPercent: pdfZoomPercent,
          viewportWidth: pdfViewport.clientWidth,
        },
        activePdfPageCount,
      );
      void renderPdfDocument(
        latestSnapshot.activeTab,
        latestSnapshot.activePage.path,
        latestSnapshot.activePage.filename,
        activePdfPageCount,
      );
    }
  });

  pdfZoomOutBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    applyPdfZoomValue(stepPdfZoom(pdfZoomPercent, "out"));
  });

  pdfZoomInBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    applyPdfZoomValue(stepPdfZoom(pdfZoomPercent, "in"));
  });

  pdfSaveCopyBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    void runSavePageAs();
  });

  pdfOpenExternalBtn.addEventListener("click", () => {
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
    void invoke("open_download_externally", { path: latestSnapshot.activePage.path });
  });

  const cancelRestoreOnManualScroll = () => {
    pdfProgrammaticScrolling = false;
    if (
      (pdfPendingRestore || pdfRestoringScroll) &&
      mountedPdfEntry &&
      mountedPdfEntry.container.slots.length > 0
    ) {
      cancelPdfScrollRestore();
    }
  };
  pdfViewport.addEventListener(
    "wheel",
    (event) => {
      if (event.ctrlKey) return;
      cancelRestoreOnManualScroll();
    },
    { passive: true },
  );
  pdfViewport.addEventListener("pointerdown", cancelRestoreOnManualScroll, { passive: true });
  pdfViewport.addEventListener(
    "touchstart",
    (event) => {
      if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
      if (event.touches.length === 2) {
        event.preventDefault();
        const [t1, t2] = [event.touches[0], event.touches[1]];
        pdfTouchPinchStartDist = Math.hypot(t2.clientX - t1.clientX, t2.clientY - t1.clientY);
        const midX = (t1.clientX + t2.clientX) / 2;
        const midY = (t1.clientY + t2.clientY) / 2;
        beginPdfPinch(midX, midY);
        return;
      }
      if (event.touches.length === 1) {
        cancelRestoreOnManualScroll();
      }
    },
    { passive: false },
  );
  pdfViewport.addEventListener(
    "touchmove",
    (event) => {
      if (
        pdfTouchPinchStartDist === null ||
        pdfTouchPinchStartDist <= 0 ||
        event.touches.length !== 2 ||
        !latestSnapshot ||
        latestSnapshot.activePage.kind !== "pdf-viewer"
      ) {
        return;
      }
      event.preventDefault();
      const [t1, t2] = [event.touches[0], event.touches[1]];
      const dist = Math.hypot(t2.clientX - t1.clientX, t2.clientY - t1.clientY);
      const midX = (t1.clientX + t2.clientX) / 2;
      const midY = (t1.clientY + t2.clientY) / 2;
      updatePdfPinch(dist / pdfTouchPinchStartDist, midX, midY);
    },
    { passive: false },
  );
  const finishTouchPinch = () => {
    if (pdfTouchPinchStartDist === null) return;
    pdfTouchPinchStartDist = null;
    endPdfPinch();
  };
  pdfViewport.addEventListener("touchend", (event) => {
    if (event.touches.length < 2) finishTouchPinch();
  });
  pdfViewport.addEventListener("touchcancel", () => finishTouchPinch());

  pdfViewport.addEventListener(
    "scroll",
    () => {
      if (pdfScrollRafId !== undefined) return;
      pdfScrollRafId = window.requestAnimationFrame(() => {
        pdfScrollRafId = undefined;
        if (!latestSnapshot || latestSnapshot.activePage.kind !== "pdf-viewer") return;
        if (pdfViewerStage.hidden || pdfViewport.clientHeight <= 0) return;
        if (pdfRestoringScroll || pdfPendingRestore || pdfProgrammaticScrolling) return;
        const container = mountedPdfEntry?.container.root ?? pdfPagesContainer;
        const visible = computeVisiblePdfPage(
          collectPdfFrameMetrics(container),
          pdfViewport.getBoundingClientRect().top,
          pdfViewport.clientHeight,
        );
        if (!visible) return;
        const pageChanged = visible.page !== pdfCurrentPage;
        if (pageChanged) {
          pdfCurrentPage = visible.page;
          updatePdfToolbar(activePdfPageCount);
        }
        pdfSessionStore.save(
          latestSnapshot.activeTab,
          {
            path: latestSnapshot.activePage.path,
            page: visible.page,
            scrollTop: pdfViewport.scrollTop,
            scrollLeft: pdfViewport.scrollLeft,
            pageOffsetRatio: visible.pageOffsetRatio,
            zoomPercent: pdfZoomPercent,
            viewportWidth: pdfViewport.clientWidth,
          },
          activePdfPageCount,
        );
        // Lazily sharpen newly visible pages when zoomed in or scrolled past initial window.
        if (mountedPdfEntry && pdfActivePinch === null) {
          const desiredDpi = computePdfRenderDpi(pdfZoomPercent, window.devicePixelRatio || 1);
          const windowPages = computePdfVisibleWindowOrder(
            Math.min(activePdfPageCount, MAX_PDF_RENDER_PAGES),
            visible.page,
            1,
          );
          const needsWindowUpgrade = windowPages.some((p) => {
            const slot = mountedPdfEntry?.container.slots[p - 1];
            return slot && slotNeedsPdfRender(slot, desiredDpi);
          });
          if (needsWindowUpgrade) {
            if (pdfScrollRerenderTimer !== undefined) {
              window.clearTimeout(pdfScrollRerenderTimer);
            }
            const tabId = latestSnapshot.activeTab;
            const { path, filename } = latestSnapshot.activePage;
            const pageCount = activePdfPageCount;
            pdfScrollRerenderTimer = window.setTimeout(() => {
              pdfScrollRerenderTimer = undefined;
              if (
                pdfActivePinch === null &&
                activePdfTabId === tabId &&
                activePdfPath === path &&
                !pdfViewerStage.hidden
              ) {
                void renderPdfDocument(tabId, path, filename, pageCount, true);
              }
            }, 140);
          }
        }
      });
    },
    { passive: true },
  );

  // Outside-click handling inside the unified shell:
  document.addEventListener("pointerdown", (event) => {
    if (
      !latestSnapshot ||
      wallpaperControls.isOpen() ||
      qrDialog.isOpen() ||
      privacyControls.isDeleteDataOpen() ||
      tabLayout.surface()
    ) {
      return;
    }
    const target = event.target as HTMLElement | null;
    if (!target) return;

    if (!omnibox.contains(target)) closeAddressSuggestions();

    const inDetails = Boolean(target.closest("#download-details-popup"));
    if (!downloadDetailsPopup.hidden && !inDetails) {
      closeDownloadDetails();
    }

    const inPopup = Boolean(target.closest("#popup-panel"));
    const inSidebar = Boolean(target.closest("#nimble-sidebar-drawer"));
    const inTopRow = Boolean(target.closest("#top-row"));
    const inTabBar = Boolean(target.closest(".tab-bar"));
    const onWallpaperTrigger = Boolean(target.closest("#btn-choose-wallpaper"));
    const inPermissionPrompt = Boolean(target.closest("#permission-prompt"));
    const inSavePasswordPrompt = Boolean(target.closest("#save-password-prompt"));
    const onAutofillBtn = Boolean(target.closest("#btn-autofill"));
    if (powerControls.isPasswordModalOpen() && !inSavePasswordPrompt && !onAutofillBtn) {
      powerControls.closePasswordPopover();
    }
    const inFindBar = Boolean(target.closest("#find-bar"));
    const inExtensionHost = Boolean(target.closest("#extension-overlay-host"));
    const inDefaultBrowserCard = Boolean(target.closest("#default-browser-card"));
    const inOpenDialog = Boolean(target.closest("dialog[open]"));
    const inOverlayTrigger = Boolean(
      target.closest("#btn-site-info") ||
        target.closest("#connection-badge.is-clickable") ||
        target.closest("#btn-shields") ||
        target.closest("#btn-downloads") ||
        target.closest("#btn-extensions") ||
        target.closest("#btn-menu") ||
        target.closest("#btn-sidebar-toggle"),
    );

    const outsideFloatingChrome =
      !inTopRow &&
      !inTabBar &&
      !inSidebar &&
      !inPopup &&
      !inDetails &&
      !onWallpaperTrigger &&
      !inPermissionPrompt &&
      !inSavePasswordPrompt &&
      !inFindBar &&
      !inExtensionHost &&
      !inDefaultBrowserCard &&
      !inOpenDialog;

    if (outsideFloatingChrome) {
      const dockedNow =
        isDockedBrowserLayout(latestSnapshot.browserLayout, Boolean(latestSnapshot.appMode)) &&
        !latestSnapshot.fullscreen;
      if ((!dockedNow && latestSnapshot.toolsVisible) || latestSnapshot.activeOverlay !== null) {
        const returnFocusToWeb = !isInternalPage(latestSnapshot.activePage);
        resetAddressEditing(latestSnapshot);
        void invoke<ShellSnapshot>("dismiss_tools_outside")
          .then((next) => {
            render(next);
            if (returnFocusToWeb) {
              void invoke("focus_content").catch(() => {});
            }
          })
          .catch((err) => logDiagnosticError("dismiss_tools_outside failed", err));
      } else if (isEditingAddress) {
        resetAddressEditing(latestSnapshot);
      }
      return;
    }

    if (
      latestSnapshot.activePopup &&
      !inPopup &&
      !inDetails &&
      !inPermissionPrompt &&
      !inSavePasswordPrompt &&
      !inOverlayTrigger
    ) {
      void invoke<ShellSnapshot>("dismiss_popup_outside").then(render);
    }
  });

  const currentWebview = getCurrentWebview();

  let queuedShellState: ShellSnapshot | null = null;
  let shellStateRaf = 0;
  const flushPendingShellState = (): void => {
    if (shellStateRaf !== 0) {
      window.cancelAnimationFrame(shellStateRaf);
      shellStateRaf = 0;
    }
    const next = queuedShellState;
    queuedShellState = null;
    if (next && (!latestSnapshot || next.revision >= latestSnapshot.revision)) {
      render(next);
    }
  };
  await currentWebview.listen<ShellSnapshot>("shell:state", (event) => {
    const payload = event.payload;
    if (!payload) return;
    if (latestSnapshot && payload.revision <= latestSnapshot.revision) return;
    if (queuedShellState && payload.revision < queuedShellState.revision) return;
    queuedShellState = payload;
    // Keyboard/native switches should paint the new highlight with the new view.
    if (latestSnapshot && payload.activeTab !== latestSnapshot.activeTab) {
      flushPendingShellState();
      return;
    }
    if (shellStateRaf === 0) {
      shellStateRaf = window.requestAnimationFrame(flushPendingShellState);
    }
  });

  await currentWebview.listen<{ active: boolean; insertIndex: number | null }>(
    "shell:tab-drop-target",
    (event) => {
      const { active, insertIndex } = event.payload;
      tabBarEl.classList.toggle("is-drop-target", active);
      if (!active || insertIndex === null) {
        tabDropMarker.hidden = true;
        tabDetachIndicator.hidden = true;
        return;
      }
      const tabNodes = Array.from(tabStrip.querySelectorAll<HTMLElement>(".browser-tab"));
      const vertical = latestSnapshot?.preferences.verticalTabs;
      const start = (node: HTMLElement) => vertical ? node.offsetTop : node.offsetLeft;
      const size = (node: HTMLElement) => vertical ? node.offsetHeight : node.offsetWidth;
      const node = tabNodes[Math.min(insertIndex, tabNodes.length - 1)];
      const marker = node ? start(node) + (insertIndex >= tabNodes.length ? size(node) + 1 : -2) : 4;
      tabDropMarker.style.setProperty("--drop-marker-offset", `${Math.max(2, marker)}px`);
      tabDropMarker.hidden = false;
      tabDetachIndicator.textContent = "Drop tab here";
      tabDetachIndicator.hidden = false;
    },
  );

  await currentWebview.listen<{ active: boolean; side: string | null; hasPeerWindow?: boolean }>(
    "shell:tab-tear-preview",
    (event) => {
      const { active, side, hasPeerWindow } = event.payload;
      if (active && side) {
        tabDetachIndicator.textContent = hasPeerWindow
          ? "⇄ Move to other window"
          : side === "left"
            ? "↖ Open window on left"
            : "↗ Open window on right";
        tabDetachIndicator.hidden = false;
      } else if (!tabBarEl.classList.contains("is-drop-target")) {
        tabDetachIndicator.hidden = true;
      }
    },
  );

  await currentWebview.listen<number>("shell:tab-hover-dismiss", (event) => {
    tabHoverPreview.dismissNative(event.payload);
  });

  await currentWebview.listen("shell:tab-drag-ended", () => {
    for (const item of tabItems.values()) {
      item.classList.remove("is-native-dragging");
    }
    tabBarEl.classList.remove("is-drop-target");
    tabDropMarker.hidden = true;
    tabDetachIndicator.hidden = true;
  });

  await currentWebview.listen<{ text: string }>("shell:translate-selection", (event) => {
    if (event.payload?.text) {
      powerControls.openTranslateSelection(event.payload.text);
    }
  });

  await currentWebview.listen<NativePdfZoomEvent>("shell:pdf-zoom", (event) => {
    if (event.payload) {
      handleNativePdfZoomEvent(event.payload);
    }
  });

  await currentWebview.listen<{ active: boolean }>("shell:file-drop-preview", (event) => {
    if (event.payload?.active) {
      tabDetachIndicator.textContent = "Drop file to open";
      tabDetachIndicator.hidden = false;
    } else if (!tabBarEl.classList.contains("is-drop-target")) {
      tabDetachIndicator.hidden = true;
    }
  });

  await currentWebview.listen<{ message: string }>("shell:toast", (event) => {
    if (event.payload?.message) {
      showShellToast(event.payload.message);
    }
  });

  await currentWebview.listen<{ buffer: string }>("shell:tab-switch-hud", (event) => {
    updateTabSwitchHud(event.payload?.buffer ?? "");
  });

  await currentWebview.listen<FocusDirective>("shell:focus", (event) => {
    flushPendingShellState();
    if (event.payload.target === "task-manager") {
      powerControls.openTaskManager();
      return;
    }
    if (event.payload.target === "copy-address-qr") {
      void copyAddressAsQr();
      return;
    }
    if (event.payload.target === "copy-page-qr") {
      void copyUrlAsQr("");
      return;
    }
    if (event.payload.target === "save-page-as") {
      void runSavePageAs();
      return;
    }
    if (event.payload.target === "delete-browsing-data") {
      privacyControls.openDeleteDataDialog();
      return;
    }
    if (event.payload.target === "ext:bettermarks:toggle") {
      extensionHost.toggleExtension(BETTERMARKS_EXTENSION_ID);
      return;
    }
    if (event.payload.target === "ext:bettermarks:categorize") {
      void extensionHost.triggerCategorizeCurrentTab();
      return;
    }
    if (event.payload.target === "ext:bettermarks:bookmark-all") {
      void extensionHost.triggerBookmarkAllTabs();
      return;
    }
    if (event.payload.target === "tab-search") {
      if (privacyControls.isDeleteDataOpen()) privacyControls.closeDeleteDataDialog();
      tabSearch.toggle();
      return;
    }
    if (
      extensionHost.isOpen() ||
      tabLayout.surface() ||
      tabSearch.isOpen() ||
      privacyControls.isDeleteDataOpen()
    ) {
      return;
    }
    switch (event.payload.target) {
      case "sidebar-toggle":
        sidebarToggleBtn.focus();
        break;
      case "sidebar-drawer":
        sidebarDrawerEl.focus({ preventScroll: true });
        break;
      case "popup-panel":
        if (latestSnapshot?.activePopup === "menu") {
          menuNewTabBtn.focus({ preventScroll: true });
        } else {
          popupPanelEl.focus({ preventScroll: true });
        }
        break;
      case "site-info-btn":
        privacyControls.siteInfoBtn.focus();
        break;
      case "shields-btn":
        shieldsBtn.focus();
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
      case "find-input":
        focusFindInput();
        break;
      default:
        break;
    }
  });

  sidebarToggleBtn.addEventListener("click", () => void triggerOverlay("sidebar"));
  privacyControls.siteInfoBtn.addEventListener("click", () => void triggerOverlay("site-info"));
  connectionBadge.addEventListener("click", () => {
    if (connectionBadge.classList.contains("is-clickable")) {
      void triggerOverlay("site-info");
    }
  });
  shieldsBtn.addEventListener("click", () => void triggerOverlay("shields"));
  downloadsBtn.addEventListener("click", () => void triggerOverlay("downloads"));
  extensionsBtn.addEventListener("click", () => void triggerOverlay("extensions"));
  menuBtn.addEventListener("click", () => void triggerOverlay("menu"));

  // Nimble Shields popup controls
  shieldsSiteToggle.addEventListener("click", () => {
    const enabled = shieldsSiteToggle.getAttribute("aria-checked") === "true";
    void patchSiteShields({ enabled: !enabled });
  });
  for (const btn of viewShields.querySelectorAll<HTMLButtonElement>("[data-site-shields-level]")) {
    btn.addEventListener("click", () => {
      const level = btn.dataset.siteShieldsLevel as BlockingLevel;
      void patchSiteShields({ level });
    });
  }
  shieldsHttpsToggle.addEventListener("click", () => {
    const on = shieldsHttpsToggle.getAttribute("aria-checked") === "true";
    void patchSiteShields({ httpsUpgrade: !on });
  });
  shieldsScriptsToggle.addEventListener("click", () => {
    const on = shieldsScriptsToggle.getAttribute("aria-checked") === "true";
    void patchSiteShields({ blockScripts: !on });
  });
  shieldsCookiesToggle.addEventListener("click", () => {
    const on = shieldsCookiesToggle.getAttribute("aria-checked") === "true";
    void patchSiteShields({ blockThirdPartyCookies: !on });
  });
  shieldsSettingsBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("open_settings_tab");
    render(next);
    powerControls.selectSettingsCategory("shields");
  });

  // Quick Settings dropdown actions (M3)
  menuPrivateBtn.addEventListener("click", () => {
    void invoke("window_action", { action: "new-private" }).catch((err) =>
      logDiagnosticError("window_action(new-private) failed", err),
    );
  });

  privateCookieSwitch.addEventListener("click", async () => {
    const blocked = privateCookieSwitch.getAttribute("aria-checked") === "true";
    privateCookieSwitch.disabled = true;
    privateCookieStatus.hidden = true;
    try {
      await invoke("window_action", {
        action: blocked ? "allow-private-third-party-cookies" : "block-private-third-party-cookies",
      });
    } catch {
      privateCookieStatus.textContent = "Couldn’t change the cookie setting. Try again.";
      privateCookieStatus.hidden = false;
    } finally {
      privateCookieSwitch.disabled = false;
    }
  });

  menuNewTabBtn.addEventListener("click", () => void runTabAction({ kind: "new" }));
  menuWorkspacesBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("toggle_overlay", { overlay: "sidebar" });
    render(next);
  });
  menuExtensionsBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("toggle_overlay", { overlay: "extensions" });
    render(next);
  });
  menuDownloadsBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("open_downloads_tab");
    render(next);
  });
  menuHistoryBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("open_history_tab");
    render(next);
  });
  menuDeleteDataBtn.addEventListener("click", () => {
    privacyControls.openDeleteDataDialog();
  });
  zoomOutBtn.addEventListener("click", () => void runZoom("out"));
  zoomResetBtn.addEventListener("click", () => void runZoom("reset"));
  zoomInBtn.addEventListener("click", () => void runZoom("in"));
  async function copyAddressAsQr(): Promise<void> {
    const start = addressInput.selectionStart ?? 0;
    const end = addressInput.selectionEnd ?? 0;
    const selected = start !== end ? addressInput.value.slice(start, end).trim() : "";
    const candidate = selected || addressInput.value.trim();
    try {
      await invoke<string>("copy_url_as_qr_to_clipboard", { url: candidate });
      showShellToast("QR image copied to clipboard — ready to paste");
    } catch (err) {
      showShellToast(String(err));
    }
  }

  async function runSavePageAs(): Promise<void> {
    try {
      const savedPath = await invoke<string | null>("save_page_as");
      if (savedPath) {
        showShellToast(
          latestSnapshot?.activePage.kind === "pdf-viewer" ? "PDF saved" : "Page saved",
        );
      }
    } catch (err) {
      showShellToast(String(err));
    }
  }

  function openWebappDialog(): void {
    const nav = latestSnapshot?.navigation;
    if (!latestSnapshot || latestSnapshot.activePage.kind !== "web" || !nav?.url) return;
    if (tabSearch.isOpen()) tabSearch.close(false);
    if (latestSnapshot.toolsVisible || latestSnapshot.activeOverlay) {
      void invoke<ShellSnapshot>("dismiss_tools_outside").then(render).catch(() => {});
    }
    webappNameInput.value = nav.title?.trim() || "Nimble Web App";
    chkWebappStandalone.checked = true;
    chkWebappDesktop.checked = true;
    webappStatus.hidden = true;
    webappStatus.textContent = "";
    confirmWebappBtn.disabled = false;
    if (!webappDialog.open) webappDialog.showModal();
    syncChromeInput(true);
    webappNameInput.select();
  }

  pageQrBtn.addEventListener("click", () => {
    void invoke<ShellSnapshot>("open_page_qr_dialog").then(render).catch((err) => showShellToast(String(err)));
  });
  fullscreenBtn.addEventListener("click", () => {
    void invoke("window_action", { action: "toggle-fullscreen" }).catch((err) =>
      logDiagnosticError("window_action(toggle-fullscreen) failed", err),
    );
  });
  reloadEndedTabBtn.addEventListener("click", async () => {
    try {
      const next = await invoke<ShellSnapshot>("reload_or_stop");
      render(next);
    } catch (err) {
      logDiagnosticError("reload_or_stop failed", err);
    }
  });
  menuSavePageBtn.addEventListener("click", () => {
    void invoke<ShellSnapshot>("dismiss_active_overlay").then(render).catch(() => {});
    void runSavePageAs();
  });
  menuPageQrBtn.addEventListener("click", () => {
    void invoke<ShellSnapshot>("open_page_qr_dialog").then(render).catch((err) => showShellToast(String(err)));
  });
  menuWebappBtn.addEventListener("click", () => openWebappDialog());
  menuTaskManagerBtn.addEventListener("click", () => powerControls.openTaskManager());

  closeWebappBtn.addEventListener("click", () => webappDialog.close());
  cancelWebappBtn.addEventListener("click", () => webappDialog.close());
  webappDialog.addEventListener("click", (event) => {
    if (isBackdropClick(webappDialog, event)) webappDialog.close();
  });
  webappDialog.addEventListener("close", () => {
    alignBackdrop();
    syncChromeInput(true);
    if (latestSnapshot?.activePage.kind === "web") {
      void invoke("focus_content").catch(() => {});
    }
  });
  closeConfirmCancelBtn.addEventListener("click", () => {
    void submitCloseConfirmResponse(false);
  });
  closeConfirmOkBtn.addEventListener("click", () => {
    void submitCloseConfirmResponse(true);
  });
  closeConfirmDialog.addEventListener("keydown", (event) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      const button = event.key === "ArrowLeft" ? closeConfirmCancelBtn : closeConfirmOkBtn;
      if (button.disabled) return;
      event.preventDefault();
      button.focus({ preventScroll: true });
      return;
    }
    if (
      event.key === "Enter" &&
      !pendingLayoutRestartConfirm &&
      document.activeElement !== closeConfirmCancelBtn &&
      document.activeElement !== closeConfirmOkBtn &&
      !closeConfirmOkBtn.disabled
    ) {
      event.preventDefault();
      void submitCloseConfirmResponse(true);
    }
  });
  window.addEventListener("focus", () => {
    if (
      closeConfirmDialog.open &&
      !pendingLayoutRestartConfirm &&
      document.activeElement !== closeConfirmCancelBtn &&
      document.activeElement !== closeConfirmOkBtn &&
      document.activeElement !== closeConfirmDontAsk &&
      !closeConfirmOkBtn.disabled
    ) {
      closeConfirmOkBtn.focus({ preventScroll: true });
    }
  });
  closeConfirmDialog.addEventListener("click", (event) => {
    if (isBackdropClick(closeConfirmDialog, event)) {
      const closeBtn = document.querySelector<HTMLElement>('[data-window-action="close"]');
      if (closeBtn) {
        const rect = closeBtn.getBoundingClientRect();
        if (
          event.clientX >= rect.left &&
          event.clientX <= rect.right &&
          event.clientY >= rect.top &&
          event.clientY <= rect.bottom
        ) {
          closeConfirmDontAsk.checked = false;
          void submitCloseConfirmResponse(true);
          return;
        }
      }
      void submitCloseConfirmResponse(false);
    }
  });
  closeConfirmDialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    void submitCloseConfirmResponse(false);
  });
  closeConfirmDialog.addEventListener("close", () => {
    alignBackdrop();
    syncChromeInput(true);
    if (latestSnapshot?.activePage.kind === "web") {
      void invoke("focus_content").catch(() => {});
    }
  });
  prefConfirmCloseTabsBtn.addEventListener("click", () => {
    const on = prefConfirmCloseTabsBtn.getAttribute("aria-checked") === "true";
    void patchPreferences({ confirmCloseMultipleTabs: !on });
  });
  const layoutPresetButtons = Array.from(
    browserLayoutGrid.querySelectorAll<HTMLButtonElement>("[data-pref-layout]"),
  );
  const selectLayoutDraft = (presetId: import("./types").BrowserLayout) => {
    if (browserLayoutSaving || latestSnapshot?.privateMode) return;
    browserLayoutDraft = presetId;
    browserLayoutError = "";
    if (latestSnapshot) renderBrowserLayoutSettings(latestSnapshot);
  };
  for (let idx = 0; idx < layoutPresetButtons.length; idx += 1) {
    const btn = layoutPresetButtons[idx];
    btn.addEventListener("click", () => {
      selectLayoutDraft(normalizeBrowserLayout(btn.dataset.prefLayout));
    });
    btn.addEventListener("keydown", (event) => {
      if (browserLayoutSaving || latestSnapshot?.privateMode) return;
      let nextIdx = -1;
      if (event.key === "ArrowRight" || event.key === "ArrowDown") {
        nextIdx = (idx + 1) % layoutPresetButtons.length;
      } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
        nextIdx = (idx - 1 + layoutPresetButtons.length) % layoutPresetButtons.length;
      } else if (event.key === "Home") {
        nextIdx = 0;
      } else if (event.key === "End") {
        nextIdx = layoutPresetButtons.length - 1;
      }
      if (nextIdx >= 0) {
        event.preventDefault();
        const targetBtn = layoutPresetButtons[nextIdx];
        selectLayoutDraft(normalizeBrowserLayout(targetBtn.dataset.prefLayout));
        targetBtn.focus();
      }
    });
  }
  saveBrowserLayoutBtn.addEventListener("click", () => {
    if (!latestSnapshot || browserLayoutSaving) return;
    const applied = normalizeBrowserLayout(
      latestSnapshot.browserLayout ?? latestSnapshot.preferences.browserLayout,
    );
    const target = browserLayoutDraft ?? applied;
    if (!canCommitBrowserLayout(applied, target, browserLayoutSaving)) return;
    void commitBrowserLayoutRestart(target);
  });
  retryBrowserLayoutBtn.addEventListener("click", () => {
    if (!latestSnapshot || browserLayoutSaving) return;
    const applied = normalizeBrowserLayout(
      latestSnapshot.browserLayout ?? latestSnapshot.preferences.browserLayout,
    );
    const target = browserLayoutDraft ?? applied;
    void commitBrowserLayoutRestart(target);
  });
  webappForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    confirmWebappBtn.disabled = true;
    webappStatus.hidden = true;
    try {
      await invoke<string>("create_webapp_shortcut", {
        request: {
          name: webappNameInput.value.trim(),
          standaloneWindow: chkWebappStandalone.checked,
          placeOnDesktop: chkWebappDesktop.checked,
        },
      });
      webappDialog.close();
      showShellToast("Desktop shortcut created");
    } catch (err) {
      webappStatus.textContent = String(err);
      webappStatus.hidden = false;
      confirmWebappBtn.disabled = false;
    }
  });

  menuInspectBtn.addEventListener("click", inspectorControls.toggleInspector);
  menuSettingsBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("open_settings_tab");
    render(next);
  });

  // Find-in-Page controls (M5)
  findInput.addEventListener("input", () => {
    void runFindAction({ kind: "search", query: findInput.value });
  });
  findInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      void runFindAction({ kind: event.shiftKey ? "previous" : "next" });
    } else if (event.key === "Escape") {
      event.preventDefault();
      void runFindAction({ kind: "close" });
    }
  });
  findPrevBtn.addEventListener("click", () => void runFindAction({ kind: "previous" }));
  findNextBtn.addEventListener("click", () => void runFindAction({ kind: "next" }));
  findCloseBtn.addEventListener("click", () => void runFindAction({ kind: "close" }));

  quickSettingsMenu.addEventListener("keydown", (event) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const focusables = Array.from(
      quickSettingsMenu.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"),
    ).filter((button) => button.offsetWidth > 0);
    if (focusables.length === 0) return;
    event.preventDefault();
    const currentIdx = focusables.indexOf(document.activeElement as HTMLButtonElement);
    const delta = event.key === "ArrowDown" ? 1 : -1;
    const nextIdx =
      currentIdx === -1
        ? delta > 0
          ? 0
          : focusables.length - 1
        : (currentIdx + delta + focusables.length) % focusables.length;
    focusables[nextIdx].focus();
  });

  // History page controls
  historySearchInput.addEventListener("input", () => {
    historySearchQuery = historySearchInput.value;
    if (latestSnapshot) {
      renderHistoryPage(latestSnapshot.history);
    }
  });
  clearHistoryBtn.addEventListener("click", () => {
    privacyControls.openDeleteDataDialog({ historyOnly: true });
  });

  // Settings page controls
  for (const button of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-control-style]")) {
    button.addEventListener("click", () => {
      void patchPreferences({ glassStyle: button.dataset.controlStyle as UserPreferences["glassStyle"] });
    });
  }
  if (glassContrastSlider) {
    glassContrastSlider.addEventListener("input", () => {
      applyGlassGradientContrast(Number(glassContrastSlider.value));
    });
    glassContrastSlider.addEventListener("change", () => {
      const contrast = Math.max(0, Math.min(200, Math.round(Number(glassContrastSlider.value))));
      applyGlassGradientContrast(contrast);
      void patchPreferences({ glassGradientContrast: contrast });
    });
  }
  if (resetGlassContrastBtn && glassContrastSlider) {
    resetGlassContrastBtn.addEventListener("click", () => {
      glassContrastSlider.value = String(DEFAULT_GLASS_GRADIENT_CONTRAST);
      applyGlassGradientContrast(DEFAULT_GLASS_GRADIENT_CONTRAST);
      void patchPreferences({ glassGradientContrast: DEFAULT_GLASS_GRADIENT_CONTRAST });
    });
  }
  uiScaleSelect.addEventListener("change", async () => {
    const percent = Number(uiScaleSelect.value);
    uiScaleSelect.disabled = true;
    uiScaleDropdown.sync();
    try {
      const saved = await patchPreferences({ uiScalePercent: percent });
      if (!saved && latestSnapshot) uiScaleSelect.value = String(latestSnapshot.preferences.uiScalePercent ?? 100);
    } finally {
      uiScaleSelect.disabled = false;
      uiScaleDropdown.sync();
    }
  });
  for (const [id, key] of [
    ["pref-prefer-dark-sites", "preferDarkSites"],
    ["pref-tab-hover-previews", "tabHoverPreviews"],
    ["pref-tab-hover-preview-memory", "tabHoverPreviewMemory"],
  ] as const) {
    const button = document.getElementById(id)!;
    button.addEventListener("click", () => {
      void patchPreferences({ [key]: button.getAttribute("aria-checked") !== "true" });
    });
  }
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-pref-appearance]")) {
    btn.addEventListener("click", () => {
      const value = btn.dataset.prefAppearance as AppearanceMode;
      void patchPreferences({ appearance: value });
    });
  }
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-pref-search]")) {
    btn.addEventListener("click", () => {
      const value = btn.dataset.prefSearch as SearchProvider;
      void patchPreferences({ searchProvider: value });
    });
  }
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-pref-startup]")) {
    btn.addEventListener("click", () => {
      const value = btn.dataset.prefStartup as StartupPreference;
      void patchPreferences({ startup: value });
    });
  }
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-pref-download]")) {
    btn.addEventListener("click", () => {
      const value = btn.dataset.prefDownload as DownloadBehavior;
      void patchPreferences({ downloadBehavior: value });
    });
  }
  settingsDlDirForm.addEventListener("submit", (event) => {
    event.preventDefault();
    void patchPreferences({ downloadDir: settingsDlDirInput.value.trim() });
  });
  resetDlDirBtn.addEventListener("click", () => {
    settingsDlDirInput.value = "";
    void patchPreferences({ downloadDir: "" });
  });

  // Settings: global Shields defaults & custom filter rules
  for (const btn of settingsPageStage.querySelectorAll<HTMLButtonElement>("[data-default-shields-level]")) {
    btn.addEventListener("click", () => {
      const level = btn.dataset.defaultShieldsLevel as BlockingLevel;
      void patchDefaultShields({ level });
    });
  }
  prefShieldsHttpsBtn.addEventListener("click", () => {
    const on = prefShieldsHttpsBtn.getAttribute("aria-checked") === "true";
    void patchDefaultShields({ httpsUpgrade: !on });
  });
  prefShields3pCookiesBtn.addEventListener("click", () => {
    const on = prefShields3pCookiesBtn.getAttribute("aria-checked") === "true";
    void patchDefaultShields({ blockThirdPartyCookies: !on });
  });
  prefShieldsScriptsBtn.addEventListener("click", () => {
    const on = prefShieldsScriptsBtn.getAttribute("aria-checked") === "true";
    void patchDefaultShields({ blockScripts: !on });
  });
  prefShieldsAutoUpdateBtn.addEventListener("click", async () => {
    const on = prefShieldsAutoUpdateBtn.getAttribute("aria-checked") === "true";
    try {
      const next = await invoke<ShellSnapshot>("set_shields_auto_update", { enabled: !on });
      render(next);
      flashSettingsSaved();
    } catch (err) {
      logDiagnosticWarn("set_shields_auto_update failed", err);
    }
  });
  updateFilterListsBtn.addEventListener("click", async () => {
    filterListsErrorEl.hidden = true;
    filterListsErrorEl.textContent = "";
    updateFilterListsBtn.disabled = true;
    const prevLabel = updateFilterListsBtn.textContent ?? "Update lists now";
    updateFilterListsBtn.textContent = "Updating…";
    try {
      const next = await invoke<ShellSnapshot>("update_shields_filter_lists");
      render(next);
      flashSettingsSaved("Filter lists refreshed");
    } catch (err) {
      filterListsErrorEl.hidden = false;
      filterListsErrorEl.textContent = String(err);
      logDiagnosticWarn("update_shields_filter_lists failed", err);
    } finally {
      updateFilterListsBtn.disabled = false;
      updateFilterListsBtn.textContent = prevLabel;
    }
  });
  customFiltersHelpBtn.addEventListener("click", () => {
    const nextOpen = Boolean(customFiltersGuide.hidden);
    customFiltersGuide.hidden = !nextOpen;
    customFiltersHelpBtn.setAttribute("aria-expanded", String(nextOpen));
    customFiltersHelpBtn.classList.toggle("is-active", nextOpen);
  });
  insertExampleFiltersBtn.addEventListener("click", () => {
    const sample = [
      "! Block an ad domain and subdomains",
      "||ads.example.com^",
      "! Hide sponsored banners on all sites",
      "##.sponsored-banner",
      "! Allowlist a trusted site",
      "@@||trusted-site.com^",
    ].join("\n");
    const existing = settingsCustomFiltersInput.value.trim();
    settingsCustomFiltersInput.value = existing ? `${existing}\n\n${sample}` : sample;
    settingsCustomFiltersInput.focus();
  });
  settingsCustomFiltersForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    settingsCustomFiltersError.hidden = true;
    settingsCustomFiltersError.textContent = "";
    try {
      const next = await invoke<ShellSnapshot>("update_shields_custom_rules", {
        rules: settingsCustomFiltersInput.value,
      });
      render(next);
      flashSettingsSaved("Filters compiled");
    } catch (err) {
      settingsCustomFiltersError.hidden = false;
      settingsCustomFiltersError.textContent = String(err);
    }
  });

  const openLegalDocTab = async (doc: "privacy-policy" | "legal-terms") => {
    try {
      const next = await invoke<ShellSnapshot>("open_legal_tab", { doc });
      render(next);
    } catch (err) {
      showShellToast(String(err));
    }
  };
  openPrivacyPolicyBtn.addEventListener("click", () => {
    void openLegalDocTab("privacy-policy");
  });
  openLegalTermsBtn.addEventListener("click", () => {
    void openLegalDocTab("legal-terms");
  });
  for (const btn of document.querySelectorAll<HTMLButtonElement>("[data-open-legal]")) {
    btn.addEventListener("click", () => {
      const target = btn.dataset.openLegal === "terms" ? "legal-terms" : "privacy-policy";
      void openLegalDocTab(target);
    });
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>("[data-copy-email]")) {
    btn.addEventListener("click", async () => {
      const email = btn.dataset.copyEmail ?? "";
      if (!email) return;
      try {
        await invoke("copy_plain_text", { text: email });
        showShellToast(`Copied ${email}`);
      } catch {
        try {
          await navigator.clipboard.writeText(email);
          showShellToast(`Copied ${email}`);
        } catch {
          showShellToast(email);
        }
      }
    });
  }

  backBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("navigate_back");
    render(next);
  });

  forwardBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("navigate_forward");
    render(next);
  });

  reloadBtn.addEventListener("click", async (event) => {
    const next = event.shiftKey
      ? await invoke<ShellSnapshot>("reload_tab", { tabId: null, bypassCache: true })
      : await invoke<ShellSnapshot>("reload_or_stop");
    render(next);
  });

  addressInput.addEventListener("focus", () => {
    isEditingAddress = true;
    omniboxPill.classList.add("is-focused");
    pageQrBtn.hidden = true;
    if (latestSnapshot) {
      addressInput.value = addressDisplayFor(latestSnapshot, "edit");
      privacyControls.renderSiteInfoTrigger(latestSnapshot);
    }
    addressInput.select();
  });

  exitFullscreenBtn?.addEventListener("click", async () => {
    try {
      const next = await invoke<ShellSnapshot>("window_action", { action: "toggle-fullscreen" });
      render(next);
    } catch (err) {
      logDiagnosticWarn("exit fullscreen failed", err);
    }
  });

  addressInput.addEventListener("input", (event) => {
    clearInlineAutocomplete(false);
    const inputType = event instanceof InputEvent ? event.inputType : "";
    const isForwardInsert =
      inputType === "insertText" || inputType === "insertCompositionText";
    const caretAtEnd =
      addressInput.selectionStart === addressInput.value.length &&
      addressInput.selectionEnd === addressInput.value.length;
    addressAllowInlineAutocomplete =
      isForwardInsert && caretAtEnd && addressInput.value.trim().length > 0;
    addressTypedPrefix = addressInput.value;

    if (inlineInputError) {
      inlineInputError = null;
      if (latestSnapshot) {
        render(latestSnapshot);
      }
    }
    if (!(event instanceof InputEvent && event.isComposing) && addressCompositionStartValue === null) {
      void queryAddressSuggestions();
    }
  });

  addressInput.addEventListener("compositionstart", () => {
    addressCompositionStartValue = addressInput.value;
    addressAllowInlineAutocomplete = false;
    closeAddressSuggestions();
  });

  addressInput.addEventListener("compositionend", () => {
    const startValue = addressCompositionStartValue;
    addressCompositionStartValue = null;
    if (startValue !== null && addressInput.value !== startValue) void queryAddressSuggestions();
  });

  addressInput.addEventListener("keydown", (event) => {
    if (event.isComposing || addressCompositionStartValue !== null) {
      if (event.key === "Escape") event.stopPropagation();
      return;
    }
    if (
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.shiftKey &&
      (event.key === "ArrowRight" || event.key === "End" || event.key === "Tab") &&
      hasActiveInlineAutocomplete()
    ) {
      event.preventDefault();
      acceptInlineAutocomplete();
      return;
    }
    if (addressSuggestions.hidden) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      clearInlineAutocomplete(true);
      closeAddressSuggestions();
      return;
    }
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      clearInlineAutocomplete(false);
      addressAllowInlineAutocomplete = false;
      const count = addressSuggestionItems.length;
      if (count === 0) return;
      const next = event.key === "ArrowDown"
        ? (activeAddressSuggestion + 1) % count
        : activeAddressSuggestion <= 0 ? count - 1 : activeAddressSuggestion - 1;
      selectAddressSuggestion(next);
      const chosen = addressSuggestionItems[next];
      if (chosen) {
        const preview = chosen.searchQuery ?? chosen.displayUrl ?? chosen.url ?? addressTypedPrefix;
        addressInput.value = preview;
        addressInput.setSelectionRange(preview.length, preview.length);
      }
    }
  });

  addressInput.addEventListener("blur", () => {
    clearInlineAutocomplete(false);
    addressAllowInlineAutocomplete = false;
    closeAddressSuggestions();
    addressCompositionStartValue = null;
    isEditingAddress = false;
    inlineInputError = null;
    omniboxPill.classList.remove("is-focused");
    if (latestSnapshot) {
      addressInput.value = addressDisplayFor(latestSnapshot, "display");
      addressInput.scrollLeft = 0;
      render(latestSnapshot);
    }
  });

  addressSuggestions.addEventListener("mousedown", (event) => {
    if (event.button === 0 && (event.target as Element).closest(".address-suggestion")) {
      // Keep the combobox focused until the click can activate the option.
      event.preventDefault();
    }
  });

  addressForm.addEventListener("submit", (event) => {
    event.preventDefault();
    if (addressCompositionStartValue === null) {
      void submitAddress(addressSuggestionItems[activeAddressSuggestion]);
    }
  });

  let platformInfo: PlatformInfo = {
    os: "linux",
    arch: "x86_64",
    primaryModifier: "Ctrl",
    supportsDockedInspector: true,
    supportsNativeGlass: false,
  };
  const isPrimaryMod = (e: KeyboardEvent): boolean =>
    platformInfo.os === "macos" ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;

  window.addEventListener("keydown", async (event) => {
    if (extensionHost.isOpen() || powerControls.isRecordingShortcut()) {
      return;
    }
    const primaryMod = isPrimaryMod(event);
    const customShortcuts = latestSnapshot?.preferences.customShortcuts;
    const os = platformInfo.os;
    const matchesAction = (action: BrowserShortcutActionId): boolean =>
      matchesBrowserShortcut(event, getEffectiveShortcut(customShortcuts, action, os), os);

    // Floating browser controls shortcut (Alt+S on Windows/Linux, Cmd+S on macOS).
    // Checked before save-page-as so Cmd+S on macOS reliably toggles floating controls.
    if (matchesFloatingControlsShortcut(event, os)) {
      event.preventDefault();
      if (event.repeat) return;
      if (
        wallpaperControls.isOpen() ||
        qrDialog.isOpen() ||
        webappDialog.open ||
        closeConfirmDialog.open ||
        privacyControls.isDeleteDataOpen() ||
        powerControls.isTaskManagerOpen() ||
        powerControls.isTranslateOpen() ||
        appLifecycle.isSetupGuideOpen() ||
        appLifecycle.isUninstallModalOpen() ||
        tabLayout.surface()
      ) {
        return;
      }
      const isDockedActive =
        document.documentElement.dataset.dockedChrome === "true" &&
        !latestSnapshot?.fullscreen;
      if (latestSnapshot?.toolsVisible && !isDockedActive) {
        const next = await invoke<ShellSnapshot>("dismiss_tools_outside");
        render(next);
      } else {
        await runTabAction({ kind: "focus-address" });
      }
      return;
    }

    if (matchesAction("task-manager")) {
      event.preventDefault();
      powerControls.openTaskManager();
      return;
    }
    if (
      matchesAction("toggle-fullscreen") ||
      (!isShortcutCustomized(customShortcuts, "toggle-fullscreen", os) &&
        event.altKey &&
        !event.ctrlKey &&
        !event.shiftKey &&
        !event.metaKey &&
        (event.key === "f" || event.key === "F"))
    ) {
      event.preventDefault();
      if (event.repeat) return;
      void invoke("window_action", { action: "toggle-fullscreen" }).catch((err) =>
        logDiagnosticError("window_action(toggle-fullscreen) failed", err),
      );
      return;
    }
    if (matchesAction("save-page-as")) {
      event.preventDefault();
      void runSavePageAs();
      return;
    }
    if (matchesAction("delete-browsing-data")) {
      event.preventDefault();
      privacyControls.openDeleteDataDialog();
      return;
    }
    if (
      wallpaperControls.isOpen() ||
      qrDialog.isOpen() ||
      webappDialog.open ||
      closeConfirmDialog.open ||
      privacyControls.isDeleteDataOpen() ||
      powerControls.isTaskManagerOpen() ||
      powerControls.isTranslateOpen() ||
      tabLayout.surface()
    ) {
      return;
    }

    // On Windows & macOS, dispatch default BetterMarks shortcuts when the shell has focus.
    if (os !== "linux" && primaryMod && event.shiftKey && !event.altKey) {
      const lowerKey = event.key.toLowerCase();
      if (lowerKey === "b") {
        event.preventDefault();
        extensionHost.toggleExtension(BETTERMARKS_EXTENSION_ID);
        return;
      }
      if (lowerKey === "s") {
        event.preventDefault();
        void extensionHost.triggerCategorizeCurrentTab();
        return;
      }
      if (lowerKey === "a") {
        event.preventDefault();
        void extensionHost.triggerBookmarkAllTabs();
        return;
      }
    }

    const activeEl = document.activeElement as HTMLElement | null;
    const isEditingShellText = Boolean(
      activeEl &&
        (activeEl.tagName === "INPUT" ||
          activeEl.tagName === "TEXTAREA" ||
          activeEl.isContentEditable),
    );

    // Undo the most recent manual tab width resize immediately afterward with Ctrl+Z / Cmd+Z.
    if (
      !isEditingShellText &&
      primaryMod &&
      !event.shiftKey &&
      !event.altKey &&
      event.key.toLowerCase() === "z" &&
      tabWidthStore.hasPendingUndo()
    ) {
      event.preventDefault();
      if (event.repeat) return;
      const reverted = tabWidthStore.undoLastResize();
      if (reverted) {
        const node = tabItems.get(reverted.tabId);
        if (node) {
          applyTabCustomWidth(node, reverted.tabId, node.classList.contains("is-pinned"));
        }
        showShellToast("Tab width reverted");
      }
      return;
    }

    // Easier tab switching: Ctrl+1..9 and multi-digit Ctrl+1 0, Ctrl+1 1, ... for 10+ tabs.
    // Leading Ctrl+0 is ignored when no prefix is buffered so zoom-reset (Ctrl+0) still works.
    if (primaryMod && !event.shiftKey && !event.altKey) {
      const digit = extractShortcutDigit(event);
      if (digit !== null && (tabSwitchChord.hasPending() || digit !== 0)) {
        const tabCount = latestSnapshot?.tabs.length ?? 0;
        if (tabCount > 0) {
          event.preventDefault();
          if (event.repeat) return;
          if (tabSwitchChordTimer) {
            window.clearTimeout(tabSwitchChordTimer);
            tabSwitchChordTimer = 0;
          }
          const outcome = tabSwitchChord.pushDigit(digit, tabCount);
          if (outcome.status === "commit") {
            updateTabSwitchHud("");
            selectTabByOneBasedIndex(outcome.tabIndex);
          } else if (outcome.status === "pending") {
            updateTabSwitchHud(outcome.buffer);
            tabSwitchChordTimer = window.setTimeout(() => {
              tabSwitchChordTimer = 0;
              flushTabSwitchChord();
            }, TAB_SWITCH_CHORD_TIMEOUT_MS);
          } else {
            updateTabSwitchHud("");
          }
          return;
        }
      }
    }
    if (tabSwitchChord.hasPending() && event.key !== "Control" && event.key !== "Meta") {
      clearTabSwitchChord();
    }
    const navBackShortcut =
      (!isEditingShellText && matchesAction("navigate-back")) ||
      (!isShortcutCustomized(customShortcuts, "navigate-back", os) &&
        (((os === "windows" || os === "linux") &&
          event.altKey &&
          !event.ctrlKey &&
          !event.metaKey &&
          !event.shiftKey &&
          event.key === "ArrowLeft") ||
          (os === "macos" && primaryMod && !event.altKey && !event.shiftKey && event.key === "[")));
    if (latestSnapshot?.activePage.kind === "web" && navBackShortcut) {
      event.preventDefault();
      if (event.repeat) return;
      void invoke<ShellSnapshot>("navigate_back")
        .then(render)
        .catch((err) => logDiagnosticError("navigate_back failed", err));
      return;
    }

    const navForwardShortcut =
      (!isEditingShellText && matchesAction("navigate-forward")) ||
      (!isShortcutCustomized(customShortcuts, "navigate-forward", os) &&
        (((os === "windows" || os === "linux") &&
          event.altKey &&
          !event.ctrlKey &&
          !event.metaKey &&
          !event.shiftKey &&
          event.key === "ArrowRight") ||
          (os === "macos" && primaryMod && !event.altKey && !event.shiftKey && event.key === "]")));
    if (latestSnapshot?.activePage.kind === "web" && navForwardShortcut) {
      event.preventDefault();
      if (event.repeat) return;
      void invoke<ShellSnapshot>("navigate_forward")
        .then(render)
        .catch((err) => logDiagnosticError("navigate_forward failed", err));
      return;
    }

    if (matchesAction("new-private-window")) {
      event.preventDefault();
      void invoke("window_action", { action: "new-private" }).catch((err) =>
        logDiagnosticError("window_action(new-private) failed", err),
      );
      return;
    }

    if (matchesAction("next-tab")) {
      event.preventDefault();
      void runTabAction({ kind: "next" });
      return;
    }

    if (matchesAction("prev-tab")) {
      event.preventDefault();
      void runTabAction({ kind: "prev" });
      return;
    }

    if (matchesAction("reopen-closed-tab")) {
      event.preventDefault();
      void runTabAction({ kind: "reopen-closed" });
      return;
    }

    if (matchesAction("new-tab")) {
      event.preventDefault();
      void runTabAction({ kind: "new" });
      return;
    }

    if (matchesAction("close-tab")) {
      event.preventDefault();
      if (latestSnapshot?.activeTab != null) {
        void runTabAction({ kind: "close", id: latestSnapshot.activeTab });
      }
      return;
    }

    if (
      matchesAction("hard-reload") ||
      (!isShortcutCustomized(customShortcuts, "hard-reload") &&
        primaryMod &&
        !event.altKey &&
        event.key === "F5")
    ) {
      event.preventDefault();
      void invoke<ShellSnapshot>("reload_tab", { bypassCache: true })
        .then(render)
        .catch((err) => logDiagnosticError("reload_tab(bypassCache) failed", err));
      return;
    }

    if (
      matchesAction("reload") ||
      (!isShortcutCustomized(customShortcuts, "reload") &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.altKey &&
        !event.shiftKey &&
        event.key === "F5")
    ) {
      event.preventDefault();
      void invoke<ShellSnapshot>("reload_tab", { bypassCache: false })
        .then(render)
        .catch((err) => logDiagnosticError("reload_tab failed", err));
      return;
    }

    if (matchesAction("open-history")) {
      event.preventDefault();
      if (!latestSnapshot?.privateMode) render(await invoke<ShellSnapshot>("open_history_tab"));
      return;
    }

    if (matchesAction("open-downloads")) {
      event.preventDefault();
      const next = await invoke<ShellSnapshot>("open_downloads_tab");
      render(next);
      return;
    }

    if (matchesAction("open-settings")) {
      event.preventDefault();
      if (!latestSnapshot?.privateMode) render(await invoke<ShellSnapshot>("open_settings_tab"));
      return;
    }

    if (
      matchesAction("zoom-in") ||
      (!isShortcutCustomized(customShortcuts, "zoom-in") &&
        primaryMod &&
        !event.altKey &&
        (event.key === "+" || event.key === "="))
    ) {
      event.preventDefault();
      void runZoom("in");
      return;
    }

    if (matchesAction("zoom-out")) {
      event.preventDefault();
      void runZoom("out");
      return;
    }

    if (matchesAction("zoom-reset")) {
      event.preventDefault();
      void runZoom("reset");
      return;
    }

    if (
      matchesAction("web-inspector") ||
      (!isShortcutCustomized(customShortcuts, "web-inspector") &&
        primaryMod &&
        event.shiftKey &&
        !event.altKey &&
        event.key.toLowerCase() === "i")
    ) {
      event.preventDefault();
      if (latestSnapshot?.activePage.kind === "web") {
        inspectorControls.toggleInspector();
      }
      return;
    }

    if (matchesAction("find-in-page")) {
      event.preventDefault();
      void runFindAction({ kind: "open" });
      return;
    }

    if (event.key === "F3" && latestSnapshot?.findInPage.visible) {
      event.preventDefault();
      void runFindAction({ kind: event.shiftKey ? "previous" : "next" });
      return;
    }

    if (
      matchesAction("focus-address-bar") ||
      (os === "windows" &&
        event.altKey &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.shiftKey &&
        event.key.toLowerCase() === "d")
    ) {
      event.preventDefault();
      if (latestSnapshot?.toolsVisible) {
        focusAndSelectAddress();
      } else {
        void runTabAction({ kind: "focus-address" });
      }
      return;
    }

    if (event.key === "Escape") {
      event.preventDefault();
      if (latestSnapshot?.findInPage.visible) {
        void runFindAction({ kind: "close" });
        return;
      }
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

  window.addEventListener("keyup", (event) => {
    if (!tabSwitchChord.hasPending()) return;
    const isPrimaryRelease =
      platformInfo.os === "macos" ? event.key === "Meta" : event.key === "Control";
    if (isPrimaryRelease) {
      flushTabSwitchChord();
    }
  });
  window.addEventListener("blur", () => {
    if (tabSwitchChord.hasPending()) {
      clearTabSwitchChord();
    }
  });

  // Never allow Ctrl+wheel or touchpad pinch gestures to zoom the trusted shell UI,
  // while forwarding them into the built-in PDF viewer when a PDF tab is active.
  let lastWheelZoomMs = 0;
  window.addEventListener(
    "wheel",
    (event) => {
      if (!event.ctrlKey) return;
      event.preventDefault();
      if (latestSnapshot?.activePage.kind === "pdf-viewer") {
        if (!isPointInPdfArea(event.clientX, event.clientY)) return;
        const deltaY = event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY;
        if (!Number.isFinite(deltaY) || Math.abs(deltaY) < 0.01) return;
        applyPdfWheelZoomDelta(deltaY, event.clientX, event.clientY);
        return;
      }
      if (latestSnapshot?.activePage.kind !== "web" || Math.abs(event.deltaY) < 1) return;
      const now = performance.now();
      if (now - lastWheelZoomMs < 90) return;
      lastWheelZoomMs = now;
      void runZoom(event.deltaY < 0 ? "in" : "out");
    },
    { passive: false }
  );
  interface SafariGestureEvent extends Event {
    scale?: number;
    clientX?: number;
    clientY?: number;
  }
  window.addEventListener(
    "gesturestart",
    (event) => {
      event.preventDefault();
      const ge = event as SafariGestureEvent;
      if (
        latestSnapshot?.activePage.kind === "pdf-viewer" &&
        isPointInPdfArea(ge.clientX, ge.clientY)
      ) {
        beginPdfPinch(ge.clientX, ge.clientY);
      }
    },
    { passive: false }
  );
  window.addEventListener(
    "gesturechange",
    (event) => {
      event.preventDefault();
      const ge = event as SafariGestureEvent;
      if (
        latestSnapshot?.activePage.kind === "pdf-viewer" &&
        typeof ge.scale === "number" &&
        (pdfActivePinch || isPointInPdfArea(ge.clientX, ge.clientY))
      ) {
        updatePdfPinch(ge.scale, ge.clientX, ge.clientY);
      }
    },
    { passive: false }
  );
  window.addEventListener(
    "gestureend",
    (event) => {
      event.preventDefault();
      const ge = event as SafariGestureEvent;
      if (latestSnapshot?.activePage.kind === "pdf-viewer") {
        endPdfPinch(ge.clientX, ge.clientY);
      }
    },
    { passive: false }
  );

  try {
    platformInfo = await invoke<PlatformInfo>("get_platform_info");
    document.documentElement.dataset.os = platformInfo.os;
    if (platformInfo.os === "macos") {
      if (tabBrandMark) {
        tabBrandMark.title = "Toggle toolbar (⌘S or ⌘L)";
      }
      document.querySelectorAll<HTMLElement>(".menu-shortcut, .shortcut-hint").forEach((el) => {
        if (el.textContent?.includes("Ctrl+")) {
          el.textContent = el.textContent.replace(/Ctrl\+/g, "⌘");
        }
      });
    }
  } catch {
    document.documentElement.dataset.os = "linux";
  }
  const engines = { linux: "WebKitGTK 4.1", windows: "WebView2", macos: "WKWebView" };
  const settingsVersion = document.getElementById("settings-footer-version");
  const aboutVersion = document.getElementById("about-version-primary");
  const aboutEngine = document.getElementById("about-version-secondary");
  if (settingsVersion) settingsVersion.textContent = `v ${appVersion}`;
  if (aboutVersion) aboutVersion.textContent = `Nimble ${appVersion} (${platformInfo.arch})`;
  if (aboutEngine) aboutEngine.textContent = `Tauri 2 · ${engines[platformInfo.os]} · Rust`;

  const initial = await invoke<ShellSnapshot>("get_shell_state");
  render(initial);
  document.body.hidden = false;

  const observer = new ResizeObserver(() => {
    alignBackdrop();
    syncChromeInput();
  });
  observer.observe(document.body);
  observer.observe(topRowEl);
  observer.observe(addressSuggestions);
  observer.observe(sidebarDrawerEl);
  observer.observe(popupPanelEl);
  syncChromeInput(true);
}

void init();
