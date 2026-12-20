import { invoke } from "@tauri-apps/api/core";
import type { ShellSnapshot } from "../types";
import type {
  BetterMarksState,
  BuiltInExtensionManifest,
  ExtensionPermission,
  ExtensionTabInfo,
  ImportedJsonResult,
  NimbleExtRpcRequest,
  NimbleExtRpcResponse,
  SavedBgAsset,
} from "./types";

export const METHOD_REQUIRED_PERMISSION: Readonly<Record<string, ExtensionPermission>> = {
  "bettermarks.loadState": "bookmarks.storage",
  "bettermarks.saveState": "bookmarks.storage",
  "bettermarks.saveBgImage": "bookmarks.storage",
  "bettermarks.deleteBgImage": "bookmarks.storage",
  "bettermarks.getBgDataUrl": "bookmarks.storage",
  "bettermarks.importRemoteBg": "network.remoteBackgrounds",
  "bettermarks.getFavicon": "network.favicons",
  "bettermarks.exportJson": "files.importExport",
  "bettermarks.importJson": "files.importExport",
  "bettermarks.setShortcutRecording": "ui.shortcuts",
  "tabs.getActive": "tabs.readWeb",
  "tabs.listOpen": "tabs.readWeb",
  "tabs.openUrls": "tabs.openWeb",
  "ui.getAppearance": "ui.appearance",
};

const MAX_RPC_REQUEST_ID_LEN = 128;
const MAX_RPC_METHOD_LEN = 80;

/**
 * Returns true iff a URL is a standard web http(s) URL that is safe to expose to or open from
 * built-in extensions. Blocks all internal/local/executable schemes (`about:`, `tauri:`,
 * `nimble:`, `file:`, `data:`, `blob:`, `javascript:`, `ipc:`, `asset:`, `filesystem:`).
 */
export function isExtensionAccessibleWebUrl(rawUrl: string | null | undefined): boolean {
  if (!rawUrl) return false;
  const trimmed = rawUrl.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return false;
    }
    return Boolean(parsed.hostname);
  } catch {
    return false;
  }
}

/**
 * Returns true iff a browser tab represents normal web content (`pageKind === "web"` and an
 * `http:` / `https:` URL), blocking browser internal pages (`new-tab`, `settings`, `downloads`,
 * `history`, `pdf-viewer`, `about:*`, `tauri:*`, `file:*`) from extension read/bookmark APIs.
 */
export function isWebTabAccessibleToExtensions(tab: {
  url?: string | null;
  pageKind?: string | null;
}): boolean {
  if (tab.pageKind && tab.pageKind !== "web") {
    return false;
  }
  return isExtensionAccessibleWebUrl(tab.url);
}

export interface ExtensionBridgeDeps {
  getSnapshot: () => ShellSnapshot | null;
  onSnapshot: (snapshot: ShellSnapshot) => void;
  getAppearance?: () => "dark" | "light";
  onShortcutsUpdated?: (shortcuts: BetterMarksState["settings"]["customShortcuts"]) => void;
  getActiveManifest?: () => BuiltInExtensionManifest | null;
  isExtensionDisabled?: (extensionId: string) => boolean;
  invokeCommand?: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
}

