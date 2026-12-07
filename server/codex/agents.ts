import { readFile, stat } from 'node:fs/promises';
import { resolve } from 'node:path';
import { codexFast, firstSentence, type AgentLive, type AgentRow, type AgentState, type AgentText, type CodexSpeed, type DiffDetail, type DiffLine, type FileTouch, type Mode, type Steps, type WatchEntry, type WatchSub } from '../protocol.ts';
import { diffHunks, unpatch } from '../changes.ts';
import { displayPath, failBrief, oneLine } from '../text.ts';
import { lastStamp, type AgentTracker } from '../agents.ts';
import { cardCommand } from '../tools.ts';
import { agentResultNote, agentSummary, reportCut, say } from '../modelText.ts';
import { tr } from '../i18n.ts';
import { errorMessage } from './main.ts';
import { codexAccount } from './account.ts';
import { codex } from './client.ts';
import { tuning } from '../profile.ts';
import { hiddenThreads } from './hidden.ts';
import { CLAUDE_DOCS, NATIVE_AGENTS_OFF, startThread, TurnAnswer, type ApprovalDecision, type CodexApproval, type CodexEvent, type CodexThread } from './threads.ts';
import type { FileUpdateChange, ThreadItem, TurnError, TurnPlanStep } from './types.ts';
import type { AskFacts } from '../destructive.ts';

const TEXT_MAX = 6000;
const TASK_MAX = 4000;
const RESULT_MAX = 12000;
// What the main agent reads of a report; the panel keeps up to RESULT_MAX.
const REPORT_MAX = 6000;
const SAID_MAX = 400;
// Finished rows kept in the panel; follow-ups per agent; file-change items remembered for approval cards.
const KEEP = 30;
const FOLLOW_MAX = 20;
const ITEMS_MAX = 50;
// A finished agent's thread stays open this long for follow-ups, then lets the app-server idle out.
const IDLE_CLOSE_MS = 15 * 60_000;
const READ_MAX = 2_000_000;
const DIFF_MAX = 400;
// Activity entries kept per agent (oldest dropped first), output kept per command, one-line summary length.
const ACTS_MAX = 200;
const OUT_MAX = 600;
const SUMMARY_MAX = 120;
// A message's whole body kept on its activity entry, and the head of the one streaming, for the agent chat view.
const ACT_TEXT_MAX = 4000;
const LIVE_MAX = 12000;

const devNote = () => say(`You run as a background subagent of another coding agent (Claude Code or Codex, in the tarcsweb web UI). The user watches you in an agents panel.
- For work with 3 or more steps, keep your plan up to date with the plan tool; the panel shows it as your progress.
- End with a short report for the agent that started you: what you did, the files you changed, and anything left undone or uncertain.`,
`Você roda como subagente em segundo plano de outro agente de código (Claude Code ou Codex, na interface web tarcsweb). O usuário acompanha você em um painel de agentes.
- Para trabalho com 3 ou mais passos, mantenha o seu plano atualizado com a ferramenta de plano; o painel o mostra como o seu progresso.
- Termine com um relatório curto para o agente que iniciou você: o que você fez, os arquivos que mudou e o que ficou por fazer ou incerto.
- Escreva suas mensagens, o plano e o relatório em português do Brasil. Código, identificadores e conteúdo de arquivos mantêm o idioma que o projeto já usa.`);
// Also thrown by images.ts; the main agent relays them.
export const codexMissing = () => say('The codex CLI is not installed on this machine. Install it, then sign in from Settings > Account in tarcsweb.', 'A CLI codex não está instalada nesta máquina. Instale-a e depois entre em Configurações > Conta no tarcsweb.');
export const codexSignedOut = (error: string | null | undefined) => {
  const why = error ? ` (${error})` : '';
  return say(`Codex is not signed in${why}. The user can sign in from Settings > Account in tarcsweb.`, `O Codex não está conectado${why}. O usuário pode entrar em Configurações > Conta no tarcsweb.`);
};

export type StartArgs = { description: string; prompt: string; model?: string; effort?: string; service_tier?: 'default' | 'fast' | 'ultrafast'; cwd?: string };
// One approval as the session's permission card shows it; facts are what the commander's destructive list reads.
export type CodexAsk = { agentId: string; tool: string; summary: string; command?: string; title: string; detail: DiffDetail | null; signal: AbortSignal; facts?: AskFacts };

