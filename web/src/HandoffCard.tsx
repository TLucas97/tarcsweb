import { tr } from './i18n.ts';
import { useEffect, useState, type ReactNode } from 'react';
import type { HandoffPhase, Toast } from '../../server/protocol.ts';
import { currentSummary, useStore } from './store.ts';
import { send } from './socket.ts';
import { Check, reduceMotion, useTicker, XIcon } from './bits.tsx';
import { dur } from './Working.tsx';
import { openText } from './Focus.tsx';
import { handoffLive, type HandoffNote } from './handoff.ts';
import { Robot, type RobotState } from './robot.tsx';
import type { LedPattern } from './led.tsx';
import { Flap } from './flap.tsx';

const tok = (n: number) => (n >= 1e6 ? `${+(n / 1e6).toFixed(1)}M` : n >= 1000 ? `${Math.round(n / 1000)}k` : String(n));
const STEPS: [HandoffPhase, string][] = [['writing', tr('Writing handoff')], ['compacting', tr('Compacting')], ['handing', tr('Handing over')]];
// A finished card stays a moment so the result reads; a failed one a little longer.
const LINGER = { done: 8000, failed: 20000 };
const lingerOf = (h: { phase: HandoffPhase }) => LINGER[h.phase as 'done' | 'failed'];
// The card's robot: folds into its wheel while the handoff runs, re-stacks on hand-over, then reacts to the result.
const BOT: Record<HandoffPhase, [RobotState, LedPattern?]> = {
  writing: ['handoff', 'edit'], compacting: ['handoff', 'think'], handing: ['restack'], done: ['done'], failed: ['error'],
};

// Each step mounts its own live row, so the label starts blank and flips in.
function LiveStep({ text }: { text: string }) {
  const [shown, setShown] = useState('');
  useEffect(() => setShown(text), [text]);
  return (
    <>
      <i className="ic now" aria-hidden="true"></i>
      <Flap text={shown} className="lbl mono" />
    </>
  );
}

// The live handoff at the bottom of the conversation: three steps, elapsed time and the context before and after.
export function HandoffCard() {
  const h = useStore((s) => (s.current ? s.maps[s.current]?.handoff ?? null : null));
  const sessionId = useStore((s) => s.current);
  const busy = useStore((s) => {
    const r = currentSummary(s);
    return !!r && (r.state === 'working' || r.state === 'waiting');
  });
  const live = handoffLive(h);
  const tick = useTicker(live, 1000);
  // Render reads time from state only; the React Compiler would cache a bare Date.now().
  const [later, setLater] = useState(0);
  // The endedAt of the failed run already retried, so a double click sends once.
  const [retried, setRetried] = useState<number | null>(null);
  // The startedAt of the live run already stopped, so a double click does not also dismiss its failed card.
  const [stopped, setStopped] = useState<number | null>(null);
  const now = Math.max(tick, later);
  // Hides the finished card once its linger ends; no ticking while it waits.
  useEffect(() => {
    if (!h?.endedAt || live) return;
    const left = h.endedAt + lingerOf(h) - Date.now();
    if (left <= 0) return;
    const t = setTimeout(() => setLater(Date.now()), left + 50);
    return () => clearTimeout(t);
  }, [h?.endedAt, h?.phase, live]);
  if (!h) return null;
  if (!live && (!h.endedAt || now - h.endedAt > lingerOf(h))) return null;

  const steps = STEPS;
  const at = steps.findIndex(([p]) => p === h.phase);
  const end = h.endedAt ?? now;
  const tokens = h.pre === null ? null : h.post !== null ? `${tok(h.pre)} → ${tok(h.post)}` : `${tok(h.pre)} tokens`;
  const stepMs = (i: number) => {
    const from = h.steps[steps[i][0]];
    if (from === undefined) return null;
    const next = h.steps[steps[i + 1]?.[0]] ?? h.endedAt ?? now;
    return next - from;
  };
  const failedAt = h.phase === 'failed' ? steps.reduce((k, [p], i) => (h.steps[p] !== undefined ? i : k), 0) : -1;
  const [bot, led] = BOT[h.phase];
  const title = tr(h.phase === 'done' ? 'Context handed off' : h.phase === 'failed' ? 'Handoff failed' : 'Context handoff');
  // Stopping ends the run and sends what waited to this tab; once it ended, the button only hides the card.
  const xLabel = live ? tr(h.held.length ? 'Stop the handoff and send waiting messages here' : 'Stop the handoff') : tr('Hide this card');
  return (
    <div className={`hof ${h.phase}`} role="status" aria-label={tr('Context handoff: {phase}', { phase: tr(h.phase === 'writing' ? 'writing##handoff' : h.phase === 'compacting' ? 'compacting##handoff' : h.phase === 'handing' ? 'handing##handoff' : h.phase === 'done' ? 'done' : 'failed') })}>
      <Robot size={52} state={bot} led={led} lead />
      <div className="hof-body">
        <div className="hof-top">
          <b>{title}</b>
          {tokens && <span className="tk mono">{tokens}</span>}
          <span className="st mono">{dur(end - h.startedAt)}</span>
          {sessionId && (
            <button
              type="button" className="hof-x" aria-label={xLabel} title={xLabel}
              disabled={live && stopped === h.startedAt}
              onClick={() => {
                if (live) setStopped(h.startedAt);
                send({ type: 'handoff-dismiss', sessionId });
              }}
            >
              <XIcon />
            </button>
          )}
        </div>
        <ol className="hof-steps">
          {steps.map(([p, label], i) => {
            const state = h.phase === 'done' || i < at || (failedAt >= 0 && i < failedAt) ? 'done' : i === at ? 'now' : i === failedAt ? 'bad' : 'todo';
            const ms = state === 'todo' ? null : stepMs(i);
            return (
              <li key={p} className={state}>
                {state === 'now' ? <LiveStep text={label} /> : (
                  <>
                    <i className="ic" aria-hidden="true">{state === 'done' ? <Check /> : state === 'bad' ? <XIcon /> : null}</i>
                    <span className="lbl mono">{label}</span>
                  </>
                )}
                {ms !== null && <small className="mono">{dur(ms)}</small>}
              </li>
            );
          })}
        </ol>
        {h.error && <p className="hof-err">{h.error}{h.path ? tr(' · the handoff is kept at {path}', { path: h.path }) : ''}{tr('. It retries after the next reply.')}</p>}
        {h.phase === 'failed' && sessionId && (
          <div className="hof-act">
            <button
              type="button" className="hof-retry" disabled={busy || retried === h.endedAt}
              onClick={() => {
                setRetried(h.endedAt);
                send({ type: 'handoff', sessionId });
              }}
            >
              {tr('Try again')}
            </button>
            {busy && <small>{tr('Available once it finishes')}</small>}
          </div>
        )}
        {h.held.length > 0 && (
          <p className="hof-held">
            {live
              ? tr(h.held.length === 1 ? 'Your message waits and sends after the handoff' : '{n} messages wait and sends after the handoff', { n: h.held.length })
              : tr('Sent your waiting message')}
            <span className="mono"> · {h.held[h.held.length - 1]}</span>
          </p>
        )}
      </div>
    </div>
  );
}

