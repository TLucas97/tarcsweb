import { tr, locale } from './i18n.ts';
import { Suspense, lazy, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { create } from 'zustand';
import type { AgentRow, FileTouch, ProcRow, Steps } from '../../server/protocol.ts';
import { useStore, type ProcLog as ProcLogState } from './store.ts';
import { openLogView, useFocus } from './Focus.tsx';
import { send } from './socket.ts';
import { Check, GLYPH, MidCut, XIcon, reduceMotion, tickText } from './bits.tsx';
import { legacyText, loadedText, useAgentTexts } from './panel.ts';
import { LedBar, activityOf } from './led.tsx';
import { Robot } from './robot.tsx';
import { Flap } from './flap.tsx';
import { pauseOffscreen } from './perf.ts';
import { cleanLog, dur } from './agentActivity.ts';
import { setFull, useSide } from './sideState.ts';

const live = (s: string) => s === 'running' || s === 'waiting';
const LogView = lazy(() => import('./LogView.tsx'));
const AgentChat = lazy(() => import('./AgentChat.tsx'));

const tok = (n: number) => (n >= 1e6 ? `${+(n / 1e6).toFixed(1)}M` : n >= 1000 ? `${Math.round(n / 1000)}k` : String(n));
// "Codex · gpt-5.5 · low", so Codex rows stand apart from Claude's. A workflow run has no model: its agent count, and its agents their phase.
const modelLine = (a: AgentRow) => {
  if (a.kind === 'workflow') return tr(a.agents === 1 ? "{n} agent" : "{n} agents", { n: a.agents ?? 0 });
  if (a.parent) return a.phase || tr("workflow agent");
  return `${KIND_PREFIX[a.kind] ?? ''}${a.model}${a.effort ? ` · ${a.effort}` : ''}`;
};
const KIND_PREFIX: Partial<Record<AgentRow['kind'], string>> = { codex: 'Codex · ', opencode: 'OpenCode · ' };
const WfTag = ({ a }: { a: AgentRow }) => (a.kind === 'workflow' ? <span className="wf-tag">{tr("workflow")}</span> : null);
const tierLabel = (a: AgentRow) => a.serviceTier === 'priority' ? tr("Fast##tier") : a.serviceTier === 'ultrafast' ? tr("Ultrafast##tier") : null;

// A running agent's text reloads at most this often; the trailing load brings the last rev.
const AGENT_LOAD_MS = 1000;

// A row's long text, loaded while it is shown and again whenever its rev moves.
function useAgentText(sessionId: string, a: AgentRow, on = true) {
  const last = useRef({ id: '', at: 0 });
  const running = live(a.state);
  useEffect(() => {
    if (!on) return;
    const load = () => {
      last.current = { id: a.id, at: Date.now() };
      send({ type: 'agent-load', sessionId, id: a.id });
    };
    const wait = running && last.current.id === a.id ? last.current.at + AGENT_LOAD_MS - Date.now() : 0;
    if (wait <= 0) return load();
    const t = setTimeout(load, wait);
    return () => clearTimeout(t);
  }, [on, sessionId, a.id, a.rev, running]);
  const loaded = useAgentTexts((s) => (on ? loadedText(s, sessionId, a.id) : undefined));
  return on ? loaded ?? legacyText(sessionId, a.id) : undefined;
}

const elapsed = (x: { startedAt: number; endedAt: number | null }, now: number) => dur((x.endedAt ?? now) - x.startedAt);

function hl(s: string, q: string): ReactNode {
  const i = q ? s.toLowerCase().indexOf(q) : -1;
  if (i < 0) return s;
  return <>{s.slice(0, i)}<mark>{s.slice(i, i + q.length)}</mark>{s.slice(i + q.length)}</>;
}

// Row timers change every second, so they land straight on the next digit instead of scrambling.
const TIMER_HOPS: [number, number] = [0, 0];

// Shared clocks: one interval per period for every subscriber, paused while the tab is hidden; period 0 never ticks.
// Only the small clock components subscribe, so a tick re-renders a timer, not the panel.
type Clock = { now: number; subs: Set<() => void>; t: number; sub: (fn: () => void) => () => void; get: () => number };
const clocks = new Map<number, Clock>();
function clockOf(ms: number) {
  const have = clocks.get(ms);
  if (have) return have;
  const tick = () => {
    k.now = Date.now();
    for (const fn of k.subs) fn();
  };
  const run = () => {
    clearInterval(k.t);
    if (document.hidden) return;
    tick();
    k.t = window.setInterval(tick, ms);
  };
  const k: Clock = {
    now: Date.now(), subs: new Set(), t: 0,
    // Read while nobody ticks it, it catches up at most once a second, so reads within one render agree.
    get: () => {
      if (!k.subs.size && Date.now() - k.now >= 1000) k.now = Date.now();
      return k.now;
    },
    sub: (fn) => {
      if (!ms) return () => {};
      k.subs.add(fn);
      if (k.subs.size === 1) {
        document.addEventListener('visibilitychange', run);
        run();
      }
      return () => {
        k.subs.delete(fn);
        if (k.subs.size) return;
        clearInterval(k.t);
        document.removeEventListener('visibilitychange', run);
      };
    },
  };
  clocks.set(ms, k);
  return k;
}
function useClock(ms: number) {
  const c = clockOf(ms);
  return useSyncExternalStore(c.sub, c.get);
}

// A row's run time; only a running one subscribes to the clock.
function Elapsed({ x, flap = false }: { x: { startedAt: number; endedAt: number | null }; flap?: boolean }) {
  const now = useClock(x.endedAt === null ? 1000 : 0);
  const text = elapsed(x, now);
  return flap ? <Flap text={text} hops={TIMER_HOPS} /> : <>{text}</>;
}

// "now" or how long ago, refreshed every few seconds.
function Ago({ at }: { at: number }) {
  const now = useClock(5000);
  return <>{now - at < 5000 ? tr("now") : dur(now - at)}</>;
}

// A running agent with no message, tool result or task event for this long looks stuck; builds get longer.
const QUIET_MS = 3 * 60_000;
const QUIET_SHELL_MS = 10 * 60_000;
function useQuiet(a: AgentRow) {
  const watch = a.state === 'running' && a.lastAt !== undefined && !a.main && a.kind !== 'workflow';
  const now = useClock(watch ? 15_000 : 0);
  if (!watch) return 0;
  const q = now - a.lastAt!;
  return q >= (a.shell ? QUIET_SHELL_MS : QUIET_MS) ? q : 0;
}

function Quiet({ a }: { a: AgentRow }) {
  const q = useQuiet(a);
  if (!q) return null;
  return <span className="ag-quiet" title={tr(a.shell ? "No new activity for {duration} while a command runs" : "No new activity for {duration}", { duration: roughDur(q) })}>{tr("· quiet {duration}", { duration: roughDur(q) })}</span>;
}

// Stop sent from this page: "Stopping…" until the row ends, "Did not stop" if it still runs after STOP_WAIT_MS.
const STOP_WAIT_MS = 8000;
const STOPS_MAX = 50;
type StopMark = { at: number; failed: boolean };
const useStops = create<Record<string, StopMark>>(() => ({}));
const stopKey = (sessionId: string, id: string) => `${sessionId}|${id}`;

function useStopMark(sessionId: string, a: AgentRow) {
  const m = useStops((s) => s[stopKey(sessionId, a.id)]);
  return m && live(a.state) ? (m.failed ? 'failed' : 'stopping') : null;
}

function markStop(sessionId: string, id: string) {
  const k = stopKey(sessionId, id);
  const at = Date.now();
  useStops.setState((s) => {
    const keys = Object.keys(s);
    const rest = keys.length >= STOPS_MAX ? Object.fromEntries(Object.entries(s).slice(keys.length - STOPS_MAX + 1)) : s;
    return { ...rest, [k]: { at, failed: false } };
  }, true);
  setTimeout(() => {
    if (useStops.getState()[k]?.at !== at) return;
    const row = useStore.getState().panels[sessionId]?.agents.find((r) => r.id === id);
    if (row && live(row.state)) useStops.setState({ [k]: { at, failed: true } });
    else useStops.setState(({ [k]: _, ...rest }) => rest, true);
  }, STOP_WAIT_MS);
}

const STOP_ALL_MS = 3000;

// A process LED blinks only when it fails while on screen, not every time a failed row mounts.
// A light while it runs; a finished job shows a check, a failed one a cross that blinks twice when it lands.
function ProcLed({ state }: { state: ProcRow['state'] }) {
  const ref = useRef<SVGSVGElement>(null);
  const failed = state === 'failed';
  const was = useRef(failed);
  useEffect(() => {
    if (failed && !was.current && !reduceMotion()) {
      ref.current?.animate([{ opacity: 1, easing: 'steps(1)' }, { opacity: 0.1, offset: 0.5, easing: 'steps(1)' }, { opacity: 1 }], { duration: 900, iterations: 2 });
    }
    was.current = failed;
  }, [failed]);
  if (state === 'done') {
    return <svg className="pend ok" width="11" height="11" viewBox="0 0 12 12" aria-hidden="true"><path d="m2.5 6.5 2.3 2.3 4.7-5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" /></svg>;
  }
  if (failed) {
    return <svg ref={ref} className="pend bad" width="11" height="11" viewBox="0 0 12 12" aria-hidden="true"><path d="M3 3l6 6M9 3 3 9" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" /></svg>;
  }
  return <span ref={pauseOffscreen} className="dot pled"></span>;
}

const Stop = () => (
  <svg width="9" height="9" viewBox="0 0 9 9" aria-hidden="true"><rect x=".5" y=".5" width="8" height="8" rx="1.5" fill="currentColor" /></svg>
);

// The row's state as words: its icon alone says nothing to a screen reader.
const STATE_WORD: Record<AgentRow['state'], string> = { running: tr("working"), waiting: tr("needs you"), done: tr("finished"), failed: tr("failed"), stopped: tr("stopped") };

// still: the detail's header, where the chat's end line is the one that animates.
function StateIcon({ a, still = false }: { a: AgentRow; still?: boolean }) {
  const quiet = useQuiet(a);
  if (quiet) return <span className="g gled" title={tr("Quiet for {duration}", { duration: roughDur(quiet) })}><span className="dot qled"></span></span>;
  if (live(a.state)) return <span className="g gled"><Robot size={GLYPH} state={a.state === 'waiting' ? 'needs' : activityOf(a.now)} still={still} /></span>;
  if (a.state === 'done') return <span className="ic ok"><Check /></span>;
  // A red "!" like the rail's failed badge, so failure never reads as the running dot grid.
  if (a.state === 'failed') {
    return (
      <span className="ic bad" title={tr("Failed")}>
        <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true"><circle cx="7" cy="7" r="6" fill="currentColor" /><path d="M7 3.6v4.2" stroke="var(--surface)" strokeWidth="1.6" strokeLinecap="round" /><circle cx="7" cy="10.3" r=".95" fill="var(--surface)" /></svg>
      </span>
    );
  }
  return <span className="ic off" title={tr("Stopped")}><Stop /></span>;
}

function FileChip({ f, q, full }: { f: FileTouch; q: string; full: boolean }) {
  return (
    <span className="fc" title={f.path}>
      {full ? <span className="fc-n" dir="auto">{hl(f.path, q)}</span> : <MidCut text={f.path.split('/').pop() ?? f.path} className="fc-n" title={false} />}
      {f.mode === 'edited' && <><span className="add">+{f.add}</span>{(f.rm > 0 || full) && <span className="rm">−{f.rm}</span>}</>}
      {full && <><span className="mode">{f.mode}</span><span className="ago"><Ago at={f.at} /></span></>}
    </span>
  );
}

function stopAgent(sessionId: string, a: AgentRow) {
  if (a.main) send({ type: 'interrupt', sessionId });
  else if (a.taskId && send({ type: 'stop-task', sessionId, taskId: a.taskId })) markStop(sessionId, a.id);
}

// "2/5 · ~3m left"; only rows with a time estimate tick.
function StepsText({ s }: { s: Steps }) {
  const counting = s.avgMs !== null && s.done < s.total;
  const now = useClock(counting ? 1000 : 0);
  const left = counting ? s.avgMs! * (s.total - s.done) - (now - s.lastAt) : null;
  return <Flap text={`${s.done}/${s.total}${left !== null && left > 0 ? tr(" · ~{duration} left", { duration: dur(left) }) : ''}`} />;
}

// The clock slot: elapsed time, or the wait, or how a stop sent from here is going.
function RowClock({ a, stop }: { a: AgentRow; stop: 'stopping' | 'failed' | null }) {
  const now = useClock(a.endedAt === null && a.state !== 'waiting' && !stop ? 1000 : 0);
  const text = stop === 'stopping' ? tr("Stopping…") : stop === 'failed' ? tr("Did not stop") : a.state === 'waiting' ? tr("needs you") : elapsed(a, now);
  return <Flap text={text} hops={TIMER_HOPS} />;
}

function Agent({ a, q, open, onToggle, sessionId }: { a: AgentRow; q: string; open: boolean; onToggle: () => void; sessionId: string }) {
  const running = live(a.state);
  const tier = tierLabel(a);
  const stop = useStopMark(sessionId, a);
  const files = q ? a.files.filter((f) => f.path.toLowerCase().includes(q)) : a.files;
  const full = !!q || open;
  const shown = full ? files : files.slice(0, 2);
  // Older files beyond the server's cap are only counted; a search cannot say whether they match.
  const more = files.length - shown.length + (q ? 0 : a.filesMore ?? 0);
  const said = a.said;
  const detail = useAgentText(sessionId, a, open);
  // Workflow runs and their agents stream no text; their report is what there is to read.
  const text = detail?.text || (a.kind === 'workflow' || a.parent ? detail?.result : undefined);
  // A failed row leads with why it failed, then what it last said.
  const err = a.state === 'failed' ? a.error ?? '' : '';
  const doing = running ? a.now : said || a.now;
  const s = a.steps;
  const pct = (n: number, d: number) => `${Math.min(100, Math.max(2, (n / d) * 100))}%`;
  return (
    <div
      className={`ag${a.state === 'waiting' ? ' hot' : ''}${running ? ' run' : ' done'}${a.kind === 'workflow' ? ' wf' : ''}${stop ? ' stopping' : ''}`}
      role="button" tabIndex={0} aria-expanded={open} aria-label={`${a.name}, ${STATE_WORD[a.state]}${tier ? `, ${tier}` : ''}`}
      onClick={(e) => {
        // Selecting text in the expanded output should not fold the row.
        if ((e.target as Element).closest('.said.full') && getSelection()?.toString()) return;
        onToggle();
      }}
      onKeyDown={(e) => {
        if (e.target !== e.currentTarget || (e.key !== 'Enter' && e.key !== ' ')) return;
        e.preventDefault();
        onToggle();
      }}
    >
      {/* Identity (name, model, task) and activity (progress, time, output, files) are separate zones; styles.css places them by panel width. */}
      <div className="ar">
        <StateIcon a={a} />
        <b dir="auto">{hl(a.name, q)}</b>
        <WfTag a={a} />
        {tier && <span className="ag-tier">{tier}</span>}
      </div>
      <div className="act">
        {running && s && (
          <>
            <LedBar done={s.done} total={s.total} />
            <div className="steps"><StepsText s={s} /></div>
          </>
        )}
        <span className={`t${stop === 'failed' ? ' ag-nostop' : ''}`}><RowClock a={a} stop={stop} /></span>
        {a.canStop && (
          <button className="ag-stop" aria-label={stop === 'stopping' ? tr("Stopping {name}", { name: a.name }) : a.main ? tr("Stop this turn") : tr("Stop {name}", { name: a.name })}
            title={stop === 'stopping' ? tr("Stopping…") : stop === 'failed' ? tr("Did not stop; try again") : a.main ? tr("Stop this turn") : tr("Stop agent")}
            disabled={stop === 'stopping'} onClick={(e) => { e.stopPropagation(); stopAgent(sessionId, a); }}>
            <Stop />
          </button>
        )}
      </div>
      <div className="meta">
        <span>{hl(modelLine(a), q)}</span>
        <Quiet a={a} />
        {a.tokens !== null && (
          <span className="ctx" title={tr("Context in use")}>·{a.window && <i><b style={{ width: pct(a.tokens, a.window) }}></b></i>}{tok(a.tokens)}{a.window && `/${tok(a.window)}`}{tr(" ctx")}</span>
        )}
        {!!a.used && <span title={tr("Tokens used so far")}>{tr("· {count} used", { count: tok(a.used) })}</span>}
        {a.followUpCount > 0 && (
          <span className="fu" title={a.lastFollowUp ?? undefined}>{tr(a.followUpCount > 1 ? "· {n} follow-ups" : "· {n} follow-up", { n: a.followUpCount })}</span>
        )}
      </div>
      {(err || doing) && (
        <div className="doing">
          {err && <span className="ag-err" title={err}>{hl(err, q)}</span>}
          {doing && (err ? <small className="ag-sum">{hl(doing, q)}</small> : hl(doing, q))}
          {running && a.summary && <small className="ag-sum">{hl(a.summary, q)}</small>}
        </div>
      )}
      {open && text ? <div className="said full">{text}</div> : running && !a.main && said && said !== doing && <div className="said">{said}</div>}
      {shown.length > 0 && (
        <div className={`files mono${full ? ' full' : ''}`}>
          {shown.map((f) => <FileChip key={f.path} f={f} q={q} full={full} />)}
          {more > 0 && <span className="fmore">{tr("{n} more", { n: more.toLocaleString(locale) })}</span>}
        </div>
      )}
    </div>
  );
}

// Full screen: agents in start order on one time axis, and what the picked one was asked and reported.
const hhmm = (t: number) => new Date(t).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' });
const AXIS_STEPS = [1, 2, 5, 10, 15, 20, 30, 45, 60, 90, 120].map((m) => m * 60_000);

function AgentsFull({ agents, procs, sessionId, sel, onSel }: {
  agents: AgentRow[]; procs: ProcRow[]; sessionId: string; sel: string | null; onSel: (id: string) => void;
}) {
  // The bars grow with time, so the timeline ticks while anything in it runs.
  const now = useClock(agents.some((a) => !a.main && live(a.state)) ? 1000 : 0);
  // The main thread shows in the conversation, so the timeline lists subagents only.
  const order = agents.filter((a) => !a.main).sort((x, y) => x.startedAt - y.startedAt);
  const subs = order.filter((a) => !a.main);
  const t0 = subs.length ? Math.min(...subs.map((a) => a.startedAt)) : now;
  const t1 = Math.max(t0 + 1000, ...subs.map((a) => a.endedAt ?? now));
  // The axis snaps to round lengths, so running bars grow rightward instead of the whole chart rescaling every tick.
  // Wall-clock labels and a "now" line make it read as a timeline: a bar sits where its agent started.
  const span = AXIS_STEPS.find((s) => s >= (t1 - t0) * 1.05) ?? Math.ceil(((t1 - t0) * 1.05) / 3_600_000) * 3_600_000;
  const nowAt = Math.min(100, ((now - t0) / span) * 100);
  // With nothing picked, the newest running agent shows, else the newest one.
  const picked = order.find((a) => a.id === sel) ?? subs.findLast((a) => live(a.state)) ?? subs.at(-1) ?? order[0];
  // Arrow keys walk the agent rows and open what they land on; focus stays in the list while the detail swaps.
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const d = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    const row = (e.target as Element).closest<HTMLElement>('.tlr');
    if (!d || !row || !order.length) return;
    e.preventDefault();
    // From the focused row, which Tab may have moved away from the selected one.
    const at = order.findIndex((a) => a.id === row.dataset.id);
    const next = order[Math.max(0, Math.min(order.length - 1, (at >= 0 ? at : picked ? order.indexOf(picked) : -1) + d))];
    onSel(next.id);
    e.currentTarget.querySelector<HTMLElement>(`.tlr[data-id="${CSS.escape(next.id)}"]`)?.focus();
  };
  return (
    <div className="afull">
      <div className="tline" aria-label={tr("Agents")} role="group" onKeyDown={onKey}>
        {order.map((a) => {
          const i = subs.indexOf(a);
          const left = ((a.startedAt - t0) / span) * 100;
          const width = (((a.endedAt ?? now) - a.startedAt) / span) * 100;
          return (
            <button
              key={a.id} className={`tlr${a === picked ? ' sel' : ''}${live(a.state) ? ' run' : ''}${a.state === 'waiting' ? ' hot' : ''}${a.parent ? ' kid' : ''}`} title={a.name}
              aria-current={a === picked || undefined} data-id={a.id} onClick={() => onSel(a.id)}
            >
              <span className="no">{a.main ? '' : i + 1}</span>
              <span className="st"><StateIcon a={a} /></span>
              <span className="nm"><b>{a.name}</b><small>{a.kind === 'workflow' ? tr("workflow · {model}", { model: modelLine(a) }) : modelLine(a)}</small>{live(a.state) && <small>{a.steps && <><StepsText s={a.steps} /> · </>}{a.now}</small>}</span>
              {a.main ? <span className="gantt none"></span> : (
                <span className="gantt" title={tr(live(a.state) ? "Started {time} · running {duration}" : "Started {time} · ran {duration}", { time: hhmm(a.startedAt), duration: elapsed(a, now) })}>
                  <i className={a.state} style={{ left: `${Math.max(0, Math.min(100, left))}%`, width: `${Math.max(0.6, Math.min(100 - left, width))}%` }}></i>
                  <em className="now" style={{ left: `${nowAt}%` }}></em>
                </span>
              )}
              <span className="t">{a.state === 'waiting' ? tr("needs you") : elapsed(a, now)}</span>
            </button>
          );
        })}
        {subs.length > 0 && <div className="axis"><span>{hhmm(t0)}</span><span>{hhmm(t0 + span / 2)}</span><span>{hhmm(t0 + span)}</span></div>}
      </div>
      {picked
        ? <AgentDetail key={`${sessionId}|${picked.id}`} a={picked} sessionId={sessionId} procs={procs.filter((p) => p.owner?.id === picked.id)} />
        : <div className="adet"><div className="empty">{tr("No subagents yet.")}</div></div>}
    </div>
  );
}

