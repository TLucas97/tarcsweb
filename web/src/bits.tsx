import { useEffect, useEffectEvent, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react';
import type { DockState, Provider } from '../../server/protocol.ts';
import { Led, type LedPattern } from './led.tsx';
import { Robot } from './robot.tsx';
import { afterFrames, reach, release, showRow } from './convWindow.ts';
import { pushEscape } from './escape.ts';
import { useStore } from './store.ts';
import { reduceMotion } from './perf.ts';
import { locale, tr } from './i18n.ts';
import { tip } from './Tip.ts';

// A radio group drawn as segments; it applies on click, arrows move and apply too. small: the compact size for menus.
// tips: what each option does, shown as its tooltip on hover or focus. icons: each option drawn as an icon, its name in the shared tooltip.
export function Seg<T extends string>({ labelledBy, label, value, options, onPick, small, disabledOption, tips, icons }: { labelledBy?: string; label?: string; value: T; options: [T, string][]; onPick: (v: T) => void; small?: boolean; disabledOption?: T; tips?: Partial<Record<T, string>>; icons?: Record<T, ReactNode> }) {
  const enabled = disabledOption === undefined ? options : options.filter(([v]) => v !== disabledOption);
  const focusValue = value === disabledOption ? enabled[0]?.[0] : value;
  const onKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (!enabled.length || (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft')) return;
    e.preventDefault();
    const i = enabled.findIndex((o) => o[0] === focusValue);
    const next = enabled[(i + (e.key === 'ArrowRight' ? 1 : enabled.length - 1)) % enabled.length][0];
    onPick(next);
    e.currentTarget.querySelector<HTMLElement>(`[data-v="${next}"]`)?.focus();
  };
  return (
    <div className={`set-seg${small ? ' sm' : ''}`} role="radiogroup" aria-labelledby={labelledBy} aria-label={label === undefined ? undefined : tr(label)} onKeyDown={onKeyDown}>
      {options.map(([v, n]) => (
        <button
          key={v} type="button" role="radio" data-v={v} aria-checked={v === value} tabIndex={v === focusValue ? 0 : -1} disabled={v === disabledOption}
          data-tip={tips?.[v] && tr(tips[v]!)} aria-description={tips?.[v] && tr(tips[v]!)} {...(icons ? tip(tr(n)) : {})}
          onClick={() => v !== value && onPick(v)}
        >
          {icons ? icons[v] : tr(n)}
        </button>
      ))}
    </div>
  );
}

// Date.now() refreshed every `ms` while `on`; paused while the tab is hidden, so an idle page costs nothing.
export function useTicker(on: boolean, ms: number) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    setNow(Date.now());
    if (!on) return;
    let t = 0;
    const run = () => {
      clearInterval(t);
      if (document.hidden) return;
      setNow(Date.now());
      t = window.setInterval(() => setNow(Date.now()), ms);
    };
    run();
    document.addEventListener('visibilitychange', run);
    return () => {
      clearInterval(t);
      document.removeEventListener('visibilitychange', run);
    };
  }, [on, ms]);
  return now;
}

// One shared 1s interval for every tickText label, paused while the tab is hidden.
const writers = new Set<() => void>();
let writerTimer = 0;
const writeAll = () => writers.forEach((write) => write());
function syncWriters() {
  clearInterval(writerTimer);
  if (document.hidden || !writers.size) return;
  writeAll();
  writerTimer = window.setInterval(writeAll, 1000);
}

// Ref callback that writes format(Date.now()) into the node's text and, while `live`, rewrites it every second,
// so a ticking label never re-renders its component. Use useTicker when `now` drives anything but that text.
export function tickText(format: (nowMs: number) => string, live: boolean) {
  return (node: HTMLElement | null) => {
    if (!node) return;
    const write = () => {
      const text = format(Date.now());
      if (node.textContent !== text) node.textContent = text;
    };
    write();
    if (!live) return;
    writers.add(write);
    if (writers.size === 1) {
      document.addEventListener('visibilitychange', syncWriters);
      syncWriters();
    }
    return () => {
      writers.delete(write);
      if (writers.size) return;
      clearInterval(writerTimer);
      document.removeEventListener('visibilitychange', syncWriters);
    };
  };
}

