import { invoke } from "@tauri-apps/api/core";
import type { BetterMarksState } from "../types";
import logoUrl from "./assets/logo/bettermark_logo.png";
import { type BetterMarksAppearance, resolveNimbleTheme } from "./logic";

const CATEGORIZE_CSS = `
:host {
  all: initial;
  font-family: 'DM Sans', 'Nunito', system-ui, -apple-system, sans-serif;
  display: block;
}
* { margin: 0; padding: 0; box-sizing: border-box; }
@keyframes overlayFadeIn {
  from { opacity: 0; transform: translateY(-12px) scale(0.96); }
  to   { opacity: 1; transform: translateY(0) scale(1); }
}
@keyframes overlayFadeOut {
  from { opacity: 1; transform: translateY(0) scale(1); }
  to   { opacity: 0; transform: translateY(-12px) scale(0.96); }
}
@keyframes toastSlideUp {
  from { opacity: 0; transform: translateX(-50%) translateY(16px); }
  to   { opacity: 1; transform: translateX(-50%) translateY(0); }
}
@keyframes toastSlideDown {
  from { opacity: 1; transform: translateX(-50%) translateY(0); }
  to   { opacity: 0; transform: translateX(-50%) translateY(16px); }
}
.bm-overlay-card {
  width: 360px;
  position: relative;
  background: rgba(31, 31, 35, 0.97);
  border: 1px solid rgba(255, 255, 255, 0.18);
  border-radius: 18px;
  padding: 22px 20px;
  display: flex;
  flex-direction: column;
  gap: 14px;
  box-shadow: 0 24px 60px rgba(0,0,0,0.48), 0 6px 18px rgba(0,0,0,0.28);
  backdrop-filter: blur(16px) saturate(1.2);
  -webkit-backdrop-filter: blur(16px) saturate(1.2);
  animation: overlayFadeIn 0.3s ease-out forwards;
  color: #f6f6f6;
  font-family: 'DM Sans', 'Nunito', system-ui, -apple-system, sans-serif;
}
.bm-overlay-card.is-light {
  background: rgba(244, 244, 248, 0.98);
  border-color: rgba(24, 24, 30, 0.16);
  color: #18181c;
  box-shadow: 0 18px 46px rgba(0,0,0,0.18), 0 4px 14px rgba(0,0,0,0.1);
}
.bm-overlay-card.closing { animation: overlayFadeOut 0.25s ease-in forwards; }
.bm-overlay-card.saving {
  opacity: 0.45;
  transform: scale(0.97);
  pointer-events: none;
  transition: opacity 0.25s, transform 0.25s;
}
.bm-overlay-logo-mask {
  width: 34px;
  height: 36px;
  margin: 0 auto;
  display: block;
  background-color: var(--bm-accent, #2563eb);
  -webkit-mask-repeat: no-repeat;
  mask-repeat: no-repeat;
  -webkit-mask-position: center;
  mask-position: center;
  -webkit-mask-size: contain;
  mask-size: contain;
}
.bm-overlay-title {
  font-size: 18px;
  font-weight: 800;
  color: var(--bm-title-color, #f6f6f6);
  text-align: center;
  letter-spacing: -0.3px;
}
.bm-overlay-subtitle {
  font-size: 12px;
  color: rgba(255,255,255,0.62);
  text-align: center;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  margin-top: -6px;
}
.bm-overlay-card.is-light .bm-overlay-subtitle {
  color: #52525e;
}
.bm-overlay-label {
  font-size: 10px;
  font-weight: 800;
  color: rgba(255,255,255,0.56);
  text-transform: uppercase;
  letter-spacing: 0.8px;
}
.bm-overlay-card.is-light .bm-overlay-label {
  color: #5c5c68;
}
.bm-overlay-select { position: relative; width: 100%; }
.bm-overlay-select-trigger {
  background: rgba(255,255,255,0.09);
  border: 1.5px solid rgba(255,255,255,0.16);
  border-radius: 12px;
  padding: 10px 14px;
  color: #f6f6f6;
  font-size: 13px;
  font-family: inherit;
  cursor: pointer;
  display: flex;
  justify-content: space-between;
  align-items: center;
  transition: border-color 0.2s, background 0.2s;
  user-select: none;
}
.bm-overlay-card.is-light .bm-overlay-select-trigger {
  background: rgba(24,24,30,0.05);
  border-color: rgba(24,24,30,0.16);
  color: #18181c;
}
.bm-overlay-select-trigger:hover { background: rgba(255,255,255,0.14); }
.bm-overlay-card.is-light .bm-overlay-select-trigger:hover { background: rgba(24,24,30,0.09); }
.bm-overlay-select.open .bm-overlay-select-trigger {
  border-color: var(--bm-accent, #2563eb);
  background: rgba(255,255,255,0.14);
}
.bm-overlay-card.is-light .bm-overlay-select.open .bm-overlay-select-trigger {
  background: rgba(24,24,30,0.08);
}
.bm-overlay-select-trigger svg {
  flex-shrink: 0;
  transition: transform 0.3s ease;
  opacity: 0.7;
}
.bm-overlay-select.open .bm-overlay-select-trigger svg { transform: rotate(180deg); }
.bm-overlay-options-container {
  position: absolute;
  top: calc(100% + 6px);
  left: 0;
  right: 0;
  background-color: #1f1f23;
  border: 1.5px solid rgba(255,255,255,0.16);
  border-radius: 12px;
  box-shadow: 0 10px 30px rgba(0,0,0,0.5);
  overflow: hidden;
  opacity: 0;
  visibility: hidden;
  transform: translateY(-8px);
  transition: opacity 0.2s, transform 0.2s, visibility 0.2s;
  z-index: 10;
}
.bm-overlay-card.is-light .bm-overlay-options-container {
  background-color: #f4f4f8;
  border-color: rgba(24,24,30,0.16);
  box-shadow: 0 10px 26px rgba(0,0,0,0.16);
}
.bm-overlay-select.open .bm-overlay-options-container {
  opacity: 1;
  visibility: visible;
  transform: translateY(0);
}
.bm-overlay-options {
  max-height: 160px;
  overflow-y: auto;
  padding: 4px;
  scrollbar-width: none;
}
.bm-overlay-options::-webkit-scrollbar { width: 0; background: transparent; }
.bm-overlay-option {
  padding: 9px 12px;
  font-size: 13px;
  color: #f6f6f6;
  cursor: pointer;
  border-radius: 8px;
  transition: background 0.15s;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-family: inherit;
}
.bm-overlay-card.is-light .bm-overlay-option {
  color: #18181c;
}
.bm-overlay-option:hover { background: rgba(255,255,255,0.1); }
.bm-overlay-card.is-light .bm-overlay-option:hover { background: rgba(24,24,30,0.08); }
.bm-overlay-option.selected {
  background: var(--bm-accent, #2563eb);
  color: var(--bm-accent-fg, #ffffff);
  font-weight: 700;
}
.bm-overlay-option.highlighted {
  background: rgba(255,255,255,0.15);
  outline: 1.5px solid var(--bm-accent, #2563eb);
  outline-offset: -1.5px;
}
.bm-overlay-card.is-light .bm-overlay-option.highlighted {
  background: rgba(24,24,30,0.1);
}
.bm-overlay-actions { display: flex; gap: 10px; margin-top: 2px; }
.bm-overlay-btn {
  flex: 1;
  height: 40px;
  border-radius: 999px;
  border: none;
  font-family: inherit;
  font-weight: 700;
  font-size: 13px;
  cursor: pointer;
  transition: transform 0.1s, opacity 0.2s, background 0.2s;
}
.bm-overlay-btn:active { transform: scale(0.96); }
.bm-overlay-btn-skip {
  background: rgba(255,255,255,0.1);
  color: #f6f6f6;
  border: 1px solid rgba(255,255,255,0.16);
}
.bm-overlay-btn-skip:hover { background: rgba(255,255,255,0.18); }
.bm-overlay-card.is-light .bm-overlay-btn-skip {
  background: rgba(24,24,30,0.06);
  color: #18181c;
  border-color: rgba(24,24,30,0.16);
}
.bm-overlay-card.is-light .bm-overlay-btn-skip:hover { background: rgba(24,24,30,0.12); }
.bm-overlay-btn-add {
  background: var(--bm-accent, #2563eb);
  color: var(--bm-accent-fg, #ffffff);
}
.bm-overlay-btn-add:hover { opacity: 0.92; }
.bm-overlay-btn-add:disabled { opacity: 0.35; cursor: not-allowed; }
.bm-overlay-toast {
  position: absolute;
  bottom: 16px;
  left: 50%;
  transform: translateX(-50%) translateY(16px);
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 18px;
  border-radius: 999px;
  background: var(--bm-accent, #2563eb);
  color: var(--bm-accent-fg, #ffffff);
  font-family: inherit;
  font-weight: 800;
  font-size: 12px;
  white-space: nowrap;
  box-shadow: 0 8px 28px rgba(0,0,0,0.45);
  opacity: 0;
  pointer-events: none;
  z-index: 10;
}
.bm-overlay-toast.show { animation: toastSlideUp 0.35s cubic-bezier(0.34, 1.4, 0.64, 1) forwards; }
.bm-overlay-toast.hide { animation: toastSlideDown 0.28s ease-in forwards; }
`;

