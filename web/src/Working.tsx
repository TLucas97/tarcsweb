import { tr } from './i18n.ts';
import { useEffect, useRef, useState, type Ref, type RefObject } from 'react';
import { currentLimits, lastRow, useStore } from './store.ts';
import { send } from './socket.ts';
import { Check, StuckIcon, XIcon, reduceMotion, useTicker } from './bits.tsx';
import { usePref } from './prefs.ts';
import { handoffLive } from './handoff.ts';
import { Led, activityOf, type LedPattern } from './led.tsx';
import { runFor } from './bgWork.ts';
import type { SessionSummary } from '../../server/protocol.ts';
import { Robot, type RobotState } from './robot.tsx';
import { StripRobot } from './robotStrip.tsx';
import { Flap } from './flap.tsx';
import { useNarrow } from './narrow.ts';
import { useLayoutVars } from './layoutVars.ts';
import { useWatching } from './watch/open.ts';
import { useRunning } from './runner/open.ts';

// A step stays at least this long, so a burst of fast tools reads as steps instead of constant noise.
const HOLD = 700;
const TIMER_HOPS: [number, number] = [0, 0];
// The robot's box on the working line: big enough for the slabs to move, small enough to sit in the line.
const SIZE = 34;
// A finished turn keeps the line this long, so the robot's done, error or stopped reaction plays out.
const LINGER = { done: 1500, error: 2300, stopped: 1200 };

export function dur(ms: number) {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  return m < 60 ? `${m}m ${String(s % 60).padStart(2, '0')}s` : `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, '0')}m`;
}

// Stopwatch form for the board timer: 0:07, 12:05, 1:02:07.
function clock(ms: number) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const ss = String(s % 60).padStart(2, '0');
  const m = Math.floor(s / 60);
  return m < 60 ? `${m}:${ss}` : `${Math.floor(m / 60)}:${String(m % 60).padStart(2, '0')}:${ss}`;
}

type Mode = 'work' | 'compact' | 'limited';
type End = 'done' | 'error' | 'stopped';

// The robot lives on a strip above the composer; windows under 720px (the small bubble too) have no room for it,
// so they keep the working line in the conversation with its small robot.
function useStrip() {
  return !useNarrow();
}

// thin: robot off. A dot, the clock and Stop on one line; the chat already shows each step, so the step text stays out.
function Line({ mode, end, bot, ref, thin }: { mode: Mode; end: End | null; bot: boolean; ref: Ref<HTMLDivElement>; thin?: boolean }) {
  const sid = useStore((s) => s.current);
  const step = useStore((s) => (s.current ? s.maps[s.current]?.now : undefined));
  const main = useStore((s) => (s.current ? s.panels[s.current]?.agents.find((a) => a.main) : undefined));
  const resetsAt = useStore((s) => currentLimits(s)?.resetsAt ?? null);
  // Offline, nothing on screen can still be true, so the clock stops and the line says so.
  const offline = useStore((s) => !s.connected);
  const stuckCall = useStore((s) => s.roster.find((r) => r.id === s.current)?.stuck);
  const now = useTicker(!end && !offline, 1000);
  // A call past its category's limit replaces the step: how long first, so a long command cannot push it out of view.
  const stuck = !end && !offline && mode === 'work' ? stuckCall : undefined;
  const text =
    end ? tr(end === 'done' ? 'Done' : 'Stopped on an error')
    : offline ? tr('Reconnecting…')
    : stuck ? tr('Stuck for {time} · {label}', { time: runFor(now - stuck.since), label: stuck.label })
    : mode === 'limited'
      ? tr('Rate limited') + (resetsAt ? tr(' · resets in {time}', { time: dur(resetsAt - now) }) : '')
      // The line only shows with nothing left to answer, so a "Waiting for" step is from before the click.
      : mode === 'compact' ? tr('Compacting the conversation') : step && !/^(Idle|Waiting for)/.test(step) ? (step === 'Writing a reply' ? tr('Writing a reply') : step === 'Writing a visual' ? tr('Writing a visual') : step === 'Writing a prototype' ? tr('Writing a prototype') : step) : tr('Thinking');
  const running = main?.state === 'running';
  const label = end || offline ? text : mode === 'compact' ? tr('Compacting the conversation') : mode === 'limited' ? text : tr('Working');
  // Compacting folds the robot into its wheel; the LED keeps the calm it had before.
  const robot: RobotState = end === 'stopped' ? 'idle' : end ?? (offline ? 'calm' : mode === 'work' ? activityOf(step) : mode === 'compact' ? 'handoff' : 'calm');
  if (thin) {
    // Status words (offline, compacting, rate limit, the ending) still show; a plain step does not.
    const words = !!end || offline || mode !== 'work' || !!stuck;
    return (
      <div ref={ref} className={`working thin ${mode}${end ? ` end ${end}` : ''}${stuck ? ' stuck' : ''}`}>
        <span className="wk-mk" data-end={end ?? undefined} aria-hidden="true">{end === 'error' ? <XIcon /> : end ? <Check /> : stuck ? <StuckIcon /> : <i />}</span>
        {words && <span className="step" aria-hidden="true">{text}</span>}
        <span className="sr" role="status">{stuck ? text : label}</span>
        {!end && running && mode !== 'limited' && <span className="st mono">{clock(now - main.startedAt)}</span>}
        {!end && !offline && (
          <button type="button" className="k" title={tr('Stop (Esc)')} aria-label={tr('Stop')} onClick={() => sid && send({ type: 'interrupt', sessionId: sid })}>
            <kbd>esc</kbd>{tr('stop')}
          </button>
        )}
      </div>
    );
  }
  return (
    <div ref={ref} className={`working ${mode}${end ? ` end ${end}` : ''}${stuck ? ' stuck' : ''}`}>
      {bot && <Robot size={SIZE} state={robot} led={!end && mode === 'compact' ? 'calm' : undefined} lead working />}
      {stuck && <span className="wk-stuck" aria-hidden="true"><StuckIcon /></span>}
      <span className="step mono" title={text} aria-hidden="true">
        {/* The countdown changes every second, so only the leading words flip; a stuck line ticks as plain text. */}
        {stuck ? text : <Flap text={!end && !offline && mode === 'limited' ? tr('Rate limited') : text} hold={HOLD} />}
        {!end && !offline && mode === 'limited' && resetsAt && <span className="rest">{text.slice(tr('Rate limited').length)}</span>}
      </span>
      <span className="sr" role="status">{stuck ? text : label}</span>
      {!end && running && mode !== 'limited' && (
        <span className="st mono"><Flap tiles text={clock(now - main.startedAt)} hops={TIMER_HOPS} /></span>
      )}
      {!end && !offline && (
        <button type="button" className="k" title={tr('Stop (Esc)')} aria-label={tr('Stop')} data-robot-react="tense" onClick={() => sid && send({ type: 'interrupt', sessionId: sid })}>
          <kbd>esc</kbd>{tr('stop')}
        </button>
      )}
    </div>
  );
}

