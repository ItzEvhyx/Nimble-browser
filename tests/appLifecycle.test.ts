import test from "node:test";
import assert from "node:assert/strict";
import { buildFloatingModeCheatSheet } from "../src/shortcuts.ts";

test("buildFloatingModeCheatSheet formats shortcuts for Windows/Linux and macOS", () => {
  const linuxGroups = buildFloatingModeCheatSheet(undefined, "linux");
  assert.equal(linuxGroups.length, 3);
  assert.equal(linuxGroups[0].items[0].combo, "Alt+S or Ctrl+L");
  assert.equal(linuxGroups[1].items[0].combo, "Ctrl+T");

  const windowsGroups = buildFloatingModeCheatSheet(undefined, "windows");
  assert.equal(windowsGroups[0].items[0].combo, "Alt+S or Ctrl+L");

  const macGroups = buildFloatingModeCheatSheet(undefined, "macos");
  assert.equal(macGroups[0].items[0].combo, "Cmd+S or Cmd+L");
  assert.equal(macGroups[1].items[0].combo, "Cmd+T");
});

test("buildFloatingModeCheatSheet reflects custom user shortcuts", () => {
  const groups = buildFloatingModeCheatSheet(
    { "focus-address-bar": "Ctrl+K", "new-tab": "Ctrl+N" },
    "windows",
  );
  assert.equal(groups[0].items[0].combo, "Alt+S or Ctrl+K");
  assert.equal(groups[1].items[0].combo, "Ctrl+N");
});