// Stops a running process from a log's header; the row's own state says when it ended.
function LogStop({ sessionId, p }: { sessionId: string; p: ProcRow | undefined }) {
  if (p?.state !== 'running') return null;
  if (p.turn === 'bash') return <button type="button" className="btnx" onClick={() => send({ type: 'interrupt', sessionId })}><Stop />{" "}{tr("Stop the turn")}</button>;
  return <button type="button" className="btnx" onClick={() => send({ type: 'stop-task', sessionId, taskId: p.id })}><Stop />{" "}{tr("Stop")}</button>;
}

// One agent run: who it is and how it stands up top, then the run read as a chat (AgentChat.tsx, loaded on first open).
function AgentDetail({ a, sessionId, procs }: { a: AgentRow; sessionId: string; procs: ProcRow[] }) {
  const running = live(a.state);
  const tier = tierLabel(a);
  const stop = useStopMark(sessionId, a);
  const t = useAgentText(sessionId, a);
  const what = a.main ? tr("Stop turn") : a.kind === 'workflow' ? tr("Stop workflow") : tr("Stop agent");
  // A picked process's log takes the chat's place until it is picked again or closed.
  const [logId, setLogId] = useState<string | null>(null);
  const log = useStore((s) => s.log);
  const showing = logId && log?.inline && log.sessionId === sessionId && log.taskId === logId ? log : null;
  useEffect(() => {
    if (!logId) return;
    return () => {
      const l = useStore.getState().log;
      if (l?.inline && l.taskId === logId) closeLog();
    };
  }, [logId]);
  const pickLog = (p: ProcRow) => {
    if (showing?.taskId === p.id) return setLogId(null);
    openLog(sessionId, p.id, true);
    setLogId(p.id);
  };
  const back = (
    <button type="button" className="fx-btn" aria-label={tr("Back to the chat")} title={tr("Back to the chat")} onClick={() => setLogId(null)}>
      <XIcon />
    </button>
  );
  return (
    <div className="adet ac-pane">
      <header className="ac-head">
        <div className="ad-h">
          <StateIcon a={a} still />
          <b>{a.name}</b>
          <WfTag a={a} />
          {a.canStop && (
            <button className="btnx" disabled={stop === 'stopping'} onClick={() => stopAgent(sessionId, a)}>
              <Stop /> {stop === 'stopping' ? tr("Stopping…") : stop === 'failed' ? tr("Did not stop · {action}", { action: what }) : what}
            </button>
          )}
        </div>
        <div className="ad-m">
          <span>{modelLine(a)}</span>
          {tier && <span className="ag-tier">{tier}</span>}
          {running && <span>{a.steps && <><StepsText s={a.steps} /> · </>}{a.now}</span>}
          <span>{a.state === 'waiting' ? tr("needs you") : running ? <>{tr("running")}{" "}<Elapsed x={a} /></> : tr(a.state === 'done' ? "done in {duration}" : a.state === 'failed' ? "failed in {duration}" : "stopped in {duration}", { duration: a.durationMs ? dur(a.durationMs) : elapsed(a, a.endedAt ?? a.startedAt) })}</span>
          <Quiet a={a} />
          {/* Wall clock, like the timeline axis; an offset from the first agent read 0:00 whenever it was the only one. */}
          {!a.main && <span>{tr("started {time}", { time: hhmm(a.startedAt) })}</span>}
          {a.tokens !== null && <span>{tr("{count} context", { count: tok(a.tokens) + (a.window ? `/${tok(a.window)}` : a.window === 0 ? '0' : '') })}</span>}
          {!!a.used && <span>{tr("{count} tokens used", { count: tok(a.used) })}</span>}
          {!!a.toolUses && <span>{tr(a.toolUses > 1 ? "{n} tool calls" : "{n} tool call", { n: a.toolUses })}</span>}
        </div>
        {procs.length > 0 && (
          <div className="ad-procs" role="group" aria-label={tr("Processes {name} started", { name: a.name })}>
            {procs.map((p) => {
              const note = procNote(p);
              return (
                <button key={p.id} type="button" className={`adp ${PROC_CLASS[p.state]}`} aria-pressed={showing?.taskId === p.id} title={p.command} onClick={() => pickLog(p)}>
                  <ProcLed state={p.state} />
                  <span className={`c${p.label ? '' : ' mono'}`}>{procName(p)}</span>
                  {note && <span className="i">{note}</span>}
                  <span className="t"><ProcClock p={p} /></span>
                </button>
              );
            })}
          </div>
        )}
      </header>
      {showing ? (
        <div className="ilog ad-log"><LogBody key={showing.taskId} log={showing} expand={<><LogStop sessionId={sessionId} p={procs.find((p) => p.id === showing.taskId)} />{back}</>} /></div>
      ) : (
        <Suspense fallback={<div className="ac" />}>
          <AgentChat a={a} sessionId={sessionId} t={t} />
        </Suspense>
      )}
    </div>
  );
}

