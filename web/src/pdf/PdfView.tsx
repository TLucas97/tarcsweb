import { tr } from '../i18n.ts';
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import type { PDFDocumentProxy } from 'pdfjs-dist';
import { ExpandIcon, Pending } from '../bits.tsx';
import { watchNear } from '../near.ts';
import { tip } from '../Tip.ts';
import { bytesLabel, findIn, loadPdfjs, matchRects, MATCHES_MAX, openPdf, PAGES_MAX, type Match, type PageText, type PdfHandle, type Rect } from './engine.ts';

// CSS px per PDF point at 100 %, as in browsers' own PDF viewers.
const PT = 4 / 3;
const PAD = 18;
const GAP = 16;
const STEPS = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];
// Canvases kept alive at once, nearest to the current page first; the rest are freed.
const ALIVE_MAX = 6;
// Pages this far outside the view already render, so a scroll rarely shows a blank page.
const MARGIN = 600;
const PIXELS_MAX = 8 << 20;
// The thumbnail rail shows inline only when the card is this wide.
const RAIL_MIN = 720;
const THUMB_W = 70;
const SEARCH_MS = 250;

type Size = { w: number; h: number };
type Zoom = { mode: 'auto' } | { mode: 'fit' } | { mode: 'z'; z: number };
type Mark = { s: number; e: number; cur: boolean };

const OutIcon = () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M8 2h4v4M12 2 6.5 7.5M10 8.5V12H2V4h3.5" />
  </svg>
);
const Chevron = ({ up, left, right }: { up?: boolean; left?: boolean; right?: boolean }) => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d={left ? 'M9 3 5 7l4 4' : right ? 'M5 3l4 4-4 4' : up ? 'M3 9l4-4 4 4' : 'M3 5l4 4 4-4'} />
  </svg>
);
const zoomIcon = (d: string) => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={d} /></svg>
);
const ZoomOutIcon = () => zoomIcon('M3 7h8');
const ZoomInIcon = () => zoomIcon('M3 7h8M7 3v8');
const FitIcon = () => zoomIcon('M1.5 2.5v9M12.5 2.5v9M4 7h6M5.6 5.4 4 7l1.6 1.6M8.4 5.4 10 7 8.4 8.6');
const CloseIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" /></svg>
);

// Device pixels per CSS px for a canvas of this CSS size, capped so one page never passes PIXELS_MAX.
function dprFor(w: number, h: number) {
  const d = Math.min(globalThis.devicePixelRatio || 1, 2);
  return w * h * d * d > PIXELS_MAX ? Math.sqrt(PIXELS_MAX / (w * h)) : d;
}

// Renders page i into a fresh canvas and swaps it in when done, so a zoom never flashes a blank page.
function paint(doc: PDFDocumentProxy, i: number, cssScale: number, holder: HTMLElement, onSize?: (s: Size) => void) {
  let cancel = () => {};
  let live = true;
  // A real failure (not a cancel from zoom or scroll) says so instead of leaving a blank page.
  const fail = (err: unknown) => {
    if (live && (err as { name?: string } | null)?.name !== 'RenderingCancelledException') holder.textContent = tr('This page could not be drawn.');
  };
  void doc.getPage(i + 1).then((page) => {
    if (!live) return;
    const base = page.getViewport({ scale: 1 });
    onSize?.({ w: base.width, h: base.height });
    const css = page.getViewport({ scale: cssScale });
    const d = dprFor(css.width, css.height);
    const vp = page.getViewport({ scale: cssScale * d });
    const c = document.createElement('canvas');
    c.width = Math.floor(vp.width);
    c.height = Math.floor(vp.height);
    const task = page.render({ canvas: c, viewport: vp });
    cancel = () => task.cancel();
    task.promise.then(() => {
      if (!live) return;
      for (const old of holder.querySelectorAll('canvas')) old.width = 0;
      holder.replaceChildren(c);
    }, (err: unknown) => {
      c.width = 0;
      fail(err);
    });
  }, fail);
  return () => {
    live = false;
    cancel();
  };
}

