export type BrowserShortcutActionId =
  | "new-tab"
  | "close-tab"
  | "reopen-closed-tab"
  | "next-tab"
  | "prev-tab"
  | "new-private-window"
  | "toggle-fullscreen"
  | "focus-address-bar"
  | "navigate-back"
  | "navigate-forward"
  | "reload"
  | "hard-reload"
  | "find-in-page"
  | "save-page-as"
  | "zoom-in"
  | "zoom-out"
  | "zoom-reset"
  | "open-downloads"
  | "open-history"
  | "open-settings"
  | "delete-browsing-data"
  | "task-manager"
  | "web-inspector";

export interface BrowserShortcutDef {
  id: BrowserShortcutActionId;
  group: "Tabs & Windows" | "Navigation & Page" | "Pages & Tools";
  label: string;
  description: string;
  defaultCombo: string;
}

export const BROWSER_SHORTCUT_GROUPS: ReadonlyArray<BrowserShortcutDef["group"]> = [
  "Tabs & Windows",
  "Navigation & Page",
  "Pages & Tools",
];

export const BROWSER_SHORTCUT_DEFS: ReadonlyArray<BrowserShortcutDef> = [
  {
    id: "new-tab",
    group: "Tabs & Windows",
    label: "New tab",
    description: "Open a blank tab in the current workspace",
    defaultCombo: "Ctrl+T",
  },
  {
    id: "close-tab",
    group: "Tabs & Windows",
    label: "Close tab",
    description: "Close the currently active tab",
    defaultCombo: "Ctrl+W",
  },
  {
    id: "reopen-closed-tab",
    group: "Tabs & Windows",
    label: "Reopen closed tab",
    description: "Restore the most recently closed tab",
    defaultCombo: "Ctrl+Shift+T",
  },
  {
    id: "next-tab",
    group: "Tabs & Windows",
    label: "Switch to next tab",
    description: "Cycle forward to the next open tab",
    defaultCombo: "Ctrl+Tab",
  },
  {
    id: "prev-tab",
    group: "Tabs & Windows",
    label: "Switch to previous tab",
    description: "Cycle backward to the previous open tab",
    defaultCombo: "Ctrl+Shift+Tab",
  },
  {
    id: "new-private-window",
    group: "Tabs & Windows",
    label: "New private window",
    description: "Launch an isolated ephemeral dark-mode window",
    defaultCombo: "Ctrl+Shift+N",
  },
  {
    id: "toggle-fullscreen",
    group: "Tabs & Windows",
    label: "Toggle fullscreen",
    description: "Enter or exit fullscreen mode",
    defaultCombo: "F11",
  },
  {
    id: "focus-address-bar",
    group: "Navigation & Page",
    label: "Focus address bar",
    description: "Reveal browser tools and focus the URL / search bar",
    defaultCombo: "Ctrl+L",
  },
  {
    id: "navigate-back",
    group: "Navigation & Page",
    label: "Back",
    description: "Navigate to the previous page in tab history",
    defaultCombo: "Ctrl+ArrowLeft",
  },
  {
    id: "navigate-forward",
    group: "Navigation & Page",
    label: "Forward",
    description: "Navigate forward to the next page in tab history",
    defaultCombo: "Ctrl+ArrowRight",
  },
  {
    id: "reload",
    group: "Navigation & Page",
    label: "Reload page",
    description: "Reload the active tab",
    defaultCombo: "Ctrl+R",
  },
  {
    id: "hard-reload",
    group: "Navigation & Page",
    label: "Hard reload",
    description: "Reload bypassing the HTTP cache",
    defaultCombo: "Ctrl+Shift+R",
  },
  {
    id: "find-in-page",
    group: "Navigation & Page",
    label: "Find in page",
    description: "Search text on the current webpage or PDF",
    defaultCombo: "Ctrl+F",
  },
  {
    id: "save-page-as",
    group: "Navigation & Page",
    label: "Save page as",
    description: "Save the current webpage to disk",
    defaultCombo: "Ctrl+S",
  },
  {
    id: "zoom-in",
    group: "Navigation & Page",
    label: "Zoom in",
    description: "Increase page zoom level",
    defaultCombo: "Ctrl++",
  },
  {
    id: "zoom-out",
    group: "Navigation & Page",
    label: "Zoom out",
    description: "Decrease page zoom level",
    defaultCombo: "Ctrl+-",
  },
  {
    id: "zoom-reset",
    group: "Navigation & Page",
    label: "Reset zoom",
    description: "Restore page zoom back to 100%",
    defaultCombo: "Ctrl+0",
  },
  {
    id: "open-downloads",
    group: "Pages & Tools",
    label: "Downloads",
    description: "Open the Downloads history page",
    defaultCombo: "Ctrl+J",
  },
  {
    id: "open-history",
    group: "Pages & Tools",
    label: "History",
    description: "Open the Browsing History page",
    defaultCombo: "Ctrl+H",
  },
  {
    id: "open-settings",
    group: "Pages & Tools",
    label: "Settings",
    description: "Open Nimble Settings",
    defaultCombo: "Ctrl+,",
  },
  {
    id: "delete-browsing-data",
    group: "Pages & Tools",
    label: "Delete browsing data",
    description: "Open the clear history, cookies, and cache dialog",
    defaultCombo: "Ctrl+Shift+Delete",
  },
  {
    id: "task-manager",
    group: "Pages & Tools",
    label: "Task manager",
    description: "Inspect live tab & process CPU and memory usage",
    defaultCombo: "Shift+Escape",
  },
  {
    id: "web-inspector",
    group: "Pages & Tools",
    label: "Web Inspector",
    description: "Toggle developer tools for the active web page",
    defaultCombo: "F12",
  },
];