// Every path a file change approval touches, a move's destination included.
export const changePaths = (cwd: string, changes: FileUpdateChange[]) =>
  changes.flatMap((c) => [c.path, ...(c.kind.type === 'update' && c.kind.move_path ? [c.kind.move_path] : [])]).map((p) => resolve(cwd, p));

// What the runner needs from its session.
export type CodexHost = {
  accountId: string;
  cwd: string;
  mode: () => Mode;
  changed: () => void;
  tracker: AgentTracker;
  // A file an agent changed, with both texts for the diff cards (note when they could not be worked out).
  edited: (owner: string, path: string, before: string | null, after: string | null, note: string | null, add: number, rm: number) => void;
  ask: (ask: CodexAsk) => Promise<ApprovalDecision>;
  // A turn's end, for whoever started the run (id).
  report: (text: string, id: string) => void;
};
type CodexAgentHost = CodexHost & { speed: () => CodexSpeed };

type StopBy = 'user' | 'agent' | 'session';
type Run = {
  id: string; name: string; thread: CodexThread; task: string;
  serviceTier: AgentRow['serviceTier'];
  state: AgentState; startedAt: number; endedAt: number | null;
  tokens: number | null; window: number | null; used: number | null;
  plan: TurnPlanStep[]; planTask: string; planAt: number; planLast: number; planDone: number;
  activity: string; lastTool: string; files: Map<string, FileTouch>;
  // live: the newest message as streamed, from its start; kept after it ends so an unfinished one still shows.
  text: string; lastMsg: string; live: AgentLive | null; answer: TurnAnswer; final: string | null; commentary: string | null; error: string | null; result: string | null;
  followUps: { at: number; text: string }[]; rev: number; pending: number;
  changes: Map<string, FileUpdateChange[]>; chain: Promise<void>;
  stopping: StopBy | null; reported: boolean; idle: ReturnType<typeof setTimeout> | undefined; unsub: () => void;
  said: { rev: number; said: string } | null;
  // Last thread event, tool items started, and whether the newest is a command.
  lastAt: number; toolUses: number; shell: boolean;
  // The detail's Activity, capped at ACTS_MAX; actRev is its agent-activity cursor, actOpen the items still running.
  acts: WatchEntry[]; actRev: number; actRevs: WeakMap<WatchEntry, number>; actDropped: number; actOpen: Map<string, WatchEntry>;
};

