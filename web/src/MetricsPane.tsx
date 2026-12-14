import { useEffect, useId, useMemo, useRef, useState, type PointerEvent } from 'react';
import type { Incident, IncidentDryRun, IncidentKind, MetricRow, MetricsCompare, ToolCategory, TurnSpan, TurnTimeline } from '../../server/protocol.ts';
import { tr, locale } from './i18n.ts';
import { openSession, send } from './socket.ts';
import { useStore } from './store.ts';
import { StuckIcon, XIcon } from './bits.tsx';
import { openFile } from './FileTree.tsx';
import { useLite } from './perf.ts';
import { GROUPS, categoryName, groupName, groupOf, span, useMetrics, type Group } from './metrics/state.ts';

type View = 'timeline' | 'incidents' | 'weeks';
const VIEWS: View[] = ['timeline', 'incidents', 'weeks'];
// A running turn's timeline grows; while the pane is open it reloads this often.
const LIVE_MS = 15_000;
const clock = (t: number) => new Date(t).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' });
const day = (t: number) => new Date(t).toLocaleDateString(locale, { day: 'numeric', month: 'short' });
const when = (t: number) => (new Date(t).toDateString() === new Date().toDateString() ? tr('today {time}', { time: clock(t) }) : `${day(t)} ${clock(t)}`);

export default function MetricsPane({ on, live }: { on: boolean; live: boolean }) {
  const [view, setView] = useState<View>('timeline');
  const uid = useId();
  // The tab's count covers the last day only, so old incidents do not keep it lit.
  const open = useMetrics((s) => s.incidents?.filter((i) => i.open || i.at > Date.now() - 86_400_000).length ?? 0);
  const names = { timeline: tr('Timeline'), incidents: tr('Incidents'), weeks: tr('Weeks') };
  // Incidents subscribe on the first open and stay live for the socket.
  const connected = useStore((s) => s.connected);
  useEffect(() => {
    if (live && connected) send({ type: 'incidents-load' });
  }, [live, connected]);
  return (
    <section className="ghp mx" id="sc-metrics" role="tabpanel" aria-labelledby="sc-t-metrics" hidden={!on}>
      <div className="ghp-tabs" role="tablist" aria-label={tr('Metrics views')}>
        {VIEWS.map((v) => (
          <button key={v} type="button" role="tab" id={`${uid}-${v}`} aria-selected={view === v} aria-controls={`${uid}-body`} tabIndex={view === v ? 0 : -1} onClick={() => setView(v)}>
            {names[v]}{v === 'incidents' && open > 0 && <em className="mx-warn">{open}</em>}
          </button>
        ))}
      </div>
      <div className="mx-body" id={`${uid}-body`} role="tabpanel" aria-labelledby={`${uid}-${view}`}>
        {view === 'timeline' && <Timeline live={live} />}
        {view === 'incidents' && <Incidents />}
        {view === 'weeks' && <Weeks live={live} />}
      </div>
    </section>
  );
}

function Legend({ groups }: { groups: (Group | 'model')[] }) {
  return (
    <div className="mx-leg" aria-hidden="true">
      {groups.map((g) => <span key={g}><i className={`mx-sw g-${g}`} />{groupName(g)}</span>)}
    </div>
  );
}

function Timeline({ live }: { live: boolean }) {
  const sid = useStore((s) => s.current);
  const working = useStore((s) => s.status === 'working');
  const connected = useStore((s) => s.connected);
  const lite = useLite();
  const turns = useMetrics((s) => (s.turns && s.turns.sessionId === sid ? s.turns.list : null));
  const [picked, setPicked] = useState<string | null>(null);
  // Loads on open and when a turn ends; a running turn refreshes on a slow timer (never in Lite).
  useEffect(() => {
    if (!live || !sid || !connected) return;
    send({ type: 'metrics-load', sessionId: sid });
    if (!working || lite) return;
    const t = setInterval(() => send({ type: 'metrics-load', sessionId: sid }), LIVE_MS);
    return () => clearInterval(t);
  }, [live, sid, connected, working, lite]);
  if (!turns) return <p className="ghp-wait ghp-pad-x">{tr('Loading…')}</p>;
  if (!turns.length) return <p className="mx-empty">{tr('No tool calls in this session yet.')}</p>;
  const shown = picked ?? turns[0]!.turn;
  return (
    <div className="mx-tl">
      <div className="mx-top"><Legend groups={[...GROUPS, 'model']} /><ClearHistory onClear={() => send({ type: 'metrics-clear', scope: 'turns', sessionId: sid! })} /></div>
      {turns.map((t) => <TurnRow key={t.turn} turn={t} sessionId={sid!} open={t.turn === shown} onPick={() => setPicked(t.turn === shown ? '' : t.turn)} />)}
      {turns.length >= 30 && <p className="mx-foot">{tr('The 30 newest turns of this session.')}</p>}
    </div>
  );
}