// Per-browser UI preferences; storage can be blocked, so reads fall back and writes may no-op.
export const pref = {
  get<T>(key: string, fallback: T): T {
    try {
      const v = localStorage.getItem(`cw:${key}`);
      return v === null ? fallback : (JSON.parse(v) as T);
    } catch {
      return fallback;
    }
  },
  set(key: string, value: unknown) {
    try {
      localStorage.setItem(`cw:${key}`, JSON.stringify(value));
    } catch {}
  },
};

export { reduceMotion };

// A bare name keeps this many characters of its stem besides the extension, so look-alike names still differ.
const NAME_TAIL = 10;
function midSplit(text: string): [string, string] {
  const slash = text.lastIndexOf('/', text.length - 2);
  if (slash > 0) return [text.slice(0, slash), text.slice(slash)];
  const dot = text.lastIndexOf('.');
  const ext = dot > 0 && text.length - dot <= 8 ? text.length - dot : 0;
  const cut = Math.max(0, text.length - NAME_TAIL - ext);
  return [text.slice(0, cut), text.slice(cut)];
}

// "src/comp…/OrderSummaryCard.tsx": the head gives way with an ellipsis so the file name stays (pure CSS, no measuring).
export function MidCut({ text, className = '', title = true }: { text: string; className?: string; title?: boolean }) {
  const [head, tail] = midSplit(text);
  return (
    <span className={`mid${className ? ` ${className}` : ''}`} title={title ? text : undefined} dir="auto">
      {head && <span className="mid-h">{head}</span>}
      <span className="mid-t">{tail}</span>
    </span>
  );
}

// For top-layer dialogs: nothing behind them is inert, so Tab wraps inside by hand.
export function trapTab(e: ReactKeyboardEvent<HTMLElement>) {
  const els = [...e.currentTarget.querySelectorAll<HTMLElement>('button,[href],input,select,textarea,[tabindex]')]
    .filter((el) => el.tabIndex >= 0 && !el.matches(':disabled') && (el.checkVisibility ? el.checkVisibility() : el.getClientRects().length > 0));
  if (!els.length) return;
  const i = els.indexOf(document.activeElement as HTMLElement);
  const to = e.shiftKey ? (i <= 0 ? els.at(-1) : null) : i === els.length - 1 ? els[0] : null;
  if (!to) return;
  e.preventDefault();
  to.focus();
}

// bump-motion: surfaces open in 300ms FastOutSlowIn and settle back on a critical spring (k 1500) sampled into linear().
export const FOSI = 'cubic-bezier(.4,0,.2,1)';
const linearEasing = CSS.supports('animation-timing-function', 'linear(0,1)');
export function springEasing(k: number) {
  const w = Math.sqrt(k);
  const x = (t: number) => 1 - (1 + w * t) * Math.exp(-w * t);
  let end = 0;
  for (let t = 0; t < 2; t += 0.001) if (1 - x(t) > 0.001) end = t;
  const n = Math.ceil(end * 60);
  return { easing: linearEasing ? `linear(${Array.from({ length: n + 1 }, (_, i) => (i === n ? 1 : +x((i / n) * end).toFixed(4))).join(',')})` : FOSI, ms: Math.round(end * 1000) };
}
export const SPRING = springEasing(1500);

const PIN = ['top', 'left', 'width', 'height', 'right', 'bottom', 'margin', 'max-width', 'max-height', 'transition'] as const;
const unpins = new WeakMap<HTMLElement, () => void>();
const insetOf = (u: DOMRect, r: DOMRect, rad: string) => `inset(${r.top - u.top}px ${u.right - r.right}px ${u.bottom - r.bottom}px ${r.left - u.left}px round ${rad})`;

