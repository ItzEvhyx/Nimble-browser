import { invoke } from "@tauri-apps/api/core";
import type { ShellSnapshot } from "../types";
import type {
  BetterMarksState,
  ExtensionTabInfo,
  ImportedJsonResult,
  NimbleExtRpcRequest,
  NimbleExtRpcResponse,
  SavedBgAsset,
} from "./types";

export interface ExtensionBridgeDeps {
  getSnapshot: () => ShellSnapshot | null;
  onSnapshot: (snapshot: ShellSnapshot) => void;
  getAppearance?: () => "dark" | "light";
  onShortcutsUpdated?: (shortcuts: BetterMarksState["settings"]["customShortcuts"]) => void;
}

export async function dispatchExtensionRpc(
  method: string,
  params: Record<string, unknown> | undefined,
  deps: ExtensionBridgeDeps,
): Promise<unknown> {
  switch (method) {
    case "bettermarks.loadState":
      return invoke<BetterMarksState>("ext_bettermarks_load_state");

    case "bettermarks.saveState": {
      const nextState = params?.state as BetterMarksState | undefined;
      if (!nextState) throw new Error("Missing state payload");
      await invoke<void>("ext_bettermarks_save_state", { nextState });
      deps.onShortcutsUpdated?.(nextState.settings.customShortcuts);
      return null;
    }

    case "bettermarks.saveBgImage":
      return invoke<SavedBgAsset>("ext_bettermarks_save_bg", {
        dataUrl: String(params?.dataUrl ?? ""),
        oldAssetId: (params?.oldAssetId as string | null | undefined) ?? null,
      });

    case "bettermarks.deleteBgImage":
      return invoke<void>("ext_bettermarks_delete_bg", {
        assetId: String(params?.assetId ?? ""),
      });

    case "bettermarks.getBgDataUrl":
      return invoke<string | null>("ext_bettermarks_get_bg", {
        assetId: String(params?.assetId ?? ""),
      });

    case "bettermarks.importRemoteBg":
      return invoke<SavedBgAsset | null>("ext_bettermarks_import_remote_bg", {
        url: String(params?.url ?? ""),
      });

    case "bettermarks.getFavicon":
      return invoke<string | null>("ext_bettermarks_get_favicon", {
        domain: String(params?.domain ?? ""),
      });

    case "bettermarks.exportJson":
      return invoke<boolean>("ext_bettermarks_export_json", {
        suggestedFilename: String(params?.suggestedFilename ?? "bettermarks-export.json"),
        jsonContent: String(params?.jsonContent ?? "{}"),
      });

    case "bettermarks.importJson":
      return invoke<ImportedJsonResult | null>("ext_bettermarks_import_json");

    case "bettermarks.setShortcutRecording":
      return invoke<void>("ext_bettermarks_set_shortcut_recording", {
        recording: Boolean(params?.recording),
      });

    case "tabs.getActive": {
      const snap = deps.getSnapshot();
      if (!snap) return null;
      const tab = snap.tabs.find((t) => t.id === snap.activeTab);
      if (!tab) return null;
      const info: ExtensionTabInfo = {
        id: tab.id,
        title: tab.title || snap.navigation.title || tab.url,
        url: tab.url || snap.navigation.url,
        pageKind: tab.pageKind,
        faviconDataUrl: tab.faviconDataUrl,
      };
      return info;
    }

    case "tabs.listOpen": {
      const snap = deps.getSnapshot();
      if (!snap) return [];
      return snap.tabs.map<ExtensionTabInfo>((tab) => ({
        id: tab.id,
        title: tab.title || tab.url,
        url: tab.url,
        pageKind: tab.pageKind,
        faviconDataUrl: tab.faviconDataUrl,
      }));
    }

    case "tabs.openUrls": {
      const urls = Array.isArray(params?.urls)
        ? params.urls.filter((u): u is string => typeof u === "string")
        : [];
      const active = params?.active !== false;
      if (urls.length === 0) return null;
      const next = await invoke<ShellSnapshot>("ext_bettermarks_open_urls", {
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

export function bindExtensionBridge(
  getAllowedSource: () => Window | null,
  deps: ExtensionBridgeDeps,
): () => void {
  const onMessage = (event: MessageEvent) => {
    if (event.origin !== window.location.origin) return;
    const allowedSource = getAllowedSource();
    if (!allowedSource || event.source !== allowedSource) return;

    const req = event.data as NimbleExtRpcRequest | undefined;
    if (!req || req.channel !== "nimble-ext-rpc" || !req.requestId || !req.method) {
      return;
    }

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
