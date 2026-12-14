import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent as RPointerEvent } from 'react';
import { REVIEW_COMMENTS_MAX, ROUND_CANCELLED, type ContentRevisionView, type ReviewAnchor, type ReviewAnswer, type ReviewPick, type RichDetail } from '../../../server/protocol.ts';
import { tr } from '../i18n.ts';
import { useSession, useStore, type RichItem } from '../store.ts';
import { ExpandIcon, Pending, useEscape, XIcon } from '../bits.tsx';
import { watchNear } from '../near.ts';
import { WaveIcon } from '../AudioMedia.tsx';
import { tip } from '../Tip.ts';
import { enterFull, leaveFull } from '../fullscreen.ts';
import { autosizeRef } from '../autosize.ts';
import { stamp, useContent } from './state.ts';
import { ctSend } from './send.ts';

type Detail = Extract<RichDetail, { kind: 'review' }>;
type Pin = { id: string; assetId: string; revision: number; anchors: ReviewAnchor[]; text: string; at: number };
// chosen: the candidate's refOf, since two revisions of one asset can both be candidates. at: the slide shown.
type Draft = { chosen: string | null; pins: Pin[]; note: string; at: number };
type Box = { x: number; y: number; w: number; h: number };
type AddPin = (anchors: ReviewAnchor[]) => void;

// Unsent work survives the row unmounting (the conversation mounts a window of rows); oldest first past the cap.
const drafts = new Map<string, Draft>();
// Answers sent from this page, shown read-only until the result carries its own copy.
const sentAnswers = new Map<string, ReviewAnswer | null>();
const KEEP_MAX = 20;
const keep = <T,>(m: Map<string, T>, id: string, v: T) => {
  m.delete(id);
  m.set(id, v);
  if (m.size > KEEP_MAX) m.delete(m.keys().next().value!);
};
// With no result by then, the answer is taken as lost and the card opens again.
const SENT_WAIT_MS = 60_000;
// A drag shorter than this many pixels is a click and drops a point.
const DRAG_PX = 5;
// A paused frame shows the pins made within one frame of it.
const FRAME_S = 1 / 24;
const AudioPlayer = lazy(() => import('../AudioPlayer.tsx'));

const clamp = (v: number) => Math.round(Math.max(0, Math.min(1, v)) * 10_000) / 10_000;
const pct = (v: number) => `${Math.round(v * 100)}%`;
// Timeline positions need finer steps than whole percents.
const along = (v: number) => `${(Math.max(0, Math.min(1, v)) * 100).toFixed(3)}%`;

const icon = (d: string) => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={d} /></svg>
);
const RANGE_ICON = icon('M4.5 3H2.5v10h2M11.5 3h2v10h-2M5.5 8h5');
const COMMENT_ICON = icon('M2.5 3.5h11v7H7l-3 2.5v-2.5H2.5zM8 5.2v3.6M6.2 7h3.6');
const PREV_ICON = icon('M10 3.5 5.5 8l4.5 4.5');
const NEXT_ICON = icon('M6 3.5 10.5 8 6 12.5');
const cancelled = (e: string) => e === ROUND_CANCELLED || /interrupt/i.test(e);
const nameOf = (c: ContentRevisionView) => c.path.split('/').pop() || c.id;
const refOf = (c: { id: string; revision: number }) => `${c.id}:${c.revision}`;
const letter = (i: number) => String.fromCharCode(65 + Math.max(0, i));
// Older picks name the asset only, so any revision of it matches.
const pickedRef = (cands: ContentRevisionView[], pick?: ReviewPick) => {
  const c = pick && cands.find((c) => c.id === pick.chosen && (pick.chosenRevision === undefined || c.revision === pick.chosenRevision));
  return c ? refOf(c) : null;
};
// Arrow keys page the slides unless a field or a slider (seek bars, range edges) has them.
const ownsArrows = (t: EventTarget) => t instanceof Element && !!t.closest('input, textarea, select, [role=slider], [contenteditable=true]');

// What the server accepts (content/reviews.ts): at most two anchors, whole non-negative times, spans that end after they start.
// Checked where a comment is made and again on send, so one bad anchor never blocks the whole review.
const whole = (n: number) => Number.isInteger(n) && n >= 0;
function anchorsOk(anchors: ReviewAnchor[]) {
  return anchors.length > 0 && anchors.length <= 2 && anchors.every((a) => a.kind === 'time' ? whole(a.ptsUs)
    : a.kind === 'time-range' ? whole(a.startUs) && whole(a.endUs) && a.endUs > a.startUs
    : a.kind === 'range' ? whole(a.startSample) && whole(a.endSample) && a.endSample > a.startSample && whole(a.sampleRate) && a.sampleRate > 0
    : a.x >= 0 && a.x <= 1 && a.y >= 0 && a.y <= 1);
}

export function anchorText(a: ReviewAnchor) {
  if (a.kind === 'time') return stamp(a.ptsUs / 1e6);
  if (a.kind === 'range') return `${stamp(a.startSample / a.sampleRate)}–${stamp(a.endSample / a.sampleRate)}`;
  if (a.kind === 'time-range') return `${stamp(a.startUs / 1e6)}–${stamp(a.endUs / 1e6)}`;
  return a.w !== undefined && a.h !== undefined ? tr('{w}×{h} at {x}, {y}', { w: pct(a.w), h: pct(a.h), x: pct(a.x), y: pct(a.y) }) : `${pct(a.x)}, ${pct(a.y)}`;
}

