import type { SessionSummary } from '../../server/protocol.ts';
import { tr } from './i18n.ts';

// Agents or background commands still at work after the turn ended; the server leaves dev servers out.
export const atBackground = (r: SessionSummary) => r.background || !!r.backgroundProcs;

// Seconds under a minute, then minutes.
export function runFor(ms: number) {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return tr('{n} s', { n: s });
  const m = Math.floor(s / 60);
  return m < 60 ? tr('{n} min', { n: m }) : tr('{h} h {m} min', { h: Math.floor(m / 60), m: m % 60 });
}

// The tooltip of a session at work in the background: agents keep their words, commands get count, name and time.
export function backgroundTitle(r: SessionSummary, now = Date.now()) {
  const p = r.backgroundProcs;
  if (r.background || !p) return tr('Agents running in the background');
  return tr(p.count === 1 ? '{n} process · {name} · {time}' : '{n} processes · {name} · {time}', { n: p.count, name: p.name, time: runFor(now - p.since) });
}