const PROC_LABEL = { running: tr("running"), done: tr("done##process"), failed: tr("failed"), stopped: tr("stopped") } as const;
const PROC_CLASS = { running: 'run', done: 'done', failed: 'fail', stopped: 'off' } as const;

// The Bash description when there is one; otherwise the command without its leading `cd <dir> &&`.
export const procName = (p: ProcRow) => p.label || p.command.replace(/^cd\s+("[^"]*"|'[^']*'|\S+)\s*&&\s*/, '');
// Running and done read from the dot and the clock; only the outcomes worth a look get a word.
const procNote = (p: ProcRow) => (p.state === 'failed' ? (p.exit ? tr("exit {code}", { code: p.exit }) : tr("failed")) : p.state === 'stopped' ? tr("stopped") : null);
// Finished rows only need a rough age, so the column stays short and quiet.
const roughDur = (ms: number) => {
  const m = Math.floor(ms / 60000);
  return m < 1 ? `${Math.max(0, Math.floor(ms / 1000))}s` : m < 60 ? `${m}m` : `${Math.floor(m / 60)}h`;
};

// A finished process shows a rough age; a running one its exact time.
function ProcClock({ p }: { p: ProcRow }) {
  const now = useClock(p.state === 'running' ? 1000 : 0);
  return <Flap text={p.state === 'running' ? elapsed(p, now) : roughDur(p.ms ?? (p.endedAt ?? now) - p.startedAt)} hops={TIMER_HOPS} />;
}

type Owner = NonNullable<ProcRow['owner']>;
const OWNER_TAG: Partial<Record<Owner['kind'], string>> = { codex: 'Codex', opencode: 'OpenCode' };

// Who started a process: the main session, a subagent, or a Codex/OpenCode agent with a small tag.
function OwnerTag({ o, q }: { o: Owner; q: string }) {
  const tag = OWNER_TAG[o.kind];
  // The server names the main thread in English.
  const label = o.kind === 'main' ? tr('Main session') : o.label;
  return (
    <span className={`pr-own ${o.kind}`} title={tr("Started by {name}", { name: `${tag ? `${tag} · ` : ''}${label}` })}>
      {tag && <i>{tag}</i>}<span>{hl(label, q)}</span>
    </span>
  );
}

const procMatch = (p: ProcRow, q: string) => `${p.command}\n${p.label ?? ''}\n${p.owner?.label ?? ''}`.toLowerCase().includes(q);

const OWNER_KIND: Record<Owner['kind'], string> = { main: tr("Main"), agent: tr("Subagent"), codex: 'Codex', opencode: 'OpenCode' };
const MAIN: Owner = { kind: 'main', label: 'Main session' };

// Processes split by who started them, in order of each owner's first process.
function byOwner(procs: ProcRow[]) {
  const groups = new Map<string, { o: Owner; rows: ProcRow[] }>();
  for (const p of procs) {
    const o = p.owner ?? MAIN;
    const key = o.kind === 'main' ? 'main' : `${o.kind}:${o.id ?? o.label}`;
    const g = groups.get(key);
    if (g) g.rows.push(p);
    else groups.set(key, { o, rows: [p] });
  }
  return [...groups.values()];
}

function OwnerHead({ o, rows, q }: { o: Owner; rows: ProcRow[]; q: string }) {
  const running = rows.filter((p) => p.state === 'running').length;
  return (
    <div className={`pr-grp ${o.kind}`}>
      <b aria-hidden="true">{OWNER_KIND[o.kind][0]}</b>
      <span>{o.kind === 'main' ? OWNER_KIND.main : hl(o.label, q)}</span>
      {o.kind !== 'main' && <i>{OWNER_KIND[o.kind]}</i>}
      <small>{running ? tr(running === 1 ? "{n} running##singular" : "{n} running", { n: running }) : rows.length}</small>
    </div>
  );
}

function ProcItem({ p, q, sessionId, own = true }: { p: ProcRow; q: string; sessionId: string; own?: boolean }) {
  // Multi-line scripts keep one row height: their lines join with " · ".
  const name = procName(p).split('\n').map((l) => l.trim()).filter(Boolean).join(' · ');
  const note = procNote(p);
  return (
    <div className={`pr ${PROC_CLASS[p.state]}`}>
      <button className="pr-open" data-proc={p.id} title={p.command} aria-label={`${name}, ${note ?? PROC_LABEL[p.state]}${p.owner ? tr(", started by {name}", { name: p.owner.label }) : ''}`} onClick={() => openLog(sessionId, p.id)}>
        <ProcLed state={p.state} />
        <span className={`c${p.label ? '' : ' mono'}`}>{hl(name, q)}</span>
        {note && <span className="i">{note}</span>}
        {p.turn && p.state === 'running' && <span className="pr-turn">{tr('in the turn')}</span>}
        {own && p.owner && <OwnerTag o={p.owner} q={q} />}
        <span className="t"><ProcClock p={p} /></span>
      </button>
      {p.state === 'running' && (p.turn === 'bash'
        // A foreground Bash cannot stop alone; only the turn that waits on it can.
        ? <button className="pr-stop turn" onClick={() => send({ type: 'interrupt', sessionId })}>{tr('Stop the turn')}</button>
        : <button className="pr-stop" aria-label={`Stop ${name}`} title={tr("Stop")} onClick={() => send({ type: 'stop-task', sessionId, taskId: p.id })}><Stop /></button>)}
    </div>
  );
}

// Full screen: the processes in a list, the picked one's log beside it; with nothing picked, the newest running one, else the newest.
function ProcsFull({ procs, sessionId }: { procs: ProcRow[]; sessionId: string }) {
  const [sel, setSel] = useState<string | null>(null);
  const log = useStore((s) => s.log);
  const picked = procs.find((p) => p.id === sel) ?? procs.findLast((p) => p.state === 'running') ?? procs.at(-1);
  const pid = picked?.id;
  useEffect(() => {
    const l = useStore.getState().log;
    if (pid && !(l?.inline && l.sessionId === sessionId && l.taskId === pid)) openLog(sessionId, pid, true);
  }, [pid, sessionId]);
  // The inline log belongs to this view; leaving it stops the stream.
  useEffect(() => () => {
    if (useStore.getState().log?.inline) closeLog();
  }, []);
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const d = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    const row = (e.target as Element).closest<HTMLElement>('.tlr');
    if (!d || !row) return;
    e.preventDefault();
    const at = procs.findIndex((p) => p.id === row.dataset.id);
    const next = procs[Math.max(0, Math.min(procs.length - 1, at + d))];
    setSel(next.id);
    e.currentTarget.querySelector<HTMLElement>(`.tlr[data-id="${CSS.escape(next.id)}"]`)?.focus();
  };
  const shown = log?.inline && picked && log.taskId === picked.id ? log : null;
  return (
    <div className="afull pfull">
      <div className="tline" aria-label={tr("Processes")} role="group" onKeyDown={onKey}>
        {procs.map((p) => {
          const note = procNote(p);
          return (
            <button key={p.id} data-id={p.id} className={`tlr proc ${PROC_CLASS[p.state]}${p === picked ? ' sel' : ''}`} aria-current={p === picked || undefined} onClick={() => setSel(p.id)}>
              <span className="st"><ProcLed state={p.state} /></span>
              <span className="nm" title={p.command}>
                <b className={p.label ? undefined : 'mono'}>{procName(p)}</b>
                <small>{note ?? PROC_LABEL[p.state]}{p.owner && <> · {OWNER_TAG[p.owner.kind] ? `${OWNER_TAG[p.owner.kind]} · ` : ''}{p.owner.label}</>}</small>
              </span>
              <span className="t"><ProcClock p={p} /></span>
            </button>
          );
        })}
      </div>
      {shown ? <div className="adet ilog"><LogBody key={shown.taskId} log={shown} expand={<LogStop sessionId={sessionId} p={picked} />} /></div> : <div className="adet" />}
    </div>
  );
}

