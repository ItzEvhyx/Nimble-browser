import { invoke } from "@tauri-apps/api/core";
import { enhanceNativeSelect } from "./customDropdown";
import { isBackdropClick } from "./dialog";
import { formatBytes } from "./overlayCoordinator";
import {
  BROWSER_SHORTCUT_DEFS,
  BROWSER_SHORTCUT_GROUPS,
  type BrowserShortcutActionId,
  captureShortcutFromEvent,
  findShortcutConflict,
  formatShortcutDisplay,
  getDefaultShortcut,
  getEffectiveShortcut,
  isShortcutCustomized,
} from "./shortcuts";
import type {
  DefaultBrowserStatus,
  PendingSavePasswordPrompt,
  SavedLoginSummary,
  ShellSnapshot,
  SpellcheckStatus,
  TaskManagerSnapshot,
  TranslateTextResult,
  UserPreferences,
} from "./types";

const TRANSLATE_LANGUAGE_OPTIONS: ReadonlyArray<{ code: string; label: string }> = [
  { code: "en", label: "English" },
  { code: "tl", label: "Filipino (Tagalog)" },
  { code: "es", label: "Spanish" },
  { code: "fr", label: "French" },
  { code: "de", label: "German" },
  { code: "pt", label: "Portuguese" },
  { code: "ja", label: "Japanese" },
  { code: "ko", label: "Korean" },
  { code: "zh-CN", label: "Chinese" },
  { code: "it", label: "Italian" },
  { code: "ru", label: "Russian" },
  { code: "ar", label: "Arabic" },
  { code: "hi", label: "Hindi" },
  { code: "vi", label: "Vietnamese" },
  { code: "id", label: "Indonesian" },
  { code: "th", label: "Thai" },
];

const LANG_DISPLAY_NAMES: Record<string, string> = {
  ...Object.fromEntries(TRANSLATE_LANGUAGE_OPTIONS.map((o) => [o.code, o.label])),
  fil: "Filipino (Tagalog)",
  zh: "Chinese",
};

export interface PowerControlsOptions {
  state: () => ShellSnapshot | null;
  render: (next: ShellSnapshot) => void;
  patchPreferences: (update: Record<string, unknown>) => Promise<boolean>;
  flashSettingsSaved: (label?: string) => void;
  showToast: (message: string) => void;
  switchTab: (tabId: number) => Promise<void>;
  syncInput: (force?: boolean) => void;
  alignBackdrop: () => void;
  restoreContentFocus: () => void;
  onBeforeOpenModal: () => void;
  onResetLayoutRestart?: () => Promise<void>;
}

