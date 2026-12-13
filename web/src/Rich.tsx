import { tr, trx, locale } from './i18n.ts';
import { useContext, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { ChartSpec, ChoiceSpec, RichDetail, TableSpec } from '../../server/protocol.ts';
import { PRACTICE_MARKS, Source, openReplay, reopenPractice, sent, startPracticeLocal, useSession, useStore, type RichItem } from './store.ts';
import { send } from './socket.ts';
import { Pending, reduceMotion } from './bits.tsx';
import { heavy, pauseOffscreen, useLite } from './perf.ts';
import { FxBtn, openElement, useFull, type Stage } from './Focus.tsx';
import { pagePng, pageTabUrl, replayText, usePageDoc } from './replayDoc.ts';
import { sign, ToolImage } from './LocalImage.tsx';
import { fenced, SendImageBtn, SendTextBtn } from './SendToChat.tsx';
import { useWidth } from './ui/size.ts';
import { watchFar, watchNear } from './near.ts';
import { isNarrow } from './narrow.ts';
import { Round } from './Round.tsx';
import { Prototype } from './Prototype.tsx';
import { Checklist } from './Checklist.tsx';
import { VisualMode } from './VisualMode.tsx';
import { canvasPage, colOf, compose, FIT_FLOOR, FIT_HEAD, followsTheme, LINK_HEAD, pageTheme, useFit, useFitHeight, useStartTheme } from './frameDoc.ts';
import { OpenTabBtn } from './OpenInBrowser.tsx';
import { useBuildNotice } from './announce.ts';
import { ImageGen } from './ImageGen.tsx';
import { UploadAsk } from './UploadAsk.tsx';
import { TableFrame } from './TableFrame.tsx';
import { ShownBelow } from './ShownBelow.tsx';
import { shownName } from './shownMedia.ts';
import { Gallery } from './Gallery.tsx';
import { isVideo, VideoCard } from './browser/Video.tsx';
import { lazy as lazyPdf, Suspense as PdfWait } from 'react';
import { isPdf } from './pdf/kind.ts';
import { CopyImageBtn } from './CopyImage.tsx';
import { AudioMedia, audioName } from './AudioMedia.tsx';
import { JobCard } from './content/JobCard.tsx';
import { ReviewCard } from './content/ReviewCard.tsx';

const PdfCard = lazyPdf(() => import('./pdf/PdfCard.tsx'));

type Of<K extends RichDetail['kind']> = Extract<RichDetail, { kind: K }>;

// The saved picture stands in for the live document: in Lite until asked for, and while a frame is unloaded or loading.
function Still({ path, title, onPlay, onOpen }: { path: string; title: string; onPlay?: () => void; onOpen?: () => void }) {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    let on = true;
    void sign(path).then((u) => on && setSrc(u));
    return () => {
      on = false;
    };
  }, [path]);
  return (
    <div className="vstill">
      {src && <img src={src} alt={title} decoding="async" />}
      {onPlay && <button type="button" className="go2 vplay" onClick={onPlay}>{tr('Play live')}</button>}
      {onOpen && <button type="button" className="go2 vplay" onClick={onOpen}>{tr('Open full size')}</button>}
    </div>
  );
}

const VISUAL_STAGE: Stage = { kind: 'render_ui', fit: 'scale' };
// A fit: "content" page reflows, so full screen gives it the whole stage, as ask_prototype does.
const FLUID_STAGE: Stage = { kind: 'render_ui', fit: 'fill' };
const REPLAY_ICON = (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M2.8 8a5.2 5.2 0 1 0 1.6-3.8" /><path d="M2.6 2.4v2.9h2.9" />
  </svg>
);
// The ⤢ the other cards' FxBtn draws; here it opens the replay viewer.
const OPEN_ICON = (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M7.5 1.5h3v3M10.5 1.5 7 5M4.5 10.5h-3v-3M1.5 10.5 5 7" />
  </svg>
);

