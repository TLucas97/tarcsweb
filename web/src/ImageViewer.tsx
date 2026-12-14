import { tr } from './i18n.ts';
import { lazy, Suspense, useEffect, useEffectEvent, useLayoutEffect, useReducer, useRef, useState, type MouseEvent, type PointerEvent } from 'react';
import { useStore, type Viewing } from './store.ts';
import { reduceMotion, useEscape } from './bits.tsx';
import { SendImageBtn } from './SendToChat.tsx';
import { CopyImageBtn } from './CopyImage.tsx';
import type { MediaPage } from './Gallery.tsx';
import { AudioMedia } from './AudioMedia.tsx';
import { VideoPlayer } from './browser/Video.tsx';
import { tip } from './Tip.ts';
import { leaveFull } from './fullscreen.ts';

const PdfView = lazy(() => import('./pdf/PdfView.tsx'));

const EASE = 'cubic-bezier(.23,1,.32,1)';
const OPEN_MS = 240;
const CLOSE_MS = 200;
const ZOOM_MS = 200;
const PAGE_MS = 180;
const ZOOM_MAX = 12;
// Pointer travel (px) past which a press is a pan, not a click.
const DRAG_PX = 4;
// A horizontal swipe turns the page past this travel, when it is clearly more sideways than up or down.
const SWIPE_PX = 40;
const SWIPE_SLOPE = 1.4;

// Height of the video player's controls and frame strip under the clip.
const VIDEO_CHROME = 112;
const chromeOf = (p: MediaPage) => (p.video ? VIDEO_CHROME : 0);

// The largest box with the picture's ratio that fits the window with a margin; extra is room below for controls.
// A video also keeps the bottom strip clear, where the page count pill sits.
function fit(ratio: number, extra = 0) {
  const pad = extra ? 56 : 0;
  const W = innerWidth - 48;
  const H = innerHeight - 48 - extra - pad;
  const w = Math.min(W, H * ratio);
  const h = w / ratio + extra;
  return { left: (innerWidth - w) / 2, top: (innerHeight - pad - h) / 2, width: w, height: h };
}

type Box = { left: number; top: number; width: number; height: number };

// A PDF page takes most of the window, clear of the page arrows and the count pill when there are several.
function pdfBox(n: number): Box {
  const side = n > 1 ? 72 : 24;
  return { left: side, top: 24, width: innerWidth - side * 2, height: innerHeight - 48 - (n > 1 ? 56 : 0) };
}

function mediaBox(page: MediaPage, ratio: number, n: number) {
  if (page.pdf) return pdfBox(n);
  if (!page.audio) return fit(ratio, chromeOf(page));
  const width = Math.min(620, innerWidth - (n > 1 ? 96 : 48));
  const height = width < 360 ? 240 : 200;
  return { left: (innerWidth - width) / 2, top: (innerHeight - height) / 2, width, height };
}
// Module-level so the React Compiler never reads `from` while no image is open.
const flip = (f: DOMRect, to: Box) => `translate(${f.left - to.left}px, ${f.top - to.top}px) scale(${f.width / to.width}, ${f.height / to.height})`;

// Zoom and pan of the fitted box: screen = (x, y) + s * point. s = 1 is the fitted size.
type View = { s: number; x: number; y: number };
const FIT: View = { s: 1, x: 0, y: 0 };
const css = (v: View) => (v.s === 1 && !v.x && !v.y ? 'none' : `translate(${v.x}px, ${v.y}px) scale(${v.s})`);

// Keeps the screen point (px, py) still while the scale goes to s.
function zoomAt(v: View, s: number, px: number, py: number): View {
  const next = Math.min(ZOOM_MAX, Math.max(1, s));
  if (next === 1) return FIT;
  const k = next / v.s;
  return { s: next, x: px - (px - v.x) * k, y: py - (py - v.y) * k };
}

const Chevron = ({ left }: { left?: boolean }) => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round"><path d={left ? 'M9 2 4 7l5 5' : 'm5 2 5 5-5 5'} /></svg>
);

