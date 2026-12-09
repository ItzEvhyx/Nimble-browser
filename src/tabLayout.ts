import type { BrowserTab, LogicalRect, ShellSnapshot, TabAction } from "./types";

type MenuEntry = {
  label: string;
  disabled?: boolean;
  shortcut?: string;
  run: () => void;
};

type TabLayoutOptions = {
  state: () => ShellSnapshot | null;
  tabButton: (id: number) => HTMLButtonElement | null;
  run: (action: TabAction) => Promise<void>;
  reload: (id: number, bypass: boolean) => Promise<void>;
  copyTabQr: (url: string) => Promise<void>;
  syncInput: () => void;
  restoreContentFocus: () => void;
  focusAddress: () => void;
  anotherDialogOpen: () => boolean;
};

export function splitPanes(rect: LogicalRect, ratio: number): [LogicalRect, LogicalRect] {
  const width = Math.max(2, rect.width - 8);
  const minimum = Math.min(180, width / 2);
  const leftWidth = Math.max(minimum, Math.min(width - minimum, Math.round(width * ratio)));
  return [
    { ...rect, width: leftWidth },
    { ...rect, x: rect.x + leftWidth + 8, width: width - leftWidth },
  ];
}

export function promptForVerticalTabs(count: number, vertical: boolean, offered: boolean): boolean {
  return count >= 10 && !vertical && !offered;
}

function siteOrigin(tab: BrowserTab): string | null {
  if (!tab.committedUrl) return null;
  return /^https?:\/\//.test(tab.committedUrl) ? new URL(tab.committedUrl).origin : null;
}

