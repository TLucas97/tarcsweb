import { Suspense, lazy, useId, useState, type ReactNode } from 'react';
import type { PairQuestion, PairRow, PinnedAsk, SessionSummary } from '../../server/protocol.ts';
import { QuestionCard } from './Ask.tsx';
import { needsYou } from './DockFolders.tsx';
import { answerAsk, useAnswering } from './answering.ts';
import { ExtIcon, ago } from './bits.tsx';
import { backgroundTitle, runFor } from './bgWork.ts';
import { showRow } from './convWindow.ts';
import { tr, trx } from './i18n.ts';
import { Led, activityOf, type LedPattern } from './led.tsx';
import { openPeer, usePeer } from './pairing.ts';
import { send } from './socket.ts';
import { ChunkGuard } from './Stale.tsx';
import { Source, type RichItem } from './store.ts';

// One linked session as the Linked tab and the chat's waiting card draw it: LED, name, state, one line, and what to do now.

const Round = lazy(() => import('./Round.tsx').then((m) => ({ default: m.Round })));
const Checklist = lazy(() => import('./Checklist.tsx').then((m) => ({ default: m.Checklist })));

export type Tone = 'run' | 'need' | 'done' | 'idle' | 'bad' | 'gone';
type Look = { word: string; led: LedPattern; moves: boolean; tone: Tone };

// How a target stands; a closed one has no roster row.
export function lookOf(r: SessionSummary | undefined): Look {
  if (!r) return { word: 'Closed##session', led: 'calm', moves: false, tone: 'gone' };
  if (needsYou(r)) return { word: 'Needs you', led: 'needs', moves: true, tone: 'need' };
  if (r.state === 'working') return { word: 'Working', led: activityOf(r.activity), moves: true, tone: 'run' };
  if (r.background) return { word: 'Working', led: 'delegating', moves: true, tone: 'run' };
  if (r.backgroundProcs) return { word: 'In the background', led: 'delegating', moves: true, tone: 'run' };
  if (r.failed) return { word: 'Failed', led: 'fault', moves: false, tone: 'bad' };
  return r.state === 'done' ? { word: 'Finished', led: 'check', moves: false, tone: 'done' } : { word: 'Ready', led: 'calm', moves: false, tone: 'idle' };
}

// Under auto-approve, the ask's state line; the user's Allow and Deny keep working in every state.
export const autoLine = (p: PinnedAsk) =>
  p.auto === 'reviewing' ? tr('This session is reviewing it') : p.auto === 'queued' ? tr('Waiting for this session') : p.auto === 'held' ? p.why
    : p.auto === 'left' ? tr('Left to you: {reason}', { reason: p.why ?? '' }) : null;

export const OpenBtn = ({ id, name }: { id: string; name: string }) => (
  <button type="button" className="min" aria-label={tr('Open {name}', { name })} title={tr('Open##verb')} onClick={() => openPeer(id)}><ExtIcon /></button>
);

function askLine(p: PinnedAsk) {
  const { tool, command, summary } = p.ask;
  if (command || tool === 'Bash') return trx('Wants to run {command}', { command: <code dir="ltr">{command ?? summary}</code> });
  return <>{tool}: {summary}</>;
}

// The target's own card for a question the tab answers in place, answered in that session.
function Answer({ target, q }: { target: string; q: PairQuestion }) {
  const d = q.detail!;
  const card = d.kind === 'question'
    ? <QuestionCard item={{ kind: 'permission', id: q.id, tool: 'AskUserQuestion', summary: q.title, answer: null, questions: d.questions }} />
    : (() => {
      const item = { kind: 'rich', id: q.id, name: q.tool, detail: d, partial: false, result: null, seen: false } as RichItem;
      return d.kind === 'round' ? <Round item={item} /> : <Checklist item={item} />;
    })();
  return <Source.Provider value={target}><ChunkGuard><Suspense fallback={null}>{card}</Suspense></ChunkGuard></Source.Provider>;
}

