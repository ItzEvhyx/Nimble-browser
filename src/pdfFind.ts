export interface TextRun {
  text: string;
  x: number;
  y: number;
  width: number;
  height: number;
  eol: boolean;
}

export interface IndexedPage {
  text: string;
  runs: (TextRun & { start: number; end: number })[];
}

export interface PdfHit {
  page: number;
  boxes: { x: number; y: number; width: number; height: number }[];
}

function normalize(value: string): string {
  return value.normalize("NFKC").replace(/\s+/gu, " ").toLowerCase();
}

// PDF text runs can end midway through a word. Preserve explicit spaces and
// line endings, and allow a literal phrase to span multiple runs on a page.
export function indexPage(items: TextRun[]): IndexedPage {
  const page: IndexedPage = { text: "", runs: [] };
  let endsWithSpace = false;
  for (const item of items) {
    let text = normalize(item.text);
    if (endsWithSpace) text = text.trimStart();
    const start = page.text.length;
    page.text += text;
    if (text.trim()) page.runs.push({ ...item, text, start, end: page.text.length });
    if (text) endsWithSpace = text.endsWith(" ");
    if (item.eol && !endsWithSpace) {
      page.text += " ";
      endsWithSpace = true;
    }
  }
  return page;
}

export function findPdfHits(pages: IndexedPage[], query: string): PdfHit[] {
  const needle = normalize(query).trim();
  const hits: PdfHit[] = [];
  if (!needle) return hits;
  for (const [index, page] of pages.entries()) {
    let run = 0;
    let start = page.text.indexOf(needle);
    while (start >= 0) {
      const end = start + needle.length;
      const boxes: PdfHit["boxes"] = [];
      while (run < page.runs.length && page.runs[run].end <= start) run++;
      for (let i = run; i < page.runs.length && page.runs[i].start < end; i++) {
        const r = page.runs[i];
        const from = Math.max(0, start - r.start) / r.text.length;
        const to = Math.min(r.text.length, end - r.start) / r.text.length;
        boxes.push({ x: r.x + from * r.width, y: r.y, width: (to - from) * r.width, height: r.height });
      }
      if (boxes.length) hits.push({ page: index + 1, boxes });
      if (hits.length >= 1000) return hits;
      start = page.text.indexOf(needle, end);
    }
  }
  return hits;
}