// Pointer on a picture or a paused frame: a click drops a point, a drag draws a region. Vertical touch drags still scroll.
// begin: a token taken at press time and handed to onDone, so the owner can tell the frame changed meanwhile.
function usePointPicker(onDone: (box: Box | { x: number; y: number }, token: number) => void, enabled: boolean, begin: () => number = () => 0) {
  const drag = useRef<{ x: number; y: number; left: number; top: number; width: number; height: number; token: number } | null>(null);
  const [rubber, setRubber] = useState<Box | null>(null);
  const norm = (e: { clientX: number; clientY: number }, d: NonNullable<typeof drag.current>) => ({ x: clamp((e.clientX - d.left) / d.width), y: clamp((e.clientY - d.top) / d.height) });
  const boxOf = (a: { x: number; y: number }, b: { x: number; y: number }): Box => ({ x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: clamp(Math.abs(a.x - b.x)), h: clamp(Math.abs(a.y - b.y)) });
  const onPointerDown = (e: RPointerEvent<HTMLElement>) => {
    if (!enabled || !e.isPrimary || e.button !== 0) return;
    const r = e.currentTarget.getBoundingClientRect();
    if (!r.width || !r.height) return;
    drag.current = { x: e.clientX, y: e.clientY, left: r.left, top: r.top, width: r.width, height: r.height, token: begin() };
    e.currentTarget.setPointerCapture(e.pointerId);
  };
  const onPointerMove = (e: RPointerEvent<HTMLElement>) => {
    const d = drag.current;
    if (!d || !e.isPrimary) return;
    if (Math.hypot(e.clientX - d.x, e.clientY - d.y) < DRAG_PX) return setRubber(null);
    setRubber(boxOf(norm({ clientX: d.x, clientY: d.y }, d), norm(e, d)));
  };
  const onPointerUp = (e: RPointerEvent<HTMLElement>) => {
    const d = drag.current;
    if (!d || !e.isPrimary) return;
    drag.current = null;
    setRubber(null);
    const start = norm({ clientX: d.x, clientY: d.y }, d);
    const end = norm(e, d);
    const box = boxOf(start, end);
    onDone(Math.hypot(e.clientX - d.x, e.clientY - d.y) >= DRAG_PX && box.w > 0 && box.h > 0 ? box : end, d.token);
  };
  const onPointerCancel = () => {
    drag.current = null;
    setRubber(null);
  };
  return { rubber, handlers: { onPointerDown, onPointerMove, onPointerUp, onPointerCancel } };
}

const pointOf = (b: Box | { x: number; y: number }): ReviewAnchor => ('w' in b ? { kind: 'point', x: b.x, y: b.y, w: b.w, h: b.h } : { kind: 'point', x: b.x, y: b.y });

// Numbered markers for the point anchors of the given pins.
function Marks({ pins, numbers }: { pins: Pin[]; numbers: Map<string, number> }) {
  return (
    <>
      {pins.flatMap((p) => p.anchors.filter((a) => a.kind === 'point').map((a, i) => (
        a.kind === 'point' && a.w !== undefined && a.h !== undefined ? (
          <span key={`${p.id}${i}`} className="ct-region" style={{ left: pct(a.x), top: pct(a.y), width: pct(a.w), height: pct(a.h) }}><b>{numbers.get(p.id)}</b></span>
        ) : a.kind === 'point' ? (
          <span key={`${p.id}${i}`} className="ct-dot" style={{ left: pct(a.x), top: pct(a.y) }}>{numbers.get(p.id)}</span>
        ) : null
      )))}
    </>
  );
}

// The image box is the picture itself (width 100%, natural height), so the layer covers the whole stage.
// .ct-fit letterboxes the stage at its ratio (--r) in full screen; inline it is a plain block.
function ReviewImage({ c, pins, numbers, onAdd, readOnly }: { c: ContentRevisionView; pins: Pin[]; numbers: Map<string, number>; onAdd: AddPin; readOnly: boolean }) {
  const { rubber, handlers } = usePointPicker((b) => onAdd([pointOf(b)]), !readOnly);
  const [learned, setLearned] = useState<number | null>(null);
  const ratio = c.width && c.height ? c.width / c.height : learned ?? 1;
  return (
    <div className="ct-fit">
      <div className={`ct-stage${readOnly ? '' : ' pick'}`} style={{ '--r': ratio } as CSSProperties}>
        <img
          src={c.url} alt={nameOf(c)} loading="lazy" decoding="async" draggable={false}
          onLoad={(e) => !(c.width && c.height) && e.currentTarget.naturalHeight && setLearned(e.currentTarget.naturalWidth / e.currentTarget.naturalHeight)}
        />
        <span className="ct-layer" {...handlers}>
          <Marks pins={pins} numbers={numbers} />
          {rubber && <span className="ct-region live" style={{ left: pct(rubber.x), top: pct(rubber.y), width: pct(rubber.w), height: pct(rubber.h) }} />}
        </span>
      </div>
    </div>
  );
}

// Where object-fit: contain paints a picture of ratio pic inside a box of ratio box, as fractions of the box.
function contained(box: number, pic: number) {
  if (pic < box) {
    const w = pic / box;
    return { left: pct((1 - w) / 2), top: '0%', width: pct(w), height: '100%' };
  }
  const h = box / pic;
  return { left: '0%', top: pct((1 - h) / 2), width: '100%', height: pct(h) };
}

// A seek that never shows its frame (no frame callback) still ends the wait after this long.
const SEEK_SETTLE_MS = 300;

// ok: both ends are times of frames the clip showed; a band still being dragged or snapped is not.
type Band = { start: number; end: number; ok: boolean };
type Edge = 'start' | 'end';
// An edge waiting for its seek to show a frame. step: how many frames it moved off the other end after landing on the same frame.
type Snap = { edge: Edge; step: number };
const NEIGHBOUR_TRIES = 4;

