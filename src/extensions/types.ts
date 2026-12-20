export type ExtensionPermission =
  | "bookmarks.storage"
  | "tabs.readWeb"
  | "tabs.openWeb"
  | "files.importExport"
  | "network.favicons"
  | "network.remoteBackgrounds"
  | "ui.appearance"
  | "ui.shortcuts";

export const EXTENSION_PERMISSION_LABELS: Record<ExtensionPermission, string> = {
  "bookmarks.storage": "Store bookmarks and local themes in Nimble profile",
  "tabs.readWeb": "Read titles and URLs of open web tabs (excludes internal pages)",
  "tabs.openWeb": "Open http(s) bookmarks in browser tabs",
  "files.importExport": "Import and export bookmark JSON files you select",
  "network.favicons": "Fetch website icons directly from bookmarked origins",
  "network.remoteBackgrounds": "Download HTTPS background images you import",
  "ui.appearance": "Read Nimble dark/light appearance mode",
  "ui.shortcuts": "Register keyboard shortcuts for this extension",
};

export interface ExtensionCommandDef {
  id: string;
  label: string;
  description: string;
  defaultShortcut: string;
}

export interface ExtensionOverlaySpec {
  width: number;
  height: number;
  entryPath: string;
}

export interface BuiltInExtensionManifest {
  id: string;
  name: string;
  version: string;
  description: string;
  iconUrl: string;
  shortcutHint?: string;
  permissions: readonly ExtensionPermission[];
  blockedInternalSchemes: readonly string[];
  overlay: ExtensionOverlaySpec;
  commands: ExtensionCommandDef[];
}

export interface BetterMarksBookmark {
  id: string;
  name: string;
  url: string;
  pinned?: boolean;
}

export interface BetterMarksCategory {
  id: string;
  name: string;
  bg: string | null;
  bgAssetId?: string | null;
  bgPublicId?: string | null;
  bookmarks: BetterMarksBookmark[];
}

export interface BetterMarksCustomFont {
  label: string;
  family: string;
  url: string;
}

export interface BetterMarksShortcutMap {
  trigger_bookmark: string;
  _execute_action: string;
  bookmark_all_tabs: string;
}

export interface BetterMarksSettings {
  accent: string;
  font: string;
  bg: string;
  bgType: "auto" | "none" | "gradient" | "color" | "image";
  bgAssetId?: string | null;
  bgPublicId?: string | null;
  modalBg: string | null;
  customFonts: BetterMarksCustomFont[];
  sidebarHidden: boolean;
  favouritesBg: string | null;
  favouritesBgAssetId?: string | null;
  favouritesBgId?: string | null;
  importBg?: string | null;
  importBgId?: string | null;
  dimOpacity?: number;
  customShortcuts?: BetterMarksShortcutMap;
}

export interface BetterMarksState {
  version: number;
  selectedCategoryId: string | null;
  settings: BetterMarksSettings;
  categories: BetterMarksCategory[];
}

export interface ExtensionTabInfo {
  id: number;
  title: string;
  url: string;
  pageKind: string;
  faviconDataUrl: string | null;
}

export interface SavedBgAsset {
  assetId: string;
  dataUrl: string;
}

export interface ImportedJsonResult {
  filename: string;
  content: string;
}

export interface NimbleExtRpcRequest {
  channel: "nimble-ext-rpc";
  requestId: string;
  method: string;
  params?: Record<string, unknown>;
}

export interface NimbleExtRpcResponse {
  channel: "nimble-ext-rpc-response";
  requestId: string;
  ok: boolean;
  result?: unknown;
  error?: string;
}

export interface NimbleExtHostEvent {
  channel: "nimble-ext-event";
  event: "state-updated" | "focus-overlay" | "appearance-changed";
  payload?: unknown;
}
