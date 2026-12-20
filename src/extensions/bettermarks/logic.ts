import type {
  BetterMarksCategory,
  BetterMarksSettings,
  BetterMarksState,
} from "../types.ts";

export const FAVOURITES_ID = "__favourites__";

export const NIMBLE_AUTO_BG = "nimble-auto";
export const LEGACY_DEFAULT_BG = "linear-gradient(135deg, #1a1a2e, #16213e)";
export const NIMBLE_DEFAULT_ACCENT = "#2563eb";
export const NIMBLE_DARK_BG = "linear-gradient(155deg, #26262b 0%, #1f1f23 52%, #17171b 100%)";
export const NIMBLE_LIGHT_BG = "linear-gradient(155deg, #f6f6fa 0%, #eaeaf0 52%, #dcdce2 100%)";
export const NIMBLE_DARK_MODAL_BG = "rgba(31, 31, 35, 0.97)";
export const NIMBLE_LIGHT_MODAL_BG = "rgba(244, 244, 248, 0.98)";

export type BetterMarksAppearance = "dark" | "light";

export const BETTERMARKS_DEFAULT_SHORTCUTS = {
  trigger_bookmark: "Ctrl+Shift+S",
  _execute_action: "Ctrl+Shift+B",
  bookmark_all_tabs: "Ctrl+Shift+A",
} as const;

export function createDefaultSettings(): BetterMarksSettings {
  return {
    accent: NIMBLE_DEFAULT_ACCENT,
    font: "'Nunito', sans-serif",
    bg: NIMBLE_AUTO_BG,
    bgType: "auto",
    bgAssetId: null,
    bgPublicId: null,
    modalBg: null,
    customFonts: [],
    sidebarHidden: false,
    favouritesBg: null,
    favouritesBgAssetId: null,
    favouritesBgId: null,
    importBg: null,
    importBgId: null,
    dimOpacity: 0,
    customShortcuts: { ...BETTERMARKS_DEFAULT_SHORTCUTS },
  };
}

export function isAdaptiveDefaultBg(
  settings: Pick<BetterMarksSettings, "bgType" | "bg">,
): boolean {
  if (settings.bgType === "auto") return true;
  const trimmed = (settings.bg || "").trim();
  if (trimmed === NIMBLE_AUTO_BG) return true;
  return settings.bgType === "gradient" && trimmed === LEGACY_DEFAULT_BG;
}

export function resolveEffectiveAccent(
  settings: Pick<BetterMarksSettings, "accent" | "bgType" | "bg" | "modalBg">,
): string {
  const raw = (settings.accent || "").trim();
  if (!raw) return NIMBLE_DEFAULT_ACCENT;
  // Migrate untouched legacy default (#ffffff on legacy dark navy gradient) to Nimble's blue accent.
  if (
    raw.toLowerCase() === "#ffffff" &&
    settings.bgType === "gradient" &&
    (settings.bg || "").trim() === LEGACY_DEFAULT_BG &&
    !settings.modalBg
  ) {
    return NIMBLE_DEFAULT_ACCENT;
  }
  return raw;
}

export function resolveNimbleTheme(
  settings: Pick<BetterMarksSettings, "accent" | "bgType" | "bg" | "modalBg">,
  appearance: BetterMarksAppearance,
): {
  bg: string;
  modalBg: string;
  accent: string;
  accentFg: string;
  isAdaptive: boolean;
  isLightSurface: boolean;
  isLightModal: boolean;
} {
  const isLight = appearance === "light";
  const isAdaptive = isAdaptiveDefaultBg(settings);
  const accent = resolveEffectiveAccent(settings);
  const accentFg = isLightColor(accent) ? "#111827" : "#ffffff";

  let bg: string;
  let isLightSurface: boolean;
  if (isAdaptive) {
    bg = isLight ? NIMBLE_LIGHT_BG : NIMBLE_DARK_BG;
    isLightSurface = isLight;
  } else if (settings.bgType === "none") {
    bg = isLight ? "#eaeaf0" : "#1f1f23";
    isLightSurface = isLight;
  } else {
    bg = settings.bg;
    isLightSurface = settings.bgType !== "image" && isLightColor(settings.bg);
  }

  const modalBg = settings.modalBg || deriveModalBg(settings, appearance);
  const isLightModal = isLightColor(modalBg);
  return { bg, modalBg, accent, accentFg, isAdaptive, isLightSurface, isLightModal };
}

