import { randomUUID } from 'node:crypto';
import type { EarlyExit, Incident, Provider, ServerEvent, StuckCall, ToolOutcome, ToolRun } from '../protocol.ts';
import { tuning } from '../profile.ts';
import { categorize, waitsForUser } from './categories.ts';
import type { Turn } from './history.ts';
import { limitFor } from './limits.ts';
import { flush, record } from './store.ts';

type Host = { id: string; name: string; provider: Provider };
// since: when detection last started counting (a permission answer restarts it); the run keeps its real start.
type Call = { run: ToolRun; incident?: Incident; since?: number };
const open = new Map<ToolRun, RunObserver>(); // Global FIFO, capped at tuning().metricsOpen.
let timer: NodeJS.Timeout | undefined;

function arm() {
  if (timer || !open.size) return;
  timer = setTimeout(() => {
    timer = undefined;
    const now = Date.now();
    for (const owner of new Set(open.values())) owner.detect(now);
    arm();
  }, tuning().metricsTickMs).unref();
}

export class RunObserver {
  private host: Host;
  private changed: () => void;
  private turn?: Turn;
  private calls = new Map<string, Call>(); // Subset of the global open calls.
  private seen = new Set<string>(); // Last 2048 IDs, including detail updates after a result.
  private permissions = new Map<string, string>(); // At most metricsOpen cards, cleared on turn end.
  stuck?: StuckCall;
  earlyExit?: EarlyExit;

  constructor(host: Host, changed: () => void) {
    this.host = host;
    this.changed = changed;
  }

  begin(id?: string, text = '') {
    if (!this.turn) {
      this.turn = { sessionId: this.host.id, turn: id ?? randomUUID(), prompt: '', start: Date.now(), end: null };
      if (this.earlyExit) {
        this.earlyExit = undefined;
        this.changed();
      }
    } else if (!text || this.turn.prompt) return;
    this.turn.prompt = text.trim().slice(0, 240).replace(/\s+/g, ' ').slice(0, 120);
    record(this.turn);
  }

  hiddenResult(id: string, error: string | null) {
    const run = this.calls.get(id)?.run;
    if (run && run.tool !== 'mcp__app__generate_image') this.observe({ type: 'tool-result', id, error });
  }

  observe(e: ServerEvent, input?: unknown) {
    switch (e.type) {
      case 'status': return e.state === 'working' ? this.begin() : this.end();
      case 'user': if (!e.queued) this.begin(e.id, e.text); return;
      case 'turn-end': return this.end();
      case 'permission': {
        // Codex and OpenCode issue a card ID independent of the item ID.
        const candidates = [...this.calls.values()].filter(({ run }) => run.tool === e.tool);
        const match = candidates.find(({ run }) => e.summary.startsWith(run.label) || e.command?.startsWith(run.label));
        const id = e.id.startsWith('codex:') ? (match ?? candidates.at(-1))?.run.id ?? e.id : e.id;
        if (this.permissions.size < tuning().metricsOpen) this.permissions.set(e.id, id);
        if (this.stuck?.id === id) this.detect(Date.now(), false);
        return;
      }
      case 'permission-resolved': {
        this.permissions.delete(e.id);
        // Time spent waiting for the answer is not the call hanging: detection counts again from here.
        if (!this.permissions.size) for (const call of this.calls.values()) call.since = Date.now();
        return;
      }
      case 'tool-result':
        // Only the call's own timeouts (MCP request, Playwright, Bash limit); a failing command that prints "timeout" is an error.
        return this.finish(e.id, e.error === null ? 'ok'
          : /RequestTimeout|MCP error -32001|Request timed out|tool "[^"]+" timed out after|TimeoutError|Timeout \d+ ?ms exceeded|Command timed out/i.test(e.error.slice(0, 300)) ? 'timeout' : 'error');
      case 'tool': {
        if (e.partial || this.seen.has(e.id) || this.calls.has(e.id)) return;
        this.seen.add(e.id);
        if (this.seen.size > 2048) this.seen.delete(this.seen.values().next().value!);
        if (open.size >= tuning().metricsOpen) {
          const [oldest, owner] = open.entries().next().value!;
          owner.finish(oldest.id, 'interrupted');
        }
        this.begin();
        const args = input as { command?: unknown; run_in_background?: boolean; check?: boolean } | undefined;
        const summary = typeof args?.command === 'string' ? args.command : e.summary;
        const background = args?.run_in_background === true;
        const bg = background || e.verb === 'background' || (e.name === 'Bash' && /(?:^|[^&>])&\s*$/.test(summary));
        const run: ToolRun = {
          sessionId: this.host.id, turn: this.turn!.turn, provider: this.host.provider, id: e.id, tool: e.name,
          ...categorize(e.name, summary, args?.check === true || e.verb.startsWith('Checking the ')), parent: e.parent, background: bg || undefined,
          start: Date.now(), end: null, ms: null, outcome: null,
        };
        open.set(run, this);
        this.calls.set(e.id, { run });
        if (e.parent && this.stuck?.id === e.parent) this.detect(run.start, false);
        record(run);
        arm();
        return;
      }
    }
  }