function ReviewVideo({ c, pins, numbers, onAdd, readOnly }: { c: ContentRevisionView; pins: Pin[]; numbers: Map<string, number>; onAdd: AddPin; readOnly: boolean }) {
  const vid = useRef<HTMLVideoElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  // mediaTime of the frame on screen, from the frame callback; currentTime can run ahead of it while seeking.
  const shown = useRef<number | null>(null);
  // The shortest gap between presented frames seen while playing: one frame of this clip.
  const frameGap = useRef<number | null>(null);
  // Band edges waiting for a seek to show their frame, so each takes that frame's own time.
  const snaps = useRef<Snap[]>([]);
  const bandRef = useRef<Band | null>(null);
  // The last band whose ends were both confirmed; a cancelled or failed change goes back to it.
  const valid = useRef<Band | null>(null);
  const drag = useRef<{ edge: Edge | null; x: number; left: number; width: number; from: number } | null>(null);
  const scrubFrame = useRef(0);
  const scrubTo = useRef(0);
  const seekGen = useRef(0);
  const settledGen = useRef(0);
  const [playing, setPlaying] = useState(false);
  const [seeking, setSeeking] = useState(false);
  const [natural, setNatural] = useState<number | null>(null);
  const [t, setT] = useState(0);
  const [d, setD] = useState((c.durationMs ?? 0) / 1000);
  const [ranging, setRanging] = useState(false);
  const [band, setBandState] = useState<Band | null>(null);
  const frame = () => frameGap.current ?? FRAME_S;
  const now = () => Math.round((shown.current ?? vid.current?.currentTime ?? t) * 1e6);
  const setBand = (b: Band | null) => {
    bandRef.current = b;
    if (b?.ok) valid.current = b;
    setBandState(b);
  };
  const restoreBand = () => {
    snaps.current = [];
    setBand(valid.current);
  };
  const endRange = () => {
    snaps.current = [];
    valid.current = null;
    setBand(null);
    setRanging(false);
  };
  const rangeAnchor = (b: Band): ReviewAnchor => ({ kind: 'time-range', startUs: Math.round(b.start * 1e6), endUs: Math.round(b.end * 1e6) });
  // The one place a comment is made. It refuses while a seek is landing or after the frame changed since gen (a region's press).
  // A point keeps its own frame's time; the Comment button covers a confirmed band, or the frame on screen.
  const comment = (point?: ReviewAnchor, gen = seekGen.current) => {
    const el = vid.current;
    if (!el || !el.paused || gen !== seekGen.current || settledGen.current !== gen) return;
    if (point) return onAdd([{ kind: 'time', ptsUs: now() }, point]);
    const b = bandRef.current;
    if (!b) return onAdd([{ kind: 'time', ptsUs: now() }]);
    const a = rangeAnchor(b);
    if (!b.ok || a.kind !== 'time-range' || a.endUs <= a.startUs) return;
    onAdd([a]);
    endRange();
  };
  const { rubber, handlers } = usePointPicker((b, gen) => comment(pointOf(b), gen), !readOnly && !playing && !seeking && natural !== null, () => seekGen.current);
  useEscape(ranging, endRange);
  useEffect(() => () => {
    vid.current?.pause();
    cancelAnimationFrame(scrubFrame.current);
  }, []);
  // While playing, each presented frame records its time, so a pause pins the frame actually shown.
  useEffect(() => {
    const el = vid.current;
    if (!playing || !el || !('requestVideoFrameCallback' in el)) return;
    let id = 0;
    let last = -1;
    const onFrame = (_: number, m: VideoFrameCallbackMetadata) => {
      const gap = m.mediaTime - last;
      if (last >= 0 && gap > 0.002 && gap < (frameGap.current ?? Infinity)) frameGap.current = gap;
      last = m.mediaTime;
      shown.current = m.mediaTime;
      id = el.requestVideoFrameCallback(onFrame);
    };
    id = el.requestVideoFrameCallback(onFrame);
    return () => el.cancelVideoFrameCallback(id);
  }, [playing]);
  // A seek landed on the frame at time: a waiting band edge takes it, then the next waiting edge seeks.
  // Ends that land on one frame move the edge to a neighbouring frame (back from the start at the clip's end) and confirm it again.
  // sure: the time came from a shown frame, not from currentTime after the wait ran out.
  const settle = (time: number, sure: boolean) => {
    shown.current = time;
    setSeeking(false);
    const job = snaps.current.shift();
    const b = bandRef.current;
    if (!job || !b) return;
    if (!sure) return restoreBand();
    const next: Band = { ...b, [job.edge]: time, ok: false };
    const after = snaps.current[0];
    if (after) {
      setBand(next);
      return seek(next[after.edge]);
    }
    if (next.end > next.start) return setBand({ ...next, ok: true });
    const step = job.step + 1;
    if (step > NEIGHBOUR_TRIES) return restoreBand();
    const forward = next.start + step * frame();
    const back = next.end - step * frame();
    const edge: Edge = job.edge === 'end' ? (forward <= d ? 'end' : 'start') : (back >= 0 ? 'start' : 'end');
    if ((edge === 'end' && forward > d) || (edge === 'start' && back < 0)) return restoreBand();
    snaps.current = [{ edge, step }];
    setBand(next);
    seek(edge === 'end' ? forward : back);
  };
  // Each seek settles once: from its frame callback, or from currentTime when no frame shows in time.
  const settleOnce = (gen: number, time: number, sure: boolean) => {
    if (gen !== seekGen.current || settledGen.current === gen) return;
    settledGen.current = gen;
    settle(time, sure);
  };
  // Without frame callbacks currentTime is the best there is; with them, a timeout means no frame showed.
  const onSeeked = (el: HTMLVideoElement) => {
    setT(el.currentTime);
    const gen = seekGen.current;
    if (typeof el.requestVideoFrameCallback !== 'function') return settleOnce(gen, el.currentTime, true);
    setTimeout(() => settleOnce(gen, el.currentTime, false), SEEK_SETTLE_MS);
  };
  const toggle = () => {
    const el = vid.current;
    if (!el) return;
    if (el.paused) void el.play().catch(() => {});
    else el.pause();
  };
  // The frame callback is asked for with the seek: a paused clip presents the sought frame before seeked fires.
  const seek = (s: number) => {
    const el = vid.current;
    if (!el) return;
    // Comments wait from here until the frame lands (comment() checks the generation too).
    const gen = ++seekGen.current;
    shown.current = null;
    setSeeking(true);
    el.currentTime = Math.max(0, Math.min(d || el.duration || 0, s));
    setT(el.currentTime);
    if (typeof el.requestVideoFrameCallback !== 'function') return;
    el.requestVideoFrameCallback((_, m) => settleOnce(gen, m.mediaTime, true));
  };
  // Dragging previews the frame under the pointer, one seek per animation frame.
  const scrub = (s: number) => {
    scrubTo.current = s;
    if (scrubFrame.current) return;
    scrubFrame.current = requestAnimationFrame(() => {
      scrubFrame.current = 0;
      seek(scrubTo.current);
    });
  };
  // Seeks the waiting edges one at a time; the edge the pointer let go of goes last, so its frame stays on screen.
  const snapEdges = (edges: Edge[]) => {
    cancelAnimationFrame(scrubFrame.current);
    scrubFrame.current = 0;
    const b = bandRef.current;
    if (!b || !edges[0]) return;
    snaps.current = edges.map((edge) => ({ edge, step: 0 }));
    setBand({ ...b, ok: false });
    seek(b[edges[0]]);
  };
  const timeAt = (x: number, g: { left: number; width: number }) => Math.max(0, Math.min(1, (x - g.left) / g.width)) * d;
  // A provisional band while an edge moves: inside the clip and in order. settle() gives both ends their frame times.
  const moveEdge = (b: Band, edge: Edge, v: number): Band => (edge === 'start'
    ? { start: Math.max(0, Math.min(v, b.end)), end: b.end, ok: false }
    : { start: b.start, end: Math.min(d, Math.max(v, b.start)), ok: false });
  const onDragStart = (e: RPointerEvent<HTMLElement>, edge: Edge | null) => {
    const r = bar.current?.getBoundingClientRect();
    if (!e.isPrimary || e.button !== 0 || !d || !r?.width || (edge && !bandRef.current)) return;
    e.stopPropagation();
    vid.current?.pause();
    snaps.current = [];
    drag.current = { edge, x: e.clientX, left: r.left, width: r.width, from: edge ? bandRef.current![edge] : timeAt(e.clientX, r) };
    e.currentTarget.setPointerCapture(e.pointerId);
  };
  const onDragMove = (e: RPointerEvent<HTMLElement>) => {
    const g = drag.current;
    if (!g || !e.isPrimary) return;
    const to = timeAt(e.clientX, g);
    if (g.edge) setBand(moveEdge(bandRef.current!, g.edge, to));
    else if (Math.abs(e.clientX - g.x) >= DRAG_PX) setBand({ start: Math.min(g.from, to), end: Math.max(g.from, to), ok: false });
    else return;
    scrub(to);
  };
  const onDragEnd = (e: RPointerEvent<HTMLElement>) => {
    const g = drag.current;
    if (!g || !e.isPrimary) return;
    drag.current = null;
    const to = timeAt(e.clientX, g);
    // A press without a drag seeks, as outside range mode.
    if (!g.edge && Math.abs(e.clientX - g.x) < DRAG_PX) return seek(to);
    if (!bandRef.current) return;
    const moved: Edge = g.edge ?? (to >= g.from ? 'end' : 'start');
    snapEdges(g.edge ? [moved] : [moved === 'end' ? 'start' : 'end', moved]);
  };
  // The browser took the pointer (pointercancel, lost capture): the band goes back to its last confirmed state.
  // A normal release clears drag first, so the lostpointercapture that follows it does nothing.
  const onDragCancel = () => {
    if (!drag.current) return;
    drag.current = null;
    cancelAnimationFrame(scrubFrame.current);
    scrubFrame.current = 0;
    restoreBand();
  };
  // Arrow keys move a focused edge by one frame.
  const onEdgeKey = (e: KeyboardEvent<HTMLElement>, edge: Edge) => {
    const b = bandRef.current;
    if (!b || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return;
    e.preventDefault();
    e.stopPropagation();
    setBand(moveEdge(b, edge, b[edge] + (e.key === 'ArrowRight' ? 1 : -1) * frame()));
    snapEdges([edge]);
  };
  const toggleRange = () => {
    if (ranging) return endRange();
    vid.current?.pause();
    setRanging(true);
  };
  // Points and regions show on their own frame only.
  const here = playing ? [] : pins.filter((p) => p.anchors.some((a) => a.kind === 'time' && Math.abs(a.ptsUs / 1e6 - t) < FRAME_S));
  // The stage keeps the card's box ratio; the layer sits where the frame is painted, so the bars take no pins.
  const ratio = c.width && c.height ? c.width / c.height : 16 / 9;
  const layer = natural ? contained(ratio, natural) : null;
  const playLabel = tr(playing ? 'Pause' : 'Play');
  const picking = !readOnly && !playing && !seeking && !!layer;
  const commentLabel = band ? tr('Comment on range') : tr('Comment at {time}', { time: stamp(t) });
  return (
    <div className="ct-vid">
      <div className="ct-fit">
      <div className={`ct-stage${picking ? ' pick' : ''}`} style={{ '--r': ratio } as CSSProperties} onClick={playing ? toggle : undefined}>
        <video
          ref={vid} src={c.url} preload="metadata" playsInline
          onLoadedMetadata={(e) => {
            const el = e.currentTarget;
            if (Number.isFinite(el.duration)) setD(el.duration);
            if (el.videoWidth && el.videoHeight) setNatural(el.videoWidth / el.videoHeight);
          }}
          onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)} onEnded={() => setPlaying(false)}
          onTimeUpdate={(e) => setT(e.currentTarget.currentTime)}
          onSeeked={(e) => onSeeked(e.currentTarget)}
        />
        {layer && (
          <span className="ct-layer" style={layer} {...handlers}>
            <Marks pins={here} numbers={numbers} />
            {rubber && <span className="ct-region live" style={{ left: pct(rubber.x), top: pct(rubber.y), width: pct(rubber.w), height: pct(rubber.h) }} />}
          </span>
        )}
      </div>
      </div>
      <div className="vp-ctl ct-vctl">
        <button type="button" className={`vp-ic main${playing ? '' : ' play'}`} {...tip(playLabel)} onClick={toggle}>
          {playing
            ? <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="currentColor"><path d="M4 3h3v10H4zm5 0h3v10H9z" /></svg>
            : <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="currentColor"><path d="m5 3 8 5-8 5z" /></svg>}
        </button>
        {/* Stays one width: a wider band label would wrap the bar to a new line under the pointer mid-drag. */}
        <span className="vp-time mono">{stamp(t)}</span>
        <div ref={bar} className={`vp-bar${ranging ? ' ranging' : ''}`} style={{ '--p': d > 0 ? Math.min(1, t / d) : 0 } as CSSProperties}>
          <i className="vp-fill" />
          <i className="vp-knob"><b /></i>
          {d > 0 && pins.flatMap((p) => p.anchors.map((a, i) => {
            const n = numbers.get(p.id) ?? '';
            const go = (s: number) => () => {
              vid.current?.pause();
              seek(s);
            };
            if (a.kind === 'time') {
              return <button key={`${p.id}${i}`} type="button" className="ct-tick" style={{ left: along(a.ptsUs / 1e6 / d) }} {...tip(tr('Comment {n}', { n }))} onClick={go(a.ptsUs / 1e6)}>{n}</button>;
            }
            if (a.kind !== 'time-range') return null;
            return (
              <button
                key={`${p.id}${i}`} type="button" className="ct-span" style={{ left: along(a.startUs / 1e6 / d), width: along((a.endUs - a.startUs) / 1e6 / d) }}
                {...tip(tr('Comment {n}', { n }))} onClick={go(a.startUs / 1e6)}
              >
                <b>{n}</b>
              </button>
            );
          }))}
          <input type="range" min={0} max={d || 1} step="any" value={t} disabled={!d} aria-label={tr('Position')} aria-valuetext={stamp(t)} onChange={(e) => seek(Number(e.currentTarget.value))} />
          {ranging && (
            <span className="ct-pad" onPointerDown={(e) => onDragStart(e, null)} onPointerMove={onDragMove} onPointerUp={onDragEnd} onPointerCancel={onDragCancel} onLostPointerCapture={onDragCancel} />
          )}
          {ranging && band && d > 0 && (
            <>
              <span className="ct-band" style={{ left: along(band.start / d), width: along((band.end - band.start) / d) }} />
              {(['start', 'end'] as const).map((edge) => (
                <span
                  key={edge} className={`ct-h ${edge}`} style={{ left: along(band[edge] / d) }} tabIndex={0} role="slider"
                  aria-label={tr(edge === 'start' ? 'Range start' : 'Range end')} aria-valuemin={0} aria-valuemax={d} aria-valuenow={band[edge]} aria-valuetext={stamp(band[edge])}
                  data-tooltip={stamp(band[edge])}
                  onPointerDown={(e) => onDragStart(e, edge)} onPointerMove={onDragMove} onPointerUp={onDragEnd} onPointerCancel={onDragCancel} onLostPointerCapture={onDragCancel}
                  onKeyDown={(e) => onEdgeKey(e, edge)}
                />
              ))}
            </>
          )}
        </div>
        {!readOnly && (
          <>
            <button type="button" className="vp-ic" aria-pressed={ranging} disabled={!d} {...tip(tr('Select range'))} onClick={toggleRange}>{RANGE_ICON}</button>
            <button
              type="button" className="vp-ic ct-at" disabled={seeking || (!!band && !band.ok)} {...tip(commentLabel)}
              onClick={() => {
                vid.current?.pause();
                comment();
              }}
            >
              {COMMENT_ICON}
            </button>
          </>
        )}
      </div>
    </div>
  );
}