const SHORTCUT_DEF_MAP: Record<string, BrowserShortcutDef> = Object.fromEntries(
  BROWSER_SHORTCUT_DEFS.map((d) => [d.id, d]),
);

const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta", "OS"]);

const SHIFTED_SYMBOL_MAP: Record<string, string> = {
  "!": "1",
  "@": "2",
  "#": "3",
  $: "4",
  "%": "5",
  "^": "6",
  "&": "7",
  "*": "8",
  "(": "9",
  ")": "0",
  _: "-",
  "+": "=",
  "{": "[",
  "}": "]",
  "|": "\\",
  ":": ";",
  '"': "'",
  "<": ",",
  ">": ".",
  "?": "/",
  "~": "`",
};

export function getDefaultShortcut(actionId: BrowserShortcutActionId, os?: string): string {
  if (os === "macos" && actionId === "save-page-as") {
    return "Ctrl+Alt+S";
  }
  return SHORTCUT_DEF_MAP[actionId]?.defaultCombo ?? "";
}

export function getEffectiveShortcut(
  customShortcuts: Record<string, string> | undefined,
  actionId: BrowserShortcutActionId,
  os?: string,
): string {
  const custom = customShortcuts?.[actionId]?.trim();
  if (custom) return custom;
  return getDefaultShortcut(actionId, os);
}

export function isShortcutCustomized(
  customShortcuts: Record<string, string> | undefined,
  actionId: BrowserShortcutActionId,
  os?: string,
): boolean {
  const defaultCombo = getDefaultShortcut(actionId, os);
  const custom = customShortcuts?.[actionId]?.trim();
  return Boolean(custom && defaultCombo && custom.toLowerCase() !== defaultCombo.toLowerCase());
}

export function getFloatingControlsShortcutDisplay(os: string): string {
  return os === "macos" ? "Cmd+S" : "Alt+S";
}

export function matchesFloatingControlsShortcut(
  event: Pick<KeyboardEvent, "key" | "ctrlKey" | "shiftKey" | "altKey" | "metaKey"> & {
    code?: string;
  },
  os: string,
): boolean {
  if (event.shiftKey) return false;
  const isS = event.key.toLowerCase() === "s" || event.code === "KeyS";
  if (!isS) return false;
  if (os === "macos") {
    return event.metaKey && !event.ctrlKey && !event.altKey;
  }
  return event.altKey && !event.ctrlKey && !event.metaKey;
}

