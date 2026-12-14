import assert from "node:assert/strict";
import test from "node:test";

import {
  classifyDownloadFileKind,
  computeDetachSide,
  computeTabDropIndex,
  computeTabReorderIndex,
  computeVerticalTabDropIndex,
  describeDownloadStatus,
  extractOriginLabel,
  formatBytes,
  formatDateHeading,
  formatEta,
  formatFindMatchLabel,
  formatRelativeTime,
  formatSpeed,
  groupDownloadsByDate,
  groupHistoryByDate,
  inferWorkspaceIcon,
  isLocalDevUrl,
  resolveEscapeDismiss,
  resolveOutsideClickDismiss,
  resolveOverlayToggle,
} from "../src/overlayCoordinator.ts";
import type { DownloadRecord } from "../src/types.ts";

test("overlay toggle replaces active popup when clicking a different trigger and closes on repeat", () => {
  let active = resolveOverlayToggle(null, "downloads");
  assert.equal(active, "downloads");

  active = resolveOverlayToggle(active, "extensions");
  assert.equal(active, "extensions");

  active = resolveOverlayToggle(active, "menu");
  assert.equal(active, "menu");

  active = resolveOverlayToggle(active, "sidebar");
  assert.equal(active, "sidebar");

  active = resolveOverlayToggle(active, "sidebar");
  assert.equal(active, null);
});

test("escape dismissal returns focus to the triggering control or content when none open", () => {
  assert.deepEqual(resolveEscapeDismiss("site-info"), {
    nextOverlay: null,
    focusTarget: "site-info-btn",
  });
  assert.deepEqual(resolveEscapeDismiss("shields"), {
    nextOverlay: null,
    focusTarget: "shields-btn",
  });
  assert.deepEqual(resolveEscapeDismiss("downloads"), {
    nextOverlay: null,
    focusTarget: "downloads-btn",
  });
  assert.deepEqual(resolveEscapeDismiss("extensions"), {
    nextOverlay: null,
    focusTarget: "extensions-btn",
  });
  assert.deepEqual(resolveEscapeDismiss("menu"), {
    nextOverlay: null,
    focusTarget: "menu-btn",
  });
  assert.deepEqual(resolveEscapeDismiss("sidebar"), {
    nextOverlay: null,
    focusTarget: "sidebar-toggle",
  });
  assert.deepEqual(resolveEscapeDismiss(null), {
    nextOverlay: null,
    focusTarget: "content",
  });
});

test("outside click dismisses toolbar popups without stealing focus and preserves sidebar", () => {
  assert.deepEqual(resolveOutsideClickDismiss("site-info"), {
    nextOverlay: null,
    focusTarget: null,
  });
  assert.deepEqual(resolveOutsideClickDismiss("downloads"), {
    nextOverlay: null,
    focusTarget: null,
  });
  assert.deepEqual(resolveOutsideClickDismiss("extensions"), {
    nextOverlay: null,
    focusTarget: null,
  });
  assert.deepEqual(resolveOutsideClickDismiss("menu"), {
    nextOverlay: null,
    focusTarget: null,
  });
  assert.deepEqual(resolveOutsideClickDismiss("sidebar"), {
    nextOverlay: "sidebar",
    focusTarget: null,
  });
});