// How a running turn ended. It stays a moment for the robot's reaction; a switch, an ask or the handoff card (`hush`)
// clears it at once. Decided during render, so the line never unmounts for a frame between the turn and its ending.
function useEnding(on: boolean, hush: boolean, stopReacts: boolean, box: RefObject<HTMLDivElement | null>) {
  const sid = useStore((s) => s.current);
  const stops = useStore((s) => s.stops);
  // An error row last means it failed; a stop asked during the turn, or a prompt stopped before a reply, means Esc.
  const last = useStore((s) => {
    const it = lastRow(s);
    return it?.kind === 'error' ? 'error' : it?.kind === 'user' && it.stopped ? 'stopped' : null;
  });
  const [end, setEnd] = useState<{ sid: string; kind: End } | null>(null);
  const [was, setWas] = useState({ sid, on, stops });

  if (was.sid !== sid || was.on !== on) {
    setWas({ sid, on, stops });
    const stopped = last === 'stopped' || stops > was.stops;
    const quiet = on || was.sid !== sid || !sid || hush || (stopped && !stopReacts);
    if (quiet) setEnd(null);
    else if (was.on) setEnd({ sid, kind: stopped ? 'stopped' : last === 'error' ? 'error' : 'done' });
  } else if (end && hush) setEnd(null);
  // The error row can land just after the turn ends.
  else if (end && !on && last === 'error' && end.kind === 'done') setEnd({ ...end, kind: 'error' });

  useEffect(() => {
    if (!end) return;
    let fade: Animation | null = null;
    const t = setTimeout(() => {
      const el = box.current;
      if (!el || reduceMotion()) return setEnd(null);
      fade = el.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 160, easing: 'ease-out', fill: 'forwards' });
      fade.finished.then(() => setEnd(null), () => {});
    }, LINGER[end.kind]);
    // A new turn during the fade keeps the line, so the fade must not stay applied.
    return () => {
      clearTimeout(t);
      fade?.cancel();
    };
  }, [end, box]);

  return end && end.sid === sid ? end.kind : null;
}

function useTurnFacts() {
  const compacting = useStore((s) => !!(s.current && s.maps[s.current]?.usage.compacting));
  const limited = useStore((s) => currentLimits(s)?.status === 'rejected');
  const working = useStore((s) => s.status === 'working');
  const asks = useStore((s) => s.asks > 0);
  // The handoff card shows its own live step.
  const handoff = useStore((s) => !!(s.current && handoffLive(s.maps[s.current]?.handoff)));
  const mode: Mode = compacting ? 'compact' : limited ? 'limited' : 'work';
  return { compacting, working, asks, handoff, mode };
}

