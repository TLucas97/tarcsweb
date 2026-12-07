import { execFile } from 'node:child_process';
import { tr } from './i18n.ts';
import { accountEnv } from './claudeAccounts.ts';
import { access, constants } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { delimiter, extname, join } from 'node:path';
import type { ConnectStatus } from './protocol.ts';

type Run = { out: string; err: Error | null };
const run = (file: string, args: string[], env: NodeJS.ProcessEnv, cwd?: string) =>
  new Promise<Run>((done) => {
    const command = cliCommand(file, args);
    execFile(command.file, command.args, { ...command.options, env, cwd, timeout: 20_000, maxBuffer: 1 << 20 }, (err, stdout) => done({ out: String(stdout), err }));
  });

// Batch shims need cmd.exe; quote each word before cmd parses metacharacters.
export function cliCommand(file: string, args: string[]) {
  if (process.platform !== 'win32' || !/\.(cmd|bat)$/i.test(file)) return { file, args, options: {} };
  const quote = (word: string) => {
    if (/["%\r\n]/.test(word)) throw new Error('This Windows CLI command contains unsupported shell characters');
    return `"${word.replace(/(\\+)$/, '$1$1')}"`;
  };
  return { file: process.env.ComSpec || 'cmd.exe', args: ['/d', '/s', '/v:off', '/c', `"${[file, ...args].map(quote).join(' ')}"`], options: { windowsVerbatimArguments: true, windowsHide: true } };
}

export async function onPath(name: string) {
  const extensions = process.platform === 'win32' && !extname(name) ? ['', ...(process.env.PATHEXT || '.COM;.EXE;.BAT;.CMD').split(';')] : [''];
  for (const dir of (process.env.PATH ?? '').split(delimiter)) {
    if (!dir) continue;
    for (const extension of extensions) {
      const file = join(process.platform === 'win32' ? dir.replace(/^"|"$/g, '') : dir, name + extension);
      try {
        await access(file, process.platform === 'win32' ? constants.F_OK : constants.X_OK);
        return file;
      } catch {}
    }
  }
  return null;
}

// The binary the SDK spawns: CW_CLAUDE_BIN, else its per-platform package, looked up the way the SDK does.
export function sdkBinary() {
  if (process.env.CW_CLAUDE_BIN) return process.env.CW_CLAUDE_BIN;
  const req = createRequire(import.meta.resolve('@anthropic-ai/claude-agent-sdk'));
  const base = `@anthropic-ai/claude-agent-sdk-${process.platform}-${process.arch}`;
  const ext = process.platform === 'win32' ? '.exe' : '';
  for (const pkg of process.platform === 'linux' ? [base, `${base}-musl`] : [base]) {
    try {
      return req.resolve(`${pkg}/claude${ext}`);
    } catch {}
  }
  return null;
}

// Both binaries share auth state.
export async function authBinary() {
  return (await onPath('claude')) ?? sdkBinary();
}

export const firstLine = (s: string) => s.trim().split('\n')[0].slice(0, 200);

const planName = (v: unknown) => (typeof v === 'string' && v.trim() ? `Claude ${v.trim()[0].toUpperCase()}${v.trim().slice(1)}` : null);

// Checked at boot and on request only; every client gets the cached result.
export class Connect {
  readonly accountId: string;
  constructor(accountId = 'main') { this.accountId = accountId; }
  status: ConnectStatus | null = null;
  private running: Promise<ConnectStatus> | null = null;
  private listeners = new Set<(s: ConnectStatus) => void>();

  subscribe(fn: (s: ConnectStatus) => void) {
    this.listeners.add(fn);
    return () => void this.listeners.delete(fn);
  }

  check() {
    this.running ??= this.probe().then((probed) => {
      // A check that failed says nothing about the sign-in; calling it signed out would stop the account's tabs.
      const s = probed.error && this.accountId !== 'main' && this.status?.loggedIn ? { ...this.status, error: probed.error, checkedAt: probed.checkedAt } : probed;
      this.emit(s);
      return s;
    }).finally(() => { this.running = null; });
    return this.running;
  }

  // After a sign-in change: a probe already running may have read the old state.
  recheck() {
    return (this.running ?? Promise.resolve()).then(() => this.check());
  }

  expired() {
    this.emit({ cli: this.status?.cli ?? null, loggedIn: false, method: null, email: null, plan: null, error: null, checkedAt: Date.now() });
  }

  private emit(s: ConnectStatus) {
    this.status = s;
    for (const fn of this.listeners) fn(s);
  }

  private async probe(): Promise<ConnectStatus> {
    const cliPath = await onPath('claude');
    // Login lives in the CLI's config dir (~/.claude), which the SDK's own binary shares with the installed CLI.
    const bin = sdkBinary() ?? cliPath;
    const env = accountEnv(this.accountId);
    const cwd = this.accountId === 'main' ? undefined : env.CLAUDE_CONFIG_DIR;
    const [version, auth] = await Promise.all([cliPath ? run(cliPath, ['--version'], env, cwd) : null, bin ? run(bin, ['auth', 'status', '--json'], env, cwd) : null]);
    let loggedIn = false;
    let method: string | null = null;
    let email: string | null = null;
    let plan: string | null = null;
    let error: string | null = bin ? null : 'No claude binary found';
    if (auth) {
      try {
        const j = JSON.parse(auth.out) as { loggedIn?: unknown; authMethod?: unknown; email?: unknown; subscriptionType?: unknown };
        loggedIn = j.loggedIn === true;
        method = typeof j.authMethod === 'string' && j.authMethod !== 'none' ? j.authMethod : null;
        email = loggedIn && typeof j.email === 'string' && j.email.trim() ? j.email.trim() : null;
        plan = loggedIn ? planName(j.subscriptionType) : null;
      } catch {
        error = auth.err ? firstLine(auth.err.message) : tr('Could not read the sign-in status');
      }
    }
    const v = version && !version.err ? version.out.match(/\d+\.\d+\.\d+/)?.[0] ?? null : null;
    return { cli: cliPath ? { path: cliPath, version: v } : null, loggedIn, method, email, plan, error, checkedAt: Date.now() };
  }
}

export const connect = new Connect();
const extraConnections = new Map<string, Connect>();
export function connectFor(id: string) {
  if (id === 'main') return connect;
  let connection = extraConnections.get(id);
  if (!connection) {
    connection = new Connect(id);
    extraConnections.set(id, connection);
  }
  return connection;
}