// Moves a fixed box between two rects with a clip-path: the box is pinned to their union for the move, so frames
// only repaint and never relayout or stretch. The pin comes off when the animation ends or is cancelled.
export function clipMorph(el: HTMLElement, from: DOMRect, to: DOMRect, timing: KeyframeAnimationOptions) {
  stopMorph(el);
  const u = new DOMRect(Math.min(from.left, to.left), Math.min(from.top, to.top), 0, 0);
  u.width = Math.max(from.right, to.right) - u.left;
  u.height = Math.max(from.bottom, to.bottom) - u.top;
  const rad = getComputedStyle(el).borderTopLeftRadius;
  const saved = PIN.map((k) => el.style.getPropertyValue(k));
  const pin: Record<(typeof PIN)[number], string> = {
    top: `${u.top}px`, left: `${u.left}px`, width: `${u.width}px`, height: `${u.height}px`, right: 'auto', bottom: 'auto', margin: '0', 'max-width': 'none', 'max-height': 'none', transition: 'none',
  };
  for (const k of PIN) el.style.setProperty(k, pin[k]);
  const run = el.animate([{ clipPath: insetOf(u, from, rad) }, { clipPath: insetOf(u, to, rad) }], timing);
  let pinned = true;
  const unpin = () => {
    if (!pinned) return;
    pinned = false;
    if (unpins.get(el) === stop) unpins.delete(el);
    PIN.forEach((k, i) => k !== 'transition' && el.style.setProperty(k, saved[i]));
    // A frame later, so a CSS width transition never runs from the pinned size.
    requestAnimationFrame(() => !unpins.has(el) && el.style.setProperty('transition', saved[PIN.length - 1]));
  };
  const stop = () => {
    unpin();
    run.cancel();
  };
  unpins.set(el, stop);
  run.finished.then(unpin, unpin);
  return run;
}

// Ends a clipMorph on el at once, so the next measure reads its real box.
export const stopMorph = (el: HTMLElement) => unpins.get(el)?.();

// Morphs a fixed box from its old rect to where it now sits; the content hides while the box moves, so nothing stretches.
export function morphBox(el: HTMLElement, from: DOMRect, opening: boolean) {
  if (reduceMotion()) return;
  // CSS width transitions would start on the class change and make the measured end size the old one.
  el.style.transition = 'none';
  const to = el.getBoundingClientRect();
  el.style.transition = '';
  const inner = [...el.children] as HTMLElement[];
  if (opening) {
    clipMorph(el, from, to, { duration: 300, easing: FOSI });
    inner.forEach((c) => c.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 220, delay: 90, easing: FOSI, fill: 'backwards' }));
  } else {
    // The content is laid out at the pinned size until the move ends, so it fades in only after.
    clipMorph(el, from, to, { duration: SPRING.ms, easing: SPRING.easing });
    inner.forEach((c) => c.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, delay: SPRING.ms, easing: FOSI, fill: 'backwards' }));
  }
}

// Esc leaves a fullscreen view first (the newest one); open popovers and dialogs keep their own Esc.
export function useEscape(on: boolean, fn: () => void) {
  const run = useEffectEvent(fn);
  useEffect(() => {
    if (!on) return;
    return pushEscape(() => run());
  }, [on]);
}

export const ExpandIcon = ({ out }: { out: boolean }) => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round">
    <path d={out ? 'M4.5 1v3.5H1M7.5 1v3.5H11M4.5 11V7.5H1M7.5 11V7.5H11' : 'M1 4.5V1h3.5M11 4.5V1H7.5M1 7.5V11h3.5M11 7.5V11H7.5'} />
  </svg>
);

// Scrolls a conversation node into view and flashes it, mounting its row first. An item in history not loaded yet
// loads first; false when it is in neither.
export function goTo(id: string): boolean {
  if (!useStore.getState().items[id] && !useStore.getState().items[`perm:${id}`]) {
    void reach(id).then((ok) => ok && goTo(id));
    return useStore.getState().older !== null;
  }
  const sel = `.col [data-id="${CSS.escape(id)}"]`;
  const mounted = !!document.querySelector(sel);
  showRow(id);
  const el = document.querySelector<HTMLElement>(sel);
  const conv = el?.closest('.conv');
  if (!el || !conv) return false;
  const far = !mounted || Math.abs(el.getBoundingClientRect().top - conv.getBoundingClientRect().top) > conv.clientHeight * 2;
  if (!far) el.scrollIntoView({ block: 'center', behavior: reduceMotion() ? 'auto' : 'smooth' });
  else {
    // Far rows sit among rows that change height as they render: jump once they are placed, then again after they render.
    // Mounting can scroll the view back to the bottom, which re-pins it there, so each jump lets go first.
    const center = () => {
      release();
      if (el.isConnected) el.scrollIntoView({ block: 'center' });
    };
    afterFrames(() => (center(), afterFrames(center)));
  }
  el.classList.remove('flash');
  void el.offsetWidth;
  el.classList.add('flash');
  return true;
}

// A block the model is still writing: calm, since the working line plays the live pattern.
export const Pending = ({ text }: { text: string }) => <span className="pend"><Led size="sm" pattern="calm" />{text}</span>;

