import type { OpenMode, ShellInfo } from './protocol.ts';
import { createHash, timingSafeEqual } from 'node:crypto';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { config } from './config.ts';
import { openSurface } from './appWindow.ts';
import { engines, switchEngine } from './engines.ts';
import { userChrome } from './userChrome.ts';

// Set by the Tauri app when it starts this server.
export const IN_TAURI = process.env.CW_SHELL === 'tauri';

const OS: ShellInfo['os'] = process.platform === 'linux' ? 'linux' : process.platform === 'darwin' ? 'mac' : process.platform === 'win32' ? 'windows' : 'other';

export function shellInfo(): ShellInfo {
  const eligible = IN_TAURI && OS === 'linux';
  return { kind: IN_TAURI ? 'tauri' : 'service', os: OS, chrome: userChrome()?.name ?? null,
    ...(eligible ? { voiceHelper: { available: !!userChrome(), ...(!userChrome() ? { reason: 'chrome-missing' as const } : {}) } } : {}) };
}

const digest = (s: string) => createHash('sha256').update(s).digest();
export function shellAuthorized(req: IncomingMessage): boolean {
  const token = process.env.CW_SHELL_TOKEN;
  return IN_TAURI && !!token && req.headers.origin === undefined
    && timingSafeEqual(digest(req.headers.authorization ?? ''), digest(`Bearer ${token}`));
}

// The checkout the desktop app can rebuild itself from; set by the shell only when a rebuild can run.
export const REBUILD_SOURCE = IN_TAURI ? process.env.CW_REBUILD_SOURCE || null : null;

// engine: start the native client (gen lets it report ready); engine-opened: a switch finished, close what is no longer needed.
export function shellSend(cmd: { cmd: 'show'; path?: string } | { cmd: 'hide' } | { cmd: 'rebuild' } | { cmd: 'engine'; mode: 'native'; gen?: number } | { cmd: 'engine-opened'; mode: OpenMode }) {
  if (IN_TAURI) process.stdout.write(`@@tarcsweb-shell ${JSON.stringify(cmd)}\n`);
}

export async function serveShell(req: IncomingMessage, res: ServerResponse): Promise<boolean> {
  const path = (req.url ?? '').split('?')[0];
  if (path === '/api/identity') {
    if (req.method !== 'GET') res.writeHead(405).end();
    else res.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify({ app: 'tarcsweb' }));
    return true;
  }
  // The saved engine, readable without the launcher's token: a launcher attached to this server picks its window by it.
  if (path === '/api/engine') {
    if (req.method !== 'GET') res.writeHead(405).end();
    else res.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify({ openMode: config.openMode ?? null, askEngine: config.askEngine, engines: engines() }));
    return true;
  }
  if (!IN_TAURI) return false;
  if (path !== '/api/shell' && path !== '/api/shell/open' && path !== '/api/shell/engine') return false;
  const status = !IN_TAURI ? 404 : !shellAuthorized(req) ? 401 : req.method !== (path === '/api/shell' ? 'GET' : 'POST') ? 405 : 200;
  if (status !== 200) { res.writeHead(status).end(); return true; }
  const reply = (body: unknown, code = 200) => res.writeHead(code, { 'Content-Type': 'application/json' }).end(JSON.stringify(body));
  if (path === '/api/shell') {
    reply({ app: 'tarcsweb', openMode: config.openMode, askEngine: config.askEngine, engines: engines(), chrome: shellInfo().chrome, os: OS });
    return true;
  }
  let body = '';
  for await (const chunk of req) {
    body += chunk;
    if (body.length > 8192) { reply({ error: 'Request too large' }, 413); return true; }
  }
  let input: unknown;
  try { input = JSON.parse(body); } catch { reply({ error: 'Invalid JSON' }, 400); return true; }
  const m = input as { mode?: unknown; path?: unknown; remember?: unknown } | null;
  // The launcher's fallback chooser: the same switch as Settings, plus the remember box.
  if (path === '/api/shell/engine') {
    if (!m || typeof m.remember !== 'boolean' || !engines().some((e) => e.mode === m.mode && e.available)) {
      reply({ error: 'Invalid view engine' }, 400);
      return true;
    }
    reply({ error: (await switchEngine(m.mode as OpenMode, '/', { askEngine: !m.remember })).error });
    return true;
  }
  if (!m || (m.mode !== 'chrome-app' && m.mode !== 'chrome-tab') || (m.path !== undefined && (typeof m.path !== 'string' || m.path.length > 4096))) {
    reply({ error: 'Invalid open mode or path' }, 400);
    return true;
  }
  reply({ error: await openSurface(m.mode, m.path as string | undefined) });
  return true;
}

export function watchShellParent(quit: () => void) {
  const pid = Number(process.env.CW_PARENT_PID);
  if (!IN_TAURI || !Number.isSafeInteger(pid) || pid <= 0) return;
  const timer = setInterval(() => {
    try { process.kill(pid, 0); } catch (err) {
      if ((err as NodeJS.ErrnoException).code === 'ESRCH') {
        clearInterval(timer);
        quit();
      }
    }
  }, 2000);
  timer.unref();
}
