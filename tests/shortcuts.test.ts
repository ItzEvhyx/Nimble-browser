import assert from "node:assert/strict";
import test from "node:test";
import {
  captureShortcutFromEvent,
  findShortcutConflict,
  formatShortcutDisplay,
  getEffectiveShortcut,
  getFloatingControlsShortcutDisplay,
  matchesBrowserShortcut,
  matchesFloatingControlsShortcut,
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
  assert.equal(getEffectiveShortcut(custom, "next-tab"), "Ctrl+Tab");
  assert.equal(getEffectiveShortcut(custom, "prev-tab"), "Ctrl+Shift+Tab");
  assert.equal(
    matchesBrowserShortcut(
      { key: "Tab", ctrlKey: true, shiftKey: false, altKey: false, metaKey: false },
      "Ctrl+Tab",
      "windows",
    ),
    true,
  );
  assert.equal(
    matchesBrowserShortcut(
      { key: "Tab", ctrlKey: true, shiftKey: true, altKey: false, metaKey: false },
      "Ctrl+Shift+Tab",
      "windows",
    ),
    true,
  );
  assert.equal(findShortcutConflict(custom, "open-settings", "Alt+T")?.id, "new-tab");
  assert.equal(findShortcutConflict(custom, "open-settings", "Ctrl+Shift+,"), null);
});

test("matches floating controls shortcut: Alt+S on Windows/Linux and Cmd+S on macOS", () => {
  assert.equal(getFloatingControlsShortcutDisplay("windows"), "Alt+S");
  assert.equal(getFloatingControlsShortcutDisplay("linux"), "Alt+S");
  assert.equal(getFloatingControlsShortcutDisplay("macos"), "Cmd+S");

  assert.equal(
    matchesFloatingControlsShortcut(
      { key: "s", code: "KeyS", ctrlKey: false, shiftKey: false, altKey: true, metaKey: false },
      "windows",
    ),
    true,
  );
  assert.equal(
    matchesFloatingControlsShortcut(
      { key: "S", code: "KeyS", ctrlKey: false, shiftKey: false, altKey: true, metaKey: false },
      "linux",
    ),
    true,
  );
  assert.equal(
    matchesFloatingControlsShortcut(
      { key: "s", code: "KeyS", ctrlKey: true, shiftKey: false, altKey: false, metaKey: false },
      "windows",
    ),
    false,
  );
  assert.equal(
    matchesFloatingControlsShortcut(
      { key: "s", code: "KeyS", ctrlKey: false, shiftKey: false, altKey: false, metaKey: true },
      "macos",
    ),
    true,
  );
  assert.equal(
    matchesFloatingControlsShortcut(
      { key: "s", code: "KeyS", ctrlKey: false, shiftKey: false, altKey: true, metaKey: false },
      "macos",
    ),
    false,
  );
  // macOS save-page-as defaults to Cmd+Alt+S so it does not collide with Cmd+S floating controls.
  assert.equal(getEffectiveShortcut(undefined, "save-page-as", "windows"), "Ctrl+S");
  assert.equal(getEffectiveShortcut(undefined, "save-page-as", "macos"), "Ctrl+Alt+S");
  assert.equal(
    formatShortcutDisplay(getEffectiveShortcut(undefined, "save-page-as", "macos"), "macos"),
    "Cmd+Alt+S",
  );
});

test("matches Ctrl+Left/Right (Cmd+Left/Right on macOS) for back and forward navigation", () => {
  assert.equal(getEffectiveShortcut(undefined, "navigate-back", "linux"), "Ctrl+ArrowLeft");
  assert.equal(getEffectiveShortcut(undefined, "navigate-forward", "windows"), "Ctrl+ArrowRight");
  assert.equal(formatShortcutDisplay("Ctrl+ArrowLeft", "linux"), "Ctrl+←");
  assert.equal(formatShortcutDisplay("Ctrl+ArrowRight", "macos"), "Cmd+→");

  assert.equal(
    matchesBrowserShortcut(
      { key: "ArrowLeft", ctrlKey: true, shiftKey: false, altKey: false, metaKey: false },
      getEffectiveShortcut(undefined, "navigate-back", "linux"),
      "linux",
    ),
    true,
  );
  assert.equal(
    matchesBrowserShortcut(
      { key: "ArrowRight", ctrlKey: true, shiftKey: false, altKey: false, metaKey: false },
      getEffectiveShortcut(undefined, "navigate-forward", "windows"),
      "windows",
    ),
    true,
  );
  assert.equal(
    matchesBrowserShortcut(
      { key: "ArrowLeft", ctrlKey: false, shiftKey: false, altKey: false, metaKey: true },
      getEffectiveShortcut(undefined, "navigate-back", "macos"),
      "macos",
    ),
    true,
  );
  assert.equal(
    matchesBrowserShortcut(
      { key: "ArrowRight", ctrlKey: false, shiftKey: false, altKey: false, metaKey: true },
      getEffectiveShortcut(undefined, "navigate-forward", "macos"),
      "macos",
    ),
    true,
  );
});
