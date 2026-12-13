import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, readdirSync } from 'node:fs';
import { mkdir, mkdtemp, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { tr } from '../../server/i18n.ts';

export function cefRuntime(cache: string) {
  const distDir = join(import.meta.dirname, 'runtime');
  const windows = process.platform === 'win32';
  const executable = windows ? 'browser-host.exe' : 'browser-host';
  const required = [executable, 'icudtl.dat', 'v8_context_snapshot.bin', 'resources.pak', 'locales/en-US.pak',
    ...(windows ? ['browser-host.dll', 'libcef.dll', 'chrome_elf.dll'] : ['libcef.so'])];
  if (required.every(file => existsSync(join(distDir, file)))) return { bin: join(distDir, executable), dist: distDir };
  // Only a checkout can use a development build with a cached runtime.
  if (!existsSync(join(import.meta.dirname, 'Cargo.toml'))) return null;
  if (process.platform !== 'linux') return null;
  const root = join(cache, 'cef');
  const dirs = (existsSync(root) ? readdirSync(root) : [])
    .filter(v => /^158(?:\.|$)/.test(v)).sort((a, b) => b.localeCompare(a, 'en', { numeric: true }))
    .map(v => join(root, v));
  dirs.push(join(homedir(), '.cache/tarcsweb-cef/cef'));
  const dist = dirs.find(dir => ['libcef.so', 'icudtl.dat', 'v8_context_snapshot.bin'].every(file => existsSync(join(dir, file))));
  if (!dist) return null;
  const bin = [dist, join(import.meta.dirname, 'target/release'), join(import.meta.dirname, 'target/debug')]
    .map(dir => join(dir, 'browser-host')).find(file => existsSync(file));
  return bin ? { bin, dist } : null;
}

type Reply = { memfd?: string; targetId?: string; error?: boolean; shutdown?: boolean };
export class CefHost {
  child: ChildProcess;
  dir: string;
  ready: Promise<Reply>;
  viewing = false;
  onViewer?: () => void;
  private replies: Array<{ resolve: (r: Reply) => void; reject: (e: Error) => void }> = [];
  private stopped = false;

  static async launch(runtime: NonNullable<ReturnType<typeof cefRuntime>>, cache: string, port: number) {
    const profile = resolve(cache, 'browser/cef-profile');
    await mkdir(profile, { recursive: true, mode: 0o700 });
    const cwd = await mkdtemp(join(profile, 'run-'));
    const linux = process.platform === 'linux';
    const env = { ...process.env, PORT: String(port), CEF_PROFILE: profile,
      ...(linux && { LD_LIBRARY_PATH: runtime.dist, XDG_CONFIG_HOME: cwd, XDG_RUNTIME_DIR: cwd, TMPDIR: '/proc/self/cwd', HOME: cwd }) };
    for (const key of ['DISPLAY', 'WAYLAND_DISPLAY', 'WAYLAND_SOCKET', 'DBUS_SESSION_BUS_ADDRESS']) Reflect.deleteProperty(env, key);
    const child = spawn(runtime.bin, [
      ...(linux ? ['--ozone-platform=headless'] : []), '--no-startup-window', '--disable-background-networking', '--disable-gpu',
      '--remote-debugging-address=127.0.0.1', '--mute-audio', '--disable-audio-output',
      '--disable-features=HardwareMediaKeyHandling', '--resources-dir-path=' + runtime.dist,
      '--locales-dir-path=' + join(runtime.dist, 'locales'),
    ], { env, cwd, detached: linux, windowsHide: true, stdio: 'pipe' });
    return new CefHost(child, cwd);
  }

  private constructor(child: ChildProcess, dir: string) {
    this.child = child;
    this.dir = dir;
    this.ready = this.receive();
    const stop = () => {
      this.stopped = true;
      for (const p of this.replies.splice(0)) p.reject(new Error(tr('The CEF browser stopped.')));
    };
    child.once('close', stop);
    child.once('error', stop);
    child.stdin!.on('error', stop);
    createInterface({ input: child.stdout! }).on('line', line => {
      if (line === 'viewer on' || line === 'viewer off') {
        this.viewing = line === 'viewer on';
        this.onViewer?.();
        return;
      }
      if (!line.startsWith('host ')) return;
      const reply: Reply = JSON.parse(line.slice(5));
      const p = this.replies.shift();
      if (reply.error) p?.reject(new Error(tr('This tab is no longer available.')));
      else p?.resolve(reply);
    });
  }

  private receive() {
    const pending = Promise.withResolvers<Reply>();
    this.replies.push(pending);
    const timer = setTimeout(() => {
      pending.reject(new Error(tr('CEF did not answer in time.')));
      this.child.kill();
    }, 10_000);
    return pending.promise.finally(() => clearTimeout(timer));
  }

  command(op: string, params: object = {}) {
    if (this.stopped) return Promise.reject(new Error(tr('The CEF browser stopped.')));
    const reply = this.receive();
    this.child.stdin!.write(JSON.stringify({ ...params, op }) + '\n');
    return reply;
  }

  cleanup() {
    return rm(this.dir, { recursive: true, force: true });
  }
}