const lineCount = (s: string) => (s ? s.replace(/\n$/, '').split('\n').length : 0);
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const shellText = (cmd: string) => cmd.replace(/^\S*\/(ba|z)?sh -lc /, '').replace(/^(["'])([\s\S]*)\1$/, '$2');
const clip = (s: string) => (s.length > OUT_MAX ? s.slice(-OUT_MAX) : s);
const TOOL_ITEMS = new Set<ThreadItem['type']>(['commandExecution', 'fileChange', 'mcpToolCall', 'dynamicToolCall', 'webSearch']);

async function readText(path: string) {
  try {
    if ((await stat(path)).size > READ_MAX) return null;
    return await readFile(path, 'utf8');
  } catch {
    return null;
  }
}

// The present-tense line for an item, like describeTool for Claude's tools.
export function describe(cwd: string, item: ThreadItem) {
  switch (item.type) {
    case 'commandExecution':
      return `Running ${oneLine(shellText(item.command), 80)}`;
    case 'fileChange':
      return `Editing ${item.changes.map((c) => displayPath(cwd, resolve(cwd, c.path))).join(', ') || 'files'}`;
    case 'mcpToolCall':
      return `${item.tool} · ${item.server}`;
    case 'reasoning':
      return 'Thinking';
    case 'agentMessage':
      return 'Writing';
    case 'webSearch':
      return 'Searching the web';
    default:
      return '';
  }
}

// The card's diff for one Codex change, in the shape diffDetail gives Claude's edits.
export function changeDetail(cwd: string, c: FileUpdateChange): DiffDetail {
  const lines: DiffLine[] = [];
  let add = 0;
  let rm = 0;
  const hunks = diffHunks(c.diff);
  // An added or deleted file comes as its plain content, not as a diff.
  const plain = c.diff ? c.diff.replace(/\n$/, '').split('\n') : [];
  const rows = hunks.length ? hunks.flatMap((h) => h.lines) : plain.map((l) => (c.kind.type === 'delete' ? `-${l}` : `+${l}`));
  for (const l of rows) {
    const k = l[0];
    if (k !== '+' && k !== '-' && k !== ' ') continue;
    if (k === '+') add++;
    if (k === '-') rm++;
    if (lines.length < DIFF_MAX) lines.push([k, l.slice(1)]);
  }
  const path = displayPath(cwd, resolve(cwd, c.path));
  return { kind: 'diff', path, add, rm, lines, more: Math.max(0, add + rm - lines.length), created: c.kind.type === 'add' };
}

// Both texts of one applied change: the file as it is now, and before it by undoing the patch.
export async function changeTexts(cwd: string, c: FileUpdateChange) {
  const path = resolve(cwd, c.path);
  const dest = c.kind.type === 'update' && c.kind.move_path ? resolve(cwd, c.kind.move_path) : path;
  const hunks = diffHunks(c.diff);
  const side = (k: '+' | '-') => hunks.flatMap((h) => h.lines.filter((l) => l[0] === k).map((l) => l.slice(1))).join('\n');
  let add = 0;
  let rm = 0;
  for (const h of hunks) for (const l of h.lines) l[0] === '+' ? add++ : l[0] === '-' && rm++;
  let before: string | null = null;
  let after: string | null = null;
  let note: string | null = null;
  if (c.kind.type === 'add') {
    after = (await readText(dest)) ?? (hunks.length ? side('+') : c.diff);
    if (!hunks.length) add = lineCount(after);
  } else if (c.kind.type === 'delete') {
    before = hunks.length ? side('-') : c.diff;
    after = '';
    if (!hunks.length) rm = lineCount(before);
  } else {
    after = await readText(dest);
    before = after === null ? null : unpatch(after, c.diff);
    if (before === null) note = tr('Diff not available');
  }
  return { dest, before, after, note, add, rm };
}

// Codex threads the main agent started, shown as agents panel rows next to Claude's subagents.
export class CodexAgents {
  private host: CodexAgentHost;
  private runs = new Map<string, Run>();
  private ephemeral: boolean;

  constructor(host: CodexAgentHost, opts: { ephemeral?: boolean } = {}) {
    this.host = host;
    this.ephemeral = opts.ephemeral ?? false;
  }

  // Throws with a message the main agent can relay when Codex cannot run.
  async start(args: StartArgs, id: string) {
    await codex.refreshBinary();
    const status = codexAccount.status?.signedIn ? codexAccount.status : await codexAccount.check();
    if (!status.installed) throw new Error(codexMissing());
    if (!status.signedIn) throw new Error(codexSignedOut(status.error));
    if ([...this.runs.values()].filter((r) => r.state === 'running').length >= tuning().codexAgents) {
      throw new Error(say(`${tuning().codexAgents} Codex agents are already running. Wait for one to finish or stop one first.`, `${tuning().codexAgents} agentes Codex já estão rodando. Espere um terminar ou pare um antes.`));
    }
    const cwd = args.cwd ? resolve(this.host.cwd, args.cwd) : this.host.cwd;
    if (!(await stat(cwd).then((s) => s.isDirectory(), () => false))) throw new Error(say(`The folder ${cwd} does not exist.`, `A pasta ${cwd} não existe.`));
    const selected = await codexAccount.agentModel(args.model, cwd);
    const model = selected.model;
    const tier = args.service_tier ?? (this.host.speed() === 'fast' && codexFast(selected) ? 'fast' : undefined);
    const serviceTier = tier === 'fast' ? 'priority' : tier;
    const thread = await startThread({
      accountId: this.host.accountId,
      cwd, model, effort: args.effort || undefined, mode: this.host.mode(), developerInstructions: devNote(), ephemeral: this.ephemeral,
      serviceTier,
      config: { 'tools.update_plan.enabled': true, ...CLAUDE_DOCS, ...NATIVE_AGENTS_OFF },
    }).catch((e: unknown) => { throw new Error(this.modelError(errText(e), model)); });
    if (!this.ephemeral) void hiddenThreads.add(thread.id).catch((e: unknown) => console.warn('[codex] agent thread not hidden', e));
    const now = Date.now();
    const run: Run = {
      id, name: oneLine(args.description || tr('Codex agent'), 80), thread, task: args.prompt.slice(0, TASK_MAX),
      serviceTier: serviceTier === 'default' ? undefined : serviceTier,
      state: 'running', startedAt: now, endedAt: null, tokens: null, window: null, used: null,
      plan: [], planTask: '', planAt: now, planLast: now, planDone: 0,
      activity: 'Starting', lastTool: '', files: new Map(), text: '', lastMsg: '', live: null, answer: new TurnAnswer(), final: null, commentary: null, error: null, result: null,
      followUps: [], rev: 0, pending: 0, changes: new Map(), chain: Promise.resolve(),
      stopping: null, reported: false, idle: undefined, unsub: () => {}, said: null,
      lastAt: now, toolUses: 0, shell: false, acts: [], actRev: 0, actRevs: new WeakMap(), actDropped: 0, actOpen: new Map(),
    };
    this.runs.set(id, run);
    run.unsub = thread.subscribe((e) => this.on(run, e));
    thread.onApproval((a) => this.approve(run, a));
    try {
      await thread.startTurn(args.prompt);
    } catch (e) {
      run.reported = true;
      run.error = this.modelError(errText(e), thread.model);
      this.finish(run, 'failed');
      this.trim();
      run.unsub();
      void thread.close();
      this.host.changed();
      throw new Error(run.error);
    }
    this.trim();
    this.host.changed();
    return { id, threadId: thread.id, model: thread.model, effort: thread.effort };
  }

  // Steers the running turn, or starts a new one on a finished agent whose thread is still open.
  async message(id: string, text: string) {
    const run = this.find(id);
    if (!run) throw new Error(tr('No Codex agent with id {id}.', { id }));
    if (run.thread.closed) throw new Error(tr('Codex agent "{name}" has ended and its thread is closed. Start a new Codex agent instead.', { name: run.name }));
    run.followUps.push({ at: Date.now(), text: text.slice(0, TASK_MAX) });
    if (run.followUps.length > FOLLOW_MAX) run.followUps.shift();
    run.rev++;
    clearTimeout(run.idle);
    let steered = false;
    try {
      steered = await run.thread.steer(text);
    } catch {}
    if (!steered) {
      this.turnReset(run);
      try {
        await run.thread.startTurn(text, { mode: this.host.mode() });
      } catch (e) {
        // The caller gets the error, so the main agent is not told a second time.
        run.reported = true;
        run.error = this.modelError(errText(e), run.thread.model);
        this.finish(run, 'failed');
        this.host.changed();
        throw new Error(run.error);
      }
    }
    this.host.changed();
    return steered ? 'steered' as const : 'started' as const;
  }

  // Interrupts the turn and closes the thread; by says who asked, which decides whether the main agent hears of it.
  async stop(id: string, by: StopBy) {
    const run = this.find(id);
    if (!run || run.thread.closed) return false;
    run.stopping = by;
    try {
      await run.thread.interrupt();
    } catch {}
    await run.thread.close();
    return true;
  }

  closeAll() {
    for (const r of this.runs.values()) void this.stop(r.id, 'session');
  }

  byThread(threadId: string) {
    return [...this.runs.values()].find((r) => r.thread.id === threadId)?.id ?? null;
  }

  has(id: string) {
    return this.runs.has(id);
  }

  running() {
    for (const r of this.runs.values()) if (r.state === 'running') return true;
    return false;
  }

  nameOf(id: string) {
    return this.runs.get(id)?.name ?? null;
  }

  detail(id: string): AgentText | null {
    const r = this.runs.get(id);
    return r ? { rev: r.rev, task: r.task, text: r.text, result: r.result, followUps: r.followUps, live: r.live } : null;
  }

  // What the run did since the cursor; null when nothing changed.
  activity(id: string, rev: number): WatchSub | null {
    const r = this.runs.get(id);
    if (!r || rev === r.actRev) return null;
    const entries = rev ? r.acts.filter((e) => (r.actRevs.get(e) ?? 0) > rev) : r.acts.slice();
    return { aid: id, rev: r.actRev, more: r.actDropped, entries };
  }

  rows(): AgentRow[] {
    return [...this.runs.values()].map((r) => this.row(r));
  }

  private find(id: string) {
    return this.runs.get(id) ?? [...this.runs.values()].find((r) => r.thread.id === id);
  }

  private modelError(error: TurnError | string, model: string) {
    const text = typeof error === 'string' ? error : JSON.stringify(error);
    if (text.includes('model_not_found')) return codexAccount.modelError(model);
    return typeof error === 'string' ? error : errorMessage(error);
  }

  private row(r: Run): AgentRow {
    const live = r.state === 'running';
    const state: AgentState = live && r.pending > 0 ? 'waiting' : r.state;
    const done = r.plan.filter((s) => s.status === 'completed');
    const cur = r.plan.find((s) => s.status === 'inProgress') ?? r.plan.find((s) => s.status === 'pending');
    const steps: Steps | null = r.plan.length
      ? { total: r.plan.length, done: done.length, avgMs: done.length ? (r.planLast - r.planAt) / done.length : null, lastAt: r.planLast, task: r.planTask }
      : null;
    if (r.said?.rev !== r.rev) r.said = { rev: r.rev, said: r.text.trim().split('\n').filter((l) => l.trim()).pop()?.trim().slice(0, SAID_MAX) ?? '' };
    const last = r.followUps.at(-1);
    return {
      id: r.id, taskId: r.thread.id, main: false, name: r.name, model: r.thread.model, effort: r.thread.effort, state, startedAt: r.startedAt,
      endedAt: live ? null : r.endedAt ?? Date.now(), tokens: r.tokens, window: r.window, steps,
      stepLog: [...done.map((s) => s.step), ...(cur ? [cur.step] : [])], now: (live && cur?.step) || (live ? r.activity || r.lastTool : r.lastTool),
      files: [...r.files.values()].reverse(), said: r.said.said, rev: r.rev, followUpCount: r.followUps.length, lastFollowUp: last ? oneLine(last.text, 200) : null,
      canStop: live, kind: 'codex', canMessage: !r.thread.closed,
      ...(r.serviceTier && { serviceTier: r.serviceTier }),
      lastAt: lastStamp(r.lastAt), toolUses: r.toolUses, ...(r.shell ? { shell: true as const } : {}),
      ...(r.used ? { used: r.used } : {}), ...(!live && r.endedAt ? { durationMs: r.endedAt - r.startedAt } : {}),
      ...(state === 'failed' && r.error ? { error: r.error } : {}),
    };
  }

  private turnReset(r: Run) {
    const now = Date.now();
    Object.assign(r, {
      state: 'running', endedAt: null, answer: new TurnAnswer(), final: null, commentary: null, error: null, result: null, stopping: null, reported: false,
      plan: [], planTask: '', planAt: now, planLast: now, planDone: 0, activity: 'Starting', rev: r.rev + 1, lastAt: now, shell: false,
    });
    r.actOpen.clear();
  }

  private on(r: Run, e: CodexEvent) {
    const prev = r.lastAt;
    r.lastAt = Date.now();
    switch (e.type) {
      case 'turn-started':
        if (r.state !== 'running') this.turnReset(r);
        break;
      case 'message-delta':
        if (e.itemId !== r.lastMsg) {
          r.lastMsg = e.itemId;
          if (r.text) r.text += '\n\n';
        }
        r.text = (r.text + e.delta).slice(-TEXT_MAX);
        if (r.live?.id !== e.itemId) r.live = { id: e.itemId, at: Date.now(), text: '' };
        if (!r.live.cut) {
          const t = r.live.text + e.delta;
          if (t.length > LIVE_MAX) Object.assign(r.live, { text: t.slice(0, LIVE_MAX), cut: true });
          else r.live.text = t;
        }
        r.activity = 'Writing';
        r.rev++;
        break;
      case 'item-started': {
        const line = describe(r.thread.cwd, e.item);
        if (line) r.activity = line;
        // A message's place in the chat is when it began, not when it finished.
        if (e.item.type === 'agentMessage') r.live = { id: e.item.id, at: Date.now(), text: '' };
        if (e.item.type === 'fileChange') {
          r.changes.set(e.item.id, e.item.changes);
          if (r.changes.size > ITEMS_MAX) r.changes.delete(r.changes.keys().next().value!);
        }
        if (e.item.type === 'commandExecution') this.command(r, e.item, e.at, false);
        this.actStart(r, e.item);
        break;
      }
      case 'item-completed':
        if (e.item.type === 'commandExecution') this.command(r, e.item, e.at, true);
        this.itemDone(r, e.item);
        this.actDone(r, e.item);
        break;
      case 'plan':
        this.onPlan(r, e.plan, e.explanation);
        break;
      case 'tokens':
        // tokens is the context fill (newest call); used is the run's running total.
        r.tokens = e.usage.last.totalTokens || r.tokens;
        r.used = e.usage.total.totalTokens || r.used;
        r.window = e.usage.modelContextWindow ?? r.window;
        break;
      case 'error':
        if (!e.willRetry) {
          r.error = this.modelError(e.error, r.thread.model);
          this.pushAct(r, { k: 'error', id: `err:${r.actRev + 1}`, at: Date.now(), s: oneLine(r.error, SUMMARY_MAX) });
        }
        break;
      case 'turn-completed': {
        const t = e.turn;
        const state: AgentState = t.status === 'completed' ? 'done' : t.status === 'interrupted' ? 'stopped' : 'failed';
        if (t.error) r.error = this.modelError(t.error, r.thread.model);
        this.finish(r, state);
        if (!r.thread.closed) r.idle = setTimeout(() => void r.thread.close(), IDLE_CLOSE_MS);
        r.idle?.unref?.();
        break;
      }
      case 'closed':
        clearTimeout(r.idle);
        if (r.state === 'running') {
          if (!r.stopping) r.error = tr('Codex stopped: {reason}', { reason: oneLine(e.reason, 300) });
          this.finish(r, r.stopping ? 'stopped' : 'failed');
        }
        r.unsub();
        break;
      case 'output-delta': {
        this.host.tracker.externalOutput('codex', r.id, e.itemId, e.delta);
        const a = r.actOpen.get(e.itemId);
        if (a) {
          a.out = clip((a.out ?? '') + e.delta);
          this.touchAct(r, a);
        }
      }
      // falls through
      default:
        // Other events move only lastAt, so the row is re-sent once per stamp step, not per event.
        if (lastStamp(prev) !== lastStamp(r.lastAt)) this.host.changed();
        return;
    }
    this.host.changed();
  }

  private pushAct(r: Run, e: WatchEntry) {
    r.acts.push(e);
    this.touchAct(r, e);
    // Trimmed in batches so the splice cost is paid rarely.
    if (r.acts.length > ACTS_MAX + 20) {
      const drop = r.acts.length - ACTS_MAX;
      r.actDropped += drop;
      r.acts.splice(0, drop);
    }
    return e;
  }

  private touchAct(r: Run, e: WatchEntry) {
    r.actRevs.set(e, ++r.actRev);
  }

  private command(r: Run, item: Extract<ThreadItem, { type: 'commandExecution' }>, at: number, ended: boolean) {
    const ms = item.durationMs ?? undefined;
    const state = item.status === 'declined' ? 'stopped' : item.status === 'failed' || (item.exitCode ?? 0) !== 0 ? 'failed' : 'done';
    this.host.tracker.externalCommand({
      owner: { kind: 'codex', id: r.id, label: r.name }, tool: item.id, cwd: item.cwd || r.thread.cwd,
      command: shellText(item.command), startedAt: at - (ended ? ms ?? 0 : 0),
      ...(ended ? { state, endedAt: at, exit: item.exitCode, ms, error: item.status === 'declined' ? tr('Declined') : undefined } : {}),
      output: item.aggregatedOutput || undefined,
    });
  }

  private actStart(r: Run, item: ThreadItem) {
    if (!TOOL_ITEMS.has(item.type)) return;
    r.toolUses++;
    r.shell = item.type === 'commandExecution';
    const at = Date.now();
    let e: WatchEntry | null = null;
    if (item.type === 'commandExecution') e = { k: 'tool', id: item.id, at, verb: 'run', s: oneLine(shellText(item.command), SUMMARY_MAX) };
    else if (item.type === 'mcpToolCall') e = { k: 'tool', id: item.id, at, verb: item.tool.slice(0, 16), s: oneLine(`${item.tool} · ${item.server}`, SUMMARY_MAX) };
    else if (item.type === 'dynamicToolCall') e = { k: 'tool', id: item.id, at, verb: item.tool.slice(0, 16), s: oneLine(item.tool, SUMMARY_MAX) };
    if (!e) return;
    r.actOpen.set(item.id, this.pushAct(r, e));
  }

  // Settles an item's entry, or adds it for items that only report once done.
  private actDone(r: Run, item: ThreadItem) {
    const now = Date.now();
    const open = r.actOpen.get(item.id);
    r.actOpen.delete(item.id);
    const settle = (e: WatchEntry, err: string | null) => {
      e.end = now;
      if (err !== null) Object.assign(e, { err: true, why: oneLine(err, 140) });
      this.touchAct(r, e);
    };
    switch (item.type) {
      case 'commandExecution': {
        const e = open ?? this.pushAct(r, { k: 'tool', id: item.id, at: now, verb: 'run', s: oneLine(shellText(item.command), SUMMARY_MAX) });
        const out = item.aggregatedOutput ?? e.out ?? '';
        if (out) e.out = clip(out);
        if (item.exitCode !== null) e.exit = item.exitCode;
        const failed = item.status === 'failed' || (item.exitCode ?? 0) !== 0;
        settle(e, item.status === 'declined' ? tr('Declined') : failed ? failBrief(out) || `Exit code ${item.exitCode ?? '?'}` : null);
        return;
      }
      case 'fileChange':
        item.changes.forEach((c, i) => {
          const d = changeDetail(this.host.cwd, c);
          const e: WatchEntry = { k: 'tool', id: `${item.id}:${i}`, at: now, verb: d.created ? 'write' : 'edit', s: d.path, add: d.add, rm: d.rm, ...(d.created ? { created: true as const } : {}) };
          settle(this.pushAct(r, e), item.status === 'completed' ? null : tr(item.status === 'declined' ? 'Declined' : 'Not applied'));
        });
        return;
      case 'mcpToolCall':
        if (open) settle(open, item.status === 'failed' || item.error ? item.error?.message || tr('Failed') : null);
        return;
      case 'dynamicToolCall':
        if (open) settle(open, item.success === false || item.status === 'failed' ? tr('Failed') : null);
        return;
      case 'webSearch':
        settle(this.pushAct(r, { k: 'tool', id: item.id, at: now, verb: 'web', s: oneLine(item.query || item.action?.query || item.action?.url || tr('web search'), SUMMARY_MAX) }), null);
        return;
      case 'agentMessage': {
        const t = item.text.trim();
        const s = t ? firstSentence(t).s : '';
        const at = r.live?.id === item.id ? r.live.at : now;
        const cut = t.length > ACT_TEXT_MAX;
        if (s) this.pushAct(r, { k: 'text', id: item.id, mid: item.id, at, s, t: cut ? t.slice(0, ACT_TEXT_MAX).trimEnd() : t, ...(cut ? { cut: true as const } : {}) });
        return;
      }
    }
  }

  private itemDone(r: Run, item: ThreadItem) {
    const line = describe(r.thread.cwd, item);
    if (line && item.type !== 'agentMessage' && item.type !== 'reasoning') r.lastTool = line;
    r.activity = '';
    if (item.type === 'agentMessage') {
      if (item.phase === 'commentary') r.commentary = item.text;
      else r.final = r.answer.add(item);
      // A message that never streamed as deltas still belongs in the output.
      if (item.id !== r.lastMsg && item.text) {
        r.lastMsg = item.id;
        r.text = ((r.text ? `${r.text}\n\n` : '') + item.text).slice(-TEXT_MAX);
        r.rev++;
      }
    } else if (item.type === 'fileChange') {
      r.changes.delete(item.id);
      if (item.status === 'completed') {
        const changes = item.changes;
        r.chain = r.chain.then(() => this.applied(r, changes)).catch((err) => console.warn('[codex] file change not recorded', err));
      }
    }
  }

  private onPlan(r: Run, plan: TurnPlanStep[], explanation: string | null) {
    const done = plan.filter((s) => s.status === 'completed').length;
    const now = Date.now();
    if (!r.plan.length) r.planAt = now;
    if (done !== r.planDone) r.planLast = now;
    r.planDone = done;
    r.plan = plan.slice(0, 50).map((s) => ({ step: oneLine(s.step, 120), status: s.status }));
    if (explanation) r.planTask = oneLine(explanation, 120);
  }

  private async applied(r: Run, changes: FileUpdateChange[]) {
    for (const c of changes) {
      const { dest, before, after, note, add, rm } = await changeTexts(r.thread.cwd, c);
      this.host.edited(r.id, dest, before, after, note, add, rm);
      const key = displayPath(this.host.cwd, dest);
      const prev = r.files.get(key);
      r.files.delete(key);
      r.files.set(key, { path: key, mode: 'edited', add: (prev?.add ?? 0) + add, rm: (prev?.rm ?? 0) + rm, at: Date.now() });
    }
    this.host.changed();
  }

  private async approve(r: Run, a: CodexApproval): Promise<ApprovalDecision> {
    const who = `Codex · ${r.name}${a.reason ? ` — ${oneLine(a.reason, 160)}` : ''}`;
    let ask: CodexAsk;
    if (a.kind === 'command') {
      ask = {
        agentId: r.id, tool: 'Bash', summary: oneLine(a.command ?? 'a command', 300), command: cardCommand(this.host.cwd, 'Bash', { command: a.command }), title: who, detail: null, signal: a.signal,
        facts: { tool: 'Bash', ...(a.command ? { command: shellText(a.command) } : {}), cwd: a.cwd ?? r.thread.cwd },
      };
    } else if (a.kind === 'fileChange') {
      const changes = r.changes.get(a.itemId) ?? [];
      const paths = changes.map((c) => displayPath(this.host.cwd, resolve(r.thread.cwd, c.path)));
      const detail = changes.length === 1 ? changeDetail(this.host.cwd, changes[0]) : null;
      const tool = changes.every((c) => c.kind.type === 'add') && changes.length ? 'Write' : 'Edit';
      ask = { agentId: r.id, tool, summary: paths.join(', ') || a.grantRoot || tr('files'), title: who, detail, signal: a.signal, facts: { tool, paths: changePaths(r.thread.cwd, changes), ...(a.grantRoot ? { grantRoot: a.grantRoot } : {}) } };
    } else {
      const want = Object.entries((a.permissions ?? {}) as Record<string, unknown>).filter(([, v]) => v != null).map(([k]) => (k === 'fileSystem' ? tr('file system') : k));
      ask = { agentId: r.id, tool: 'Permissions', summary: tr('More access: {what}', { what: want.join(', ') || tr('unspecified') }), title: who, detail: null, signal: a.signal };
    }
    r.pending++;
    this.host.changed();
    try {
      return await this.host.ask(ask);
    } finally {
      r.pending--;
      this.host.changed();
    }
  }

  private finish(r: Run, state: AgentState) {
    if (r.state !== 'running') return;
    this.host.tracker.externalEnded('codex', r.id);
    r.state = state;
    r.endedAt = Date.now();
    r.activity = '';
    for (const e of r.actOpen.values()) {
      e.end = r.endedAt;
      this.touchAct(r, e);
    }
    r.actOpen.clear();
    const report = r.final ?? r.commentary ?? '';
    r.result = (report || r.error || '').slice(0, RESULT_MAX) || null;
    r.rev++;
    // The main agent asked for the stop itself; a closing session has nobody to tell.
    if (r.reported || r.stopping === 'agent' || r.stopping === 'session') return;
    r.reported = true;
    const status = state === 'done' ? 'completed' : state === 'stopped' ? 'killed' : 'failed';
    const body = report.length > REPORT_MAX ? `${report.slice(0, REPORT_MAX)}\n${reportCut()}` : report;
    this.host.report([
      '<task-notification>',
      `<task-id>${r.thread.id}</task-id>`,
      `<tool-use-id>${r.id}</tool-use-id>`,
      `<status>${status}</status>`,
      `<summary>${agentSummary('Codex', r.name, r.thread.model, state, r.error)}</summary>`,
      ...(body ? [`<result>${body}</result>`] : []),
      '</task-notification>',
      agentResultNote('Codex', r.id, state === 'done' && !r.thread.closed ? 'mcp__app__codex_message' : null),
    ].join('\n'), r.id);
  }

  // Oldest finished rows go first once the list is long.
  private trim() {
    for (const [k, r] of this.runs) {
      if (this.runs.size <= KEEP) return;
      if (r.state === 'running') continue;
      clearTimeout(r.idle);
      void r.thread.close();
      this.runs.delete(k);
    }
  }
}