export function formatShortcutDisplay(combo: string, os: string): string {
  const pretty = combo
    .replace(/\bDelete\b/gi, "Del")
    .replace(/\bEscape\b/gi, "Esc")
    .replace(/\bArrowLeft\b/gi, "←")
    .replace(/\bArrowRight\b/gi, "→")
    .replace(/\bArrowUp\b/gi, "↑")
    .replace(/\bArrowDown\b/gi, "↓");
  if (os === "macos") {
    return pretty.replace(/\bCtrl\+/gi, "Cmd+");
  }
  return pretty;
}

export function normalizeEventKeyName(key: string, shiftKey: boolean): string {
  if (!key) return "";
  if (key === " ") return "Space";
  if (/^F([1-9]|1[0-2])$/i.test(key)) return key.toUpperCase();
  if (key === "Escape" || key === "Esc") return "Escape";
  if (key === "Delete" || key === "Del") return "Delete";
  if (key === "Backspace") return "Backspace";
  if (key === "Enter") return "Enter";
  if (key === "Tab") return "Tab";
  if (key === "Home" || key === "End" || key === "PageUp" || key === "PageDown" || key === "Insert") {
    return key;
  }
  if (key.startsWith("Arrow")) return key;
  if (shiftKey && SHIFTED_SYMBOL_MAP[key]) {
    return SHIFTED_SYMBOL_MAP[key];
  }
  if (key.length === 1) {
    return key.toUpperCase();
  }
  return key;
}

export function captureShortcutFromEvent(
  event: Pick<KeyboardEvent, "key" | "ctrlKey" | "shiftKey" | "altKey" | "metaKey">,
  os: string,
): { combo: string | null; error?: string } {
  if (MODIFIER_KEYS.has(event.key)) {
    return { combo: null };
  }

  const keyName = normalizeEventKeyName(event.key, event.shiftKey);
  if (!keyName) {
    return { combo: null };
  }

  const isFunctionKey = /^F([1-9]|1[0-2])$/.test(keyName);
  const primaryPressed = os === "macos" ? event.metaKey : event.ctrlKey;
  const secondarySuper = os === "macos" ? event.ctrlKey : event.metaKey;
  const hasModifier = primaryPressed || event.altKey || event.shiftKey || secondarySuper;

  if (!hasModifier && !isFunctionKey) {
    return {
      combo: null,
      error: "Include Ctrl, Alt, or Shift (or use a function key F1–F12).",
    };
  }

  // Prevent Shift+letter or Shift+digit alone from breaking normal typing in webpages.
  if (
    event.shiftKey &&
    !primaryPressed &&
    !event.altKey &&
    !secondarySuper &&
    !isFunctionKey &&
    keyName !== "Escape" &&
    keyName !== "Delete" &&
    keyName !== "Tab"
  ) {
    return {
      combo: null,
      error: "Combine with Ctrl or Alt so normal typing isn't intercepted.",
    };
  }

  const parts: string[] = [];
  if (primaryPressed) parts.push("Ctrl");
  if (event.shiftKey) parts.push("Shift");
  if (event.altKey) parts.push("Alt");
  if (secondarySuper) parts.push("Super");
  parts.push(keyName);

  return { combo: parts.join("+") };
}

function parseCombo(combo: string): {
  ctrl: boolean;
  shift: boolean;
  alt: boolean;
  superKey: boolean;
  key: string;
} | null {
  let rest = combo.trim();
  if (!rest) return null;
  let ctrl = false;
  let shift = false;
  let alt = false;
  let superKey = false;
  let key = "";

  if (rest.endsWith("++")) {
    key = "+";
    rest = rest.slice(0, -1);
  }

  for (const raw of rest.split("+")) {
    const part = raw.trim();
    if (!part) continue;
    const lower = part.toLowerCase();
    if (lower === "ctrl" || lower === "control") ctrl = true;
    else if (lower === "shift") shift = true;
    else if (lower === "alt" || lower === "option") alt = true;
    else if (lower === "meta" || lower === "super" || lower === "cmd" || lower === "command") {
      superKey = true;
    } else {
      key = part;
    }
  }
  if (!key) return null;
  return { ctrl, shift, alt, superKey, key };
}

