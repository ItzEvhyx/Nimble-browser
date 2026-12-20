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

const SAFE_ERROR_NAME_RE = /^(?:[A-Z][A-Za-z]{0,24})?(?:Error|Exception)$/;
const SAFE_ERROR_CODE_RE = /^(?:E[A-Z]{2,15}|ERR_[A-Z0-9_]{1,20})$/;

function summarizeDiagnosticError(err: unknown): string {
  if (err === null) return "null_error";
  if (err === undefined) return "unknown_error";
  if (typeof err === "string") return "ipc_or_string_error";
  if (typeof err === "number" && Number.isInteger(err) && Math.abs(err) < 100_000) {
    return `code=${err}`;
  }
  if (typeof err !== "object") return `${typeof err}_error`;
  const record = err as { name?: unknown; code?: unknown };
  const parts: string[] = [];
  if (typeof record.name === "string" && SAFE_ERROR_NAME_RE.test(record.name)) {
    parts.push(record.name);
  }
  if (
    typeof record.code === "number" &&
    Number.isInteger(record.code) &&
    Math.abs(record.code) < 100_000
  ) {
    parts.push(`code=${record.code}`);
  } else if (typeof record.code === "string" && SAFE_ERROR_CODE_RE.test(record.code)) {
    parts.push(`code=${record.code}`);
  }
  return parts.length > 0 ? parts.join(", ") : "object_error";
}

async function handleContinue(): Promise<void> {
  if (busy) return;
  busy = true;
  if (continueBtn) {
    continueBtn.disabled = true;
  }
  try {
    await invoke("complete_onboarding");
  } catch (err) {
    console.error(`[Nimble] complete_onboarding failed (${summarizeDiagnosticError(err)})`);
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