// The app's own audio player (waveform, range drag); its range comment becomes this card's pin.
function ReviewAudio({ c, pins, numbers, onAdd, readOnly }: { c: ContentRevisionView; pins: Pin[]; numbers: Map<string, number>; onAdd: AddPin; readOnly: boolean }) {
  const root = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);
  useEffect(() => {
    const el = root.current;
    if (near || !el) return;
    return watchNear(el, () => setNear(true), '200px 0px');
  }, [near]);
  const marks = pins.flatMap((p) => p.anchors.flatMap((a, i) => (a.kind === 'range'
    ? [{ key: `${p.id}${i}`, start: a.startSample / a.sampleRate, end: a.endSample / a.sampleRate, n: numbers.get(p.id) ?? 0 }] : [])));
  const wait = <div className="am-wait"><WaveIcon /><span>{tr('Loading audio…')}</span></div>;
  return (
    <div ref={root} className="am-media ct-aud">
      {near ? (
        <Suspense fallback={wait}>
          <AudioPlayer key={c.url} src={c.url} name={nameOf(c)} onAnchor={readOnly ? null : (a) => onAdd([a])} marks={marks} />
        </Suspense>
      ) : wait}
    </div>
  );
}

// The one candidate on screen. Choosing it is the approval, so the button carries words, not just a ring.
function Candidate({ c, i, pick, chosen, onChoose, pins, numbers, onAdd, readOnly, full, onFull }: {
  c: ContentRevisionView; i: number; pick: boolean; chosen: boolean; onChoose: () => void;
  pins: Pin[]; numbers: Map<string, number>; onAdd: AddPin; readOnly: boolean; full: boolean; onFull: () => void;
}) {
  const Media = c.kind === 'video' ? ReviewVideo : c.kind === 'audio' ? ReviewAudio : ReviewImage;
  const label = letter(i);
  // Saved files are named r<n>.<ext>, so the asset's title says more when the asset list has it.
  const title = useContent((s) => s.byId[c.id]?.title) ?? nameOf(c);
  return (
    <figure className="ct-cand" data-chosen={chosen || undefined} data-kind={c.kind}>
      <Media c={c} pins={pins} numbers={numbers} onAdd={onAdd} readOnly={readOnly} />
      <figcaption>
        <b className="ct-letter" aria-hidden="true">{label}</b>
        <span className="ct-cname" title={c.path}>{title}</span>
        <span className="mono ct-rv">r{c.revision}</span>
        <button type="button" className="vp-ic ct-full" {...tip(tr(full ? 'Exit full screen' : 'Full screen'))} onClick={onFull}><ExpandIcon out={full} /></button>
        {pick && (readOnly ? chosen && <span className="ct-picked">{tr('Chosen')}</span> : (
          <button type="button" aria-pressed={chosen} className="ct-pick" onClick={onChoose}>
            <i aria-hidden="true" />
            {tr(chosen ? 'Chosen' : 'Choose {name}', { name: label })}
          </button>
        ))}
      </figcaption>
    </figure>
  );
}