function escapeHtml(str: string): string {
  const div = document.createElement("div");
  div.textContent = str;
  return div.innerHTML;
}

export interface CategorizeOverlayOptions {
  url: string;
  title: string;
  fullscreen: boolean;
  appearance?: BetterMarksAppearance;
  onSaved: () => void;
  onClosed: () => void;
}

export class CategorizeOverlayController {
  private hostEl: HTMLDivElement | null = null;
  private shadowRoot: ShadowRoot | null = null;
  private keyHandler: ((e: KeyboardEvent) => void) | null = null;
  private onClosedCb: (() => void) | null = null;
  private lastSettings: BetterMarksState["settings"] | null = null;
  private closing = false;

  isOpen(): boolean {
    return this.hostEl !== null;
  }

  setAppearance(appearance: BetterMarksAppearance): void {
    if (!this.shadowRoot || !this.lastSettings) return;
    const card = this.shadowRoot.querySelector<HTMLElement>(".bm-overlay-card");
    if (!card) return;
    this.applyCardTheme(card, this.lastSettings, appearance);
  }

  private applyCardTheme(
    card: HTMLElement,
    settings: BetterMarksState["settings"],
    appearance: BetterMarksAppearance,
  ): void {
    const resolved = resolveNimbleTheme(settings, appearance);
    card.style.setProperty("--bm-accent", resolved.accent);
    card.style.setProperty("--bm-accent-fg", resolved.accentFg);
    card.style.setProperty(
      "--bm-title-color",
      resolved.isAdaptive ? (resolved.isLightModal ? "#18181c" : "#f6f6f6") : resolved.accent,
    );
    card.classList.toggle("is-light", resolved.isLightModal);
    card.style.background = resolved.modalBg;
  }