function canonicalKeyToken(raw: string, shift: boolean): string {
  const lower = raw.trim().toLowerCase();
  if (lower === "del" || lower === "delete") return "delete";
  if (lower === "esc" || lower === "escape") return "escape";
  if (lower === " " || lower === "space") return "space";
  if (shift && SHIFTED_SYMBOL_MAP[raw]) return SHIFTED_SYMBOL_MAP[raw].toLowerCase();
  if (lower === "+" && shift) return "=";
  return lower;
}

export function matchesBrowserShortcut(
  event: Pick<KeyboardEvent, "key" | "ctrlKey" | "shiftKey" | "altKey" | "metaKey">,
  combo: string,
  os: string,
): boolean {
  const parsed = parseCombo(combo);
  if (!parsed) return false;
  const primaryPressed = os === "macos" ? event.metaKey : event.ctrlKey;
  const secondarySuper = os === "macos" ? event.ctrlKey : event.metaKey;

  if (
    primaryPressed !== parsed.ctrl ||
    event.shiftKey !== parsed.shift ||
    event.altKey !== parsed.alt ||
    secondarySuper !== parsed.superKey
  ) {
    return false;
  }

  const expected = canonicalKeyToken(parsed.key, parsed.shift);
  const actual = canonicalKeyToken(event.key, event.shiftKey);
  return Boolean(expected) && expected === actual;
}

export function findShortcutConflict(
  customShortcuts: Record<string, string> | undefined,
  actionId: BrowserShortcutActionId,
  candidateCombo: string,
  os?: string,
): BrowserShortcutDef | null {
  const target = candidateCombo.trim().toLowerCase();
  for (const def of BROWSER_SHORTCUT_DEFS) {
    if (def.id === actionId) continue;
    const active = getEffectiveShortcut(customShortcuts, def.id, os).toLowerCase();
    if (active === target) {
      return def;
    }
  }
  return null;
}

export interface CheatSheetItem {
  label: string;
  combo: string;
}

export interface CheatSheetGroup {
  title: string;
  items: CheatSheetItem[];
}

export function buildFloatingModeCheatSheet(
  customShortcuts: Record<string, string> | undefined,
  os: string,
): CheatSheetGroup[] {
  const fmt = (actionId: BrowserShortcutActionId) =>
    formatShortcutDisplay(getEffectiveShortcut(customShortcuts, actionId, os), os);

  return [
    {
      title: "Floating Controls & Navigation",
      items: [
        {
          label: "Reveal controls & address bar",
          combo: `${getFloatingControlsShortcutDisplay(os)} or ${fmt("focus-address-bar")}`,
        },
        { label: "Hide floating controls", combo: "Esc" },
        { label: "Back / Forward", combo: `${fmt("navigate-back")} / ${fmt("navigate-forward")}` },
        { label: "Reload page", combo: fmt("reload") },
        { label: "Find in page", combo: fmt("find-in-page") },
      ],
    },
    {
      title: "Tabs & Windows",
      items: [
        { label: "New tab", combo: fmt("new-tab") },
        { label: "Close tab", combo: fmt("close-tab") },
        { label: "Reopen closed tab", combo: fmt("reopen-closed-tab") },
        { label: "Switch tabs", combo: `${fmt("next-tab")} / ${fmt("prev-tab")}` },
        { label: "New private window", combo: fmt("new-private-window") },
        { label: "Toggle fullscreen", combo: fmt("toggle-fullscreen") },
      ],
    },
    {
      title: "Pages & Tools",
      items: [
        { label: "History", combo: fmt("open-history") },
        { label: "Downloads", combo: fmt("open-downloads") },
        { label: "Settings", combo: fmt("open-settings") },
        { label: "Web Inspector", combo: fmt("web-inspector") },
      ],
    },
  ];
}