// One slide at a time: steps, a letter per candidate (the chosen one filled) and the position.
function SlideNav({ cands, at, chosen, onGo }: { cands: ContentRevisionView[]; at: number; chosen: string | null; onGo: (i: number) => void }) {
  return (
    <div className="ct-nav">
      <button type="button" className="vp-ic ct-step" disabled={at <= 0} {...tip(tr('Previous'))} onClick={() => onGo(at - 1)}>{PREV_ICON}</button>
      <span className="ct-tabs">
        {cands.map((c, i) => {
          const picked = chosen === refOf(c);
          return (
            <button
              key={refOf(c)} type="button" className="ct-tab" aria-current={i === at || undefined} data-chosen={picked || undefined}
              {...tip(picked ? tr('{name}, chosen', { name: letter(i) }) : letter(i))} onClick={() => onGo(i)}
            >
              {letter(i)}
            </button>
          );
        })}
      </span>
      <button type="button" className="vp-ic ct-step" disabled={at >= cands.length - 1} {...tip(tr('Next'))} onClick={() => onGo(at + 1)}>{NEXT_ICON}</button>
      <span className="ct-pos mono">{at + 1} / {cands.length}</span>
    </div>
  );
}

// Full screen shows the whole card large: the slide, its steps, the comments, note and send row stay at hand.
// Where native full screen is refused, the same card element moves into a modal layer on body (out of the masked
// conversation, videos and drafts untouched), the app behind goes inert, and focus goes back where it was on exit.
function useCardFull(root: { current: HTMLDivElement | null }) {
  const [full, setFull] = useState(false);
  const [layer, setLayer] = useState(false);
  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const on = () => document.fullscreenElement !== el && setFull(false);
    el.addEventListener('fullscreenchange', on);
    return () => el.removeEventListener('fullscreenchange', on);
  }, [root]);
  useLayoutEffect(() => {
    const el = root.current;
    const home = el?.parentNode;
    if (!layer || !el || !home) return;
    const next = el.nextSibling;
    const focus = document.activeElement;
    const over = document.createElement('div');
    over.className = 'ct-over';
    over.setAttribute('role', 'dialog');
    over.setAttribute('aria-modal', 'true');
    document.body.append(over);
    over.append(el);
    const app = document.getElementById('root');
    if (app) app.inert = true;
    const trigger = el.querySelector<HTMLElement>('.ct-full');
    trigger?.focus();
    // Runs before React removes the card too, so the element is back home by then.
    return () => {
      if (app) app.inert = false;
      home.insertBefore(el, next?.parentNode === home ? next : null);
      over.remove();
      // After the commit: React puts focus back on the element it saw focused before committing.
      const to = focus instanceof HTMLElement && focus !== document.body ? focus : trigger;
      queueMicrotask(() => to?.isConnected && to.focus());
    };
  }, [layer, root]);
  const exit = () => {
    leaveFull();
    setLayer(false);
    setFull(false);
  };
  useEscape(full, exit);
  const toggle = () => {
    if (full) return exit();
    setFull(true);
    if (root.current) enterFull(root.current, () => setLayer(true));
  };
  return { full, toggle };
}