function TurnRow({ turn, sessionId, open, onPick }: { turn: TurnTimeline; sessionId: string; open: boolean; onPick: () => void }) {
  const dur = (turn.end ?? Date.now()) - turn.start;
  const stuck = turn.spans.filter((s) => s.stuck).length;
  const byGroup = new Map<Group, number>();
  for (const [c, ms] of Object.entries(turn.totals) as [ToolCategory, number][]) byGroup.set(groupOf(c), (byGroup.get(groupOf(c)) ?? 0) + ms);
  const parts = [...GROUPS.filter((g) => byGroup.get(g)).map((g) => [g, byGroup.get(g)!] as const), ['model', turn.model] as const].filter(([, ms]) => ms > 0);
  const summary = parts.map(([g, ms]) => `${groupName(g)} ${span(ms)}`).join(', ');
  return (
    <div className={`mx-turn${open ? ' on' : ''}`}>
      <button type="button" className="mx-th" aria-expanded={open} onClick={onPick} aria-label={`${turn.prompt || tr('Turn')}, ${span(dur)}. ${summary}`}>
        <span className="mx-p" dir="auto">{turn.prompt || tr('Turn without a prompt')}</span>
        {stuck > 0 && <span className="mx-badge warn"><StuckIcon />{tr(stuck === 1 ? '{n} stuck##one' : '{n} stuck', { n: stuck })}</span>}
        {turn.end === null && <span className="mx-badge">{tr('now')}</span>}
        <span className="mx-d">{span(dur)}</span>
      </button>
      <div className="mx-bar" aria-hidden="true">
        {parts.map(([g, ms]) => <i key={g} className={`g-${g}`} style={{ flexGrow: ms }} title={`${groupName(g)} · ${span(ms)}`} />)}
      </div>
      {open && <Lanes turn={turn} dur={dur} />}
      {open && turn.end !== null && (
        <div className="mx-acts"><button type="button" className="btnx mx-end" onClick={() => dismissMetric('turn', turn.turn, sessionId)}>{tr('Dismiss this turn')}</button></div>
      )}
    </div>
  );
}

// Ticks at a round step that gives 3-5 marks over the turn.
function ticks(dur: number) {
  const steps = [5e3, 1e4, 3e4, 6e4, 12e4, 3e5, 6e5, 9e5, 18e5, 36e5];
  const step = steps.find((s) => dur / s <= 4) ?? 36e5;
  const out: number[] = [];
  for (let t = step; t < dur * 0.92; t += step) out.push(t);
  return out;
}