  async open(options: CategorizeOverlayOptions): Promise<void> {
    this.removeImmediate();
    this.closing = false;
    this.onClosedCb = options.onClosed;

    const state = await invoke<BetterMarksState>("ext_bettermarks_load_state");
    const categories = state.categories || [];
    const settings = state.settings;
    this.lastSettings = settings;
    const appearance: BetterMarksAppearance =
      options.appearance ??
      (document.documentElement.dataset.appearance === "light" ? "light" : "dark");

    const host = document.createElement("div");
    host.id = "bettermarks-categorize-host";
    const topPx = options.fullscreen ? 16 : 56;
    host.style.cssText = `all:initial; position:fixed; top:${topPx}px; left:16px; z-index:996; display:block; font-family:system-ui;`;
    document.body.appendChild(host);
    this.hostEl = host;

    const shadow = host.attachShadow({ mode: "closed" });
    this.shadowRoot = shadow;

    const style = document.createElement("style");
    style.textContent = CATEGORIZE_CSS;
    shadow.appendChild(style);

    const card = document.createElement("div");
    card.className = "bm-overlay-card";
    this.applyCardTheme(card, settings, appearance);

    card.innerHTML = `
      <span class="bm-overlay-logo-mask" role="img" aria-label="BetterMarks" style="-webkit-mask-image:url('${logoUrl}');mask-image:url('${logoUrl}');"></span>
      <div class="bm-overlay-title">Add to BetterMarks</div>
      <div class="bm-overlay-subtitle">${escapeHtml(options.title || options.url)}</div>
      <div style="display:flex;flex-direction:column;gap:8px;position:relative;z-index:100;">
        <span class="bm-overlay-label">Choose Category</span>
        <div class="bm-overlay-select" id="bm-select">
          <div class="bm-overlay-select-trigger" id="bm-trigger">
            <span id="bm-selected-text">Select a category</span>
            <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>
          </div>
          <div class="bm-overlay-options-container">
            <div class="bm-overlay-options" id="bm-options"></div>
          </div>
        </div>
      </div>
      <div class="bm-overlay-actions">
        <button class="bm-overlay-btn bm-overlay-btn-skip" id="bm-skip">Skip</button>
        <button class="bm-overlay-btn bm-overlay-btn-add" id="bm-add" disabled>Add to Category</button>
      </div>
      <div class="bm-overlay-toast" id="bm-toast">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>
        <span id="bm-toast-text">Saved!</span>
      </div>
    `;
    shadow.appendChild(card);

    const selectEl = card.querySelector<HTMLElement>("#bm-select")!;
    const triggerEl = card.querySelector<HTMLElement>("#bm-trigger")!;
    const selectedText = card.querySelector<HTMLElement>("#bm-selected-text")!;
    const optionsEl = card.querySelector<HTMLElement>("#bm-options")!;
    const addBtn = card.querySelector<HTMLButtonElement>("#bm-add")!;
    const skipBtn = card.querySelector<HTMLButtonElement>("#bm-skip")!;
    const toast = card.querySelector<HTMLElement>("#bm-toast")!;
    const toastText = card.querySelector<HTMLElement>("#bm-toast-text")!;

    let selectedCategoryId: string | null = null;
    let highlightedIndex = -1;

    const selectOption = (id: string, name: string) => {
      selectedCategoryId = id;
      selectedText.textContent = name;
      optionsEl.querySelectorAll<HTMLElement>(".bm-overlay-option").forEach((el) => {
        el.classList.toggle("selected", el.dataset.id === id);
      });
      selectEl.classList.remove("open");
      addBtn.disabled = false;
    };

    if (categories.length === 0) {
      selectedText.textContent = "No categories found";
      addBtn.disabled = true;
    } else {
      categories.forEach((cat) => {
        const opt = document.createElement("div");
        opt.className = "bm-overlay-option";
        opt.textContent = cat.name;
        opt.dataset.id = cat.id;
        opt.addEventListener("click", (e) => {
          e.stopPropagation();
          selectOption(cat.id, cat.name);
        });
        optionsEl.appendChild(opt);
      });

      const defaultId = state.selectedCategoryId || categories[0].id;
      const defaultCat = categories.find((c) => c.id === defaultId) || categories[0];
      selectOption(defaultCat.id, defaultCat.name);
    }

    triggerEl.addEventListener("click", (e) => {
      e.stopPropagation();
      selectEl.classList.toggle("open");
    });

    card.addEventListener("click", () => {
      selectEl.classList.remove("open");
    });

    skipBtn.addEventListener("click", () => this.close());

    addBtn.addEventListener("click", async () => {
      if (!selectedCategoryId) return;
      const cat = state.categories.find((c) => c.id === selectedCategoryId);
      if (!cat) return;

      if (!cat.bookmarks) cat.bookmarks = [];
      cat.bookmarks.unshift({
        id: "bm_" + Date.now(),
        name: options.title || options.url,
        url: options.url,
        pinned: false,
      });
      state.selectedCategoryId = selectedCategoryId;

      await invoke<void>("ext_bettermarks_save_state", { nextState: state });
      options.onSaved();

      card.classList.add("saving");
      toastText.textContent = `Saved to ${cat.name}!`;
      toast.classList.remove("hide");
      toast.classList.add("show");

      window.setTimeout(() => {
        toast.classList.remove("show");
        toast.classList.add("hide");
        window.setTimeout(() => this.close(), 300);
      }, 1400);
    });

    const getOptions = () => optionsEl.querySelectorAll<HTMLElement>(".bm-overlay-option");
    const applyHighlight = () => {
      const opts = getOptions();
      opts.forEach((el, i) => {
        el.classList.toggle("highlighted", i === highlightedIndex);
        if (i === highlightedIndex) el.scrollIntoView({ block: "nearest" });
      });
    };
    const clearHighlight = () => {
      getOptions().forEach((el) => el.classList.remove("highlighted"));
      highlightedIndex = -1;
    };

    const keyHandler = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        if (selectEl.classList.contains("open")) {
          selectEl.classList.remove("open");
          clearHighlight();
        } else {
          this.close();
        }
        return;
      }

      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        e.stopPropagation();
        const opts = getOptions();
        const count = opts.length;
        if (count === 0) return;