// The bubble's picture grows from where it sits into the middle of the window and shrinks back on close. Wheel or pinch
// zooms, drag pans, double-click toggles fit and 1:1; the backdrop and Esc close. A gallery pages with arrows, keys and swipes.
export function ImageViewer() {
  const v = useStore((s) => s.viewer);
  const rootRef = useRef<HTMLDivElement>(null);
  const panRef = useRef<HTMLDivElement>(null);
  const boxRef = useRef<HTMLDivElement>(null);
  const scrimRef = useRef<HTMLDivElement>(null);
  const closing = useRef(false);
  const view = useRef<View>(FIT);
  const pointers = useRef(new Map<number, { x: number; y: number }>());
  const moved = useRef(false);
  const start = useRef<{ x: number; y: number } | null>(null);
  const [, refit] = useReducer((n: number) => n + 1, 0);
  // The page shown, tied to the viewer it was turned in, so a new open starts at its own index.
  const [page, setPage] = useState<{ of: Viewing | null; i: number; dir: number }>({ of: null, i: 0, dir: 0 });
  // Ratios learned from loaded pages whose URL carried no size.
  const ratios = useRef(new Map<string, number>());

  const n = v?.list?.length ?? 1;
  const i = v && page.of === v ? page.i : (v?.index ?? 0);
  const cur = v?.list?.[i] ?? v;
  const ratio = cur ? ratios.current.get(cur.src) ?? cur.ratio : 1;

  const apply = (next: View, animate = false) => {
    const el = panRef.current;
    view.current = next;
    if (!el) return;
    const from = el.style.transform || 'none';
    el.style.transform = css(next);
    el.classList.toggle('zoomed', next.s > 1);
    if (animate && !reduceMotion()) el.animate([{ transform: from }, { transform: el.style.transform }], { duration: ZOOM_MS, easing: EASE });
  };

  const turn = (to: number) => {
    if (!v || closing.current || to < 0 || to >= n || to === i) return;
    apply(FIT);
    setPage({ of: v, i: to, dir: to > i ? 1 : -1 });
  };
  const onKey = useEffectEvent((e: KeyboardEvent) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    // Arrows in a field or a video's seek bar move that control, not the page.
    if (e.target instanceof Element && e.target.closest('input,textarea,select,[contenteditable]')) return;
    e.preventDefault();
    turn(i + (e.key === 'ArrowRight' ? 1 : -1));
  });
  useEffect(() => {
    if (!v || n < 2) return;
    const fn = (e: KeyboardEvent) => onKey(e);
    addEventListener('keydown', fn);
    return () => removeEventListener('keydown', fn);
  }, [v, n]);

  useLayoutEffect(() => {
    if (!v) return;
    closing.current = false;
    view.current = FIT;
    if (panRef.current) panRef.current.style.transform = 'none';
    if (reduceMotion()) return;
    const to = mediaBox(v, v.ratio, v.list?.length ?? 1);
    boxRef.current!.animate([{ transform: flip(v.from, to) }, { transform: 'none' }], { duration: OPEN_MS, easing: EASE });
    scrimRef.current!.animate([{ opacity: 0 }, { opacity: 1 }], { duration: OPEN_MS, easing: EASE });
  }, [v]);

  // A turned page slides in a little from the side it comes from.
  useLayoutEffect(() => {
    if (page.of !== v || !page.dir || reduceMotion()) return;
    boxRef.current?.animate([{ opacity: 0, transform: `translateX(${page.dir * 24}px)` }, { opacity: 1, transform: 'none' }], { duration: PAGE_MS, easing: EASE });
  }, [page, v]);

  // A resized window re-fits the picture and drops the zoom.
  useEffect(() => {
    if (!v) return;
    const onResize = () => {
      view.current = FIT;
      if (panRef.current) panRef.current.style.transform = 'none';
      refit();
    };
    addEventListener('resize', onResize);
    return () => removeEventListener('resize', onResize);
  }, [v]);

  // Wheel needs a non-passive listener to keep the page from scrolling; a trackpad pinch arrives as ctrl+wheel.
  useEffect(() => {
    const el = rootRef.current;
    if (!v || !el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      if (closing.current || (e.target as Element).closest('.vp, .am-view')) return;
      // The PDF viewer scrolls its own pages; its zoom is in its toolbar.
      if ((e.target as Element).closest('.pdf')) {
        const sc = (e.target as Element).closest('.pdf-scroll, .pdf-rail');
        if (sc) sc.scrollBy({ left: e.deltaX, top: e.deltaMode === 1 ? e.deltaY * 40 : e.deltaY });
        return;
      }
      const dy = e.deltaMode === 1 ? e.deltaY * 40 : e.deltaY;
      const cur = view.current;
      apply(zoomAt(cur, cur.s * Math.exp(-dy * (e.ctrlKey ? 0.01 : 0.002)), e.clientX, e.clientY));
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [v]);

  const close = () => {
    if (!v || !cur || closing.current) return;
    closing.current = true;
    const done = () => useStore.setState({ viewer: null });
    if (reduceMotion()) return done();
    const to = mediaBox(cur, ratio, n);
    // A gallery shrinks back into the page's own picture in the card, or fades when that is off screen.
    const back = v.origin ? v.origin(i) : v.from;
    if (view.current !== FIT) apply(FIT, true);
    scrimRef.current!.animate([{ opacity: 1 }, { opacity: 0 }], { duration: CLOSE_MS, easing: EASE, fill: 'forwards' });
    const frames = back ? [{ transform: 'none' }, { transform: flip(back, to) }] : [{ opacity: 1 }, { opacity: 0 }];
    boxRef.current!.animate(frames, { duration: CLOSE_MS, easing: EASE, fill: 'forwards' }).finished.then(done, done);
  };
  // Esc leaves native full screen first; the viewer, and the clip's position, stay.
  useEscape(!!v, () => leaveFull() || close());

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || closing.current) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    pointers.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    start.current = pointers.current.size === 1 ? { x: e.clientX, y: e.clientY } : null;
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const ps = pointers.current;
    const was = ps.get(e.pointerId);
    if (!was) return;
    const now = { x: e.clientX, y: e.clientY };
    if (ps.size >= 2) {
      // Pinch: scale by the change in distance between the two pointers, around their midpoint.
      const other = [...ps].find(([id]) => id !== e.pointerId)![1];
      const before = Math.hypot(was.x - other.x, was.y - other.y);
      const after = Math.hypot(now.x - other.x, now.y - other.y);
      moved.current = true;
      start.current = null;
      if (before > 0) apply(zoomAt(view.current, view.current.s * (after / before), (now.x + other.x) / 2, (now.y + other.y) / 2));
    } else if (moved.current || Math.hypot(now.x - was.x, now.y - was.y) > DRAG_PX) {
      moved.current = true;
      const cur = view.current;
      if (cur.s > 1) apply({ ...cur, x: cur.x + now.x - was.x, y: cur.y + now.y - was.y });
    } else return;
    ps.set(e.pointerId, now);
  };
  const onPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    const s = start.current;
    pointers.current.delete(e.pointerId);
    start.current = null;
    if (!s || e.type !== 'pointerup' || view.current.s > 1) return;
    const dx = e.clientX - s.x;
    const dy = e.clientY - s.y;
    if (Math.abs(dx) > SWIPE_PX && Math.abs(dx) > SWIPE_SLOPE * Math.abs(dy)) turn(i + (dx < 0 ? 1 : -1));
  };

  // Fit and 1:1 (the image's own pixels, from the sharper copy once it loaded) around the clicked point.
  const onDoubleClick = (e: MouseEvent<HTMLDivElement>) => {
    const box = boxRef.current;
    if (!v || !box) return;
    const cur = view.current;
    if (cur.s > 1) return apply(FIT, true);
    const img = box.querySelector<HTMLImageElement>('img.full.on') ?? box.querySelector('img');
    const real = img?.naturalWidth ? img.naturalWidth / fit(ratio).width : 2;
    apply(zoomAt(cur, real > 1.05 ? real : 2, e.clientX, e.clientY), true);
  };

  // A page whose URL had no size learns its ratio from the first loaded copy.
  const learn = (src: string, img: HTMLImageElement) => {
    const r = img.naturalWidth / img.naturalHeight;
    if (!r || Math.abs(r - ratio) < 0.01 || ratios.current.has(src)) return;
    ratios.current.set(src, r);
    refit();
  };

  if (!v || !cur) return null;
  const { video: vid, pdf, audio, path, localPath, sessionId, start: startAt } = cur as MediaPage;
  const to = mediaBox(cur, ratio, n);
  return (
    <div
      ref={rootRef} className="iv" role="dialog" aria-modal="true" aria-label={cur.alt || tr("Image")}
      onPointerDownCapture={() => pointers.current.size || (moved.current = false)}
      onClick={(e) => {
        // A pan that ended outside the picture is not a backdrop click.
        if (moved.current || (e.target as Element).closest('.iv-box, .iv-nav')) return;
        close();
      }}
    >
      <div className="iv-scrim" ref={scrimRef} />
      <div className="iv-pan" ref={panRef}>
        {audio ? (
          <div className="iv-box am-view" ref={boxRef} style={{ left: to.left, top: to.top, width: to.width, height: to.height }}>
            <AudioMedia key={`a${i}`} src={cur.src} path={path ?? cur.alt} onComment={close} />
          </div>
        ) : pdf ? (
          <div className="iv-box pdf" ref={boxRef} style={{ left: to.left, top: to.top, width: to.width, height: to.height }}>
            <Suspense fallback={null}>
              <PdfView key={`p${i}`} src={cur.src} full onClose={close} head={<span className="n" title={cur.alt}>{cur.alt}</span>} />
            </Suspense>
          </div>
        ) : vid ? (
          // No pan, zoom or swipe here: the player's scrubber and strip own the pointer.
          <div className="iv-box vid" ref={boxRef} style={{ left: to.left, top: to.top, width: to.width, height: to.height }}>
            <VideoPlayer
              key={`v${i}`} v={{ src: cur.src, path: path ?? cur.alt, localPath, start: startAt }} sessionId={sessionId} fill fullRoot={() => rootRef.current}
              onRatio={(r) => {
                if (ratios.current.has(cur.src) || Math.abs(r - ratio) < 0.01) return;
                ratios.current.set(cur.src, r);
                refit();
              }}
            />
          </div>
        ) : (
          <div
            className="iv-box" ref={boxRef} style={{ left: to.left, top: to.top, width: to.width, height: to.height }}
            onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp} onDoubleClick={onDoubleClick}
          >
            <img key={`s${i}`} src={cur.src} alt={cur.alt} draggable={false} onLoad={(e) => learn(cur.src, e.currentTarget)} />
            {cur.full && cur.full !== cur.src && <img key={`f${i}`} className="full" src={cur.full} alt="" draggable={false} onLoad={(e) => e.currentTarget.classList.add('on')} />}
          </div>
        )}
      </div>
      {n > 1 && (
        <>
          <button type="button" className="iv-nav prev" {...tip(tr('Previous image'))} disabled={i === 0} onClick={() => turn(i - 1)}><Chevron left /></button>
          <button type="button" className="iv-nav next" {...tip(tr('Next image'))} disabled={i === n - 1} onClick={() => turn(i + 1)}><Chevron /></button>
          <div className="iv-count" aria-live="polite">{cur.alt && <span className="nm">{cur.alt}</span>}<span>{i + 1} / {n}</span></div>
        </>
      )}
      {/* Closes once the image is in the composer, so typing goes there. */}
      {!vid && !pdf && !audio && (
        <div className="iv-acts">
          <CopyImageBtn key={i} src={cur.full ?? cur.src} className="stc-iv" />
          <SendImageBtn src={cur.full ?? cur.src} name={cur.alt || 'Image'} className="stc-iv" icon onAdded={() => setTimeout(close, 650)} />
        </div>
      )}
      {/* The PDF viewer's toolbar has its own close button where this one would sit. */}
      {!pdf && <button className="iv-x" {...tip(tr('Close'))} autoFocus>
        <svg width="12" height="12" viewBox="0 0 12 12"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" /></svg>
      </button>}
    </div>
  );
}