test("formats download sizes, speed, ETA, relative times, and status labels across all states", () => {
  assert.equal(formatBytes(0), "0 B");
  assert.equal(formatBytes(512), "512 B");
  assert.equal(formatBytes(2048), "2.0 KB");
  assert.equal(formatBytes(197 * 1024), "197 KB");
  assert.equal(formatBytes(5 * 1024 * 1024), "5.0 MB");

  assert.equal(formatSpeed(0), "Calculating…");
  assert.equal(formatSpeed(256 * 1024), "256 KB/s");
  assert.equal(formatSpeed(2.5 * 1024 * 1024), "2.5 MB/s");

  assert.equal(formatEta(null), "Calculating…");
  assert.equal(formatEta(14), "14s remaining");
  assert.equal(formatEta(135), "2m 15s remaining");
  assert.equal(formatEta(3660), "1h 1m remaining");

  const now = new Date(2026, 11, 6, 15, 0, 0).getTime();
  assert.equal(formatRelativeTime(now - 30_000, now), "Done");
  assert.equal(formatRelativeTime(now - 14 * 3600 * 1000, now), "14 hours ago");
  assert.equal(formatRelativeTime(now - 2 * 86400 * 1000, now), "2 days ago");

  const base: DownloadRecord = {
    id: 1,
    filename: "sample.bin",
    url: "http://127.0.0.1/sample.bin",
    destination: "/home/user/Downloads/sample.bin",
    receivedBytes: 512 * 1024,
    totalBytes: 1024 * 1024,
    progress: 0.5,
    status: "in-progress",
    error: null,
    startedAtMs: now - 5_000,
    completedAtMs: null,
    speedBytesPerSec: 128 * 1024,
    etaSeconds: 4,
    fileExists: true,
  };

  assert.equal(describeDownloadStatus(base, now), "50% · 512 KB / 1.0 MB");
  assert.equal(
    describeDownloadStatus(
      { ...base, status: "completed", receivedBytes: 1024 * 1024, completedAtMs: now - 10_000 },
      now,
    ),
    "1.0 MB · Done",
  );
  assert.equal(
    describeDownloadStatus(
      {
        ...base,
        status: "completed",
        receivedBytes: 197 * 1024,
        totalBytes: 197 * 1024,
        completedAtMs: now - 14 * 3600 * 1000,
      },
      now,
    ),
    "197 KB · 14 hours ago",
  );
  assert.equal(
    describeDownloadStatus({ ...base, status: "completed", fileExists: false }, now),
    "Deleted",
  );
  assert.equal(describeDownloadStatus({ ...base, status: "cancelled" }, now), "Cancelled");
  assert.equal(
    describeDownloadStatus({ ...base, status: "failed", error: "Disk full" }, now),
    "Failed · Disk full",
  );
});

test("classifies file icons, extracts origins, and groups download history by date", () => {
  assert.equal(classifyDownloadFileKind("Browser UI Components.pdf"), "pdf");
  assert.equal(classifyDownloadFileKind("cover_post_img.JPG"), "image");
  assert.equal(classifyDownloadFileKind("release.tar.gz"), "archive");
  assert.equal(classifyDownloadFileKind("README"), "file");

  assert.equal(
    extractOriginLabel("https://www.canva.com/downloads/file.pdf"),
    "From https://www.canva.com",
  );

  const now = new Date(2026, 11, 6, 15, 0, 0).getTime();
  const todayStamp = new Date(2026, 11, 6, 10, 0, 0).getTime();
  const yesterdayStamp = new Date(2026, 11, 5, 18, 0, 0).getTime();
  const olderStamp = new Date(2026, 11, 4, 12, 0, 0).getTime();

  assert.equal(formatDateHeading(todayStamp, now), "Today");
  assert.equal(formatDateHeading(yesterdayStamp, now), "Yesterday");
  assert.equal(formatDateHeading(olderStamp, now), "December 4, 2026");

  const mk = (id: number, ts: number): DownloadRecord => ({
    id,
    filename: `file-${id}.pdf`,
    url: `https://example.com/${id}.pdf`,
    destination: `/tmp/${id}.pdf`,
    receivedBytes: 100,
    totalBytes: 100,
    progress: 1,
    status: "completed",
    error: null,
    startedAtMs: ts,
    completedAtMs: ts,
    speedBytesPerSec: 0,
    etaSeconds: 0,
    fileExists: true,
  });

  const groups = groupDownloadsByDate([mk(1, todayStamp), mk(2, yesterdayStamp), mk(3, olderStamp)], now);
  assert.deepEqual(
    groups.map((g) => [g.label, g.items.map((i) => i.id)]),
    [
      ["Today", [1]],
      ["Yesterday", [2]],
      ["December 4, 2026", [3]],
    ],
  );
});