// The Processes tab of SideCard: every process of the session with who started it, the log on click.
export function Processes({ on, full, slot }: { on: boolean; full: boolean; slot?: HTMLElement | null }) {
  const sessionId = useStore((s) => s.current);
  const all = useStore((s) => (s.current ? s.panels[s.current]?.procs : undefined));
  // Cleared rows stay hidden until "Show"; a running one always shows.
  const [cleared, setCleared] = useState<Record<string, string[]>>({});
  const [searching, setSearching] = useState(false);
  const [query, setQuery] = useState('');
  const listRef = useRef<HTMLDivElement>(null);
  const hidden = new Set(sessionId ? cleared[sessionId] ?? [] : []);
  const procs = (all ?? []).filter((p) => p.state === 'running' || !hidden.has(p.id));
  const finished = procs.filter((p) => p.state !== 'running');
  const running = (all ?? []).filter((p) => p.state === 'running').length;
  useEffect(() => useSide.setState({ procs: running }), [running]);
  const q = query.trim().toLowerCase();
  const list = q ? procs.filter((p) => procMatch(p, q)) : procs;
  const groups = byOwner(list);
  const clearFinished = () => sessionId && setCleared({ ...cleared, [sessionId]: [...hidden, ...finished.map((p) => p.id)] });
  const showCleared = () => sessionId && setCleared({ ...cleared, [sessionId]: [] });

  const setSearch = (v: boolean) => {
    setSearching(v);
    if (!v) setQuery('');
  };
  useEffect(() => {
    if (!on) setSearch(false);
  }, [on]);
  useEffect(() => {
    setSearch(false);
  }, [full]);

  const fades = () => {
    const el = listRef.current;
    if (!el) return;
    el.classList.toggle('mt', el.scrollTop > 2);
    el.classList.toggle('mb', el.scrollTop + el.clientHeight < el.scrollHeight - 2);
  };
  useEffect(() => {
    const el = listRef.current;
    if (!el) return;
    const ro = new ResizeObserver(fades);
    ro.observe(el);
    return () => ro.disconnect();
  }, [on, full, list.length]);

  const tools = (
    <HeaderSearch searching={searching} setSearch={setSearch} query={query} placeholder={tr("Search processes or owners")} what={tr("processes")}
      onQuery={(v) => {
        setQuery(v);
        if (listRef.current) listRef.current.scrollTop = 0;
      }}
    >
      {!!all?.length && !searching && <span className="pr-run">{tr(running === 1 ? "{n} running##singular" : "{n} running", { n: running })}</span>}
    </HeaderSearch>
  );

  return (
    <>
      {on && slot && createPortal(tools, slot)}
      <section className={`panel prc${full ? ' full' : ''}`} id="sc-procs" role="tabpanel" aria-labelledby="sc-t-procs" hidden={!on}>
        <div className="body"><div>
          {full && on && sessionId && list.length ? (
            <ProcsFull procs={list} sessionId={sessionId} />
          ) : (
            <div className="alist plist" ref={listRef} onScroll={fades}>
              {list.length && sessionId
                ? groups.length > 1
                  ? groups.map((g) => (
                      <div className="pr-sec" key={g.rows[0].id}>
                        <OwnerHead o={g.o} rows={g.rows} q={q} />
                        <div className="pr-rows">{g.rows.map((p) => <ProcItem key={p.id} p={p} q={q} sessionId={sessionId} own={false} />)}</div>
                      </div>
                    ))
                  : list.map((p) => <ProcItem key={p.id} p={p} q={q} sessionId={sessionId} />)
                : <div className="empty">{q ? tr("No process matches “{query}”", { query: query.trim() }) : tr("No processes yet.")}</div>}
            </div>
          )}
          {sessionId && (finished.length > 0 || hidden.size > 0) && (
            <div className="aclean">
              {finished.length > 0 && <button className="btnx" onClick={clearFinished}>{tr(finished.length === 1 ? "Clear {n} finished##singular" : "Clear {n} finished", { n: finished.length })}</button>}
              {hidden.size > 0 && <button className="btnx" onClick={showCleared}>{tr(hidden.size === 1 ? "Show {n} cleared##singular" : "Show {n} cleared", { n: hidden.size })}</button>}
            </div>
          )}
        </div></div>
      </section>
    </>
  );
}

