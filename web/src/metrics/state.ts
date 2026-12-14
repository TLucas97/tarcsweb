import { create } from 'zustand';
import type { Incident, IncidentDryRun, MetricsCompare, ServerMessage, ToolCategory, TurnTimeline } from '../../../server/protocol.ts';
import { tr } from '../i18n.ts';

type MetricsMessage = Extract<ServerMessage, { type: 'metrics-turns' | 'incidents' | 'metrics-compare' | 'incident-filed' }>;
// One issue being filed at a time; dryRun is what a CW_INCIDENT_DRY_RUN server would have filed.
export type Filing = { id: string; req: string; state: 'filing' | 'filed' | 'failed' | 'dry'; url?: string; error?: string; dryRun?: IncidentDryRun };

// turns keeps only the session on screen; the pane reloads it on switch.
type Metrics = { turns: { sessionId: string; list: TurnTimeline[] } | null; incidents: Incident[] | null; compare: MetricsCompare | null; filing: Filing | null };
export const useMetrics = create<Metrics>(() => ({ turns: null, incidents: null, compare: null, filing: null }));

export function applyMetrics(m: MetricsMessage) {
  switch (m.type) {
    case 'metrics-turns': return useMetrics.setState({ turns: { sessionId: m.sessionId, list: m.turns } });
    case 'incidents': return useMetrics.setState({ incidents: m.items });
    case 'metrics-compare': {
      const { type: _, ...compare } = m;
      return useMetrics.setState({ compare });
    }
    case 'incident-filed': {
      const f = useMetrics.getState().filing;
      if (f?.id !== m.id || f.req !== m.req) return;
      const state = m.dryRun ? 'dry' : m.url ? 'filed' : 'failed';
      return useMetrics.setState({ filing: { ...f, state, url: m.url ?? undefined, dryRun: m.dryRun, error: state === 'failed' ? m.error ?? tr('Could not create the issue.') : undefined } });
    }
  }
}

// Seven colors for the timeline: the five the user asked about, everything else together, and the model's own time.
export type Group = 'browser' | 'build' | 'devserver' | 'capture' | 'agent' | 'user' | 'other';
export const GROUPS: Group[] = ['browser', 'build', 'devserver', 'capture', 'agent', 'other', 'user'];
export const groupOf = (c: ToolCategory): Group => (c === 'browser' || c === 'build' || c === 'devserver' || c === 'capture' || c === 'agent' || c === 'user' ? c : 'other');
export const groupName = (g: Group | 'model') => tr({
  browser: 'Browser', build: 'Builds', devserver: 'Dev servers', capture: 'Captures', agent: 'Subagents', other: 'Other tools', user: 'Waiting for you', model: 'Model',
}[g]);
export const categoryName = (c: ToolCategory) => tr({
  browser: 'Browser', build: 'Builds', devserver: 'Dev servers', capture: 'Captures', agent: 'Subagents', shell: 'Shell', file: 'Files',
  web: 'Web', mcp: 'MCP', user: 'Waiting for you', code: 'Code programs', other: 'Other',
}[c]);

const num = (n: number, digits: number) => n.toLocaleString(undefined, { maximumFractionDigits: digits });
// 0.4 s, 9.4 s, 48 s, 2 min 10 s, 23 min, 1 h 5 min.
export function span(ms: number) {
  if (ms < 10_000) return tr('{n} s', { n: num(ms / 1000, 1) });
  const s = Math.round(ms / 1000);
  if (s < 60) return tr('{n} s', { n: s });
  const m = Math.floor(s / 60);
  if (m < 10 && s % 60) return tr('{m} min {s} s', { m, s: s % 60 });
  if (m < 60) return tr('{n} min', { n: m });
  return tr('{h} h {m} min', { h: Math.floor(m / 60), m: m % 60 });
}