// Small robots in rows and tabs: the mark-small grid lands on whole pixels at 16.
export const GLYPH = 16;
// The idle robot that greets an empty screen.
export const HERO = 112;

// The small robot of a session. `pattern` is the current session's activity; other sessions do not send theirs, so they think.
// tile={false} drops the robot's own dark tile; `color` (hex) paints the robot's slabs, for a SessionTile.
export function Glyph({ state, pattern, background, bgTitle, tile, color }: { state: DockState; pattern?: LedPattern; background?: boolean; bgTitle?: string; tile?: boolean; color?: string }) {
  if (state === 'working' || state === 'waiting') {
    return <span className="g gled"><Robot size={GLYPH} tile={tile} tint={color} state={state === 'waiting' ? 'needs' : pattern ?? 'think'} /></span>;
  }
  // The main thread is idle but subagents or background commands still run.
  if (background) return <span className="g gled" title={bgTitle ?? tr('Agents running in the background')}><Robot size={GLYPH} tile={tile} tint={color} state="delegating" /></span>;
  return <span className={`g dot${state === 'done' ? ' d' : ''}`}></span>;
}

export const Check = () => (
  <svg width="12" height="12" viewBox="0 0 12 12"><path d="M2.5 6.2l2.3 2.3 4.7-5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" /></svg>
);

export const CopyIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinejoin="round"><rect x="3.8" y="3.8" width="6.4" height="6.4" rx="1.4" /><path d="M8.2 2.6V2.4c0-.6-.4-1-1-1H2.8c-.6 0-1 .4-1 1v4.4c0 .6.4 1 1 1H3" /></svg>
);

// Copies on click and says so in place for a moment. text may be read at click time.
// label: false hides the word, a string replaces "Copy".
export function CopyBtn({ text, what = 'message', label = true }: { text: string | (() => string); what?: string; label?: boolean | string }) {
  const [done, setDone] = useState(false);
  const timer = useRef(0);
  const copy = () =>
    navigator.clipboard?.writeText(typeof text === 'function' ? text() : text).then(() => {
      setDone(true);
      clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setDone(false), 1400);
    });
  return (
    <button type="button" className={`cpb${done ? ' done' : ''}`} aria-label={done ? tr('Copied') : tr('Copy {what}', { what: tr(what) })} title={tr('Copy {what}', { what: tr(what) })} onClick={copy}>
      {done ? <Check /> : <CopyIcon />}
      {label && <span>{tr(done ? 'Copied' : typeof label === 'string' ? label : 'Copy')}</span>}
    </button>
  );
}

export const Chev = () => (
  <svg className="chev" width="10" height="10" viewBox="0 0 10 10"><path d="M2.5 6.2 5 3.7l2.5 2.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
);

export const BranchIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="var(--muted)" strokeWidth="1.3" strokeLinecap="round"><circle cx="3" cy="2.5" r="1.3" /><circle cx="3" cy="9.5" r="1.3" /><circle cx="9" cy="4" r="1.3" /><path d="M3 3.8v4.4M9 5.3c0 2-6 1.5-6 3" /></svg>
);

// "12m", "3h", "yesterday", "Oct 8", like the mockup's palette.
export function ago(ms: number, relative = false) {
  const min = Math.floor((Date.now() - ms) / 60_000);
  if (min < 1) return tr(relative ? 'just now' : 'now');
  if (min < 60) return relative ? tr('{time} ago', { time: `${min}m` }) : `${min}m`;
  const then = new Date(ms);
  const today = new Date();
  if (then.toDateString() === today.toDateString()) {
    const time = `${Math.floor(min / 60)}h`;
    return relative ? tr('{time} ago', { time }) : time;
  }
  today.setDate(today.getDate() - 1);
  if (then.toDateString() === today.toDateString()) return tr('yesterday');
  return then.toLocaleDateString(locale, { month: 'short', day: 'numeric' });
}

export function tilde(path: string, home: string) {
  return home && (path === home || path.startsWith(home + '/')) ? '~' + path.slice(home.length) : path;
}

export const baseName = (path: string) => path.split('/').filter(Boolean).pop() || 'home';

// Marks a session that runs on Codex or OpenCode; Claude, the default, gets none.
export const CodexTag = () => <span className="prov" title={tr('Runs on Codex')}>Codex</span>;
export const OpencodeTag = () => <span className="prov" title={tr('Runs on OpenCode')}>OpenCode</span>;
export const ProviderTag = ({ p }: { p: Provider | undefined }) => (p === 'codex' ? <CodexTag /> : p === 'opencode' ? <OpencodeTag /> : null);

