import { invoke } from "@tauri-apps/api/core";
import { findPdfHits, type IndexedPage, type PdfHit } from "./pdfFind";
import type { FindInPageState } from "./types";

async function loadDocument(tab: number) {
  const { openPdf } = await import("./pdfDocument");
  return openPdf(await invoke<ArrayBuffer>("read_active_pdf", { tab }));
}

export function createPdfSearch(
  tab: number,
  report: (query: string, count: number) => void,
  reveal: (page: number, box: HTMLElement) => void,
) {
  let documentTask: ReturnType<typeof loadDocument> | undefined;
  const getDocument = () => documentTask ??= loadDocument(tab);
  let index: Promise<IndexedPage[]> | undefined;
  let rendering = false;

  function release() {
    void documentTask?.then(doc => doc.destroy()).catch(() => {});
    documentTask = undefined;
    index = undefined;
  }
  let query = "";
  let hits: PdfHit[] = [];
  let selected = 0;
  let status = "";
  let timer: number | undefined;
  let generation = 0;
  let frames: HTMLElement[] = [];

  function clear() {
    generation++;
    window.clearTimeout(timer);
    for (const frame of frames) frame.querySelectorAll(".pdf-hit").forEach(el => el.remove());
    frames = [];
    hits = [];
    selected = 0;
    status = "";
  }

  async function search(id: number) {
    try {
      const pages = await (index ??= getDocument().then(doc => doc.index()));
      if (id !== generation) return;
      hits = findPdfHits(pages, query);
      status = pages.some(page => page.text.trim()) ? "" : "No text";
    } catch {
      if (id !== generation) return;
      status = "Unavailable";
      index = undefined;
    }
    report(query, hits.length);
  }

  return {
    async renderPage(page: number, dpi: number) {
      rendering = true;
      return (await getDocument()).render(page, dpi);
    },
    sync(find: FindInPageState, slots: { frame: HTMLElement }[]): string {
      if (!find.visible && !rendering && documentTask) release();
      const next = find.visible ? find.query : "";
      if (query !== next) {
        clear();
        query = next;
        if (query) {
          status = "Searching…";
          const id = generation;
          timer = window.setTimeout(() => void search(id), 100);
        }
      }
      const current = hits[find.activeMatch - 1];
      if (!current || !slots.length || selected === find.activeMatch) return status;
      if (!frames.length) {
        for (const [i, hit] of hits.entries()) {
          const frame = slots[hit.page - 1]?.frame;
          if (!frame) continue;
          if (frames[frames.length - 1] !== frame) frames.push(frame);
          for (const box of hit.boxes) {
            const mark = document.createElement("span");
            mark.className = "pdf-hit";
            mark.dataset.match = String(i + 1);
            mark.style.left = box.x * 100 + "%";
            mark.style.top = box.y * 100 + "%";
            mark.style.width = box.width * 100 + "%";
            mark.style.height = box.height * 100 + "%";
            frame.append(mark);
          }
        }
      }
      for (const frame of frames) {
        frame.querySelectorAll(".pdf-hit.is-current").forEach(el => el.classList.remove("is-current"));
      }
      selected = find.activeMatch;
      const marks = slots[current.page - 1]?.frame.querySelectorAll<HTMLElement>(`.pdf-hit[data-match="${selected}"]`);
      marks?.forEach(el => el.classList.add("is-current"));
      if (marks?.length) reveal(current.page, marks[0]);
      return status;
    },
    destroy() {
      clear();
      release();
    },
  };
}
