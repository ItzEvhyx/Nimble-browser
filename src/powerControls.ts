import { invoke } from "@tauri-apps/api/core";
import { isBackdropClick } from "./dialog";
import { formatBytes } from "./overlayCoordinator";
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
  syncInput: (force?: boolean) => void;
  alignBackdrop: () => void;
  restoreContentFocus: () => void;
  onBeforeOpenModal: () => void;
}

export function createPowerControls(options: PowerControlsOptions) {
  // Settings Search
  const settingsSearchInput = document.getElementById("settings-search-input") as HTMLInputElement;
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

  // Passwords & Autofill
  const addLoginForm = document.getElementById("settings-add-login-form") as HTMLFormElement;
  const loginOriginInput = document.getElementById("login-add-origin") as HTMLInputElement;
  const loginUserInput = document.getElementById("login-add-username") as HTMLInputElement;
  const loginPassInput = document.getElementById("login-add-password") as HTMLInputElement;
  const loginsSearchInput = document.getElementById("settings-logins-search") as HTMLInputElement;
  const loginsList = document.getElementById("settings-logins-list") as HTMLUListElement;
  const loginsEmpty = document.getElementById("settings-logins-empty") as HTMLElement;
  const autofillBtn = document.getElementById("btn-autofill") as HTMLButtonElement;
  const savePwPromptEl = document.getElementById("save-password-prompt") as HTMLElement;
  const savePwTitleEl = document.getElementById("save-pw-title") as HTMLElement;
  const savePwCopyEl = document.getElementById("save-pw-copy") as HTMLElement;
  const savePwConfirmBtn = document.getElementById("btn-save-pw-confirm") as HTMLButtonElement;
  const savePwDismissBtn = document.getElementById("btn-save-pw-dismiss") as HTMLButtonElement;
  const savePwNeverBtn = document.getElementById("btn-save-pw-never") as HTMLButtonElement;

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

  let taskManagerTimer = 0;
  let lastSleepExclKey = "";
  let resetArmed = false;
  let resetArmedTimer = 0;
  let cachedLogins: SavedLoginSummary[] = [];
  let spellcheckAvailable: boolean | null = null;
  let currentTranslateSource = "";
  let currentTranslatedResult = "";
  let currentTranslateTargetLang = "en";
  let translateSeq = 0;

  function filterSettingsCards(): void {
    const query = settingsSearchInput.value.trim().toLowerCase();
    const cards = Array.from(settingsGrid.querySelectorAll<HTMLElement>(".settings-card"));
    let visibleCount = 0;
    for (const card of cards) {
      if (!query) {
        card.hidden = false;
        visibleCount += 1;
        continue;
      }
      const text = (card.textContent ?? "").toLowerCase();
      const match = text.includes(query);
      card.hidden = !match;
      if (match) visibleCount += 1;
    }
    settingsSearchEmpty.hidden = visibleCount > 0;
  }

  function renderSettingsControls(prefs: UserPreferences): void {
    tabSleepSelect.value = String(prefs.tabSleepMinutes ?? 120);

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
    if (document.activeElement !== translateEndpointInput) {
      translateEndpointInput.value = prefs.translateEndpoint ?? "";
    }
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
      if (!status.available) {
        spellcheckNoteEl.textContent =
          "No system spellcheck dictionaries detected. Install hunspell + hunspell-en_us to activate GTK spellcheck.";
      } else {
        const count = status.availableLanguages.length;
        spellcheckNoteEl.textContent =
          count > 0
            ? `Uses WebKitGTK's local spellchecker (${count} system ${count === 1 ? "dictionary" : "dictionaries"} installed).`
            : "Uses WebKitGTK's built-in local spellchecker.";
      }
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
        defaultBrowserStatusEl.textContent = "xdg-settings is unavailable on this system.";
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

  function renderSavedLoginsList(): void {
    const query = loginsSearchInput.value.trim().toLowerCase();
    loginsSearchInput.hidden = cachedLogins.length < 2;
    const filtered = query
      ? cachedLogins.filter(
          (entry) =>
            entry.origin.toLowerCase().includes(query) ||
            entry.username.toLowerCase().includes(query),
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
        li.className = "settings-permissions-item";

        const meta = document.createElement("div");
        meta.className = "settings-permissions-item-meta";
        const originEl = document.createElement("strong");
        originEl.textContent = entry.origin;
        const userEl = document.createElement("span");
        userEl.textContent = entry.username;
        const pwPreview = document.createElement("code");
        pwPreview.className = "settings-login-pw-preview";
        pwPreview.hidden = true;
        meta.append(originEl, userEl, pwPreview);

        const actions = document.createElement("div");
        actions.className = "settings-login-actions";

        let revealed = false;
        const revealBtn = document.createElement("button");
        revealBtn.type = "button";
        revealBtn.className = "settings-dir-btn is-subtle";
        revealBtn.textContent = "Show";
        revealBtn.addEventListener("click", async () => {
          if (revealed) {
            revealed = false;
            pwPreview.textContent = "";
            pwPreview.hidden = true;
            revealBtn.textContent = "Show";
            return;
          }
          try {
            const pw = await invoke<string>("reveal_login_password", { id: entry.id });
            revealed = true;
            pwPreview.textContent = pw;
            pwPreview.hidden = false;
            revealBtn.textContent = "Hide";
          } catch (err) {
            options.showToast(String(err));
          }
        });

        const copyBtn = document.createElement("button");
        copyBtn.type = "button";
        copyBtn.className = "settings-dir-btn is-subtle";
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
        delBtn.className = "settings-dir-btn is-subtle";
        delBtn.textContent = "Delete";
        delBtn.addEventListener("click", async () => {
          delBtn.disabled = true;
          await invoke("delete_saved_login", { id: entry.id });
          void refreshSavedLogins();
        });

        actions.append(revealBtn, copyBtn, delBtn);
        li.append(meta, actions);
        return li;
      }),
    );
  }

  async function refreshSavedLogins(): Promise<void> {
    try {
      cachedLogins = await invoke<SavedLoginSummary[]>("list_saved_logins");
      renderSavedLoginsList();
    } catch {
      // Private mode or unavailable
    }
  }

  function renderSavePasswordPrompt(prompt: PendingSavePasswordPrompt | null): boolean {
    const wasVisible = !savePwPromptEl.hidden;
    if (!prompt) {
      savePwPromptEl.hidden = true;
      return wasVisible;
    }
    savePwTitleEl.textContent = prompt.isUpdate ? "Update saved password?" : "Save password?";
    savePwCopyEl.textContent = `${prompt.username} · ${prompt.origin}`;
    savePwConfirmBtn.textContent = prompt.isUpdate ? "Update" : "Save";
    savePwPromptEl.hidden = false;
    return !wasVisible;
  }

  function renderAutofillTrigger(state: ShellSnapshot, editingAddress: boolean): void {
    const show =
      state.activePage.kind === "web" &&
      !state.privateMode &&
      Boolean(state.hasSavedLoginForActiveSite) &&
      !editingAddress;
    autofillBtn.hidden = !show;
  }

  async function refreshTaskManager(): Promise<void> {
    if (!taskManagerDialog.open) return;
    try {
      const snap = await invoke<TaskManagerSnapshot>("get_task_manager_snapshot");
      taskManagerSummary.textContent = `${formatBytes(snap.totalMemoryBytes)} RAM · ${snap.totalCpuPercent.toFixed(1)}% CPU · ${snap.processes.length} processes`;

      taskManagerTabs.replaceChildren(
        ...snap.tabs.map((tab) => {
          const row = document.createElement("div");
          row.className = "task-manager-row";
          row.setAttribute("role", "listitem");

          const meta = document.createElement("div");
          meta.className = "task-manager-row-meta";
          const title = document.createElement("strong");
          title.textContent = tab.title || "Untitled";
          const tags = [
            tab.isActive ? "Active" : tab.isSleeping ? "Sleeping" : "Background",
            tab.isPlayingAudio ? "Audio" : null,
            tab.url || `nimble://${tab.pageKind}`,
          ]
            .filter(Boolean)
            .join(" · ");
          const sub = document.createElement("span");
          sub.textContent = tags;
          meta.append(title, sub);

          const endBtn = document.createElement("button");
          endBtn.type = "button";
          endBtn.className = "site-info-danger-btn";
          endBtn.textContent = "End process";
          endBtn.disabled = !tab.canEndProcess;
          endBtn.addEventListener("click", async () => {
            endBtn.disabled = true;
            try {
              const next = await invoke<ShellSnapshot>("end_tab_process", {
                windowLabel: tab.windowLabel,
                tabId: tab.id,
              });
              options.render(next);
              void refreshTaskManager();
            } catch (err) {
              options.showToast(String(err));
            }
          });

          row.append(meta, endBtn);
          return row;
        }),
      );

      taskManagerProcs.replaceChildren(
        ...snap.processes.map((proc) => {
          const row = document.createElement("div");
          row.className = "task-manager-row";
          row.setAttribute("role", "listitem");

          const meta = document.createElement("div");
          meta.className = "task-manager-row-meta";
          const title = document.createElement("strong");
          title.textContent = `${proc.label} (PID ${proc.pid})`;
          const sub = document.createElement("span");
          sub.textContent = `${formatBytes(proc.memoryBytes)} · ${proc.cpuPercent.toFixed(1)}% CPU`;
          meta.append(title, sub);

          row.append(meta);
          return row;
        }),
      );
    } catch (err) {
      taskManagerSummary.textContent = String(err);
    }
  }

  function openTaskManager(): void {
    options.onBeforeOpenModal();
    if (!taskManagerDialog.open) {
      taskManagerDialog.showModal();
    }
    options.syncInput(true);
    void refreshTaskManager();
    window.clearInterval(taskManagerTimer);
    taskManagerTimer = window.setInterval(() => void refreshTaskManager(), 1500);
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
  settingsSearchInput.addEventListener("input", filterSettingsCards);
  settingsSearchInput.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && settingsSearchInput.value) {
      event.preventDefault();
      settingsSearchInput.value = "";
      filterSettingsCards();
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

  addLoginForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      await invoke("save_login_credential", {
        origin: loginOriginInput.value.trim(),
        username: loginUserInput.value.trim(),
        password: loginPassInput.value,
      });
      loginOriginInput.value = "";
      loginUserInput.value = "";
      loginPassInput.value = "";
      options.flashSettingsSaved("Login saved");
      void refreshSavedLogins();
    } catch (err) {
      options.showToast(String(err));
    }
  });

  autofillBtn.addEventListener("click", async () => {
    try {
      const filled = await invoke<boolean>("autofill_active_tab");
      options.showToast(filled ? "Login autofilled" : "No password field found on this page");
    } catch (err) {
      options.showToast(String(err));
    }
  });

  savePwConfirmBtn.addEventListener("click", async () => {
    const next = await invoke<ShellSnapshot>("respond_save_password_prompt", { save: true });
    options.render(next);
    options.showToast("Login saved to encrypted vault");
    void refreshSavedLogins();
  });
  for (const btn of [savePwDismissBtn, savePwNeverBtn]) {
    btn.addEventListener("click", async () => {
      const next = await invoke<ShellSnapshot>("respond_save_password_prompt", { save: false });
      options.render(next);
    });
  }

  setDefaultBrowserBtn.addEventListener("click", async () => {
    setDefaultBrowserBtn.disabled = true;
    try {
      await invoke<DefaultBrowserStatus>("set_as_default_browser");
      await refreshDefaultBrowserStatus();
      options.showToast("Nimble set as default browser");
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
    try {
      const next = await invoke<ShellSnapshot>("reset_preferences_to_defaults");
      options.render(next);
      options.flashSettingsSaved("Reset to defaults");
    } catch (err) {
      options.showToast(String(err));
    }
  });

  closeTaskManagerBtn.addEventListener("click", () => taskManagerDialog.close());
  taskManagerDialog.addEventListener("click", (event) => {
    if (isBackdropClick(taskManagerDialog, event)) taskManagerDialog.close();
  });
  taskManagerDialog.addEventListener("close", () => {
    window.clearInterval(taskManagerTimer);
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

  return {
    savePwPromptEl,
    isTaskManagerOpen: () => taskManagerDialog.open,
    isTranslateOpen: () => translateDialog.open,
    onSettingsOpened,
    renderSettingsControls,
    renderSavePasswordPrompt,
    renderAutofillTrigger,
    openTaskManager,
    openTranslateSelection,
  };
}
