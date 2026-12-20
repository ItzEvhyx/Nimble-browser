// Lazy Google Font loading — only fetch what is needed

const LOADED_FONT_HREFS = new Set<string>([
  "https://fonts.googleapis.com/css2?family=Nunito:wght@700;800;900&display=swap",
]);

const SYSTEM_FONT_FAMILIES = new Set<string>([
  "'Georgia', serif",
  "'Courier New', monospace",
  "'Trebuchet MS', sans-serif",
]);

export const FONT_CSS_PARAMS: Record<string, string> = {
  "'Nunito', sans-serif": "family=Nunito:wght@700;800;900",
  "'Roboto', sans-serif": "family=Roboto:wght@400;700",
  "'Open Sans', sans-serif": "family=Open+Sans:wght@400;700",
  "'Lato', sans-serif": "family=Lato:wght@400;700",
  "'Montserrat', sans-serif": "family=Montserrat:wght@400;700",
  "'Poppins', sans-serif": "family=Poppins:wght@400;700",
  "'Raleway', sans-serif": "family=Raleway:wght@400;700",
  "'Oswald', sans-serif": "family=Oswald:wght@400;700",
  "'Merriweather', serif": "family=Merriweather:wght@400;700",
  "'Playfair Display', serif": "family=Playfair+Display:wght@400;700",
  "'Source Sans 3', sans-serif": "family=Source+Sans+3:wght@400;700",
  "'Ubuntu', sans-serif": "family=Ubuntu:wght@400;700",
  "'PT Sans', sans-serif": "family=PT+Sans:wght@400;700",
  "'Fira Sans', sans-serif": "family=Fira+Sans:wght@400;700",
  "'Noto Sans', sans-serif": "family=Noto+Sans:wght@400;700",
  "'DM Sans', sans-serif": "family=DM+Sans:wght@400;700",
  "'Inconsolata', monospace": "family=Inconsolata:wght@400;700",
  "'Fira Code', monospace": "family=Fira+Code:wght@400;700",
  "'JetBrains Mono', monospace": "family=JetBrains+Mono:wght@400;700",
  "'Source Code Pro', monospace": "family=Source+Code+Pro:wght@400;700",
};

const FONT_PANEL_CSS = Object.values(FONT_CSS_PARAMS).join("&");

function appendFontStylesheet(href: string): Promise<void> {
  if (LOADED_FONT_HREFS.has(href)) return Promise.resolve();
  LOADED_FONT_HREFS.add(href);
  return new Promise((resolve) => {
    const link = document.createElement("link");
    link.rel = "stylesheet";
    link.href = href;
    link.onload = () => resolve();
    link.onerror = () => resolve();
    document.head.appendChild(link);
  });
}

function loadGoogleFontParams(cssParams: string): Promise<void> {
  return appendFontStylesheet(`https://fonts.googleapis.com/css2?${cssParams}&display=swap`);
}

export function ensureFontLoaded(fontFamily: string | undefined): Promise<void> {
  if (!fontFamily || SYSTEM_FONT_FAMILIES.has(fontFamily)) return Promise.resolve();
  const params = FONT_CSS_PARAMS[fontFamily];
  if (!params) return Promise.resolve();
  return loadGoogleFontParams(params);
}

let panelFontsLoaded = false;
export function loadFontPanelFonts(): Promise<void> {
  if (panelFontsLoaded) return Promise.resolve();
  panelFontsLoaded = true;
  return loadGoogleFontParams(FONT_PANEL_CSS);
}

const ALLOWED_GOOGLE_FONT_ORIGIN = "https://fonts.googleapis.com";
const MAX_FONT_URL_LEN = 512;
const MAX_FONT_FAMILY_LEN = 64;

/**
 * Validates that a custom font stylesheet URL points strictly to Google Fonts' HTTPS CSS2 API
 * with no embedded userinfo, non-standard port, fragment, or arbitrary third-party host.
 */
export function isAllowedGoogleFontStylesheetUrl(rawUrl: string): boolean {
  if (!rawUrl || rawUrl.length > MAX_FONT_URL_LEN) return false;
  try {
    const parsed = new URL(rawUrl.trim());
    if (parsed.origin !== ALLOWED_GOOGLE_FONT_ORIGIN) return false;
    if (parsed.pathname !== "/css2") return false;
    if (parsed.username || parsed.password || parsed.hash) return false;
    const family = parsed.searchParams.get("family");
    return Boolean(family && family.trim().length > 0);
  } catch {
    return false;
  }
}

/**
 * Sanitizes a user-supplied custom font family name so it cannot break out of CSS
 * `font-family: '<name>', sans-serif` declarations or inject arbitrary CSS tokens.
 */
export function sanitizeCustomFontFamily(raw: string): string | null {
  const collapsed = raw.trim().replace(/\s+/g, " ");
  if (!collapsed || collapsed.length > MAX_FONT_FAMILY_LEN) return null;
  if (!/^[A-Za-z0-9][A-Za-z0-9 -]*$/.test(collapsed)) return null;
  return collapsed;
}

export function loadFontFromUrl(url: string): void {
  if (!isAllowedGoogleFontStylesheetUrl(url) || LOADED_FONT_HREFS.has(url)) return;
  const canonicalUrl = new URL(url.trim()).toString();
  if (LOADED_FONT_HREFS.has(canonicalUrl)) return;
  LOADED_FONT_HREFS.add(canonicalUrl);
  fetch(canonicalUrl, { method: "HEAD" })
    .then((res) => {
      const ct = res.headers.get("content-type") || "";
      if (res.ok && ct.includes("text/css")) {
        const link = document.createElement("link");
        link.rel = "stylesheet";
        link.href = canonicalUrl;
        document.head.appendChild(link);
      } else {
        LOADED_FONT_HREFS.delete(canonicalUrl);
      }
    })
    .catch(() => {
      LOADED_FONT_HREFS.delete(canonicalUrl);
    });
}
