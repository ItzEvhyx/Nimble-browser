import { invoke } from "@tauri-apps/api/core";
import { isBackdropClick } from "./dialog";
import type { LinkQrDialogState, ShellSnapshot } from "./types";

export function createQrDialog(onSnapshot: (snapshot: ShellSnapshot) => void) {
  const dialog = document.getElementById("qr-dialog") as HTMLDialogElement;
  const closeButton = document.getElementById("btn-close-qr") as HTMLButtonElement;
  const copyButton = document.getElementById("btn-copy-qr") as HTMLButtonElement;
  const saveButton = document.getElementById("btn-save-qr") as HTMLButtonElement;
  const image = document.getElementById("qr-dialog-image") as HTMLImageElement;
  const destination = document.getElementById("qr-dialog-destination") as HTMLElement;
  const status = document.getElementById("qr-dialog-status") as HTMLElement;
  let current: LinkQrDialogState | null = null;
  let dismissing = false;

  function setStatus(message: string): void {
    status.hidden = !message;
    status.textContent = message;
  }

  async function dismiss(): Promise<void> {
    const payload = current;
    if (!payload || dismissing) return;
    dismissing = true;
    try {
      onSnapshot(await invoke<ShellSnapshot>("dismiss_qr_dialog"));
    } catch (error) {
      if (current === payload) setStatus(String(error));
    } finally {
      if (current === payload) dismissing = false;
    }
  }

  closeButton.addEventListener("click", () => void dismiss());
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    void dismiss();
  });
  dialog.addEventListener("click", (event) => {
    if (isBackdropClick(dialog, event)) void dismiss();
  });
  copyButton.addEventListener("click", async () => {
    const payload = current;
    if (!payload || copyButton.disabled) return;
    copyButton.disabled = true;
    setStatus("");
    try {
      const copied = await invoke<boolean>("copy_qr_image");
      if (current === payload && copied) setStatus("QR image copied — ready to paste.");
    } catch (error) {
      if (current === payload) setStatus(String(error));
    } finally {
      if (current === payload) {
        copyButton.disabled = false;
        if (dialog.open) copyButton.focus({ preventScroll: true });
      }
    }
  });
  saveButton.addEventListener("click", async () => {
    const payload = current;
    if (!payload || saveButton.disabled) return;
    saveButton.disabled = true;
    setStatus("");
    try {
      const saved = await invoke<boolean>("save_qr_image");
      if (current === payload && saved) setStatus("QR image saved.");
    } catch (error) {
      if (current === payload) setStatus(String(error));
    } finally {
      if (current === payload) {
        saveButton.disabled = false;
        if (dialog.open) saveButton.focus({ preventScroll: true });
      }
    }
  });

  return {
    isOpen: () => dialog.open,
    render(next: LinkQrDialogState | null): void {
      if (!next && !current) return;
      if (next && current?.url === next.url
        && current.originatingTabId === next.originatingTabId
        && current.pngDataUrl === next.pngDataUrl) return;
      current = next;
      dismissing = false;
      setStatus("");
      copyButton.disabled = true;
      saveButton.disabled = true;
      image.hidden = true;
      image.removeAttribute("src");
      destination.textContent = next?.url ?? "";
      if (!next) {
        if (dialog.open) dialog.close();
        return;
      }

      if (!dialog.open) dialog.showModal();
      if (!next.pngDataUrl.startsWith("data:image/png;base64,")) {
        setStatus("The QR image could not be displayed.");
        return;
      }
      image.src = next.pngDataUrl;
      void image.decode().then(() => {
        if (current === next) {
          image.hidden = false;
          copyButton.disabled = false;
          saveButton.disabled = false;
        }
      }, () => {
        if (current === next) setStatus("The QR image could not be displayed.");
      });
    },
  };
}