// content_review: the words under review, then the candidates as slides; choose one (that is the approval), pin optional
// comments on pictures, frames, times and audio ranges, then send. Cancel asks once more, so a stray click keeps the work.
export function ReviewCard({ item }: { item: RichItem }) {
  const d = item.detail as Detail;
  const sessionId = useSession();
  const [draft, setDraftState] = useState<Draft>(() => drafts.get(item.id) ?? { chosen: null, pins: [], note: '', at: 0 });
  const [fresh, setFresh] = useState<string | null>(null);
  const [waiting, setWaiting] = useState(() => sentAnswers.has(item.id) && !item.result);
  const [problem, setProblem] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  // The read-only card's slide; it opens on the chosen candidate.
  const [shown, setShown] = useState<number | null>(null);
  const result = item.result;
  const root = useRef<HTMLDivElement>(null);
  const { full: big, toggle: toggleBig } = useCardFull(root);
  const bigClass = big ? ' big' : '';

  useEffect(() => {
    if (!waiting || result) return;
    const release = (why: string) => {
      sentAnswers.delete(item.id);
      setWaiting(false);
      setProblem(why);
    };
    if (!useStore.getState().connected) return release(tr('Connection lost. Try again.'));
    const timer = setTimeout(() => release(tr('No answer from the server. Try again.')), SENT_WAIT_MS);
    const off = useStore.subscribe((s, old) => old.connected && !s.connected && release(tr('Connection lost. Try again.')));
    return () => {
      clearTimeout(timer);
      off();
    };
  }, [waiting, result, item.id]);

  const setDraft = (next: Draft) => {
    setDraftState(next);
    keep(drafts, item.id, next);
  };
  const numbers = (pins: Pin[]) => new Map(pins.map((p, i) => [p.id, i + 1]));
  const cands = d.review.candidates;
  const indexOf = (p: Pin) => cands.findIndex((c) => c.id === p.assetId && c.revision === p.revision);
  // Paging keeps focus in the card (the old slide's button leaves with it), so the arrows keep working.
  const page = (to: number, current: number, set: (i: number) => void) => {
    const next = Math.max(0, Math.min(cands.length - 1, to));
    if (next === current) return;
    const inside = !!root.current?.contains(document.activeElement);
    set(next);
    if (inside) requestAnimationFrame(() => !root.current?.contains(document.activeElement) && root.current?.focus({ preventScroll: true }));
  };
  const keys = (current: number, set: (i: number) => void) => (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || ownsArrows(e.target) || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return;
    e.preventDefault();
    page(current + (e.key === 'ArrowRight' ? 1 : -1), current, set);
  };
  const words = d.review.text && <div className="ct-text">{d.review.text}</div>;

  if (result) {
    const got = result.review;
    const answer = got !== undefined ? got : sentAnswers.get(item.id);
    const none = !answer || (result.error && cancelled(result.error));
    const pins: Pin[] = (answer?.comments ?? []).map((m) => ({ id: m.id, assetId: m.assetId, revision: m.revision, anchors: m.anchors, text: m.text, at: m.at }));
    const nums = numbers(pins);
    const chosen = pickedRef(cands, answer?.pick);
    const at = Math.min(cands.length - 1, shown ?? Math.max(0, cands.findIndex((c) => refOf(c) === chosen)));
    const c = cands[at];
    const go = (i: number) => page(i, at, setShown);
    return (
      <div ref={root} tabIndex={-1} onKeyDown={keys(at, setShown)} className={`frame ct-review done${bigClass}`} data-id={item.id}>
        <div className="fh">
          <span className="tool mono">content_review</span>
          <span className="n" title={d.review.title}>{d.review.title}</span>
          <span className="end">{none ? <span className="pick-none">{tr('No answer sent')}</span> : tr(pins.length === 1 ? 'Sent · {n} comment' : 'Sent · {n} comments', { n: pins.length })}</span>
        </div>
        {result.error && !cancelled(result.error) && <div className="vmsg bad">{result.error}</div>}
        {!none && (
          <>
            {words}
            {c && (
              <div className="ct-slides">
                {cands.length > 1 && <SlideNav cands={cands} at={at} chosen={chosen} onGo={go} />}
                <Candidate
                  key={refOf(c)} c={c} i={at} pick={d.review.pick} chosen={chosen === refOf(c)}
                  onChoose={() => {}} pins={pins.filter((p) => indexOf(p) === at)} numbers={nums} onAdd={() => {}} readOnly
                  full={big} onFull={toggleBig}
                />
              </div>
            )}
            {(pins.length > 0 || answer?.note) && (
              <ol className="ct-pins ro">
                {pins.map((p) => (
                  <li key={p.id}>
                    <span className="ct-num">{nums.get(p.id)}</span>
                    <button type="button" className="ct-where mono" onClick={() => go(indexOf(p))}>{letter(indexOf(p))} · {p.anchors.map(anchorText).join(' · ')}</button>
                    <span className="ct-ptext">{p.text}</span>
                  </li>
                ))}
                {answer?.note && <li className="ct-note-ro"><span className="ct-ptext">{answer.note}</span></li>}
              </ol>
            )}
          </>
        )}
      </div>
    );
  }

  const at = Math.max(0, Math.min(cands.length - 1, draft.at));
  const setAt = (i: number) => setDraft({ ...draft, at: i });
  const go = (i: number) => page(i, at, setAt);
  const nums = numbers(draft.pins);
  const full = draft.pins.length >= REVIEW_COMMENTS_MAX;
  const add = (c: ContentRevisionView) => (anchors: ReviewAnchor[]) => {
    if (full || waiting || !anchorsOk(anchors)) return;
    const pin: Pin = { id: crypto.randomUUID(), assetId: c.id, revision: c.revision, anchors, text: '', at: Date.now() };
    setDraft({ ...draft, pins: [...draft.pins, pin] });
    setFresh(pin.id);
  };
  const edit = (id: string, text: string) => setDraft({ ...draft, pins: draft.pins.map((p) => (p.id === id ? { ...p, text } : p)) });
  const drop = (id: string) => setDraft({ ...draft, pins: draft.pins.filter((p) => p.id !== id) });
  const chosenAt = cands.findIndex((c) => refOf(c) === draft.chosen);
  const picked = chosenAt >= 0 ? cands[chosenAt] : undefined;
  const needPick = d.review.pick && !picked;
  const said = draft.pins.length > 0 || !!draft.note.trim();
  // The button says what sending does: choosing alone approves; comments and the note are optional.
  const sendLabel = d.review.pick
    ? picked ? tr(said ? 'Approve {name} with comments' : 'Approve {name}', { name: letter(chosenAt) }) : tr('Choose one to approve')
    : tr(said ? 'Send comments' : 'Approve');

  const answer = (out?: ReviewAnswer) => {
    if (item.partial || !sessionId || waiting) return;
    setProblem(null);
    setConfirming(false);
    if (!ctSend({ type: 'review-answer', sessionId, id: item.id, ...(out ? { answer: out } : {}) })) return setProblem(tr('Not connected. Try again in a moment.'));
    keep(sentAnswers, item.id, out ?? null);
    setWaiting(true);
  };
  const submit = () => {
    if (needPick) return;
    const now = Date.now();
    answer({
      ...(d.review.pick && picked ? { pick: { id: crypto.randomUUID(), candidates: cands.map((c) => ({ assetId: c.id, revision: c.revision })), chosen: picked.id, chosenRevision: picked.revision, at: now } } : {}),
      comments: draft.pins.filter((p) => anchorsOk(p.anchors)).map((p) => ({ id: p.id, assetId: p.assetId, revision: p.revision, anchors: p.anchors, text: p.text.trim(), author: 'owner' as const, at: p.at })),
      ...(draft.note.trim() ? { note: draft.note.trim() } : {}),
    });
  };
  const c = cands[at];

  return (
    <div ref={root} tabIndex={-1} onKeyDown={keys(at, setAt)} className={`frame ct-review${bigClass}`} data-id={item.id} aria-busy={waiting || undefined}>
      <div className="fh">
        <span className="tool mono">content_review</span>
        <span className="n" title={d.review.title}>{d.review.title}</span>
      </div>
      {d.review.question && <p className="ct-q">{d.review.question}</p>}
      {words}
      {c && (
        <div className="ct-slides">
          {cands.length > 1 && <SlideNav cands={cands} at={at} chosen={picked ? refOf(picked) : null} onGo={go} />}
          <Candidate
            key={refOf(c)} c={c} i={at} pick={d.review.pick} chosen={picked === c}
            onChoose={() => !waiting && setDraft({ ...draft, chosen: picked === c ? null : refOf(c) })}
            pins={draft.pins.filter((p) => indexOf(p) === at)} numbers={nums} onAdd={add(c)} readOnly={waiting}
            full={big} onFull={toggleBig}
          />
        </div>
      )}
      {draft.pins.length > 0 && (
        <ol className="ct-pins">
          {draft.pins.map((p) => (
            <li key={p.id}>
              <span className="ct-num">{nums.get(p.id)}</span>
              <button type="button" className="ct-where mono" onClick={() => go(indexOf(p))}>{letter(indexOf(p))} · {p.anchors.map(anchorText).join(' · ')}</button>
              <input
                className="set-in" value={p.text} maxLength={4000} autoFocus={fresh === p.id} disabled={waiting}
                aria-label={tr('Comment {n}', { n: nums.get(p.id) ?? '' })} placeholder={tr('Comment')}
                onChange={(e) => edit(p.id, e.currentTarget.value)}
                onKeyDown={(e) => { if (e.key === 'Escape' && !p.text) { e.stopPropagation(); drop(p.id); } }}
              />
              <button type="button" className="vp-ic ct-x" disabled={waiting} {...tip(tr('Remove comment {n}', { n: nums.get(p.id) ?? '' }))} onClick={() => drop(p.id)}><XIcon /></button>
            </li>
          ))}
        </ol>
      )}
      <div className="ct-notebar">
        <textarea
          ref={autosizeRef} className="set-in" rows={2} value={draft.note} maxLength={4000} disabled={waiting}
          placeholder={tr('Note for the agent')} aria-label={tr('Note for the agent')} onChange={(e) => setDraft({ ...draft, note: e.currentTarget.value })}
        />
      </div>
      {problem && <p className="upl-note">{problem}</p>}
      <div className="cf">
        {waiting ? <Pending text={tr('Sending…')} /> : <span className="rnd-count">{tr(draft.pins.length === 1 ? '{n} comment' : '{n} comments', { n: draft.pins.length })}</span>}
        {confirming ? (
          <span className="rnd-acts">
            <button type="button" className="opt" autoFocus onClick={() => setConfirming(false)}>{tr('Keep reviewing')}</button>
            <button type="button" className="opt ct-drop" disabled={item.partial || waiting} onClick={() => answer()}>{tr('Cancel review')}</button>
          </span>
        ) : (
          <span className="rnd-acts">
            <button type="button" className="opt" disabled={item.partial || waiting} onClick={() => setConfirming(true)}>{tr('Cancel')}</button>
            <button type="button" className="go2" disabled={item.partial || waiting || needPick} onClick={submit}>{sendLabel}</button>
          </span>
        )}
      </div>
    </div>
  );
}