export function openLog(sessionId: string, taskId: string, inline = false) {
  useStore.setState({ log: { sessionId, taskId, text: '', truncated: false, source: null, inline, sources: [], shown: null, pick: null, quiet: null } });
  send({ type: 'watch-log', sessionId, taskId });
}

// Pins the log to one of the places the command writes to.
function pickLogSource(key: string) {
  const log = useStore.getState().log;
  if (!log || log.shown === key) return;
  useStore.setState({ log: { ...log, pick: key, shown: key, text: '', truncated: false, source: null } });
  send({ type: 'watch-log', sessionId: log.sessionId, taskId: log.taskId, source: key });
}

export function closeLog() {
  const log = useStore.getState().log;
  if (!log) return;
  useStore.setState({ log: null });
  send({ type: 'watch-log', sessionId: log.sessionId, taskId: null });
}

const FOOT = {
  live: tr("Live output from the CLI, last 8 KB · keeps streaming while it runs"),
  file: tr("Read from the output file the SDK reported"),
  summary: tr("No output to read; this is the task summary from the SDK"),
};

// "last output 12s ago", or "no new output in 2m" when older output has no time.
const quietLine = (q: NonNullable<ProcLogState['quiet']>, now: number) => (tr(q.exact ? "last output {duration} ago" : "no new output in {duration}", { duration: dur(now - q.at) }));

