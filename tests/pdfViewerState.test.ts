import assert from "node:assert/strict";
import { test } from "node:test";
import {
  clampPdfZoom,
  computeAnchoredScrollPosition,
  computePdfPageRenderOrder,
  computePdfRenderDpi,
  computePdfVisibleWindowOrder,
  computePinchZoomPercent,
  computeTargetScrollTopForPage,
  computeVisiblePdfPage,
  computeWheelZoomPercent,
  computeZoomAnchorFromFrames,
  DEFAULT_PDF_ZOOM,
  formatPdfFileUrl,
  MAX_PDF_ZOOM,
  MIN_PDF_ZOOM,
  PdfRenderCache,
  PdfSessionStore,
  stepPdfZoom,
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

test("supports continuous pinch and wheel zoom while stepping cleanly between presets", () => {
  assert.equal(clampPdfZoom(137.4), 137.4);
  assert.equal(clampPdfZoom(10), MIN_PDF_ZOOM);
  assert.equal(clampPdfZoom(900), MAX_PDF_ZOOM);
  assert.equal(clampPdfZoom(Number.NaN), DEFAULT_PDF_ZOOM);

  // Pinch scaling clamps within [MIN_PDF_ZOOM, MAX_PDF_ZOOM].
  assert.equal(computePinchZoomPercent(100, 1.42), 142);
  assert.equal(computePinchZoomPercent(142, 0.5), 71);
  assert.equal(computePinchZoomPercent(250, 2), MAX_PDF_ZOOM);
  assert.equal(computePinchZoomPercent(75, 0.2), MIN_PDF_ZOOM);
  assert.equal(computePinchZoomPercent(120, 0), 120);

  // Wheel zoom zooms in on negative deltaY and out on positive deltaY.
  const zoomedIn = computeWheelZoomPercent(100, -50);
  const zoomedOut = computeWheelZoomPercent(100, 50);
  assert.ok(zoomedIn > 105 && zoomedIn < 120);
  assert.ok(zoomedOut < 95 && zoomedOut > 80);

  // Stepping from an arbitrary pinch zoom snaps to the next preset step in that direction.
  assert.equal(stepPdfZoom(137, "in"), 150);
  assert.equal(stepPdfZoom(137, "out"), 125);
  assert.equal(stepPdfZoom(137, "reset"), DEFAULT_PDF_ZOOM);
  assert.equal(stepPdfZoom(MAX_PDF_ZOOM, "in"), MAX_PDF_ZOOM);
  assert.equal(stepPdfZoom(MIN_PDF_ZOOM, "out"), MIN_PDF_ZOOM);

  // Continuous pinch zoom is preserved in PdfSessionStore across tab switches.
  const store = new PdfSessionStore();
  store.save(
    5,
    {
      path: "/docs/zoomed.pdf",
      page: 6,
      scrollTop: 5200,
      scrollLeft: 180,
      pageOffsetRatio: 0.3,
      zoomPercent: 142.5,
      viewportWidth: 1200,
    },
    12,
  );
  const restored = store.getOrCreate(5, "/docs/zoomed.pdf", 12);
  assert.equal(restored.page, 6);
  assert.equal(restored.zoomPercent, 142.5);
});

test("keeps the current page anchored without resetting to page 1 when zooming in or out", () => {
  // Simulate 10 pages at 100% zoom (each 1000px tall, 800px wide, 18px gap, 24px top padding).
  // Viewport is 900px tall x 1200px wide, scrolled to page 6 mid-page.
  const gap = 18;
  const paddingTop = 24;
  const pageH100 = 1000;
  const pageW100 = 800;
  const viewportHeight = 900;
  const viewportWidth = 1200;

  const pageTopAt = (page: number, h: number) => paddingTop + (page - 1) * (h + gap);
  const initialScrollTop = pageTopAt(6, pageH100) + 200;

  const framesBefore = Array.from({ length: 10 }, (_, idx) => {
    const page = idx + 1;
    const top = pageTopAt(page, pageH100) - initialScrollTop;
    return {
      page,
      top,
      bottom: top + pageH100,
      left: (viewportWidth - pageW100) / 2,
      right: (viewportWidth + pageW100) / 2,
    };
  });

  // Capture anchor at default reading line (toolbar + / - zoom).
  const anchor = computeZoomAnchorFromFrames(
    framesBefore,
    0,
    0,
    viewportHeight,
    viewportWidth,
  );
  assert.ok(anchor);
  assert.equal(anchor.page, 6);

  // Zoom in to 175% and verify anchored scrollTop keeps page 6 visible (never resets to page 1).
  const pageH175 = 1750;
  const pageW175 = 1400;
  const target175 = computeAnchoredScrollPosition(
    pageTopAt(anchor.page, pageH175),
    20,
    pageH175,
    pageW175,
    anchor,
  );
  const framesAfter175 = Array.from({ length: 10 }, (_, idx) => {
    const page = idx + 1;
    const top = pageTopAt(page, pageH175) - target175.scrollTop;
    return { page, top, bottom: top + pageH175 };
  });
  const visibleAfterZoomIn = computeVisiblePdfPage(framesAfter175, 0, viewportHeight);
  assert.equal(visibleAfterZoomIn?.page, 6);

  // Zoom out to 60% and verify page 6 stays visible.
  const pageH60 = 600;
  const pageW60 = 480;
  const target60 = computeAnchoredScrollPosition(
    pageTopAt(anchor.page, pageH60),
    (viewportWidth - pageW60) / 2,
    pageH60,
    pageW60,
    anchor,
  );
  const framesAfter60 = Array.from({ length: 10 }, (_, idx) => {
    const page = idx + 1;
    const top = pageTopAt(page, pageH60) - target60.scrollTop;
    return { page, top, bottom: top + pageH60 };
  });
  const visibleAfterZoomOut = computeVisiblePdfPage(framesAfter60, 0, viewportHeight);
  assert.equal(visibleAfterZoomOut?.page, 6);
});

test("prioritizes PDF rendering outward from the active page and scales render DPI cleanly", () => {
  assert.deepEqual(computePdfPageRenderOrder(6, 4), [4, 5, 3, 6, 2, 1]);
  assert.deepEqual(computePdfPageRenderOrder(5, 1), [1, 2, 3, 4, 5]);
  assert.deepEqual(computePdfPageRenderOrder(5, 99), [5, 4, 3, 2, 1]);
  assert.deepEqual(computePdfPageRenderOrder(0, 1), []);
  assert.deepEqual(computePdfVisibleWindowOrder(20, 10, 2), [10, 11, 9, 12, 8]);
  assert.deepEqual(computePdfVisibleWindowOrder(20, 1, 2), [1, 2, 3]);
  assert.deepEqual(computePdfVisibleWindowOrder(20, 20, 1), [20, 19]);

  const dpi100 = computePdfRenderDpi(100, 1);
  const dpi200 = computePdfRenderDpi(200, 1);
  const dpi300 = computePdfRenderDpi(300, 2);
  assert.ok(dpi100 >= 112 && dpi100 <= 150);
  assert.ok(dpi200 > dpi100);
  assert.equal(dpi300, 300);

  // Cache lookup without zoomPercent reuses the warm DOM container across zoom changes.
  const cache = new PdfRenderCache<string>(2);
  cache.set(
    {
      tabId: 7,
      path: "/doc.pdf",
      zoomPercent: 100,
      renderedPages: 5,
      targetPages: 5,
      complete: true,
      objectUrls: [],
      container: "dom-7",
    },
    () => {},
  );
  assert.equal(cache.get(7, "/doc.pdf")?.container, "dom-7");
  assert.equal(cache.get(7, "/doc.pdf", 150), undefined);
});

test("formats local PDF file paths as browser-style file:// URLs across platforms", () => {
  assert.equal(
    formatPdfFileUrl("/home/yhvhan/Downloads/SAD_REVIEWER_SUBA (2).pdf"),
    "file:///home/yhvhan/Downloads/SAD_REVIEWER_SUBA%20(2).pdf",
  );
  assert.equal(
    formatPdfFileUrl("/home/user/Docs/notes #1 (50%)?.pdf"),
    "file:///home/user/Docs/notes%20%231%20(50%25)%3F.pdf",
  );
  assert.equal(
    formatPdfFileUrl("C:\\Users\\user\\Downloads\\Course Slide 1.pdf"),
    "file:///C:/Users/user/Downloads/Course%20Slide%201.pdf",
  );
  assert.equal(
    formatPdfFileUrl("\\\\?\\C:\\Users\\user\\doc.pdf"),
    "file:///C:/Users/user/doc.pdf",
  );
  assert.equal(
    formatPdfFileUrl("\\\\fileserver\\docs\\report 1.pdf"),
    "file://fileserver/docs/report%201.pdf",
  );
  assert.equal(
    formatPdfFileUrl("file:///already/formatted.pdf"),
    "file:///already/formatted.pdf",
  );
});
