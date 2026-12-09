import type {
  BetterMarksCategory,
  BetterMarksSettings,
  BetterMarksState,
} from "../types.ts";

export const FAVOURITES_ID = "__favourites__";

export const BETTERMARKS_DEFAULT_SHORTCUTS = {
  trigger_bookmark: "Ctrl+Shift+S",
  _execute_action: "Ctrl+Shift+B",
  bookmark_all_tabs: "Ctrl+Shift+A",
} as const;

export function createDefaultSettings(): BetterMarksSettings {
  return {
    accent: "#ffffff",
    font: "'Nunito', sans-serif",
    bg: "linear-gradient(135deg, #1a1a2e, #16213e)",
    bgType: "gradient",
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

export function normalizeHex(val: string): string {
  const trimmed = val.trim();
  return trimmed.startsWith("#") ? trimmed : `#${trimmed}`;
}

export function deriveModalBg(settings: Pick<BetterMarksSettings, "bgType" | "bg">): string {
  const { bgType, bg } = settings;
  if (bgType === "none" || bgType === "image") return "rgba(12, 14, 26, 0.97)";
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
