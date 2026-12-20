import { nimbleExt } from "../client";
import type { SavedBgAsset } from "../types";

export type BgCropMode = "popup" | "category";

interface CropPreset {
  outputWidth: number;
  outputHeight: number;
  borderRadius: number;
  maxPreviewWidth: number;
  title: string;
}

const BG_CROP_PRESETS: Record<BgCropMode, CropPreset> = {
  popup: {
    outputWidth: 720,
    outputHeight: 540,
    borderRadius: 12,
    maxPreviewWidth: 360,
    title: "Crop Popup Background",
  },
  category: {
    outputWidth: 130,
    outputHeight: 96,
    borderRadius: 16,
    maxPreviewWidth: 260,
    title: "Crop Category Background",
  },
};

export interface BgCropOptions {
  mode: BgCropMode;
  onConfirm?: (dataUrl: string) => void | Promise<void>;
  onCancel?: () => void;
}

class BgCropController {
  private overlay!: HTMLElement;
  private frame!: HTMLElement;
  private imgEl!: HTMLImageElement;
  private titleEl!: HTMLElement;
  private inited = false;
  private objectUrl: string | null = null;
  private preset: CropPreset = BG_CROP_PRESETS.popup;
  private frameW = 0;
  private frameH = 0;
  private panX = 0;
  private panY = 0;
  private scale = 1;
  private imgNaturalW = 0;
  private imgNaturalH = 0;
  private dragging = false;
  private dragStartX = 0;
  private dragStartY = 0;
  private dragPanX = 0;
  private dragPanY = 0;
  private onConfirmCb: ((dataUrl: string) => void | Promise<void>) | null = null;
  private onCancelCb: (() => void) | null = null;

  init(): void {
    if (this.inited) return;
    this.inited = true;
    this.overlay = document.getElementById("modal-bg-crop")!;
    this.frame = document.getElementById("bg-crop-frame")!;
    this.imgEl = document.getElementById("bg-crop-image") as HTMLImageElement;
    this.titleEl = document.getElementById("bg-crop-title")!;

    document.getElementById("close-bg-crop")!.addEventListener("click", () => this.cancel());
    document.getElementById("bg-crop-cancel")!.addEventListener("click", () => this.cancel());
    document.getElementById("bg-crop-confirm")!.addEventListener("click", () => void this.confirm());
    this.overlay.addEventListener("click", (e) => {
      if (e.target === this.overlay) this.cancel();
    });

    this.frame.addEventListener("mousedown", (e) => this.onDragStart(e));
    window.addEventListener("mousemove", (e) => this.onDragMove(e));
    window.addEventListener("mouseup", () => this.onDragEnd());
    this.frame.addEventListener("wheel", (e) => this.onWheel(e), { passive: false });
  }

  isOpen(): boolean {
    return this.inited && !this.overlay.classList.contains("hidden");
  }

  private minCoverScale(): number {
    return Math.max(this.frameW / this.imgNaturalW, this.frameH / this.imgNaturalH);
  }

  private displaySize(): { w: number; h: number } {
    return { w: this.imgNaturalW * this.scale, h: this.imgNaturalH * this.scale };
  }

  private clampPan(x: number, y: number): { x: number; y: number } {
    const { w, h } = this.displaySize();
    return {
      x: Math.min(0, Math.max(this.frameW - w, x)),
      y: Math.min(0, Math.max(this.frameH - h, y)),
    };
  }

  private applyTransform(): void {
    const { w, h } = this.displaySize();
    this.imgEl.style.width = `${w}px`;
    this.imgEl.style.height = `${h}px`;
    this.imgEl.style.transform = `translate(${this.panX}px, ${this.panY}px)`;
  }

  private resetView(): void {
    this.scale = this.minCoverScale();
    const { w, h } = this.displaySize();
    const clamped = this.clampPan((this.frameW - w) / 2, (this.frameH - h) / 2);
    this.panX = clamped.x;
    this.panY = clamped.y;
    this.applyTransform();
  }

  private onDragStart(e: MouseEvent): void {
    if (e.button !== 0) return;
    this.dragging = true;
    this.dragStartX = e.clientX;
    this.dragStartY = e.clientY;
    this.dragPanX = this.panX;
    this.dragPanY = this.panY;
    this.frame.classList.add("crop-dragging");
    e.preventDefault();
  }

  private onDragMove(e: MouseEvent): void {
    if (!this.dragging) return;
    const clamped = this.clampPan(
      this.dragPanX + (e.clientX - this.dragStartX),
      this.dragPanY + (e.clientY - this.dragStartY),
    );
    this.panX = clamped.x;
    this.panY = clamped.y;
    this.applyTransform();
  }

  private onDragEnd(): void {
    if (!this.dragging) return;
    this.dragging = false;
    this.frame.classList.remove("crop-dragging");
  }

  private onWheel(e: WheelEvent): void {
    e.preventDefault();
    const rect = this.frame.getBoundingClientRect();
    const cursorX = e.clientX - rect.left;
    const cursorY = e.clientY - rect.top;
    const imgX = (cursorX - this.panX) / this.scale;
    const imgY = (cursorY - this.panY) / this.scale;
    const factor = e.deltaY < 0 ? 1.08 : 1 / 1.08;
    this.scale = Math.max(this.minCoverScale(), this.scale * factor);
    const clamped = this.clampPan(cursorX - imgX * this.scale, cursorY - imgY * this.scale);
    this.panX = clamped.x;
    this.panY = clamped.y;
    this.applyTransform();
  }

