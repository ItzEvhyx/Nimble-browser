import assert from "node:assert/strict";
import { test } from "node:test";
import {
  computeTargetScrollTopForPage,
  computeVisiblePdfPage,
  DEFAULT_PDF_ZOOM,
  PdfRenderCache,
  PdfSessionStore,
} from "../src/pdfViewerState.ts";

test("preserves per-tab PDF page, scroll offset, and zoom across tab switches", () => {
  const store = new PdfSessionStore();

  // Initial load starts on page 1 at default zoom.
  const initial = store.getOrCreate(1, "/docs/paper.pdf", 20);
  assert.equal(initial.page, 1);
  assert.equal(initial.scrollTop, 0);
  assert.equal(initial.zoomPercent, DEFAULT_PDF_ZOOM);

  // User reads down to page 8 at 125% zoom.
  store.save(
    1,
    {
      path: "/docs/paper.pdf",
      page: 8,
      scrollTop: 7420,
      scrollLeft: 32,
      pageOffsetRatio: 0.42,
      zoomPercent: 125,
      viewportWidth: 1280,
    },
    20,
  );

  // Another PDF tab maintains its own independent state.
  store.save(
    2,
    {
      path: "/docs/slides.pdf",
      page: 3,
      scrollTop: 2100,
      scrollLeft: 0,
      pageOffsetRatio: 0.1,
      zoomPercent: 100,
      viewportWidth: 1280,
    },
    15,
  );

  // Switching back to tab 1 restores page 8 and exact scroll/zoom state.
  const backToTab1 = store.getOrCreate(1, "/docs/paper.pdf", 20);
  assert.equal(backToTab1.page, 8);
  assert.equal(backToTab1.scrollTop, 7420);
  assert.equal(backToTab1.scrollLeft, 32);
  assert.equal(backToTab1.pageOffsetRatio, 0.42);
  assert.equal(backToTab1.zoomPercent, 125);
});

test("falls back to saved path reading position after workspace switch creates a new tab id", () => {
  const store = new PdfSessionStore();
  store.save(
    10,
    {
      path: "/docs/book.pdf",
      page: 14,
      scrollTop: 12800,
      scrollLeft: 0,
      pageOffsetRatio: 0.25,
      zoomPercent: 150,
      viewportWidth: 1400,
    },
    30,
  );

  // Workspace switch closes old tab id 10, then later re-hydrates the same PDF under tab id 42.
  const pruned = store.pruneClosedTabs(new Set([99]));
  assert.deepEqual(pruned, [10]);
  assert.equal(store.getForTab(10), undefined);

  const restored = store.getOrCreate(42, "/docs/book.pdf", 30);
  assert.equal(restored.page, 14);
  assert.equal(restored.scrollTop, 12800);
  assert.equal(restored.pageOffsetRatio, 0.25);
  assert.equal(restored.zoomPercent, 150);
});

test("computes visible PDF page and ignores hidden zero-height viewports", () => {
  const frames = [
    { page: 1, top: -1200, bottom: -200 },
    { page: 2, top: -182, bottom: 818 },
    { page: 3, top: 836, bottom: 1836 },
  ];

  // Hidden viewport (height 0) must return null so it never resets saved page to 1.
  assert.equal(computeVisiblePdfPage(frames, 0, 0), null);
  assert.equal(computeVisiblePdfPage([], 0, 800), null);

  const visible = computeVisiblePdfPage(frames, 0, 800);
  assert.ok(visible);
  assert.equal(visible.page, 2);
  assert.ok(Math.abs(visible.pageOffsetRatio - 182 / 1000) < 0.001);
});

test("computes page-anchor scrollTop accurately for top-of-page and mid-page offsets", () => {
  assert.equal(computeTargetScrollTopForPage(2024, 1000, 0, 24), 2000);
  assert.equal(computeTargetScrollTopForPage(2024, 1000, 0.5, 24), 2524);
});

test("LRU render cache keeps background PDF tabs warm and evicts closed or oldest tabs", () => {
  const cache = new PdfRenderCache<string>(2);
  const evicted: number[] = [];
  const onEvict = (entry: { tabId: number }) => {
    evicted.push(entry.tabId);
  };

  cache.set(
    {
      tabId: 1,
      path: "/a.pdf",
      zoomPercent: 100,
      renderedPages: 5,
      targetPages: 5,
      complete: true,
      objectUrls: ["blob:1"],
      container: "dom-1",
    },
    onEvict,
  );
  cache.set(
    {
      tabId: 2,
      path: "/b.pdf",
      zoomPercent: 100,
      renderedPages: 3,
      targetPages: 3,
      complete: true,
      objectUrls: ["blob:2"],
      container: "dom-2",
    },
    onEvict,
  );

  // Touch tab 1 so tab 2 becomes LRU.
  assert.equal(cache.get(1, "/a.pdf", 100)?.container, "dom-1");

  // Adding tab 3 evicts tab 2, keeping tab 1 warm.
  cache.set(
    {
      tabId: 3,
      path: "/c.pdf",
      zoomPercent: 100,
      renderedPages: 2,
      targetPages: 4,
      complete: false,
      objectUrls: ["blob:3"],
      container: "dom-3",
    },
    onEvict,
  );
  assert.deepEqual(evicted, [2]);
  assert.equal(cache.get(1, "/a.pdf", 100)?.container, "dom-1");
  assert.equal(cache.get(2, "/b.pdf", 100), undefined);

  // Pruning closed tabs evicts tab 3 when only tab 1 remains open.
  cache.pruneClosedTabs(new Set([1]), onEvict);
  assert.deepEqual(evicted, [2, 3]);
  assert.equal(cache.size(), 1);
});
