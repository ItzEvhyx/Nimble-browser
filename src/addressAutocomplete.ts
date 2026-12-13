import type { AddressSuggestion } from "./types";

export interface InlineAutocompleteMatch {
  typedPrefix: string;
  completedText: string;
  suffix: string;
  suggestion: AddressSuggestion;
  resolvedUrl: string | null;
}

function extractSearchQueryFromUrl(rawUrl: string): string | null {
  try {
    const parsed = new URL(rawUrl);
    const host = parsed.hostname.toLowerCase();
    const isSearchEngine =
      host === "www.google.com" ||
      host === "google.com" ||
      host === "search.brave.com" ||
      host === "duckduckgo.com" ||
      host === "www.bing.com" ||
      host === "bing.com";
    if (!isSearchEngine) return null;
    const q = parsed.searchParams.get("q")?.trim();
    return q && q.length > 0 ? q : null;
  } catch {
    return null;
  }
}

function stripLeadingScheme(url: string): string {
  return url.replace(/^https?:\/\//i, "");
}

function registrableRootHost(host: string): string | null {
  const parts = host.toLowerCase().split(".").filter(Boolean);
  if (parts.length < 3) return null;
  // Preserve multi-part ccTLDs like .co.uk / .com.ph
  const last = parts[parts.length - 1];
  const secondLast = parts[parts.length - 2];
  if (last.length === 2 && secondLast.length <= 3 && parts.length >= 4) {
    return parts.slice(-3).join(".");
  }
  return parts.slice(-2).join(".");
}

/**
 * Computes a Brave/Chrome-style inline omnibox autocomplete match from ranked
 * local suggestions (open tabs, browsing history, quick sites, pinned projects).
 *
 * Returns `null` when nothing cleanly extends the user's exact typed prefix.
 */
export function computeInlineAutocomplete(
  typed: string,
  items: readonly AddressSuggestion[],
): InlineAutocompleteMatch | null {
  if (!typed || /^\s/.test(typed) || items.length === 0) {
    return null;
  }

  const typedLower = typed.toLowerCase();
  const hasExplicitScheme = /^https?:\/\//i.test(typed);
  const hasPathSlash = hasExplicitScheme
    ? typed.replace(/^https?:\/\//i, "").includes("/")
    : typed.includes("/");

  const destinationItems = items.filter(
    (item) => item.kind !== "search" && typeof item.url === "string" && item.url.length > 0,
  );

  // Pass 1: Direct URL / host prefix completion (highest priority, like Brave/Chrome).
  for (const item of destinationItems) {
    const rawUrl = item.url!;
    let parsed: URL;
    try {
      parsed = new URL(rawUrl);
    } catch {
      continue;
    }

    const host = parsed.hostname.toLowerCase();
    const hostWithPort = parsed.port ? `${host}:${parsed.port}` : host;
    const wwwStrippedHost = hostWithPort.replace(/^www\./i, "");

    if (hasExplicitScheme) {
      const fullLower = rawUrl.toLowerCase();
      const originWithSlash = `${parsed.origin}/`;
      if (!hasPathSlash && originWithSlash.toLowerCase().startsWith(typedLower) && originWithSlash.length > typed.length) {
        const completed = `${typed}${originWithSlash.slice(typed.length)}`;
        return {
          typedPrefix: typed,
          completedText: completed,
          suffix: completed.slice(typed.length),
          suggestion: item,
          resolvedUrl: originWithSlash,
        };
      }
      if (fullLower.startsWith(typedLower) && rawUrl.length > typed.length) {
        const completed = `${typed}${rawUrl.slice(typed.length)}`;
        return {
          typedPrefix: typed,
          completedText: completed,
          suffix: completed.slice(typed.length),
          suggestion: item,
          resolvedUrl: rawUrl,
        };
      }
      continue;
    }

    const displayNoScheme = stripLeadingScheme(rawUrl).replace(/\/$/, "");
    const displayNoWww = displayNoScheme.replace(/^www\./i, "");

    if (!hasPathSlash) {
      // Complete bare host first (e.g. "git" -> "github.com", "ph.pin" -> "ph.pinterest.com")
      if (hostWithPort.startsWith(typedLower) && hostWithPort.length > typed.length) {
        const completed = `${typed}${hostWithPort.slice(typed.length)}`;
        return {
          typedPrefix: typed,
          completedText: completed,
          suffix: completed.slice(typed.length),
          suggestion: item,
          resolvedUrl: `${parsed.origin}/`,
        };
      }
      if (wwwStrippedHost.startsWith(typedLower) && wwwStrippedHost.length > typed.length) {
        const completed = `${typed}${wwwStrippedHost.slice(typed.length)}`;
        return {
          typedPrefix: typed,
          completedText: completed,
          suffix: completed.slice(typed.length),
          suggestion: item,
          resolvedUrl: `${parsed.origin}/`,
        };
      }
    } else {
      // User already typed a `/`: complete full URL path from history/tabs.
      if (displayNoScheme.toLowerCase().startsWith(typedLower) && displayNoScheme.length > typed.length) {
        const completed = `${typed}${displayNoScheme.slice(typed.length)}`;
        return {
          typedPrefix: typed,
          completedText: completed,
          suffix: completed.slice(typed.length),
          suggestion: item,
          resolvedUrl: rawUrl,
        };
      }
      if (displayNoWww.toLowerCase().startsWith(typedLower) && displayNoWww.length > typed.length) {
        const completed = `${typed}${displayNoWww.slice(typed.length)}`;
        return {
          typedPrefix: typed,
          completedText: completed,
          suffix: completed.slice(typed.length),
          suggestion: item,
          resolvedUrl: rawUrl,
        };
      }
    }
  }

  // Pass 2: Root domain match from subdomain history (e.g. typing "pinteres" with history on "ph.pinterest.com").
  if (!hasExplicitScheme && !hasPathSlash && typed.length >= 2) {
    for (const item of destinationItems) {
      try {
        const parsed = new URL(item.url!);
        const root = registrableRootHost(parsed.hostname);
        if (root && root.startsWith(typedLower) && root.length > typed.length) {
          const completed = `${typed}${root.slice(typed.length)}`;
          return {
            typedPrefix: typed,
            completedText: completed,
            suffix: completed.slice(typed.length),
            suggestion: item,
            resolvedUrl: `${parsed.protocol}//${root}/`,
          };
        }
      } catch {
        continue;
      }
    }
  }

  // Pass 3: Previous search query completion extracted from search-engine history entries.
  if (!hasExplicitScheme) {
    for (const item of destinationItems) {
      const prevQuery = extractSearchQueryFromUrl(item.url!);
      if (
        prevQuery &&
        prevQuery.toLowerCase().startsWith(typedLower) &&
        prevQuery.length > typed.length
      ) {
        const completed = `${typed}${prevQuery.slice(typed.length)}`;
        return {
          typedPrefix: typed,
          completedText: completed,
          suffix: completed.slice(typed.length),
          suggestion: item,
          resolvedUrl: null,
        };
      }
    }
  }

  return null;
}