const icon = (d: string, size = 14) => () => (
  <svg width={size} height={size} viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={d} /></svg>
);
export const XIcon = icon('M4 4l6 6M10 4l-6 6');
export const StuckIcon = icon('M7 1.8 12.6 11.6H1.4zM7 5.4v2.8M7 9.9v.1');
export const AgentsIcon = icon('M5 6.2a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM1.8 11.5c.4-1.9 1.6-3 3.2-3s2.8 1.1 3.2 3M9.4 6.2a1.7 1.7 0 1 0 0-3.4M10.4 8.7c1 .4 1.6 1.3 1.8 2.8');
export const WorkIcon = icon('M2 3.6l1 1 1.7-1.9M6.6 4h5.4M2 8.6l1 1 1.7-1.9M6.6 9h5.4');
export const PencilIcon = icon('M9.2 2.8l2 2L5 11H3v-2zM8 4l2 2');
export const ArchiveIcon = icon('M2 3h10v2.5H2zM3 5.5V11h8V5.5M5.8 7.8h2.4');
export const UnarchiveIcon = icon('M2 3h10v2.5H2zM3 5.5V11h8V5.5M7 10V7M5.6 8.3 7 6.9l1.4 1.4');
export const TrashIcon = icon('M2.5 4h9M5.5 4V2.6h3V4M3.8 4l.6 7.4h5.2l.6-7.4');
export const HomeIcon = icon('M2 6.4 7 2.2l5 4.2M3.4 5.3v6.2h7.2V5.3M5.8 11.5V8.4h2.4v3.1');
export const LogIcon = icon('M3.2 1.8h7.6v10.4H3.2zM5.3 4.8h3.4M5.3 7h3.4M5.3 9.2h2');
export const CallIcon = icon('M4.6 1.8H3.1a1.3 1.3 0 0 0-1.3 1.4c.5 4.8 4.2 8.5 9 9a1.3 1.3 0 0 0 1.4-1.3V9.4l-2.5-1-1.3 1.3a7.2 7.2 0 0 1-3.1-3.1l1.3-1.3z');
export const PairIcon = icon('M5.4 4.3H4.2a2.7 2.7 0 0 0 0 5.4h1.2M8.6 4.3h1.2a2.7 2.7 0 0 1 0 5.4H8.6M4.9 7h4.2');
export const ChevRight = icon('M5.5 3l4 4-4 4');
export const ChevLeft = icon('M8.5 3l-4 4 4 4');
export const PowerIcon = icon('M7 1.8v4.7M4.3 3.4a4.4 4.4 0 1 0 5.4 0');
export const EngineIcon = icon('M1.8 3.4a1 1 0 0 1 1-1h8.4a1 1 0 0 1 1 1v7.2a1 1 0 0 1-1 1H2.8a1 1 0 0 1-1-1zM1.8 5h10.4');
// The composer's + menu rows and the pill's permission-mode chip.
export const ShieldIcon = icon('M7 1.6 2.6 3.2v3.3c0 2.7 1.9 4.9 4.4 5.9 2.5-1 4.4-3.2 4.4-5.9V3.2z');
export const ClipIcon = icon('M11.2 6.4 6.6 11a2.6 2.6 0 0 1-3.7-3.7l4.9-4.9a1.7 1.7 0 0 1 2.4 2.4L5.4 9.6a.8.8 0 0 1-1.1-1.1L8.6 4.2');
export const SlashIcon = icon('M3.4 1.9h7.2a1.5 1.5 0 0 1 1.5 1.5v7.2a1.5 1.5 0 0 1-1.5 1.5H3.4a1.5 1.5 0 0 1-1.5-1.5V3.4a1.5 1.5 0 0 1 1.5-1.5zM8.3 4.6 5.7 9.4');
export const PlugIcon = icon('M5 1.8v2.6M9 1.8v2.6M3.4 4.4h7.2v2.1a3.6 3.6 0 0 1-7.2 0zM7 10.1v2.1');
export const GaugeIcon = icon('M2.3 10.2a4.9 4.9 0 1 1 9.4 0M7 8.6l2.3-2.6');
// The side card's rail and the GitHub pane.
export const ProcsIcon = icon('M2.2 2.8h9.6v8.4H2.2zM4.4 5.6 6 7 4.4 8.4M7.4 8.6h2.2');
export const FilesIcon = icon('M3.4 1.8h4.8l2.4 2.4v8H3.4zM8 1.8v2.6h2.6');
export const MetricsIcon = icon('M2 2.4v9.2h10M4.4 9.4V7.2M6.8 9.4V4.6M9.2 9.4V6.2M11.4 9.4V3.4');
export const PrIcon = icon('M4.8 2.9a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM4.8 11.1a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM11.8 11.1a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM3.5 4.2v5.6M10.5 9.8V5.6a1.4 1.4 0 0 0-1.4-1.4H7M8.3 2.9 7 4.2l1.3 1.3');
export const IssueIcon = icon('M12 7A5 5 0 1 1 2 7a5 5 0 0 1 10 0zM7.6 7a.6.6 0 1 1-1.2 0 .6.6 0 0 1 1.2 0z');
export const GitBranchIcon = icon('M5.3 2.9a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM5.3 11.1a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM11.3 4.4a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM4 4.2v5.6M10 5.7c0 2.5-6 1.8-6 4.1');
export const ExtIcon = icon('M5.6 3.2H3v7.8h7.8V8.4M8.2 2.6h3.2v3.2M11.4 2.6 6.6 7.4', 12);
export const GitHubIcon = () => (
  <svg width="15" height="15" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M8 .7a7.3 7.3 0 0 0-2.3 14.2c.4.1.5-.2.5-.4v-1.3c-2 .4-2.5-.9-2.5-.9-.3-.8-.8-1.1-.8-1.1-.7-.5 0-.5 0-.5.7.1 1.1.8 1.1.8.7 1.1 1.7.8 2.1.6.1-.5.3-.8.5-1-1.6-.2-3.3-.8-3.3-3.6 0-.8.3-1.5.8-2-.1-.2-.4-1 .1-2 0 0 .6-.2 2 .8a7 7 0 0 1 3.7 0c1.4-1 2-.8 2-.8.4 1 .2 1.8.1 2 .5.5.8 1.2.8 2 0 2.8-1.7 3.4-3.3 3.6.3.2.5.7.5 1.4v2c0 .2.1.5.5.4A7.3 7.3 0 0 0 8 .7z" /></svg>
);
export const KeysIcon = icon('M2.2 3.6h9.6a1 1 0 0 1 1 1v4.8a1 1 0 0 1-1 1H2.2a1 1 0 0 1-1-1V4.6a1 1 0 0 1 1-1zM3.8 5.9h0M5.9 5.9h0M8.1 5.9h0M10.2 5.9h0M4.8 8.1h4.4');

