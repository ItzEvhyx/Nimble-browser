import type {
  BetterMarksState,
  ExtensionTabInfo,
  ImportedJsonResult,
  NimbleExtRpcRequest,
  NimbleExtRpcResponse,
  SavedBgAsset,
} from "./types";

let reqSeq = 0;

function callHost<T>(method: string, params?: Record<string, unknown>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const requestId = `ext_${Date.now()}_${++reqSeq}`;
    const targetOrigin = window.location.origin;

    const onMessage = (event: MessageEvent) => {
      if (event.origin !== targetOrigin) return;
      const data = event.data as NimbleExtRpcResponse | undefined;
      if (!data || data.channel !== "nimble-ext-rpc-response" || data.requestId !== requestId) {
        return;
      }
      window.removeEventListener("message", onMessage);
      if (data.ok) {
        resolve(data.result as T);
      } else {
        reject(new Error(data.error || `RPC failed: ${method}`));
      }
    };

    window.addEventListener("message", onMessage);

    const msg: NimbleExtRpcRequest = {
      channel: "nimble-ext-rpc",
      requestId,
      method,
      params,
    };

    window.parent.postMessage(msg, targetOrigin);
  });
}

export const nimbleExt = {
  bettermarks: {
    loadState(): Promise<BetterMarksState> {
      return callHost<BetterMarksState>("bettermarks.loadState");
    },
    saveState(state: BetterMarksState): Promise<void> {
      return callHost<void>("bettermarks.saveState", { state });
    },
    saveBgImage(dataUrl: string, oldAssetId?: string | null): Promise<SavedBgAsset> {
      return callHost<SavedBgAsset>("bettermarks.saveBgImage", {
        dataUrl,
        oldAssetId: oldAssetId ?? null,
      });
    },
    deleteBgImage(assetId: string): Promise<void> {
      return callHost<void>("bettermarks.deleteBgImage", { assetId });
    },
    getBgDataUrl(assetId: string): Promise<string | null> {
      return callHost<string | null>("bettermarks.getBgDataUrl", { assetId });
    },
    importRemoteBg(url: string): Promise<SavedBgAsset | null> {
      return callHost<SavedBgAsset | null>("bettermarks.importRemoteBg", { url });
    },
    getFavicon(domain: string): Promise<string | null> {
      return callHost<string | null>("bettermarks.getFavicon", { domain });
    },
    exportJson(suggestedFilename: string, jsonContent: string): Promise<boolean> {
      return callHost<boolean>("bettermarks.exportJson", {
        suggestedFilename,
        jsonContent,
      });
    },
    importJson(): Promise<ImportedJsonResult | null> {
      return callHost<ImportedJsonResult | null>("bettermarks.importJson");
    },
    setShortcutRecording(recording: boolean): Promise<void> {
      return callHost<void>("bettermarks.setShortcutRecording", { recording });
    },
  },
  tabs: {
    getActive(): Promise<ExtensionTabInfo | null> {
      return callHost<ExtensionTabInfo | null>("tabs.getActive");
    },
    listOpen(): Promise<ExtensionTabInfo[]> {
      return callHost<ExtensionTabInfo[]>("tabs.listOpen");
    },
    openUrls(urls: string[], active = true): Promise<void> {
      return callHost<void>("tabs.openUrls", { urls, active });
    },
  },
  ui: {
    getAppearance(): Promise<"dark" | "light"> {
      return callHost<"dark" | "light">("ui.getAppearance");
    },
    closeOverlay(): void {
      window.parent.postMessage({ type: "bm-close-overlay" }, window.location.origin);
    },
  },
};
