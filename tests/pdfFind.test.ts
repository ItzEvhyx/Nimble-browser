import assert from "node:assert/strict";
import { test } from "node:test";
import { findPdfHits, indexPage } from "../src/pdfFind.ts";
import { computePdfVisibleWindowOrder, MAX_PDF_RENDER_PAGES } from "../src/pdfViewerState.ts";
import { getEffectiveShortcut, matchesBrowserShortcut } from "../src/shortcuts.ts";

const run = (text: string, eol = false) => ({ text, eol, x: 0.1, y: 0.1, width: 0.6, height: 0.02 });

test("Find uses the platform shortcut on Windows, Linux and macOS", () => {
  for (const os of ["windows", "linux", "macos"]) {
    const key = { key: "f", ctrlKey: os !== "macos", metaKey: os === "macos", shiftKey: false, altKey: false };
    assert.ok(matchesBrowserShortcut(key, getEffectiveShortcut(undefined, "find-in-page", os), os));
  }
});

test("literal phrase matches across runs, line endings and ligatures but never across pages", () => {
  const pages = [
    indexPage([run("Oﬃ"), run("ce", true), run("Claims (A+B).")]),
    indexPage([run("Next page")]),
  ];
  const hits = findPdfHits(pages, "office  claims (a+b).");
  assert.equal(hits.length, 1);
  assert.equal(hits[0].boxes.length, 3);
  assert.deepEqual(findPdfHits(pages, "(A+B). Next"), []);
  assert.deepEqual(findPdfHits(pages, ".*"), []);
  assert.deepEqual(findPdfHits(pages, "   "), []);
});

test("all 144 pages are searchable while the viewer renders only nearby pages", () => {
  const pages = Array.from({ length: 144 }, (_, i) => indexPage([
    run([0, 75, 143].includes(i) ? "New Business & Underwriting" : "Section overview"),
  ]));
  assert.ok(MAX_PDF_RENDER_PAGES >= pages.length);
  const hits = findPdfHits(pages, "underwriting");
  assert.deepEqual(hits.map(hit => hit.page), [1, 76, 144]);
  assert.deepEqual(computePdfVisibleWindowOrder(pages.length, hits[2].page), [144, 143, 142]);
});

test("separate hits on a line have distinct highlights and results are bounded", () => {
  const hits = findPdfHits([indexPage([run("abc ABC")])], "abc");
  assert.equal(hits.length, 2);
  assert.ok(hits[0].boxes[0].x < hits[1].boxes[0].x);
  assert.deepEqual(findPdfHits([indexPage([])], "abc"), []);
  assert.equal(findPdfHits([indexPage([run("a".repeat(10000))])], "a").length, 1000);
});