// Output, then each file the command writes to; shown only when there is more than one.
function SourceTabs({ log }: { log: ProcLogState }) {
  if (log.sources.length < 2) return null;
  return (
    <div className="plog-src" role="group" aria-label={tr("Output source")}>
      {log.sources.map((s) => (
        <button
          key={s.key} type="button" aria-pressed={s.key === log.shown} onClick={() => pickLogSource(s.key)}
          title={s.path ?? (tr(s.kind === 'summary' ? "Task summary from the SDK" : "What the command printed"))}
        >
          {s.label}
        </button>
      ))}
    </div>
  );
}

// Header, streaming output and source line of one process log; shared by the popover and the focus view.
export function LogBody({ log, expand }: { log: ProcLogState; expand?: ReactNode }) {
  const proc = useStore((s) => s.panels[log.sessionId]?.procs.find((p) => p.id === log.taskId));
  const pre = useRef<HTMLElement>(null);
  const stick = useRef(true);
  const running = proc?.state === 'running';

  useLayoutEffect(() => {
    if (stick.current && pre.current) pre.current.scrollTop = pre.current.scrollHeight;
  }, [log.text]);

  return (
    <>
      <div className={`fh${proc?.label ? '' : ' mono'}`}>
        <span className="n" title={proc?.command}>{proc ? procName(proc) : log.taskId}</span>
        {proc && <span className={`st${proc.state === 'failed' ? ' fail' : ''}`}>{PROC_LABEL[proc.state]}</span>}
        {proc?.state === 'running' && log.quiet && <span className="quiet" title={tr("Time since any of its outputs last grew")} ref={tickText((now) => quietLine(log.quiet!, now), true)}></span>}
        {proc && <span className="end" ref={tickText((now) => elapsed(proc, now), running)}></span>}
        {expand}
      </div>
      <Suspense fallback={<pre className="logbody mono" />}>
        <LogView
          lead={<SourceTabs log={log} />}
          text={cleanLog(log.text)} cut={log.truncated} loading={log.source === null} name={proc ? procName(proc) : 'process'} scrollRef={pre}
          onScroll={(e) => {
            const el = e.currentTarget;
            stick.current = el.scrollTop + el.clientHeight >= el.scrollHeight - 8;
          }}
        />
      </Suspense>
      <div className="plog-foot">{log.source === 'redirect' ? tr("Read from {path}, where the command writes its output · keeps updating while it runs", { path: log.path ?? tr("the file") }) : log.source ? FOOT[log.source] : ' '}{log.truncated && tr(" · older output cut")}</div>
    </>
  );
}

