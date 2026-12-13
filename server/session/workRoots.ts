import { realpath, stat } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { repoRoot } from '../changes/git.ts';
import { gitBranch } from '../dirs.ts';
import type { WorkRoot } from '../protocol.ts';

const ROOTS_MAX = 3;
const PENDING_MAX = 24;
const TOOL_CALLS_MAX = 100;
type Signal = { strong: boolean; at: number };
export type SavedRoot = { path: string } & Signal;
type ToolCall = { command: string } | { path: string; strong: boolean };

const real = (path: string | null) => path ? realpath(resolve(path)).catch(() => null) : Promise.resolve(null);
const pathKey = (path: string) => process.platform === 'win32' ? resolve(path).toLowerCase() : resolve(path);

export class WorkRoots {
  roots: WorkRoot[] = [];
  // Keep one lookup in flight per session even when a patch touches many folders.
  private pending = new Map<string, Signal>();
  // Only keep inputs relevant to discovery, up to TOOL_CALLS_MAX, until their results arrive.
  private toolCalls = new Map<string, ToolCall>();
  private entries: (WorkRoot & Signal)[] = [];
  // Saved roots still being checked, so a save during a restore keeps them.
  private restoring: SavedRoot[] = [];
  private running = false;
  private readonly cwd: string;
  private readonly changed: () => void;

  constructor(cwd: string, changed: () => void) {
    this.cwd = cwd;
    this.changed = changed;
  }

  saved(): SavedRoot[] {
    const missing = this.restoring.filter((root) => !this.entries.some((entry) => entry.path === root.path));
    return [...this.entries, ...missing].slice(0, ROOTS_MAX).map(({ path, at, strong }) => ({ path, at, strong }));
  }

  // Brings back a restarted tab's roots that are still the top of a git checkout.
  async restore(saved: SavedRoot[]) {
    this.restoring = saved;
    const found = await Promise.all(saved.map(async (root) => {
      const [path, top] = await Promise.all([real(root.path), repoRoot(root.path).then(real)]);
      return path && path === root.path && path === top ? { ...root, branch: await gitBranch(path) } : null;
    })).catch(() => []);
    this.restoring = [];
    for (const root of found) if (root && !this.entries.some((entry) => entry.path === root.path)) this.entries.push(root);
    this.entries = this.entries.sort((a, b) => b.at - a.at).slice(0, ROOTS_MAX);
    this.publish();
  }

  refreshBranches() {
    for (const root of this.roots) {
      void gitBranch(root.path, 2000, true).then((branch) => {
        const entry = this.entries.find((item) => item.path === root.path);
        if (!entry || branch === entry.branch) return;
        entry.branch = branch;
        this.publish();
      });
    }
  }

  file(path: string, strong: boolean) {
    if (path && !path.includes('\0')) this.add(dirname(this.resolve(path)), strong);
  }

  toolCall(id: string, name: string, input: unknown) {
    const fields = input as { file_path?: unknown; notebook_path?: unknown; command?: unknown } | null;
    const strong = /^(Edit|Write|MultiEdit|NotebookEdit)$/.test(name);
    const path = fields?.file_path ?? fields?.notebook_path;
    if (name === 'Bash' && typeof fields?.command === 'string') this.toolCalls.set(id, { command: fields.command.slice(0, 4096) });
    else if ((strong || name === 'Read') && typeof path === 'string' && path.length <= 4096) this.toolCalls.set(id, { path, strong });
    if (this.toolCalls.size > TOOL_CALLS_MAX) this.toolCalls.delete(this.toolCalls.keys().next().value!);
  }

  toolResult(id: string, isError: boolean) {
    const call = this.toolCalls.get(id);
    this.toolCalls.delete(id);
    if (!call || isError) return;
    if ('command' in call) this.command(call.command);
    else this.file(call.path, call.strong);
  }

