import assert from "node:assert/strict";
import test from "node:test";
import {
  captureShortcutFromEvent,
  findShortcutConflict,
  formatShortcutDisplay,
  getEffectiveShortcut,
  matchesBrowserShortcut,
} from "../src/shortcuts.ts";

test("captures valid custom keyboard shortcuts and rejects bare letters", () => {
  assert.deepEqual(
    captureShortcutFromEvent(
      { key: "k", ctrlKey: true, shiftKey: true, altKey: false, metaKey: false },
      "linux",
    ),
    { combo: "Ctrl+Shift+K" },
  );

  assert.deepEqual(
    captureShortcutFromEvent(
      { key: "F9", ctrlKey: false, shiftKey: false, altKey: false, metaKey: false },
      "linux",
    ),
    { combo: "F9" },
  );

  const bare = captureShortcutFromEvent(
    { key: "a", ctrlKey: false, shiftKey: false, altKey: false, metaKey: false },
    "linux",
  );
  assert.equal(bare.combo, null);
  assert.ok(bare.error);

  const shiftOnly = captureShortcutFromEvent(
    { key: "A", ctrlKey: false, shiftKey: true, altKey: false, metaKey: false },
    "linux",
  );
  assert.equal(shiftOnly.combo, null);
  assert.ok(shiftOnly.error);
});

test("matches custom and default shortcuts across Linux and macOS", () => {
  assert.equal(
    matchesBrowserShortcut(
      { key: "t", ctrlKey: true, shiftKey: false, altKey: false, metaKey: false },
      "Ctrl+T",
      "linux",
    ),
    true,
  );
  assert.equal(
    matchesBrowserShortcut(
      { key: "t", ctrlKey: false, shiftKey: false, altKey: false, metaKey: true },
      "Ctrl+T",
      "macos",
    ),
    true,
  );
  assert.equal(
    matchesBrowserShortcut(
      { key: "Delete", ctrlKey: true, shiftKey: true, altKey: false, metaKey: false },
      "Ctrl+Shift+Delete",
      "linux",
    ),
    true,
  );
  assert.equal(formatShortcutDisplay("Ctrl+Shift+Delete", "linux"), "Ctrl+Shift+Del");
  assert.equal(formatShortcutDisplay("Ctrl+Shift+T", "macos"), "Cmd+Shift+T");
});

test("resolves overrides and detects shortcut conflicts", () => {
  const custom = { "new-tab": "Alt+T" };
  assert.equal(getEffectiveShortcut(custom, "new-tab"), "Alt+T");
  assert.equal(getEffectiveShortcut(custom, "close-tab"), "Ctrl+W");
  assert.equal(findShortcutConflict(custom, "open-settings", "Alt+T")?.id, "new-tab");
  assert.equal(findShortcutConflict(custom, "open-settings", "Ctrl+Shift+,"), null);
});