  private exportDataUrl(): string {
    const canvas = document.createElement("canvas");
    canvas.width = this.preset.outputWidth;
    canvas.height = this.preset.outputHeight;
    const ctx = canvas.getContext("2d");
    if (!ctx) return "";
    const factor = this.preset.outputWidth / this.frameW;
    const { w, h } = this.displaySize();
    ctx.drawImage(
      this.imgEl,
      this.panX * factor,
      this.panY * factor,
      w * factor,
      h * factor,
    );
    return canvas.toDataURL("image/jpeg", 0.92);
  }

  private showModal(): void {
    this.overlay.classList.remove("hidden", "closing");
    const modal = this.overlay.querySelector<HTMLElement>(".modal");
    if (modal) {
      modal.classList.remove("closing");
      modal.style.animation = "none";
      void modal.offsetHeight;
      modal.style.animation = "";
    }
  }

  private hideModal(): void {
    const modal = this.overlay.querySelector<HTMLElement>(".modal");
    if (!modal) {
      this.overlay.classList.add("hidden");
      return;
    }
    modal.classList.add("closing");
    this.overlay.classList.add("closing");
    window.setTimeout(() => {
      this.overlay.classList.add("hidden");
      this.overlay.classList.remove("closing");
      modal.classList.remove("closing");
    }, 260);
  }

  private cleanup(): void {
    if (this.objectUrl) {
      URL.revokeObjectURL(this.objectUrl);
      this.objectUrl = null;
    }
    this.imgEl.removeAttribute("src");
    this.onConfirmCb = null;
    this.onCancelCb = null;
  }

  cancel(): void {
    if (!this.isOpen()) return;
    this.hideModal();
    const cb = this.onCancelCb;
    this.cleanup();
    cb?.();
  }

  private async confirm(): Promise<void> {
    const dataUrl = this.exportDataUrl();
    if (!dataUrl) {
      this.cancel();
      return;
    }
    const cb = this.onConfirmCb;
    this.hideModal();
    this.cleanup();
    await cb?.(dataUrl);
  }

  open(file: File, options: BgCropOptions): void {
    this.init();
    this.preset = BG_CROP_PRESETS[options.mode] || BG_CROP_PRESETS.popup;
    this.onConfirmCb = options.onConfirm ?? null;
    this.onCancelCb = options.onCancel ?? null;

    this.titleEl.textContent = this.preset.title;
    this.frame.style.maxWidth = `${this.preset.maxPreviewWidth}px`;
    this.frame.style.aspectRatio = `${this.preset.outputWidth} / ${this.preset.outputHeight}`;
    this.frame.style.borderRadius = `${this.preset.borderRadius}px`;

    const allowedRasterTypes = new Set([
      "image/png",
      "image/jpeg",
      "image/webp",
      "image/gif",
      "image/avif",
    ]);
    if (file.type && !allowedRasterTypes.has(file.type.toLowerCase())) {
      this.cleanup();
      options.onCancel?.();
      return;
    }

    // Decode into raw raster pixels via createImageBitmap and re-encode onto a canvas so
    // untrusted SVG/HTML/polyglot file bytes are never passed directly to img.src.
    void createImageBitmap(file)
      .then((bitmap) => {
        const canvas = document.createElement("canvas");
        canvas.width = bitmap.width;
        canvas.height = bitmap.height;
        const ctx = canvas.getContext("2d");
        if (!ctx) {
          bitmap.close();
          throw new Error("2d context unavailable");
        }
        ctx.drawImage(bitmap, 0, 0);
        bitmap.close();
        return new Promise<Blob>((resolve, reject) => {
          canvas.toBlob((blob) => {
            if (blob) resolve(blob);
            else reject(new Error("failed to encode sanitized raster blob"));
          }, "image/png");
        });
      })
      .then((sanitizedBlob) => {
        this.objectUrl = URL.createObjectURL(sanitizedBlob);
        this.imgEl.onload = () => {
          this.imgNaturalW = this.imgEl.naturalWidth;
          this.imgNaturalH = this.imgEl.naturalHeight;
          this.frameW = this.preset.maxPreviewWidth;
          this.frameH = Math.round(
            (this.frameW * this.preset.outputHeight) / this.preset.outputWidth,
          );
          this.frame.style.width = `${this.frameW}px`;
          this.frame.style.height = `${this.frameH}px`;
          this.resetView();
          this.showModal();
        };
        this.imgEl.onerror = () => {
          this.cleanup();
          options.onCancel?.();
        };
        this.imgEl.src = this.objectUrl;
      })
      .catch(() => {
        this.cleanup();
        options.onCancel?.();
      });
  }
}

export const bgCrop = new BgCropController();

export interface LocalBgUploadOptions {
  mode: BgCropMode;
  oldAssetId?: string | null;
  input?: HTMLInputElement;
  onStart?: () => void;
  onEnd?: () => void;
  onSuccess?: (saved: SavedBgAsset) => void;
  onFail?: () => void;
  onCancel?: () => void;
}

export function resetFileInput(input?: HTMLInputElement): void {
  if (input) input.value = "";
}

/**
 * Pick local image -> interactive crop modal -> save locally in Nimble app data via Rust.
 * No external cloud upload is ever performed.
 */
export function saveLocalBackgroundWithCrop(file: File, options: LocalBgUploadOptions): void {
  bgCrop.open(file, {
    mode: options.mode,
    onConfirm: async (dataUrl) => {
      options.onStart?.();
      try {
        const saved = await nimbleExt.bettermarks.saveBgImage(
          dataUrl,
          options.oldAssetId ?? null,
        );
        options.onEnd?.();
        resetFileInput(options.input);
        options.onSuccess?.(saved);
      } catch {
        options.onEnd?.();
        resetFileInput(options.input);
        options.onFail?.();
      }
    },
    onCancel: () => {
      resetFileInput(options.input);
      options.onCancel?.();
    },
  });
}