function Lanes({ turn, dur }: { turn: TurnTimeline; dur: number }) {
  const [tip, setTip] = useState<{ s: TurnSpan; x: number; y: number } | null>(null);
  const lanes = useMemo(() => {
    const m = new Map<Group, TurnSpan[]>();
    for (const s of turn.spans) {
      const g = groupOf(s.category);
      if (!m.has(g)) m.set(g, []);
      m.get(g)!.push(s);
    }
    return GROUPS.filter((g) => m.has(g)).map((g) => [g, m.get(g)!] as const);
  }, [turn.spans]);
  const now = Date.now();
  const pos = (t: number) => `${Math.min(100, Math.max(0, ((t - turn.start) / dur) * 100))}%`;
  // The tooltip reads the span's box only in the pointer event, never in render.
  const enter = (s: TurnSpan) => (e: PointerEvent<HTMLElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const box = e.currentTarget.closest('.mx-lanes')!.getBoundingClientRect();
    setTip({ s, x: Math.min(r.left - box.left, box.width - 220), y: r.bottom - box.top + 4 });
  };
  return (
    <div className="mx-lanes" onPointerLeave={() => setTip(null)}>
      <span />
      <div className="mx-axis" aria-hidden="true">
        <span style={{ left: 0 }}>0</span>
        {ticks(dur).map((t) => <span key={t} style={{ left: pos(turn.start + t) }}>{span(t)}</span>)}
      </div>
      {lanes.map(([g, spans]) => (
        <div key={g} className="mx-lane-row">
          <span className="mx-ln">{groupName(g)}</span>
          <div className="mx-lane">
            {spans.map((s) => {
              const end = s.end ?? now;
              const label = `${s.label} · ${span(end - s.start)}${s.stuck ? ` · ${tr('stuck')}` : ''}${s.outcome && s.outcome !== 'ok' ? ` · ${outcomeName(s.outcome)}` : ''}`;
              return (
                <i
                  key={s.id} role="img" aria-label={label} tabIndex={-1}
                  className={`g-${g}${s.stuck ? ' stuck' : ''}${s.outcome === 'timeout' || s.outcome === 'error' ? ' bad' : ''}`}
                  style={{ left: pos(s.start), width: `max(2px, calc(${pos(end)} - ${pos(s.start)}))` }}
                  onPointerEnter={enter(s)}
                />
              );
            })}
          </div>
        </div>
      ))}
      {turn.more > 0 && <p className="mx-foot">{tr('{n} more calls not drawn', { n: turn.more })}</p>}
      {tip && (
        <div className="mx-tip" style={{ left: Math.max(0, tip.x), top: tip.y }} aria-hidden="true">
          <div><b className="mono">{tip.s.label}</b>{tip.s.stuck && <span className="mx-warn"> · {tr('stuck')}</span>}</div>
          <span>{clock(tip.s.start)} → {tip.s.end ? clock(tip.s.end) : tr('running')} · {span((tip.s.end ?? now) - tip.s.start)}{tip.s.outcome && tip.s.outcome !== 'ok' ? ` · ${outcomeName(tip.s.outcome)}` : ''}</span>
        </div>
      )}
    </div>
  );
}

const outcomeName = (o: NonNullable<TurnSpan['outcome']>) => tr({ ok: 'ok', error: 'error', timeout: 'timed out', interrupted: 'interrupted' }[o]);
const KINDS: (IncidentKind | 'all')[] = ['all', 'stuck', 'timeout', 'early-exit'];
const kindName = (k: IncidentKind | 'all', n: number) => tr({ all: 'All {n}', stuck: 'Stuck {n}', timeout: 'Timeouts {n}', 'early-exit': 'Exited early {n}' }[k], { n });
const kindWord = (k: IncidentKind) => tr({ stuck: 'Stuck', timeout: 'Timeout', 'early-exit': 'Exited early' }[k]);

function Incidents() {
  const items = useMetrics((s) => s.incidents);
  const [kind, setKind] = useState<IncidentKind | 'all'>('all');
  const [picked, setPicked] = useState<string | null>(null);
  if (!items) return <p className="ghp-wait ghp-pad-x">{tr('Loading…')}</p>;
  if (!items.length) return <p className="mx-empty">{tr('No stuck calls, timeouts or early exits yet.')}</p>;
  const count = (k: IncidentKind | 'all') => (k === 'all' ? items.length : items.filter((i) => i.kind === k).length);
  const list = kind === 'all' ? items : items.filter((i) => i.kind === kind);
  return (
    <div className="mx-inc">
      <div className="mx-chips" role="group" aria-label={tr('Filter')}>
        {KINDS.filter((k) => k === 'all' || count(k) > 0).map((k) => (
          <button key={k} type="button" className="mx-chip" aria-pressed={kind === k} onClick={() => setKind(k)}>{kindName(k, count(k))}</button>
        ))}
        <ClearHistory onClear={() => send({ type: 'metrics-clear', scope: 'incidents' })} />
      </div>
      <ul>
        {list.map((i) => <IncidentRow key={i.id} item={i} open={picked === i.id} onPick={() => setPicked(picked === i.id ? null : i.id)} />)}
      </ul>
    </div>
  );
}

