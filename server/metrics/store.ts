import { MessageChannel, Worker } from 'node:worker_threads';
import { join } from 'node:path';
import { CACHE_DIR } from '../config.ts';
import { tuning } from '../profile.ts';
import type { Incident, MetricsCompare, ToolRun, TurnTimeline } from '../protocol.ts';
import type { Turn } from './history.ts';

export type Entry = ToolRun | Turn | Incident;
export type Request =
  | { type: 'write'; entries: Entry[] }
  | { type: 'turns'; sessionId: string }
  | { type: 'compare'; weeks: number }
  | { type: 'list' }
  | { type: 'get'; id: string }
  | { type: 'filed'; id: string; issue: Incident['issue'] }
  // An incident or a turn is deleted; a week row is hidden up to now; clearing weeks counts from now on.
  | { type: 'dismiss'; scope: 'incident' | 'turn' | 'week'; id: string; sessionId?: string }
  | { type: 'clear'; scope: 'incidents' | 'turns' | 'weeks'; sessionId?: string }
  | { type: 'drain' };

let worker: Worker | undefined;
let notify: ((items: Incident[]) => void) | undefined;
let timer: NodeJS.Timeout | undefined;
const batch = new Set<Entry>(); // Coalesce edits by identity, flush at 500 entries or the profile deadline.

function database() {
  if (!worker) {
    worker = new Worker(new URL('./worker.ts', import.meta.url), {
      workerData: { dir: join(CACHE_DIR, 'metrics'), ...tuning() }, execArgv: [],
    });
    worker.on('message', (items: Incident[]) => notify?.(items));
    worker.on('error', err => console.error('[metrics]', err));
    worker.on('exit', () => { worker = undefined; });
    worker.unref();
  }
  return worker;
}

export function watchIncidents(listener: typeof notify) {
  notify = listener;
  database();
}

export function flush() {
  clearTimeout(timer);
  timer = undefined;
  if (!batch.size) return;
  database().postMessage({ request: { type: 'write', entries: [...batch] } satisfies Request });
  batch.clear();
}

export function record(entry: Entry) {
  batch.add(entry);
  if (batch.size >= 500) flush();
  else timer ??= setTimeout(flush, tuning().metricsFlushMs).unref();
}

function query<T>(request: Request): Promise<T> {
  flush();
  const { port1, port2 } = new MessageChannel();
  return new Promise((resolve, reject) => {
    port1.once('message', resolve);
    port1.once('close', () => reject(new Error('Metrics database unavailable')));
    database().postMessage({ request, port: port2 }, [port2]);
  });
}

export const turns = (sessionId: string) => query<TurnTimeline[]>({ type: 'turns', sessionId });
export const comparison = (weeks: number) => query<MetricsCompare>({ type: 'compare', weeks });
export const incidents = () => query<Incident[]>({ type: 'list' });
export const incident = (id: string) => query<Incident | undefined>({ type: 'get', id });
export const filed = (id: string, issue: Incident['issue']) => query<void>({ type: 'filed', id, issue });
export const dismiss = (scope: 'incident' | 'turn' | 'week', id: string, sessionId?: string) => query<void>({ type: 'dismiss', scope, id, sessionId });
export const clear = (scope: 'incidents' | 'turns' | 'weeks', sessionId?: string) => query<void>({ type: 'clear', scope, sessionId });
export const drain = () => query<void>({ type: 'drain' });