export function createPowerControls(options: PowerControlsOptions) {
  // Settings Search & Category Navigation
  const settingsSidebar = document.querySelector(".settings-sidebar") as HTMLElement;
  const settingsNavButtons = Array.from(
    settingsSidebar.querySelectorAll<HTMLButtonElement>("[data-settings-tab]"),
  );
  const settingsPageBody = document.getElementById("settings-page-body") as HTMLElement;
  const settingsSearchInput = document.getElementById("settings-search-input") as HTMLInputElement;
  const settingsSearchSummary = document.getElementById("settings-search-summary") as HTMLElement;
  const settingsSearchEmpty = document.getElementById("settings-search-empty") as HTMLElement;
  const settingsGrid = document.querySelector(".settings-grid") as HTMLElement;

  // Performance & Tab Sleep
  const tabSleepSelect = document.getElementById("pref-tab-sleep-select") as HTMLSelectElement;
  const sleepExclForm = document.getElementById("settings-sleep-excl-form") as HTMLFormElement;
  const sleepExclInput = document.getElementById("settings-sleep-excl-input") as HTMLInputElement;
  const sleepExclList = document.getElementById("settings-sleep-excl-list") as HTMLUListElement;

  // Accessibility & Fonts
  const fontFamilySelect = document.getElementById("pref-font-family-select") as HTMLSelectElement;
  const fontSizeSelect = document.getElementById("pref-font-size-select") as HTMLSelectElement;
  const minFontSelect = document.getElementById("pref-min-font-select") as HTMLSelectElement;
  const caretBrowsingBtn = document.getElementById("pref-caret-browsing") as HTMLButtonElement;

  // Spellcheck & Translation
  const spellcheckEnabledBtn = document.getElementById(
    "pref-spellcheck-enabled",
  ) as HTMLButtonElement;
  const spellcheckNoteEl = document.getElementById("settings-spellcheck-note") as HTMLElement;
  const spellcheckLangCheckboxes = Array.from(
    document.querySelectorAll<HTMLInputElement>(".settings-spellcheck-langs input[type='checkbox']"),
  );
  const translateLangPrefSelect = document.getElementById(
    "pref-translate-lang-select",
  ) as HTMLSelectElement;
  const translateEndpointForm = document.getElementById(
    "settings-translate-form",
  ) as HTMLFormElement;
  const translateEndpointInput = document.getElementById(
    "settings-translate-endpoint",
  ) as HTMLInputElement;

  const tabSleepDropdown = enhanceNativeSelect(tabSleepSelect);
  const fontFamilyDropdown = enhanceNativeSelect(fontFamilySelect);
  const fontSizeDropdown = enhanceNativeSelect(fontSizeSelect);
  const minFontDropdown = enhanceNativeSelect(minFontSelect);
  const translateLangDropdown = enhanceNativeSelect(translateLangPrefSelect);

  // Passwords & Autofill
  const addLoginForm = document.getElementById("settings-add-login-form") as HTMLFormElement;
  const loginOriginInput = document.getElementById("login-add-origin") as HTMLInputElement;
  const loginUserInput = document.getElementById("login-add-username") as HTMLInputElement;
  const loginEmailInput = document.getElementById("login-add-email") as HTMLInputElement;
  const loginPassInput = document.getElementById("login-add-password") as HTMLInputElement;
  const loginAddPwEyeBtn = document.getElementById("btn-login-add-pw-eye") as HTMLButtonElement;
  const loginsSearchInput = document.getElementById("settings-logins-search") as HTMLInputElement;
  const loginsList = document.getElementById("settings-logins-list") as HTMLUListElement;
  const loginsEmpty = document.getElementById("settings-logins-empty") as HTMLElement;
  const autofillBtn = document.getElementById("btn-autofill") as HTMLButtonElement;
  const savePwPromptEl = document.getElementById("save-password-prompt") as HTMLElement;
  const savePwTitleEl = document.getElementById("save-pw-title") as HTMLElement;
  const savePwCopyEl = document.getElementById("save-pw-copy") as HTMLElement;
  const savePwFormEl = document.getElementById("save-pw-form-body") as HTMLFormElement;
  const savePwUsernameInput = document.getElementById("save-pw-username") as HTMLInputElement;
  const savePwEmailRow = document.getElementById("save-pw-email-row") as HTMLElement;
  const savePwEmailInput = document.getElementById("save-pw-email") as HTMLInputElement;
  const savePwPasswordInput = document.getElementById("save-pw-password") as HTMLInputElement;
  const savePwEyeBtn = document.getElementById("btn-save-pw-eye") as HTMLButtonElement;
  const savePwSiteBodyEl = document.getElementById("save-pw-site-body") as HTMLElement;
  const savePwSiteListEl = document.getElementById("save-pw-site-list") as HTMLUListElement;
  const savePwConfirmBtn = document.getElementById("btn-save-pw-confirm") as HTMLButtonElement;
  const savePwDismissBtn = document.getElementById("btn-save-pw-dismiss") as HTMLButtonElement;
  const savePwNeverBtn = document.getElementById("btn-save-pw-never") as HTMLButtonElement;
  const savePwManagerBtn = document.getElementById("btn-save-pw-manager") as HTMLButtonElement;

  let sitePasswordsPopoverOpen = false;
  let lastRenderedSavePromptKey = "";

  const EYE_OPEN_SVG = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>`;
  const EYE_OFF_SVG = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9.88 9.88a3 3 0 1 0 4.24 4.24"/><path d="M10.73 5.08A10.43 10.43 0 0 1 12 5c7 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68"/><path d="M6.61 6.61A13.526 13.526 0 0 0 2 12s3 7 10 7a9.74 9.74 0 0 0 5.39-1.61"/><line x1="2" x2="22" y1="2" y2="22"/></svg>`;

  // Keyboard Shortcuts
  const shortcutsGroupsEl = document.getElementById("settings-shortcuts-groups") as HTMLElement;
  const shortcutsStatusEl = document.getElementById("settings-shortcuts-status") as HTMLElement;
  const resetAllShortcutsBtn = document.getElementById(
    "btn-reset-all-shortcuts",
  ) as HTMLButtonElement;

  // OS Default Browser & Reset
  const defaultBrowserStatusEl = document.getElementById(
    "settings-default-browser-status",
  ) as HTMLElement;
  const setDefaultBrowserBtn = document.getElementById(
    "btn-set-default-browser",
  ) as HTMLButtonElement;
  const resetAllSettingsBtn = document.getElementById(
    "btn-reset-all-settings",
  ) as HTMLButtonElement;

  // Browser Task Manager
  const taskManagerDialog = document.getElementById("task-manager-dialog") as HTMLDialogElement;
  const closeTaskManagerBtn = document.getElementById(
    "btn-close-task-manager",
  ) as HTMLButtonElement;
  const taskManagerSummary = document.getElementById("task-manager-summary") as HTMLElement;
  const taskManagerTabs = document.getElementById("task-manager-tabs") as HTMLElement;
  const taskManagerProcs = document.getElementById("task-manager-procs") as HTMLElement;
  const tmLivePill = document.getElementById("tm-live-pill") as HTMLElement;
  const tmLiveLabel = document.getElementById("tm-live-label") as HTMLElement;
  const tmPauseBtn = document.getElementById("tm-pause-btn") as HTMLButtonElement;
  const tmRefreshBtn = document.getElementById("tm-refresh-btn") as HTMLButtonElement;
  const tmKpiRamPct = document.getElementById("tm-kpi-ram-pct") as HTMLElement;
  const tmKpiRamValue = document.getElementById("tm-kpi-ram-value") as HTMLElement;
  const tmKpiRamSub = document.getElementById("tm-kpi-ram-sub") as HTMLElement;
  const tmKpiRamFill = document.getElementById("tm-kpi-ram-fill") as HTMLElement;
  const tmKpiCpuPeak = document.getElementById("tm-kpi-cpu-peak") as HTMLElement;
  const tmKpiCpuValue = document.getElementById("tm-kpi-cpu-value") as HTMLElement;
  const tmKpiCpuSub = document.getElementById("tm-kpi-cpu-sub") as HTMLElement;
  const tmKpiCpuFill = document.getElementById("tm-kpi-cpu-fill") as HTMLElement;
  const tmKpiTabsBadge = document.getElementById("tm-kpi-tabs-badge") as HTMLElement;
  const tmKpiTabsValue = document.getElementById("tm-kpi-tabs-value") as HTMLElement;
  const tmKpiTabsSub = document.getElementById("tm-kpi-tabs-sub") as HTMLElement;
  const tmKpiTabsFill = document.getElementById("tm-kpi-tabs-fill") as HTMLElement;
  const tmKpiProcsThreads = document.getElementById("tm-kpi-procs-threads") as HTMLElement;
  const tmKpiProcsValue = document.getElementById("tm-kpi-procs-value") as HTMLElement;
  const tmKpiProcsSub = document.getElementById("tm-kpi-procs-sub") as HTMLElement;
  const tmKpiProcsFill = document.getElementById("tm-kpi-procs-fill") as HTMLElement;
  const tmCountTabs = document.getElementById("tm-count-tabs") as HTMLElement;
  const tmCountProcs = document.getElementById("tm-count-procs") as HTMLElement;
  const tmViewTabs = Array.from(
    taskManagerDialog.querySelectorAll<HTMLButtonElement>("[data-tm-view]"),
  );
  const tmListControls = document.getElementById("tm-list-controls") as HTMLElement;
  const tmSearchInput = document.getElementById("tm-search-input") as HTMLInputElement;
  const tmSortSelect = document.getElementById("tm-sort-select") as HTMLSelectElement;
  const tmViewOverview = document.getElementById("tm-view-overview") as HTMLElement;
  const tmViewTabsPanel = document.getElementById("tm-view-tabs") as HTMLElement;
  const tmViewProcsPanel = document.getElementById("tm-view-processes") as HTMLElement;
  const tmChartRamReadout = document.getElementById("tm-chart-ram-readout") as HTMLElement;
  const tmChartRamWrap = document.getElementById("tm-chart-ram-wrap") as HTMLElement;
  const tmChartCpuReadout = document.getElementById("tm-chart-cpu-readout") as HTMLElement;
  const tmChartCpuWrap = document.getElementById("tm-chart-cpu-wrap") as HTMLElement;
  const tmBreakdownTotal = document.getElementById("tm-breakdown-total") as HTMLElement;
  const tmBreakdownBar = document.getElementById("tm-breakdown-bar") as HTMLElement;
  const tmBreakdownLegend = document.getElementById("tm-breakdown-legend") as HTMLElement;
  const tmOverviewProcs = document.getElementById("tm-overview-procs") as HTMLElement;
  const tmOverviewTabs = document.getElementById("tm-overview-tabs") as HTMLElement;
  const tmJumpProcsBtn = document.getElementById("tm-jump-procs") as HTMLButtonElement;
  const tmJumpTabsBtn = document.getElementById("tm-jump-tabs") as HTMLButtonElement;
  const tmTabFilterChips = Array.from(
    document.querySelectorAll<HTMLButtonElement>("[data-tm-tab-filter]"),
  );
  const tmProcFilterChips = Array.from(
    document.querySelectorAll<HTMLButtonElement>("[data-tm-proc-filter]"),
  );
  const tmTabsEmpty = document.getElementById("tm-tabs-empty") as HTMLElement;
  const tmProcsEmpty = document.getElementById("tm-procs-empty") as HTMLElement;

  // Highlighted Text Translation Modal
  const translateDialog = document.getElementById("translate-dialog") as HTMLDialogElement;
  const closeTranslateBtn = document.getElementById("btn-close-translate") as HTMLButtonElement;
  const cancelTranslateBtn = document.getElementById("btn-cancel-translate") as HTMLButtonElement;
  const copyTranslationBtn = document.getElementById("btn-copy-translation") as HTMLButtonElement;
  const setPreferredLangBtn = document.getElementById(
    "btn-set-preferred-lang",
  ) as HTMLButtonElement;
  const translateLangTrigger = document.getElementById(
    "translate-lang-trigger",
  ) as HTMLButtonElement;
  const translateLangTriggerLabel = document.getElementById(
    "translate-lang-trigger-label",
  ) as HTMLElement;
  const translateLangMenu = document.getElementById("translate-lang-menu") as HTMLElement;
  const translateDetectedLang = document.getElementById("translate-detected-lang") as HTMLElement;
  const translateSourceText = document.getElementById("translate-source-text") as HTMLElement;
  const translateResultText = document.getElementById("translate-result-text") as HTMLElement;

  type TmView = "overview" | "tabs" | "processes";
  type TmTabFilter = "all" | "awake" | "sleeping" | "audio" | "pinned";
  type TmProcFilter = "all" | "web" | "browser" | "gpu" | "network" | "other";

  let taskManagerTimer = 0;
  let tmRequest = 0;
  let tmPaused = false;
  let tmActiveView: TmView = "overview";
  let tmTabFilter: TmTabFilter = "all";
  let tmProcFilter: TmProcFilter = "all";
  let tmTabSort = "status";
  let tmProcSort = "memory-desc";
  let tmLatestSnap: TaskManagerSnapshot | null = null;
  let tmRamHistory: number[] = [];
  let tmCpuHistory: number[] = [];
  let tmPeakCpu = 0;
  const TM_HISTORY_LIMIT = 40;
  let lastSleepExclKey = "";
  let lastShortcutsKey = "";
  let recordingShortcutId: BrowserShortcutActionId | null = null;
  let resetArmed = false;
  let resetArmedTimer = 0;
  let cachedLogins: SavedLoginSummary[] = [];
  let spellcheckAvailable: boolean | null = null;
  let currentTranslateSource = "";
  let currentTranslatedResult = "";
  let currentTranslateTargetLang = "en";
  let translateSeq = 0;

  let activeSettingsCategory = "startup";

  function syncSettingsView(): void {
    const rawQuery = settingsSearchInput.value.trim();
    const query = rawQuery.toLowerCase();
    const cards = Array.from(settingsGrid.querySelectorAll<HTMLElement>(".settings-card"));

    if (!query) {
      settingsSearchSummary.hidden = true;
      settingsSearchEmpty.hidden = true;
      for (const card of cards) {
        card.hidden = card.dataset.settingsCategory !== activeSettingsCategory;
      }
      for (const btn of settingsNavButtons) {
        const active = btn.dataset.settingsTab === activeSettingsCategory;
        btn.classList.toggle("is-active", active);
        btn.setAttribute("aria-selected", String(active));
        btn.tabIndex = active ? 0 : -1;
      }
      return;
    }

    for (const btn of settingsNavButtons) {
      btn.classList.remove("is-active");
      btn.setAttribute("aria-selected", "false");
      btn.tabIndex = 0;
    }

    let visibleCount = 0;
    for (const card of cards) {
      const cat = card.dataset.settingsCategory ?? "";
      const navLabel =
        settingsNavButtons.find((btn) => btn.dataset.settingsTab === cat)?.textContent ?? "";
      const haystack = `${navLabel} ${card.textContent ?? ""}`.toLowerCase();
      const match = haystack.includes(query);
      card.hidden = !match;
      if (match) visibleCount += 1;
    }
    if (visibleCount > 0) {
      const noun = visibleCount === 1 ? "section" : "sections";
      settingsSearchSummary.textContent = `${visibleCount} matching ${noun} for “${rawQuery}”`;
      settingsSearchSummary.hidden = false;
      settingsSearchEmpty.hidden = true;
    } else {
      settingsSearchSummary.hidden = true;
      settingsSearchEmpty.hidden = false;
    }
  }

  function selectSettingsCategory(category: string, opts?: { focusTab?: boolean }): void {
    const match = settingsNavButtons.find((btn) => btn.dataset.settingsTab === category);
    activeSettingsCategory = match?.dataset.settingsTab ?? "startup";
    if (settingsSearchInput.value) {
      settingsSearchInput.value = "";
    }
    syncSettingsView();
    settingsPageBody.scrollTop = 0;
    if (opts?.focusTab && match) {
      match.focus();
    }
  }

  function renderSettingsControls(prefs: UserPreferences): void {
    tabSleepSelect.value = String(prefs.tabSleepMinutes ?? 120);
    tabSleepDropdown.sync();

    const exclusions = prefs.sleepExclusions ?? [];
    const exclKey = JSON.stringify(exclusions);
    if (exclKey !== lastSleepExclKey) {
      lastSleepExclKey = exclKey;
      if (exclusions.length === 0) {
        sleepExclList.hidden = true;
        sleepExclList.replaceChildren();
      } else {
        sleepExclList.hidden = false;
        sleepExclList.replaceChildren(
          ...exclusions.map((host) => {
            const li = document.createElement("li");
            li.className = "settings-permissions-item";
            const label = document.createElement("strong");
            label.textContent = host;
            const removeBtn = document.createElement("button");
            removeBtn.type = "button";
            removeBtn.className = "settings-dir-btn is-subtle";
            removeBtn.textContent = "Remove";
            removeBtn.addEventListener("click", () => {
              const next = exclusions.filter((h) => h !== host);
              void options.patchPreferences({ sleepExclusions: next });
            });
            li.append(label, removeBtn);
            return li;
          }),
        );
      }
    }

    fontFamilySelect.value = prefs.defaultFontFamily ?? "";
    fontSizeSelect.value = String(prefs.defaultFontSize ?? 16);
    minFontSelect.value = String(prefs.minimumFontSize ?? 0);
    fontFamilyDropdown.sync();
    fontSizeDropdown.sync();
    minFontDropdown.sync();
    caretBrowsingBtn.setAttribute("aria-checked", String(Boolean(prefs.caretBrowsing)));

    const spellOn = prefs.spellcheckEnabled ?? true;
    spellcheckEnabledBtn.setAttribute("aria-checked", String(spellOn));
    const langs = new Set(prefs.spellcheckLanguages ?? ["en_US"]);
    const disableLangs = !spellOn || spellcheckAvailable === false;
    for (const chk of spellcheckLangCheckboxes) {
      chk.checked = langs.has(chk.value);
      chk.disabled = disableLangs;
    }

    translateLangPrefSelect.value = prefs.translateLanguage ?? "en";
    translateLangDropdown.sync();
    if (document.activeElement !== translateEndpointInput) {
      translateEndpointInput.value = prefs.translateEndpoint ?? "";
    }

    syncQuickMenuShortcutHints(prefs.customShortcuts);
    renderShortcutsSection(prefs.customShortcuts);
  }

  function currentOs(): string {
    return document.documentElement.dataset.os || "linux";
  }

  function setNativeShortcutRecording(recording: boolean): void {
    void invoke("ext_bettermarks_set_shortcut_recording", { recording }).catch(() => {});
  }

  function showShortcutStatus(message: string, isError = false): void {
    shortcutsStatusEl.textContent = message;
    shortcutsStatusEl.classList.toggle("is-error", isError);
    shortcutsStatusEl.hidden = !message;
  }

  function stopRecordingShortcut(): void {
    if (!recordingShortcutId) return;
    recordingShortcutId = null;
    setNativeShortcutRecording(false);
    lastShortcutsKey = "";
    renderShortcutsSection(options.state()?.preferences.customShortcuts);
  }

  function syncQuickMenuShortcutHints(customShortcuts: Record<string, string> | undefined): void {
    const os = currentOs();
    for (const el of document.querySelectorAll<HTMLElement>("[data-shortcut-action]")) {
      const action = el.dataset.shortcutAction as BrowserShortcutActionId | undefined;
      if (!action) continue;
      const combo = getEffectiveShortcut(customShortcuts, action, os);
      if (combo) {
        el.textContent = formatShortcutDisplay(combo, os);
      }
    }
  }

  function renderShortcutsSection(customShortcuts: Record<string, string> | undefined): void {
    const os = currentOs();
    const map = customShortcuts ?? {};
    const customCount = BROWSER_SHORTCUT_DEFS.filter((def) =>
      isShortcutCustomized(map, def.id, os),
    ).length;
    resetAllShortcutsBtn.hidden = customCount === 0;

    const key = `${os}|${recordingShortcutId ?? ""}|${JSON.stringify(map)}`;
    if (key === lastShortcutsKey) return;
    lastShortcutsKey = key;

    shortcutsGroupsEl.replaceChildren(
      ...BROWSER_SHORTCUT_GROUPS.map((groupName) => {
        const groupWrap = document.createElement("div");
        groupWrap.className = "settings-shortcuts-group";

        const groupHeading = document.createElement("h3");
        groupHeading.className = "settings-shortcuts-group-title";
        groupHeading.textContent = groupName;

        const list = document.createElement("div");
        list.className = "settings-shortcuts-list";

        for (const def of BROWSER_SHORTCUT_DEFS.filter((d) => d.group === groupName)) {
          const row = document.createElement("div");
          row.className = "settings-shortcut-row";
          row.dataset.shortcutId = def.id;

          const info = document.createElement("div");
          info.className = "settings-shortcut-info";

          const title = document.createElement("span");
          title.className = "settings-shortcut-label";
          title.textContent = def.label;

          const desc = document.createElement("span");
          desc.className = "settings-shortcut-desc";
          desc.textContent = def.description;
          info.append(title, desc);

          const controls = document.createElement("div");
          controls.className = "settings-shortcut-controls";

          const isRecording = recordingShortcutId === def.id;
          const customized = isShortcutCustomized(map, def.id, os);
          const effective = getEffectiveShortcut(map, def.id, os);

          const keyBtn = document.createElement("button");
          keyBtn.type = "button";
          keyBtn.className = "shortcut-recorder-btn";
          keyBtn.classList.toggle("is-recording", isRecording);
          keyBtn.classList.toggle("is-custom", customized && !isRecording);
          keyBtn.dataset.shortcutRecord = def.id;
          keyBtn.setAttribute("aria-pressed", String(isRecording));
          keyBtn.title = isRecording
            ? "Press a key combination, or Esc to cancel"
            : `Click to change shortcut for ${def.label}`;
          keyBtn.textContent = isRecording
            ? "Press keys…"
            : formatShortcutDisplay(effective, os);

          keyBtn.addEventListener("click", () => {
            if (recordingShortcutId === def.id) {
              stopRecordingShortcut();
              showShortcutStatus("");
              return;
            }
            recordingShortcutId = def.id;
            setNativeShortcutRecording(true);
            showShortcutStatus(
              `Recording shortcut for "${def.label}" — press your key combination (Esc to cancel).`,
            );
            lastShortcutsKey = "";
            renderShortcutsSection(options.state()?.preferences.customShortcuts);
          });

          controls.append(keyBtn);

          if (customized) {
            const resetBtn = document.createElement("button");
            resetBtn.type = "button";
            resetBtn.className = "settings-dir-btn is-subtle shortcut-row-reset-btn";
            resetBtn.textContent = "Reset";
            resetBtn.title = `Reset ${def.label} to ${formatShortcutDisplay(getDefaultShortcut(def.id, os), os)}`;
            resetBtn.addEventListener("click", async () => {
              if (recordingShortcutId === def.id) stopRecordingShortcut();
              const nextMap = { ...(options.state()?.preferences.customShortcuts ?? {}) };
              delete nextMap[def.id];
              showShortcutStatus("");
              const saved = await options.patchPreferences({ customShortcuts: nextMap });
              if (saved) options.flashSettingsSaved("Shortcut reset");
            });
            controls.append(resetBtn);
          }

          row.append(info, controls);
          list.append(row);
        }

        groupWrap.append(groupHeading, list);
        return groupWrap;
      }),
    );
  }

  function onSettingsOpened(): void {
    void refreshDefaultBrowserStatus();
    void refreshSavedLogins();
    void refreshSpellcheckStatus();
  }

  async function refreshSpellcheckStatus(): Promise<void> {
    try {
      const status = await invoke<SpellcheckStatus>("get_spellcheck_status");
      spellcheckAvailable = status.available;
      const count = status.availableLanguages.length;
      spellcheckNoteEl.textContent =
        count > 1
          ? `Active with Nimble's built-in spellchecker and ${count} languages (red underlines + right-click suggestions).`
          : "Active with Nimble's built-in local spellchecker (red underlines + right-click suggestions).";
      const prefs = options.state()?.preferences;
      if (prefs) renderSettingsControls(prefs);
    } catch {
      // Ignore unavailable status
    }
  }

  async function refreshDefaultBrowserStatus(): Promise<void> {
    try {
      const status = await invoke<DefaultBrowserStatus>("get_default_browser_status");
      if (!status.supported) {
        const os = currentOs();
        defaultBrowserStatusEl.textContent =
          os === "windows"
            ? "Set Nimble as default in Windows Settings → Apps → Default apps."
            : os === "macos"
              ? "Set Nimble as default in System Settings → Desktop & Dock → Default web browser."
              : "xdg-settings is unavailable on this system.";
        setDefaultBrowserBtn.disabled = true;
      } else if (status.isDefault) {
        defaultBrowserStatusEl.textContent = "Nimble is your default browser.";
        setDefaultBrowserBtn.disabled = true;
        setDefaultBrowserBtn.textContent = "Default browser";
      } else {
        defaultBrowserStatusEl.textContent = status.currentDefault
          ? `Current default: ${status.currentDefault}`
          : "Nimble is not the default browser.";
        setDefaultBrowserBtn.disabled = false;
        setDefaultBrowserBtn.textContent = "Set as default";
      }
    } catch {
      defaultBrowserStatusEl.textContent = "Could not query default browser status.";
    }
  }

  function maskPasswordDots(len: number): string {
    return "•".repeat(Math.max(8, Math.min(24, len || 12)));
  }

  function displaySiteHost(urlOrOrigin: string): string {
    try {
      const parsed = new URL(urlOrOrigin);
      return parsed.hostname.replace(/^www\./i, "");
    } catch {
      return urlOrOrigin;
    }
  }

  function positionPasswordModal(): void {
    if (savePwPromptEl.hidden) return;
    const anchor = !autofillBtn.hidden
      ? autofillBtn
      : (document.getElementById("btn-shields") as HTMLElement | null);
    const modalWidth = Math.min(368, Math.max(280, window.innerWidth - 24));
    savePwPromptEl.style.width = `${modalWidth}px`;
    if (anchor) {
      const rect = anchor.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        // Anchor directly beneath the Key icon (to the left of the Shield icon), matching Brave.
        const desiredLeft = rect.right - modalWidth + 28;
        const clampedLeft = Math.max(12, Math.min(desiredLeft, window.innerWidth - modalWidth - 12));
        const desiredTop = Math.max(rect.bottom + 10, 120);
        savePwPromptEl.style.left = `${Math.round(clampedLeft)}px`;
        savePwPromptEl.style.right = "auto";
        savePwPromptEl.style.top = `${Math.round(desiredTop)}px`;
        return;
      }
    }
    savePwPromptEl.style.left = "auto";
    savePwPromptEl.style.right = "24px";
    savePwPromptEl.style.top = "128px";
  }

  function renderSavedLoginsList(): void {
    const query = loginsSearchInput.value.trim().toLowerCase();
    loginsSearchInput.hidden = cachedLogins.length < 2;
    const filtered = query
      ? cachedLogins.filter(
          (entry) =>
            entry.siteName.toLowerCase().includes(query) ||
            entry.url.toLowerCase().includes(query) ||
            entry.origin.toLowerCase().includes(query) ||
            entry.username.toLowerCase().includes(query) ||
            entry.email.toLowerCase().includes(query),
        )
      : cachedLogins;

    if (filtered.length === 0) {
      loginsList.hidden = true;
      loginsList.replaceChildren();
      loginsEmpty.textContent =
        cachedLogins.length === 0 ? "No saved logins yet." : "No matching saved logins.";
      loginsEmpty.hidden = false;
      return;
    }

    loginsEmpty.hidden = true;
    loginsList.hidden = false;
    loginsList.replaceChildren(
      ...filtered.map((entry) => {
        const li = document.createElement("li");
        li.className = "settings-login-card";

        // 2-column grid matching:
        // Left:  Github.com (with clickable link)   | Right: ItzEvhyx (username)
        //        evhyyy7@gmail.com                  |        **************** [eye] [copy] [del]
        const leftCol = document.createElement("div");
        leftCol.className = "settings-login-col-left";

        const siteRow = document.createElement("div");
        siteRow.className = "settings-login-site-row";
        const siteTitle = document.createElement("strong");
        siteTitle.className = "settings-login-site-name";
        siteTitle.textContent = entry.siteName || displaySiteHost(entry.origin);

        const linkBtn = document.createElement("button");
        linkBtn.type = "button";
        linkBtn.className = "settings-login-link";
        linkBtn.textContent = entry.url || entry.origin;
        linkBtn.title = `Open ${entry.url || entry.origin}`;
        linkBtn.addEventListener("click", () => {
          void invoke("navigate_address", { input: entry.url || entry.origin }).catch(() => {});
        });
        siteRow.append(siteTitle, linkBtn);

        const emailEl = document.createElement("span");
        emailEl.className = "settings-login-email";
        const displayEmail = entry.email || (entry.username.includes("@") ? entry.username : entry.origin);
        emailEl.textContent = displayEmail;
        emailEl.title = displayEmail;

        leftCol.append(siteRow, emailEl);

        const rightCol = document.createElement("div");
        rightCol.className = "settings-login-col-right";

        const userEl = document.createElement("span");
        userEl.className = "settings-login-username";
        userEl.textContent = entry.username || entry.email || "—";
        userEl.title = entry.username || entry.email || "";

        const pwRow = document.createElement("div");
        pwRow.className = "settings-login-pw-row";

        const pwValue = document.createElement("code");
        pwValue.className = "settings-login-pw-mask";
        pwValue.textContent = maskPasswordDots(entry.passwordLen);

        let revealed = false;
        const eyeBtn = document.createElement("button");
        eyeBtn.type = "button";
        eyeBtn.className = "pw-eye-btn is-inline";
        eyeBtn.setAttribute("aria-label", "Show password");
        eyeBtn.setAttribute("aria-pressed", "false");
        eyeBtn.title = "Show password";
        eyeBtn.innerHTML = EYE_OPEN_SVG;
        eyeBtn.addEventListener("click", async () => {
          if (revealed) {
            revealed = false;
            pwValue.textContent = maskPasswordDots(entry.passwordLen);
            pwValue.classList.remove("is-revealed");
            eyeBtn.innerHTML = EYE_OPEN_SVG;
            eyeBtn.setAttribute("aria-label", "Show password");
            eyeBtn.setAttribute("aria-pressed", "false");
            eyeBtn.title = "Show password";
            return;
          }
          try {
            const pw = await invoke<string>("reveal_login_password", { id: entry.id });
            revealed = true;
            pwValue.textContent = pw;
            pwValue.classList.add("is-revealed");
            eyeBtn.innerHTML = EYE_OFF_SVG;
            eyeBtn.setAttribute("aria-label", "Hide password");
            eyeBtn.setAttribute("aria-pressed", "true");
            eyeBtn.title = "Hide password";
          } catch (err) {
            options.showToast(String(err));
          }
        });

        const copyBtn = document.createElement("button");
        copyBtn.type = "button";
        copyBtn.className = "settings-dir-btn is-subtle is-compact";
        copyBtn.textContent = "Copy";
        copyBtn.addEventListener("click", async () => {
          try {
            await invoke("copy_login_password", { id: entry.id });
            options.showToast("Password copied to clipboard");
          } catch (err) {
            options.showToast(String(err));
          }
        });

        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "settings-dir-btn is-subtle is-compact";
        delBtn.textContent = "Delete";
        delBtn.addEventListener("click", async () => {
          delBtn.disabled = true;
          await invoke("delete_saved_login", { id: entry.id });
          void refreshSavedLogins();
        });

        pwRow.append(pwValue, eyeBtn, copyBtn, delBtn);
        rightCol.append(userEl, pwRow);
        li.append(leftCol, rightCol);
        return li;
      }),
    );
  }

  async function refreshSavedLogins(): Promise<void> {
    try {
      cachedLogins = await invoke<SavedLoginSummary[]>("list_saved_logins");
      renderSavedLoginsList();
      if (sitePasswordsPopoverOpen) {
        renderSitePasswordsList();
      }
    } catch {
      // Private mode or unavailable
    }
  }

  function activeSiteOrigin(state: ShellSnapshot | null): string | null {
    if (!state || state.activePage.kind !== "web" || !state.navigation.url) return null;
    try {
      const parsed = new URL(state.navigation.url);
      if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
      return parsed.origin;
    } catch {
      return null;
    }
  }

  function renderSitePasswordsList(): void {
    const state = options.state();
    const origin = activeSiteOrigin(state);
    const matching = origin ? cachedLogins.filter((l) => l.origin === origin) : [];
    savePwTitleEl.textContent = "Saved passwords";
    savePwCopyEl.textContent = origin ? displaySiteHost(origin) : "Current site";

    if (matching.length === 0) {
      const empty = document.createElement("li");
      empty.className = "save-pw-site-empty";
      empty.textContent = "No saved passwords for this site yet.";
      savePwSiteListEl.replaceChildren(empty);
      return;
    }

    savePwSiteListEl.replaceChildren(
      ...matching.map((entry) => {
        const li = document.createElement("li");
        li.className = "save-pw-site-item";

        const top = document.createElement("div");
        top.className = "save-pw-site-top";
        const nameEl = document.createElement("strong");
        nameEl.textContent = entry.siteName || displaySiteHost(entry.origin);
        const userEl = document.createElement("span");
        userEl.className = "save-pw-site-user";
        userEl.textContent = entry.username || entry.email;
        top.append(nameEl, userEl);

        const bottom = document.createElement("div");
        bottom.className = "save-pw-site-bottom";
        const emailEl = document.createElement("span");
        emailEl.className = "save-pw-site-email";
        emailEl.textContent = entry.email || entry.origin;

        const pwWrap = document.createElement("div");
        pwWrap.className = "save-pw-site-pw";
        const pwCode = document.createElement("code");
        pwCode.textContent = maskPasswordDots(entry.passwordLen);
        let shown = false;
        const eyeBtn = document.createElement("button");
        eyeBtn.type = "button";
        eyeBtn.className = "pw-eye-btn is-inline";
        eyeBtn.setAttribute("aria-label", "Show password");
        eyeBtn.setAttribute("aria-pressed", "false");
        eyeBtn.innerHTML = EYE_OPEN_SVG;
        eyeBtn.addEventListener("click", async () => {
          if (shown) {
            shown = false;
            pwCode.textContent = maskPasswordDots(entry.passwordLen);
            eyeBtn.innerHTML = EYE_OPEN_SVG;
            eyeBtn.setAttribute("aria-pressed", "false");
            return;
          }
          try {
            const pw = await invoke<string>("reveal_login_password", { id: entry.id });
            shown = true;
            pwCode.textContent = pw;
            eyeBtn.innerHTML = EYE_OFF_SVG;
            eyeBtn.setAttribute("aria-pressed", "true");
          } catch (err) {
            options.showToast(String(err));
          }
        });
        pwWrap.append(pwCode, eyeBtn);
        bottom.append(emailEl, pwWrap);

        const actions = document.createElement("div");
        actions.className = "save-pw-site-actions";
        const fillBtn = document.createElement("button");
        fillBtn.type = "button";
        fillBtn.className = "save-pw-btn is-primary is-sm";
        fillBtn.textContent = "Autofill";
        fillBtn.addEventListener("click", async () => {
          try {
            const filled = await invoke<boolean>("autofill_active_tab", { loginId: entry.id });
            closeSitePasswordsPopover();
            options.showToast(filled ? "Login autofilled" : "No password field found on this page");
          } catch (err) {
            options.showToast(String(err));
          }
        });
        const copyBtn = document.createElement("button");
        copyBtn.type = "button";
        copyBtn.className = "save-pw-btn is-sm";
        copyBtn.textContent = "Copy";
        copyBtn.addEventListener("click", async () => {
          try {
            await invoke("copy_login_password", { id: entry.id });
            options.showToast("Password copied to clipboard");
          } catch (err) {
            options.showToast(String(err));
          }
        });
        actions.append(copyBtn, fillBtn);

        li.append(top, bottom, actions);
        return li;
      }),
    );
  }

  function closeSitePasswordsPopover(): void {
    if (!sitePasswordsPopoverOpen) return;
    sitePasswordsPopoverOpen = false;
    const state = options.state();
    if (!state?.savePasswordPrompt) {
      savePwPromptEl.hidden = true;
    }
    autofillBtn.classList.remove("is-active");
    autofillBtn.setAttribute("aria-expanded", "false");
    options.syncInput();
  }

  function renderSavePasswordPrompt(prompt: PendingSavePasswordPrompt | null): boolean {
    const wasVisible = !savePwPromptEl.hidden;
    if (prompt) {
      sitePasswordsPopoverOpen = false;
      const key = `${prompt.tabId}\0${prompt.origin}\0${prompt.username}\0${prompt.email}\0${prompt.password}\0${prompt.isUpdate}`;
      if (key !== lastRenderedSavePromptKey) {
        lastRenderedSavePromptKey = key;
        savePwTitleEl.textContent = prompt.isUpdate ? "Update password?" : "Save password?";
        savePwCopyEl.textContent = prompt.siteName || displaySiteHost(prompt.origin);
        savePwUsernameInput.value = prompt.username;
        savePwEmailInput.value = prompt.email && prompt.email !== prompt.username ? prompt.email : "";
        savePwEmailRow.hidden = !prompt.email || prompt.email === prompt.username;
        savePwPasswordInput.value = prompt.password;
        savePwPasswordInput.type = "password";
        savePwEyeBtn.innerHTML = EYE_OPEN_SVG;
        savePwEyeBtn.setAttribute("aria-pressed", "false");
        savePwEyeBtn.setAttribute("aria-label", "Show password");
        savePwConfirmBtn.textContent = prompt.isUpdate ? "Update" : "Save";
      }
      savePwFormEl.hidden = false;
      savePwSiteBodyEl.hidden = true;
      savePwPromptEl.hidden = false;
      autofillBtn.classList.add("is-active");
      autofillBtn.setAttribute("aria-expanded", "true");
      requestAnimationFrame(() => positionPasswordModal());
      positionPasswordModal();
      return !wasVisible;
    }

    lastRenderedSavePromptKey = "";
    if (sitePasswordsPopoverOpen) {
      const state = options.state();
      if (!state || !state.toolsVisible || state.activePage.kind !== "web" || state.privateMode) {
        sitePasswordsPopoverOpen = false;
        savePwPromptEl.hidden = true;
        autofillBtn.classList.remove("is-active");
        autofillBtn.setAttribute("aria-expanded", "false");
        return wasVisible;
      }
      savePwFormEl.hidden = true;
      savePwSiteBodyEl.hidden = false;
      savePwPromptEl.hidden = false;
      autofillBtn.classList.add("is-active");
      autofillBtn.setAttribute("aria-expanded", "true");
      renderSitePasswordsList();
      requestAnimationFrame(() => positionPasswordModal());
      positionPasswordModal();
      return !wasVisible;
    }

    savePwPromptEl.hidden = true;
    autofillBtn.classList.remove("is-active");
    autofillBtn.setAttribute("aria-expanded", "false");
    return wasVisible;
  }

  function renderAutofillTrigger(state: ShellSnapshot, editingAddress: boolean): void {
    const hasPrompt = Boolean(state.savePasswordPrompt);
    const show =
      state.activePage.kind === "web" &&
      !state.privateMode &&
      (hasPrompt || Boolean(state.hasSavedLoginForActiveSite)) &&
      (!editingAddress || hasPrompt);
    autofillBtn.hidden = !show;
    autofillBtn.classList.toggle("is-active", hasPrompt || sitePasswordsPopoverOpen);
    autofillBtn.setAttribute("aria-expanded", String(hasPrompt || sitePasswordsPopoverOpen));
    if (!show && sitePasswordsPopoverOpen) {
      sitePasswordsPopoverOpen = false;
      savePwPromptEl.hidden = true;
    }
  }

  function normalizeProcRoleGroup(role: string): Exclude<TmProcFilter, "all"> {
    if (role === "web" || role === "browser" || role === "gpu" || role === "network") {
      return role;
    }
    return "other";
  }

  function procRoleDisplayName(group: Exclude<TmProcFilter, "all">): string {
    switch (group) {
      case "web":
        return "Web Content";
      case "browser":
        return "Browser Main";
      case "gpu":
        return "GPU";
      case "network":
        return "Network";
      default:
        return "Sandbox & Helpers";
    }
  }

  function renderTelemetryAreaChart(
    container: HTMLElement,
    samples: number[],
    opts: {
      gradientId: string;
      stroke: string;
      fillTop: string;
      fillBottom: string;
      minCeiling: number;
      formatTick: (val: number) => string;
    },
  ): void {
    const W = 440;
    const H = 128;
    const padLeft = 46;
    const padRight = 12;
    const padTop = 12;
    const padBottom = 22;
    const plotW = W - padLeft - padRight;
    const plotH = H - padTop - padBottom;

    const data = samples.length > 0 ? samples : [0];
    const rawMax = Math.max(...data, opts.minCeiling);
    const niceMax = Math.max(opts.minCeiling, rawMax * 1.18);
    const midVal = niceMax * 0.5;

    const count = Math.max(data.length, 2);
    const stepX = plotW / Math.max(TM_HISTORY_LIMIT - 1, count - 1);
    const startIdx = Math.max(0, TM_HISTORY_LIMIT - data.length);

    const points = data.map((val, i) => {
      const x = padLeft + (startIdx + i) * stepX;
      const clamped = Math.max(0, Math.min(niceMax, val));
      const y = padTop + plotH - (clamped / niceMax) * plotH;
      return { x, y };
    });

    const linePath =
      points.length === 1
        ? `M ${padLeft.toFixed(1)} ${points[0].y.toFixed(1)} L ${(padLeft + plotW).toFixed(1)} ${points[0].y.toFixed(1)}`
        : points.map((p, idx) => `${idx === 0 ? "M" : "L"} ${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join(" ");

    const firstX = points.length === 1 ? padLeft : points[0].x;
    const lastPt = points[points.length - 1];
    const lastX = points.length === 1 ? padLeft + plotW : lastPt.x;
    const baseY = padTop + plotH;
    const areaPath = `${linePath} L ${lastX.toFixed(1)} ${baseY.toFixed(1)} L ${firstX.toFixed(1)} ${baseY.toFixed(1)} Z`;

    const gridLines = [
      { y: padTop, label: opts.formatTick(niceMax) },
      { y: padTop + plotH * 0.5, label: opts.formatTick(midVal) },
      { y: baseY, label: opts.formatTick(0) },
    ];

    container.innerHTML = `<svg class="tm-chart-svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id="${opts.gradientId}" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="${opts.fillTop}" />
          <stop offset="100%" stop-color="${opts.fillBottom}" />
        </linearGradient>
      </defs>
      ${gridLines
        .map(
          (g) => `<line x1="${padLeft}" y1="${g.y.toFixed(1)}" x2="${W - padRight}" y2="${g.y.toFixed(1)}" stroke="currentColor" stroke-opacity="0.11" stroke-dasharray="3 3" />
          <text x="${padLeft - 6}" y="${(g.y + 3.5).toFixed(1)}" text-anchor="end" font-size="10" fill="currentColor" fill-opacity="0.58">${g.label}</text>`,
        )
        .join("")}
      <path d="${areaPath}" fill="url(#${opts.gradientId})" />
      <path d="${linePath}" fill="none" stroke="${opts.stroke}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" />
      <circle cx="${lastX.toFixed(1)}" cy="${lastPt.y.toFixed(1)}" r="3.6" fill="${opts.stroke}" />
      <text x="${padLeft}" y="${H - 6}" font-size="9.5" fill="currentColor" fill-opacity="0.48">-60s</text>
      <text x="${(padLeft + plotW * 0.5).toFixed(1)}" y="${H - 6}" text-anchor="middle" font-size="9.5" fill="currentColor" fill-opacity="0.48">-30s</text>
      <text x="${W - padRight}" y="${H - 6}" text-anchor="end" font-size="9.5" fill="currentColor" fill-opacity="0.55">Now</text>
    </svg>`;
  }

  function syncTmSortOptions(): void {
    if (tmActiveView === "tabs") {
      tmSortSelect.replaceChildren(
        ...([
          ["status", "Sort: Status"],
          ["title-asc", "Sort: Title (A–Z)"],
          ["url-asc", "Sort: URL (A–Z)"],
        ] as const).map(([val, label]) => {
          const opt = document.createElement("option");
          opt.value = val;
          opt.textContent = label;
          return opt;
        }),
      );
      tmSortSelect.value = tmTabSort;
    } else if (tmActiveView === "processes") {
      tmSortSelect.replaceChildren(
        ...([
          ["memory-desc", "Sort: Memory (High → Low)"],
          ["cpu-desc", "Sort: CPU (High → Low)"],
          ["threads-desc", "Sort: Threads (High → Low)"],
          ["pid-asc", "Sort: PID (Low → High)"],
          ["name-asc", "Sort: Process Name"],
        ] as const).map(([val, label]) => {
          const opt = document.createElement("option");
          opt.value = val;
          opt.textContent = label;
          return opt;
        }),
      );
      tmSortSelect.value = tmProcSort;
    }
  }

  function setTaskManagerView(view: TmView): void {
    tmActiveView = view;
    for (const btn of tmViewTabs) {
      const active = btn.dataset.tmView === view;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", String(active));
    }
    tmViewOverview.hidden = view !== "overview";
    tmViewTabsPanel.hidden = view !== "tabs";
    tmViewProcsPanel.hidden = view !== "processes";
    tmListControls.hidden = view === "overview";
    syncTmSortOptions();
    if (tmLatestSnap) {
      renderTaskManagerSnapshot(tmLatestSnap);
    }
  }

  function buildTaskManagerTabRow(
    tab: TaskManagerSnapshot["tabs"][number],
    compact = false,
  ): HTMLElement {
    const row = document.createElement("div");
    row.className = "task-manager-row";
    row.setAttribute("role", "listitem");

    const left = document.createElement("div");
    left.className = "tm-tab-left";

    const iconWrap = document.createElement("span");
    iconWrap.className = "tm-tab-icon";
    if (tab.faviconDataUrl) {
      const img = document.createElement("img");
      img.src = tab.faviconDataUrl;
      img.alt = "";
      img.decoding = "async";
      iconWrap.append(img);
    } else {
      iconWrap.textContent = (tab.title || "N").trim().charAt(0).toUpperCase() || "N";
    }

    const meta = document.createElement("div");
    meta.className = "task-manager-row-meta";

    const titleLine = document.createElement("div");
    titleLine.className = "tm-row-title-line";
    const title = document.createElement("strong");
    title.textContent = tab.title || "Untitled";
    titleLine.append(title);

    const statusBadge = document.createElement("span");
    statusBadge.className = "tm-status-badge";
    if (tab.isActive) {
      statusBadge.classList.add("is-active");
      statusBadge.textContent = "Active";
    } else if (tab.isSleeping) {
      statusBadge.classList.add("is-sleeping");
      statusBadge.textContent = "Sleeping";
    } else {
      statusBadge.textContent = "Background";
    }
    titleLine.append(statusBadge);

    if (tab.isPlayingAudio) {
      const audioBadge = document.createElement("span");
      audioBadge.className = "tm-status-badge is-audio";
      audioBadge.textContent = tab.isMuted ? "Muted" : "Audio";
      titleLine.append(audioBadge);
    }
    if (tab.isPinned && !compact) {
      const pinBadge = document.createElement("span");
      pinBadge.className = "tm-status-badge";
      pinBadge.textContent = "Pinned";
      titleLine.append(pinBadge);
    }

    const sub = document.createElement("span");
    sub.className = "tm-row-url";
    sub.textContent = tab.url || `nimble://${tab.pageKind}`;

    meta.append(titleLine, sub);
    left.append(iconWrap, meta);

    const actions = document.createElement("div");
    actions.className = "tm-row-actions";

    const currentTabs = options.state()?.tabs ?? [];
    if (!tab.isActive && currentTabs.some((t) => t.id === tab.id)) {
      const switchBtn = document.createElement("button");
      switchBtn.type = "button";
      switchBtn.className = "tm-switch-btn";
      switchBtn.textContent = "Switch";
      switchBtn.addEventListener("click", () => {
        taskManagerDialog.close();
        void options.switchTab(tab.id);
      });
      actions.append(switchBtn);
    }

    const endBtn = document.createElement("button");
    endBtn.type = "button";
    endBtn.className = "site-info-danger-btn";
    endBtn.textContent = compact ? "End" : "End process";
    endBtn.disabled = !tab.canEndProcess;
    endBtn.addEventListener("click", async () => {
      endBtn.disabled = true;
      try {
        const next = await invoke<ShellSnapshot>("end_tab_process", {
          windowLabel: tab.windowLabel,
          tabId: tab.id,
        });
        options.render(next);
        void refreshTaskManager(true);
      } catch (err) {
        options.showToast(String(err));
      }
    });
    actions.append(endBtn);

    row.append(left, actions);
    return row;
  }

  function buildTaskManagerProcRow(
    proc: TaskManagerSnapshot["processes"][number],
    totalMem: number,
    cpuCores: number,
    compact = false,
  ): HTMLElement {
    const row = document.createElement("div");
    row.className = compact ? "task-manager-row" : "task-manager-row tm-proc-row";
    row.setAttribute("role", "listitem");

    const group = normalizeProcRoleGroup(proc.role);
    const memShare = totalMem > 0 ? Math.min(100, (proc.memoryBytes / totalMem) * 100) : 0;
    const cpuCap = Math.max(100, cpuCores * 100);
    const cpuShare = Math.min(100, (proc.cpuPercent / cpuCap) * 100 * 2.2);

    const nameCell = document.createElement("div");
    nameCell.className = "tm-proc-name";
    const dot = document.createElement("span");
    dot.className = `tm-legend-dot tm-role-${group}`;
    const labelWrap = document.createElement("div");
    labelWrap.className = "task-manager-row-meta";
    const title = document.createElement("strong");
    title.textContent = proc.label;
    labelWrap.append(title);
    if (compact) {
      const sub = document.createElement("span");
      sub.className = "tm-row-url";
      sub.textContent = `PID ${proc.pid} · ${proc.threads} threads · ${proc.cpuPercent.toFixed(1)}% CPU`;
      labelWrap.append(sub);
    }
    nameCell.append(dot, labelWrap);

    if (compact) {
      const metric = document.createElement("div");
      metric.className = "tm-metric-cell";
      metric.style.minWidth = "112px";
      const val = document.createElement("strong");
      val.textContent = `${formatBytes(proc.memoryBytes)} (${memShare.toFixed(0)}%)`;
      const bar = document.createElement("div");
      bar.className = "tm-metric-bar";
      const fill = document.createElement("div");
      fill.className = "tm-metric-fill is-ram";
      fill.style.width = `${Math.max(3, memShare)}%`;
      bar.append(fill);
      metric.append(val, bar);
      row.append(nameCell, metric);
      return row;
    }

    const pidCell = document.createElement("span");
    pidCell.className = "tm-proc-pid";
    pidCell.textContent = `PID ${proc.pid} · ${proc.threads}t`;

    const memCell = document.createElement("div");
    memCell.className = "tm-metric-cell";
    const memVal = document.createElement("strong");
    memVal.textContent = `${formatBytes(proc.memoryBytes)} (${memShare.toFixed(1)}%)`;
    const memBar = document.createElement("div");
    memBar.className = "tm-metric-bar";
    const memFill = document.createElement("div");
    memFill.className = "tm-metric-fill is-ram";
    memFill.style.width = `${Math.max(2, memShare)}%`;
    memBar.append(memFill);
    memCell.append(memVal, memBar);

    const cpuCell = document.createElement("div");
    cpuCell.className = "tm-metric-cell";
    const cpuVal = document.createElement("strong");
    cpuVal.textContent = `${proc.cpuPercent.toFixed(1)}%`;
    const cpuBar = document.createElement("div");
    cpuBar.className = "tm-metric-bar";
    const cpuFill = document.createElement("div");
    cpuFill.className = "tm-metric-fill is-cpu";
    cpuFill.style.width = `${proc.cpuPercent > 0 ? Math.max(4, cpuShare) : 0}%`;
    cpuBar.append(cpuFill);
    cpuCell.append(cpuVal, cpuBar);

    row.append(nameCell, pidCell, memCell, cpuCell);
    return row;
  }

  function renderTaskManagerSnapshot(snap: TaskManagerSnapshot): void {
    const cores = Math.max(1, snap.cpuCores || 1);
    const totalThreads = snap.processes.reduce((acc, p) => acc + (p.threads || 1), 0);
    const sleepingTabs = snap.tabs.filter((t) => t.isSleeping).length;
    const awakeTabs = snap.tabs.length - sleepingTabs;
    const audioTabs = snap.tabs.filter((t) => t.isPlayingAudio).length;

    taskManagerSummary.textContent = `${formatBytes(snap.totalMemoryBytes)} RAM · ${snap.totalCpuPercent.toFixed(1)}% CPU · ${snap.tabs.length} tabs · ${snap.processes.length} processes`;
    tmCountTabs.textContent = String(snap.tabs.length);
    tmCountProcs.textContent = String(snap.processes.length);

    // KPI Cards
    const ramPct =
      snap.systemMemoryBytes > 0
        ? (snap.totalMemoryBytes / snap.systemMemoryBytes) * 100
        : 0;
    tmKpiRamValue.textContent = formatBytes(snap.totalMemoryBytes);
    if (currentOs() === "linux") {
      tmKpiRamValue.title = "Includes browser and network processes. Shared RAM is divided proportionally (PSS) when available. Tab previews cover page processes only.";
    }
    tmKpiRamPct.textContent = snap.systemMemoryBytes > 0 ? `${ramPct.toFixed(1)}% of RAM` : "Resident";
    tmKpiRamSub.textContent =
      snap.systemMemoryBytes > 0
        ? `of ${formatBytes(snap.systemMemoryBytes)} system memory`
        : "Browser resident memory";
    tmKpiRamFill.style.width = `${Math.min(100, Math.max(4, ramPct > 0 ? ramPct * 2.5 : 18))}%`;

    tmKpiCpuValue.textContent = `${snap.totalCpuPercent.toFixed(1)}%`;
    tmKpiCpuPeak.textContent = `Peak ${tmPeakCpu.toFixed(1)}%`;
    tmKpiCpuSub.textContent = `Across ${cores} logical ${cores === 1 ? "core" : "cores"}`;
    const cpuNormalized = Math.min(100, (snap.totalCpuPercent / (cores * 100)) * 100 * 3);
    tmKpiCpuFill.style.width = `${snap.totalCpuPercent > 0 ? Math.max(4, cpuNormalized) : 0}%`;

    tmKpiTabsValue.textContent = String(snap.tabs.length);
    tmKpiTabsBadge.textContent = `${awakeTabs} awake`;
    tmKpiTabsSub.textContent = [
      `${sleepingTabs} sleeping`,
      audioTabs > 0 ? `${audioTabs} audio` : null,
    ]
      .filter(Boolean)
      .join(" · ");
    tmKpiTabsFill.style.width = `${snap.tabs.length > 0 ? Math.max(6, (awakeTabs / snap.tabs.length) * 100) : 0}%`;

    const webCount = snap.processes.filter((p) => p.role === "web").length;
    const gpuCount = snap.processes.filter((p) => p.role === "gpu").length;
    const netCount = snap.processes.filter((p) => p.role === "network").length;
    tmKpiProcsValue.textContent = String(snap.processes.length);
    tmKpiProcsThreads.textContent = `${totalThreads} threads`;
    tmKpiProcsSub.textContent = `${webCount} Web · ${gpuCount} GPU · ${netCount} Net`;
    tmKpiProcsFill.style.width = `${Math.min(100, Math.max(12, snap.processes.length * 6))}%`;

    // The selector re-renders from the latest sample on every view change.
    // Only build the active panel, including while searching or sorting.
    if (tmActiveView === "overview") {
      renderTaskOverview(snap, cores);
    } else {
      const query = tmSearchInput.value.trim().toLowerCase();
      if (tmActiveView === "tabs") renderTaskTabs(snap, query);
      else renderTaskProcesses(snap, query, cores);
    }
  }

  function renderTaskOverview(snap: TaskManagerSnapshot, cores: number): void {
    // Live SVG Charts (Overview)
    const ramMbSamples = tmRamHistory.map((bytes) => bytes / (1024 * 1024));
    tmChartRamReadout.textContent = formatBytes(snap.totalMemoryBytes);
    renderTelemetryAreaChart(tmChartRamWrap, ramMbSamples, {
      gradientId: "tm-ram-grad",
      stroke: "#2563eb",
      fillTop: "rgba(37, 99, 235, 0.34)",
      fillBottom: "rgba(37, 99, 235, 0.02)",
      minCeiling: 64,
      formatTick: (mb) => (mb >= 1024 ? `${(mb / 1024).toFixed(1)}G` : `${Math.round(mb)}M`),
    });

    tmChartCpuReadout.textContent = `${snap.totalCpuPercent.toFixed(1)}%`;
    renderTelemetryAreaChart(tmChartCpuWrap, tmCpuHistory, {
      gradientId: "tm-cpu-grad",
      stroke: "#38bdf8",
      fillTop: "rgba(56, 189, 248, 0.34)",
      fillBottom: "rgba(56, 189, 248, 0.02)",
      minCeiling: 20,
      formatTick: (pct) => `${Math.round(pct)}%`,
    });

    // Memory breakdown by role
    const roleOrder: Array<Exclude<TmProcFilter, "all">> = [
      "web",
      "browser",
      "gpu",
      "network",
      "other",
    ];
    const roleTotals = new Map<Exclude<TmProcFilter, "all">, { bytes: number; count: number }>();
    for (const r of roleOrder) roleTotals.set(r, { bytes: 0, count: 0 });
    for (const p of snap.processes) {
      const g = normalizeProcRoleGroup(p.role);
      const bucket = roleTotals.get(g)!;
      bucket.bytes += p.memoryBytes;
      bucket.count += 1;
    }
    tmBreakdownTotal.textContent = `${formatBytes(snap.totalMemoryBytes)} total`;
    tmBreakdownBar.replaceChildren(
      ...roleOrder
        .filter((r) => (roleTotals.get(r)?.bytes ?? 0) > 0)
        .map((r) => {
          const b = roleTotals.get(r)!;
          const pct = snap.totalMemoryBytes > 0 ? (b.bytes / snap.totalMemoryBytes) * 100 : 0;
          const seg = document.createElement("div");
          seg.className = `tm-breakdown-seg tm-role-${r}`;
          seg.style.width = `${pct.toFixed(2)}%`;
          seg.title = `${procRoleDisplayName(r)}: ${formatBytes(b.bytes)} (${pct.toFixed(1)}%)`;
          seg.addEventListener("click", () => {
            tmProcFilter = r;
            syncTmFilterChipStates();
            setTaskManagerView("processes");
          });
          return seg;
        }),
    );
    tmBreakdownLegend.replaceChildren(
      ...roleOrder
        .filter((r) => (roleTotals.get(r)?.count ?? 0) > 0)
        .map((r) => {
          const b = roleTotals.get(r)!;
          const pct = snap.totalMemoryBytes > 0 ? (b.bytes / snap.totalMemoryBytes) * 100 : 0;
          const btn = document.createElement("button");
          btn.type = "button";
          btn.className = "tm-legend-btn";
          const dot = document.createElement("span");
          dot.className = `tm-legend-dot tm-role-${r}`;
          const name = document.createElement("strong");
          name.textContent = procRoleDisplayName(r);
          const meta = document.createElement("span");
          meta.className = "tm-legend-meta";
          meta.textContent = `${formatBytes(b.bytes)} · ${pct.toFixed(0)}% (${b.count})`;
          btn.append(dot, name, meta);
          btn.addEventListener("click", () => {
            tmProcFilter = r;
            syncTmFilterChipStates();
            setTaskManagerView("processes");
          });
          return btn;
        }),
    );

    // Overview quick lists
    const topProcs = [...snap.processes]
      .sort((a, b) => b.memoryBytes - a.memoryBytes)
      .slice(0, 5);
    tmOverviewProcs.replaceChildren(
      ...topProcs.map((p) => buildTaskManagerProcRow(p, snap.totalMemoryBytes, cores, true)),
    );

    const priorityTabs = [...snap.tabs]
      .sort((a, b) => {
        const score = (t: TaskManagerSnapshot["tabs"][number]) =>
          (t.isActive ? 4 : 0) + (t.isPlayingAudio ? 3 : 0) + (!t.isSleeping ? 2 : 0);
        return score(b) - score(a);
      })
      .slice(0, 5);
    tmOverviewTabs.replaceChildren(
      ...priorityTabs.map((t) => buildTaskManagerTabRow(t, true)),
    );
  }

  function renderTaskTabs(snap: TaskManagerSnapshot, query: string): void {
    const filteredTabs = snap.tabs.filter((t) => {
      if (tmTabFilter === "awake" && t.isSleeping) return false;
      if (tmTabFilter === "sleeping" && !t.isSleeping) return false;
      if (tmTabFilter === "audio" && !t.isPlayingAudio) return false;
      if (tmTabFilter === "pinned" && !t.isPinned) return false;
      if (!query) return true;
      return (
        t.title.toLowerCase().includes(query) ||
        t.url.toLowerCase().includes(query) ||
        t.pageKind.toLowerCase().includes(query)
      );
    });
    filteredTabs.sort((a, b) => {
      if (tmTabSort === "title-asc") {
        return (a.title || "").localeCompare(b.title || "");
      }
      if (tmTabSort === "url-asc") {
        return (a.url || "").localeCompare(b.url || "");
      }
      const rank = (t: TaskManagerSnapshot["tabs"][number]) =>
        (t.isActive ? 0 : t.isPlayingAudio ? 1 : !t.isSleeping ? 2 : 3);
      return rank(a) - rank(b);
    });
    taskManagerTabs.replaceChildren(...filteredTabs.map((t) => buildTaskManagerTabRow(t, false)));
    tmTabsEmpty.hidden = filteredTabs.length > 0;
  }

  function renderTaskProcesses(snap: TaskManagerSnapshot, query: string, cores: number): void {
    const filteredProcs = snap.processes.filter((p) => {
      const g = normalizeProcRoleGroup(p.role);
      if (tmProcFilter !== "all" && g !== tmProcFilter) return false;
      if (!query) return true;
      return (
        p.label.toLowerCase().includes(query) ||
        p.role.toLowerCase().includes(query) ||
        String(p.pid).includes(query)
      );
    });
    filteredProcs.sort((a, b) => {
      switch (tmProcSort) {
        case "cpu-desc":
          return b.cpuPercent - a.cpuPercent || b.memoryBytes - a.memoryBytes;
        case "threads-desc":
          return b.threads - a.threads || b.memoryBytes - a.memoryBytes;
        case "pid-asc":
          return a.pid - b.pid;
        case "name-asc":
          return a.label.localeCompare(b.label) || a.pid - b.pid;
        default:
          return b.memoryBytes - a.memoryBytes || b.cpuPercent - a.cpuPercent;
      }
    });
    taskManagerProcs.replaceChildren(
      ...filteredProcs.map((p) => buildTaskManagerProcRow(p, snap.totalMemoryBytes, cores, false)),
    );
    tmProcsEmpty.hidden = filteredProcs.length > 0;
  }

  function syncTmFilterChipStates(): void {
    for (const chip of tmTabFilterChips) {
      chip.classList.toggle("is-active", chip.dataset.tmTabFilter === tmTabFilter);
    }
    for (const chip of tmProcFilterChips) {
      chip.classList.toggle("is-active", chip.dataset.tmProcFilter === tmProcFilter);
    }
  }

  async function refreshTaskManager(force = false): Promise<void> {
    if (!taskManagerDialog.open) return;
    if (tmPaused && !force) return;
    const request = ++tmRequest;
    try {
      const snap = await invoke<TaskManagerSnapshot>("get_task_manager_snapshot");
      if (request !== tmRequest || !taskManagerDialog.open) return;
      tmLatestSnap = snap;
      tmRamHistory.push(snap.totalMemoryBytes);
      if (tmRamHistory.length > TM_HISTORY_LIMIT) tmRamHistory.shift();
      tmCpuHistory.push(snap.totalCpuPercent);
      if (tmCpuHistory.length > TM_HISTORY_LIMIT) tmCpuHistory.shift();
      if (snap.totalCpuPercent > tmPeakCpu) tmPeakCpu = snap.totalCpuPercent;
      renderTaskManagerSnapshot(snap);
    } catch (err) {
      if (request === tmRequest && taskManagerDialog.open) taskManagerSummary.textContent = String(err);
    }
  }

  function openTaskManager(): void {
    options.onBeforeOpenModal();
    tmPaused = false;
    tmPauseBtn.textContent = "Pause";
    tmPauseBtn.setAttribute("aria-pressed", "false");
    tmLivePill.classList.remove("is-paused");
    tmLiveLabel.textContent = "Live · 1.5s";
    tmPeakCpu = 0;
    tmRamHistory = [];
    tmCpuHistory = [];
    tmSearchInput.value = "";
    tmTabFilter = "all";
    tmProcFilter = "all";
    syncTmFilterChipStates();
    setTaskManagerView("overview");
    if (!taskManagerDialog.open) {
      taskManagerDialog.showModal();
    }
    options.syncInput(true);
    void refreshTaskManager(true);
    window.clearInterval(taskManagerTimer);
    taskManagerTimer = window.setInterval(() => void refreshTaskManager(false), 1500);
  }

  function closeTranslateLangMenu(restoreFocus = false): void {
    if (translateLangMenu.hidden) return;
    translateLangMenu.hidden = true;
    translateLangTrigger.setAttribute("aria-expanded", "false");
    if (restoreFocus) translateLangTrigger.focus();
  }

  function setTranslateTargetLang(code: string): void {
    currentTranslateTargetLang = code;
    translateLangTriggerLabel.textContent = LANG_DISPLAY_NAMES[code] ?? code;
    syncSetPreferredLangButton();
  }

  function renderTranslateLangMenuOptions(): void {
    translateLangMenu.replaceChildren(
      ...TRANSLATE_LANGUAGE_OPTIONS.map(({ code, label }) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "glass-select-option";
        btn.setAttribute("role", "option");
        btn.setAttribute("aria-selected", String(code === currentTranslateTargetLang));
        btn.dataset.langCode = code;

        const textSpan = document.createElement("span");
        textSpan.textContent = label;

        const checkSvg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
        checkSvg.setAttribute("class", "glass-select-check");
        checkSvg.setAttribute("width", "14");
        checkSvg.setAttribute("height", "14");
        checkSvg.setAttribute("viewBox", "0 0 24 24");
        checkSvg.setAttribute("fill", "currentColor");
        checkSvg.setAttribute("aria-hidden", "true");
        const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
        path.setAttribute(
          "d",
          "M19.45 6.45a1.45 1.45 0 0 1 0 2.05l-8.4 8.4a1.45 1.45 0 0 1-2.05 0l-4.45-4.45a1.45 1.45 0 1 1 2.05-2.05l3.42 3.43 7.38-7.38a1.45 1.45 0 0 1 2.05 0Z",
        );
        checkSvg.append(path);

        btn.append(textSpan, checkSvg);
        btn.addEventListener("click", () => {
          const changed = code !== currentTranslateTargetLang;
          setTranslateTargetLang(code);
          closeTranslateLangMenu(true);
          if (changed) {
            void runTranslateSelection();
          }
        });
        return btn;
      }),
    );
  }

  function openTranslateLangMenu(): void {
    renderTranslateLangMenuOptions();
    const rect = translateLangTrigger.getBoundingClientRect();
    const menuWidth = Math.max(rect.width, 200);
    const spaceBelow = window.innerHeight - rect.bottom - 14;
    const spaceAbove = rect.top - 14;
    const maxHeight = Math.min(248, Math.max(120, Math.max(spaceBelow, spaceAbove)));
    const openAbove = spaceBelow < 180 && spaceAbove > spaceBelow;

    translateLangMenu.style.width = `${Math.round(menuWidth)}px`;
    translateLangMenu.style.maxHeight = `${Math.round(maxHeight)}px`;
    const left = Math.max(12, Math.min(rect.left, window.innerWidth - menuWidth - 12));
    translateLangMenu.style.left = `${Math.round(left)}px`;
    if (openAbove) {
      translateLangMenu.style.top = "";
      translateLangMenu.style.bottom = `${Math.round(window.innerHeight - rect.top + 6)}px`;
    } else {
      translateLangMenu.style.bottom = "";
      translateLangMenu.style.top = `${Math.round(rect.bottom + 6)}px`;
    }
    translateLangMenu.hidden = false;
    translateLangTrigger.setAttribute("aria-expanded", "true");
    const activeOpt = translateLangMenu.querySelector<HTMLButtonElement>('[aria-selected="true"]');
    activeOpt?.scrollIntoView({ block: "nearest" });
    activeOpt?.focus();
  }

  function syncSetPreferredLangButton(): void {
    const preferred = options.state()?.preferences.translateLanguage ?? "en";
    setPreferredLangBtn.hidden = currentTranslateTargetLang === preferred;
  }

  async function runTranslateSelection(): Promise<void> {
    const text = currentTranslateSource.trim();
    if (!text) return;
    const seq = ++translateSeq;
    const targetLang = currentTranslateTargetLang;
    syncSetPreferredLangButton();
    currentTranslatedResult = "";
    copyTranslationBtn.disabled = true;
    translateResultText.classList.remove("is-error");
    translateResultText.textContent = "Translating…";
    translateDetectedLang.textContent = "Detecting language…";
    try {
      const res = await invoke<TranslateTextResult>("translate_text", {
        text,
        targetLang,
      });
      if (seq !== translateSeq) return;
      currentTranslatedResult = res.translatedText;
      translateResultText.textContent = res.translatedText;
      copyTranslationBtn.disabled = !res.translatedText.trim();
      if (res.detectedSourceLang) {
        const name = LANG_DISPLAY_NAMES[res.detectedSourceLang] ?? res.detectedSourceLang;
        translateDetectedLang.textContent = `Detected language: ${name}`;
      } else {
        translateDetectedLang.textContent = "Translated from highlighted text";
      }
    } catch (err) {
      if (seq !== translateSeq) return;
      translateResultText.classList.add("is-error");
      translateResultText.textContent = String(err);
      translateDetectedLang.textContent = "Translation unavailable";
    }
  }

  function openTranslateSelection(selectedText: string): void {
    const cleaned = selectedText.trim();
    if (!cleaned) return;
    options.onBeforeOpenModal();
    closeTranslateLangMenu();
    currentTranslateSource = cleaned;
    translateSourceText.textContent = cleaned;
    setTranslateTargetLang(options.state()?.preferences.translateLanguage ?? "en");
    if (!translateDialog.open) {
      translateDialog.showModal();
    }
    options.syncInput(true);
    void runTranslateSelection();
  }

  // Event wiring
  syncSettingsView();
  settingsSidebar.addEventListener("click", (event) => {
    const btn = (event.target as HTMLElement | null)?.closest<HTMLButtonElement>("[data-settings-tab]");
    const tab = btn?.dataset.settingsTab;
    if (tab) {
      selectSettingsCategory(tab);
    }
  });
  settingsSidebar.addEventListener("keydown", (event) => {
    const current = document.activeElement as HTMLButtonElement | null;
    const idx = current ? settingsNavButtons.indexOf(current) : -1;
    if (idx < 0) return;
    let nextIdx = -1;
    if (event.key === "ArrowDown") {
      nextIdx = (idx + 1) % settingsNavButtons.length;
    } else if (event.key === "ArrowUp") {
      nextIdx = (idx - 1 + settingsNavButtons.length) % settingsNavButtons.length;
    } else if (event.key === "Home") {
      nextIdx = 0;
    } else if (event.key === "End") {
      nextIdx = settingsNavButtons.length - 1;
    }
    if (nextIdx >= 0) {
      event.preventDefault();
      const targetTab = settingsNavButtons[nextIdx]?.dataset.settingsTab;
      if (targetTab) {
        selectSettingsCategory(targetTab, { focusTab: true });
      }
    }
  });
  settingsSearchInput.addEventListener("input", syncSettingsView);
  settingsSearchInput.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && settingsSearchInput.value) {
      event.preventDefault();
      settingsSearchInput.value = "";
      syncSettingsView();
    }
  });
  loginsSearchInput.addEventListener("input", renderSavedLoginsList);

  tabSleepSelect.addEventListener("change", () => {
    void options.patchPreferences({ tabSleepMinutes: Number(tabSleepSelect.value) });
  });

  sleepExclForm.addEventListener("submit", (event) => {
    event.preventDefault();
    const host = sleepExclInput.value.trim();
    if (!host) return;
    const current = options.state()?.preferences.sleepExclusions ?? [];
    sleepExclInput.value = "";
    void options.patchPreferences({ sleepExclusions: [...current, host] });
  });

  fontFamilySelect.addEventListener("change", () => {
    void options.patchPreferences({ defaultFontFamily: fontFamilySelect.value });
  });
  fontSizeSelect.addEventListener("change", () => {
    void options.patchPreferences({ defaultFontSize: Number(fontSizeSelect.value) });
  });
  minFontSelect.addEventListener("change", () => {
    void options.patchPreferences({ minimumFontSize: Number(minFontSelect.value) });
  });
  caretBrowsingBtn.addEventListener("click", () => {
    const on = caretBrowsingBtn.getAttribute("aria-checked") === "true";
    void options.patchPreferences({ caretBrowsing: !on });
  });

  spellcheckEnabledBtn.addEventListener("click", () => {
    const on = spellcheckEnabledBtn.getAttribute("aria-checked") === "true";
    void options.patchPreferences({ spellcheckEnabled: !on });
  });
  for (const chk of spellcheckLangCheckboxes) {
    chk.addEventListener("change", () => {
      const selected = spellcheckLangCheckboxes.filter((c) => c.checked).map((c) => c.value);
      void options.patchPreferences({ spellcheckLanguages: selected });
    });
  }

  translateLangPrefSelect.addEventListener("change", () => {
    void options.patchPreferences({ translateLanguage: translateLangPrefSelect.value });
  });

  translateEndpointForm.addEventListener("submit", (event) => {
    event.preventDefault();
    void options.patchPreferences({ translateEndpoint: translateEndpointInput.value.trim() });
  });

  loginAddPwEyeBtn.addEventListener("click", () => {
    const showing = loginPassInput.type === "text";
    loginPassInput.type = showing ? "password" : "text";
    loginAddPwEyeBtn.innerHTML = showing ? EYE_OPEN_SVG : EYE_OFF_SVG;
    loginAddPwEyeBtn.setAttribute("aria-pressed", String(!showing));
    loginAddPwEyeBtn.setAttribute("aria-label", showing ? "Show password" : "Hide password");
  });

  savePwEyeBtn.addEventListener("click", () => {
    const showing = savePwPasswordInput.type === "text";
    savePwPasswordInput.type = showing ? "password" : "text";
    savePwEyeBtn.innerHTML = showing ? EYE_OPEN_SVG : EYE_OFF_SVG;
    savePwEyeBtn.setAttribute("aria-pressed", String(!showing));
    savePwEyeBtn.setAttribute("aria-label", showing ? "Show password" : "Hide password");
  });

  addLoginForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      await invoke("save_login_credential", {
        origin: loginOriginInput.value.trim(),
        username: loginUserInput.value.trim(),
        email: loginEmailInput.value.trim() || null,
        siteName: null,
        credentialSecret: loginPassInput.value,
      });
      loginOriginInput.value = "";
      loginUserInput.value = "";
      loginEmailInput.value = "";
      loginPassInput.value = "";
      loginPassInput.type = "password";
      loginAddPwEyeBtn.innerHTML = EYE_OPEN_SVG;
      loginAddPwEyeBtn.setAttribute("aria-pressed", "false");
      options.flashSettingsSaved("Login saved");
      void refreshSavedLogins();
    } catch (err) {
      options.showToast(String(err));
    }
  });

  autofillBtn.addEventListener("click", async () => {
    const state = options.state();
    if (!state || state.privateMode) return;
    if (state.savePasswordPrompt) {
      if (savePwPromptEl.hidden) {
        savePwPromptEl.hidden = false;
        positionPasswordModal();
      } else {
        savePwPromptEl.hidden = true;
      }
      options.syncInput();
      return;
    }
    if (sitePasswordsPopoverOpen) {
      closeSitePasswordsPopover();
      return;
    }
    sitePasswordsPopoverOpen = true;
    await refreshSavedLogins();
    renderSavePasswordPrompt(null);
    options.syncInput();
  });

  savePwFormEl.addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      const next = await invoke<ShellSnapshot>("respond_save_password_prompt", {
        save: true,
        never: false,
        username: savePwUsernameInput.value.trim() || null,
        email: savePwEmailInput.value.trim() || null,
        credentialSecret: savePwPasswordInput.value || null,
        siteName: null,
      });
      lastRenderedSavePromptKey = "";
      options.render(next);
      options.showToast("Password saved to Nimble Password Manager");
      void refreshSavedLogins();
    } catch (err) {
      options.showToast(String(err));
    }
  });

  savePwNeverBtn.addEventListener("click", async () => {
    try {
      const next = await invoke<ShellSnapshot>("respond_save_password_prompt", {
        save: false,
        never: true,
        username: null,
        email: null,
        credentialSecret: null,
        siteName: null,
      });
      lastRenderedSavePromptKey = "";
      options.render(next);
      options.showToast("Nimble won't ask to save passwords for this site");
    } catch (err) {
      options.showToast(String(err));
    }
  });

  savePwDismissBtn.addEventListener("click", async () => {
    if (sitePasswordsPopoverOpen && !options.state()?.savePasswordPrompt) {
      closeSitePasswordsPopover();
      return;
    }
    try {
      const next = await invoke<ShellSnapshot>("respond_save_password_prompt", {
        save: false,
        never: false,
        username: null,
        email: null,
        credentialSecret: null,
        siteName: null,
      });
      lastRenderedSavePromptKey = "";
      options.render(next);
    } catch (err) {
      options.showToast(String(err));
    }
  });

  savePwManagerBtn.addEventListener("click", async () => {
    closeSitePasswordsPopover();
    try {
      const next = await invoke<ShellSnapshot>("open_settings_tab");
      options.render(next);
      selectSettingsCategory("passwords");
      void refreshSavedLogins();
    } catch (err) {
      options.showToast(String(err));
    }
  });

  window.addEventListener("resize", () => {
    if (!savePwPromptEl.hidden) positionPasswordModal();
  });

  setDefaultBrowserBtn.addEventListener("click", async () => {
    setDefaultBrowserBtn.disabled = true;
    try {
      const status = await invoke<DefaultBrowserStatus>("set_as_default_browser");
      await refreshDefaultBrowserStatus();
      const os = currentOs();
      if (status.isDefault) {
        options.showToast("Nimble set as default browser");
      } else if (os === "windows") {
        options.showToast("Opened Windows Default apps — click Set default for Nimble");
      } else if (os === "macos") {
        options.showToast("Opened macOS Settings — select Nimble under Default web browser");
      } else {
        options.showToast("Nimble set as default browser");
      }
    } catch (err) {
      options.showToast(String(err));
      setDefaultBrowserBtn.disabled = false;
    }
  });

  resetAllSettingsBtn.addEventListener("click", async () => {
    if (!resetArmed) {
      resetArmed = true;
      resetAllSettingsBtn.textContent = "Click again to confirm reset";
      window.clearTimeout(resetArmedTimer);
      resetArmedTimer = window.setTimeout(() => {
        resetArmed = false;
        resetAllSettingsBtn.textContent = "Reset to defaults";
      }, 3000);
      return;
    }
    resetArmed = false;
    window.clearTimeout(resetArmedTimer);
    resetAllSettingsBtn.textContent = "Reset to defaults";
    const currentLayout = options.state()?.browserLayout ?? "nimble-floating";
    if (currentLayout !== "nimble-floating" && options.onResetLayoutRestart) {
      await options.onResetLayoutRestart();
      return;
    }
    try {
      const next = await invoke<ShellSnapshot>("reset_preferences_to_defaults");
      options.render(next);
      options.flashSettingsSaved("Reset to defaults");
    } catch (err) {
      options.showToast(String(err));
    }
  });

  for (const btn of tmViewTabs) {
    btn.addEventListener("click", () => {
      const nextView = btn.dataset.tmView as TmView | undefined;
      if (nextView) setTaskManagerView(nextView);
    });
  }
  tmJumpProcsBtn.addEventListener("click", () => setTaskManagerView("processes"));
  tmJumpTabsBtn.addEventListener("click", () => setTaskManagerView("tabs"));
  tmPauseBtn.addEventListener("click", () => {
    tmPaused = !tmPaused;
    tmPauseBtn.textContent = tmPaused ? "Resume" : "Pause";
    tmPauseBtn.setAttribute("aria-pressed", String(tmPaused));
    tmLivePill.classList.toggle("is-paused", tmPaused);
    tmLiveLabel.textContent = tmPaused ? "Paused" : "Live · 1.5s";
    if (!tmPaused) void refreshTaskManager(true);
  });
  tmRefreshBtn.addEventListener("click", () => void refreshTaskManager(true));
  tmSearchInput.addEventListener("input", () => {
    if (tmLatestSnap) renderTaskManagerSnapshot(tmLatestSnap);
  });
  tmSortSelect.addEventListener("change", () => {
    if (tmActiveView === "tabs") tmTabSort = tmSortSelect.value;
    else if (tmActiveView === "processes") tmProcSort = tmSortSelect.value;
    if (tmLatestSnap) renderTaskManagerSnapshot(tmLatestSnap);
  });
  for (const chip of tmTabFilterChips) {
    chip.addEventListener("click", () => {
      const filter = chip.dataset.tmTabFilter as TmTabFilter | undefined;
      if (!filter) return;
      tmTabFilter = filter;
      syncTmFilterChipStates();
      if (tmLatestSnap) renderTaskManagerSnapshot(tmLatestSnap);
    });
  }
  for (const chip of tmProcFilterChips) {
    chip.addEventListener("click", () => {
      const filter = chip.dataset.tmProcFilter as TmProcFilter | undefined;
      if (!filter) return;
      tmProcFilter = filter;
      syncTmFilterChipStates();
      if (tmLatestSnap) renderTaskManagerSnapshot(tmLatestSnap);
    });
  }

  closeTaskManagerBtn.addEventListener("click", () => taskManagerDialog.close());
  taskManagerDialog.addEventListener("click", (event) => {
    if (isBackdropClick(taskManagerDialog, event)) taskManagerDialog.close();
  });
  taskManagerDialog.addEventListener("close", () => {
    if (taskManagerDialog.open) return;
    window.clearInterval(taskManagerTimer);
    ++tmRequest;
    tmLatestSnap = null;
    tmOverviewTabs.replaceChildren();
    tmOverviewProcs.replaceChildren();
    taskManagerTabs.replaceChildren();
    taskManagerProcs.replaceChildren();
    options.alignBackdrop();
    options.syncInput(true);
    if (options.state()?.activePage.kind === "web") options.restoreContentFocus();
  });

  closeTranslateBtn.addEventListener("click", () => translateDialog.close());
  cancelTranslateBtn.addEventListener("click", () => translateDialog.close());
  translateDialog.addEventListener("click", (event) => {
    const target = event.target as HTMLElement | null;
    if (
      !translateLangMenu.hidden &&
      !target?.closest("#translate-lang-menu") &&
      !target?.closest("#translate-lang-trigger")
    ) {
      closeTranslateLangMenu();
      return;
    }
    if (isBackdropClick(translateDialog, event)) translateDialog.close();
  });
  translateDialog.addEventListener("cancel", (event) => {
    if (!translateLangMenu.hidden) {
      event.preventDefault();
      closeTranslateLangMenu(true);
    }
  });
  translateDialog.addEventListener("close", () => {
    closeTranslateLangMenu();
    translateSeq += 1;
    options.alignBackdrop();
    options.syncInput(true);
    if (options.state()?.activePage.kind === "web") options.restoreContentFocus();
  });
  translateLangTrigger.addEventListener("click", () => {
    if (translateLangMenu.hidden) {
      openTranslateLangMenu();
    } else {
      closeTranslateLangMenu();
    }
  });
  translateLangMenu.addEventListener("keydown", (event) => {
    const items = Array.from(translateLangMenu.querySelectorAll<HTMLButtonElement>(".glass-select-option"));
    const idx = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "ArrowDown") {
      event.preventDefault();
      items[(idx + 1 + items.length) % items.length]?.focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      items[(idx - 1 + items.length) % items.length]?.focus();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeTranslateLangMenu(true);
    }
  });
  setPreferredLangBtn.addEventListener("click", async () => {
    const lang = currentTranslateTargetLang;
    const saved = await options.patchPreferences({ translateLanguage: lang });
    if (saved) {
      setPreferredLangBtn.hidden = true;
      const label = LANG_DISPLAY_NAMES[lang] ?? lang;
      options.showToast(`Preferred translation language set to ${label}`);
    }
  });
  copyTranslationBtn.addEventListener("click", async () => {
    if (!currentTranslatedResult) return;
    try {
      await invoke("copy_plain_text", { text: currentTranslatedResult });
      options.showToast("Translation copied");
    } catch (err) {
      options.showToast(String(err));
    }
  });

  resetAllShortcutsBtn.addEventListener("click", async () => {
    stopRecordingShortcut();
    showShortcutStatus("");
    const saved = await options.patchPreferences({ customShortcuts: {} });
    if (saved) options.flashSettingsSaved("Shortcuts reset");
  });

  window.addEventListener(
    "keydown",
    (event) => {
      if (!recordingShortcutId) return;
      event.preventDefault();
      event.stopPropagation();

      if (event.key === "Escape" && !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey) {
        stopRecordingShortcut();
        showShortcutStatus("Shortcut recording cancelled.");
        return;
      }

      const { combo, error } = captureShortcutFromEvent(event, currentOs());
      if (error) {
        showShortcutStatus(error, true);
        return;
      }
      if (!combo) return;

      const targetId = recordingShortcutId;
      const currentMap = options.state()?.preferences.customShortcuts ?? {};
      const conflict = findShortcutConflict(currentMap, targetId, combo, currentOs());
      if (conflict) {
        showShortcutStatus(
          `${formatShortcutDisplay(combo, currentOs())} is already assigned to "${conflict.label}". Pick a different combination or reset "${conflict.label}" first.`,
          true,
        );
        return;
      }

      const nextMap = { ...currentMap, [targetId]: combo };
      stopRecordingShortcut();
      showShortcutStatus("");
      void options.patchPreferences({ customShortcuts: nextMap }).then((saved) => {
        if (saved) options.flashSettingsSaved("Shortcut saved");
      });
    },
    true,
  );

  window.addEventListener("blur", () => {
    if (recordingShortcutId) stopRecordingShortcut();
  });

  return {
    savePwPromptEl,
    isPasswordModalOpen: () => !savePwPromptEl.hidden,
    closePasswordPopover: closeSitePasswordsPopover,
    isTaskManagerOpen: () => taskManagerDialog.open,
    isTranslateOpen: () => translateDialog.open,
    isRecordingShortcut: () => recordingShortcutId !== null,
    onSettingsOpened,
    selectSettingsCategory,
    renderSettingsControls,
    renderSavePasswordPrompt,
    renderAutofillTrigger,
    openTaskManager,
    openTranslateSelection,
  };
}