function IncidentRow({ item, open, onPick }: { item: Incident; open: boolean; onPick: () => void }) {
  const filing = useMetrics((s) => (s.filing?.id === item.id ? s.filing : null));
  const [confirming, setConfirming] = useState(false);
  const icon = item.kind === 'stuck' ? <StuckIcon /> : <XIcon />;
  const ms = item.ms ?? (item.open ? Date.now() - item.at : null);
  const meta = [kindWord(item.kind), item.sessionName, item.provider === 'claude' ? 'Claude' : item.provider === 'codex' ? 'Codex' : 'OpenCode', when(item.at)];
  return (
    <li className={`mx-row k-${item.kind}${open ? ' on' : ''}`}>
      <button type="button" className="mx-rh" aria-expanded={open} onClick={onPick}>
        <span className="mx-ic" aria-hidden="true">{icon}</span>
        <b className="mono">{item.label}</b>
        <span className="mx-d">{ms === null ? '' : span(ms)}</span>
        <span className="mx-meta">{meta.join(' · ')}{item.open && <span className="mx-warn"> · {tr('still running')}</span>}{item.outcome === 'interrupted' && ` · ${tr('interrupted')}`}</span>
      </button>
      {open && (
        <div className="mx-more">
          {item.logs.map((l) => (
            <button key={l.path} type="button" className="mx-log" title={l.path} onClick={(e) => openFile(l.path, undefined, e.currentTarget)}>
              <span className="mono">{l.path.split('/').pop()}</span><em>{l.label}</em>
            </button>
          ))}
          <div className="mx-acts">
            <button type="button" className="btnx" onClick={() => openSession(item.sessionId)}>{tr('Open session')}</button>
            {item.issue
              ? <a className="btnx" href={item.issue.url} target="_blank" rel="noreferrer">{tr('Issue #{n}', { n: item.issue.number })}</a>
              : filing?.state !== 'dry' && (
                <button type="button" className="mx-pri" disabled={filing?.state === 'filing'} onClick={() => setConfirming(true)}>
                  {filing?.state === 'filing' ? tr('Filing…') : tr('File issue')}
                </button>
              )}
            <button type="button" className="btnx mx-end" onClick={() => dismissMetric('incident', item.id)}>{tr('Dismiss')}</button>
          </div>
          {filing?.state === 'failed' && <p className="mx-err">{filing.error}</p>}
          {filing?.state === 'dry' && filing.dryRun && <DryRun run={filing.dryRun} />}
          {confirming && !item.issue && <FileIssueDialog id={item.id} onClose={() => setConfirming(false)} />}
        </div>
      )}
    </li>
  );
}

