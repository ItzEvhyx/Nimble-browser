export type DrawerPhase = "closed" | "opening" | "open" | "closing";

export interface DrawerControllerOptions {
  prefersReducedMotion: () => boolean;
  onPhaseChange: (phase: DrawerPhase, reducedMotion: boolean) => void;
  onCloseTransitionComplete: () => void;
  scheduleFrame?: (callback: () => void) => number;
  cancelFrame?: (handle: number) => void;
  scheduleTimeout?: (callback: () => void, ms: number) => number;
  cancelTimeout?: (handle: number) => void;
  closeDurationMs?: number;
}

export const DEFAULT_CLOSE_FALLBACK_MS = 280;

export class DrawerController {
  private phase: DrawerPhase = "closed";
  private open = false;
  private frameHandle: number | null = null;
  private closeTimerHandle: number | null = null;
  private readonly options: DrawerControllerOptions;

  constructor(options: DrawerControllerOptions) {
    this.options = options;
  }

  getPhase(): DrawerPhase {
    return this.phase;
  }

  isOpen(): boolean {
    return this.open;
  }

  setOpen(nextOpen: boolean): void {
    const reducedMotion = this.options.prefersReducedMotion();

    if (nextOpen === this.open) {
      return;
    }

    this.clearPendingTimers();
    this.open = nextOpen;

    if (nextOpen) {
      if (reducedMotion) {
        this.transitionTo("open", true);
        return;
      }

      this.transitionTo("opening", false);
      const scheduleFrame =
        this.options.scheduleFrame ?? ((cb) => globalThis.requestAnimationFrame(cb));
      this.frameHandle = scheduleFrame(() => {
        this.frameHandle = scheduleFrame(() => {
          this.frameHandle = null;
          if (this.open) {
            this.transitionTo("open", false);
          }
        });
      });
      return;
    }

    if (reducedMotion) {
      this.transitionTo("closed", true);
      this.options.onCloseTransitionComplete();
      return;
    }

    this.transitionTo("closing", false);
    const scheduleTimeout =
      this.options.scheduleTimeout ?? ((cb, ms) => Number(globalThis.setTimeout(cb, ms)));
    const fallbackMs = this.options.closeDurationMs ?? DEFAULT_CLOSE_FALLBACK_MS;
    this.closeTimerHandle = scheduleTimeout(() => {
      this.closeTimerHandle = null;
      this.finishClosing();
    }, fallbackMs);
  }

  handleTransitionEnd(propertyName?: string): void {
    if (this.phase !== "closing") {
      return;
    }
    if (propertyName && propertyName !== "transform") {
      return;
    }
    this.finishClosing();
  }

  dispose(): void {
    this.clearPendingTimers();
  }

  private finishClosing(): void {
    if (this.phase !== "closing" || this.open) {
      return;
    }
    this.clearPendingTimers();
    this.transitionTo("closed", this.options.prefersReducedMotion());
    this.options.onCloseTransitionComplete();
  }

  private transitionTo(nextPhase: DrawerPhase, reducedMotion: boolean): void {
    this.phase = nextPhase;
    this.options.onPhaseChange(nextPhase, reducedMotion);
  }

  private clearPendingTimers(): void {
    if (this.frameHandle !== null) {
      const cancelFrame =
        this.options.cancelFrame ?? ((id) => globalThis.cancelAnimationFrame(id));
      cancelFrame(this.frameHandle);
      this.frameHandle = null;
    }
    if (this.closeTimerHandle !== null) {
      const cancelTimeout =
        this.options.cancelTimeout ?? ((id) => globalThis.clearTimeout(id));
      cancelTimeout(this.closeTimerHandle);
      this.closeTimerHandle = null;
    }
  }
}