        if (!selectEl.classList.contains("open")) {
          selectEl.classList.add("open");
          highlightedIndex = -1;
        }
        if (e.key === "ArrowDown") {
          highlightedIndex = highlightedIndex < count - 1 ? highlightedIndex + 1 : 0;
        } else {
          highlightedIndex = highlightedIndex > 0 ? highlightedIndex - 1 : count - 1;
        }
        applyHighlight();
        return;
      }

      if (e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        if (selectEl.classList.contains("open")) {
          const opts = getOptions();
          if (highlightedIndex >= 0 && opts[highlightedIndex]) {
            const el = opts[highlightedIndex];
            selectOption(el.dataset.id || "", el.textContent || "");
            clearHighlight();
          } else {
            selectEl.classList.remove("open");
          }
        } else if (!addBtn.disabled) {
          addBtn.click();
        }
      }
    };

    this.keyHandler = keyHandler;
    document.addEventListener("keydown", keyHandler, true);
  }

  close(): void {
    if (!this.hostEl || this.closing) return;
    this.closing = true;
    if (this.keyHandler) {
      document.removeEventListener("keydown", this.keyHandler, true);
      this.keyHandler = null;
    }
    const card = this.shadowRoot?.querySelector<HTMLElement>(".bm-overlay-card");
    const cb = this.onClosedCb;
    this.onClosedCb = null;
    if (card) {
      card.classList.add("closing");
      window.setTimeout(() => {
        this.removeImmediate();
        cb?.();
      }, 260);
    } else {
      this.removeImmediate();
      cb?.();
    }
  }

  private removeImmediate(): void {
    if (this.keyHandler) {
      document.removeEventListener("keydown", this.keyHandler, true);
      this.keyHandler = null;
    }
    this.hostEl?.remove();
    this.hostEl = null;
    this.shadowRoot = null;
    this.lastSettings = null;
    this.closing = false;
  }
}