function FileIssueDialog({ id, onClose }: { id: string; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useId();
  const [context, setContext] = useState('');
  useEffect(() => {
    const node = dialog.current!;
    node.showModal();
    return () => node.close();
  }, []);
  return (
    <dialog ref={dialog} className="pal quit-dialog mx-file-dialog" aria-labelledby={title} onCancel={(e) => { e.preventDefault(); onClose(); }}>
      <div className="qd">
        <h2 id={title}>{tr('File issue')}</h2>
        <textarea className="set-in mx-note-in" rows={3} value={context} maxLength={4000}
          placeholder={tr('Anything to add (optional)')} aria-label={tr('Anything to add (optional)')}
          onChange={(e) => setContext(e.target.value)} />
        <div className="qd-acts">
          <button type="button" className="set-clear" autoFocus onClick={onClose}>{tr('Cancel')}</button>
          <button type="button" className="set-btn" onClick={() => { onClose(); fileIssue(id, context); }}>{tr('File issue')}</button>
        </div>
      </div>
    </dialog>
  );
}

// An agent writes the issue from the incident and files it to this build's repo; context is the user's optional note.
function fileIssue(id: string, context: string) {
  const req = Math.random().toString(36).slice(2);
  useMetrics.setState({ filing: { id, req, state: 'filing' } });
  send({ type: 'incident-file', id, req, ...(context.trim() ? { context: context.trim() } : {}) });
}
const dismissMetric = (scope: 'incident' | 'turn' | 'week', id: string, sessionId?: string) =>
  send({ type: 'metrics-dismiss', scope, id, ...(sessionId ? { sessionId } : {}) });

// A test server (CW_INCIDENT_DRY_RUN=1) answers with what it would have filed instead of filing it.
function DryRun({ run }: { run: IncidentDryRun }) {
  return (
    <div className="mx-sheet">
      <b>{tr('Dry run: nothing was filed')}</b>
      <p className="mono">{run.repo}</p>
      <pre className="mono mx-cmd">{run.command}</pre>
      <p><b>{run.title}</b></p>
      <pre className="mx-cmd">{run.body}</pre>
    </div>
  );
}

// Clearing a whole history asks for a second click.
function ClearHistory({ onClear }: { onClear: () => void }) {
  const [armed, setArmed] = useState(false);
  return (
    <button
      type="button" className={`btnx mx-clear${armed ? ' armed' : ''}`} onBlur={() => setArmed(false)}
      onClick={() => (armed ? (setArmed(false), onClear()) : setArmed(true))}
    >{armed ? tr('Click again to clear') : tr('Clear history')}</button>
  );
}

function Weeks({ live }: { live: boolean }) {
  const data = useMetrics((s) => s.compare);
  const connected = useStore((s) => s.connected);
  useEffect(() => {
    if (live && connected) send({ type: 'metrics-compare-load' });
  }, [live, connected]);
  if (!data) return <p className="ghp-wait ghp-pad-x">{tr('Loading…')}</p>;
  if (!data.total) return <p className="mx-empty">{tr('No tool calls measured yet.')}</p>;
  return <WeeksTable data={data} />;
}

const newest = (r: MetricRow) => [...r.weeks].reverse().find((w) => w) ?? null;

function WeeksTable({ data }: { data: MetricsCompare }) {
  const [picked, setPicked] = useState<string | null>(null);
  const withData = data.weeks.filter((_, i) => data.rows.some((r) => r.weeks[i])).length;
  const full = data.weeks.filter((_, i) => data.rows.some((r) => r.key.startsWith('category:') && (r.weeks[i]?.n ?? 0) >= data.minN)).length;
  const regressions = data.rows.filter((r) => r.regression).length;
  // Category rows with calls, busiest first; under each, its tools with the most calls (at most 6).
  const cats = data.rows.filter((r) => r.key.startsWith('category:') && r.weeks.some(Boolean))
    .sort((a, b) => (newest(b)?.n ?? 0) - (newest(a)?.n ?? 0));
  const tools = (c: ToolCategory) => data.rows.filter((r) => !r.key.startsWith('category:') && r.category === c && r.weeks.some(Boolean))
    .sort((a, b) => Number(!!b.regression) - Number(!!a.regression) || (newest(b)?.n ?? 0) - (newest(a)?.n ?? 0)).slice(0, 6);
  return (
    <div className="mx-wk">
      <div className="mx-sum">
        <div><b>{withData}</b><span>{tr(withData === 1 ? 'week##one' : 'weeks')}</span></div>
        <div><b>{data.total.toLocaleString(locale)}</b><span>{tr('calls')}</span></div>
        <div><b className={regressions ? 'mx-warn' : 'mx-dim'}>{full < 2 ? '—' : regressions}</b><span>{tr(regressions === 1 ? 'regression' : 'regressions')}</span></div>
      </div>
      {full < 2 && (
        <p className="mx-note">{tr('Comparisons start once two weeks have {n} or more calls. Measuring since {date}.', { n: data.minN, date: data.since ? day(data.since) : '—' })}</p>
      )}
      <div className="mx-top end"><ClearHistory onClear={() => send({ type: 'metrics-clear', scope: 'weeks' })} /></div>
      <table>
        <thead>
          <tr><th scope="col">{tr('Tool')}</th><th scope="col">{full < 2 ? tr('This week') : tr('p95 · {n} wk', { n: data.weeks.length })}</th><th scope="col">{tr('Median')}</th><th scope="col">p95</th><th scope="col">n</th></tr>
        </thead>
        <tbody>
          {cats.flatMap((c) => [c, ...tools(c.category)]).map((r) => (
            <WeekRow key={r.key} row={r} minN={data.minN} weeks={data.weeks} open={picked === r.key} onPick={() => setPicked(picked === r.key ? null : r.key)} />
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Spark({ row, cat }: { row: MetricRow; cat: Group }) {
  const pts = row.weeks.map((w, i) => (w ? [i, w.p95] as const : null)).filter((p): p is readonly [number, number] => !!p);
  const W = 80, H = 18, n = row.weeks.length;
  const max = Math.max(...pts.map(([, v]) => v), 1);
  const x = (i: number) => 2 + (n > 1 ? (i / (n - 1)) * (W - 4) : W - 4);
  const y = (v: number) => H - 3 - (v / max) * (H - 6);
  const last = pts.at(-1);
  return (
    <svg width={W} height={H} className={`mx-spark g-${cat}`} aria-hidden="true">
      {pts.length > 1 ? <polyline points={pts.map(([i, v]) => `${x(i)},${y(v)}`).join(' ')} /> : <line x1="2" y1={H / 2} x2={W - 8} y2={H / 2} className="mx-dash" />}
      {last && <circle cx={x(last[0])} cy={pts.length > 1 ? y(last[1]) : H / 2} r="2.5" className={row.regression ? 'reg' : ''} />}
    </svg>
  );
}

function WeekRow({ row, minN, weeks, open, onPick }: { row: MetricRow; minN: number; weeks: string[]; open: boolean; onPick: () => void }) {
  const cat = row.key.startsWith('category:');
  const w = newest(row);
  const few = !w || w.n < minN;
  const name = cat ? categoryName(row.category) : row.label.replace(/^mcp__.+?__/, '');
  return (
    <>
      <tr className={`${cat ? 'cat' : 'tool'}${few ? ' few' : ''}${open ? ' on' : ''}`}>
        <th scope="row"><span className="mx-name">
          {cat && <i className={`mx-sw g-${groupOf(row.category)}`} aria-hidden="true" />}
          <button type="button" className={cat ? '' : 'mono'} title={row.label} aria-expanded={open} onClick={onPick}>{name}</button>
          {few && <span className="mx-badge">{tr('few')}</span>}
          {row.regression && <span className="mx-badge warn"><StuckIcon />{tr('{x}× slower', { x: row.regression.ratio.toLocaleString(locale, { maximumFractionDigits: 1 }) })}</span>}
        </span></th>
        <td><Spark row={row} cat={groupOf(row.category)} /></td>
        <td>{w ? span(w.p50) : '—'}</td>
        <td className={row.regression ? 'mx-warn' : ''}>{w ? span(w.p95) : '—'}</td>
        <td>{w?.n ?? 0}</td>
      </tr>
      {open && (
        <tr className="mx-weeks"><td colSpan={5}>
          <table>
            <thead><tr><th scope="col">{tr('Week of')}</th><th scope="col">n</th><th scope="col">{tr('Median')}</th><th scope="col">p95</th></tr></thead>
            <tbody>{weeks.map((wk, i) => row.weeks[i] && (
              <tr key={wk}><td>{day(new Date(`${wk}T00:00`).getTime())}</td><td>{row.weeks[i]!.n}</td><td>{span(row.weeks[i]!.p50)}</td><td>{span(row.weeks[i]!.p95)}</td></tr>
            ))}</tbody>
          </table>
          <div className="mx-acts"><button type="button" className="btnx mx-end" onClick={() => dismissMetric('week', row.key)}>{tr('Dismiss this row')}</button></div>
        </td></tr>
      )}
    </>
  );
}