export function createDefaultState(): BetterMarksState {
  return {
    version: 1,
    selectedCategoryId: null,
    settings: createDefaultSettings(),
    categories: [],
  };
}

export function hexToRgb(hex: string): { r: number; g: number; b: number } {
  let cleaned = hex.replace("#", "");
  if (cleaned.length === 3) {
    cleaned = cleaned
      .split("")
      .map((c) => c + c)
      .join("");
  }
  const n = parseInt(cleaned, 16);
  return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
}

export function isValidHex(val: string): boolean {
  return /^#([0-9A-Fa-f]{3}|[0-9A-Fa-f]{6})$/.test(val.trim());
}

/**
 * Returns true iff `val` is a safe base64-encoded raster image data URL (PNG, JPEG, WebP, GIF)
 * with no SVG/XML payload and no CSS breakout characters.
 */
export function isSafeRasterImageDataUrl(val: string): boolean {
  return /^data:image\/(png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$/i.test(val.trim());
}

/**
 * Validates a BetterMarks CSS background value (for page or category cards) against CSS
 * breakout characters, executable `data:image/svg+xml` payloads, and remote `http(s)://`
 * tracking URLs.
 */
export function isSafeBetterMarksBackgroundValue(raw: string | null | undefined): boolean {
  if (!raw) return false;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 20 * 1024 * 1024) return false;
  if (trimmed === NIMBLE_AUTO_BG) return true;
  if (isValidHex(trimmed)) return true;
  if (isSafeRasterImageDataUrl(trimmed)) return true;
  // Hydrated page background: `url('data:image/jpeg;base64,...') center/cover no-repeat`
  const cssDataUrlMatch = trimmed.match(
    /^url\('([^']+)'\)(?:\s+center\/cover\s+no-repeat)?$/,
  );
  if (cssDataUrlMatch && isSafeRasterImageDataUrl(cssDataUrlMatch[1])) {
    return true;
  }
  // Safe color / gradient values (no quotes, backslashes, semicolons, braces, newlines, or url()).
  if (/[;{}\\"'\r\n]/.test(trimmed) || /\burl\s*\(/i.test(trimmed)) {
    return false;
  }
  if (/^rgba?\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}(?:\s*,\s*(?:0|1|0?\.\d+))?\s*\)$/i.test(trimmed)) {
    return true;
  }
  if (/^(?:linear|radial)-gradient\([A-Za-z0-9#%,.\s()-]+\)$/i.test(trimmed)) {
    return true;
  }
  return false;
}

export function normalizeHex(val: string): string {
  const trimmed = val.trim();
  return trimmed.startsWith("#") ? trimmed : `#${trimmed}`;
}

export function deriveModalBg(
  settings: Pick<BetterMarksSettings, "bgType" | "bg">,
  appearance?: BetterMarksAppearance,
): string {
  const { bgType, bg } = settings;
  if (isAdaptiveDefaultBg(settings)) {
    return appearance === "light" ? NIMBLE_LIGHT_MODAL_BG : NIMBLE_DARK_MODAL_BG;
  }
  if (bgType === "none") {
    if (appearance === "light") return NIMBLE_LIGHT_MODAL_BG;
    return "rgba(12, 14, 26, 0.97)";
  }
  if (bgType === "image") return "rgba(12, 14, 26, 0.97)";
  if (bgType === "color") {
    const hex = bg.replace("#", "");
    if (/^([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/.test(hex)) {
      const { r, g, b } = hexToRgb(hex);
      return `rgba(${Math.round(r * 0.18)}, ${Math.round(g * 0.18)}, ${Math.round(b * 0.22)}, 0.97)`;
    }
    return "rgba(12, 14, 26, 0.97)";
  }
  if (bgType === "gradient") {
    const match = bg.match(/#([0-9a-fA-F]{3,6})/);
    if (match) {
      const { r, g, b } = hexToRgb(match[1]);
      return `rgba(${Math.round(r * 0.45 + 6)}, ${Math.round(g * 0.45 + 6)}, ${Math.round(b * 0.5 + 10)}, 0.97)`;
    }
  }
  return "rgba(12, 14, 26, 0.97)";
}

export function isLightColor(rgba: string): boolean {
  const match = rgba.match(/rgba?\(\s*(\d+),\s*(\d+),\s*(\d+)/);
  if (!match) {
    const hexMatch = rgba.match(/#([0-9a-fA-F]{3,6})/);
    if (hexMatch) {
      const { r, g, b } = hexToRgb(hexMatch[1]);
      return r * 0.299 + g * 0.587 + b * 0.114 > 160;
    }
    return false;
  }
  return +match[1] * 0.299 + +match[2] * 0.587 + +match[3] * 0.114 > 160;
}

export function extractImageUrlFromCssBg(bg: string): string | null {
  const match = bg.match(/url\(['"]?([^'")]+)['"]?\)/i);
  return match ? match[1] : null;
}

export function buildExportPayload(state: BetterMarksState) {
  return {
    version: "1.0",
    exportedAt: new Date().toISOString(),
    app: "BetterMarks",
    settings: {
      accent: state.settings.accent,
      font: state.settings.font,
      bg: state.settings.bg,
      bgType: state.settings.bgType,
      bgPublicId: null,
      modalBg: state.settings.modalBg || null,
      customFonts: state.settings.customFonts || [],
    },
    categories: state.categories.map((cat) => ({
      name: cat.name,
      bg: cat.bg || null,
      bgPublicId: null,
      bookmarks: (cat.bookmarks || []).map((bm) => ({
        name: bm.name,
        url: bm.url,
        pinned: bm.pinned || false,
      })),
    })),
  };
}

export interface ParsedImportData {
  version: string;
  settings?: Partial<BetterMarksSettings>;
  categories: Array<{
    name: string;
    bg?: string | null;
    bookmarks?: Array<{ name: string; url: string; pinned?: boolean }>;
  }>;
}

export function parseBetterMarksExport(rawJson: string): ParsedImportData {
  const data = JSON.parse(rawJson) as Partial<ParsedImportData>;
  if (!data || !data.version || !Array.isArray(data.categories)) {
    throw new Error("Invalid BetterMarks export file. Missing required fields.");
  }
  return data as ParsedImportData;
}

export function mergeImportedCategories(
  existingCategories: BetterMarksCategory[],
  imported: BetterMarksCategory[],
): { merged: BetterMarksCategory[]; importedCatCount: number; importedBmCount: number; firstCategoryId: string | null } {
  const merged: BetterMarksCategory[] = existingCategories.map((c) => ({
    ...c,
    bookmarks: [...(c.bookmarks || [])],
  }));

  let firstCategoryId: string | null = null;
  let importedBmCount = 0;

  for (const importedCat of imported) {
    importedBmCount += importedCat.bookmarks.length;
    const existing = merged.find(
      (c) => c.name.toLowerCase() === importedCat.name.toLowerCase(),
    );
    if (existing) {
      if (!firstCategoryId) firstCategoryId = existing.id;
      for (const bm of importedCat.bookmarks) {
        if (!existing.bookmarks.some((e) => e.url === bm.url)) {
          existing.bookmarks.unshift(bm);
        }
      }
      if (!existing.bg && importedCat.bg) {
        existing.bg = importedCat.bg;
        existing.bgAssetId = importedCat.bgAssetId ?? null;
      }
    } else {
      if (!firstCategoryId) firstCategoryId = importedCat.id;
      merged.push(importedCat);
    }
  }

  return {
    merged,
    importedCatCount: imported.length,
    importedBmCount,
    firstCategoryId,
  };
}
