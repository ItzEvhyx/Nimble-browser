import type { BrowserLayout } from "./types";

export interface BrowserLayoutPreset {
  id: BrowserLayout;
  name: string;
  description: string;
}

export const DEFAULT_BROWSER_LAYOUT: BrowserLayout = "nimble-floating";

export const BROWSER_LAYOUT_PRESETS: readonly BrowserLayoutPreset[] = [
  {
    id: "nimble-floating",
    name: "Nimble Floating",
    description: "Minimal tab strip with floating controls revealed on demand.",
  },
  {
    id: "compact",
    name: "Compact",
    description: "Single persistent row with inline tabs, navigation, and wide address bar.",
  },
  {
    id: "utility",
    name: "Utility",
    description: "Two rows with site controls, Shields, and installed Nimble tools upfront.",
  },
  {
    id: "workspace",
    name: "Workspace",
    description: "Two rows pairing tab search and a prominent Workspaces entry.",
  },
  {
    id: "centered",
    name: "Centered",
    description: "Centered address bar with a collapsible tab shelf below for multiple tabs.",
  },
  {
    id: "classic",
    name: "Classic",
    description: "Traditional two-row layout with a wide address bar and compact actions.",
  },
] as const;

export function normalizeBrowserLayout(raw: unknown): BrowserLayout {
  if (typeof raw === "string") {
    const found = BROWSER_LAYOUT_PRESETS.find((preset) => preset.id === raw);
    if (found) return found.id;
  }
  return DEFAULT_BROWSER_LAYOUT;
}

export function isDockedBrowserLayout(layout: BrowserLayout | undefined, appMode = false): boolean {
  if (appMode) return false;
  return normalizeBrowserLayout(layout) !== "nimble-floating";
}

export function computeChromeTopHeight(
  layout: BrowserLayout,
  verticalTabs: boolean,
  tabCount: number,
  fullscreen = false,
  appMode = false,
): number {
  if (fullscreen) return 0;
  if (appMode) return 48;
  switch (layout) {
    case "nimble-floating":
    case "compact":
      return 48;
    case "utility":
    case "workspace":
      return verticalTabs ? 48 : 86;
    case "classic":
      return verticalTabs ? 48 : 94;
    case "centered":
      return verticalTabs || tabCount <= 1 ? 50 : 82;
  }
}

export function canCommitBrowserLayout(
  applied: BrowserLayout,
  draft: BrowserLayout,
  saving: boolean,
): boolean {
  return !saving && applied !== draft;
}