function Visual({ item }: { item: RichItem }) {
  const d = item.detail as Of<'visual'>;
  const [run, setRun] = useState(0);
  const full = useFull(item.id);
  const lite = useLite();
  const [live, setLive] = useState(false);
  const fluid = d.fit === 'content';
  const stage = fluid ? FLUID_STAGE : VISUAL_STAGE;
  const [ref, colK] = useFit(d.width);
  const [fitRef, fitH] = useFitHeight(d.height);
  // Lifted full screen, the canvas renders at native size (same iframe, restyled) and the viewer scales it from there.
  const k = full || fluid ? 1 : colK;
  const ready = !item.partial && !!d.html;
  useBuildNotice(item.id, item.partial);
  // Each iframe is a document of its own: load it near the viewport and drop it again once it is far away.
  const [near, setNear] = useState(false);
  // The saved picture fills an unloaded frame and sits under a reloading one until it loads.
  const [cover, setCover] = useState(false);
  useEffect(() => {
    if (!ready) return;
    return near
      ? watchFar(ref.current!, (el) => {
          // The focus view lifts the card out of the scroller, but it is still on screen.
          if (el.matches('[data-fx]')) return;
          setNear(false);
          setCover(true);
          setLive(false);
        })
      : watchNear(ref.current!, () => setNear(true));
  }, [ready, near, ref]);
  const err = item.result?.error;
  const png = item.result?.png;
  // Below the floor the canvas text is too small inline: the saved picture stands in, and full screen runs the page.
  const small = !full && !fluid && colK < FIT_FLOOR && !!png;
  const still = lite && !live && !!png && !small;
  const play = () => (setLive(true), setCover(true));
  const title = d.title || tr('Visual');
  const openFull = () => {
    setCover(true);
    if (ref.current) openElement(ref.current, title, stage);
  };
  const themed = followsTheme(item.result);
  const theme = useStartTheme(themed);
  // The browser tab takes the theme in effect when it is clicked; a fit page fills the tab and scrolls.
  const tab = () => {
    const now = themed ? pageTheme() : null;
    return { html: fluid ? compose(d.html, d.title, true, '', now) : canvasPage(compose(d.html, d.title, d.interactive, '', now), title, d.width, d.height, now), title };
  };
  const box = fluid ? { width: '100%', height: fitH } : { width: d.width * k, height: d.height * k };
  // The same actions in the card header and, while full screen, in the viewer's bar.
  const acts = (cls: string) => (
    <>
      <button type="button" className={cls} aria-label={tr('Replay animation')} title={tr('Replay animation')} onClick={(e) => (e.stopPropagation(), setRun(run + 1), play())}>{REPLAY_ICON}</button>
      {png && <SendImageBtn icon src={() => sign(png)} name={d.title || 'Visual'} className={cls} />}
      {png && <CopyImageBtn src={() => sign(png)} className={cls} />}
      <OpenTabBtn className={cls} page={tab} />
    </>
  );
  return (
    <div
      className={fluid ? 'frame vframe vfluid' : 'frame vframe'} data-id={item.id} ref={ref}
      // The row skips its content while off screen, so max-content would collapse the card; reserve the box's width.
      style={!item.partial && !fluid ? { minWidth: `min(${Math.ceil(d.width * k) + 2}px, 100%)` } : undefined}
    >
      <div className="fh">
        <span className="tool mono">render_ui</span>
        <span className="n">{title}</span>
        {item.seen && <span className="seen">{tr('Picture checked')}</span>}
        {item.partial && !!d.wrote && <span className="end ig-t">{d.wrote} KB</span>}
        {ready && <span className="fh-acts">{acts('fh-ic')}<FxBtn label={title} stage={stage} /></span>}
      </div>
      {full && createPortal(acts('fv-ic'), full.acts)}
      {full && item.seen && createPortal(tr('Picture checked'), full.extra)}
      {err ? (
        <div className="vmsg bad">{err}</div>
      ) : item.partial ? (
        // The input is still streaming and its size is unknown, so a short card names the step instead of a canvas.
        <div className="vmsg"><Pending text={tr('Writing the page…')} /></div>
      ) : (
        <div className="vbox" style={box}>
          {ready ? (
            <>
              {png && (small || still ? near : cover) && <Still path={png} title={d.title || tr('Visual')} onPlay={still ? play : undefined} onOpen={small ? openFull : undefined} />}
              {near && !still && !small && (
                <iframe
                  key={run} ref={fluid ? fitRef : undefined} className="live-vis" sandbox="allow-scripts" title={d.title || tr('Visual')}
                  srcDoc={compose(d.html, d.title, d.interactive, (fluid ? FIT_HEAD : '') + (d.interactive ? LINK_HEAD : ''), theme)}
                  data-themed={theme ? '' : undefined} data-fx-links={d.interactive ? '' : undefined}
                  width={fluid ? undefined : d.width} height={fluid ? undefined : d.height} onLoad={() => setCover(false)}
                  // Opt-in: an interactive frame takes the pointer, so the chat does not scroll over it.
                  style={{ ...(fluid ? box : k < 1 ? { transform: `scale(${k})`, transformOrigin: '0 0' } : {}), ...(d.interactive ? { pointerEvents: 'auto' } : {}) }}
                />
              )}
            </>
          ) : (
            <div className="vmsg"><span className="think" ref={pauseOffscreen}>{tr('Drawing…')}</span></div>
          )}
        </div>
      )}
    </div>
  );
}

