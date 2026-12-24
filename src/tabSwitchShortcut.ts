export type TabSwitchChordOutcome =
  | { status: "ignored" }
  | { status: "pending"; buffer: string; previewTabNumber: number }
  | { status: "commit"; tabIndex: number; tabNumber: number }
  | { status: "out-of-range"; attemptedNumber: number };

export const TAB_SWITCH_CHORD_TIMEOUT_MS = 650;

/**
 * Parses a digit key (0-9) from a KeyboardEvent's `key` / `code` without
 * requiring Shift, supporting both top-row digits and numpad digits.
 */
export function extractShortcutDigit(
  event: Pick<KeyboardEvent, "key"> & { code?: string },
): number | null {
  if (event.key.length === 1 && event.key >= "0" && event.key <= "9") {
    return Number(event.key);
  }
  if (event.code) {
    const match = /^(?:Digit|Numpad)([0-9])$/.exec(event.code);
    if (match) {
      return Number(match[1]);
    }
  }
  return null;
}

/**
 * Stateful chord controller for Ctrl+1..9 and multi-digit Ctrl+1 0, Ctrl+1 1, ...
 * tab switching.
 *
 * - Leading `0` with an empty buffer is ignored so `Ctrl+0` keeps working as zoom reset.
 * - When `num * 10 > tabCount`, no longer valid multi-digit tab number starts with `num`,
 *   so the switch commits immediately with zero delay.
 * - When `num * 10 <= tabCount` (e.g. `Ctrl+1` with 10+ tabs), the prefix is held until
 *   another digit arrives, the primary modifier is released, or the short timeout fires.
 */
export class TabSwitchChordState {
  private buffer = "";

  getBuffer(): string {
    return this.buffer;
  }

  hasPending(): boolean {
    return this.buffer.length > 0;
  }

  cancel(): void {
    this.buffer = "";
  }

  pushDigit(digit: number, tabCount: number): TabSwitchChordOutcome {
    if (!Number.isInteger(digit) || digit < 0 || digit > 9 || tabCount <= 0) {
      this.buffer = "";
      return { status: "ignored" };
    }
    if (this.buffer.length === 0 && digit === 0) {
      return { status: "ignored" };
    }

    const nextBuffer = `${this.buffer}${digit}`;
    const value = Number.parseInt(nextBuffer, 10);
    if (!Number.isFinite(value) || value < 1) {
      this.buffer = "";
      return { status: "ignored" };
    }

    if (value > tabCount) {
      this.buffer = "";
      return { status: "out-of-range", attemptedNumber: value };
    }

    if (value * 10 <= tabCount) {
      this.buffer = nextBuffer;
      return { status: "pending", buffer: nextBuffer, previewTabNumber: value };
    }

    this.buffer = "";
    return { status: "commit", tabIndex: value - 1, tabNumber: value };
  }

  flushPending(tabCount: number): { tabIndex: number; tabNumber: number } | null {
    if (!this.buffer) return null;
    const value = Number.parseInt(this.buffer, 10);
    this.buffer = "";
    if (!Number.isFinite(value) || value < 1 || value > tabCount) {
      return null;
    }
    return { tabIndex: value - 1, tabNumber: value };
  }
}
