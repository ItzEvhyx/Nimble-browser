import { invoke } from "@tauri-apps/api/core";
import { binaryPayloadLength, imageSrcFromBytes } from "./binaryImage";
import { isBackdropClick } from "./dialog";
import type { ShellSnapshot, WallpaperAction, WallpaperState, WallpaperUpload } from "./types";

interface WallpaperImage {
  id: string;
  element: HTMLImageElement;
  objectUrl: string | null;
}

interface UploadTile {
  element: HTMLLIElement;
  choose: HTMLButtonElement;
  remove: HTMLButtonElement;
  thumbnail: WallpaperImage | null;
}

function releaseImage(image: WallpaperImage | null): void {
  if (!image) return;
  image.element.remove();
  if (image.objectUrl) URL.revokeObjectURL(image.objectUrl);
}

async function decodeWallpaper(
  id: string,
  thumbnail: boolean,
  isCurrent: () => boolean,
): Promise<WallpaperImage | null> {
  const bytes = await invoke<ArrayBuffer | Uint8Array | number[]>("get_wallpaper_asset", {
    id,
    thumbnail,
  });
  if (!isCurrent()) return null;
  if (!binaryPayloadLength(bytes)) throw new Error("Empty wallpaper image");

  const { src, isObjectUrl } = await imageSrcFromBytes(bytes);
  const element = new Image();
  element.alt = "";
  const image = { id, element, objectUrl: isObjectUrl ? src : null };
  try {
    if (isCurrent()) {
      element.src = src;
      await element.decode();
      if (isCurrent()) return image;
    }
  } catch (error) {
    releaseImage(image);
    throw error;
  }
  releaseImage(image);
  return null;
}