const DocIcon = () => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinejoin="round" aria-hidden="true">
    <path d="M4 1.8h5.2L12.5 5v9.2H4z" /><path d="M9 1.8V5h3.5M6 8h4.5M6 10.5h4.5" strokeLinecap="round" />
  </svg>
);

// The hand-over message (or a compaction summary) in the conversation, opening in the reader.
// from: the session that sent it, inside the card so the row stays one element.
export function NoteCard({ id, note, from }: { id: string; note: HandoffNote; from?: ReactNode }) {
  const label = tr(note.kind === 'handoff' ? 'Handoff' : note.kind === 'task' ? 'Task' : 'Compaction summary');
  return (
    <div className="hon" data-id={id}>
      <span className="hon-ic"><DocIcon /></span>
      <div className="hon-txt">
        {from}
        <span className="hon-t"><b>{label}</b><span>{note.kind === 'summary' ? tr('Earlier turns were summarized') : note.title}</span></span>
        {note.path && <small className="mono" title={note.path}>{note.path}</small>}
      </div>
      <button type="button" className="hon-open" onClick={(e) => openText({ paste: note.body, md: true, label }, e.currentTarget.closest('.hon') ?? e.currentTarget)}>
        {tr('Read##verb')}
      </button>
    </div>
  );
}

// Older toasts fold into a "+N more" pill; a leaving toast fades out for TOAST_EXIT_MS first.
const TOASTS_SHOWN = 2;
const TOAST_EXIT_MS = 160;

// Mods' toasts for the session on screen; each leaves at its own time or on ×.
export function Toasts() {
  const toasts = useStore((s) => (s.current ? s.maps[s.current]?.toasts : undefined));
  const [closed, setClosed] = useState<string[]>([]);
  const [leaving, setLeaving] = useState<string[]>([]);
  const [all, setAll] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  // Hidden while a permission or question waits, so they never cover its buttons; their clock pauses meanwhile.
  const held = useStore((s) => !!currentSummary(s)?.needsYou);
  const [pause, setPause] = useState({ since: 0, total: 0 });
  useEffect(() => {
    if (held) return setPause((p) => ({ ...p, since: Date.now() }));
    setPause((p) => (p.since ? { since: 0, total: p.total + Date.now() - p.since } : p));
    setNow(Date.now());
  }, [held]);
  const end = (t: Toast) => t.until + pause.total;
  const shown = (toasts ?? []).filter((t: Toast) => end(t) > now && !closed.includes(t.id));
  const fading = (t: Toast) => end(t) - now <= TOAST_EXIT_MS;
  // The timer wakes once to start a toast's fade and once more to drop it.
  const next = shown.length && !held ? Math.min(...shown.map((t) => (fading(t) ? end(t) : end(t) - TOAST_EXIT_MS))) : null;
  useEffect(() => {
    if (next === null) return;
    const t = setTimeout(() => setNow(Date.now()), Math.max(0, next - Date.now()) + 50);
    return () => clearTimeout(t);
  }, [next]);
  if (!shown.length || held) return null;
  const close = (id: string) => setClosed((c) => [...c, id]);
  const hidden = all ? 0 : Math.max(0, shown.length - TOASTS_SHOWN);
  return (
    <div className="toasts" role="status">
      {hidden > 0 && <button type="button" className="toast-more" onClick={() => setAll(true)}>{tr('+{n} more', { n: hidden })}</button>}
      {shown.slice(hidden).map((t) => (
        <div
          className={`toast${fading(t) || leaving.includes(t.id) ? ' out' : ''}`} key={t.id}
          onAnimationEnd={(e) => e.animationName === 'toast-out' && close(t.id)}
        >
          <span dir="auto" title={t.text}>{t.text}</span>
          <button type="button" aria-label={tr('Dismiss')} title={tr('Dismiss')} onClick={() => (reduceMotion() ? close(t.id) : setLeaving((l) => [...l, t.id]))}><XIcon /></button>
        </div>
      ))}
    </div>
  );
}