function ReplayCard({ item }: { item: RichItem }) {
  const d = item.detail as Of<'replay'>;
  const sessionId = useSession();
  // A relayed replay lives on its own session's grants, which go when that session closes.
  const from = useContext(Source);
  const closed = useStore((s) => !!from && !s.roster.some((r) => r.id === from));
  const key = `${sessionId}:${item.id}`;
  const info = useStore((s) => s.replays[key]);
  useEffect(() => {
    if (!info && !item.partial && sessionId && !closed) send({ type: 'replay-load', sessionId, id: item.id });
  }, [info, item.partial, sessionId, item.id, closed]);
  const pages = info?.pages ?? [];
  const start = Math.min(Math.max(0, d.page - 1), Math.max(0, pages.length - 1));
  const open = (page: number) => pages.length && openReplay({ key, page });
  const p0 = pages[start];
  const themed = info?.theme === 'auto';
  const doc = usePageDoc(p0?.url, themed);
  const k = p0 ? Math.min(264 / p0.width, 240 / p0.height) : 0.3;
  const pngs = item.result?.pagePngs;
  return (
    <div className="frame" data-id={item.id}>
      <div className="fh">
        <span className="tool mono">replay</span>
        <span className="n">{info?.title || tr('Replay##noun')}</span>
        {pages.length > 0 && <span className="rp-count">{tr(pages.length === 1 ? '{n} page' : '{n} pages', { n: pages.length })}</span>}
        {info && pages.length > 0 && (
          <span className="fh-acts">
            <SendTextBtn icon className="fh-ic" text={() => replayText(info, pngs)} what={tr("the replay's page list")} />
            {p0 && <OpenTabBtn className="fh-ic" page={() => ({ url: pageTabUrl(p0.url, themed) })} />}
            <button type="button" className="fx-btn" aria-label={tr('Open the replay full screen')} title={tr('Full screen')} onClick={() => open(start)}>{OPEN_ICON}</button>
          </span>
        )}
      </div>
      {info?.error || item.result?.error ? (
        <div className="vmsg bad">{info?.error || item.result?.error}</div>
      ) : closed ? (
        <div className="vmsg">{tr('Not available: its session is closed.')}</div>
      ) : !info ? (
        <div className="vmsg"><span className="think" ref={pauseOffscreen}>{tr('Loading the replay…')}</span></div>
      ) : (
        <div className="rpcard">
          <div
            className="thumb" role="button" tabIndex={0} aria-label={tr('Open replay')} onClick={() => open(start)} data-themed={themed ? '' : undefined}
            onKeyDown={(e) => (e.key === 'Enter' || e.key === ' ') && (e.preventDefault(), open(start))}
          >
            {p0 && doc?.html && (
              <iframe
                sandbox="allow-scripts" tabIndex={-1} title={tr('Page preview')} srcDoc={doc.html} data-themed={themed ? '' : undefined}
                style={{ width: p0.width, height: p0.height, transform: `scale(${k})` }}
              />
            )}
          </div>
          <div className="pages">
            <div className="plist">
              {pages.map((p, i) => {
                const png = pagePng(pngs, p.id);
                return (
                  <div key={i} className="prow">
                    <button onClick={() => open(i)}><b>{p.id}</b>{p.title}</button>
                    {png && <SendImageBtn src={() => sign(png)} name={`${info.title} ${p.id}`} className="btnx" />}
                  </div>
                );
              })}
            </div>
            <button className="go2" onClick={() => open(start)}>{tr('Open replay')}<kbd aria-hidden="true">↵</kbd></button>
          </div>
        </div>
      )}
    </div>
  );
}