function ProcLog() {
  const log = useStore((s) => s.log);
  const proc = useStore((s) => (s.log ? s.panels[s.log.sessionId]?.procs.find((p) => p.id === s.log!.taskId) : undefined));
  const ref = useRef<HTMLDivElement>(null);
  const isOpen = !!log && !log.inline;

  useEffect(() => {
    const el = ref.current!;
    // Handing the log to the focus view hides this popover but keeps the log streaming.
    const onToggle = (e: Event) => (e as ToggleEvent).newState === 'closed' && useFocus.getState().view?.mode !== 'log' && closeLog();
    el.addEventListener('toggle', onToggle);
    return () => el.removeEventListener('toggle', onToggle);
  }, []);

  useEffect(() => {
    const el = ref.current!;
    if (isOpen && !el.matches(':popover-open') && useFocus.getState().view?.mode !== 'log') el.showPopover();
    else if (!isOpen && el.matches(':popover-open')) el.hidePopover();
  }, [isOpen]);

  const expand = (
    <button
      type="button" className="fx-btn" aria-label={tr("Open the log full screen")} title={tr("Full screen")}
      onClick={() => {
        if (!log) return;
        openLogView(log.taskId, ref.current!, proc ? procName(proc) : tr("Process"));
        ref.current!.hidePopover();
      }}
    >
      <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M7.5 1.5h3v3M10.5 1.5 7 5M4.5 10.5h-3v-3M1.5 10.5 5 7" /></svg>
    </button>
  );

  return (
    <div className="pop plog" popover="auto" ref={ref} aria-label={tr("Process output")}>
      {log && !log.inline && <LogBody key={`${log.sessionId}:${log.taskId}`} log={log} expand={expand} />}
    </div>
  );
}

const SearchIcon = () => (
  <svg className="mg" width="13" height="13" viewBox="0 0 14 14"><circle cx="6" cy="6" r="4.3" /><path d="m9.3 9.3 3 3" /></svg>
);

// A tab's search in the card header, with that tab's own controls before it.
function HeaderSearch({ searching, setSearch, query, onQuery, placeholder, what, children }: {
  searching: boolean; setSearch: (on: boolean) => void; query: string; onQuery: (v: string) => void; placeholder: string; what: string; children?: ReactNode;
}) {
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!searching) return;
    const t = setTimeout(() => inputRef.current?.focus(), 60);
    return () => clearTimeout(t);
  }, [searching]);
  return (
    <div className={`ph-x${searching ? ' searching' : ''}`}>
      {children}
      <label className="srch">
        <svg width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="var(--decor)" strokeWidth="1.5" strokeLinecap="round"><circle cx="6" cy="6" r="4.3" /><path d="m9.3 9.3 3 3" /></svg>
        <input
          ref={inputRef} placeholder={placeholder} autoComplete="off" aria-label={placeholder} value={query} tabIndex={searching ? 0 : -1}
          onChange={(e) => onQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== 'Escape') return;
            e.preventDefault();
            e.stopPropagation();
            setSearch(false);
          }}
        />
      </label>
      <button className="min sbtn" aria-label={searching ? tr("Close search") : tr("Search {what}", { what })} title={searching ? tr("Close search") : placeholder} onClick={() => setSearch(!searching)}>
        <SearchIcon />
        <svg className="x" width="10" height="10" viewBox="0 0 10 10"><path d="M1.5 1.5l7 7M8.5 1.5l-7 7" /></svg>
      </button>
    </div>
  );
}

