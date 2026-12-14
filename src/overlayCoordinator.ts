import type { ActiveOverlay, DetachSide, DownloadRecord } from "./types.ts";

export interface OverlayDismissResult {
  nextOverlay: ActiveOverlay | null;
  focusTarget: string | null;
}

export type DownloadFileKind = "pdf" | "image" | "archive" | "video" | "audio" | "file";

export interface DateGroupedDownloads {
  label: string;
  items: DownloadRecord[];
}

export interface TabSlotRect {
  id: number;
  left: number;
  width: number;
}

export interface VerticalTabSlotRect {
  id: number;
  top: number;
  height: number;
}

export function isToolbarPopup(overlay: ActiveOverlay | null): boolean {
  return (
    overlay === "site-info" ||
    overlay === "shields" ||
    overlay === "downloads" ||
    overlay === "extensions" ||
    overlay === "menu"
  );
}

export function getOverlayTriggerTarget(overlay: ActiveOverlay): string {
  switch (overlay) {
    case "sidebar":
      return "sidebar-toggle";
    case "site-info":
      return "site-info-btn";
    case "shields":
      return "shields-btn";
    case "downloads":
      return "downloads-btn";
    case "extensions":
      return "extensions-btn";
    case "menu":
      return "menu-btn";
  }
}

export function resolveOverlayToggle(
  current: ActiveOverlay | null,
  requested: ActiveOverlay
): ActiveOverlay | null {
  return current === requested ? null : requested;
}

export function resolveEscapeDismiss(current: ActiveOverlay | null): OverlayDismissResult {
  if (current === null) {
    return { nextOverlay: null, focusTarget: "content" };
  }
  return {
    nextOverlay: null,
    focusTarget: getOverlayTriggerTarget(current),
  };
}

export function resolveOutsideClickDismiss(current: ActiveOverlay | null): OverlayDismissResult {
  if (isToolbarPopup(current)) {
    return { nextOverlay: null, focusTarget: null };
  }
  return { nextOverlay: current, focusTarget: null };
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 B";
  }
  if (bytes < 1024) {
    return `${Math.round(bytes)} B`;
  }
  if (bytes < 1024 * 1024) {
    const kb = bytes / 1024;
    return kb >= 100 ? `${Math.round(kb)} KB` : `${kb.toFixed(1)} KB`;
  }
  if (bytes < 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function formatSpeed(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) {
    return "Calculating…";
  }
  return `${formatBytes(bytesPerSec)}/s`;
}

export function formatEta(etaSeconds: number | null): string {
  if (etaSeconds === null || !Number.isFinite(etaSeconds) || etaSeconds < 0) {
    return "Calculating…";
  }
  const secs = Math.round(etaSeconds);
  if (secs <= 1) {
    return "1s remaining";
  }
  if (secs < 60) {
    return `${secs}s remaining`;
  }
  const mins = Math.floor(secs / 60);
  const remSecs = secs % 60;
  if (mins < 60) {
    return remSecs > 0 ? `${mins}m ${remSecs}s remaining` : `${mins}m remaining`;
  }
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0 ? `${hours}h ${remMins}m remaining` : `${hours}h remaining`;
}

export function formatRelativeTime(timestampMs: number, nowMs: number = Date.now()): string {
  if (!Number.isFinite(timestampMs) || timestampMs <= 0) {
    return "Done";
  }
  const diffSec = Math.max(0, Math.floor((nowMs - timestampMs) / 1000));
  if (diffSec < 120) {
    return "Done";
  }
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) {
    return mins === 1 ? "1 minute ago" : `${mins} minutes ago`;
  }
  const hours = Math.floor(mins / 60);
  if (hours < 24) {
    return hours === 1 ? "1 hour ago" : `${hours} hours ago`;
  }
  const days = Math.floor(hours / 24);
  return days === 1 ? "1 day ago" : `${days} days ago`;
}

export function describeDownloadStatus(item: DownloadRecord, nowMs: number = Date.now()): string {
  switch (item.status) {
    case "in-progress": {
      const pct = Math.round(Math.max(0, Math.min(1, item.progress)) * 100);
      if (item.totalBytes && item.totalBytes > 0) {
        return `${pct}% · ${formatBytes(item.receivedBytes)} / ${formatBytes(item.totalBytes)}`;
      }
      return item.receivedBytes > 0
        ? `Downloading · ${formatBytes(item.receivedBytes)}`
        : "Starting…";
    }
    case "completed": {
      if (!item.fileExists) {
        return "Deleted";
      }
      const sizeBytes = item.totalBytes ?? item.receivedBytes;
      const age = formatRelativeTime(item.completedAtMs ?? item.startedAtMs, nowMs);
      return sizeBytes > 0 ? `${formatBytes(sizeBytes)} · ${age}` : age;
    }
    case "cancelled":
      return "Cancelled";
    case "failed":
      return item.error ? `Failed · ${item.error}` : "Failed";
  }
}