// "3.2", "1,250", "38%".
const fmt = (v: number, unit = '') => {
  const n = Math.abs(v) >= 1000 ? v.toLocaleString(locale, { maximumFractionDigits: 1 }) : String(Number(v.toFixed(2)));
  return unit === '%' ? `${n}%` : n;
};
function niceMax(x: number) {
  if (x <= 0) return 1;
  const p = 10 ** Math.floor(Math.log10(x));
  for (const m of [1, 2, 2.5, 5, 10]) if (m * p >= x) return m * p;
  return 10 * p;
}
const SERIES = ['var(--ink)', 'var(--ser2,#bfb9ab)', 'var(--ser3,#8a8578)', 'var(--ser4,#e0dbcf)'];

export function Legend({ c }: { c: ChartSpec }) {
  if (c.series.length < 2) return null;
  return (
    <span className="legend">
      {c.series.map((s, i) => <span key={i} title={s.name || tr('Series {n}', { n: i + 1 })}><i style={{ background: SERIES[i] }}></i><span>{s.name || tr('Series {n}', { n: i + 1 })}</span></span>)}
    </span>
  );
}

// Narrow windows pass the column width (`room`); the bars and long labels shrink so the chart fits without scrolling.
const clip = (l: string, max: number) => (l.length > max ? `${l.slice(0, max - 1)}…` : l);

export function BarChart({ c, room = 0, play }: { c: ChartSpec; room?: number; play?: Play }) {
  const multi = c.series.length > 1;
  const n = c.labels.length || Math.max(0, ...c.series.map((s) => s.values.length));
  const all = c.series.flatMap((s) => s.values);
  const max = Math.max(0, ...all) || 1;
  const top = Math.max(...(c.series[0]?.values ?? [0]));
  const chars = room ? 13 : Infinity;
  const labelW = Math.min(room ? 100 : 170, Math.max(64, Math.max(0, ...c.labels.map((l) => Math.min(chars, l.length))) * 7 + 14));
  // 64 holds the value text, 32 the chart's side margins.
  const W = room ? Math.max(60, Math.min(300, room - labelW - 96)) : 300;
  const barH = multi ? 10 : 14;
  const rowH = multi ? c.series.length * (barH + 3) + 12 : 28;
  return (
    <svg className={play && play !== 'no' ? `chart ${play}` : 'chart'} width={labelW + W + 64} height={n * rowH + 8}>
      {Array.from({ length: n }, (_, i) => (
        <g key={i}>
          <text x="0" y={i * rowH + (multi ? rowH / 2 + 2 : 18)}>{clip(c.labels[i] ?? '', chars)}</text>
          {c.series.map((s, j) => {
            const v = s.values[i];
            if (v === undefined) return null;
            const w = (Math.max(0, v) / max) * W;
            const y = i * rowH + (multi ? 6 + j * (barH + 3) : 7);
            const fill = multi ? SERIES[j] : v === top ? 'var(--ink)' : 'var(--dot,#d9d4c7)';
            return (
              <g key={j}>
                <rect className="hb" style={{ ['--k' as string]: i }} x={labelW} y={y} width={w} height={barH} rx="3" fill={fill} />
                <text className="v" x={labelW + w + 8} y={y + barH - (multi ? 1 : 3)}>{fmt(v, c.unit)}</text>
              </g>
            );
          })}
        </g>
      ))}
    </svg>
  );
}

