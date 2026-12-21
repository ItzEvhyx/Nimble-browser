/// <reference types="vite/client" />
import { getDocument, GlobalWorkerOptions, Util } from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";
import { indexPage, type IndexedPage, type TextRun } from "./pdfFind";
import { MAX_PDF_RENDER_PAGES } from "./pdfViewerState";

GlobalWorkerOptions.workerSrc = workerUrl;

export function openPdf(bytes: ArrayBuffer | Uint8Array | number[]) {
  const data = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  const task = getDocument({ data, useWorkerFetch: false, useWasm: false, disableFontFace: true });
  const ready = task.promise;
  return {
    destroy: () => task.destroy(),
    async index(): Promise<IndexedPage[]> {
      const doc = await ready;
      const pages: IndexedPage[] = [];
      let total = 0;
      for (let n = 1; n <= Math.min(doc.numPages, MAX_PDF_RENDER_PAGES); n++) {
        const page = await doc.getPage(n);
        const viewport = page.getViewport({ scale: 1 });
        const { items, styles } = await page.getTextContent();
        const runs: TextRun[] = [];
        for (const item of items) {
          if (!("str" in item)) continue;
          total += item.str.length + 16;
          if (total > 12_000_000) throw new Error("PDF text exceeds the search limit");
          const tx = Util.transform(viewport.transform, item.transform);
          const height = Math.hypot(tx[2], tx[3]);
          const ascent = styles[item.fontName]?.ascent ?? 0.8;
          runs.push({
            text: item.str, eol: item.hasEOL,
            x: tx[4] / viewport.width,
            y: (tx[5] - ascent * height) / viewport.height,
            width: item.width / viewport.width,
            height: height / viewport.height,
          });
        }
        pages.push(indexPage(runs));
        page.cleanup();
      }
      return pages;
    },
    // macOS installations without Poppler can still display search results.
    async render(n: number, dpi: number) {
      const doc = await ready;
      const page = await doc.getPage(n);
      const viewport = page.getViewport({ scale: dpi / 72 });
      if (viewport.width * viewport.height > 24_000_000) throw new Error("PDF page too large");
      const canvas = document.createElement("canvas");
      canvas.width = Math.ceil(viewport.width);
      canvas.height = Math.ceil(viewport.height);
      await page.render({ canvas, viewport }).promise;
      const blob = await new Promise<Blob>((resolve, reject) => canvas.toBlob(
        (value) => value ? resolve(value) : reject(new Error("PDF rendering failed")), "image/png",
      ));
      canvas.width = 0;
      page.cleanup();
      return { bytes: await blob.arrayBuffer(), count: doc.numPages };
    },
  };
}