// The Agents tab of SideCard; on is its tab showing, full the card in full screen.
// slot: the card header's spot for this tab's search and Stop all.
export function Agents({ on, full, slot }: { on: boolean; full: boolean; slot?: HTMLElement | null }) {
  const sessionId = useStore((s) => s.current);
  const panel = useStore((s) => (s.current ? s.panels[s.current] : undefined));
  const [sel, setSel] = useState<string | null>(null);
  // Cleared rows stay hidden until "Show" or their next run.
  const [cleared, setCleared] = useState<Record<string, string[]>>({});
  const [searching, setSearching] = useState(false);
  const [query, setQuery] = useState('');
  const [openRows, setOpenRows] = useState<ReadonlySet<string>>(new Set());
  const listRef = useRef<HTMLDivElement>(null);

  const active = !!panel?.active || !!panel?.agents.length || !!panel?.procs.length;
  const allAgents = panel?.agents ?? [];
  // Clearing here hides finished agents only; the Processes tab clears its own rows.
  const hidden = new Set(sessionId ? cleared[sessionId] ?? [] : []);
  const agents = allAgents.filter((a) => live(a.state) || !hidden.has(a.id));
  // Forget the clear when work resumes, so the next completion remains visible too.
  const agentRows = panel?.agents;
  useEffect(() => {
    if (!sessionId || !agentRows) return;
    const activeIds = new Set(agentRows.filter((a) => live(a.state)).map((a) => a.id));
    setCleared((prev) => {
      const ids = prev[sessionId];
      if (!ids?.some((id) => activeIds.has(id))) return prev;
      return { ...prev, [sessionId]: ids.filter((id) => !activeIds.has(id)) };
    });
  }, [sessionId, agentRows]);
  const finished = agents.filter((a) => !a.main && !live(a.state));
  let usedSum = 0;
  for (const a of allAgents) if (!a.main) usedSum += a.used ?? 0;
  const clearFinished = () => sessionId && setCleared({ ...cleared, [sessionId]: [...hidden, ...finished.map((a) => a.id)] });
  const showCleared = () => sessionId && setCleared({ ...cleared, [sessionId]: [] });
  // Only subagents light the tab; a workflow can be active before its first child starts.
  const runningCount = agents.filter((a) => !a.main && a.kind !== 'workflow' && live(a.state)).length;
  const subs = agents.filter((a) => !a.main);
  const agentState = subs.some((a) => a.state === 'running') ? 'running'
    : subs.some((a) => a.state === 'waiting') ? 'waiting'
    : subs.some((a) => a.state === 'failed') ? 'failed'
    : subs.length && subs.every((a) => a.state === 'done') ? 'done' : 'idle';
  useEffect(() => useSide.setState({ agents: runningCount, agentState }), [runningCount, agentState]);
  const q = query.trim().toLowerCase();
  // Stop all asks for a second click within STOP_ALL_MS; it covers every running subagent and workflow.
  const stoppable = agents.filter((a) => !a.main && !a.parent && a.canStop && live(a.state));
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const t = setTimeout(() => setArmed(false), STOP_ALL_MS);
    return () => clearTimeout(t);
  }, [armed]);
  const stopAll = () => {
    if (!armed) return setArmed(true);
    setArmed(false);
    const stops = useStops.getState();
    for (const a of stoppable) if (!stops[stopKey(sessionId!, a.id)] || stops[stopKey(sessionId!, a.id)].failed) stopAgent(sessionId!, a);
  };

  // Fade the list edges only where there is more to scroll.
  const fades = () => {
    const el = listRef.current;
    if (!el) return;
    el.classList.toggle('mt', el.scrollTop > 2);
    el.classList.toggle('mb', el.scrollTop + el.clientHeight < el.scrollHeight - 2);
  };

  const setSearch = (on: boolean) => {
    setSearching(on);
    if (!on) setQuery('');
  };

  // Search starts over in each layout. The inline log belongs to the full view; leaving it stops the stream.
  useEffect(() => {
    setSearch(false);
    if (!full && useStore.getState().log?.inline) closeLog();
  }, [full]);
  // The search lives in the shared header, so leaving the tab closes it.
  useEffect(() => {
    if (!on) setSearch(false);
  }, [on]);

  // A heads-up's "Open agent" (pickAgent in store.ts) opens the full view on it; a pick made before mount is ignored.
  const pick = useStore((s) => s.agentPick?.n ?? 0);
  const seenPick = useRef(pick);
  useEffect(() => {
    const p = useStore.getState().agentPick;
    if (pick === seenPick.current || !p) return;
    seenPick.current = pick;
    if (p.sessionId !== sessionId) return;
    const id = p.id;
    setSel(id);
    setOpenRows((s) => (s.has(id) ? s : new Set(s).add(id)));
    if (hidden.has(id)) setCleared({ ...cleared, [p.sessionId]: [...hidden].filter((x) => x !== id) });
    setFull(true, 'agents');
  }, [pick]);

  const toggleRow = (id: string) =>
    setOpenRows((s) => {
      const next = new Set(s);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  const rows = agents.filter((a) => {
    if (!q) return true;
    return a.files.some((f) => f.path.toLowerCase().includes(q)) || `${a.name} ${a.now} ${modelLine(a)}`.toLowerCase().includes(q);
  });

  // The main thread already shows in the conversation; the compact list keeps only subagents.
  const subRows = rows.filter((a) => !a.main);
  // A workflow's agents sit under its row; one whose run is hidden or filtered out shows on its own.
  const shownIds = new Set(subRows.map((a) => a.id));
  const kidsOf = new Map<string, AgentRow[]>();
  for (const a of subRows) {
    if (!a.parent || !shownIds.has(a.parent)) continue;
    const list = kidsOf.get(a.parent);
    if (list) list.push(a);
    else kidsOf.set(a.parent, [a]);
  }
  const topRows = subRows.filter((a) => !a.parent || !shownIds.has(a.parent));
  const agentRow = (a: AgentRow) => <Agent key={a.id} a={a} q={q} open={openRows.has(a.id)} onToggle={() => toggleRow(a.id)} sessionId={sessionId!} />;

  // Fades are re-checked when the list resizes or its rows change, never on the 1 s tick.
  useEffect(() => {
    const el = listRef.current;
    if (!el) return;
    const ro = new ResizeObserver(fades);
    ro.observe(el);
    return () => ro.disconnect();
  }, [full, active, subRows.length, openRows, q]);

  // Search and Stop all live in the card's header while this tab shows, so the list starts right under it.
  const tools = (
    <HeaderSearch searching={searching} setSearch={setSearch} query={query} placeholder={tr("Search agents or files")} what={tr("agents")}
      onQuery={(v) => {
        setQuery(v);
        if (listRef.current) listRef.current.scrollTop = 0;
      }}
    >
      {sessionId && stoppable.length >= 2 && (
        <button className={`btnx ph-stopall${armed ? ' armed' : ''}`} aria-label={armed ? tr("Stop {n} agents?", { n: stoppable.length }) : tr("Stop all running agents")} title={armed ? tr("Click again to stop {n} agents", { n: stoppable.length }) : tr("Stop every running agent")} onClick={(e) => { e.stopPropagation(); stopAll(); }}>
          <Stop /><span className="lbl">{armed ? tr("Stop {n} agents?", { n: stoppable.length }) : tr("Stop all")}</span>
        </button>
      )}
    </HeaderSearch>
  );

  return (
    <>
      {on && slot && createPortal(tools, slot)}
      <section className={`panel${full ? ' full' : ''}`} id="sc-agents" role="tabpanel" aria-labelledby="sc-t-agents" hidden={!on}>
        <div className="body"><div>
          {full && sessionId && active ? (
            <AgentsFull agents={rows} procs={panel?.procs ?? []} sessionId={sessionId} sel={sel} onSel={setSel} />
          ) : (
          <div className="alist" ref={listRef} onScroll={fades}>
            {!active || !sessionId ? (
              <div className="empty">{tr("No agents yet. They show up here once the session starts working.")}</div>
            ) : subRows.length ? (
              topRows.map((a) => {
                const kids = kidsOf.get(a.id);
                if (!kids) return agentRow(a);
                kids.sort((x, y) => x.startedAt - y.startedAt);
                return [agentRow(a), <div key={`${a.id}:kids`} className="wf-kids" role="group" aria-label={tr("{name} agents", { name: a.name })}>{kids.map(agentRow)}</div>];
              })
            ) : (
              <div className="empty">{q ? tr("No agent touched “{query}”", { query: query.trim() }) : tr("No subagents yet. The main thread shows in the conversation.")}</div>
            )}
          </div>
          )}
          {sessionId && (finished.length > 0 || hidden.size > 0 || usedSum > 0) && (
            <div className="aclean">
              {finished.length > 0 && <button className="btnx" onClick={clearFinished}>{tr(finished.length === 1 ? "Clear {n} finished##singular" : "Clear {n} finished", { n: finished.length })}</button>}
              {hidden.size > 0 && <button className="btnx" onClick={showCleared}>{tr(hidden.size === 1 ? "Show {n} cleared##singular" : "Show {n} cleared", { n: hidden.size })}</button>}
              {usedSum > 0 && <span className="aused" title={tr("Tokens used by the subagents in this panel, cleared ones included")}>{tr("{count} tokens used", { count: tok(usedSum) })}</span>}
            </div>
          )}
        </div></div>
      </section>
      <ProcLog />
    </>
  );
}
