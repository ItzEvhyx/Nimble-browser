import test from "node:test";
import assert from "node:assert/strict";
import { buildFloatingModeCheatSheet } from "../src/shortcuts.ts";

test("buildFloatingModeCheatSheet formats shortcuts for Windows/Linux and macOS", () => {
  const linuxGroups = buildFloatingModeCheatSheet(undefined, "linux");
  assert.equal(linuxGroups.length, 3);
  assert.equal(linuxGroups[0].items[0].combo, "Ctrl+L or //");
  assert.equal(linuxGroups[1].items[0].combo, "Ctrl+T");

  const macGroups = buildFloatingModeCheatSheet(undefined, "macos");
  assert.equal(macGroups[0].items[0].combo, "Cmd+L or //");
  assert.equal(macGroups[1].items[0].combo, "Cmd+T");
});

test("buildFloatingModeCheatSheet reflects custom user shortcuts", () => {
  const groups = buildFloatingModeCheatSheet(
    { "focus-address-bar": "Ctrl+K", "new-tab": "Ctrl+N" },
    "windows",
  );
  assert.equal(groups[0].items[0].combo, "Ctrl+K or //");
  assert.equal(groups[1].items[0].combo, "Ctrl+N");
});