export function createWallpaperControls(
  reducedMotion: MediaQueryList,
  beforeOpen: () => Promise<void>,
  onSnapshot: (snapshot: ShellSnapshot) => void,
) {
  const stage = document.getElementById("new-tab-stage") as HTMLElement;
  const background = document.getElementById("new-tab-wallpaper") as HTMLElement;
  const trigger = document.getElementById("btn-choose-wallpaper") as HTMLButtonElement;
  const dialog = document.getElementById("wallpaper-dialog") as HTMLDialogElement;
  const closeButton = document.getElementById("btn-close-wallpaper") as HTMLButtonElement;
  const preview = document.getElementById("wallpaper-preview-img") as HTMLImageElement;
  const defaultsButton = document.getElementById("btn-wallpaper-defaults") as HTMLButtonElement;
  const uploadButton = document.getElementById("btn-wallpaper-upload") as HTMLButtonElement;
  const recent = document.getElementById("wallpaper-recent") as HTMLUListElement;
  const clearButton = document.getElementById("btn-wallpaper-clear") as HTMLButtonElement;
  const status = document.getElementById("wallpaper-status") as HTMLElement;

  const uploadTiles = new Map<string, UploadTile>();
  let state: WallpaperState | null = null;
  let activeTabId: number | null = null;
  let displayed: WallpaperImage | null = null;
  let exiting: WallpaperImage | null = null;
  let fade: Animation | null = null;
  let requestedAsset: string | null | undefined;
  let requestSequence = 0;
  let opening = false;
  let changing = false;
  let actionMessage = "";
  let backgroundError = "";

  function stopFade(): void {
    fade?.cancel();
    fade = null;
    releaseImage(exiting);
    exiting = null;
  }

  function displayWallpaper(image: WallpaperImage | null): void {
    stopFade();
    const previous = displayed;
    displayed = image;
    if (image) {
      background.append(image.element);
      preview.src = image.element.src;
      preview.hidden = false;
      stage.dataset.wallpaperOpen = "true";
    } else {
      preview.hidden = true;
      preview.removeAttribute("src");
      delete stage.dataset.wallpaperOpen;
    }
    if (!image || !previous || reducedMotion.matches) {
      releaseImage(previous);
      return;
    }

    exiting = previous;
    const animation = image.element.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration: 150,
      easing: "ease-out",
    });
    fade = animation;
    void animation.finished.then(() => {
      if (fade === animation) stopFade();
    }, () => {});
  }

  function renderStatus(): void {
    const message = actionMessage || backgroundError;
    status.hidden = !message;
    status.textContent = message;
  }

  async function updateBackground(): Promise<void> {
    if (!state) return;
    const { activeAsset: asset, drawGeneration } = state;
    const key = asset ? `${asset.id}:${drawGeneration}` : null;
    if (requestedAsset === key) return;
    requestedAsset = key;
    const sequence = ++requestSequence;
    backgroundError = "";
    renderStatus();
    if (!asset) {
      displayWallpaper(null);
      return;
    }
    if (displayed?.id === asset.id) return;

    const isCurrent = () => sequence === requestSequence;
    try {
      const image = await decodeWallpaper(asset.id, false, isCurrent);
      if (image) {
        if (isCurrent()) displayWallpaper(image);
        else releaseImage(image);
      }
    } catch {
      if (!isCurrent()) return;
      backgroundError = "This wallpaper could not be displayed.";
      renderStatus();
    }
  }

  function addUploadTile(upload: WallpaperUpload): UploadTile {
    const element = document.createElement("li");
    element.className = "wallpaper-recent-item";
    const choose = document.createElement("button");
    choose.className = "wallpaper-recent-choice";
    choose.type = "button";
    choose.setAttribute("aria-label", `Use ${upload.filename}`);
    choose.title = upload.filename;
    const fallback = document.createElement("span");
    fallback.className = "wallpaper-recent-fallback";
    fallback.textContent = upload.filename;
    choose.append(fallback);
    choose.addEventListener("click", () => {
      if (state?.selectedCustomId !== upload.id) {
        void changeWallpaper({ kind: "select-custom", id: upload.id }, choose);
      }
    });

    const remove = document.createElement("button");
    remove.className = "wallpaper-recent-remove";
    remove.type = "button";
    remove.textContent = "×";
    remove.setAttribute("aria-label", `Remove ${upload.filename} from saved wallpapers`);
    remove.addEventListener("click", () => {
      void changeWallpaper({ kind: "remove-custom", id: upload.id }, remove);
    });
    element.append(choose, remove);

    const tile: UploadTile = { element, choose, remove, thumbnail: null };
    uploadTiles.set(upload.id, tile);
    const isCurrent = () => uploadTiles.get(upload.id) === tile;
    void decodeWallpaper(upload.id, true, isCurrent).then((image) => {
      if (!image) return;
      if (!isCurrent()) {
        releaseImage(image);
        return;
      }
      tile.thumbnail = image;
      choose.prepend(image.element);
    }, () => {
      // The filename remains usable if its thumbnail is unavailable.
    });
    return tile;
  }

  function renderPicker(): void {
    if (!dialog.open || !state) return;
    defaultsButton.disabled = changing || state.defaultsCount === 0;
    defaultsButton.setAttribute("aria-pressed", String(state.mode === "defaults"));
    uploadButton.disabled = changing;
    clearButton.disabled = changing;
    renderStatus();

    const uploads = state.recentUploads.slice(0, 5);
    const ids = new Set(uploads.map(({ id }) => id));
    for (const [id, tile] of uploadTiles) {
      if (!ids.has(id)) {
        releaseImage(tile.thumbnail);
        tile.element.remove();
        uploadTiles.delete(id);
      }
    }
    uploads.forEach((upload, index) => {
      const tile = uploadTiles.get(upload.id) ?? addUploadTile(upload);
      const existing = recent.children.item(index);
      if (existing !== tile.element) recent.insertBefore(tile.element, existing);
      tile.choose.disabled = changing;
      tile.remove.disabled = changing;
      tile.choose.setAttribute("aria-pressed", String(
        state?.mode === "custom" && state.selectedCustomId === upload.id,
      ));
    });
    recent.hidden = uploads.length === 0;
    clearButton.hidden = uploads.length === 0;
  }

  async function changeWallpaper(action: WallpaperAction, control: HTMLButtonElement): Promise<void> {
    if (!dialog.open || changing) return;
    changing = true;
    actionMessage = action.kind === "upload-custom" ? "Opening image picker…" : "";
    renderPicker();
    try {
      onSnapshot(await invoke<ShellSnapshot>("wallpaper_action", { action }));
      actionMessage = "";
    } catch (error) {
      actionMessage = String(error);
    } finally {
      changing = false;
      renderPicker();
      if (dialog.open) {
        const target = control.isConnected && !control.hidden && !control.disabled
          ? control
          : uploadButton;
        target.focus({ preventScroll: true });
      }
    }
  }

  function closePicker(restoreFocus: boolean): void {
    if (!dialog.open) return;
    dialog.close();
    trigger.setAttribute("aria-expanded", "false");
    if (restoreFocus) trigger.focus({ preventScroll: true });
  }

  trigger.addEventListener("click", async () => {
    if (!state || dialog.open || opening) return;
    const openingTabId = activeTabId;
    opening = true;
    try {
      let openingError = "";
      try {
        await beforeOpen();
      } catch (error) {
        openingError = String(error);
      }
      if (activeTabId !== openingTabId) return;
      if (!changing) actionMessage = openingError;
      dialog.showModal();
      trigger.setAttribute("aria-expanded", "true");
      renderPicker();
    } finally {
      opening = false;
    }
  });
  closeButton.addEventListener("click", () => closePicker(true));
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    closePicker(true);
  });
  dialog.addEventListener("click", (event) => {
    if (isBackdropClick(dialog, event)) closePicker(true);
  });
  defaultsButton.addEventListener("click", () => {
    if (state?.mode !== "defaults") void changeWallpaper({ kind: "use-defaults" }, defaultsButton);
  });
  uploadButton.addEventListener("click", () =>
    void changeWallpaper({ kind: "upload-custom" }, uploadButton));
  clearButton.addEventListener("click", () =>
    void changeWallpaper({ kind: "clear-custom-cache" }, clearButton));
  reducedMotion.addEventListener("change", stopFade);

  return {
    isOpen: () => dialog.open,
    render(next: WallpaperState | null, tabId: number | null, allowPicker = true): void {
      if (tabId !== activeTabId) closePicker(false);
      activeTabId = tabId;
      const wasOnNewTab = state !== null;
      state = next;
      trigger.hidden = !state || !allowPicker;
      if (state) {
        if (allowPicker) renderPicker();
        void updateBackground();
      } else if (wasOnNewTab) {
        closePicker(false);
        // Keep the decoded wallpaper element cached while newTabStage is hidden so switching
        // back to a New Tab displays the wallpaper instantly without re-fetching or re-decoding.
      }
    },
  };
}
