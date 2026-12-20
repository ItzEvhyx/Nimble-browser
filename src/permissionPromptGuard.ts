import { stripSpoofingChars } from "./addressDisplay.ts";
import type { PermissionPromptDecision } from "./types";

/**
 * Minimum input-activation delay (ms) after a permission prompt appears,
 * changes prompt ID, regains window focus, or stops being occluded before
 * Allow/Block decisions can be accepted.
 */
export const PERMISSION_PROMPT_ACTIVATION_DELAY_MS = 500;

export interface PermissionPromptGuardState {
  activePromptId: number | null;
  readyAtMs: number;
  windowFocused: boolean;
  documentVisible: boolean;
  occluded: boolean;
}

export interface PermissionPromptGuard {
  /** Called whenever the active prompt changes or clears. Returns remaining delay in ms (0 if ready). */
  onPromptShown(promptId: number | null, nowMs: number): number;
  /** Called when window focus, document visibility, or modal occlusion changes. Returns remaining delay in ms. */
  onEnvironmentChange(
    env: { windowFocused: boolean; documentVisible: boolean; occluded: boolean },
    nowMs: number,
  ): number;
  /** Remaining ms before Allow/Block buttons should become interactive (0 means ready, Infinity if blocked by focus/occlusion). */
  remainingDelayMs(nowMs: number): number;
  /** Whether a decision button click should be accepted right now. */
  canAcceptDecision(
    decision: PermissionPromptDecision,
    nowMs: number,
    options?: { isTrusted?: boolean },
  ): boolean;
  snapshot(): PermissionPromptGuardState;
}

/**
 * Formats the requesting origin displayed in `#permission-prompt-title` using ASCII punycode
 * and stripping control, zero-width, and directional override characters.
 */
export function formatPermissionPromptOrigin(rawOriginOrHost: string): string {
  const cleaned = stripSpoofingChars(rawOriginOrHost).trim();
  if (!cleaned) return "";
  try {
    const parsed = new URL(cleaned);
    if (parsed.protocol === "http:" || parsed.protocol === "https:") {
      return parsed.origin;
    }
  } catch {
    // Only an unambiguous web origin may label a permission decision.
  }
  return "";
}

export function createPermissionPromptGuard(
  delayMs: number = PERMISSION_PROMPT_ACTIVATION_DELAY_MS,
): PermissionPromptGuard {
  const state: PermissionPromptGuardState = {
    activePromptId: null,
    readyAtMs: 0,
    windowFocused: true,
    documentVisible: true,
    occluded: false,
  };

  function isEnvironmentClear(): boolean {
    return state.windowFocused && state.documentVisible && !state.occluded;
  }

  function armDelay(nowMs: number): number {
    if (state.activePromptId === null) {
      state.readyAtMs = 0;
      return 0;
    }
    state.readyAtMs = nowMs + delayMs;
    return isEnvironmentClear() ? delayMs : Number.POSITIVE_INFINITY;
  }

  return {
    onPromptShown(promptId: number | null, nowMs: number): number {
      if (promptId === null) {
        state.activePromptId = null;
        state.readyAtMs = 0;
        return 0;
      }
      if (state.activePromptId !== promptId) {
        state.activePromptId = promptId;
        return armDelay(nowMs);
      }
      return this.remainingDelayMs(nowMs);
    },

    onEnvironmentChange(
      env: { windowFocused: boolean; documentVisible: boolean; occluded: boolean },
      nowMs: number,
    ): number {
      const wasClear = isEnvironmentClear();
      state.windowFocused = env.windowFocused;
      state.documentVisible = env.documentVisible;
      state.occluded = env.occluded;
      const nowClear = isEnvironmentClear();

      if (state.activePromptId === null) {
        return 0;
      }
      if (!nowClear) {
        // Keep re-armed whenever blurred, hidden, or occluded.
        state.readyAtMs = Number.POSITIVE_INFINITY;
        return Number.POSITIVE_INFINITY;
      }
      if (!wasClear && nowClear) {
        // Re-arm the full activation delay after regaining focus or clearing an occluding dialog.
        return armDelay(nowMs);
      }
      return this.remainingDelayMs(nowMs);
    },

    remainingDelayMs(nowMs: number): number {
      if (state.activePromptId === null) return 0;
      if (!isEnvironmentClear()) return Number.POSITIVE_INFINITY;
      if (!Number.isFinite(state.readyAtMs)) return delayMs;
      return Math.max(0, state.readyAtMs - nowMs);
    },

    canAcceptDecision(
      decision: PermissionPromptDecision,
      nowMs: number,
      options?: { isTrusted?: boolean },
    ): boolean {
      if (state.activePromptId === null) return false;
      // Dismiss never persists a decision.
      if (decision === "dismiss") return true;
      return options?.isTrusted === true && this.remainingDelayMs(nowMs) === 0;
    },

    snapshot(): PermissionPromptGuardState {
      return { ...state };
    },
  };
}