export async function dispatchExtensionRpc(
  method: string,
  params: Record<string, unknown> | undefined,
  deps: ExtensionBridgeDeps,
): Promise<unknown> {
  const requiredPermission = METHOD_REQUIRED_PERMISSION[method];
  if (!requiredPermission) {
    throw new Error(`Unsupported extension RPC method: ${method}`);
  }

  if (deps.getActiveManifest) {
    const manifest = deps.getActiveManifest();
    if (!manifest) {
      throw new Error("No active extension authorized for RPC call");
    }
    if (deps.isExtensionDisabled?.(manifest.id)) {
      throw new Error(`Extension '${manifest.id}' is disabled by security policy`);
    }
    if (!manifest.permissions.includes(requiredPermission)) {
      throw new Error(
        `Extension '${manifest.id}' lacks required permission '${requiredPermission}'`,
      );
    }
  }

  const runInvoke = deps.invokeCommand ?? invoke;

  switch (method) {
    case "bettermarks.loadState":
      return runInvoke<BetterMarksState>("ext_bettermarks_load_state");

    case "bettermarks.saveState": {
      const nextState = params?.state as BetterMarksState | undefined;
      if (!nextState) throw new Error("Missing state payload");
      await runInvoke<void>("ext_bettermarks_save_state", { nextState });
      deps.onShortcutsUpdated?.(nextState.settings.customShortcuts);
      return null;
    }

    case "bettermarks.saveBgImage":
      return runInvoke<SavedBgAsset>("ext_bettermarks_save_bg", {
        dataUrl: String(params?.dataUrl ?? ""),
        oldAssetId: (params?.oldAssetId as string | null | undefined) ?? null,
      });

    case "bettermarks.deleteBgImage":
      return runInvoke<void>("ext_bettermarks_delete_bg", {
        assetId: String(params?.assetId ?? ""),
      });

    case "bettermarks.getBgDataUrl":
      return runInvoke<string | null>("ext_bettermarks_get_bg", {
        assetId: String(params?.assetId ?? ""),
      });

    case "bettermarks.importRemoteBg":
      return runInvoke<SavedBgAsset | null>("ext_bettermarks_import_remote_bg", {
        url: String(params?.url ?? ""),
      });

    case "bettermarks.getFavicon":
      return runInvoke<string | null>("ext_bettermarks_get_favicon", {
        domain: String(params?.domain ?? ""),
      });

    case "bettermarks.exportJson":
      return runInvoke<boolean>("ext_bettermarks_export_json", {
        suggestedFilename: String(params?.suggestedFilename ?? "bettermarks-export.json"),
        jsonContent: String(params?.jsonContent ?? "{}"),
      });

    case "bettermarks.importJson":
      return runInvoke<ImportedJsonResult | null>("ext_bettermarks_import_json");

    case "bettermarks.setShortcutRecording":
      return runInvoke<void>("ext_bettermarks_set_shortcut_recording", {
        recording: Boolean(params?.recording),
      });

    case "tabs.getActive": {
      const snap = deps.getSnapshot();
      if (!snap) return null;
      const tab = snap.tabs.find((t) => t.id === snap.activeTab);
      if (!tab) return null;
      const effectiveUrl = tab.url || snap.navigation.url;
      if (!isWebTabAccessibleToExtensions({ url: effectiveUrl, pageKind: tab.pageKind })) {
        return null;
      }
      const info: ExtensionTabInfo = {
        id: tab.id,
        title: tab.title || snap.navigation.title || effectiveUrl,
        url: effectiveUrl,
        pageKind: tab.pageKind,
        faviconDataUrl: tab.faviconDataUrl,
      };
      return info;
    }

    case "tabs.listOpen": {
      const snap = deps.getSnapshot();
      if (!snap) return [];
      return snap.tabs
        .filter((tab) => isWebTabAccessibleToExtensions(tab))
        .map<ExtensionTabInfo>((tab) => ({
          id: tab.id,
          title: tab.title || tab.url,
          url: tab.url,
          pageKind: tab.pageKind,
          faviconDataUrl: tab.faviconDataUrl,
        }));
    }

    case "tabs.openUrls": {
      const urls = Array.isArray(params?.urls)
        ? params.urls.filter(
            (u): u is string => typeof u === "string" && isExtensionAccessibleWebUrl(u),
          )
        : [];
      const active = params?.active !== false;
      if (urls.length === 0) return null;
      const next = await runInvoke<ShellSnapshot>("ext_bettermarks_open_urls", {
        urls,
        active,
      });
      deps.onSnapshot(next);
      return null;
    }

    case "ui.getAppearance": {
      if (deps.getAppearance) return deps.getAppearance();
      return document.documentElement.dataset.appearance === "light" ? "light" : "dark";
    }

    default:
      throw new Error(`Unsupported extension RPC method: ${method}`);
  }
}

export function isValidRpcRequestEnvelope(raw: unknown): raw is NimbleExtRpcRequest {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return false;
  const req = raw as Record<string, unknown>;
  if (req.channel !== "nimble-ext-rpc") return false;
  if (
    typeof req.requestId !== "string" ||
    req.requestId.length === 0 ||
    req.requestId.length > MAX_RPC_REQUEST_ID_LEN
  ) {
    return false;
  }
  if (
    typeof req.method !== "string" ||
    req.method.length === 0 ||
    req.method.length > MAX_RPC_METHOD_LEN
  ) {
    return false;
  }
  if (
    req.params !== undefined &&
    (typeof req.params !== "object" || req.params === null || Array.isArray(req.params))
  ) {
    return false;
  }
  return true;
}

export function bindExtensionBridge(
  getAllowedSource: () => Window | null,
  deps: ExtensionBridgeDeps,
): () => void {
  const onMessage = (event: MessageEvent) => {
    if (event.origin !== window.location.origin) return;
    const allowedSource = getAllowedSource();
    if (!allowedSource || event.source !== allowedSource) return;

    if (!isValidRpcRequestEnvelope(event.data)) {
      return;
    }
    const req = event.data;

    void dispatchExtensionRpc(req.method, req.params, deps)
      .then((result) => {
        const res: NimbleExtRpcResponse = {
          channel: "nimble-ext-rpc-response",
          requestId: req.requestId,
          ok: true,
          result,
        };
        allowedSource.postMessage(res, window.location.origin);
      })
      .catch((err) => {
        const res: NimbleExtRpcResponse = {
          channel: "nimble-ext-rpc-response",
          requestId: req.requestId,
          ok: false,
          error: err instanceof Error ? err.message : String(err),
        };
        allowedSource.postMessage(res, window.location.origin);
      });
  };

  window.addEventListener("message", onMessage);
  return () => window.removeEventListener("message", onMessage);
}
