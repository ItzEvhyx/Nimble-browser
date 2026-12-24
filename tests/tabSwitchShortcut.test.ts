import assert from "node:assert/strict";
import test from "node:test";
import {
  extractShortcutDigit,
  TabSwitchChordState,
} from "../src/tabSwitchShortcut.ts";

test("extracts digits from top-row and numpad keyboard events", () => {
  assert.equal(extractShortcutDigit({ key: "1", code: "Digit1" }), 1);
  assert.equal(extractShortcutDigit({ key: "0", code: "Digit0" }), 0);
  assert.equal(extractShortcutDigit({ key: "End", code: "Numpad1" }), 1);
  assert.equal(extractShortcutDigit({ key: "a", code: "KeyA" }), null);
});

test("switches immediately for single-digit tabs when < 10 tabs exist and leaves Ctrl+0 alone", () => {
  const chord = new TabSwitchChordState();
  assert.deepEqual(chord.pushDigit(0, 8), { status: "ignored" });
  assert.deepEqual(chord.pushDigit(1, 8), { status: "commit", tabIndex: 0, tabNumber: 1 });
  assert.deepEqual(chord.pushDigit(8, 8), { status: "commit", tabIndex: 7, tabNumber: 8 });
  assert.deepEqual(chord.pushDigit(9, 8), { status: "out-of-range", attemptedNumber: 9 });
});

test("buffers multi-digit Ctrl+1 0, Ctrl+1 1, Ctrl+1 2 when 10+ tabs exist and flushes on release", () => {
  const chord = new TabSwitchChordState();

  // With 12 tabs, Ctrl+2 cannot be extended to 20, so it commits immediately.
  assert.deepEqual(chord.pushDigit(2, 12), { status: "commit", tabIndex: 1, tabNumber: 2 });

  // Ctrl+1 waits for a second digit (0, 1, 2) or Ctrl release.
  assert.deepEqual(chord.pushDigit(1, 12), { status: "pending", buffer: "1", previewTabNumber: 1 });
  assert.equal(chord.hasPending(), true);
  assert.deepEqual(chord.pushDigit(0, 12), { status: "commit", tabIndex: 9, tabNumber: 10 });
  assert.equal(chord.hasPending(), false);

  // Ctrl+1 then 1 -> tab 11 (index 10).
  assert.deepEqual(chord.pushDigit(1, 12), { status: "pending", buffer: "1", previewTabNumber: 1 });
  assert.deepEqual(chord.pushDigit(1, 12), { status: "commit", tabIndex: 10, tabNumber: 11 });

  // Ctrl+1 then 2 -> tab 12 (index 11).
  assert.deepEqual(chord.pushDigit(1, 12), { status: "pending", buffer: "1", previewTabNumber: 1 });
  assert.deepEqual(chord.pushDigit(2, 12), { status: "commit", tabIndex: 11, tabNumber: 12 });

  // Ctrl+1 then release Ctrl -> flushes to tab 1 (index 0).
  assert.deepEqual(chord.pushDigit(1, 12), { status: "pending", buffer: "1", previewTabNumber: 1 });
  assert.deepEqual(chord.flushPending(12), { tabIndex: 0, tabNumber: 1 });
  assert.equal(chord.hasPending(), false);

  // Ctrl+1 then 9 with only 12 tabs -> out of range, clears buffer.
  assert.deepEqual(chord.pushDigit(1, 12), { status: "pending", buffer: "1", previewTabNumber: 1 });
  assert.deepEqual(chord.pushDigit(9, 12), { status: "out-of-range", attemptedNumber: 19 });
  assert.equal(chord.hasPending(), false);
});
