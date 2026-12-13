import type { PDFDocumentProxy } from 'pdfjs-dist';

type Lib = typeof import('pdfjs-dist');

// PDF.js and its worker download only when the first PDF card nears the viewport.
let lib: Promise<Lib> | null = null;
export function loadPdfjs(): Promise<Lib> {
  lib ??= Promise.all([import('pdfjs-dist'), import('pdfjs-dist/build/pdf.worker.min.mjs?url')]).then(([m, worker]) => {
    m.GlobalWorkerOptions.workerSrc = worker.default;
    return m;
  }, (err) => {
    lib = null;
    throw err;
  });
  return lib;
}

// One text item of a page: its range in the page string and its place in PDF space.
type Item = { start: number; end: number; str: string; tx: number[]; w: number };
export type PageText = { str: string; low: string; items: Item[] };
export type Match = { p: number; s: number; e: number };
export type Rect = { left: number; top: number; width: number; height: number };

type Entry = { doc: Promise<PDFDocumentProxy>; destroy: Promise<() => void>; refs: number; text: Map<number, Promise<PageText>>; textChars: number };
const docs = new Map<string, Entry>();
// Closed documents kept for a quick reopen (card to full screen and back); older ones are destroyed.
const IDLE_MAX = 2;
export const PAGES_MAX = 2000;
// Search stops indexing past this much page text, so a huge document cannot fill memory.
const TEXT_MAX = 4 << 20;
export const MATCHES_MAX = 1000;

export type PdfHandle = { doc: Promise<PDFDocumentProxy>; release: () => void; text: (doc: PDFDocumentProxy, p: number) => Promise<PageText | null> };

export function openPdf(src: string): PdfHandle {
  let e = docs.get(src);
  if (!e) {
    const task = loadPdfjs().then((m) => m.getDocument({ url: src }));
    const doc = task.then((t) => t.promise);
    e = { doc, destroy: task.then((t) => () => void t.destroy(), () => () => {}), refs: 0, text: new Map(), textChars: 0 };
    docs.set(src, e);
    // A failed open is forgotten, so the next mount tries again; its worker is destroyed, not leaked.
    const failed = e;
    doc.catch(() => {
      if (docs.get(src) === failed) docs.delete(src);
      void failed.destroy.then((destroy) => destroy());
    });
  } else {
    docs.delete(src);
    docs.set(src, e);
  }
  const entry = e;
  entry.refs++;
  let released = false;
  return {
    doc: entry.doc,
    release: () => {
      if (released) return;
      released = true;
      entry.refs--;
      prune();
    },
    text: (doc, p) => pageText(entry, doc, p),
  };
}

function prune() {
  const idle = [...docs].filter(([, e]) => e.refs <= 0);
  for (const [src, e] of idle.slice(0, Math.max(0, idle.length - IDLE_MAX))) {
    docs.delete(src);
    void e.destroy.then((destroy) => destroy());
  }
}

function pageText(e: Entry, doc: PDFDocumentProxy, p: number): Promise<PageText | null> {
  const had = e.text.get(p);
  if (had) return had;
  if (e.textChars > TEXT_MAX) return Promise.resolve(null);
  const made = doc.getPage(p + 1).then((page) => page.getTextContent()).then((tc) => {
    let str = '';
    const items: Item[] = [];
    for (const it of tc.items) {
      if (!('str' in it)) continue;
      const start = str.length;
      str += it.str;
      items.push({ start, end: str.length, str: it.str, tx: it.transform, w: it.width });
      if (it.hasEOL) str += ' ';
    }
    e.textChars += str.length;
    return { str, low: str.toLowerCase(), items };
  });
  e.text.set(p, made);
  made.catch(() => e.text.delete(p));
  return made;
}

export function findIn(pt: PageText, p: number, q: string, out: Match[]) {
  for (let at = pt.low.indexOf(q); at >= 0 && out.length < MATCHES_MAX; at = pt.low.indexOf(q, at + q.length)) {
    out.push({ p, s: at, e: at + q.length });
  }
}

let measureCtx: CanvasRenderingContext2D | null = null;
const measure = (s: string) => {
  measureCtx ??= document.createElement('canvas').getContext('2d');
  if (!measureCtx) return s.length;
  measureCtx.font = '10px sans-serif';
  return measureCtx.measureText(s).width;
};

// Boxes, in CSS px of the page at this viewport, for the part of each text item a match covers.
// The split inside an item is estimated with a generic font, close enough for a highlight.
export function matchRects(m: Lib, vt: number[], scale: number, pt: PageText, s: number, e: number): Rect[] {
  const out: Rect[] = [];
  for (const it of pt.items) {
    if (it.end <= s || it.start >= e || !it.str) continue;
    const a = Math.max(s, it.start) - it.start;
    const b = Math.min(e, it.end) - it.start;
    const whole = measure(it.str) || 1;
    const fa = measure(it.str.slice(0, a)) / whole;
    const fb = measure(it.str.slice(0, b)) / whole;
    const t = m.Util.transform(vt, it.tx);
    const h = Math.hypot(t[2], t[3]);
    const w = it.w * scale;
    out.push({ left: t[4] + w * fa, top: t[5] - h, width: Math.max(2, w * (fb - fa)), height: h * 1.2 });
  }
  return out;
}

export const bytesLabel = (n: number) => (n < 1 << 20 ? `${Math.max(1, Math.round(n / 1024))} kB` : `${(n / (1 << 20)).toFixed(1)} MB`);
