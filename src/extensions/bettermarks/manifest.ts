import type { BuiltInExtensionManifest } from "../types";
import logoUrl from "./assets/logo/bettermark_logo.png";
import { BETTERMARKS_DEFAULT_SHORTCUTS } from "./logic";

export const BETTERMARKS_EXTENSION_ID = "bettermarks";
export { BETTERMARKS_DEFAULT_SHORTCUTS };

export const betterMarksManifest: BuiltInExtensionManifest = {
  id: BETTERMARKS_EXTENSION_ID,
  name: "BetterMarks",
  version: "1.4.5",
  description: "Organize and personalize your bookmarks",
  iconUrl: logoUrl,
  shortcutHint: BETTERMARKS_DEFAULT_SHORTCUTS._execute_action,
  permissions: [
    "bookmarks.storage",
    "tabs.readWeb",
    "tabs.openWeb",
    "files.importExport",
    "network.favicons",
    "network.remoteBackgrounds",
    "ui.appearance",
    "ui.shortcuts",
  ],
  blockedInternalSchemes: [
    "about:",
    "tauri:",
    "nimble:",
    "ipc:",
    "asset:",
    "file:",
    "blob:",
    "data:",
    "javascript:",
    "vbscript:",
    "filesystem:",
  ],
  overlay: {
    width: 900,
    height: 675,
    entryPath: "/src/extensions/bettermarks/popup.html",
  },
  commands: [
    {
      id: "trigger_bookmark",
      label: "Save bookmark",
      description: "Instantly save the current tab to a category",
      defaultShortcut: BETTERMARKS_DEFAULT_SHORTCUTS.trigger_bookmark,
    },
    {
      id: "_execute_action",
      label: "Open BetterMarks",
      description: "Toggle the BetterMarks popup overlay",
      defaultShortcut: BETTERMARKS_DEFAULT_SHORTCUTS._execute_action,
    },
    {
      id: "bookmark_all_tabs",
      label: "Bookmark all tabs",
      description: "Save every open tab into a new category",
      defaultShortcut: BETTERMARKS_DEFAULT_SHORTCUTS.bookmark_all_tabs,
    },
  ],
};
