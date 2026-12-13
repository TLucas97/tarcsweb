import { tr } from './i18n.ts';
import { memo, useState, type ReactNode } from 'react';
import type { PinnedAsk, RelayFrom } from '../../server/protocol.ts';
import { Source, useStore } from './store.ts';
import { openSession } from './socket.ts';
import { baseName } from './bits.tsx';
import { answerAsk, useAnswering } from './answering.ts';
import { DiffFrame } from './Tools.tsx';

// Cards and asks from other sessions shown in a main's or a controller's tab. Loads once one reaches it.

type Named = { sessionId: string; name: string };
function goSession(r: Named) {
  if (useStore.getState().roster.some((x) => x.id === r.sessionId)) openSession(r.sessionId);
  else useStore.setState({ notice: tr('{name} is closed', { name: r.name }), noticeInfo: true });
}

// Another session's card in its main's or controller's conversation: a strip naming that session, then the card, which answers there.
export function RelayedCard({ id, from, gone, children }: { id: string; from: RelayFrom; gone: boolean; children: ReactNode }) {
  return (
    <div className="cmd-relay" data-id={id}>
      <div className="cmd-relay-h">
        <button type="button" title={tr('Go to {name} · {path}', { name: from.name, path: from.cwd })} onClick={() => goSession(from)}><b dir="auto">{from.name}</b> · {baseName(from.cwd)}</button>
        {gone && <span>{tr("No longer waiting")}</span>}
      </div>
      <Source.Provider value={from.sessionId}><div className="cmd-relay-b" inert={gone}>{children}</div></Source.Provider>
    </div>
  );
}

// One plain permission waiting in a sub-session; Allow and Deny answer it there.
const Pin = memo(function Pin({ p }: { p: PinnedAsk }) {
  const { ask } = p;
  const sent = useAnswering((s) => !!s.ids[ask.id]);
  const [diff, setDiff] = useState(false);
  const what = ask.command ?? ask.summary;
  return (
    <div className="hub tq cmd-pin need">
      <i className="d"></i>
      <span className="tx" title={`${p.name} · ${p.cwd}\n${ask.tool}: ${what}`}>
        <span className="tq-w"><button type="button" className="cmd-sn" title={tr('Go to {name}', { name: p.name })} onClick={() => goSession({ sessionId: ask.sessionId, name: p.name })}><b dir="auto">{p.name}</b></button> · {baseName(p.cwd)}{ask.title ? ` · ${ask.title}` : ''}</span>
        <b>{ask.tool}</b> <span className="mono">{what}</span>
      </span>
      {ask.detail && <button className="hu-act" aria-expanded={diff} onClick={() => setDiff(!diff)}>{tr(diff ? 'Hide' : 'Diff')}</button>}
      <button className="hu-act" disabled={sent} data-robot-react="tense" onClick={() => answerAsk(ask.sessionId, ask.id, false)}>{tr("Deny")}</button>
      <button className="hu-act allow" disabled={sent} data-robot-react="happy" onClick={() => answerAsk(ask.sessionId, ask.id, true)}>{tr("Allow")}</button>
      {diff && ask.detail && <div className="tq-d"><DiffFrame d={ask.detail} state={null} /></div>}
    </div>
  );
});

// A main session's tab: the plain permissions waiting in its sub-sessions, above the message box until answered.
export function GroupPins() {
  const asks = useStore((s) => (s.current ? s.maps[s.current]?.groupAsks : undefined));
  if (!asks?.length) return null;
  return (
    <div className="cmd-pins" role="region" aria-label={tr('Asks waiting in {where}', { where: tr('sub-sessions') })}>
      {asks.length > 1 && <div className="cmd-pins-h">{tr('{n} asks waiting in {where}', { n: asks.length, where: tr('sub-sessions') })}</div>}
      {asks.map((p) => <Pin key={p.id} p={p} />)}
    </div>
  );
}