function Page({ doc, i, size, z, alive, text, marks, onSize }: {
  doc: PDFDocumentProxy; i: number; size: Size; z: number; alive: boolean; text?: PageText; marks: string; onSize: (i: number, s: Size) => void;
}) {
  const holder = useRef<HTMLSpanElement>(null);
  const [rects, setRects] = useState<(Rect & { cur: boolean })[]>([]);

  useEffect(() => {
    const el = holder.current;
    if (!el) return;
    if (!alive) {
      for (const c of el.querySelectorAll('canvas')) c.width = 0;
      el.replaceChildren();
      return;
    }
    return paint(doc, i, z * PT, el, (s) => onSize(i, s));
  }, [doc, i, z, alive]);

  // Highlights are placed from the page's text geometry at the current zoom.
  useEffect(() => {
    if (!marks || !text || !alive) return setRects([]);
    let live = true;
    const list: Mark[] = JSON.parse(marks);
    void Promise.all([loadPdfjs(), doc.getPage(i + 1)]).then(([m, page]) => {
      if (!live) return;
      const vp = page.getViewport({ scale: z * PT });
      setRects(list.flatMap((k) => matchRects(m, vp.transform, z * PT, text, k.s, k.e).map((r) => ({ ...r, cur: k.cur }))));
    });
    return () => {
      live = false;
    };
  }, [doc, i, z, text, marks, alive]);

  return (
    <div className="pdf-page" data-p={i} style={{ width: size.w * z * PT, height: size.h * z * PT }}>
      <span className="pdf-canvas" ref={holder} />
      {rects.map((r, k) => (
        <i key={k} className={r.cur ? 'cur' : undefined} style={{ left: r.left, top: r.top, width: r.width, height: r.height }} />
      ))}
    </div>
  );
}

function Thumb({ doc, i, size, on }: { doc: PDFDocumentProxy; i: number; size: Size; on: boolean }) {
  const holder = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const el = holder.current;
    if (!el || !on) return;
    const stop = paint(doc, i, THUMB_W / size.w, el);
    return () => {
      stop();
      for (const c of el.querySelectorAll('canvas')) c.width = 0;
      el.replaceChildren();
    };
  }, [doc, i, on, size.w]);
  return <span className="pdf-th" ref={holder} style={{ height: (THUMB_W * size.h) / size.w }} />;
}