  command(command: string, cwd = this.cwd) {
    const cd = /^\s*cd\s+(?:--\s+)?/;
    const git = /^\s*git\s+-C\s*/;
    const word = /^(?:"([^"\x24`\\]+)"|'([^']+)'|([^\s;&|<>()"'\x24`\\]+))(?=$|[\s;&|<>])/;
    let rest = command.slice(0, 4096);
    let base = cwd;
    if (cwd) this.add(cwd, false);
    for (let i = 0; i < 4; i++) {
      const prefix = cd.exec(rest) ?? git.exec(rest);
      if (!prefix) break;
      const m = word.exec(rest.slice(prefix[0].length));
      if (!m) break;
      const path = m[1] ?? m[2] ?? m[3];
      if (path.startsWith('-') || /[*?\[\]\0]/.test(path)) break;
      base = this.resolve(path, base);
      this.add(base, false);
      if (prefix[0].trimStart().startsWith('git')) break;
      const next = /^\s*(?:&&|;|\n)/.exec(rest.slice(prefix[0].length + m[0].length));
      if (!next) break;
      rest = rest.slice(prefix[0].length + m[0].length + next[0].length);
    }
  }

  async authorize(path: string | undefined) {
    if (path === undefined) return this.cwd;
    const key = pathKey(path);
    if (key === pathKey(this.cwd)) return this.cwd;
    const known = this.roots.find((root) => pathKey(root.path) === key);
    if (!known) return null;
    const dir = known.path;
    const [canonical, root, git] = await Promise.all([real(dir), repoRoot(dir).then(real), stat(join(dir, '.git')).catch(() => null)]);
    if (canonical && pathKey(canonical) === key && root && pathKey(root) === key && git && this.roots.some((entry) => entry.path === dir)) return dir;
    this.entries = this.entries.filter((entry) => entry.path !== dir);
    this.publish();
    return null;
  }

  private resolve(path: string, base = this.cwd) {
    return path === '~' ? homedir() : path.startsWith('~/') ? join(homedir(), path.slice(2)) : resolve(base, path);
  }

  private add(dir: string, strong: boolean) {
    if (pathKey(dir) === pathKey(this.cwd)) return;
    const previous = this.pending.get(dir);
    this.pending.delete(dir);
    this.pending.set(dir, { strong: strong || !!previous?.strong, at: Date.now() });
    if (this.pending.size > PENDING_MAX) {
      const weak = [...this.pending].find(([, signal]) => !signal.strong);
      this.pending.delete(weak?.[0] ?? this.pending.keys().next().value!);
    }
    if (this.running) return;
    this.running = true;
    void this.drain();
  }

  private async drain() {
    try {
      while (this.pending.size) {
        const [dir, signal] = this.pending.entries().next().value!;
        this.pending.delete(dir);
        const own = repoRoot(this.cwd);
        let top = await repoRoot(dir);
        if (!top && signal.strong) {
          let parent = dir;
          for (let depth = 0; depth < 8 && parent !== dirname(parent); depth++) {
            const exists = await stat(parent).then(() => true, (error: NodeJS.ErrnoException) => error.code !== 'ENOENT');
            if (exists) {
              top = await repoRoot(parent);
              break;
            }
            parent = dirname(parent);
          }
        }
        if (!top) continue;
        const [path, ownRoot, cwd] = await Promise.all([real(top), own.then(real), real(this.cwd)]);
        if (!path) continue;
        const key = pathKey(path);
        if ((ownRoot && pathKey(ownRoot) === key) || (cwd && pathKey(cwd) === key)) continue;
        const branch = await gitBranch(path);
        const previous = this.entries.find((entry) => pathKey(entry.path) === key);
        if (previous && previous.branch === branch && previous.strong === (signal.strong || previous.strong) &&
            signal.at - previous.at < 1000 && this.entries[0] === previous) continue;
        this.entries = [...this.entries.filter((entry) => entry !== previous), {
          path, branch, at: signal.at, strong: signal.strong || !!previous?.strong,
        }].sort((a, b) => b.at - a.at);
        if (this.entries.length > ROOTS_MAX) {
          const weakest = this.entries.findLastIndex((entry) => !entry.strong);
          this.entries.splice(weakest === -1 ? ROOTS_MAX : weakest, 1);
        }
        this.publish();
      }
    } finally {
      this.running = false;
    }
  }

  private publish() {
    const next = this.entries.map(({ path, branch, at }) => ({ path, branch, at }));
    if (next.length === this.roots.length && next.every((root, i) => {
      const old = this.roots[i];
      return old.path === root.path && old.branch === root.branch && old.at === root.at;
    })) return;
    this.roots = next;
    this.changed();
  }
}
