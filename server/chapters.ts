import { diagnosis, type VisualCue } from './visualCues.ts';
import type { Chapter, ProcRow, ReceiptCheck, ReceiptPlan, ServerEvent } from './protocol.ts';

const CHECK = /(?:^|&&|\|\||[;\n])\s*(?:\w+=\S+\s+)*(?:flock\s+\S+\s+)?(?:(?:npx|pnpm(?: exec)?|npm exec|yarn|bunx|uv run|python3? -m)\s+)?(?:[\w./-]+\/)?(tsc|pytest|vitest|jest|eslint|cargo(?: \+\S+)? (?:check|test|clippy|nextest run)|(?:pnpm|npm|yarn|bun)(?: --filter \S+)?(?: run)? (?:test|typecheck|lint|check)(?::[\w-]+)?|go test)\b/g;

// Only a single command owns the shell's exit status. Summaries lose line breaks and cannot prove that.
function checkRun(raw: string, exit?: number | null): ReceiptCheck | null {
  const commandLine = raw.trim();
  const matches = [...commandLine.matchAll(CHECK)];
  if (!matches.length) return null;
  const command = matches.map(m => m[1]).join(' · ');
  const masked = /[;&|\r\n`]|\$\(|…$/.test(commandLine);
  return { command, status: masked || exit == null || exit < 0 ? 'ran' : exit === 0 ? 'passed' : 'failed' };
}

const KEEP = 100;
const REPLY_MAX = 4000;

// How a chapter got its title: the prompt's first words, a Haiku call in flight, or a final one.
type TitleState = 'auto' | 'pending' | 'final';

type Rec = {
  id: string;
  prompt: string;
  // Main-thread reply text, trimmed, used only to ask for a title.
  reply: string;
  title: string;
  state: TitleState;
  startedAt: number | null;
  endedAt: number | null;
  files: Map<string, { add: number; rm: number }>;
  reads: Set<string>;
  tools: number;
};

export type TitleJob = { id: string; prompt: string; reply: string; files: string[]; first: boolean };

// "Fix the login redirect" from a long prompt: the first five words, cut at a word boundary.
export function firstWords(text: string, words = 5, max = 40) {
  const flat = text.replace(/\s+/g, ' ').trim();
  const cut = flat.split(' ').slice(0, words).join(' ');
  const short = cut.length > max ? cut.slice(0, max).replace(/\s+\S*$/, '') : cut;
  return short.replace(/[\s,.;:!?-]+$/, '') + (short.length < flat.length ? '…' : '') || 'Untitled';
}

export class Chapters {
  private list: Rec[] = [];
  private replyId?: string;
  private plan?: ReceiptPlan;
  private checks = new Map<string, ReceiptCheck>(); // Current turn only, newest 100.
  private owners = new Map<string, string>(); // Newest 200 launches, including agents still running across turns.
  private active = false;
  private fired = new Set<VisualCue>();

  get size() {
    return this.list.length;
  }

  get running() {
    return this.active;
  }

  launched(id: string, parent?: string) {
    const chapter = parent ? this.owners.get(parent) : this.active && this.last?.id;
    if (!chapter) return;
    this.owners.set(id, chapter);
    if (this.owners.size > 200) this.owners.delete(this.owners.keys().next().value!);
  }

  private get last() {
    return this.list[this.list.length - 1];
  }

  start(id: string, prompt: string, at: number | null) {
    this.active = true;
    this.fired.clear();
    this.replyId = this.plan = undefined;
    this.checks.clear();
    const prev = this.last;
    if (prev && prev.endedAt === null) prev.endedAt = at;
    // Slash commands are their own title; Haiku has nothing to add.
    const command = /^\/\S+/.exec(prompt.trim())?.[0];
    this.list.push({
      id, prompt, reply: '', title: command ?? firstWords(prompt), state: command ? 'final' : 'auto',
      startedAt: at, endedAt: null, files: new Map(), reads: new Set(), tools: 0,
    });
    if (this.list.length > KEEP) this.list.shift();
  }

  text(delta: string, id: string) {
    this.replyId = id;
    const c = this.last;
    if (c) c.reply = (c.reply + delta).slice(-REPLY_MAX);
  }

  takeCue(cue: VisualCue, edited = false, completed = this.plan && this.plan.done === this.plan.total) {
    const c = this.last;
    if (!this.active || !c || this.fired.has(cue)) return null;
    if (cue === 'diagnosis' ? !diagnosis(c.prompt) : !completed || (!edited && !c.files.size)) return null;
    this.fired.add(cue);
    return c.id;
  }

  nativePlan(steps: { status: string }[]) {
    this.plan = steps.length ? { done: steps.filter(s => s.status === 'completed').length, total: steps.length } : undefined;
  }

  check(id: string, command: string, exit?: number | null) {
    if (!this.active) return;
    const run = checkRun(command, exit);
    if (!run) return;
    this.checks.set(id, run);
    if (this.checks.size > 100) this.checks.delete(this.checks.keys().next().value!);
  }

  observe(e: ServerEvent) {
    if (!this.active || e.type !== 'tool' || e.partial) return;
    this.replyId = undefined;
    if (e.name === 'mcp__app__show_plan' && e.detail?.kind === 'plan') {
      const steps = e.detail.plan.steps;
      this.plan = steps.length ? { done: steps.filter(s => s.status === 'done').length, total: steps.length } : undefined;
    }
    if (e.name === 'Bash') this.check(e.id, e.summary);
  }

  receipt(at: number | null, procs: Iterable<ProcRow> = []): Extract<ServerEvent, { type: 'receipt' }> | null {
    const c = this.last;
    if (!this.active) return null;
    this.active = false;
    if (!this.replyId || !c?.files.size || c.startedAt === null || at === null || at < c.startedAt) return null;
    for (const p of procs) {
      if (p.startedAt < c.startedAt || p.startedAt > at) continue;
      if (p.owner && p.owner.kind !== 'main' && (!p.owner.id || this.owners.get(p.owner.id) !== c.id)) continue;
      const run = checkRun(p.command, p.exit);
      if (!run) continue;
      const id = p.tool ?? p.id;
      if (p.exit === null && this.checks.has(id)) continue;
      this.checks.set(id, run);
    }
    const files = [...c.files].map(([path, f]) => ({ path, ...f }));
    const add = files.reduce((n, f) => n + f.add, 0);
    const rm = files.reduce((n, f) => n + f.rm, 0);
    const checks = [...this.checks.values()].slice(-100);
    return { type: 'receipt', id: this.replyId, receipt: { ms: at - c.startedAt, files, add, rm, plan: this.plan, checks } };
  }

  tool() {
    if (this.last) this.last.tools++;
  }

  read(path: string) {
    this.last?.reads.add(path);
  }

  edited(path: string, add: number, rm: number, owner?: string) {
    const chapter = owner && this.owners.get(owner);
    const c = owner ? this.list.find(row => row.id === chapter) : this.last;
    if (!c) return;
    const f = c.files.get(path) ?? { add: 0, rm: 0 };
    c.files.set(path, { add: f.add + add, rm: f.rm + rm });
  }

  end(at: number | null) {
    if (this.last) this.last.endedAt = at;
  }

  // A turn ended; returns the job to title it, or null when it needs none.
  turnEnd(at: number): TitleJob | null {
    const c = this.last;
    if (!c) return null;
    c.endedAt = at;
    return c.state === 'auto' ? this.job(c) : null;
  }

  // Finished chapters still on first-words titles, newest first; a running one is titled when its turn ends.
  untitled(max: number): TitleJob[] {
    return this.list.filter((c) => c.state === 'auto' && c.endedAt !== null).reverse().slice(0, max).map((c) => this.job(c));
  }

  private job(c: Rec): TitleJob {
    c.state = 'pending';
    return { id: c.id, prompt: c.prompt, reply: c.reply, files: [...c.files.keys()], first: c === this.list[0] };
  }

  // null keeps the first-words title and stops asking again.
  titled(id: string, title: string | null) {
    const c = this.list.find((x) => x.id === id);
    if (!c) return;
    c.state = 'final';
    if (title) c.title = title;
  }

  titles() {
    return this.list.map((c) => c.title);
  }

  // Every title plus the last n prompts and replies, for the skills suggestion.
  recent(n: number) {
    return { titles: this.titles(), turns: this.list.slice(-n).map((c) => ({ prompt: c.prompt, reply: c.reply })) };
  }

  snapshot(): Chapter[] {
    return this.list.map((c) => ({
      id: c.id, title: c.title, startedAt: c.startedAt, endedAt: c.endedAt,
      files: [...c.files].map(([path, f]) => ({ path, ...f })), tools: c.tools, reads: c.reads.size,
    }));
  }
}
