import { Suspense, lazy, useRef, useState, type MouseEvent } from 'react';
import { createPortal } from 'react-dom';
import type { PairRow } from '../../server/protocol.ts';
import { PairIcon } from './bits.tsx';
import { tr } from './i18n.ts';
import { OpenBtn, TargetRow, lookOf } from './PairRow.tsx';
import { autopilotOf, controllerOf, controlsOf, openPeer, setAutopilot, unpair, usePeer } from './pairing.ts';
import { send } from './socket.ts';
import { savedTab } from './sideState.ts';
import { currentSummary, useStore } from './store.ts';
import { ChunkGuard } from './Stale.tsx';

const AgentLog = lazy(() => import('./AgentChat.tsx').then((m) => ({ default: m.AgentLog })));
const NewLinkedPop = lazy(() => import('./PairOpen.tsx').then((m) => ({ default: m.NewLinkedPop })));

const PlusIcon = () => <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><path d="M6 1.5v9M1.5 6h9" /></svg>;
const ChevIcon = () => <svg className="pair-chev" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M3.5 2 6.5 5l-3 3" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>;

function AutopilotSwitch({ sessionId }: { sessionId: string }) {
  const on = useStore((s) => autopilotOf(s.roster.find((r) => r.id === sessionId)));
  return (
    <button type="button" role="switch" className="pl-auto" aria-checked={on} onClick={() => setAutopilot(sessionId, !on)}>
      <i aria-hidden="true"></i><span>{tr('Autopilot')}</span>
    </button>
  );
}

const AGENT_WORD: Record<PairRow['agents'][number]['state'], string> = { running: 'Working', waiting: 'Needs you', done: 'Finished##agent', failed: 'Failed', stopped: 'Stopped' };

// The row goes away under the pointer or the focus; a keyboard click lands back on the rail.
function UnpairBtn({ controller, target, name }: { controller: string; target: string; name: string }) {
  const go = (e: MouseEvent) => {
    void unpair(controller, target);
    if (e.detail === 0) requestAnimationFrame(() => (document.getElementById('sc-t-pair') ?? document.getElementById(`sc-t-${savedTab()}`))?.focus());
  };
  return (
    <button type="button" className="min pl-unpair" aria-label={tr('Unpair {name}', { name })} title={tr('Unpair##linked')} onClick={go}>
      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="m18.84 12.25 1.72-1.71h-.02a5 5 0 0 0-7.07-7.07l-1.72 1.71M5.17 11.75l-1.71 1.71a5 5 0 0 0 7.07 7.07l1.71-1.71M8 2v3M2 8h3M16 22v-3M22 16h-3" />
      </svg>
    </button>
  );
}

const priority = { need: 0, run: 1, done: 2, idle: 2, bad: 3, gone: 4 };
function Target({ id, controller, live, data, log, onLog }: {
  id: string; controller: string; live: boolean; data: PairRow | undefined; log: string | null; onLog: (agent: string | null) => void;
}) {
  const { row, name = tr('Session') } = usePeer(id);
  const agents = data?.agents ?? [];
  const queued = data?.queued ?? 0;
  const disabled = !row || (row.accountId ?? 'main') !== 'main';
  return (
    <TargetRow id={id} data={data}>
      {queued > 0 && <div className="pair-q">{tr('{n} queued', { n: queued })}</div>}
      {agents.length > 0 && (
        <div className="pair-agl">
          <ul className="pair-ags">
            {agents.map((a) => {
              const open = log === a.id;
              const running = a.state === 'running' || a.state === 'waiting';
              return (
                <li key={a.id}>
                  <button type="button" className="pair-ag" data-state={a.state} aria-expanded={open} onClick={() => onLog(open ? null : a.id)}>
                    <i aria-hidden="true"></i>
                    <span className="pair-an" dir="auto">{a.name}</span>
                    <small>{running && a.state !== 'waiting' && a.now ? a.now : tr(AGENT_WORD[a.state])}</small>
                    <ChevIcon />
                  </button>
                  {/* Off screen it would keep asking for news. */}
                  {open && live && <ChunkGuard><Suspense fallback={<div className="pair-log" />}><AgentLog a={a} sessionId={id} /></Suspense></ChunkGuard>}
                </li>
              );
            })}
            {data!.more > 0 && <li><button type="button" className="pair-ag" onClick={() => openPeer(id)}><small>{tr('+{n} more', { n: data!.more })}</small></button></li>}
          </ul>
        </div>
      )}
      <div className="pl-settings">
        <button type="button" className="pl-auto" role="switch" disabled={disabled} aria-checked={!!data?.auto}
          onClick={() => send({ type: 'pair-auto', sessionId: controller, target: id, on: !data?.auto })}>
          <i aria-hidden="true" />{tr('Approve safe asks')}
        </button>
        <button type="button" className="pl-auto" role="switch" disabled={disabled} aria-checked={!!data?.direct}
          onClick={() => send({ type: 'pair-direct', sessionId: controller, target: id, direct: !data?.direct })}>
          <i aria-hidden="true" />{tr('Send without card')}
        </button>
        <UnpairBtn controller={controller} target={id} name={name} />
      </div>
    </TargetRow>
  );
}

function Controller({ id, self }: { id: string; self: string }) {
  const { row, name = tr('Session') } = usePeer(id);
  return (
    <div className="pl-root">
      <span className="pair-ic"><PairIcon /></span>
      <div className="pair-n"><b dir="auto" title={name}>{name}</b><small>{tr('Controls this session')}</small></div>
      <OpenBtn id={id} name={name} />
      {controlsOf(row).includes(self) && <UnpairBtn controller={id} target={self} name={name} />}
    </div>
  );
}

export default function Pairs({ on, live, full, slot }: { on: boolean; live: boolean; full: boolean; slot: HTMLElement | null }) {
  const session = useStore(currentSummary);
  const rows = useStore((s) => (s.current ? s.maps[s.current]?.pairs : undefined));
  // One log at a time, "<session> <agent>".
  const [log, setLog] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const addBtn = useRef<HTMLButtonElement>(null);
  const by = controllerOf(session);
  const roster = useStore((s) => s.roster);
  const targets = controlsOf(session).map((id) => ({
    id, tone: lookOf(roster.find((r) => r.id === id)).tone, data: rows?.find((r) => r.id === id),
  })).sort((a, b) => priority[a.tone] - priority[b.tone]);
  return (
    <>
      {on && slot && session && !by && createPortal(<AutopilotSwitch sessionId={session.id} />, slot)}
      <div className={`pair-pane${full ? ' full' : ''}`} id="sc-pair" role="tabpanel" aria-labelledby="sc-t-pair" hidden={!on}>
        {session && !by && (
          <div className="pl-tree">
            <ul className="pl-kids">
              {targets.map(({ id, tone, data }) => (
                <Target
                  key={`${session.id}:${id}:${tone === 'need'}`} id={id} controller={session.id} live={live} data={data}
                  log={log?.startsWith(`${id} `) ? log.slice(id.length + 1) : null} onLog={(a) => setLog(a && `${id} ${a}`)}
                />
              ))}
            </ul>
            <button type="button" ref={addBtn} className="pl-add" aria-expanded={adding} onClick={() => setAdding(!adding)}><PlusIcon />{tr('Linked session')}</button>
            {adding && <ChunkGuard><Suspense fallback={null}><NewLinkedPop anchor={addBtn} sessionId={session.id} onClose={() => setAdding(false)} /></Suspense></ChunkGuard>}
          </div>
        )}
        {session && by && <Controller id={by} self={session.id} />}
      </div>
    </>
  );
}