function Rail({ doc, sizes, cur, onGo }: { doc: PDFDocumentProxy; sizes: Size[]; cur: number; onGo: (i: number) => void }) {
  const rail = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState<ReadonlySet<number>>(() => new Set());

  useEffect(() => {
    const el = rail.current;
    if (!el) return;
    const io = new IntersectionObserver((entries) => {
      setSeen((prev) => {
        const next = new Set(prev);
        for (const e of entries) {
          const i = Number((e.target as HTMLElement).dataset.i);
          if (e.isIntersecting) next.add(i);
          else next.delete(i);
        }
        return next;
      });
    }, { root: el, rootMargin: '300px 0px' });
    for (const b of el.querySelectorAll('button')) io.observe(b);
    return () => io.disconnect();
  }, [sizes.length]);

  // The current page's thumbnail stays in view while the pages scroll.
  useEffect(() => {
    rail.current?.querySelector(`[data-i="${cur}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [cur]);

  return (
    <div className="pdf-rail" ref={rail} role="navigation" aria-label={tr('Page thumbnails')}>
      {sizes.map((s, i) => (
        <button type="button" key={i} data-i={i} aria-current={i === cur} {...tip(tr('Page {n}', { n: i + 1 }))} onClick={() => onGo(i)}>
          <Thumb doc={doc} i={i} size={s} on={seen.has(i)} />
          <span>{i + 1}</span>
        </button>
      ))}
    </div>
  );
}

// The PDF viewer: card body inline, or the whole overlay in full screen (rail always shown there).
export default function PdfView({ src, head, full = false, startPage = 0, onFull, onClose }: {
  src: string; head: ReactNode; full?: boolean; startPage?: number; onFull?: (page: number) => void; onClose?: () => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const handle = useRef<PdfHandle | null>(null);
  const frame = useRef(0);
  const prevScale = useRef(0);
  const started = useRef(false);
  const [near, setNear] = useState(full);
  const [doc, setDoc] = useState<PDFDocumentProxy | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [bytes, setBytes] = useState(0);
  const [sizes, setSizes] = useState<Size[]>([]);
  const [box, setBox] = useState({ w: 0, h: 0, card: 0 });
  const [top, setTop] = useState(0);
  const [zoom, setZoom] = useState<Zoom>({ mode: 'auto' });
  const [q, setQ] = useState('');
  const [matches, setMatches] = useState<Match[] | null>(null);
  const [texts, setTexts] = useState<ReadonlyMap<number, PageText>>(() => new Map());
  const [mi, setMi] = useState(0);

  useEffect(() => {
    const el = root.current;
    if (near || !el) return;
    return watchNear(el, () => setNear(true));
  }, [near]);

  useEffect(() => {
    if (!near) return;
    const h = openPdf(src);
    handle.current = h;
    let live = true;
    h.doc.then(async (d) => {
      const first = (await d.getPage(1)).getViewport({ scale: 1 });
      const info = await d.getDownloadInfo().catch(() => ({ length: 0 }));
      if (!live) return;
      const n = Math.min(d.numPages, PAGES_MAX);
      setSizes(Array.from({ length: n }, () => ({ w: first.width, h: first.height })));
      setBytes(info.length);
      setDoc(d);
    }).catch((e: unknown) => {
      if (!live) return;
      const name = (e as { name?: string } | null)?.name;
      setErr(name === 'PasswordException' ? tr('This PDF needs a password.') : tr('Could not open the PDF.'));
    });
    return () => {
      live = false;
      handle.current = null;
      h.release();
    };
  }, [near, src]);

  // Width decides the rail inline; the scroller's box drives fit width and which pages render.
  useEffect(() => {
    const el = root.current;
    const sc = scroller.current;
    if (!el || !sc) return;
    const ro = new ResizeObserver((entries) => {
      for (const e of entries) {
        const { width, height } = e.contentRect;
        if ((e.target as HTMLElement).classList.contains('pdf-scroll')) setBox((b) => ({ ...b, w: width, h: height }));
        else setBox((b) => ({ ...b, card: width }));
      }
    });
    ro.observe(el);
    ro.observe(sc);
    return () => ro.disconnect();
  }, [doc]);

  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  const n = sizes.length;
  const base = sizes[0];
  const fitZ = base && box.w ? Math.max(0.25, (box.w - PAD * 2) / (base.w * PT)) : 1;
  const z = zoom.mode === 'z' ? zoom.z : zoom.mode === 'fit' ? fitZ : Math.min(fitZ, 1);
  const tops: number[] = [];
  let y = PAD;
  for (const s of sizes) {
    tops.push(y);
    y += s.h * z * PT + GAP;
  }
  let cur = 0;
  while (cur + 1 < n && tops[cur + 1] <= top + box.h / 3) cur++;
  const alive = new Set(
    sizes.map((_, i) => i)
      .filter((i) => tops[i] + sizes[i].h * z * PT >= top - MARGIN && tops[i] <= top + box.h + MARGIN)
      .sort((a, b) => Math.abs(a - cur) - Math.abs(b - cur))
      .slice(0, ALIVE_MAX),
  );
  const rail = full || box.card >= RAIL_MIN;

  // A zoom keeps the same spot of the current page under the reader's eye.
  useLayoutEffect(() => {
    const sc = scroller.current;
    const was = prevScale.current;
    prevScale.current = z;
    if (!sc || !was || was === z) return;
    sc.scrollTop = PAD + (sc.scrollTop - PAD) * (z / was);
  }, [z]);

  // Full screen opens on the page the card showed.
  useLayoutEffect(() => {
    const sc = scroller.current;
    if (started.current || !sc || !n || !box.h || !startPage) return;
    started.current = true;
    sc.scrollTop = tops[Math.min(startPage, n - 1)] - PAD;
  });

  const onScroll = () => {
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => setTop(scroller.current?.scrollTop ?? 0));
  };
  const go = (i: number) => scroller.current?.scrollTo({ top: tops[i] - PAD, behavior: 'smooth' });
  const onSize = (i: number, s: Size) => setSizes((prev) => {
    const was = prev[i];
    if (!was || (Math.abs(was.w - s.w) < 0.5 && Math.abs(was.h - s.h) < 0.5)) return prev;
    const next = prev.slice();
    next[i] = s;
    return next;
  });

  const jump = async (m: Match | undefined) => {
    const sc = scroller.current;
    const text = m && texts.get(m.p);
    if (!m || !sc || !doc || !text) return;
    const [lib, page] = await Promise.all([loadPdfjs(), doc.getPage(m.p + 1)]);
    const vp = page.getViewport({ scale: z * PT });
    const r = matchRects(lib, vp.transform, z * PT, text, m.s, m.e)[0];
    sc.scrollTo({ top: tops[m.p] + (r?.top ?? 0) - sc.clientHeight / 3, left: r ? r.left - sc.clientWidth / 3 : 0 });
  };

  // Search runs over every page's text, after a short pause in typing; a newer query drops the old run.
  useEffect(() => {
    const needle = q.trim().toLowerCase();
    const h = handle.current;
    if (!needle || !doc || !h) {
      setMatches(null);
      return;
    }
    let live = true;
    const t = setTimeout(async () => {
      const out: Match[] = [];
      const found = new Map<number, PageText>();
      for (let p = 0; p < n && live && out.length < MATCHES_MAX; p++) {
        const pt = await h.text(doc, p).catch(() => null);
        if (!pt) break;
        found.set(p, pt);
        findIn(pt, p, needle, out);
      }
      if (!live) return;
      setTexts(found);
      setMatches(out);
      setMi(0);
    }, SEARCH_MS);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [q, doc, n]);

  // A new result list jumps to its first hit, once the texts it needs are in state.
  useEffect(() => {
    void jump(matches?.[0]);
    // Only when a search finishes.
  }, [matches]);

  const step = (d: number) => {
    if (!matches?.length) return;
    const next = (mi + d + matches.length) % matches.length;
    setMi(next);
    void jump(matches[next]);
  };
  const onFindKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    step(e.shiftKey ? -1 : 1);
  };
  const zoomBy = (d: number) => {
    const next = d > 0 ? STEPS.find((s) => s > z + 0.01) : STEPS.findLast((s) => s < z - 0.01);
    if (next) setZoom({ mode: 'z', z: next });
  };

  const marksOf = (p: number) => {
    if (!matches?.length) return '';
    const list: Mark[] = [];
    matches.forEach((m, k) => m.p === p && list.push({ s: m.s, e: m.e, cur: k === mi }));
    return list.length ? JSON.stringify(list) : '';
  };
  const hits = matches === null ? null
    : !matches.length ? tr('No matches')
    : `${mi + 1} / ${matches.length}${matches.length >= MATCHES_MAX ? '+' : ''}`;
  const outside = (
    <a className="vp-ic" href={src} target="_blank" rel="noreferrer" {...tip(tr('Open outside'))}><OutIcon /></a>
  );
  const meta = doc ? `${tr(n === 1 ? '{n} page' : '{n} pages', { n })}${bytes ? ` · ${bytesLabel(bytes)}` : ''}` : '';

  return (
    <div ref={root} className={`pdf${full ? ' full' : ''}${rail ? ' railed' : ''}`}>
      <div className="fh">
        {head}
        {meta && <span className="pdf-meta">{meta}</span>}
        <span className="fh-acts keep">
          {!err && outside}
          {full ? (
            <button type="button" className="vp-ic" {...tip(tr('Close'))} onClick={onClose} autoFocus><CloseIcon /></button>
          ) : (
            onFull && !err && (
              <button type="button" className="vp-ic" {...tip(tr('Full screen'))} onClick={() => onFull(cur)}><ExpandIcon out={false} /></button>
            )
          )}
        </span>
      </div>
      {err ? (
        <div className="pdf-err"><span>{err}</span><a href={src} target="_blank" rel="noreferrer">{tr('Open outside')}</a></div>
      ) : (
        <>
          <div className="pdf-body">
            {doc && rail && <Rail doc={doc} sizes={sizes} cur={cur} onGo={go} />}
            <div className="pdf-scroll" ref={scroller} onScroll={onScroll}>
              {doc ? (
                <div className="pdf-pages">
                  {sizes.map((s, i) => (
                    <Page key={i} doc={doc} i={i} size={s} z={z} alive={alive.has(i)} text={texts.get(i)} marks={marksOf(i)} onSize={onSize} />
                  ))}
                </div>
              ) : (
                <div className="vmsg"><Pending text={tr('Loading the PDF…')} /></div>
              )}
            </div>
          </div>
          <div className="pdf-foot">
            <span className="pdf-nav">
              <button type="button" className="vp-ic" {...tip(tr('Previous page'))} disabled={!n || cur === 0} onClick={() => go(cur - 1)}><Chevron left /></button>
              <span className="pdf-pg">{n ? tr('Page {n} of {total}', { n: cur + 1, total: n }) : ''}</span>
              <button type="button" className="vp-ic" {...tip(tr('Next page'))} disabled={!n || cur >= n - 1} onClick={() => go(cur + 1)}><Chevron right /></button>
            </span>
            {doc && (
              <input
                className="pdf-find" type="search" value={q} placeholder={tr('Search in PDF')} aria-label={tr('Search in PDF')}
                onChange={(e) => setQ(e.currentTarget.value)} onKeyDown={onFindKey}
              />
            )}
            {hits !== null && (
              <span className="pdf-hits">
                <span aria-live="polite">{hits}</span>
                <button type="button" className="vp-ic" {...tip(tr('Previous match'))} disabled={!matches?.length} onClick={() => step(-1)}><Chevron up /></button>
                <button type="button" className="vp-ic" {...tip(tr('Next match'))} disabled={!matches?.length} onClick={() => step(1)}><Chevron /></button>
              </span>
            )}
            <span className="pdf-zoom">
              <button type="button" className="vp-ic" {...tip(tr('Zoom out'))} disabled={!doc || z <= STEPS[0] + 0.01} onClick={() => zoomBy(-1)}><ZoomOutIcon /></button>
              <span className="pdf-zl">{Math.round(z * 100)}%</span>
              <button type="button" className="vp-ic" {...tip(tr('Zoom in'))} disabled={!doc || z >= STEPS[STEPS.length - 1] - 0.01} onClick={() => zoomBy(1)}><ZoomInIcon /></button>
              <button type="button" className="vp-ic" aria-pressed={zoom.mode === 'fit'} {...tip(tr('Fit width'))} disabled={!doc} onClick={() => setZoom({ mode: 'fit' })}><FitIcon /></button>
            </span>
          </div>
        </>
      )}
    </div>
  );
}