export function TargetRow({ id, data, children }: { id: string; data: PairRow | undefined; children?: ReactNode }) {
  const { row, name = tr('Session') } = usePeer(id);
  const look = lookOf(row);
  const ask = look.tone === 'need' ? data?.asks[0] : undefined;
  const q = look.tone === 'need' && !ask ? data?.questions?.[0] : undefined;
  const sent = useAnswering((s) => !!ask && !!s.ids[ask.ask.id]);
  const [answering, setAnswering] = useState(false);
  const panel = useId();
  const waiting = (data?.asks.length ?? 0) + (data?.questions?.length ?? 0);

  const sub = ask ? askLine(ask) : q?.title ?? data?.now;
  const auto = ask && autoLine(ask);
  const result = data?.result;

  const [open, setOpen] = useState(look.tone === 'need');
  const actions = <div className="pr-acts">
    {ask && <>
      <button type="button" className="pr-btn" disabled={sent} data-robot-react="tense" onClick={() => answerAsk(id, ask.ask.id, false)}>{tr('Deny')}</button>
      <button type="button" className="pr-btn pri" disabled={sent} aria-busy={sent || undefined} data-robot-react="happy" onClick={() => answerAsk(id, ask.ask.id, true)}>{tr('Allow')}</button>
    </>}
    {q && (q.detail
      ? <button type="button" className="pr-btn pri" aria-expanded={answering} aria-controls={panel} onClick={() => setAnswering(!answering)}>{tr('Answer##verb')}</button>
      : !children && <button type="button" className="pr-btn" onClick={() => openPeer(id)}>{tr('Open##verb')}</button>)}
    {['done', 'idle', 'bad'].includes(look.tone) && result && <button type="button" className="pr-btn" onClick={() => showRow(`pair:${result}`) && requestAnimationFrame(() => document.querySelector(`[data-id="pair:${CSS.escape(result)}"]`)?.scrollIntoView({ block: 'center', behavior: 'smooth' }))}>{tr('See result')}</button>}
    {children ? <>
      <OpenBtn id={id} name={name} />
      {look.tone === 'run' && (
        <button type="button" className="min" aria-label={tr('Stop {name}', { name })} title={tr('Stop')} onClick={() => send({ type: 'interrupt', sessionId: id })}>
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><rect x="2.5" y="2.5" width="7" height="7" rx="1.5" fill="currentColor" /></svg>
        </button>
      )}
    </> : !(q && !q.detail) && <OpenBtn id={id} name={name} />}
  </div>;
  const answer = answering && q?.detail && <div className="pr-answer" id={panel}><Answer target={id} q={q} /></div>;
  const status = auto && <small className="pr-sub pr-auto" data-auto={ask!.auto}>{auto}</small>;
  // The animated edit cycle fills the grid and can look like the waiting ring.
  const led = <Led size="sm" pattern={look.led} still={!look.moves || look.led === 'edit'} />;
  if (children) {
    let meta = tr(look.word);
    // Only commands left after the turn: what runs and for how long, instead of the last step.
    const procs = row && row.state !== 'working' && !row.background ? row.backgroundProcs : undefined;
    if (procs) meta = tr('In the background · {time}', { time: runFor(Date.now() - procs.since) });
    else if (look.tone === 'run') {
      const elapsed = data?.since && Math.max(0, Math.floor((Date.now() - data.since) / 60_000));
      meta = data?.now || meta;
      if (elapsed != null) meta += ' · ' + tr('{n} min', { n: elapsed });
    } else if (row && !look.moves) {
      const at = row.doneAt || row.lastActive;
      const minutes = Math.floor((Date.now() - at) / 60_000);
      const age = minutes > 0 && minutes < 60 ? tr('{n}m ago', { n: minutes }) : ago(at, true);
      meta = look.tone === 'bad' ? tr('Stopped##linked') : tr('Ready');
      if (at) meta = look.tone === 'bad' ? [meta, age].join(' · ') : tr('Done · {ago}', { ago: age });
    }
    return <li className="pl-row" data-tone={look.tone}>
      <button type="button" className="pl-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
        {led}<b dir="auto" title={name}>{name}</b><small title={meta}>{meta}</small>
        <span aria-hidden="true">{open ? '▾' : '▸'}</span>
      </button>
      {open && <div className="pl-detail">
        {look.tone === 'need' && sub && <div dir="auto">{sub}{waiting > 1 && <span className="pr-more"> +{waiting - 1}</span>}</div>}
        {procs && row && <div dir="auto">{backgroundTitle(row)}</div>}
        {status}{actions}{answer}{children}
      </div>}
    </li>;
  }
  return (
    <li className="pr-row" data-tone={look.tone}>
      <div className="pr-line">
        {led}
        <div className="pr-n">
          <span className="pr-top"><b dir="auto" title={name}>{name}</b><span className="pr-word">{tr(look.word)}</span>{waiting > 1 && <span className="pr-more">+{waiting - 1}</span>}</span>
          {sub && <small className="pr-sub" dir="auto">{sub}</small>}
          {status}
        </div>
        {actions}
      </div>
      {answer}
    </li>
  );
}