test("computes tab drag reorder drop indices and tear-out side", () => {
  const slots = [
    { id: 1, left: 0, width: 180 },
    { id: 2, left: 186, width: 180 },
    { id: 3, left: 372, width: 180 },
  ];

  // Dragging tab 1 past tab 2 midpoint (276) -> index 1; past tab 3 midpoint (462) -> index 2
  assert.equal(computeTabDropIndex(120, slots, 1), 0);
  assert.equal(computeTabDropIndex(300, slots, 1), 1);
  assert.equal(computeTabDropIndex(500, slots, 1), 2);

  // Dragging tab 3 left of tab 1 midpoint (90) -> index 0
  assert.equal(computeTabDropIndex(40, slots, 3), 0);
  assert.equal(computeTabDropIndex(200, slots, 3), 1);

  // 50%-overlap auto-snap reorder:
  // Tab 1 [0..180] slides right +96px -> trailing edge 276 crosses tab 2 midpoint (276) -> snaps to 1!
  assert.equal(computeTabReorderIndex(0, 180, 0, slots, 1), 0);
  assert.equal(computeTabReorderIndex(90, 270, 0, slots, 1), 0);
  assert.equal(computeTabReorderIndex(96, 276, 0, slots, 1), 1);
  // Sliding further right to +282px -> trailing edge 462 crosses tab 3 midpoint (462) -> snaps to 2!
  assert.equal(computeTabReorderIndex(282, 462, 0, slots, 1), 2);
  // Tab 2 [186..366] slides left -96px -> leading edge 90 crosses tab 1 midpoint (90) -> snaps to 0!
  assert.equal(computeTabReorderIndex(100, 280, 1, slots, 2), 1);
  assert.equal(computeTabReorderIndex(90, 270, 1, slots, 2), 0);

  assert.equal(computeDetachSide(120, 1280), "left");
  assert.equal(computeDetachSide(639, 1280), "left");
  assert.equal(computeDetachSide(640, 1280), "right");
  assert.equal(computeDetachSide(1180, 1280), "right");
});

test("computes vertical sidebar tab drag drop indices", () => {
  const slots = [
    { id: 10, top: 100, height: 34 },
    { id: 20, top: 138, height: 34 },
    { id: 30, top: 176, height: 34 },
  ];

  assert.equal(computeVerticalTabDropIndex(110, slots, 10), 0);
  assert.equal(computeVerticalTabDropIndex(160, slots, 10), 1);
  assert.equal(computeVerticalTabDropIndex(210, slots, 10), 2);
  assert.equal(computeVerticalTabDropIndex(95, slots, 30), 0);
  assert.equal(computeVerticalTabDropIndex(140, slots, 30), 1);
});

test("infers semantic workspace icons live from workspace names", () => {
  assert.equal(inferWorkspaceIcon("Dev work"), "code");
  assert.equal(inferWorkspaceIcon("Academics"), "academics");
  assert.equal(inferWorkspaceIcon("Work"), "work");
  assert.equal(inferWorkspaceIcon("Reading"), "reading");
  assert.equal(inferWorkspaceIcon("Design"), "design");
  assert.equal(inferWorkspaceIcon("Personal"), "social");
  assert.equal(inferWorkspaceIcon(""), "workspace");
});

test("groups browsing history entries by Today, Yesterday, and older dates", () => {
  const now = new Date(2026, 11, 6, 16, 0, 0).getTime();
  const groups = groupHistoryByDate(
    [
      { id: 1, visitedAtMs: now - 5 * 60 * 1000 },
      { id: 2, visitedAtMs: now - 26 * 60 * 60 * 1000 },
      { id: 3, visitedAtMs: now - 5 * 24 * 60 * 60 * 1000 },
    ],
    now,
  );
  assert.equal(groups.length, 3);
  assert.equal(groups[0].label, "Today");
  assert.equal(groups[1].label, "Yesterday");
  assert.equal(groups[2].items[0].id, 3);
});

test("formats find-in-page match counters and detects local development URLs", () => {
  assert.equal(formatFindMatchLabel(0, 0, "", false), "");
  assert.equal(formatFindMatchLabel(0, 0, "nimble", true), "0 / 0");
  assert.equal(formatFindMatchLabel(2, 7, "nimble", false), "2 / 7");
  assert.equal(formatFindMatchLabel(1, 1000, "a", false), "1 / 1000+");

  assert.equal(isLocalDevUrl("http://localhost:5173/"), true);
  assert.equal(isLocalDevUrl("https://127.0.0.1:8443/app"), true);
  assert.equal(isLocalDevUrl("http://[::1]:3000/"), true);
  assert.equal(isLocalDevUrl("https://myapp.local/"), true);
  assert.equal(isLocalDevUrl("https://example.com/"), false);
  assert.equal(isLocalDevUrl("nimble://settings"), false);
});
