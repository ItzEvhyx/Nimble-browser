import "./onboarding.css";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

const shell = document.getElementById("ob-shell") as HTMLElement | null;
const continueBtn = document.getElementById("ob-continue-btn") as HTMLButtonElement | null;
const closeBtn = document.getElementById("ob-close-btn") as HTMLButtonElement | null;

let busy = false;

setTimeout(() => {
  shell?.classList.remove("is-entering");
}, 360);

shell?.addEventListener("pointerdown", (ev) => {
  if (ev.button !== 0) return;
  const target = ev.target as HTMLElement | null;
  if (target?.closest("button, a, input")) return;
  void getCurrentWindow().startDragging().catch(() => {});
});

async function handleContinue(): Promise<void> {
  if (busy) return;
  busy = true;
  if (continueBtn) {
    continueBtn.disabled = true;
  }
  try {
    await invoke("complete_onboarding");
  } catch (err) {
    console.error("Failed to complete onboarding:", err);
    busy = false;
    if (continueBtn) {
      continueBtn.disabled = false;
    }
  }
}

function handleClose(): void {
  void invoke("close_onboarding").catch(() => {
    void getCurrentWindow().close().catch(() => {});
  });
}

continueBtn?.addEventListener("click", () => {
  void handleContinue();
});

closeBtn?.addEventListener("click", handleClose);

window.addEventListener("keydown", (ev) => {
  if (ev.key === "Escape") {
    ev.preventDefault();
    handleClose();
  } else if (ev.key === "Enter" && document.activeElement !== closeBtn) {
    ev.preventDefault();
    void handleContinue();
  }
});

continueBtn?.focus();