export function classifyDownloadFileKind(filename: string): DownloadFileKind {
  const idx = filename.lastIndexOf(".");
  if (idx < 0 || idx === filename.length - 1) {
    return "file";
  }
  const ext = filename.slice(idx + 1).toLowerCase();
  if (ext === "pdf") return "pdf";
  if (["png", "jpg", "jpeg", "webp", "gif", "svg", "avif", "bmp", "ico"].includes(ext)) {
    return "image";
  }
  if (["zip", "tar", "gz", "tgz", "xz", "bz2", "7z", "rar", "zst"].includes(ext)) {
    return "archive";
  }
  if (["mp4", "mkv", "webm", "mov", "avi"].includes(ext)) {
    return "video";
  }
  if (["mp3", "wav", "flac", "ogg", "m4a", "opus"].includes(ext)) {
    return "audio";
  }
  return "file";
}

export function extractOriginLabel(url: string): string {
  try {
    const parsed = new URL(url);
    return `From ${parsed.origin}`;
  } catch {
    return url ? `From ${url}` : "";
  }
}

function startOfLocalDayMs(timestampMs: number): number {
  const date = new Date(timestampMs);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

export function formatDateHeading(timestampMs: number, nowMs: number = Date.now()): string {
  const itemDay = startOfLocalDayMs(timestampMs || nowMs);
  const today = startOfLocalDayMs(nowMs);
  const yesterday = today - 24 * 60 * 60 * 1000;

  if (itemDay >= today) {
    return "Today";
  }
  if (itemDay >= yesterday) {
    return "Yesterday";
  }
  return new Date(itemDay).toLocaleDateString("en-US", {
    month: "long",
    day: "numeric",
    year: "numeric",
  });
}

export function groupDownloadsByDate(
  items: DownloadRecord[],
  nowMs: number = Date.now()
): DateGroupedDownloads[] {
  const groups: DateGroupedDownloads[] = [];
  const byLabel = new Map<string, DateGroupedDownloads>();

  for (const item of items) {
    const stamp = item.completedAtMs ?? item.startedAtMs ?? nowMs;
    const label = formatDateHeading(stamp, nowMs);
    let group = byLabel.get(label);
    if (!group) {
      group = { label, items: [] };
      byLabel.set(label, group);
      groups.push(group);
    }
    group.items.push(item);
  }
  return groups;
}

export function groupHistoryByDate<T extends { visitedAtMs: number }>(
  items: readonly T[],
  nowMs: number = Date.now(),
): Array<{ label: string; items: T[] }> {
  const groups: Array<{ label: string; items: T[] }> = [];
  const byLabel = new Map<string, { label: string; items: T[] }>();

  for (const item of items) {
    const label = formatDateHeading(item.visitedAtMs || nowMs, nowMs);
    let group = byLabel.get(label);
    if (!group) {
      group = { label, items: [] };
      byLabel.set(label, group);
      groups.push(group);
    }
    group.items.push(item);
  }
  return groups;
}

export function formatClockTime(timestampMs: number): string {
  return new Date(timestampMs).toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });
}

export function formatFindMatchLabel(
  activeMatch: number,
  matchCount: number,
  query: string,
  failed: boolean,
): string {
  if (!query) return "";
  if (failed || matchCount === 0) return "0 / 0";
  const clampedActive = Math.max(1, Math.min(activeMatch || 1, matchCount));
  const suffix = matchCount >= 1000 ? "+" : "";
  return `${clampedActive} / ${matchCount}${suffix}`;
}

export function isLocalDevUrl(rawUrl: string): boolean {
  try {
    const parsed = new URL(rawUrl);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return false;
    const host = parsed.hostname.toLowerCase();
    return (
      host === "localhost" ||
      host.endsWith(".localhost") ||
      host.endsWith(".local") ||
      host === "127.0.0.1" ||
      host === "::1" ||
      host === "[::1]" ||
      host === "0.0.0.0"
    );
  } catch {
    return false;
  }
}

export function computeTabDropIndex(
  pointerX: number,
  slots: TabSlotRect[],
  draggedId: number
): number {
  if (slots.length <= 1) return 0;
  const others = slots.filter((slot) => slot.id !== draggedId);
  let target = 0;
  for (const slot of others) {
    const midpoint = slot.left + slot.width / 2;
    if (pointerX > midpoint) {
      target += 1;
    }
  }
  return Math.max(0, Math.min(slots.length - 1, target));
}