export function LineChart({ c, play = 'no', room = 0 }: { c: ChartSpec; play?: Play; room?: number }) {
  // 56 holds the tick labels and padding, 32 the chart's side margins.
  const W = room ? Math.max(160, Math.min(420, room - 88)) : 420;
  const H = 110;
  const n = Math.max(2, c.labels.length, ...c.series.map((s) => s.values.length));
  const all = c.series.flatMap((s) => s.values);
  const lo = Math.min(0, ...all);
  const hi = niceMax(Math.max(0, ...all) * 1.05);
  const x = (i: number) => i * (W / (n - 1));
  const y = (v: number) => H - ((v - lo) / (hi - lo)) * H;
  const ticks = [lo, (lo + hi) / 2, hi];
  const paths = c.series.map((s) => s.values.map((v, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)} ${y(v).toFixed(1)}`).join(' '));
  const ref = useRef<SVGPathElement>(null);
  // Runs once the chart nears the view (play turns 'grow'); a remount or a streamed value never draws it again.
  useEffect(() => {
    const l = ref.current;
    if (play !== 'grow' || !l) return;
    const L = l.getTotalLength();
    l.style.strokeDasharray = `${L} ${L + 4}`;
    // The svg keeps its pre class while growing, so the line never shows whole for a frame before the draw.
    l.style.opacity = '1';
    l.animate([{ strokeDashoffset: L + 4 }, { strokeDashoffset: 0 }], { duration: 900, easing: 'cubic-bezier(.65,0,.35,1)' }).onfinish = () => {
      l.style.strokeDasharray = '';
    };
  }, [play]);
  const first = c.series[0]?.values ?? [];
  const labelAt = [0, Math.floor((n - 1) / 2), n - 1].filter((v, i, a) => a.indexOf(v) === i);
  const fill = c.type === 'area' ? 'rgb(var(--ink-rgb,43 42 39) / .10)' : 'rgb(var(--ink-rgb,43 42 39) / .05)';
  return (
    <svg className={play === 'no' ? 'chart' : 'chart pre'} width={W + 32 + 24} height={H + 46} style={{ overflow: 'visible' }}>
      <g transform="translate(8,8)">
        {ticks.map((g, i) => (
          <g key={i}>
            <line x1="0" x2={W} y1={y(g)} y2={y(g)} stroke="var(--soft)" />
            <text x={W + 8} y={y(g) + 4}>{fmt(g, c.unit)}</text>
          </g>
        ))}
        {c.series.length === 1 && first.length > 1 && <path d={`${paths[0]} L${x(first.length - 1)} ${y(lo)} L0 ${y(lo)}Z`} fill={fill} />}
        {paths.map((d, i) => (
          <path key={i} ref={i === 0 ? ref : undefined} className={i === 0 ? 'ln' : undefined} d={d} fill="none" stroke={SERIES[i]} strokeWidth="1.6" strokeLinejoin="round" strokeLinecap="round" />
        ))}
        {c.series.length === 1 && first.length > 0 && <circle cx={x(first.length - 1)} cy={y(first[first.length - 1])} r="3.5" fill="var(--coral)" />}
        {c.labels.length > 0 && labelAt.map((i) => (
          <text key={i} x={x(i)} y={H + 22} textAnchor={i === 0 ? 'start' : i === n - 1 ? 'end' : 'middle'}>{c.labels[i] ?? ''}</text>
        ))}
      </g>
    </svg>
  );
}

const SendChart = ({ c }: { c: ChartSpec }) => (
  <SendTextBtn text={() => `${c.title ? `Chart "${c.title}"` : 'Chart'} (show_chart spec):\n${fenced(JSON.stringify(c, null, 2), 'json')}`} what={tr('the chart')} />
);

// Charts whose entrance already ran (or that streamed in), by item id, so a remount shows them settled.
const begun = new Set<string>();
const BEGUN_MAX = 300;
function markBegun(id: string) {
  begun.delete(id);
  begun.add(id);
  if (begun.size > BEGUN_MAX) begun.delete(begun.values().next().value!);
}
// pre: waiting, drawn empty, for the chart to near the view; grow: its entrance plays; no: drawn as it is.
type Play = 'pre' | 'grow' | 'no';

function Chart({ item }: { item: RichItem }) {
  const c = (item.detail as Of<'chart'>).chart;
  // A chart that streamed in was drawn as it came, so it has no entrance of its own.
  const [play, setPlay] = useState<Play>(() => (item.partial || begun.has(item.id) || reduceMotion() || heavy() ? 'no' : 'pre'));
  // The shared column observer; only narrow windows size the drawing from it, so wide ones keep the fixed size.
  const [ref, cw] = useWidth(colOf);
  useEffect(() => {
    if (play === 'no') return void markBegun(item.id);
    if (play !== 'pre' || !ref.current) return;
    return watchNear(ref.current, () => {
      markBegun(item.id);
      setPlay('grow');
    }, '0px');
  }, [play, item.id, ref]);
  const room = cw > 0 && isNarrow() ? cw - 2 : 0;
  // A rejected call (bad arguments) draws its error, not a chart built from the raw input.
  const err = item.result?.error;
  if (err) {
    return (
      <div className="frame" data-id={item.id} ref={ref}>
        <div className="fh"><span className="n">{c.title || tr('Chart')}</span></div>
        <div className="vmsg bad">{err}</div>
      </div>
    );
  }
  if (c.type === 'stat') {
    const v = c.series[0]?.values ?? [];
    const cols = Math.min(4, Math.max(1, v.length));
    return (
      <div className="frame" data-id={item.id} ref={ref}>
        {c.title ? <div className="fh"><span className="n">{c.title}</span><SendChart c={c} /><FxBtn label={c.title} /></div> : <div className="ub-acts"><SendChart c={c} /><FxBtn label={tr('Numbers')} /></div>}
        <div className={`stats s${cols}`} style={{ gridTemplateColumns: `repeat(${cols},150px)` }}>
          {v.map((x, i) => <div key={i}><b>{fmt(x, c.unit)}{c.unit && c.unit !== '%' ? <small className="u">{c.unit}</small> : null}</b><small>{c.labels[i] ?? ''}</small></div>)}
        </div>
      </div>
    );
  }
  const last = c.series[0]?.values.at(-1);
  const empty = !c.series.some((x) => x.values.length);
  return (
    <div className="frame" data-id={item.id} ref={ref}>
      <div className="fh">
        <span className="n">{c.title || tr('Chart')}</span>
        <Legend c={c} />
        {c.type === 'bar' ? c.unit && <span>{c.unit}</span> : last !== undefined && c.series.length === 1 && <span className="end">{fmt(last, c.unit)}</span>}
        {!empty && <SendChart c={c} />}
        <FxBtn label={c.title || tr('Chart')} />
      </div>
      {empty ? <div className="vmsg"><Pending text={tr('Drawing the chart…')} /></div> : c.type === 'bar' ? <BarChart c={c} room={room} play={play} /> : <LineChart c={c} play={play} room={room} />}
    </div>
  );
}

function Table({ item }: { item: RichItem }) {
  const t: TableSpec = (item.detail as Of<'table'>).table;
  const err = item.result?.error;
  if (err) {
    return (
      <div className="frame" data-id={item.id}>
        <div className="fh"><span className="n">{t.title || tr('Table')}</span></div>
        <div className="vmsg bad">{err}</div>
      </div>
    );
  }
  return <TableFrame t={t} id={item.id} />;
}

// ask_choice is gone; its calls in old transcripts show what was picked, read-only.
function Choice({ item }: { item: RichItem }) {
  const c: ChoiceSpec = (item.detail as Of<'choice'>).choice;
  const r = item.result;
  const label = typeof r?.choice === 'number' ? c.options[r.choice]?.label : null;
  return (
    <div className="say old" data-id={item.id}>
      {label ? trx('You picked {answer}.', { answer: <b className="pick">{label}</b> }) : r?.answer ? trx('You answered {answer}', { answer: <b className="pick">{r.answer}</b> }) : <>{c.question} <span className="pick-none">{tr('No answer was given.')}</span></>}
    </div>
  );
}

const tilde = (path: string, home: string) => (home && path.startsWith(`${home}/`) ? `~${path.slice(home.length)}` : path);

// show_image: the server checked and signed the file, so the picture comes with the result.
function Picture({ item }: { item: RichItem }) {
  const d = item.detail as Of<'picture'>;
  const home = useStore((s) => s.home);
  const r = item.result;
  const img = r?.images?.[0];
  const name = d.path.split('/').pop() || tr('Image');
  if (!r?.error && r?.images && r.images.length > 1) {
    const mixed = r.images.some((media) => media.kind);
    return <Gallery id={item.id} images={r.images} tool="show_image" title={d.caption || tr(mixed ? '{n} files' : '{n} images', { n: r.images.length })} />;
  }
  if (!r?.error && img?.kind === 'audio') {
    const title = d.caption || audioName(img.path);
    return (
      <div className="frame ig pic am-card" data-id={item.id}>
        <div className="fh"><span className="tool mono">show_image</span><span className="n" title={title}>{title}</span></div>
        <AudioMedia src={img.src} path={img.path} />
      </div>
    );
  }
  if (!r?.error && img && isPdf(img)) {
    return (
      <PdfWait fallback={<div className="frame ig pic pdfcard" data-id={item.id}><div className="vmsg"><Pending text={tr('Loading the PDF…')} /></div></div>}>
        <PdfCard id={item.id} src={img.src} path={img.path} tool="show_image" title={d.caption || name} />
      </PdfWait>
    );
  }
  if (!r?.error && img && isVideo(img)) return <VideoCard id={item.id} v={img} tool="show_image" title={d.caption || name} />;
  return (
    <div className="frame ig pic" data-id={item.id}>
      <div className="fh">
        <span className="tool mono">show_image</span>
        <span className="n" title={d.caption || d.path}>{d.caption || name}</span>
        {!r?.error && img && <span className="fh-acts"><CopyImageBtn src={img.src} className="fh-ic" /></span>}
      </div>
      {r?.error ? (
        <div className="vmsg bad">{r.error}</div>
      ) : img ? (
        <figure className="ig-grid">
          <ToolImage src={img.src} alt={d.caption || name} />
          <figcaption className="mono" title={img.path}>{tilde(img.path, home)}</figcaption>
        </figure>
      ) : (
        <div className="vmsg"><Pending text={tr('Loading the image…')} /></div>
      )}
    </div>
  );
}

// practice_open's row: reopens practice mode while the block runs; once it ends, one row per concept (the result's closing data).
function PracticeRow({ item }: { item: RichItem }) {
  const d = item.detail as Of<'practice'>;
  const sessionId = useSession();
  const view = useStore((s) => (sessionId ? s.practice[sessionId] : undefined));
  const mine = view?.blockId === d.blockId ? view : undefined;
  const rows = item.result?.practice?.rows ?? mine?.closing?.rows ?? [];
  const err = item.result?.error;
  const lang = mine?.lang || undefined;
  return (
    <div className="frame pr-card" data-id={item.id}>
      <div className="fh"><span className="tool mono">practice</span><span className="n">{d.topic}</span></div>
      {err ? (
        <div className="vmsg bad">{err}</div>
      ) : (
        <div className="pr-cbody">
          {rows.length > 0 ? (
            <ul className="pr-marks">
              {rows.map((r) => (
                <li key={r.concept} className="pr-crow">
                  <span className="pr-cname" lang={lang}>{r.title}</span>
                  <span className={`pr-mark ${r.mark}`}><span className="pr-sym" aria-hidden="true">{PRACTICE_MARKS[r.mark].sym}</span>{PRACTICE_MARKS[r.mark].label}</span>
                </li>
              ))}
            </ul>
          ) : (
            <ul className="pr-cchips">{d.concepts.map((c) => <li key={c.id} lang={lang}>{c.title}</li>)}</ul>
          )}
          {mine && mine.phase !== 'closed' && sessionId && (
            <button type="button" className="pr-pri" onClick={() => reopenPractice(sessionId)}>{tr('Back to practice')}</button>
          )}
        </div>
      )}
    </div>
  );
}

// practice_offer's chips: either opens practice mode at once in its wait state; the server sends the chat message.
function PracticeOffer({ item }: { item: RichItem }) {
  const d = item.detail as Of<'practice-offer'>;
  const sessionId = useSession();
  const busy = useStore((s) => {
    const v = sessionId ? s.practice[sessionId] : undefined;
    return !!v && v.phase !== 'closed';
  });
  const start = (check: boolean) => {
    if (!sessionId || busy) return;
    if (!send({ type: 'practice-start', sessionId, topic: d.topic, title: d.title, questions: d.questions, check })) return;
    startPracticeLocal(sessionId, {
      blockId: `local:${crypto.randomUUID()}`, topic: d.title, concepts: [{ id: d.concept, title: d.title }], lang: '', mode: check ? 'check' : 'practice',
      phase: 'waiting', dashes: Array.from({ length: d.questions }, (_, i) => ({ state: 'pending', current: i === 0 })), step: { n: 1, stage: null }, startedAt: Date.now(),
    });
    sent();
  };
  return (
    <div className="pr-offer" data-id={item.id} role="group" aria-label={d.title}>
      <button type="button" className="pr-chip pri" aria-disabled={busy || undefined} onClick={() => start(false)}>{tr(d.questions === 1 ? 'Practice this · {n} questions##singular' : 'Practice this · {n} questions', { n: d.questions })}</button>
      <button type="button" className="pr-chip" aria-disabled={busy || undefined} onClick={() => start(true)}>{tr('Check what I know')}</button>
    </div>
  );
}

export function Rich({ item }: { item: RichItem }) {
  if (item.replaced) return null;
  return item.dup ? <ShownBelow name={shownName(item)}>{card(item)}</ShownBelow> : card(item);
}

function card(item: RichItem) {
  switch (item.detail.kind) {
    case 'visual':
      return <Visual item={item} />;
    case 'replay':
      return <ReplayCard item={item} />;
    case 'chart':
      return <Chart item={item} />;
    case 'table':
      return <Table item={item} />;
    // Plans live only in the Work panel; no element, so the column gap stays even.
    case 'plan':
      return null;
    case 'choice':
      return <Choice item={item} />;
    case 'round':
      return <Round item={item} />;
    case 'image':
      return <ImageGen item={item} />;
    case 'picture':
      return <Picture item={item} />;
    case 'upload':
      return <UploadAsk item={item} />;
    case 'prototype':
      return <Prototype item={item} />;
    case 'checklist':
      return <Checklist item={item} />;
    case 'visual-mode':
      return <VisualMode item={item} />;
    case 'practice':
      return <PracticeRow item={item} />;
    case 'practice-offer':
      return <PracticeOffer item={item} />;
    case 'content-job':
      return <JobCard item={item} />;
    case 'review':
      return <ReviewCard item={item} />;
  }
}
