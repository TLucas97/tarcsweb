import type { Panel } from '../protocol.ts';
import { tr } from '../i18n.ts';
import type { AgentTracker } from '../agents.ts';
import { tuning } from '../profile.ts';
import { guard } from './util.ts';

const FAILED_MAX = 10;

// Rows whose JSON changed since the last send, and the id list when it changed; sent is rebuilt in the current order.
export function diffRows(rows: { id: string }[], sent: Map<string, string>) {
  const prev = new Map(sent);
  const before = [...prev.keys()];
  const changed: string[] = [];
  let moved = rows.length !== before.length;
  sent.clear();
  for (const [i, r] of rows.entries()) {
    const j = JSON.stringify(r);
    if (prev.get(r.id) !== j) changed.push(j);
    if (before[i] !== r.id) moved = true;
    sent.set(r.id, j);
  }
  return { changed, order: moved ? JSON.stringify(rows.map((r) => r.id)) : null };
}

export type PanelHost = {
  id: string;
  tracker: () => AgentTracker;
  mapListening: () => boolean;
  mapChanged: () => void;
  onChange: () => void;
  speak: (name: string, done: (spoken: string | null) => void) => void;
};

// The agents panel's live feed: coalesced row patches, plus the failed-agent list the heads-ups read.
export class PanelFeed {
  private host: PanelHost;
  private listeners = new Set<(json: string) => void>();
  private timer: ReturnType<typeof setTimeout> | null = null;
  private refresh = false;
  // Only tracked rows touched since the last flush.
  private dirtyText = new Set<string>();
  // What the panel's clients hold, as row JSON by id in order, so a tick sends only what changed.
  private sentAgents = new Map<string, string>();
  private sentProcs = new Map<string, string>();
  private sentActive = false;
  // Failed subagent rows for the heads-up list, refreshed with the panel; newest first, capped at FAILED_MAX.
  failedAgents: { id: string; name: string; error: string; endedAt: number }[] = [];
  private failedKey = '';
  // Agents running and the background commands the roster shows, as one key.
  private background = 'false|';
  // The tracker's process key the map was last asked to rebuild for.
  private mapProcs = '';
  // Only names present in the latest panel are retained.
  private spoken = new Map<string, { value: string | null }>();

  constructor(host: PanelHost) {
    this.host = host;
  }

  // The new client gets the whole panel; everyone gets the same serialized patches after that.
  subscribe(fn: (json: string) => void) {
    this.flush(false);
    const full = `${this.head(this.sentActive)},"full":true,"agents":[${[...this.sentAgents.values()].join(',')}],"procs":[${[...this.sentProcs.values()].join(',')}]}`;
    this.listeners.add(fn);
    fn(full);
    return () => this.listeners.delete(fn);
  }

  private head(active: boolean) {
    return `{"type":"panel","sessionId":${JSON.stringify(this.host.id)},"active":${active}`;
  }

  // Reconcile order and process rows after a state change or on subscribe.
  private flush(translateNames: boolean) {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.refresh = false;
    this.dirtyText.clear();
    const p = this.host.tracker().snapshot();
    const names = new Set(p.agents.filter((a) => !a.main && !a.parent).map((a) => a.name));
    for (const name of this.spoken.keys()) if (!names.has(name)) this.spoken.delete(name);
    p.agents = p.agents.map((a) => {
      if (a.main || a.parent) return a;
      const name = a.name;
      let entry = this.spoken.get(name);
      if (!entry && !translateNames && (a.state === 'running' || a.state === 'waiting')) this.refresh = true;
      if (!entry && translateNames && (a.state === 'running' || a.state === 'waiting')) {
        const pending = { value: null as string | null };
        entry = pending;
        this.spoken.set(name, pending);
        this.host.speak(name, (spoken) => {
          if (this.spoken.get(name) !== pending || !spoken) return;
          pending.value = spoken;
          this.changed();
        });
      }
      return entry?.value ? { ...a, spoken: entry.value } : a;
    });
    this.noteFailed(p);
    const agents = diffRows(p.agents, this.sentAgents);
    const procs = diffRows(p.procs, this.sentProcs);
    const any = agents.changed.length || procs.changed.length || agents.order || procs.order || p.active !== this.sentActive;
    this.sentActive = p.active;
    if (any && this.listeners.size) {
      const order = `${agents.order ? `,"agentOrder":${agents.order}` : ''}${procs.order ? `,"procOrder":${procs.order}` : ''}`;
      const patch = `${this.head(p.active)},"full":false,"agents":[${agents.changed.join(',')}],"procs":[${procs.changed.join(',')}]${order}}`;
      for (const fn of this.listeners) fn(patch);
    }
  }

  textChanged(id: string) {
    if (!this.listeners.size) return;
    this.dirtyText.add(id);
    this.schedule();
  }

  private flushText() {
    const tracker = this.host.tracker();
    const changed: string[] = [];
    for (const id of this.dirtyText) {
      const row = tracker.agentRow(id);
      if (!row || !this.sentAgents.has(id)) continue;
      const spoken = !row.main && !row.parent && this.spoken.get(row.name)?.value;
      const json = JSON.stringify(spoken ? { ...row, spoken } : row);
      if (json === this.sentAgents.get(id)) continue;
      this.sentAgents.set(id, json);
      changed.push(json);
    }
    this.dirtyText.clear();
    if (!changed.length) return;
    const patch = `${this.head(this.sentActive)},"full":false,"agents":[${changed.join(',')}],"procs":[]}`;
    for (const fn of this.listeners) fn(patch);
  }

  changed() {
    const tracker = this.host.tracker();
    // The map reads only process counts from the tracker; subagent text deltas leave it as it was.
    const procs = tracker.procState().key;
    // The dock shows background work, so the roster hears when it starts or stops.
    const work = tracker.backgroundProcs();
    const bg = `${tracker.agentsRunning()}|${work ? `${work.count}|${work.since}|${work.name}` : ''}`;
    if (procs !== this.mapProcs || bg !== this.background) {
      this.mapProcs = procs;
      this.host.mapChanged();
    }
    if (bg !== this.background) {
      this.background = bg;
      this.host.onChange();
    }
    this.refresh = true;
    this.schedule();
  }

  private schedule() {
    this.timer ??= setTimeout(() => guard('panel flush', () => {
      this.timer = null;
      if (this.listeners.size) {
        if (this.refresh) this.flush(true);
        else this.flushText();
      } else {
        this.dirtyText.clear();
        if (this.refresh && this.host.mapListening()) this.noteFailed(this.host.tracker().snapshot());
      }
    }), tuning().panelMs);
  }

  private noteFailed(p: Panel) {
    const rows = p.agents.filter((a) => !a.main && a.state === 'failed' && a.kind !== 'workflow');
    rows.sort((x, y) => (y.endedAt ?? 0) - (x.endedAt ?? 0));
    const top = rows.slice(0, FAILED_MAX);
    const key = top.map((a) => `${a.id}:${a.endedAt}`).join('|');
    if (key === this.failedKey) return;
    this.failedKey = key;
    this.failedAgents = top.map((a) => ({ id: a.id, name: a.name, error: a.summary || a.now || a.said || tr('See the agent for details'), endedAt: a.endedAt ?? 0 }));
    this.host.mapChanged();
  }
}