// The working line inside the conversation, for the bubble and narrow windows.
function InlineWorking() {
  const { compacting, working, asks, handoff, mode } = useTurnFacts();
  // Hidden while a permission or choice waits for an answer.
  const on = ((working && !asks) || compacting) && !handoff;
  const box = useRef<HTMLDivElement>(null);
  const ending = useEnding(on, asks || handoff, false, box);
  if (!on && !ending) return null;
  // One Line for the turn and its ending, so the robot carries its pose from the last step into the reaction.
  return <Line ref={box} mode={mode} end={on ? null : ending} bot />;
}

export function Working() {
  return useStrip() ? null : <InlineWorking />;
}

// After the turn: agents keep their words; background commands get their name and how long they have run.
function BgLine({ procs, thin }: { procs: SessionSummary['backgroundProcs']; thin: boolean }) {
  const now = useTicker(!!procs, 1000);
  const text = procs
    ? tr(procs.count === 1 ? 'Background process · {name} · {time}' : '{n} background processes · {name} · {time}', { n: procs.count, name: procs.name, time: runFor(now - procs.since) })
    : tr('Agents running in the background');
  return (
    <div className={`working bg${thin ? ' thin' : ''}`} role="status">
      <Led size="sm" pattern="delegating" />
      <span className="step" title={text}>{text}</span>
    </div>
  );
}

// The strip above the composer: the robot's floor, with the working line in its top row next to the start spot.
function Strip() {
  const { compacting, working, asks, handoff, mode } = useTurnFacts();
  const step = useStore((s) => (s.current ? s.maps[s.current]?.now : undefined));
  const agents = useStore((s) => (s.current ? s.panels[s.current]?.agents : undefined));
  const on = working || compacting;
  const box = useRef<HTMLDivElement | null>(null);
  const ending = useEnding(on, handoff, true, box);
  const strip = useRef<HTMLDivElement>(null);
  const stripEl = useLayoutVars(strip);
  // Delegating: no turn running (nor its ending), and at least one subagent still at work.
  const agentsOut = !on && !ending && !!agents?.some((a) => !a.main && a.state === 'running');
  const procs = useStore((s) => s.roster.find((r) => r.id === s.current)?.backgroundProcs);
  const delegating = agentsOut || (!on && !ending && !!procs);
  const offline = useStore((s) => !s.connected);
  const robot = usePref('robot');
  // Another session waiting on an answer; the roster holds open sessions, not conversation rows.
  const calling = useStore((s) => s.roster.find((r) => r.needsYou && r.id !== s.current)?.id ?? null);
  // A pending question keeps him up, showing that it needs you; the ask card has the words. Offline he rests.
  const state: RobotState = on
    ? offline ? 'calm' : asks && !compacting ? 'needs' : mode === 'work' ? activityOf(step) : mode === 'compact' ? 'handoff' : 'calm'
    : ending ?? 'idle';
  const led: LedPattern | undefined = on && (offline || mode === 'compact') ? 'calm' : delegating ? 'delegating' : undefined;
  const line = on ? !asks && !handoff : ending === 'done' || ending === 'error';
  // The robot reveals the line as he passes it on his way to the start spot.
  const clip = useRef(0);
  const paint = (el: HTMLDivElement | null) => {
    if (el) el.style.clipPath = clip.current ? `inset(0 0 0 ${clip.current}px)` : '';
  };
  const onClip = (px: number) => {
    clip.current = px;
    paint(box.current);
  };
  const lineRef = (el: HTMLDivElement | null) => {
    box.current = el;
    paint(el);
  };
  if (!robot) {
    return (
      <div className={`rstrip thin${line || delegating ? ' on' : ''}`} ref={stripEl}>
        {line && <Line ref={lineRef} mode={mode} end={on ? null : ending} bot={false} thin />}
        {!line && delegating && <BgLine procs={agentsOut ? undefined : procs} thin />}
      </div>
    );
  }
  return (
    <div className="rstrip" ref={stripEl}>
      <StripRobot state={state} led={led} ask={asks} calling={calling} onClip={onClip} />
      {line && <Line ref={lineRef} mode={mode} end={on ? null : ending} bot={false} />}
      {!line && delegating && <BgLine procs={agentsOut ? undefined : procs} thin={false} />}
    </div>
  );
}

// Only inside an open session with something in it: the Start page and a new session keep their hero robot.
// Watch mode and the runner egg have their own robot, so this one steps out while they are open.
export function TurnStrip() {
  const strip = useStrip();
  const sid = useStore((s) => s.current);
  const has = useStore((s) => s.order.length > 0);
  const watching = useWatching();
  const running = useRunning();
  if (!strip || !sid || !has || watching || running) return null;
  return <Strip key={sid} />;
}
