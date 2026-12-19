import assert from "node:assert/strict";
import test from "node:test";

import {
  BETTERMARKS_DEFAULT_SHORTCUTS,
  LEGACY_DEFAULT_BG,
  NIMBLE_AUTO_BG,
  NIMBLE_DARK_BG,
  NIMBLE_DARK_MODAL_BG,
  NIMBLE_DEFAULT_ACCENT,
  NIMBLE_LIGHT_BG,
  NIMBLE_LIGHT_MODAL_BG,
  buildExportPayload,
  createDefaultState,
  deriveModalBg,
  extractImageUrlFromCssBg,
  isLightColor,
  isValidHex,
  mergeImportedCategories,
  normalizeHex,
  parseBetterMarksExport,
  resolveNimbleTheme,
} from "../src/extensions/bettermarks/logic.ts";

test("default shortcuts match Nimble keybind mapping", () => {
  assert.deepEqual(BETTERMARKS_DEFAULT_SHORTCUTS, {
    trigger_bookmark: "Ctrl+Shift+S",
    _execute_action: "Ctrl+Shift+B",
    bookmark_all_tabs: "Ctrl+Shift+A",
  });
});

test("hex validation, normalization, modal background derivation, and light-color detection", () => {
  assert.equal(isValidHex("#fff"), true);
  assert.equal(isValidHex("#1a1a2e"), true);
  assert.equal(isValidHex("1a1a2e"), false);
  assert.equal(normalizeHex("1a1a2e"), "#1a1a2e");
  assert.equal(normalizeHex("#abc"), "#abc");

  assert.equal(deriveModalBg({ bgType: "none", bg: "#0d1117" }), "rgba(12, 14, 26, 0.97)");
  assert.equal(deriveModalBg({ bgType: "image", bg: "url('data:image/jpeg;base64,AA')" }), "rgba(12, 14, 26, 0.97)");
  assert.match(deriveModalBg({ bgType: "color", bg: "#2563eb" }), /^rgba\(\d+, \d+, \d+, 0\.97\)$/);
  assert.match(
    deriveModalBg({ bgType: "gradient", bg: "linear-gradient(135deg,#1a1a2e,#16213e)" }),
    /^rgba\(\d+, \d+, \d+, 0\.97\)$/,
  );

  assert.equal(isLightColor("rgba(255, 255, 255, 0.97)"), true);
  assert.equal(isLightColor("rgba(18, 20, 34, 0.97)"), false);
  assert.equal(isLightColor("#e2e8f0"), true);
  assert.equal(isLightColor("#0d1117"), false);
});

test("extractImageUrlFromCssBg unwraps css url() syntax cleanly", () => {
  assert.equal(
    extractImageUrlFromCssBg("url('data:image/jpeg;base64,abc123') center/cover no-repeat"),
    "data:image/jpeg;base64,abc123",
  );
  assert.equal(
    extractImageUrlFromCssBg("url(https://res.cloudinary.com/demo/image/upload/sample.jpg)"),
    "https://res.cloudinary.com/demo/image/upload/sample.jpg",
  );
  assert.equal(extractImageUrlFromCssBg("linear-gradient(135deg,#1a1a2e,#16213e)"), null);
});

test("export and import round-trip preserves BetterMarks v1.0 schema and deduplicates on merge", () => {
  const state = createDefaultState();
  state.settings.accent = "#38bdf8";
  state.categories.push({
    id: "cat_1",
    name: "Design",
    bg: null,
    bgAssetId: null,
    bookmarks: [
      { id: "bm_1", name: "Figma", url: "https://figma.com", pinned: true },
    ],
  });

  const exported = buildExportPayload(state);
  assert.equal(exported.version, "1.0");
  assert.equal(exported.app, "BetterMarks");
  assert.equal(exported.settings.accent, "#38bdf8");
  assert.equal(exported.categories[0].bookmarks[0].pinned, true);

  const parsed = parseBetterMarksExport(JSON.stringify(exported));
  assert.equal(parsed.categories.length, 1);

  const { merged, importedCatCount, importedBmCount } = mergeImportedCategories(state.categories, [
    {
      id: "cat_new_1",
      name: "design", // case-insensitive match with existing "Design"
      bg: "data:image/jpeg;base64,XYZ",
      bgAssetId: "bg_xyz",
      bookmarks: [
        { id: "bm_dup", name: "Figma Duplicate", url: "https://figma.com", pinned: false },
        { id: "bm_2", name: "Dribbble", url: "https://dribbble.com", pinned: false },
      ],
    },
    {
      id: "cat_new_2",
      name: "Dev",
      bg: null,
      bgAssetId: null,
      bookmarks: [{ id: "bm_3", name: "Rust", url: "https://rust-lang.org", pinned: true }],
    },
  ]);

  assert.equal(importedCatCount, 2);
  assert.equal(importedBmCount, 3);
  assert.equal(merged.length, 2);
  assert.equal(merged[0].name, "Design");
  assert.equal(merged[0].bookmarks.length, 2); // duplicate URL skipped
  assert.equal(merged[0].bg, "data:image/jpeg;base64,XYZ"); // filled missing bg
  assert.equal(merged[1].name, "Dev");
});

test("parseBetterMarksExport rejects malformed files", () => {
  assert.throws(() => parseBetterMarksExport("{}"), /Invalid BetterMarks export file/);
});

test("default BetterMarks theme adapts to Nimble dark and light appearance", () => {
  const state = createDefaultState();
  assert.equal(state.settings.bgType, "auto");
  assert.equal(state.settings.bg, NIMBLE_AUTO_BG);
  assert.equal(state.settings.accent, NIMBLE_DEFAULT_ACCENT);

  const dark = resolveNimbleTheme(state.settings, "dark");
  assert.equal(dark.bg, NIMBLE_DARK_BG);
  assert.equal(dark.modalBg, NIMBLE_DARK_MODAL_BG);
  assert.equal(dark.accent, "#2563eb");
  assert.equal(dark.accentFg, "#ffffff");
  assert.equal(dark.isLightSurface, false);
  assert.equal(dark.isLightModal, false);

  const light = resolveNimbleTheme(state.settings, "light");
  assert.equal(light.bg, NIMBLE_LIGHT_BG);
  assert.equal(light.modalBg, NIMBLE_LIGHT_MODAL_BG);
  assert.equal(light.accent, "#2563eb");
  assert.equal(light.accentFg, "#ffffff");
  assert.equal(light.isLightSurface, true);
  assert.equal(light.isLightModal, true);

  // Untouched legacy defaults migrate seamlessly to Nimble dark/light theme
  const legacy = {
    bgType: "gradient" as const,
    bg: LEGACY_DEFAULT_BG,
    accent: "#ffffff",
    modalBg: null,
  };
  assert.equal(resolveNimbleTheme(legacy, "light").bg, NIMBLE_LIGHT_BG);
  assert.equal(resolveNimbleTheme(legacy, "light").accent, "#2563eb");
  assert.equal(resolveNimbleTheme(legacy, "dark").bg, NIMBLE_DARK_BG);
});
