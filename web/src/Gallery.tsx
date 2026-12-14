import { tr } from './i18n.ts';
import { lazy, Suspense, useEffect, useRef, useState, type MouseEvent } from 'react';
import { useSession, useStore, type ViewPage } from './store.ts';
import type { GenImage } from '../../server/protocol.ts';
import { ExpandIcon, reduceMotion, Seg } from './bits.tsx';
import { keepImage, sizeOf, thumbUrl } from './LocalImage.tsx';
import { openGallery } from './openImage.ts';
import { isVideo, VideoTile } from './browser/Video.tsx';
import { isPdf } from './pdf/kind.ts';
import { CopyImageBtn } from './CopyImage.tsx';
import { AudioMedia, audioName, WaveIcon } from './AudioMedia.tsx';
import { tip } from './Tip.ts';

const layoutIcon = (d: string) => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinejoin="round" aria-hidden="true"><path d={d} /></svg>
);
const LAYOUT_ICONS = {
  one: layoutIcon('M2.5 3h9v8h-9z'),
  side: layoutIcon('M1.5 3.5h5v7h-5zM7.5 3.5h5v7h-5z'),
  grid: layoutIcon('M2 2h4.2v4.2H2zM7.8 2H12v4.2H7.8zM2 7.8h4.2V12H2zM7.8 7.8H12V12H7.8z'),
};

const PdfTile = lazy(() => import('./pdf/PdfTile.tsx'));

type Mode = 'one' | 'side' | 'grid';
export type MediaPage = ViewPage & { video?: true; pdf?: true; audio?: true; path?: string; localPath?: string; sessionId?: string | null; start?: number };
// A US Letter page, until the tile draws the real first page.
const PAPER = 612 / 792;

// The mode each card was left in, by tool call id, for the life of the page; the oldest drop first.
const modes = new Map<string, Mode>();
const MODES_MAX = 300;
const remember = (id: string, m: Mode) => {
  modes.delete(id);
  modes.set(id, m);
  while (modes.size > MODES_MAX) modes.delete(modes.keys().next().value!);
};

const nameOf = (path: string) => path.split('/').pop() || path;

// Where page i's picture sits in this card now, or null when it is off screen. In One mode the track
// jumps to that page first, so the card follows the page the viewer closed on.
function originIn(card: HTMLElement, i: number): DOMRect | null {
  const track = card.querySelector<HTMLElement>('.gal-track');
  if (track) track.scrollLeft = i * track.clientWidth;
  const r = card.querySelector(`.gal-view [data-gi="${i}"]`)?.getBoundingClientRect();
  return r && r.width && r.bottom > 0 && r.top < innerHeight ? r : null;
}