function tabShareableUrl(tab: BrowserTab): string | null {
  const candidate = (tab.committedUrl || tab.url || "").trim();
  if (!/^https?:\/\//i.test(candidate)) return null;
  try {
    return new URL(candidate).toString();
  } catch {
    return null;
  }
}

export function createTabLayout(options: TabLayoutOptions) {
  const menuLayer = document.querySelector<HTMLElement>("#tab-menu-layer")!;
  const menu = document.querySelector<HTMLElement>("#tab-context-menu")!;
  const prompt = document.querySelector<HTMLDialogElement>("#vertical-tabs-prompt")!;
  const accept = document.querySelector<HTMLButtonElement>("#use-vertical-tabs")!;
  const decline = document.querySelector<HTMLButtonElement>("#keep-horizontal-tabs")!;
  const divider = document.querySelector<HTMLElement>("#split-divider")!;
  const blankPane = document.querySelector<HTMLElement>("#split-blank-pane")!;
  const blankButton = document.querySelector<HTMLButtonElement>("#focus-blank-pane")!;
  const errorStatus = document.querySelector<HTMLElement>("#tab-action-error")!;

  let target: { id: number; x: number; y: number; picker: boolean } | null = null;
  let previousFocus: HTMLElement | null = null;
  let menuSignature = "";
  let errorTimer = 0;
  let pendingRatio: number | null = null;
  let resizing = false;
  let resizePointer: number | null = null;
  let blankId: number | null = null;
  const offered = new Set<string>();

  function report(error: unknown) {
    errorStatus.textContent = String(error);
    errorStatus.hidden = false;
    window.clearTimeout(errorTimer);
    errorTimer = window.setTimeout(() => { errorStatus.hidden = true; }, 4500);
  }

  function dismissMenu(restoreFocus = true) {
    const id = target?.id;
    if (id === undefined) return;
    target = null;
    menuSignature = "";
    menuLayer.hidden = true;
    options.tabButton(id)?.setAttribute("aria-expanded", "false");
    if (restoreFocus) (options.tabButton(id) ?? previousFocus)?.focus({ preventScroll: true });
    options.syncInput();
  }

  function closePrompt() {
    if (!prompt.open) return;
    prompt.close();
    options.syncInput();
    const state = options.state();
    if (state?.isNewTab && state.toolsVisible) {
      options.focusAddress();
    } else if (previousFocus?.isConnected && previousFocus.matches("button, input, [tabindex]")) {
      previousFocus.focus({ preventScroll: true });
    } else if (state && state.activePage.kind !== "web") {
      options.tabButton(state.activeTab)?.focus({ preventScroll: true });
    } else {
      options.restoreContentFocus();
    }
  }

  function run(action: TabAction) {
    const restoresTab = ["toggle-mute-site", "toggle-mute-tab", "toggle-pin", "toggle-vertical", "separate-split"].includes(action.kind);
    const id = target?.id;
    dismissMenu(restoresTab);
    void options.run(action).then(() => {
      if (restoresTab && id !== undefined) options.tabButton(id)?.focus({ preventScroll: true });
    }, report);
  }

  function renderMenu(state: ShellSnapshot) {
    if (!target) return;
    const id = target.id;
    const tab = state.tabs.find((item) => item.id === id);
    const active = state.tabs.find((item) => item.id === state.activeTab);
    if (!tab || !active) { dismissMenu(false); return; }
    const web = tab.pageKind === "web";
    const origin = siteOrigin(tab);
    const shareUrl = tabShareableUrl(tab);
    const inSplit = state.splitView?.left === id || state.splitView?.right === id;
    const eligible = state.tabs.filter((item) => item.id !== id && item.pageKind === "web");
    const duplicates = state.tabs.some((item) => item.id !== id && !item.pinned && item.committedUrl === tab.committedUrl);
    const others = state.tabs.some((item) => item.id !== id && !item.pinned);
    const entry = (label: string, kind: "new-after" | "move-to-new-window" | "duplicate" | "toggle-pin"
      | "toggle-mute-tab" | "toggle-mute-site" | "close" | "close-duplicates" | "close-others" | "separate-split", disabled = false): MenuEntry =>
      ({ label, disabled, run: () => run({ kind, id }) });
    const reload = (bypass: boolean): MenuEntry => ({
      label: bypass ? "Force Reload" : "Reload",
      shortcut: bypass ? "Ctrl+Shift+R" : "Ctrl+R",
      disabled: !web,
      run: () => {
        dismissMenu();
        void options.reload(id, bypass).catch(report);
      },
    });

    const groups: MenuEntry[][] = target.picker
      ? [
          [{ label: "Back to tab actions", run: () => {
            if (target) target.picker = false;
            renderMenu(state);
          } }],
          [
            { label: "New tab", run: () => run({ kind: "split", id, partner: null }) },
            ...eligible.map((item) => ({
              label: item.title,
              run: () => run({ kind: "split", id, partner: item.id }),
            })),
          ],
        ]
      : [
          [
            entry("Open new tab to the right", "new-after"),
            entry("Move tab to a new window", "move-to-new-window"),
            inSplit ? entry("Separate split view", "separate-split") : {
              label: "Add tab to split view",
              disabled: !web || active.pageKind !== "web",
              run: () => {
                if (id === state.activeTab && target) {
                  target.picker = true;
                  renderMenu(state);
                } else {
                  run({ kind: "split", id, partner: null });
                }
              },
            },
          ],
          [reload(false), reload(true)],
          [
            {
              label: "Turn link into pastable QR",
              disabled: !shareUrl,
              run: () => {
                dismissMenu(false);
                if (shareUrl) {
                  void options.copyTabQr(shareUrl).catch(report);
                }
              },
            },
          ],
          [
            entry("Duplicate tab", "duplicate"),
            entry(tab.pinned ? "Unpin tab" : "Pin tab", "toggle-pin"),
            entry(tab.muted ? "Unmute tab" : "Mute tab", "toggle-mute-tab"),
            entry(tab.siteMuted ? "Unmute site" : "Mute site", "toggle-mute-site", !origin),
          ],
          [
            entry("Close", "close"),
            entry("Close duplicate tabs", "close-duplicates", !tab.committedUrl || !duplicates),
            entry("Close other tabs", "close-others", !others),
          ],
          [{
            label: state.preferences.verticalTabs ? "Use Horizontal tabs" : "Use Vertical tabs",
            run: () => run({ kind: "toggle-vertical" }),
          }],
        ];

    const signature = JSON.stringify([state.activeTab, target.picker, eligible.map(({ id }) => id), groups]);
    if (signature !== menuSignature) {
      menuSignature = signature;
      menu.replaceChildren();
      groups.forEach((group, index) => {
        if (index > 0) {
          const separator = document.createElement("div");
          separator.setAttribute("role", "separator");
          menu.append(separator);
        }
        for (const item of group) {
          const button = document.createElement("button");
          button.type = "button";
          button.tabIndex = -1;
          button.setAttribute("role", "menuitem");
          button.disabled = item.disabled ?? false;
          const label = document.createElement("span");
          label.textContent = item.label;
          button.append(label);
          if (item.shortcut) {
            const key = document.createElement("kbd");
            key.textContent = item.shortcut;
            button.append(key);
          }
          button.addEventListener("click", item.run);
          menu.append(button);
        }
      });
      menu.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus({ preventScroll: true });
    }
    menu.style.maxHeight = `${state.viewport.height - 16}px`;
    const { width, height } = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(8, Math.min(target.x, state.viewport.width - width - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(target.y, state.viewport.height - height - 8))}px`;
  }

  function openMenu(id: number, x: number, y: number) {
    const state = options.state();
    if (!state || prompt.open || options.anotherDialogOpen()) return;
    dismissMenu(false);
    previousFocus = options.tabButton(id);
    target = { id, x, y, picker: false };
    menuLayer.hidden = false;
    options.tabButton(id)?.setAttribute("aria-expanded", "true");
    renderMenu(state);
    options.syncInput();
  }

  menuLayer.addEventListener("pointerdown", (event) => {
    if (event.target === menuLayer) dismissMenu();
  });
  menuLayer.addEventListener("contextmenu", (event) => event.preventDefault());
  menu.addEventListener("keydown", (event) => {
    if (!["ArrowDown", "ArrowUp", "Home", "End", "Escape", "Tab"].includes(event.key)) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape" || event.key === "Tab") {
      dismissMenu();
      return;
    }
    const buttons = [...menu.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
    if (buttons.length === 0) return;
    const index = buttons.findIndex((button) => button === document.activeElement);
    const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
      : (index + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
    buttons[next].focus();
  });

  accept.addEventListener("click", () => {
    accept.disabled = true;
    void options.run({ kind: "toggle-vertical" }).then(closePrompt, report).finally(() => { accept.disabled = false; });
  });
  decline.addEventListener("click", closePrompt);
  prompt.addEventListener("cancel", (event) => { event.preventDefault(); closePrompt(); });
  blankButton.addEventListener("click", () => {
    if (blankId !== null) {
      void options.run({ kind: "select", id: blankId }).then(() => options.run({ kind: "focus-address" })).catch(report);
    }
  });

  async function flushResize() {
    if (resizing) return;
    resizing = true;
    try {
      while (pendingRatio !== null) {
        const ratio = pendingRatio;
        pendingRatio = null;
        await options.run({ kind: "resize-split", ratio });
      }
    } catch (error) {
      pendingRatio = null;
      report(error);
    } finally {
      resizing = false;
    }
  }

  function resize(ratio: number) {
    pendingRatio = ratio;
    void flushResize();
  }
  function resizeAt(event: PointerEvent) {
    const rect = options.state()?.contentRect;
    if (rect) resize((event.clientX - rect.x - 4) / Math.max(2, rect.width - 8));
  }
  divider.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    resizePointer = event.pointerId;
    divider.setPointerCapture(event.pointerId);
  });
  divider.addEventListener("pointermove", (event) => {
    if (resizePointer === event.pointerId) resizeAt(event);
  });
  divider.addEventListener("pointerup", (event) => {
    if (resizePointer === event.pointerId) resizeAt(event);
  });
  divider.addEventListener("lostpointercapture", () => { resizePointer = null; });
  divider.addEventListener("keydown", (event) => {
    const ratio = options.state()?.splitView?.ratio;
    if (ratio === undefined || !["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    event.stopPropagation();
    resize(event.key === "Home" ? 0 : event.key === "End" ? 1 : ratio + (event.key === "ArrowLeft" ? -0.05 : 0.05));
  });

  function place(element: HTMLElement, rect: LogicalRect) {
    Object.assign(element.style, { left: `${rect.x}px`, top: `${rect.y}px`, width: `${rect.width}px`, height: `${rect.height}px` });
  }

  return {
    openMenu,
    surface: () => prompt.open ? "layout-prompt" : target ? "menu" : null,
    render(state: ShellSnapshot, workspaceChanged: boolean) {
      if (workspaceChanged || state.qrDialog) dismissMenu(false);
      document.body.style.setProperty("--content-left", `${state.contentRect.x}px`);
      const split = state.splitView;
      const visible = split && (split.left === state.activeTab || split.right === state.activeTab) ? split : null;
      const panes = visible ? splitPanes(state.contentRect, visible.ratio) : null;
      const activeRect = panes && visible ? panes[state.activeTab === visible.left ? 0 : 1] : state.contentRect;
      document.body.style.setProperty("--internal-left", `${activeRect.x}px`);
      document.body.style.setProperty("--internal-right", `${Math.max(0, Math.round(state.viewport.width) - activeRect.x - activeRect.width)}px`);
      divider.hidden = !panes;
      blankId = null;
      if (panes && visible) {
        place(divider, { ...panes[0], x: panes[0].x + panes[0].width, width: 8 });
        divider.setAttribute("aria-valuenow", String(Math.round(100 * panes[0].width / (state.contentRect.width - 8))));
        const other = state.activeTab === visible.left ? visible.right : visible.left;
        if (state.tabs.find((item) => item.id === other)?.pageKind === "new-tab") {
          blankId = other;
          place(blankPane, panes[other === visible.left ? 0 : 1]);
        }
      }
      blankPane.hidden = blankId === null;
      renderMenu(state);

      if (prompt.open && (state.preferences.verticalTabs || workspaceChanged || state.tabs.length < 10)) closePrompt();
      const workspace = state.activeWorkspaceId ?? "";
      if (!prompt.open && !target && !options.anotherDialogOpen()
        && promptForVerticalTabs(state.tabs.length, state.preferences.verticalTabs, offered.has(workspace))) {
        offered.add(workspace);
        previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        prompt.showModal();
        decline.focus({ preventScroll: true });
        options.syncInput();
      }
    },
  };
}
