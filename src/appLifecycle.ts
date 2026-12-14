import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isBackdropClick } from "./dialog";
import {
  buildFloatingModeCheatSheet,
  formatShortcutDisplay,
  getEffectiveShortcut,
  getFloatingControlsShortcutDisplay,
} from "./shortcuts";
import type {
  DefaultBrowserStatus,
  PlatformInfo,
  ShellSnapshot,
  UninstallInfo,
  UpdateInfo,
  UpdateProgress,
} from "./types";

const TOP_BANNER_HEIGHT = 42;

export interface AppLifecycleOptions {
  state: () => ShellSnapshot | null;
  platform: () => PlatformInfo;
  patchPreferences: (update: Record<string, unknown>) => Promise<boolean>;
  showToast: (message: string) => void;
  syncInput: (force?: boolean) => void;
  restoreContentFocus: () => void;
  onBeforeOpenModal: () => void;
  onDefaultBrowserChanged?: () => void;
}

export function createAppLifecycle(options: AppLifecycleOptions) {
  // Top infobar banner (signed updates) + Brave-style floating default browser popup card
  const topBannerEl = document.getElementById("app-top-banner") as HTMLElement;
  const topBannerBadgeEl = document.getElementById("app-top-banner-badge") as HTMLElement;
  const topBannerTextEl = document.getElementById("app-top-banner-text") as HTMLElement;
  const topBannerPrimaryBtn = document.getElementById(
    "app-top-banner-primary",
  ) as HTMLButtonElement;
  const topBannerDismissBtn = document.getElementById(
    "app-top-banner-dismiss",
  ) as HTMLButtonElement;
  const defaultBrowserCardEl = document.getElementById("default-browser-card") as HTMLElement;
  const defaultCardSetBtn = document.getElementById("btn-default-card-set") as HTMLButtonElement;
  const defaultCardDismissBtn = document.getElementById(
    "btn-default-card-dismiss",
  ) as HTMLButtonElement;

  // Floating Mode Setup Guide modal
  const setupGuideDialog = document.getElementById("setup-guide-dialog") as HTMLDialogElement;
  const closeSetupGuideBtn = document.getElementById("btn-close-setup-guide") as HTMLButtonElement;
  const guideDoneBtn = document.getElementById("btn-guide-done") as HTMLButtonElement;
  const guideKbdAddressEl = document.getElementById("guide-kbd-address") as HTMLElement;
  const guideKbdFloatingEl = document.getElementById("guide-kbd-floating") as HTMLElement | null;
  const guideKbdFloatingInlineEl = document.getElementById(
    "guide-kbd-floating-inline",
  ) as HTMLElement | null;
  const guideShortcutsGrid = document.getElementById("setup-guide-shortcuts-grid") as HTMLElement;
  const guideDefaultCard = document.getElementById("setup-guide-default-card") as HTMLElement;
  const guideDefaultDesc = document.getElementById("setup-guide-default-desc") as HTMLElement;
  const guideSetDefaultBtn = document.getElementById("btn-guide-set-default") as HTMLButtonElement;
  const guideSkipDefaultBtn = document.getElementById(
    "btn-guide-skip-default",
  ) as HTMLButtonElement;

  // Menu & Settings triggers
  const menuSetupGuideBtn = document.getElementById("btn-menu-setup-guide") as HTMLButtonElement;
  const settingsOpenGuideBtn = document.getElementById("btn-open-setup-guide") as HTMLButtonElement;

  // About Nimble updater UI
  const aboutUpdateStatusEl = document.getElementById("about-update-status") as HTMLElement;
  const checkUpdatesBtn = document.getElementById("btn-check-updates") as HTMLButtonElement;

  // Uninstall UI (Settings + confirmation modal)
  const settingsUninstallSummaryEl = document.getElementById(
    "settings-uninstall-summary",
  ) as HTMLElement;
  const settingsUninstallStepsEl = document.getElementById(
    "settings-uninstall-steps",
  ) as HTMLUListElement;
  const openUninstallBtn = document.getElementById("btn-uninstall-nimble") as HTMLButtonElement;
  const uninstallDialog = document.getElementById("uninstall-dialog") as HTMLDialogElement;
  const closeUninstallBtn = document.getElementById(
    "btn-close-uninstall-dialog",
  ) as HTMLButtonElement;
  const cancelUninstallBtn = document.getElementById("btn-cancel-uninstall") as HTMLButtonElement;
  const confirmUninstallBtn = document.getElementById("btn-confirm-uninstall") as HTMLButtonElement;
  const uninstallSummaryEl = document.getElementById("uninstall-dialog-summary") as HTMLElement;
  const uninstallErrorEl = document.getElementById("uninstall-dialog-error") as HTMLElement;
  const uninstallKeepDataChk = document.getElementById(
    "chk-uninstall-keep-data",
  ) as HTMLInputElement;

  let availableUpdate: UpdateInfo | null = null;
  let updateDismissed = false;
  let isCheckingUpdate = false;
  let isInstallingUpdate = false;
  let updateProgressText = "";

  let defaultStatus: DefaultBrowserStatus | null = null;
  let defaultBannerDeferred = false;
  let uninstallInfo: UninstallInfo | null = null;
  let lastBannerHeightSent = -1;
  let firstRunEvaluated = false;

  function syncBannerHeight(height: number): void {
    if (height === lastBannerHeightSent) return;
    lastBannerHeightSent = height;
    void invoke("set_banner_height", { height }).catch(() => {
      if (lastBannerHeightSent === height) lastBannerHeightSent = -1;
    });
  }

  function activeBannerKind(): "update" | "default-browser" | null {
    const snap = options.state();
    if (!snap || snap.fullscreen || snap.appMode) return null;

    if (availableUpdate?.available && availableUpdate.version && !updateDismissed) {
      return "update";
    }

    if (
      !snap.privateMode &&
      defaultStatus &&
      defaultStatus.supported &&
      !defaultStatus.isDefault &&
      !snap.preferences.defaultBrowserPromptDismissed &&
      !defaultBannerDeferred &&
      !setupGuideDialog.open
    ) {
      return "default-browser";
    }

    return null;
  }

  function renderTopBanner(): void {
    const kind = activeBannerKind();
    const wasCardOpen = !defaultBrowserCardEl.hidden;

    if (kind === "update" && availableUpdate?.version) {
      defaultBrowserCardEl.hidden = true;
      topBannerEl.hidden = false;
      topBannerEl.dataset.kind = "update";
      topBannerBadgeEl.textContent = "Update";
      topBannerTextEl.textContent = isInstallingUpdate
        ? updateProgressText || `Downloading Nimble v${availableUpdate.version}…`
        : `Nimble v${availableUpdate.version} is available — install now to get the latest improvements.`;
      topBannerPrimaryBtn.textContent = isInstallingUpdate ? "Updating…" : "Update & Restart";
      topBannerPrimaryBtn.disabled = isInstallingUpdate;
      topBannerDismissBtn.textContent = "Later";
      topBannerDismissBtn.disabled = isInstallingUpdate;
      syncBannerHeight(TOP_BANNER_HEIGHT);
      if (wasCardOpen) options.syncInput(true);
      return;
    }

    topBannerEl.hidden = true;
    delete topBannerEl.dataset.kind;
    syncBannerHeight(0);

    const showCard = kind === "default-browser";
    defaultBrowserCardEl.hidden = !showCard;
    if (showCard !== wasCardOpen) {
      options.syncInput(true);
    }
  }

  function renderAboutUpdateState(message?: string): void {
    if (isInstallingUpdate) {
      aboutUpdateStatusEl.textContent = updateProgressText || "Downloading & installing update…";
      checkUpdatesBtn.textContent = "Updating…";
      checkUpdatesBtn.disabled = true;
      return;
    }
    if (isCheckingUpdate) {
      aboutUpdateStatusEl.textContent = "Checking for signed updates…";
      checkUpdatesBtn.textContent = "Checking…";
      checkUpdatesBtn.disabled = true;
      return;
    }
    if (availableUpdate?.available && availableUpdate.version) {
      aboutUpdateStatusEl.textContent = `Nimble v${availableUpdate.version} is ready to install.`;
      checkUpdatesBtn.textContent = `Update to v${availableUpdate.version}`;
      checkUpdatesBtn.disabled = false;
      return;
    }
    if (message) {
      aboutUpdateStatusEl.textContent = message;
    }
    checkUpdatesBtn.textContent = "Check for updates";
    checkUpdatesBtn.disabled = false;
  }

  async function runUpdateInstall(): Promise<void> {
    if (isInstallingUpdate) return;
    isInstallingUpdate = true;
    const versionLabel = availableUpdate?.version ? `v${availableUpdate.version}` : "latest";
    updateProgressText = `Downloading Nimble ${versionLabel}…`;
    updateDismissed = false;
    renderTopBanner();
    renderAboutUpdateState();

    try {
      await invoke("install_update");
    } catch (err) {
      isInstallingUpdate = false;
      updateProgressText = "";
      const errText = `Update failed: ${String(err)}`;
      options.showToast(errText);
      renderTopBanner();
      renderAboutUpdateState(errText);
    }
  }

  async function runUpdateCheck(opts: { silent?: boolean } = {}): Promise<UpdateInfo | null> {
    if (isCheckingUpdate || isInstallingUpdate) return availableUpdate;
    isCheckingUpdate = true;
    if (!opts.silent) {
      renderAboutUpdateState();
    }
    try {
      const info = await invoke<UpdateInfo>("check_for_update");
      if (info.available && info.version) {
        availableUpdate = info;
        updateDismissed = false;
        renderTopBanner();
        renderAboutUpdateState();
      } else {
        availableUpdate = null;
        renderTopBanner();
        const cur = info.currentVersion ? ` (v${info.currentVersion})` : "";
        const msg = `Nimble is up to date${cur}.`;
        renderAboutUpdateState(msg);
        if (!opts.silent) {
          options.showToast(msg);
        }
      }
      return info;
    } catch (err) {
      const msg = String(err);
      if (!opts.silent) {
        renderAboutUpdateState(msg);
        options.showToast(msg);
      }
      return null;
    } finally {
      isCheckingUpdate = false;
      if (!isInstallingUpdate) {
        renderAboutUpdateState();
      }
    }
  }

  async function refreshDefaultBrowser(): Promise<DefaultBrowserStatus | null> {
    try {
      defaultStatus = await invoke<DefaultBrowserStatus>("get_default_browser_status");
    } catch {
      defaultStatus = null;
    }
    renderGuideDefaultCard();
    renderTopBanner();
    return defaultStatus;
  }

  function renderGuideDefaultCard(): void {
    const snap = options.state();
    const shouldShow =
      Boolean(defaultStatus?.supported && !defaultStatus.isDefault) &&
      !snap?.privateMode &&
      !snap?.preferences.defaultBrowserPromptDismissed;

    guideDefaultCard.hidden = !shouldShow;
    if (shouldShow) {
      const os = options.platform().os;
      guideDefaultDesc.textContent =
        os === "windows"
          ? "Opens Windows Default apps right to Nimble so you can switch in one click."
          : os === "macos"
            ? "Opens macOS Desktop & Dock settings so you can choose Nimble as your default browser."
            : "Open links from other apps directly in Nimble.";
    }
  }

  async function handleSetDefaultBrowser(fromGuide = false): Promise<void> {
    const os = options.platform().os;
    try {
      const status = await invoke<DefaultBrowserStatus>("set_as_default_browser");
      defaultStatus = status;
      if (status.isDefault) {
        options.showToast("Nimble is now your default browser");
        await options.patchPreferences({ defaultBrowserPromptDismissed: true });
      } else if (os === "windows") {
        options.showToast("Opened Windows Default apps — click Set default for Nimble");
        await options.patchPreferences({ defaultBrowserPromptDismissed: true });
      } else if (os === "macos") {
        options.showToast("Opened macOS Settings — select Nimble under Default web browser");
        await options.patchPreferences({ defaultBrowserPromptDismissed: true });
      }
      options.onDefaultBrowserChanged?.();
      renderGuideDefaultCard();
      renderTopBanner();
      if (fromGuide) {
        guideDefaultCard.hidden = true;
      }
    } catch (err) {
      options.showToast(String(err));
    }
  }

  async function handleDismissDefaultBrowser(): Promise<void> {
    defaultBannerDeferred = true;
    guideDefaultCard.hidden = true;
    renderTopBanner();
    await options.patchPreferences({ defaultBrowserPromptDismissed: true });
  }

  function renderSetupGuideContent(): void {
    const os = options.platform().os;
    const customShortcuts = options.state()?.preferences.customShortcuts;
    const floatingCombo = getFloatingControlsShortcutDisplay(os);
    guideKbdAddressEl.textContent = formatShortcutDisplay(
      getEffectiveShortcut(customShortcuts, "focus-address-bar", os),
      os,
    );
    if (guideKbdFloatingEl) {
      guideKbdFloatingEl.textContent = floatingCombo;
    }
    if (guideKbdFloatingInlineEl) {
      guideKbdFloatingInlineEl.textContent = floatingCombo;
    }

    const groups = buildFloatingModeCheatSheet(customShortcuts, os);
    guideShortcutsGrid.replaceChildren();
    for (const group of groups) {
      const section = document.createElement("section");
      section.className = "setup-shortcut-group";

      const heading = document.createElement("h3");
      heading.className = "setup-shortcut-group-title";
      heading.textContent = group.title;
      section.appendChild(heading);

      const list = document.createElement("ul");
      list.className = "setup-shortcut-list";
      for (const item of group.items) {
        const li = document.createElement("li");
        li.className = "setup-shortcut-row";

        const label = document.createElement("span");
        label.className = "setup-shortcut-label";
        label.textContent = item.label;

        const kbd = document.createElement("kbd");
        kbd.className = "setup-kbd";
        kbd.textContent = item.combo;

        li.append(label, kbd);
        list.appendChild(li);
      }
      section.appendChild(list);
      guideShortcutsGrid.appendChild(section);
    }

    renderGuideDefaultCard();
  }

  function openSetupGuide(): void {
    options.onBeforeOpenModal();
    renderSetupGuideContent();
    if (!setupGuideDialog.open) {
      setupGuideDialog.showModal();
    }
    renderTopBanner();
    options.syncInput(true);
    guideDoneBtn.focus();
  }

  function closeSetupGuide(markSeen = true): void {
    if (setupGuideDialog.open) {
      setupGuideDialog.close();
    }
    if (markSeen && !options.state()?.preferences.setupGuideSeen) {
      void options.patchPreferences({ setupGuideSeen: true });
    }
    renderTopBanner();
    options.syncInput(true);
    options.restoreContentFocus();
  }

  async function refreshUninstallInfo(): Promise<void> {
    try {
      uninstallInfo = await invoke<UninstallInfo>("get_uninstall_info");
    } catch {
      uninstallInfo = null;
    }

    if (!uninstallInfo) return;
    settingsUninstallSummaryEl.textContent = uninstallInfo.summary;
    openUninstallBtn.disabled = !uninstallInfo.supported;
    openUninstallBtn.title = uninstallInfo.supported
      ? "Uninstall Nimble"
      : uninstallInfo.summary;

    settingsUninstallStepsEl.replaceChildren();
    if (uninstallInfo.manualSteps.length > 0) {
      settingsUninstallStepsEl.hidden = false;
      for (const step of uninstallInfo.manualSteps) {
        const li = document.createElement("li");
        li.textContent = step;
        settingsUninstallStepsEl.appendChild(li);
      }
    } else {
      settingsUninstallStepsEl.hidden = true;
    }
  }

  function openUninstallModal(): void {
    if (!uninstallInfo?.supported) return;
    options.onBeforeOpenModal();
    uninstallSummaryEl.textContent = uninstallInfo.summary;
    uninstallErrorEl.hidden = true;
    uninstallErrorEl.textContent = "";
    uninstallKeepDataChk.checked = true;
    confirmUninstallBtn.disabled = false;
    confirmUninstallBtn.textContent = "Uninstall Nimble";
    if (!uninstallDialog.open) {
      uninstallDialog.showModal();
    }
    options.syncInput(true);
  }

  function closeUninstallModal(): void {
    if (uninstallDialog.open) {
      uninstallDialog.close();
    }
    options.syncInput(true);
    options.restoreContentFocus();
  }

  // Wire floating default browser card buttons
  defaultCardSetBtn?.addEventListener("click", () => {
    void handleSetDefaultBrowser(false);
  });

  defaultCardDismissBtn?.addEventListener("click", () => {
    void handleDismissDefaultBrowser();
  });

  // Wire banner buttons
  topBannerPrimaryBtn.addEventListener("click", () => {
    const kind = topBannerEl.dataset.kind;
    if (kind === "update") {
      void runUpdateInstall();
    } else if (kind === "default-browser") {
      void handleSetDefaultBrowser(false);
    }
  });

  topBannerDismissBtn.addEventListener("click", () => {
    const kind = topBannerEl.dataset.kind;
    if (kind === "update") {
      updateDismissed = true;
      renderTopBanner();
    } else if (kind === "default-browser") {
      void handleDismissDefaultBrowser();
    }
  });

  // Wire Setup Guide modal
  closeSetupGuideBtn.addEventListener("click", () => closeSetupGuide(true));
  guideDoneBtn.addEventListener("click", () => closeSetupGuide(true));
  setupGuideDialog.addEventListener("cancel", (ev) => {
    ev.preventDefault();
    closeSetupGuide(true);
  });
  setupGuideDialog.addEventListener("click", (ev) => {
    if (isBackdropClick(setupGuideDialog, ev)) {
      closeSetupGuide(true);
    }
  });
  guideSetDefaultBtn.addEventListener("click", () => {
    void handleSetDefaultBrowser(true);
  });
  guideSkipDefaultBtn.addEventListener("click", () => {
    void handleDismissDefaultBrowser();
  });

  menuSetupGuideBtn?.addEventListener("click", () => {
    openSetupGuide();
  });
  settingsOpenGuideBtn?.addEventListener("click", () => {
    openSetupGuide();
  });

  // Wire About Nimble check/install update button
  checkUpdatesBtn?.addEventListener("click", () => {
    if (availableUpdate?.available && availableUpdate.version) {
      void runUpdateInstall();
      return;
    }
    void runUpdateCheck({ silent: false });
  });

  // Wire Uninstall flow
  openUninstallBtn?.addEventListener("click", () => {
    openUninstallModal();
  });
  closeUninstallBtn?.addEventListener("click", closeUninstallModal);
  cancelUninstallBtn?.addEventListener("click", closeUninstallModal);
  uninstallDialog?.addEventListener("cancel", (ev) => {
    ev.preventDefault();
    closeUninstallModal();
  });
  uninstallDialog?.addEventListener("click", (ev) => {
    if (isBackdropClick(uninstallDialog, ev)) {
      closeUninstallModal();
    }
  });
  confirmUninstallBtn?.addEventListener("click", async () => {
    confirmUninstallBtn.disabled = true;
    confirmUninstallBtn.textContent = "Uninstalling…";
    uninstallErrorEl.hidden = true;
    try {
      await invoke("uninstall_app", { keepData: uninstallKeepDataChk.checked });
    } catch (err) {
      confirmUninstallBtn.disabled = false;
      confirmUninstallBtn.textContent = "Uninstall Nimble";
      uninstallErrorEl.textContent = String(err);
      uninstallErrorEl.hidden = false;
    }
  });

  // Listen to backend update progress & onboarding-completed events
  void listen<UpdateProgress>("nimble://update-progress", ({ payload }) => {
    if (!isInstallingUpdate || !payload) return;
    const versionLabel = availableUpdate?.version ? `v${availableUpdate.version}` : "latest";
    if (payload.phase === "installing") {
      updateProgressText = `Installing Nimble ${versionLabel} & restarting…`;
    } else if (payload.total && payload.total > 0) {
      const pct = Math.min(100, Math.round((payload.downloaded / payload.total) * 100));
      updateProgressText = `Downloading Nimble ${versionLabel}… ${pct}%`;
    } else {
      updateProgressText = `Downloading Nimble ${versionLabel}…`;
    }
    renderTopBanner();
    renderAboutUpdateState();
  });

  void listen("shell:onboarding-completed", () => {
    void refreshDefaultBrowser().then(() => {
      const snap = options.state();
      if (snap && !snap.privateMode && !snap.appMode && !snap.preferences.setupGuideSeen) {
        openSetupGuide();
      }
    });
  });

  function evaluateFirstRun(state: ShellSnapshot): void {
    if (firstRunEvaluated) return;
    firstRunEvaluated = true;

    void refreshUninstallInfo();
    void refreshDefaultBrowser().then(() => {
      // Show Floating Mode Setup Guide on first launch of the browser window after onboarding
      if (
        !state.privateMode &&
        !state.appMode &&
        state.preferences.onboardingCompleted &&
        !state.preferences.setupGuideSeen
      ) {
        openSetupGuide();
      }
    });

    // Silently check for signed updates once per app session (3s after launch, just like Thocci)
    if (!state.privateMode && !state.appMode) {
      setTimeout(() => {
        void runUpdateCheck({ silent: true });
      }, 3000);
    }
  }

  return {
    onStateRendered(state: ShellSnapshot): void {
      evaluateFirstRun(state);
      renderTopBanner();
    },
    isSetupGuideOpen(): boolean {
      return setupGuideDialog.open;
    },
    isUninstallModalOpen(): boolean {
      return uninstallDialog.open;
    },
    isDefaultBrowserCardOpen(): boolean {
      return !defaultBrowserCardEl.hidden;
    },
    defaultBrowserCardEl,
    openSetupGuide,
    closeModals(): boolean {
      let closed = false;
      if (!defaultBrowserCardEl.hidden) {
        void handleDismissDefaultBrowser();
        closed = true;
      }
      if (setupGuideDialog.open) {
        closeSetupGuide(true);
        closed = true;
      }
      if (uninstallDialog.open) {
        closeUninstallModal();
        closed = true;
      }
      return closed;
    },
    refreshDefaultBrowser,
  };
}