// Two-step confirm: the first press arms an id for a few seconds, a second press on it returns true.
export function useArm(ms = 3000) {
  const [armed, setArmed] = useState<string | null>(null);
  const ref = useRef({ id: null as string | null, timer: 0 });
  useEffect(() => () => clearTimeout(ref.current.timer), []);
  const press = (id: string) => {
    const r = ref.current;
    clearTimeout(r.timer);
    if (r.id === id) {
      r.id = null;
      setArmed(null);
      return true;
    }
    r.id = id;
    setArmed(id);
    r.timer = window.setTimeout(() => {
      r.id = null;
      setArmed(null);
    }, ms);
    return false;
  };
  return [armed, press] as const;
}

// Inline name editor: Enter or blur saves, Esc cancels; onDone gets null when nothing changed.
export function RenameInput({ value, className, onDone }: { value: string; className?: string; onDone: (name: string | null) => void }) {
  const ref = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  useEffect(() => {
    ref.current!.focus();
    ref.current!.select();
  }, []);
  const finish = (save: boolean) => {
    if (done.current) return;
    done.current = true;
    const v = ref.current!.value.trim();
    onDone(save && v && v !== value ? v : null);
  };
  return (
    <input
      ref={ref} className={className} defaultValue={value} aria-label={tr('Session name')} maxLength={80} spellCheck={false} autoComplete="off"
      onKeyDown={(e) => {
        // Keeps Esc from stopping a turn or closing the palette.
        e.stopPropagation();
        if (e.key === 'Enter' || e.key === 'Escape') {
          e.preventDefault();
          finish(e.key === 'Enter');
        }
      }}
      onBlur={() => finish(true)} onClick={(e) => e.stopPropagation()} onMouseDown={(e) => e.stopPropagation()}
    />
  );
}