/**
 * Computes the live reorder target index using a 50% overlap auto-snap threshold:
 * - Dragging toward later tabs snaps as soon as the dragged tab's trailing edge
 *   crosses the 50% midpoint of the neighbor to its right (or below in vertical mode).
 * - Dragging toward earlier tabs snaps as soon as the dragged tab's leading edge
 *   crosses the 50% midpoint of the neighbor to its left (or above in vertical mode).
 */
export function computeTabReorderIndex(
  draggedStart: number,
  draggedEnd: number,
  startIndex: number,
  slots: TabSlotRect[],
  draggedId: number,
): number {
  if (slots.length <= 1) return 0;
  let target = startIndex;
  for (let i = 0; i < slots.length; i += 1) {
    const slot = slots[i];
    if (slot.id === draggedId) continue;
    const midpoint = slot.left + slot.width * 0.5;
    if (i > startIndex && draggedEnd >= midpoint) {
      target = Math.max(target, i);
    } else if (i < startIndex && draggedStart <= midpoint) {
      target = Math.min(target, i);
    }
  }
  return Math.max(0, Math.min(slots.length - 1, target));
}

export function computeDetachSide(pointerX: number, viewportWidth: number): DetachSide {
  return pointerX < viewportWidth / 2 ? "left" : "right";
}

export type WorkspaceIconKind =
  | "code"
  | "academics"
  | "design"
  | "reading"
  | "work"
  | "media"
  | "gaming"
  | "finance"
  | "social"
  | "workspace";

export function inferWorkspaceIcon(name: string): WorkspaceIconKind {
  const lower = name.trim().toLowerCase();
  if (!lower) return "workspace";
  const hasAny = (keywords: string[]) => keywords.some((kw) => lower.includes(kw));

  if (
    hasAny([
      "dev",
      "code",
      "coding",
      "prog",
      "git",
      "rust",
      "web",
      "eng",
      "hack",
      "tech",
      "api",
      "build",
      "debug",
      "front",
      "back",
      "full",
      "script",
      "soft",
      "linux",
      "terminal",
    ])
  ) {
    return "code";
  }
  if (
    hasAny([
      "academ",
      "school",
      "study",
      "class",
      "uni",
      "college",
      "course",
      "homework",
      "exam",
      "lecture",
      "math",
      "science",
      "thesis",
      "learn",
      "edu",
      "student",
      "term",
    ])
  ) {
    return "academics";
  }
  if (
    hasAny([
      "design",
      "art",
      "figma",
      "canva",
      "ui",
      "ux",
      "draw",
      "photo",
      "creative",
      "studio",
      "sketch",
      "graphic",
    ])
  ) {
    return "design";
  }
  if (
    hasAny([
      "read",
      "book",
      "article",
      "news",
      "blog",
      "doc",
      "research",
      "wiki",
      "paper",
      "note",
      "library",
    ])
  ) {
    return "reading";
  }
  if (
    hasAny([
      "work",
      "office",
      "job",
      "client",
      "meeting",
      "corp",
      "team",
      "career",
      "freelance",
      "project",
      "biz",
      "business",
      "task",
      "ops",
    ])
  ) {
    return "work";
  }
  if (
    hasAny([
      "music",
      "media",
      "watch",
      "stream",
      "youtube",
      "anime",
      "movie",
      "video",
      "chill",
      "podcast",
      "audio",
    ])
  ) {
    return "media";
  }
  if (hasAny(["game", "gaming", "steam", "esport", "play"])) {
    return "gaming";
  }
  if (
    hasAny([
      "finance",
      "bank",
      "money",
      "budget",
      "shop",
      "store",
      "buy",
      "crypto",
      "invest",
      "bill",
    ])
  ) {
    return "finance";
  }
  if (
    hasAny([
      "social",
      "chat",
      "mail",
      "inbox",
      "community",
      "friend",
      "personal",
      "home",
      "life",
    ])
  ) {
    return "social";
  }

  return "workspace";
}

export function computeVerticalTabDropIndex(
  pointerY: number,
  slots: VerticalTabSlotRect[],
  draggedId: number
): number {
  if (slots.length <= 1) return 0;
  const others = slots.filter((slot) => slot.id !== draggedId);
  let target = 0;
  for (const slot of others) {
    const midpoint = slot.top + slot.height / 2;
    if (pointerY > midpoint) {
      target += 1;
    }
  }
  return Math.max(0, Math.min(slots.length - 1, target));
}