// show_image with several paths: one card with One / Side by side / Grid; any picture opens the paging viewer.
export function Gallery({ id, images, title, tool }: { id: string; images: GenImage[]; title: string; tool: string }) {
  const n = images.length;
  const sessionId = useSession();
  const [mode, setMode] = useState<Mode>(() => modes.get(id) ?? (n >= 4 ? 'grid' : 'one'));
  const [cur, setCur] = useState(0);
  const [bad, setBad] = useState<ReadonlySet<number>>(() => new Set());
  const card = useRef<HTMLDivElement>(null);
  const track = useRef<HTMLDivElement>(null);
  const frame = useRef(0);

  const pages: MediaPage[] = images.map((img) => {
    if (img.kind === 'audio') return { src: img.src, full: null, alt: audioName(img.path), path: img.path, ratio: 3, audio: true };
    if (isPdf(img)) return { src: img.src, full: null, alt: nameOf(img.path), ratio: PAPER, pdf: true };
    if (isVideo(img)) return { src: img.src, full: null, alt: nameOf(img.path), path: img.path, localPath: img.localPath, sessionId, ratio: 16 / 9, video: true };
    const small = thumbUrl(img.src);
    const wh = sizeOf(img.src);
    return { src: small, full: small === img.src ? null : img.src, alt: nameOf(img.path), ratio: wh ? wh.w / wh.h : 0 };
  });

  const pick = (m: Mode) => {
    remember(id, m);
    setMode(m);
  };
  const go = (i: number) => {
    const t = track.current;
    if (t) t.scrollTo({ left: Math.max(0, Math.min(n - 1, i)) * t.clientWidth, behavior: reduceMotion() ? 'instant' : 'smooth' });
  };
  const onScroll = () => {
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => {
      const t = track.current;
      if (t?.clientWidth) setCur(Math.round(t.scrollLeft / t.clientWidth));
    });
  };
  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  // Back in One mode, the track shows the page it showed before the switch.
  useEffect(() => {
    if (mode !== 'one') return;
    const f = requestAnimationFrame(() => {
      const t = track.current;
      if (t) t.scrollLeft = cur * t.clientWidth;
    });
    return () => cancelAnimationFrame(f);
    // Only on a mode switch: cur follows the track itself.
  }, [mode]);

  // A video tile has no picture to measure, so the viewer opens from its box with the page's own ratio.
  const openAt = (from: Element, i: number) => {
    const el = card.current;
    if (!el) return;
    const origin = (j: number) => originIn(el, j);
    if (from instanceof HTMLImageElement) openGallery(from, pages, i, origin);
    else useStore.setState({ viewer: { ...pages[i], from: from.getBoundingClientRect(), list: pages, index: i, origin } });
  };
  const open = (e: MouseEvent<HTMLElement>, i: number) => {
    e.stopPropagation();
    openAt(e.currentTarget, i);
  };
  const pic = (i: number, cls?: string) =>
    pages[i].audio ? (
      mode === 'one' && i === cur ? (
        <div data-gi={i} className="am-slide"><AudioMedia src={images[i].src} path={images[i].path} /></div>
      ) : (
        <button type="button" className="am-tile" data-gi={i} {...tip(tr('Play {name}', { name: pages[i].alt }))} onClick={(e) => open(e, i)}>
          <WaveIcon />
        </button>
      )
    ) : pages[i].pdf ? (
      <button type="button" className={`gal-vid gal-pdf${cls ? ` ${cls}` : ''}`} data-gi={i} aria-label={tr('Open {name}', { name: pages[i].alt })} onClick={(e) => open(e, i)}>
        <Suspense fallback={null}><PdfTile src={pages[i].src} /></Suspense>
      </button>
    ) : pages[i].video ? (
      <button type="button" className={`gal-vid${cls ? ` ${cls}` : ''}`} data-gi={i} aria-label={tr('Play {name}', { name: pages[i].alt })} onClick={(e) => open(e, i)}>
        <VideoTile src={pages[i].src} />
      </button>
    ) : bad.has(i) ? (
      <span className="limg miss" data-gi={i}>{pages[i].alt}</span>
    ) : (
      <img
        className={cls} data-gi={i} src={pages[i].src} alt={pages[i].alt} loading="lazy" decoding="async" draggable={false}
        onLoad={() => keepImage(pages[i].src)} onError={() => setBad((s) => new Set(s).add(i))} onClick={(e) => open(e, i)}
      />
    );

  return (
    <div className={`frame ig pic gal m-${mode}`} data-id={id} ref={card}>
      <div className="fh">
        <span className="tool mono">{tool}</span>
        <span className="n" title={title}>{title}</span>
        {mode === 'one' && <span className="gal-count">{cur + 1} / {n}</span>}
        <span className="gal-seg">
          <Seg<Mode> small label="Gallery layout" value={mode} options={[['one', 'One'], ['side', 'Side by side'], ['grid', 'Grid']]} icons={LAYOUT_ICONS} onPick={pick} />
        </span>
        <span className="fh-acts keep">
          {mode === 'one' && !pages[cur]?.video && !pages[cur]?.pdf && !pages[cur]?.audio && !bad.has(cur) && <CopyImageBtn src={images[cur].src} className="vp-ic" />}
          <button
            type="button" className="vp-ic" {...tip(tr('Full screen'))}
            onClick={() => {
              const el = card.current;
              const at = el?.querySelector<HTMLElement>(`.gal-view [data-gi="${mode === 'one' ? cur : 0}"]`);
              if (at) openAt(at, Number(at.dataset.gi));
            }}
          >
            <ExpandIcon out={false} />
          </button>
        </span>
      </div>
      {mode === 'one' ? (
        <>
          <div className="gal-stage">
            <div className="gal-track gal-view" ref={track} onScroll={onScroll}>
              {images.map((img, i) => <div className="gal-slide" key={img.path + i}>{pic(i)}</div>)}
            </div>
            <button type="button" className="gal-nav prev" {...tip(tr('Previous image'))} disabled={cur === 0} onClick={() => go(cur - 1)}>
              <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round"><path d="M9 2 4 7l5 5" /></svg>
            </button>
            <button type="button" className="gal-nav next" {...tip(tr('Next image'))} disabled={cur === n - 1} onClick={() => go(cur + 1)}>
              <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round"><path d="m5 2 5 5-5 5" /></svg>
            </button>
          </div>
          <div className="gal-strip">
            {images.map((img, i) => (
              <button type="button" key={img.path + i} {...tip(pages[i].alt)} aria-current={i === cur} onClick={() => go(i)}>
                {pages[i].audio ? <span className="am-thumb"><WaveIcon /></span>
                  : pages[i].pdf ? <Suspense fallback={null}><PdfTile src={pages[i].src} className="sm" /></Suspense>
                  : pages[i].video ? <VideoTile src={pages[i].src} className="sm" /> : <img src={pages[i].src} alt="" loading="lazy" decoding="async" draggable={false} />}
              </button>
            ))}
            <span className="gal-name mono" title={images[cur]?.path}>{pages[cur]?.alt}</span>
          </div>
        </>
      ) : (
        <div className={`gal-view gal-${mode}`} style={mode === 'side' ? { gridTemplateColumns: `repeat(${Math.min(n, 3)},minmax(0,1fr))` } : undefined}>
          {images.map((img, i) => (
            <figure key={img.path + i}>
              {pic(i)}
              <figcaption className="mono" title={img.path}>{pages[i].alt}</figcaption>
            </figure>
          ))}
        </div>
      )}
    </div>
  );
}
