import { spawn } from 'node:child_process';
import { tr } from './i18n.ts';
import { accessSync, constants, realpathSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { delimiter, isAbsolute, join, resolve } from 'node:path';
import { launch, openSurface } from './appWindow.ts';
import { config } from './config.ts';
import type { EngineInfo, OpenMode } from './protocol.ts';
import { saveSettings } from './settings.ts';
import { IN_TAURI, shellSend } from './shell.ts';

const ROOT = resolve(import.meta.dirname, '..');
const PORT = Number(process.env.CW_PORT) || 24817;
// How long a new client has to connect and say engine-ready before the switch counts as failed.
const READY_MS = 30_000;

const runnable = (path: string) => {
  try {
    accessSync(path, constants.X_OK);
    return statSync(path).isFile();
  } catch {
    return false;
  }
};
const onPath = (name: string) => (process.env.PATH ?? '').split(delimiter).filter((dir) => isAbsolute(dir)).map((dir) => join(dir, name)).find(runnable) ?? null;
// CW_NATIVE_BIN is resolved once, so the file that was checked is the file that runs.
const NATIVE_SET = process.env.CW_NATIVE_BIN ? (() => { try { return realpathSync(process.env.CW_NATIVE_BIN!); } catch { return null; } })() : undefined;

const nativePlatforms = ['linux', 'win32', 'darwin'];

// The launcher's sidecar (CW_NATIVE_BIN), a binary on PATH, or this checkout's release build.
export function nativeBinary(): string | null {
  if (!nativePlatforms.includes(process.platform)) return null;
  if (NATIVE_SET !== undefined) return NATIVE_SET && runnable(NATIVE_SET) ? NATIVE_SET : null;
  // In the desktop app the launcher starts native, so only the binary it found (CW_NATIVE_BIN) counts.
  if (IN_TAURI) return null;
  const name = process.platform === 'win32' ? 'tarcsweb-desktop.exe' : 'tarcsweb-desktop';
  const built = join(ROOT, 'desktop/target/release', name);
  return onPath(name) ?? (runnable(built) ? built : null);
}

// The installed desktop app, for a server that runs without it.
function desktopBinary(): string | null {
  const set = process.env.CW_DESKTOP_BIN;
  if (set) return runnable(set) ? set : null;
  const paths = process.platform === 'darwin' ? ['/Applications/tarcsweb.app/Contents/MacOS/tarcsweb']
    : process.platform === 'win32' ? [join(process.env.LOCALAPPDATA ?? join(homedir(), 'AppData/Local'), 'tarcsweb/tarcsweb.exe')]
    : ['/usr/bin/tarcsweb'];
  return paths.find(runnable) ?? null;
}

// Desktop stays pickable without the app and then waits for its next launch.
export function engines(): EngineInfo[] {
  const list: EngineInfo[] = [{ mode: 'desktop', available: true }, { mode: 'chrome-app', available: true }, { mode: 'chrome-tab', available: true }];
  if (nativePlatforms.includes(process.platform)) list.push(nativeBinary() ? { mode: 'native', available: true } : { mode: 'native', available: false, reason: tr('The native client is not installed.') });
  return list;
}

// Starts the GPUI client; gen lets it report engine-ready. A start that exits before connecting is an error.
function spawnNative(gen?: number, exited?: (error: string) => void): string | null {
  if (IN_TAURI) {
    shellSend({ cmd: 'engine', mode: 'native', ...(gen !== undefined && { gen }) });
    return null;
  }
  const bin = nativeBinary();
  if (!bin) return tr('The native client is not installed.');
  const env = { TARCSWEB_WS_URL: `ws://127.0.0.1:${PORT}/ws`, ...(gen !== undefined && { TARCSWEB_ENGINE_GEN: String(gen) }) };
  if (process.env.CW_LAUNCH_DRY_RUN === '1') {
    console.log(`launch (dry run): ${JSON.stringify([bin])} env ${JSON.stringify(env)}`);
    return null;
  }
  const child = spawn(bin, [], { detached: true, stdio: 'ignore', env: { ...process.env, ...env } });
  child.on('error', (e) => exited?.(tr('Could not start the native client: {error}', { error: e.message })));
  child.on('exit', (code, signal) => code !== 0 && exited?.(tr('The native client stopped ({reason}).', { reason: signal ?? tr('exit {code}', { code: String(code) }) })));
  child.unref();
  return null;
}

// Opens the native client without a switch (a folder opened from the file manager).
export const openNative = () => Promise.resolve(spawnNative());

const pending = new Map<number, { mode: OpenMode; finish: (error: string | null) => void }>();
// A client opened by switch gen says it is on screen.
export const engineReady = (gen: number) => pending.get(gen)?.finish(null);
export function engineFailed(gen: number, error: string): boolean {
  const attempt = pending.get(gen);
  if (attempt?.mode !== 'native') return false;
  attempt.finish(error);
  return true;
}

let generation = 0;
let chain: Promise<unknown> = Promise.resolve();
let announce: (mode: OpenMode, gen: number) => void = () => {};
// index.ts tells every client which engine took over.
export const onEngineOpened = (fn: typeof announce) => void (announce = fn);

export function rememberNativeFallback(): Promise<string | null> {
  const job = chain.then(() => config.openMode === 'native' ? saveSettings({ askEngine: true }) : null);
  chain = job;
  return job;
}

const withGen = (path: string, gen: number) => {
  const url = new URL(path, 'http://app.invalid');
  url.searchParams.set('eg', String(gen));
  return url.pathname + url.search + url.hash;
};

// One switch at a time: open the engine, wait until its client says engine-ready, then save and announce.
// A failure saves nothing and leaves the old client open. later: desktop without the app, saved for its next launch.
export function switchEngine(mode: OpenMode, path = '/', patch: { askEngine?: boolean } = {}): Promise<{ error: string | null; later?: boolean }> {
  const gen = ++generation;
  const job = chain.then(async (): Promise<{ error: string | null; later?: boolean }> => {
    if (!engines().some((e) => e.mode === mode && e.available)) return { error: tr('This view engine is not available here') };
    if (mode === 'desktop' && !IN_TAURI && !desktopBinary()) {
      const error = await saveSettings({ openMode: mode, ...patch });
      return error ? { error } : { error: null, later: true };
    }
    let fail: (error: string) => void = () => {};
    const outcome = new Promise<string | null>((done) => {
      const finish = (error: string | null) => {
        clearTimeout(timer);
        pending.delete(gen);
        done(error);
      };
      const timer = setTimeout(() => finish(tr(mode === 'native' ? 'The native client did not open in time.' : 'The new window did not open in time.')), READY_MS);
      fail = finish;
      pending.set(gen, { mode, finish });
    });
    const started = mode === 'native' ? spawnNative(gen, fail)
      : mode === 'desktop' && !IN_TAURI ? await launch(desktopBinary()!, ['--engine-gen', String(gen)])
      : await openSurface(mode, withGen(path, gen));
    if (started) fail(started);
    const error = await outcome;
    if (error) return { error };
    const saved = await saveSettings({ openMode: mode, ...patch });
    if (saved) return { error: saved };
    announce(mode, gen);
    if (IN_TAURI) shellSend({ cmd: 'engine-opened', mode });
    return { error: null };
  });
  chain = job;
  return job;
}