  detect(now: number, discover = true) {
    const blocked = new Set(this.permissions.values());
    for (const { run } of this.calls.values()) if (run.parent) blocked.add(run.parent);
    let oldest: StuckCall | undefined;
    // A card waiting on the user holds the whole turn (a code program's child asks before its own call shows up).
    for (const call of this.permissions.size ? [] : this.calls.values()) {
      const { run } = call;
      const { id, tool, label, category } = run;
      const start = call.since ?? run.start;
      const limitMs = limitFor(category);
      if (limitMs === null || run.background || blocked.has(id) || waitsForUser.test(tool) || now - start < limitMs) continue;
      if (!call.incident) {
        if (!discover) continue;
        run.stuck = true;
        record(run);
        call.incident = this.incident(run, 'stuck');
      }
      oldest ??= { id, tool, label, category, since: start, limitMs };
    }
    if (this.stuck?.id !== oldest?.id) {
      this.stuck = oldest;
      this.changed();
    }
  }

  private incident(run: ToolRun, kind: 'stuck' | 'timeout') {
    const { sessionId, provider, tool, category, label, start, ms, outcome } = run;
    const item: Incident = { id: randomUUID(), sessionId, sessionName: this.host.name, provider, tool, category, label,
      kind, at: start, ms, outcome, open: run.end === null, logs: [] };
    record(item);
    return item;
  }

  private finish(id: string, outcome: ToolOutcome) {
    const call = this.calls.get(id);
    if (!call) return;
    const { run, incident } = call;
    this.calls.delete(id);
    open.delete(run);
    if (!open.size) {
      clearTimeout(timer);
      timer = undefined;
    }
    run.end = Date.now();
    run.ms = run.end - run.start;
    run.outcome = outcome;
    record(run);
    if (incident) record({ ...incident, ms: run.ms, outcome, open: false });
    if (outcome === 'timeout') this.incident(run, 'timeout');
    if (this.stuck?.id === id) this.detect(run.end, false);
  }

  end() {
    if (!this.turn) return;
    const changed = !!this.stuck;
    this.stuck = undefined;
    this.permissions.clear();
    for (const id of this.calls.keys()) this.finish(id, 'interrupted');
    this.turn.end = Date.now();
    record(this.turn);
    this.turn = undefined;
    flush();
    if (changed) this.changed();
  }

  exited(exit: EarlyExit, path: string | null) {
    this.earlyExit = exit;
    const { id: sessionId, name: sessionName, provider } = this.host;
    record({ id: randomUUID(), kind: 'early-exit', sessionId, sessionName, provider, tool: 'Bash',
      ...categorize('Bash', exit.name), at: exit.at - exit.ms, ms: exit.ms, outcome: 'error', open: false,
      logs: path ? [{ label: 'Output', path }] : [] });
    this.changed();
  }
}
