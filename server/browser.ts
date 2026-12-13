import { execFile, execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { tr } from './i18n.ts';
import { CefHost, cefRuntime } from '../desktop/browser-host/host.ts';
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import { constants } from 'node:fs';
import { access, chmod, mkdir, readFile, readdir, realpath, rename, rm, writeFile } from 'node:fs/promises';
import type { IncomingMessage } from 'node:http';
import { connect, createServer, type Server } from 'node:net';
import { homedir, tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import type { Duplex } from 'node:stream';
import { WebSocket, WebSocketServer } from 'ws';
import { CACHE_DIR, config, obj, rawConfig } from './config.ts';
import { levelGet } from './leveldb.ts';
import { onPerfChange, tuning } from './profile.ts';
import { onAgentsChange, saveSettings } from './settings.ts';
import { BROWSER_TEXT_MAX } from './protocol.ts';
import { BrowserFeedbackLayer, type FeedbackAnchors, type FeedbackPin } from './browserFeedback.ts';
import type { BrowserClientMessage, BrowserServerMessage, CursorShape, BrowserState, BrowserTab, BrowserTool, BrowserWhy } from './protocol.ts';
import { NO_FFMPEG, REC_SIZE, Recording, clearRecordings, deleteRecording, encoder, listRecordings, prune, sweepParts, videoOf, type Saved } from './recorder.ts';

// An isolated Chrome on a hidden display, shown live in the Browser panel. It starts when a panel opens or a panel pack
// needs it, and stops once neither has needed it for browserIdleMs. MCP packs attach to it through its DevTools port.

const DIR = join(CACHE_DIR, 'browser');
// On real disk, so logins survive restarts.
const PROFILE = join(DIR, 'profile');
// Informational: which server last owned the profile, and the Xvfb and Chrome it started.
const OWNER = join(DIR, 'owner.json');
// The last bridge device id read from the panel extension's storage, for when that storage cannot be parsed.
const DEVICE_CACHE = join(DIR, 'device.json');
// Cookie file of the hidden display, rewritten on every start.
const XAUTH = join(DIR, 'xauthority');
const WIN = { w: 1280, h: 860 };
// The hidden screen (CSS px) before any panel reported its monitor, roomy so the window can grow to the panel's size;
// it scales with the device scale factor up to SCREEN_MAX.
const SCREEN = { w: 3840, h: 2400 };
const SCREEN_MAX = { w: 5120, h: 3200 };
// Room past the monitor (CSS px) for the 240 px resize() keeps free plus the window's own toolbar.
const SCREEN_PAD = 320;
// Chrome refuses narrower windows, so a narrower panel shows the page scaled down.
const MIN_WIN = { w: 500, h: 320 };
// Claude in Chrome's native messaging host. A custom --user-data-dir reads hosts from <profile>/NativeMessagingHosts only.
const NATIVE_HOST = 'com.anthropic.claude_code_browser_extension.json';
// Claude in Chrome's Web Store id, for when the native host manifest lists no extension.
const EXTENSION_ID = 'fcoeoabgfenejglbffodgkkbkcdhcgfn';
const DEVICE_KEY = 'bridgeDeviceId';
const DEVICE_ID = /^\s*"?([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})"?\s*$/;
// Steps of a start that talk to Chrome; a hung Chrome fails the start instead of blocking every later start and stop.
const STEP_MS = 10_000;
// A tool call holds Chrome until it ends; past this, a call whose session is no longer working counts as abandoned.
const LEASE_MAX_MS = 10 * 60_000;
const CLAUDE_TTL_MS = 30_000;
const SETUP_OPEN = "The Browser panel's Chrome is open as a setup window on the desktop. Close that window, then try again.";

// CW_BROWSER_PORT or config browser.port, read once: the panel packs get it before Chrome starts, so Chrome never moves.
// DevTools on loopback has no auth, so any local process of this user can drive this Chrome; the MCP packs need it so.
const PORT_DEFAULT = 9333;
function wantedPort() {
  const n = Number(process.env.CW_BROWSER_PORT || obj(rawConfig.value.browser).port);
  return Number.isInteger(n) && n > 1023 && n <= 65535 ? n : PORT_DEFAULT;
}
const portFree = (port: number) =>
  new Promise<boolean>((ok) => {
    const s = createServer();
    s.once('error', () => ok(false));
    s.listen({ port, host: '127.0.0.1', exclusive: true }, () => s.close(() => ok(true)));
  });

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const STALE = 'This start was stopped.';
// Fails after ms, or as soon as the run's signal aborts, so a stop never waits on a hung step.
function timed<T>(p: Promise<T>, ms: number, what: string, signal?: AbortSignal) {
  let t: NodeJS.Timeout | undefined;
  let off = () => {};
  return Promise.race([p, new Promise<never>((_, fail) => {
    t = setTimeout(() => fail(new Error(`Chrome did not answer ${what} in time.`)), ms);
    if (!signal) return;
    const stop = () => fail(new Error(STALE));
    if (signal.aborted) return stop();
    signal.addEventListener('abort', stop, { once: true });
    off = () => signal.removeEventListener('abort', stop);
  })]).finally(() => {
    clearTimeout(t);
    off();
  });
}

// ---- Platform: the OS-specific helpers. Linux runs a headed Chrome on a private Xvfb, or a headless one when Xvfb is
// missing; macOS and Windows always run it headless. Headless Chrome cannot host Claude in Chrome.
const OS = process.platform === 'linux' ? 'linux' : process.platform === 'darwin' ? 'mac' : process.platform === 'win32' ? 'windows' : null;
const UNSUPPORTED = 'The Browser panel runs on Linux, macOS and Windows only.';

type Kind = 'flatpak' | 'chrome' | 'chromium' | 'brave' | 'edge' | 'cft';
// A Chrome found on this machine; path is the Flatpak app id or the binary.
type Found = { kind: Kind; path: string };
type Display = 'xvfb' | 'headless';
// The owner's own desktop, where the setup window opens: X11 (XWayland too) when the server has DISPLAY, else Wayland.
type Desk = 'x11' | 'wayland';
const deskMode = (): Desk | null => (OS !== 'linux' ? null : process.env.DISPLAY ? 'x11' : process.env.WAYLAND_DISPLAY ? 'wayland' : null);
type Engine = { label: string; cmd: string; args: string[]; flatpak: string | null; kind: Kind };
const LABEL: Record<Kind, string> = { flatpak: 'Flatpak Chrome', chrome: 'Google Chrome', chromium: 'Chromium', brave: 'Brave', edge: 'Microsoft Edge', cft: 'Chrome for Testing' };
const FLATPAK_ID = 'com.google.Chrome';
const NATIVE = ['google-chrome-stable', 'google-chrome', 'chromium', 'chromium-browser', 'brave-browser', 'microsoft-edge'];
// Chromium-based and speak CDP, so the same flags work; tried in this order, each in /Applications then ~/Applications.
const MAC_APPS: [Kind, string][] = [
  ['chrome', 'Applications/Google Chrome.app/Contents/MacOS/Google Chrome'],
  ['chromium', 'Applications/Chromium.app/Contents/MacOS/Chromium'],
  ['brave', 'Applications/Brave Browser.app/Contents/MacOS/Brave Browser'],
  ['edge', 'Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge'],
];
const NO_BROWSER = 'No supported browser found. Install Google Chrome, Chromium, Brave or Microsoft Edge, or set CW_BROWSER_BIN to the browser binary.';
// Set when the last search passed over a snap browser, so the error can say why it found nothing.
let snapSkipped = false;

const flags = (port: number, scale: number, display: Display | Desk) => [
  `--user-data-dir=${PROFILE}`, `--remote-debugging-port=${port}`, '--no-first-run', '--no-default-browser-check',
  // A real keyring or Keychain would pop its unlock dialog on the owner's desktop.
  OS === 'mac' ? '--use-mock-keychain' : '--password-store=basic',
  display === 'headless' ? '--headless=new' : display === 'wayland' ? '--ozone-platform=wayland' : '--ozone-platform=x11', `--window-size=${WIN.w},${WIN.h}`,
  ...(display === 'x11' || display === 'wayland' ? [] : ['--window-position=0,0']),
  // A hidden browser must never play sound on the owner's desktop, nor answer his media keys (MPRIS).
  '--mute-audio', '--disable-audio-output', '--disable-features=HardwareMediaKeyHandling',
  // Frames come in device px, so a HiDPI viewer gets sharp text instead of an upscaled picture.
  ...(scale !== 1 ? [`--force-device-scale-factor=${scale}`] : []),
];

const hasFlatpak = (id: string, signal: AbortSignal) =>
  new Promise<boolean>((ok) => execFile('flatpak', ['info', id], { timeout: STEP_MS, signal }, (err) => ok(!err)));
const runnable = (p: string) => access(p, OS === 'windows' ? constants.F_OK : constants.X_OK).then(() => true, () => false);

async function onPath(name: string, skipSnap = false) {
  for (const dir of (process.env.PATH ?? '').split(delimiter)) {
    const p = dir && join(dir, name);
    if (!p || !(await runnable(p))) continue;
    // Snap Chromium cannot read a profile under a hidden home folder.
    if (p.startsWith('/snap/') || (await realpath(p).catch(() => p)).startsWith('/snap/')) {
      if (skipSnap) snapSkipped = true;
      continue;
    }
    return p;
  }
  return null;
}

// Playwright's newest Chrome for Testing build.
async function cftPath() {
  const root = OS === 'windows' ? process.env.PLAYWRIGHT_BROWSERS_PATH || join(process.env.LOCALAPPDATA || join(homedir(), 'AppData', 'Local'), 'ms-playwright') : join(homedir(), '.cache/ms-playwright');
  const dirs = (await readdir(root).catch(() => [] as string[])).filter((d) => /^chromium-\d+$/.test(d)).sort((a, b) => parseInt(b.slice(9)) - parseInt(a.slice(9)));
  const binaries = OS === 'windows' ? ['chrome-win64/chrome.exe', 'chrome-win/chrome.exe'] : ['chrome-linux64/chrome', 'chrome-linux/chrome'];
  for (const d of dirs) for (const sub of binaries) if (await runnable(join(root, d, sub))) return join(root, d, sub);
  return null;
}

const kindOf = (path: string): Kind =>
  /ms-playwright|for.testing/i.test(path) ? 'cft' : /brave/i.test(path) ? 'brave' : /msedge|microsoft.edge/i.test(path) ? 'edge' : /chromium/i.test(path) ? 'chromium' : 'chrome';

// CW_BROWSER_BIN or config browser.bin: "flatpak", "flatpak:<app id>" or a Chrome binary path. Otherwise Linux tries
// Flatpak Chrome, a native Chrome, Chromium, Brave or Edge, then Chrome for Testing; macOS takes the first installed of those.
async function findChrome(signal: AbortSignal): Promise<Found | null> {
  const raw = obj(rawConfig.value.browser).bin;
  const want = process.env.CW_BROWSER_BIN || (typeof raw === 'string' ? raw.trim() : '');
  if (want.startsWith('flatpak')) return { kind: 'flatpak', path: want.split(':')[1] || FLATPAK_ID };
  if (want) return { kind: kindOf(want), path: want };
  if (OS === 'mac') {
    for (const [kind, app] of MAC_APPS) for (const p of [join('/', app), join(homedir(), app)]) if (await runnable(p)) return { kind, path: p };
    return null;
  }
  if (OS === 'windows') {
    const apps: [Kind, string][] = [['chrome', 'Google/Chrome/Application/chrome.exe'], ['chromium', 'Chromium/Application/chrome.exe'], ['edge', 'Microsoft/Edge/Application/msedge.exe']];
    for (const [kind, app] of apps) for (const root of [process.env.ProgramFiles, process.env['ProgramFiles(x86)'], process.env.LOCALAPPDATA]) {
      if (root && await runnable(join(root, app))) return { kind, path: join(root, app) };
    }
    for (const name of ['chrome.exe', 'chromium.exe', 'msedge.exe']) {
      const path = await onPath(name);
      if (path) return { kind: kindOf(name), path };
    }
    const path = await cftPath();
    return path ? { kind: 'cft', path } : null;
  }
  if (OS !== 'linux') return null;
  snapSkipped = false;
  if (await hasFlatpak(FLATPAK_ID, signal)) return { kind: 'flatpak', path: FLATPAK_ID };
  if (signal.aborted) throw new Error(STALE);
  for (const name of NATIVE) {
    const p = await onPath(name, true);
    if (p) return { kind: kindOf(name), path: p };
  }
  if (await runnable('/opt/google/chrome/chrome')) return { kind: 'chrome', path: '/opt/google/chrome/chrome' };
  const cft = await cftPath();
  return cft ? { kind: 'cft', path: cft } : null;
}

const findDisplay = async (): Promise<Display> => (OS === 'linux' && (await onPath('Xvfb')) ? 'xvfb' : 'headless');

function launch(found: Found, port: number, scale: number, display: Display | Desk): Engine {
  const args = flags(port, scale, display);
  if (found.kind !== 'flatpak') return { label: LABEL[found.kind], cmd: found.path, args, flatpak: null, kind: found.kind };
  // No sound server in the sandbox either, so even a page that gets around --mute-audio has nowhere to play.
  const sandbox = [...(display === 'wayland' ? [] : ['--nosocket=wayland']), '--nosocket=pulseaudio', '--nofilesystem=xdg-run/pipewire-0', `--filesystem=${PROFILE}`];
  return { label: LABEL.flatpak, cmd: 'flatpak', args: ['run', ...sandbox, found.path, ...args], flatpak: found.path, kind: 'flatpak' };
}

// Why the panel cannot host Claude in Chrome here, or null when it can. Then only My Chrome sessions get Claude in Chrome.
function claudeLimit(found: Found | null, display: Display) {
  if (OS === 'mac') return "On macOS the panel's Chrome runs without a window, where Claude in Chrome cannot connect.";
  if (OS === 'windows') return "On Windows the panel's Chrome runs without a window, where Claude in Chrome cannot connect.";
  if (found?.kind === 'cft') return 'Chrome for Testing cannot install the Claude extension. Install Google Chrome to use Claude in Chrome in the panel.';
  if (display === 'headless') return 'Claude in Chrome needs a display and Xvfb is not installed. Install Xvfb to use it in the panel.';
  return null;
}

// The host manifest of the matching own Chrome; a Flatpak one points at a wrapper that only works inside Flatpak.
function hostSource(found: Found) {
  const dir = found.kind === 'flatpak' ? join(homedir(), '.var/app', found.path, 'config/google-chrome')
    : found.kind === 'chrome' ? join(homedir(), '.config/google-chrome')
    : found.kind === 'chromium' ? join(homedir(), '.config/chromium') : null;
  return dir && join(dir, 'NativeMessagingHosts', NATIVE_HOST);
}

// Copies it into the profile, the only place a custom --user-data-dir reads hosts from.
async function nativeHost(found: Found) {
  const src = hostSource(found);
  const text = src && (await readFile(src, 'utf8').catch(() => null));
  if (!text) return;
  const dest = join(PROFILE, 'NativeMessagingHosts', NATIVE_HOST);
  if ((await readFile(dest, 'utf8').catch(() => null)) === text) return;
  await mkdir(join(PROFILE, 'NativeMessagingHosts'), { recursive: true });
  await writeFile(dest, text);
}

// Flatpak needs the session bus to start; Wayland or the desktop's X display would put the window on the real desktop,
// which only the setup window (desk) wants.
function baseEnv(desk?: Desk): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...process.env };
  if (OS !== 'linux') return env;
  env.DBUS_SESSION_BUS_ADDRESS ||= `unix:path=${process.env.XDG_RUNTIME_DIR || `/run/user/${process.getuid?.()}`}/bus`;
  if (desk !== 'wayland') delete env.WAYLAND_DISPLAY;
  if (desk !== 'x11') delete env.DISPLAY;
  return env;
}

const cmdline = (pid: number) => readFile(`/proc/${pid}/cmdline`, 'utf8').then((s) => s.split('\0'), () => [] as string[]);

// Every process still holding this profile, from a server that died without cleaning up. macOS has no /proc, so ps.
async function profileProcs() {
  const flag = `--user-data-dir=${PROFILE}`;
  if (OS === 'windows') {
    const out = await new Promise<string>((ok, fail) => execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', "[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding; Get-CimInstance Win32_Process -ErrorAction Stop | Where-Object { $_.Name -in @('chrome.exe', 'chromium.exe', 'msedge.exe') } | Select-Object ProcessId,CommandLine | ConvertTo-Json -Compress"], { timeout: STEP_MS, maxBuffer: 16 << 20, windowsHide: true }, (err, s) => err ? fail(new Error(`Cannot inspect stale Chrome processes: ${err.message}`)) : ok(s)));
    if (!out.trim()) return [];
    const rows = JSON.parse(out);
    return (Array.isArray(rows) ? rows : [rows]).flatMap((row) => {
      const args = String(row.CommandLine ?? '');
      // A whole argument only: a longer profile path that starts with ours belongs to another Chrome.
      const whole = args.includes(`"${flag}"`) || ` ${args} `.includes(` ${flag} `);
      return whole && Number.isInteger(row.ProcessId) ? [row.ProcessId as number] : [];
    });
  }
  if (OS === 'mac') {
    const out = await new Promise<string>((ok) => execFile('ps', ['-axww', '-o', 'pid=,command='], { timeout: STEP_MS, maxBuffer: 16 << 20 }, (_e, s) => ok(String(s ?? ''))));
    return out.split('\n').flatMap((l) => {
      const m = /^\s*(\d+)\s(.*)$/.exec(l);
      return m && `${m[2]} `.includes(`${flag} `) ? [Number(m[1])] : [];
    });
  }
  const pids = (await readdir('/proc')).filter((d) => /^\d+$/.test(d)).map(Number);
  const hits = await Promise.all(pids.map(async (pid) => ((await cmdline(pid)).includes(flag) ? pid : 0)));
  return hits.filter(Boolean);
}

// The profile lock. Linux uses an abstract socket, which the kernel frees when its process dies. macOS has none, so a
// socket file stands in, and a dead server's file refuses connections; socket paths cap near 104 bytes there.
const LOCK_ID = `tarcsweb-browser-${process.getuid?.() ?? 0}-${createHash('sha256').update(PROFILE).digest('hex').slice(0, 12)}`;
const LOCK = OS === 'windows' ? `\\\\.\\pipe\\${LOCK_ID}` : OS === 'linux' ? `\0${LOCK_ID}` : Buffer.byteLength(join(DIR, 'lock.sock')) < 100 ? join(DIR, 'lock.sock') : join(tmpdir(), `${LOCK_ID}.sock`);

const answers = (path: string) =>
  new Promise<boolean>((ok) => {
    const c = connect(path);
    const done = (held: boolean) => {
      c.destroy();
      ok(held);
    };
    c.setTimeout(1000, () => done(true));
    c.once('connect', () => done(true));
    c.once('error', () => done(false));
  });

// The listening lock, or null while another live process holds it. Closing the server unlinks a socket file.
async function takeLock(): Promise<Server | null> {
  const listen = () =>
    new Promise<Server | null>((ok, fail) => {
      const s = createServer((c) => c.destroy());
      s.once('error', (e: NodeJS.ErrnoException) => (e.code === 'EADDRINUSE' ? ok(null) : fail(e)));
      s.listen(LOCK, () => ok(s));
    });
  const s = await listen();
  if (s || OS === 'linux' || OS === 'windows' || (await answers(LOCK))) return s;
  await rm(LOCK, { force: true });
  return listen();
}

// The Claude extensions the native host serves, read from the manifest copied into the profile.
async function extensionIds() {
  try {
    const m = JSON.parse(await readFile(join(PROFILE, 'NativeMessagingHosts', NATIVE_HOST), 'utf8'));
    const ids = (Array.isArray(m.allowed_origins) ? m.allowed_origins : []).flatMap((o: unknown) => /^chrome-extension:\/\/([a-p]{32})\/$/.exec(String(o))?.[1] ?? []);
    if (ids.length) return ids as string[];
  } catch {}
  return [EXTENSION_ID];
}

// The bridge device id of the panel's Claude extension, read from its LevelDB storage. CDP may not attach to extensions,
// so the files are the only way in; callers check the id against the live browser list before trusting it.
async function extensionDevice() {
  let failed: unknown = null;
  for (const ext of await extensionIds()) {
    try {
      const value = await levelGet(join(PROFILE, 'Default', 'Local Extension Settings', ext), DEVICE_KEY);
      const id = value && DEVICE_ID.exec(value.toString('utf8'))?.[1];
      if (!id) continue;
      void rememberDevice(id);
      return id;
    } catch (e) {
      failed = e;
    }
  }
  if (!failed) return null;
  console.log(`browser: could not read the Claude extension's storage: ${fault(failed)}`);
  const saved = obj(await readFile(DEVICE_CACHE, 'utf8').then((s) => JSON.parse(s)).catch(() => null));
  return saved.profile === PROFILE && typeof saved.id === 'string' && DEVICE_ID.test(saved.id) ? saved.id : null;
}

// The id of the installed Claude extension, or null. Chrome unpacks each version under Extensions/<id>; an uninstall
// removes the folder.
async function installedExtension() {
  for (const id of await extensionIds()) {
    const dir = join(PROFILE, 'Default', 'Extensions', id);
    for (const v of await readdir(dir).catch(() => [] as string[])) {
      if (await access(join(dir, v, 'manifest.json')).then(() => true, () => false)) return id;
    }
  }
  return null;
}

// The page the setup window opens on: the extension's Web Store page, or its sign-in page once it is installed.
async function setupUrl() {
  const id = await installedExtension();
  return id ? `chrome-extension://${id}/sidepanel.html` : `https://chromewebstore.google.com/detail/claude/${(await extensionIds())[0]}`;
}

// A host manifest, in the profile or ready to be copied there, whose program exists; a stale one fails to connect.
async function hostReady(found: Found | null) {
  for (const p of [join(PROFILE, 'NativeMessagingHosts', NATIVE_HOST), found && hostSource(found)]) {
    const m = p ? obj(await readFile(p, 'utf8').then((s) => JSON.parse(s)).catch(() => null)) : {};
    if (typeof m.path === 'string' && (await runnable(m.path))) return true;
  }
  return false;
}

let savedDevice = '';
async function rememberDevice(id: string) {
  if (id === savedDevice) return;
  savedDevice = id;
  await writeFile(DEVICE_CACHE, JSON.stringify({ profile: PROFILE, id })).catch((e) => console.log(`browser: saving the device id failed: ${fault(e)}`));
}

// The last stderr lines that look like a reason; Chrome also logs plenty of harmless noise there.
const tail = (s: string) => s.split('\n').filter((l) => /error|fail|cannot|can't|denied|not found|no such/i.test(l)).slice(-2).join(' · ').slice(0, 300);

// One MIT-MAGIC-COOKIE-1 entry in the Xauthority format. FamilyWild with no display number matches any display, and Xvfb
// loads every cookie in its -auth file, so the file can be written before the display number is known.
async function writeXauth() {
  const field = (b: Buffer) => {
    const n = Buffer.alloc(2);
    n.writeUInt16BE(b.length);
    return Buffer.concat([n, b]);
  };
  const family = Buffer.from([0xff, 0xff]);
  const entry = Buffer.concat([family, field(Buffer.alloc(0)), field(Buffer.alloc(0)), field(Buffer.from('MIT-MAGIC-COOKIE-1')), field(randomBytes(16))]);
  await writeFile(XAUTH, entry, { mode: 0o600 });
  await chmod(XAUTH, 0o600);
}

// A display Chrome can draw on without showing up on the desktop: a private Xvfb that only clients holding its cookie
// can reach. Linux only; findDisplay() picks headless elsewhere.
function spawnDisplay(screen: { w: number; h: number }) {
  return spawn('Xvfb', ['-displayfd', '3', '-screen', '0', `${screen.w}x${screen.h}x24`, '-nolisten', 'tcp', '-auth', XAUTH], { stdio: ['ignore', 'ignore', 'pipe', 'pipe'] });
}

async function displayEnv(proc: ChildProcess, signal: AbortSignal): Promise<NodeJS.ProcessEnv> {
  const display = await timed(new Promise<string>((ok, fail) => {
    let out = '';
    let err = '';
    const t = setTimeout(() => fail(new Error('Xvfb did not start within 5 s')), 5000);
    proc.stdio[3]!.on('data', (d: Buffer) => {
      out += d;
      if (!out.includes('\n')) return;
      clearTimeout(t);
      ok(out.trim());
    });
    proc.stderr!.on('data', (d: Buffer) => (err = (err + d).slice(-2000)));
    proc.once('error', (e) => {
      clearTimeout(t);
      fail(new Error(`Xvfb failed to start: ${e.message}`));
    });
    proc.once('exit', (code) => {
      clearTimeout(t);
      fail(new Error(`Xvfb exited (${code}). ${tail(err)}`.trim()));
    });
  }), 6000, 'the hidden display', signal);
  // Flatpak copies the matching cookie from XAUTHORITY into its sandbox.
  return { ...baseEnv(), DISPLAY: `:${display}`, XAUTHORITY: XAUTH };
}

const gone = (p: ChildProcess) => p.exitCode !== null || p.signalCode !== null;
const exited = (p: ChildProcess, ms: number) =>
  gone(p) ? Promise.resolve(true) : new Promise<boolean>((ok) => {
    const t = setTimeout(() => ok(false), ms);
    p.once('exit', () => {
      clearTimeout(t);
      ok(true);
    });
  });
// Chrome runs as its own process group, so one signal reaches every helper it started.
function signal(p: ChildProcess, group: boolean, sig: NodeJS.Signals) {
  try {
    if (p.pid && OS === 'windows') {
      execFileSync('taskkill', ['/pid', String(p.pid), '/T', '/F'], { timeout: 3000, stdio: 'ignore', windowsHide: true });
      return;
    }
    if (p.pid) process.kill(group ? -p.pid : p.pid, sig);
  } catch {}
}
async function end(p: ChildProcess, group: boolean, wait: number) {
  if (!(await exited(p, wait))) {
    signal(p, group, 'SIGTERM');
    if (!(await exited(p, 2000))) signal(p, group, 'SIGKILL');
  }
  // Flatpak's leftovers (dbus proxy) stay in the group after the leader exits.
  if (group) signal(p, true, 'SIGTERM');
}

const alive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

type Owner = { server?: number; run?: number; xvfb?: number; chrome?: number };
const readOwner = (): Promise<Owner | null> => readFile(OWNER, 'utf8').then((s) => obj(JSON.parse(s)) as Owner, () => null);
// Written aside and renamed in, so a reader never sees half a file.
async function writeAside(path: string, data: Owner) {
  const tmp = `${path}.${process.pid}.tmp`;
  await writeFile(tmp, JSON.stringify(data));
  return tmp;
}

type Pending = { ok: (v: any) => void; fail: (e: Error) => void };

// A minimal flat-session CDP client over the browser endpoint.
class Cdp {
  private seq = 0;
  private pending = new Map<number, Pending>();
  private ws: WebSocket;

  constructor(ws: WebSocket, onEvent: (method: string, params: any, session?: string) => void, onClose: () => void) {
    this.ws = ws;
    // The close event follows and fails what is pending.
    ws.on('error', () => {});
    ws.on('message', (raw) => {
      let m: any;
      try {
        m = JSON.parse(String(raw));
      } catch {
        return;
      }
      if (m.id === undefined) return onEvent(m.method, m.params, m.sessionId);
      const p = this.pending.get(m.id);
      this.pending.delete(m.id);
      if (m.error) p?.fail(new Error(m.error.message));
      else p?.ok(m.result);
    });
    ws.on('close', () => {
      for (const p of this.pending.values()) p.fail(new Error('DevTools connection closed'));
      this.pending.clear();
      onClose();
    });
  }

  send<T = any>(method: string, params: object = {}, sessionId?: string | null): Promise<T> {
    if (this.ws.readyState !== WebSocket.OPEN) return Promise.reject(new Error('DevTools connection closed'));
    const id = ++this.seq;
    this.ws.send(JSON.stringify(sessionId ? { id, method, params, sessionId } : { id, method, params }));
    return new Promise<T>((ok, fail) => this.pending.set(id, { ok, fail }));
  }

  close() {
    this.ws.close();
  }

  // A handshake still open when its run goes stale is cut, so it never lands on a torn-down run.
  static open(url: string, signal: AbortSignal) {
    return new Promise<WebSocket>((ok, fail) => {
      if (signal.aborted) return fail(new Error(STALE));
      const ws = new WebSocket(url, { perMessageDeflate: false, maxPayload: 256 << 20, handshakeTimeout: STEP_MS });
      const cut = () => {
        ws.terminate();
        fail(new Error(STALE));
      };
      signal.addEventListener('abort', cut, { once: true });
      ws.once('open', () => {
        signal.removeEventListener('abort', cut);
        ok(ws);
      });
      ws.once('error', (e) => {
        signal.removeEventListener('abort', cut);
        fail(new Error(`Chrome's DevTools connection failed: ${e.message}`));
      });
    });
  }
}

type Viewer = { open: boolean; visible: boolean; w: number; h: number; dpr: number };
type ScreencastFrame = {
  data: string;
  sessionId: number;
  metadata: { deviceWidth: number; deviceHeight: number; timestamp?: number };
};
type Screencast = {
  key: string;
  session: string;
  w: number;
  h: number;
  scale: number;
  rec: Recording | null;
  ready: boolean;
  revision: number;
  timestamp: number;
  lastJpeg: ScreencastFrame | null;
  pending: ScreencastFrame | null;
  flush: NodeJS.Immediate | null;
  settle: NodeJS.Timeout | null;
};
// What one start created, so its teardown reaches all of it even when a newer start or stop came in between.
// abort fires when the run goes stale, so its pending steps give up at once.
type CrashTab = { url: string; active: boolean; feedback?: TargetFeedback };
type Run = { cef?: CefHost | null; surface?: { memfd: string; socket: string }; reopen?: CrashTab[]; run: number; abort: AbortController; lock: Server | null; xvfb: ChildProcess | null; chrome: ChildProcess | null; cdp: Cdp | null };
type TargetFeedback = { anchors: FeedbackAnchors; marks?: { viewer: WebSocket; pins: FeedbackPin[]; color?: string } };
const num = (v: unknown, lo: number, hi: number) => (typeof v === 'number' && Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : lo);
const text = (v: unknown, max: number) => (typeof v === 'string' && v.length <= max ? v : null);
const BUTTONS = ['none', 'left', 'middle', 'right'];
const MOUSE: Record<string, string> = { move: 'mouseMoved', down: 'mousePressed', up: 'mouseReleased', wheel: 'mouseWheel' };

// Agent cursor: agents send input over their own DevTools connections, so a script in an isolated world (no globals in
// the page) reports trusted pointer input through a binding. The panel's own mouse events carry OWNER_TWIST, so it skips them.
const OWNER_TWIST = 7;
const CURSOR_WORLD = 'cw-cursor';
const CURSOR_BINDING = 'cwCursor';
const CURSOR_OFF = 'cwCursorOff';
// Globals here live in the isolated world only. Chrome reuses the world per frame, so a rerun turns the earlier copy off
// first, and a detach turns it off too; a copy that missed both sends an old token, which is ignored.
const cursorScript = (token: string) => `(() => {
  globalThis.${CURSOR_OFF}?.();
  const send = globalThis.${CURSOR_BINDING};
  if (typeof send !== 'function') return;
  const o = { capture: true, passive: true };
  let last = null, t = 0;
  const at = (e) => {
    let x = e.clientX, y = e.clientY;
    for (let w = window; w !== w.top; w = w.parent) {
      const f = w.frameElement;
      if (!f) return null;
      const r = f.getBoundingClientRect();
      x += r.left + f.clientLeft;
      y += r.top + f.clientTop;
    }
    return Math.round(x) + ' ' + Math.round(y);
  };
  const field = 'textarea,input:not([type=checkbox],[type=radio],[type=range],[type=button],[type=submit],[type=reset],[type=color],[type=file],[type=image])';
  // The cursor Chrome shows there; auto means an I-beam over a field or selectable text, else the arrow.
  const shape = (e) => {
    const t = e.composedPath()[0];
    if (!(t instanceof Element)) return 'arrow';
    const c = getComputedStyle(t).cursor;
    if (c === 'pointer') return 'hand';
    if (c === 'text' || c === 'vertical-text') return 'text';
    if (c !== 'auto') return 'arrow';
    if (t.isContentEditable || t.matches(field)) return 'text';
    const n = document.caretRangeFromPoint?.(e.clientX, e.clientY)?.startContainer;
    if (n?.nodeType !== 3 || !n.parentElement || getComputedStyle(n.parentElement).userSelect === 'none') return 'arrow';
    const r = document.createRange();
    r.selectNodeContents(n);
    for (const b of r.getClientRects()) if (e.clientX >= b.left && e.clientX <= b.right && e.clientY >= b.top && e.clientY <= b.bottom) return 'text';
    return 'arrow';
  };
  const report = (k, e) => {
    const p = at(e);
    if (p) send('${token} ' + k + ' ' + p + ' ' + shape(e));
  };
  const skip = (e) => !e.isTrusted || e.twist === ${OWNER_TWIST};
  const move = (e) => {
    if (skip(e)) return;
    last = e;
    t ||= setTimeout(() => { t = 0; report('move', last); last = null; }, 33);
  };
  const down = (e) => {
    if (skip(e)) return;
    clearTimeout(t);
    t = 0;
    last = null;
    report('down', e);
  };
  globalThis.${CURSOR_OFF} = () => {
    clearTimeout(t);
    t = 0;
    last = null;
    removeEventListener('pointermove', move, o);
    removeEventListener('pointerdown', down, o);
    delete globalThis.${CURSOR_OFF};
  };
  addEventListener('pointermove', move, o);
  addEventListener('pointerdown', down, o);
})()`;
const fault = (e: unknown) => (e instanceof Error ? e.message : String(e));

class BrowserHost {
  // Pages get it with the main socket's hello; the browser sockets need it on top of the origin and host checks.
  readonly key = randomBytes(24).toString('base64url');
  readonly adapterKey = randomBytes(24).toString('base64url');
  private dispatch: Promise<void> = Promise.resolve();
  private selected = new Map<string, string>();
  private adapters = new Set<WebSocket>();
  private wss = new WebSocketServer({ noServer: true, maxPayload: 1 << 20 });
  private viewers = new Map<WebSocket, Viewer>();
  private local = new WeakSet<WebSocket>();
  private nativeViewer?: WebSocket;
  private runtime = config.browserEngine === 'chrome' ? null : cefRuntime(CACHE_DIR);
  private state: BrowserState = {
    status: 'stopped', error: null, engine: null, port: null, held: false, agents: config.browserAgents, tabs: [], active: null, canBack: false, canForward: false, loading: false, tools: [],
    unavailable: {}, rec: null, saved: null, recWhy: null, recError: null, claude: null, setupWindow: false, setupError: null,
    driving: false, activity: null, notice: null,
  };
  // The setup window's run while it is open, and the tabs it has; the window counts as closed once the last tab goes.
  private desk: Run | null = null;
  private deskTabs = new Set<string>();
  private deskSeen = false;
  private closing = false;
  // The Claude in Chrome setup check: when it last ran, the one in flight, and a pending re-check after browser events.
  private claudeAt = 0;
  private claudeRun: Promise<void> | null = null;
  private claudeTimer: NodeJS.Timeout | null = null;
  // The recording taking frames; null once it is stopping. recDone settles when the last one is saved, for shutdown.
  private rec: Recording | null = null;
  private recDone: Promise<unknown> = Promise.resolve();
  private recChecked = false;
  // The newest recording, so a stop after it ended on its own still gets its file; claimed once a stop took it.
  private recLast: { rec: Recording; claimed: boolean } | null = null;
  // Panels that asked for the recordings library, and the startup cleanup a first listing waits for.
  private libraryViewers = new Set<WebSocket>();
  private pruned: Promise<unknown> = Promise.resolve();
  // Sockets that only hear tool activity, one per open app page, so a closed panel can still open itself.
  private watchers = new Set<WebSocket>();
  // Browser layers per session whose CLI runs; a panel pack among them keeps Chrome from idling out once it was used.
  private holds = new Map<string, BrowserTool[]>();
  // Tool calls running on this Chrome, by session and tool use id.
  private leases = new Map<string, { session: string; tool?: BrowserTool; timer: NodeJS.Timeout }>();
  // Sessions whose CLI made a call here; its pack MCPs connect on first use, so only these hold a live DevTools link.
  private used = new Set<string>();
  // The last recording ack, for pacing the JPEG feed to ffmpeg.
  private ackAt = 0;
  // Largest monitor (CSS px) any panel reported, so the hidden screen fits it; null until one does.
  private monitor: { w: number; h: number } | null = null;
  private readonly port = wantedPort();
  // Insertion order is tab order.
  private tabs = new Map<string, BrowserTab>();
  private cdp: Cdp | null = null;
  // The current start's processes; null once stopped or failed.
  private cur: Run | null = null;
  // Starts and teardowns run one after another, so a new Chrome never meets the old one's profile, port or lock.
  private queue: Promise<void> = Promise.resolve();
  // CDP session of the active tab; only that tab is attached.
  private session: string | null = null;
  private feedback: BrowserFeedbackLayer | null = null;
  private feedbackTargets = new Map<string, TargetFeedback>();
  // The select in flight, and a counter so a superseded one detaches its session.
  private picking: { id: string; p: Promise<void> } | null = null;
  private picks = 0;
  // Token of the cursor script installed on the active tab's session, and its world per frame there.
  private cursorToken = '';
  private worlds = new Map<string, number>();
  private stream: Screencast | null = null;
  private meta = { w: 0, h: 0 };
  // The newest screencast frame and the tab it came from, for a panel that opens while the page sits still.
  private lastFrame: { session: string; buf: Buffer } | null = null;
  private sendingFrame = new WeakSet<WebSocket>();
  // Bumps on every start and stop, so a step from an older run bails out.
  private run = 0;
  private restarts: number[] = [];
  private crashTabs?: CrashTab[];
  private idle: NodeJS.Timeout | null = null;
  private pushing: NodeJS.Timeout | null = null;
  private poll: NodeJS.Timeout | null = null;
  private fitTimer: NodeJS.Timeout | null = null;
  private sweepTimer: NodeJS.Timeout | null = null;
  private sweeping = false;
  // Viewport size (CSS px) the window was last fitted to.
  private fitted = '';
  // Device scale factor and hidden screen (device px) of the running Chrome. The next start takes the largest DPR among
  // open panels, else the last one seen.
  private scale = 1;
  private screen = SCREEN;
  private dpr = 1;
  // The panel extension's bridge device id for this run, once found.
  private device: { run: number; id: string } | null = null;
  private runJson = '';
  // The Chrome and display this machine has, found at boot and again on every start.
  private found: { chrome: Found | null; display: Display } | null = null;
  private supportFns = new Set<() => void>();

  // Every Chrome (group) and Xvfb not yet exited, including ones mid-teardown.
  private children = new Map<ChildProcess, boolean>();

  constructor() {
    // Never leave Chrome or Xvfb behind, even on an exit that skips shutdown().
    process.on('exit', () => {
      for (const [p, group] of this.children) if (!gone(p)) signal(p, group, 'SIGTERM');
    });
    onPerfChange((now, prev) => now !== prev && this.retune());
    onAgentsChange(() => {
      this.syncTools();
      this.review();
    });
    this.syncSupport();
    // In the queue, so a first start waits for it.
    this.queue = this.queue.then(() => this.sweepOrphans());
    // Sessions need to know before their first CLI whether Claude in Chrome can run on the panel.
    if (!this.runtime) void this.detect(AbortSignal.timeout(2 * STEP_MS)).catch(() => {});
  }

  // Compatibility state for older clients; sessions own routing and browser holds.
  get agents() {
    return config.browserAgents;
  }

  // Why the panel cannot host Claude in Chrome on this machine, or null.
  get claudeWhyNot() {
    return this.state.unavailable.claude ?? null;
  }

  // Fires when what this machine can run on the panel changed.
  onSupport(fn: () => void) {
    this.supportFns.add(fn);
    return () => void this.supportFns.delete(fn);
  }

  private async detect(signal: AbortSignal) {
    const [chrome, display] = await Promise.all([findChrome(signal), findDisplay()]);
    this.found = { chrome, display };
    this.syncSupport();
    return this.found;
  }

  // Before detection finishes, Linux assumes the panel can host Claude in Chrome, so its calls stay checked.
  private syncSupport() {
    const f = this.found;
    const detail = this.runtime ? 'Claude integration is unavailable in CEF.' : claudeLimit(f?.chrome ?? null, f?.display ?? (OS === 'linux' ? 'xvfb' : 'headless'));
    const why = detail ? tr('The assistant extension is unavailable in this browser.') : null;
    if (why === this.claudeWhyNot) return;
    if (detail) console.log(`browser: ${detail}`);
    this.set({ unavailable: why ? { claude: why } : {}, ...(why ? { claude: null } : {}) });
    if (!why && this.viewers.size) void this.checkClaude(true);
    for (const fn of this.supportFns) fn();
  }

  // Reads how far Claude in Chrome is set up in the panel profile. Files only, so it is cheap; still cached for
  // CLAUDE_TTL_MS unless forced (panel opened, Check again, a browser event that may have changed it).
  private checkClaude(force = false) {
    if (this.runtime) return Promise.resolve();
    if (this.claudeRun) return this.claudeRun;
    if (!force && Date.now() - this.claudeAt < CLAUDE_TTL_MS) return Promise.resolve();
    const p = this.readClaude().catch((e) => console.log(`browser: checking the Claude in Chrome setup failed: ${fault(e)}`)).finally(() => {
      if (this.claudeRun === p) this.claudeRun = null;
    });
    return (this.claudeRun = p);
  }

  private async readClaude() {
    const { chrome } = this.found ?? (await this.detect(AbortSignal.timeout(2 * STEP_MS)));
    this.claudeAt = Date.now();
    if (this.claudeWhyNot) return void (this.state.claude && this.set({ claude: null }));
    // A host set up with /chrome after Chrome started gets copied now, so it works without a restart.
    if (chrome) await nativeHost(chrome).catch(() => {});
    const [extension, host, device] = await Promise.all([installedExtension(), hostReady(chrome), extensionDevice()]);
    if (this.claudeWhyNot) return;
    const desktop = this.found?.display === 'xvfb' && !!deskMode();
    this.set({ claude: { extension: !!extension, host, signedIn: !!device, flatpak: chrome?.kind === 'flatpak', desktop, checked: Date.now() } });
  }

  // Installing the extension or signing in shows up as extension targets and page loads; re-read soon after them.
  private claudeSoon() {
    const c = this.state.claude;
    if (this.claudeTimer || !c || (c.extension && c.host && c.signedIn) || ![...this.viewers.values()].some((v) => v.open)) return;
    this.claudeTimer = setTimeout(() => {
      this.claudeTimer = null;
      void this.checkClaude(true);
    }, 1500);
  }

  private track(p: ChildProcess, group: boolean) {
    this.children.set(p, group);
    p.once('exit', () => this.children.delete(p));
  }

  // The DevTools port the panel packs connect to.
  get devtoolsPort() {
    return this.port;
  }

  upgrade(req: IncomingMessage, socket: Duplex, head: Buffer) {
    const q = new URL(req.url ?? '/', 'http://local').searchParams;
    const got = Buffer.from(q.get('key') ?? '');
    const adapter = q.get('adapter');
    const want = Buffer.from(adapter ? this.adapterKey : this.key);
    if (got.length !== want.length || !timingSafeEqual(got, want)) return void socket.end('HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n');
    this.wss.handleUpgrade(req, socket, head, (ws) => {
      // A frame over maxPayload errors this socket only, and ws closes it.
      ws.on('error', (e) => console.log(`browser: socket error: ${fault(e)}`));
      if (adapter === 'playwright' || adapter === 'devtools') this.route(ws, adapter, q.get('session') ?? '');
      else if (adapter) ws.close();
      else if (q.has('watch')) this.watch(ws);
      else {
        if (['127.0.0.1', '::1', '::ffff:127.0.0.1'].includes(req.socket.remoteAddress ?? '') && !req.headers.forwarded && !req.headers['x-forwarded-for']) this.local.add(ws);
        // The native socket has no browser headers. Only one reader can bind the host's viewer socket.
        if (this.local.has(ws) && !req.headers['user-agent'] && !req.headers['sec-fetch-mode'] && !this.nativeViewer) this.nativeViewer = ws;
        this.connect(ws);
      }
    });
  }

  // Viewer changes and MCP calls share one queue. The adapter holds its turn until the tool replies or disconnects.
  private serialize<T>(fn: () => Promise<T>) {
    const cdp = this.cdp;
    const next = this.dispatch.then(() => {
      if (!cdp || cdp !== this.cdp) throw new Error(STALE);
      return fn();
    });
    this.dispatch = next.then(() => {}, () => {});
    return next;
  }

  private route(ws: WebSocket, tool: 'playwright' | 'devtools', session: string) {
    const key = session + '\0' + tool;
    const done = Promise.withResolvers<void>();
    this.adapters.add(ws);
    ws.once('close', () => {
      this.adapters.delete(ws);
      done.resolve();
    });
    const live = () => [...this.leases.values()].some(l => l.session === session && l.tool === tool);
    void this.serialize(async () => {
      if (!live() || ws.readyState !== WebSocket.OPEN) return ws.close();
      const cdp = this.cdp!;
      const target = this.selected.get(key) ?? this.state.active;
      const timer = setTimeout(() => ws.terminate(), LEASE_MAX_MS);
      const touch = async (id: string) => {
        if (cdp !== this.cdp || !live() || !this.tabs.has(id)) throw new Error(STALE);
        await this.select(id);
        const tab = this.tabs.get(id);
        if (cdp !== this.cdp || !tab) throw new Error(STALE);
        tab.owner = session;
        this.selected.delete(key);
        if (this.selected.size >= 1024) this.selected.delete(this.selected.keys().next().value!);
        this.selected.set(key, id);
        this.push();
      };
      ws.on('message', async raw => {
        try {
          const { op, id, url, seq } = JSON.parse(String(raw));
          if (!live() || cdp !== this.cdp) throw new Error(STALE);
          let result: object = {};
          if (op === 'create') {
            const created = await this.createTab(cdp, url);
            await touch(created.targetId);
            result = created;
          } else if (op === 'touch') await touch(id);
          else if (op === 'close' && this.cur?.cef) result = await this.cur.cef.command('close', { id });
          else throw new Error(STALE);
          this.sendTo(ws, JSON.stringify({ seq, result }));
        } catch (error) {
          ws.close(1011, 'Browser target unavailable');
        }
      });
      this.sendTo(ws, JSON.stringify({ target, cef: !!this.cur?.cef, tabs: [...this.tabs.keys()] }));
      await done.promise;
      clearTimeout(timer);
    }).catch(() => ws.close());
  }

  // A recording running or still being saved, so shutdown waits longer for its file.
  get recording() {
    return !!(this.rec || this.state.rec);
  }

  // A running recording is saved before the server exits.
  close() {
    this.closing = true;
    return Promise.all([this.closeSetup(), this.stop(), this.recDone]);
  }

  private watch(ws: WebSocket) {
    this.watchers.add(ws);
    ws.on('close', () => this.watchers.delete(ws));
    // The header icon can flip the agents switch; nothing else is taken from a watch socket.
    ws.on('message', (raw, binary) => {
      let m: BrowserClientMessage | null = null;
      try {
        m = binary ? null : JSON.parse(String(raw));
      } catch {}
      if (m?.type === 'agents') void this.setAgents(m.on);
    });
    this.sendTo(ws, this.runMessage());
  }

  private async setAgents(on: unknown) {
    if (typeof on !== 'boolean' || on === this.agents) return;
    const error = await saveSettings({ browserAgents: on });
    if (error) console.log(`browser: ${error}`);
  }

  private runMessage() {
    const { status } = this.state;
    const on = status === 'live' || status === 'starting';
    const why: BrowserWhy | null = !on ? null : [...this.viewers.values()].some((v) => v.open) ? 'panel' : this.kept() || this.leases.size ? 'session' : this.rec ? 'recording' : 'idle';
    return JSON.stringify({ type: 'run', status, why, agents: this.agents } satisfies BrowserServerMessage);
  }

  // Tells every page's header icon whether Chrome runs and why, only when that changed.
  private announce() {
    const json = this.runMessage();
    if (json === this.runJson) return;
    this.runJson = json;
    for (const ws of this.watchers) this.sendTo(ws, json);
  }

  // The panel extension's device id once Chrome is up; null when it is not stored yet.
  async claudeDevice() {
    const run = this.run;
    if (this.state.status !== 'live' || this.claudeWhyNot) return null;
    if (this.device?.run === run) return this.device.id;
    const id = await extensionDevice();
    if (id && run === this.run) this.device = { run, id };
    return id;
  }

  // Bumps on every start and stop, so callers can tell a restarted Chrome from the one they checked.
  get runId() {
    return this.run;
  }

  // A session's CLI started, stopped or changed packs.
  hold(session: string, tools: BrowserTool[]) {
    let dropped = false;
    if (!tools.length) {
      for (const [k, l] of this.leases) if (l.session === session) dropped = this.dropLease(k) || dropped;
      this.used.delete(session);
    }
    const was = this.holds.get(session);
    if (was ? was.join() === tools.join() : !tools.length) return void (dropped && this.review());
    if (tools.length) this.holds.set(session, tools);
    else this.holds.delete(session);
    this.syncTools();
    this.review();
  }

  private syncTools() {
    const all = [...new Set([...this.holds.values()].flat())].sort();
    if (all.join() !== this.state.tools.join() || this.agents !== this.state.agents) this.set({ tools: all, agents: this.agents });
  }

  // A browser tool call keeps Chrome up until it ends, however long its permission prompt waits; its end restarts the
  // idle countdown. working() tells a pending call from an abandoned one once LEASE_MAX_MS passed.
  acquire(session: string, id: string, working: () => boolean) {
    const key = `${session}\0${id}`;
    this.dropLease(key);
    const lease = { session, timer: undefined as unknown as NodeJS.Timeout };
    const arm = () => (lease.timer = setTimeout(() => (working() ? arm() : this.release(session, id)), LEASE_MAX_MS));
    arm();
    this.leases.set(key, lease);
    this.used.add(session);
    this.syncDriving();
    this.review();
  }

  release(session: string, id: string) {
    if (this.dropLease(`${session}\0${id}`)) this.review();
  }

  // The session's turn ended or its CLI stopped, so none of its calls is still running.
  releaseAll(session: string) {
    let dropped = false;
    for (const [k, l] of this.leases) if (l.session === session) dropped = this.dropLease(k) || dropped;
    if (dropped) this.review();
  }

  private dropLease(key: string) {
    const l = this.leases.get(key);
    if (!l) return false;
    clearTimeout(l.timer);
    this.leases.delete(key);
    this.syncDriving();
    return true;
  }

  // The panel shows "Claude is using this tab" while any tool call runs on this Chrome.
  private syncDriving() {
    const on = this.leases.size > 0;
    if (on !== this.state.driving) this.set({ driving: on });
  }

  private kept() {
    for (const [s, t] of this.holds) if (this.used.has(s) && (t.includes('playwright') || t.includes('devtools'))) return true;
    return false;
  }

  // A panel pack's tool call waits here, since its MCP server connects on first use. It overrides the owner's Stop.
  async ensure(until = Date.now() + 40_000) {
    // The profile can run only once, and the owner is using it in the setup window.
    if (this.state.setupWindow) {
      console.log(`browser: ${SETUP_OPEN}`);
      throw new Error(tr('Close the setup window and try again.'));
    }
    const status = () => this.state.status;
    if (status() !== 'live') {
      if (this.state.held) this.set({ held: false });
      if (status() !== 'starting') void this.start();
      while (status() === 'starting' && Date.now() < until) await sleep(100);
      if (status() !== 'live') throw new Error(this.state.error ?? tr('The browser did not start in time.'));
    }
    this.review();
  }

  // show_url: a new tab for the user to look at. It takes no lease, so the panel never reads as driven by an agent.
  async openPage(url: string, session: string) {
    await this.ensure();
    const cdp = this.cdp;
    if (!cdp || this.state.status !== 'live') throw new Error(this.state.error ?? tr('The browser stopped before the page could open.'));
    await this.serialize(async () => {
      const { targetId } = await this.createTab(cdp, url);
      await this.select(targetId);
    });
    const json = JSON.stringify({ type: 'show', session } satisfies BrowserServerMessage);
    for (const ws of this.watchers) this.sendTo(ws, json);
  }

  // Sessions report only calls that act on this Chrome; Claude in Chrome's are checked against its selected browser first.
  activity(tool: BrowserTool, session: string, turn: number, callId?: string, text = tr('Used the browser')) {
    const lease = callId ? this.leases.get(`${session}\0${callId}`)
      : [...this.leases.values()].find(l => l.session === session && !l.tool);
    if (lease) lease.tool = tool;
    this.set({ activity: { session, text, at: Date.now() } });
    if (tool === 'claude' && this.state.active) {
      const tab = this.tabs.get(this.state.active);
      if (tab) { tab.owner = session; this.push(); }
    }
    if (!this.watchers.size || (tool === 'claude' && this.state.status !== 'live')) return;
    const json = JSON.stringify({ type: 'activity', tool, session, turn } satisfies BrowserServerMessage);
    for (const ws of this.watchers) this.sendTo(ws, json);
  }

  // Whether this machine can record, checked when a panel first connects or a recording starts; parts left by a
  // crashed run go then too.
  private recCheck() {
    if (this.recChecked) return;
    this.recChecked = true;
    this.pruned = sweepParts((p) => p === this.recLast?.rec.part).then(() => prune()).catch(() => {});
    void encoder().then((e) => this.set({ recWhy: e ? null : tr('Recording is unavailable.') }));
  }

  private async sendLibrary(to: Iterable<WebSocket>) {
    await this.pruned;
    const json = JSON.stringify({ type: 'recordings', list: await listRecordings() } satisfies BrowserServerMessage);
    for (const ws of to) this.sendTo(ws, json);
  }

  private pushLibrary() {
    if (this.libraryViewers.size) void this.sendLibrary(this.libraryViewers).catch(() => {});
  }

  // The panel's record button and browser_record both start here, on the active tab of a live Chrome.
  async recordStart(title: string | null) {
    const busy = () => (this.rec ? tr('A recording is already running.') : this.state.rec ? tr('The last recording is still being saved.') : null);
    if (busy()) throw new Error(busy()!);
    // A Chrome that just went live may still be attaching its first tab.
    for (let i = 0; i < 50 && this.state.status === 'live' && !this.session; i++) await sleep(100);
    if (this.state.status !== 'live' || !this.session) throw new Error(tr('The browser is not running'));
    this.recCheck();
    const enc = await encoder();
    if (!enc) {
      console.log(`browser: ${NO_FFMPEG}`);
      this.set({ recWhy: tr('Recording is unavailable.') });
      throw new Error(tr('Recording is unavailable.'));
    }
    if (busy()) throw new Error(busy()!);
    if (this.state.status !== 'live') throw new Error(tr('The browser is not running'));
    let done = () => {};
    this.recDone = new Promise<void>((ok) => (done = ok));
    const rec: Recording = new Recording(enc, title?.trim().slice(0, 80) || null, {
      spawned: (p) => this.track(p, false),
      // Frames stop going to it at once; the window and the screencast go back to following the panel.
      stopping: () => {
        if (this.rec !== rec) return;
        this.rec = null;
        this.set({ rec: { since: rec.since, title: rec.title, saving: true } });
        void this.syncStream();
        this.fit();
        this.review();
      },
      ended: (r) => {
        done();
        if (r instanceof Error) {
          console.log(`browser: recording failed: ${fault(r)}`);
          this.set({ rec: null, recError: tr('Could not save the recording.') });
        } else this.set({ rec: null, saved: videoOf(r), recError: null, recWhy: null });
        this.pushLibrary();
      },
    });
    this.rec = rec;
    this.recLast = { rec, claimed: false };
    this.set({ rec: { since: rec.since, title: rec.title }, recError: null, recWhy: null });
    void this.syncStream();
    this.review();
  }

  // Stops the running recording; one that already ended on its own (a cap, Chrome stopped) is returned once.
  recordStop(): Promise<Saved> {
    const last = this.recLast;
    if (!last || last.claimed) return Promise.reject(new Error(tr('No recording is running.')));
    last.claimed = true;
    return last.rec.stop('stopped');
  }

  private connect(ws: WebSocket) {
    this.viewers.set(ws, { open: false, visible: false, w: 0, h: 0, dpr: 1 });
    this.recCheck();
    void this.checkClaude(true);
    this.sendTo(ws, JSON.stringify(this.stateMessage(this.local.has(ws))));
    if (this.meta.w) this.sendTo(ws, JSON.stringify({ type: 'meta', ...this.meta } satisfies BrowserServerMessage));
    ws.on('message', (raw, binary) => {
      if (binary) return;
      let msg: BrowserClientMessage;
      try {
        msg = JSON.parse(String(raw));
      } catch {
        return;
      }
      const run = () => this.handle(ws, msg);
      const task = typeof msg?.type === 'string' && msg.type.startsWith('tab-') ? this.serialize(run) : run();
      task.catch((e) => console.log(`browser: ${msg?.type} failed: ${fault(e)}`));
    });
    ws.on('close', () => {
      this.viewers.delete(ws);
      const redraw = this.feedbackTargets.get(this.state.active ?? '')?.marks?.viewer === ws;
      for (const target of this.markTargets()) if (target.marks?.viewer === ws) target.marks = undefined;
      if (redraw) this.redrawMarks();
      if (ws === this.nativeViewer) this.nativeViewer = undefined;
      this.libraryViewers.delete(ws);
      this.review();
    });
  }

  private async handle(ws: WebSocket, m: BrowserClientMessage) {
    const cdp = this.cdp;
    const s = this.session;
    if (m?.type === 'feedback') {
      if (m.action === 'marks') {
        if (!Array.isArray(m.ids) || !m.ids.every((id) => typeof id === 'string')) return;
        const ids = m.ids.slice(0, 40);
        const color = text(m.color, 256) ?? undefined;
        for (const target of this.markTargets()) {
          const pins = ids.flatMap((id, i) => target.anchors.has(id) ? [{ id, number: i + 1 }] : []);
          if (pins.length) target.marks = { viewer: ws, pins, color };
          else if (target.marks?.viewer === ws) target.marks = undefined;
        }
        this.redrawMarks();
        return;
      }
      const asked = m.action === 'pick' || m.action === 'screenshot' || m.action === 'area';
      const feedback = this.feedback;
      if (!feedback) return void (asked && this.sendTo(ws, JSON.stringify({ type: 'feedback', error: tr('The browser is not running') })));
      try {
        const item = await feedback.request(m.action === 'hover' || m.action === 'pick'
          ? { ...m, color: text(m.color, 256) ?? undefined } : m);
        if (item) this.sendTo(ws, JSON.stringify({ type: 'feedback', item } satisfies BrowserServerMessage));
      } catch (e) {
        if (m.action !== 'hover') console.log(`browser: feedback ${m.action}: ${fault(e)}`);
        if (asked) this.sendTo(ws, JSON.stringify({ type: 'feedback', error: tr('Could not capture the page.') } satisfies BrowserServerMessage));
      }
      return;
    }
    switch (m?.type) {
      case 'view': {
        const v = { open: m.open === true, visible: m.visible === true, w: num(m.w, 0, 8192), h: num(m.h, 0, 8192), dpr: num(m.dpr ?? 1, 0.5, 4) };
        const was = this.viewers.get(ws);
        this.viewers.delete(ws);
        this.viewers.set(ws, v);
        // A recording pins the screencast's size, so a panel shown mid-recording gets no first frame from a restart.
        const f = this.lastFrame;
        if (v.open && v.visible && !(was?.open && was.visible) && f?.session === this.session && this.state.status === 'live' && ws.readyState === WebSocket.OPEN) {
          if (this.meta.w) this.sendTo(ws, JSON.stringify({ type: 'meta', ...this.meta } satisfies BrowserServerMessage));
          this.sendFrame(ws);
        }
        if (v.open) this.dpr = v.dpr;
        const sw = num(m.sw, 0, 16384);
        const sh = num(m.sh, 0, 16384);
        if (sw && sh) this.monitor = { w: Math.max(sw, this.monitor?.w ?? 0), h: Math.max(sh, this.monitor?.h ?? 0) };
        return this.review();
      }
      case 'start':
        this.set({ held: false });
        if (this.state.status === 'stopped' || this.state.status === 'error') return this.start();
        return;
      case 'stop':
        this.set({ held: true });
        return this.stop();
      case 'agents':
        return this.setAgents(m.on);
      case 'claude-check':
        return this.checkClaude(true);
      case 'setup-window':
        return m.open === true ? this.openSetup() : void this.closeSetup();
      case 'record':
        if (m.on === true) return void this.recordStart(null).catch((e) => {
          console.log(`browser: could not start recording: ${fault(e)}`);
          this.set({ recError: tr('Could not start recording.') });
        });
        return void this.recordStop().catch(() => {});
      case 'record-delete': {
        const path = text(m.path, 4096);
        if (!path || !(await deleteRecording(path))) return;
        if (this.state.saved?.path === path) this.set({ saved: null });
        return this.pushLibrary();
      }
      case 'record-list':
        this.libraryViewers.add(ws);
        return this.sendLibrary([ws]);
      case 'record-clear': {
        // Between its rename and `ended`, the recording being saved is already a finished-looking file.
        const busy = this.state.rec && this.recLast ? this.recLast.rec.part.replace(/\.part$/, '') : '';
        await clearRecordings(busy);
        if (this.state.saved && this.state.saved.path !== busy) this.set({ saved: null });
        return this.pushLibrary();
      }
    }
    if (!cdp || this.state.status !== 'live') return;
    switch (m.type) {
      case 'navigate': {
        const url = text(m.url, 8000);
        if (url && s) {
          if (this.state.error) this.set({ error: null });
          try {
            const { errorText } = await cdp.send('Page.navigate', { url }, s);
            if (errorText && errorText !== 'net::ERR_ABORTED') throw new Error(errorText);
          } catch (e) {
            console.log(`browser: could not open page: ${fault(e)}`);
            if (cdp === this.cdp && s === this.session) this.set({ error: tr('Could not open the page.') });
          }
        }
        return;
      }
      case 'back':
      case 'forward': {
        if (!s) return;
        const h = await cdp.send('Page.getNavigationHistory', {}, s);
        const entry = h.entries[h.currentIndex + (m.type === 'back' ? -1 : 1)];
        if (entry) await cdp.send('Page.navigateToHistoryEntry', { entryId: entry.id }, s);
        return;
      }
      case 'reload':
        if (s) await cdp.send('Page.reload', {}, s);
        return;
      case 'tab-new':
      case 'tab-open': {
        const url = m.type === 'tab-open' ? text(m.url, 8000) : 'about:blank';
        if (!url) return;
        const { targetId } = await this.createTab(cdp, url);
        return this.select(targetId);
      }
      case 'tab-select':
        if (typeof m.id === 'string' && this.tabs.has(m.id)) return this.select(m.id);
        return;
      case 'tab-close': {
        if (typeof m.id !== 'string' || !this.tabs.has(m.id)) return;
        // Chrome quits with its last tab.
        if (this.tabs.size === 1) await this.createTab(cdp, 'about:blank');
        if (this.cur?.cef) await this.cur.cef.command('close', { id: m.id });
        else await cdp.send('Target.closeTarget', { targetId: m.id });
        return;
      }
      case 'mouse': {
        const type = MOUSE[m.kind];
        if (!type || !s) return;
        const wheel = m.kind === 'wheel';
        await cdp.send('Input.dispatchMouseEvent', {
          type, x: num(m.x, 0, 1e5), y: num(m.y, 0, 1e5), modifiers: num(m.mods, 0, 15) | 0, twist: OWNER_TWIST,
          button: BUTTONS.includes(m.button) ? m.button : 'none', buttons: num(m.buttons, 0, 31) | 0, clickCount: num(m.clicks, 0, 3) | 0,
          ...(wheel ? { deltaX: num(m.dx, -1e4, 1e4), deltaY: num(m.dy, -1e4, 1e4) } : {}),
        }, s);
        return;
      }
      case 'key': {
        const key = text(m.key, 40);
        const chars = text(m.text, 8) ?? '';
        if (key === null || !s) return;
        const type = m.kind === 'up' ? 'keyUp' : chars ? 'keyDown' : 'rawKeyDown';
        const code = num(m.keyCode, 0, 255) | 0;
        await cdp.send('Input.dispatchKeyEvent', {
          type, key, code: text(m.code, 40) ?? '', windowsVirtualKeyCode: code, nativeVirtualKeyCode: code, modifiers: num(m.mods, 0, 15) | 0,
          location: num(m.location, 0, 3) | 0, autoRepeat: m.repeat === true, ...(type === 'keyDown' ? { text: chars, unmodifiedText: chars } : {}),
        }, s);
        return;
      }
      case 'text': {
        const t = text(m.text, BROWSER_TEXT_MAX);
        if (t && s) await cdp.send('Input.insertText', { text: t }, s);
        return;
      }
    }
  }

  // Chrome runs while any panel is open, a session used a panel pack it still has, a tool call or a recording runs; the
  // screencast runs while a panel is visible or a recording takes frames.
  private review() {
    const open = [...this.viewers.values()].some((v) => v.open);
    if (!open && this.state.held) this.set({ held: false });
    if (open || this.kept() || this.leases.size || this.rec) {
      if (this.idle) clearTimeout(this.idle);
      this.idle = null;
      if (open && this.state.status === 'stopped' && !this.state.held && !this.state.setupWindow) void this.start();
    } else if (this.state.status !== 'stopped' && !this.idle) {
      this.idle = setTimeout(() => {
        this.idle = null;
        void this.stop();
      }, tuning().browserIdleMs);
    }
    void this.syncStream();
    this.fit();
    this.announce();
  }

  // A profile switch re-arms the idle countdown and the title poll, and restarts the screencast at the new quality.
  private retune() {
    if (this.idle) clearTimeout(this.idle);
    if (this.poll) clearInterval(this.poll);
    this.idle = this.poll = null;
    this.review();
  }

  // Coalesce layout changes before resizing the viewport.
  private fit() {
    if (this.fitTimer) clearTimeout(this.fitTimer);
    this.fitTimer = setTimeout(() => {
      this.fitTimer = null;
      this.resize().catch((e) => console.log(`browser: resize failed: ${fault(e)}`));
    }, 120);
  }

  private async resize() {
    const cdp = this.cdp;
    const s = this.session;
    const id = this.state.active;
    const shown = [...this.viewers.values()].filter((v) => v.open && v.visible && v.w && v.h);
    if (!cdp || !s || !id || !shown.length || this.state.status !== 'live') return;
    const cef = this.cur?.cef;
    if (cef) {
      const view = shown.at(-1)!;
      const scale = view.dpr;
      const w = Math.min(Math.floor(SCREEN_MAX.w / scale), Math.max(1, Math.round(view.w / scale)));
      const h = Math.min(Math.floor(SCREEN_MAX.h / scale), Math.max(1, Math.round(view.h / scale)));
      const key = `${w}x${h}:${scale}`;
      let sizeMatches = key === this.fitted;
      // A surface reader can also resize CEF over its input socket. The latest visible view remains authoritative.
      if (sizeMatches && cef.viewing) {
        const { result } = await cdp.send('Runtime.evaluate', { expression: '[innerWidth, innerHeight, devicePixelRatio]', returnByValue: true }, s);
        const [width, height, dpr] = result.value ?? [];
        sizeMatches = width === w && height === h && Math.abs(dpr - scale) < 0.01;
      }
      if (this.cdp !== cdp || this.session !== s) return;
      if (!sizeMatches) {
        await cef.command('resize', { w, h, scale });
        if (this.cdp !== cdp || this.session !== s) return;
        this.fitted = key;
      }
      // Native-only views have no screencast metadata to position the agent cursor.
      if (this.nativeViewer && this.cur?.surface) {
        this.sendTo(this.nativeViewer, JSON.stringify({ type: 'meta', w, h } satisfies BrowserServerMessage));
      }
      return;
    }
    if (this.rec) return;
    const big = shown.reduce((a, b) => (b.w * b.h > a.w * a.h ? b : a));
    // Window bounds are in CSS px, the hidden screen in device px.
    const w = Math.min(Math.floor(this.screen.w / this.scale) - 240, Math.max(MIN_WIN.w, Math.round(big.w / big.dpr)));
    const h = Math.min(Math.floor(this.screen.h / this.scale) - 240, Math.max(MIN_WIN.h, Math.round(big.h / big.dpr)));
    if (`${w}x${h}` === this.fitted) return;
    const { windowId, bounds } = await cdp.send('Browser.getWindowForTarget', { targetId: id });
    // The tab strip and toolbar sit around the viewport, so the window is the target plus what they take now. innerWidth
    // counts the scrollbar, which frames show too; the layout viewport leaves it out and made frames 15 px too wide.
    const inner = await cdp.send('Runtime.evaluate', { expression: '[innerWidth, innerHeight]', returnByValue: true }, s).catch(() => null);
    let [vw, vh] = Array.isArray(inner?.result?.value) ? inner.result.value : [];
    if (typeof vw !== 'number' || typeof vh !== 'number' || !vw || !vh) {
      const { cssLayoutViewport: vp } = await cdp.send('Page.getLayoutMetrics', {}, s);
      [vw, vh] = [vp.clientWidth, vp.clientHeight];
    }
    const width = w + bounds.width - vw;
    const height = h + bounds.height - vh;
    await cdp.send('Browser.setWindowBounds', { windowId, bounds: { left: 0, top: 0, width, height, windowState: 'normal' } });
    this.fitted = `${w}x${h}`;
  }

  private async createTab(cdp: Cdp, url: string): Promise<{ targetId: string }> {
    const { targetId } = this.cur?.cef ? await this.cur.cef.command('create', { url })
      : await cdp.send<{ targetId: string }>('Target.createTarget', { url });
    // CEF replies on stdout. Target discovery arrives independently over CDP.
    for (let i = 0; targetId && !this.tabs.has(targetId) && this.cdp === cdp && i < 100; i++) await sleep(10);
    if (!targetId || !this.tabs.has(targetId)) throw new Error(tr('This tab is no longer available.'));
    return { targetId };
  }

  private start(backup = false) {
    if (this.cur || this.state.setupWindow || this.closing) return this.queue;
    const r: Run = { run: ++this.run, abort: new AbortController(), lock: null, xvfb: null, chrome: null, cdp: null, reopen: this.crashTabs };
    this.crashTabs = undefined;
    this.runtime = backup || config.browserEngine === 'chrome' ? null : cefRuntime(CACHE_DIR);
    this.syncSupport();
    this.cur = r;
    this.set({ status: 'starting', error: null, notice: null, port: null });
    return (this.queue = this.queue.then(() => this.boot(r, backup)));
  }

  // Never throws: a failure becomes the error state, and a start overtaken by a stop leaves its teardown to that stop.
  // Every step is bounded and gives up when the run goes stale, so the queue (and Stop behind it) always moves on.
  private async boot(r: Run, backup: boolean) {
    const stale = () => r.run !== this.run;
    const signal = r.abort.signal;
    try {
      if (stale()) return;
      await mkdir(PROFILE, { recursive: true });
      await this.claim(r);
      if (stale()) return;
      if (!(await this.portReady())) {
        throw new Error(`Port ${this.port} is taken by another program, so the panel's Chrome cannot open DevTools there. Close that program, or set browser.port in the config (or CW_BROWSER_PORT) and restart the app.`);
      }
      // Common steps (1, 1.25, 1.5, 2...) so a fractional DPR maps to what Chrome renders well.
      this.scale = Math.min(3, Math.max(1, Math.round(Math.max(this.dpr, ...[...this.viewers.values()].filter((v) => v.open).map((v) => v.dpr)) * 4) / 4));
      // Xvfb's framebuffer is resident memory, so it fits the panel's monitor once one reported it (~25 MB less at 1080p).
      const css = this.monitor ? { w: this.monitor.w + SCREEN_PAD, h: this.monitor.h + SCREEN_PAD } : SCREEN;
      this.screen = { w: Math.min(SCREEN_MAX.w, Math.round(css.w * this.scale)), h: Math.min(SCREEN_MAX.h, Math.round(css.h * this.scale)) };
      let chrome: ChildProcess;
      if (this.runtime) {
        // Mark the attempt before profile setup, which can fail before a process exists.
        r.cef = null;
        const host = r.cef = await CefHost.launch(this.runtime, CACHE_DIR, this.port);
        host.onViewer = () => {
          if (stale()) return;
          this.fitted = '';
          void this.syncStream();
          this.fit();
        };
        chrome = r.chrome = host.child;
        this.track(chrome, true);
        let log = '';
        chrome.stderr!.on('data', d => (log = (log + d).slice(-4000)));
        chrome.once('error', e => !stale() && this.fail(`CEF failed to start: ${e.message}`, true));
        chrome.once('close', (code, sig) => {
          if (stale()) return;
          console.log(`browser: CEF stopped (${sig ?? `exit code ${code}`})`, log.trim());
          this.fail('The CEF browser stopped.', true);
        });
        const { memfd } = await host.ready;
        if (stale()) return;
        if (memfd) r.surface = { memfd, socket: `/proc/${chrome.pid}/cwd/events` };
        this.set({ engine: 'CEF 158' });
      } else {
        if (backup || config.browserEngine === 'cef') {
          console.log('browser: CEF is unavailable. Using Chrome instead.');
          if (!r.reopen) this.set({ notice: { text: tr('Preferred browser unavailable. Using the backup.'), at: Date.now() } });
        }
        const { chrome: found, display } = await this.detect(signal);
        if (stale()) return;
        if (!found) throw new Error(OS ? (snapSkipped ? `${NO_BROWSER} A snap browser was found but snap builds are not supported (they cannot read the panel's profile), so use a non-snap build.` : NO_BROWSER) : UNSUPPORTED);
        const engine = launch(found, this.port, this.scale, display);
        this.set({ engine: display === 'headless' ? `${engine.label} (headless)` : engine.label });
        if (!this.claudeWhyNot) await nativeHost(found).catch((e) => console.log(`browser: native host setup failed: ${fault(e)}`));
        let env = baseEnv();
        let xvfb: ChildProcess | null = null;
        if (display === 'xvfb') {
          await writeXauth();
          if (stale()) return;
          xvfb = r.xvfb = spawnDisplay(this.screen);
          this.track(xvfb, false);
          env = await displayEnv(xvfb, signal);
          if (stale()) return;
          if (gone(xvfb)) throw new Error('The hidden display closed.');
          xvfb.once('exit', () => !stale() && this.fail('The hidden display closed.', true));
        }
        if (stale()) return;
        let err = '';
        chrome = spawn(engine.cmd, engine.args, { env, detached: true, stdio: ['ignore', 'ignore', 'pipe'] });
        r.chrome = chrome;
        this.track(chrome, true);
        chrome.stderr!.on('data', (d: Buffer) => (err = (err + d).slice(-4000)));
        chrome.once('error', (e) => !stale() && this.fail(`Chrome failed to start: ${e.message}`));
        chrome.once('exit', (code, sig) => !stale() && this.fail(`Chrome closed unexpectedly (${sig ?? `exit code ${code}`}). ${tail(err)}`.trim(), true));
      }
      const tmp = await writeAside(OWNER, { server: process.pid, run: r.run, xvfb: r.xvfb?.pid, chrome: chrome.pid });
      await rename(tmp, OWNER);
      const path = await this.waitPort(r, chrome);
      const ws = await Cdp.open(`ws://127.0.0.1:${this.port}${path}`, signal);
      const cdp: Cdp = new Cdp(ws, (m, p, s) => this.cdp === cdp && this.onEvent(m, p, s), () => !stale() && this.fail('Lost the DevTools connection.', true));
      r.cdp = cdp;
      if (stale()) return;
      this.cdp = cdp;
      await timed(cdp.send('Target.setDiscoverTargets', { discover: true }), STEP_MS, 'target discovery', signal);
      const { targetInfos } = await timed(cdp.send('Target.getTargets'), STEP_MS, 'the tab list', signal);
      if (stale()) return;
      for (const t of targetInfos) if (t.type === 'page' && !t.subtype) this.tabs.set(t.targetId, { id: t.targetId, title: t.title, url: t.url });
      let first: string | undefined;
      let notice = this.state.notice;
      if (r.reopen?.length) {
        const initial = [...this.tabs.keys()];
        const navigations: Promise<boolean>[] = [];
        for (const tab of r.reopen) {
          const { targetId } = await timed(this.createTab(cdp, 'about:blank'), STEP_MS, 'reopening a tab', signal);
          if (tab.active || !first) first = targetId;
          navigations.push(this.reopenUrl(cdp, targetId, tab.url, signal).then(restored => {
            if (!signal.aborted && restored && tab.feedback) this.feedbackTargets.set(targetId, tab.feedback);
            return restored;
          }));
        }
        const restored = await Promise.all(navigations);
        signal.throwIfAborted();
        for (const id of initial) {
          if (r.cef) await timed(r.cef.command('close', { id }), STEP_MS, 'closing a startup tab', signal);
          else await timed(cdp.send('Target.closeTarget', { targetId: id }), STEP_MS, 'closing a startup tab', signal);
        }
        const text = restored.every(Boolean) && r.reopen.some((tab) => tab.url !== 'about:blank')
          ? tr('The browser restarted and reopened your tabs.') : tr('The browser restarted.');
        notice = { text, at: Date.now() };
      } else if (r.reopen) {
        notice = { text: tr('The browser restarted.'), at: Date.now() };
      }
      first ??= [...this.tabs.keys()].at(-1);
      first ??= (await timed(this.createTab(cdp, 'about:blank'), STEP_MS, 'a new tab', signal)).targetId;
      if (stale()) return;
      this.fitted = '';
      await timed(this.select(first), STEP_MS, 'the first tab', signal);
      if (stale()) return;
      r.reopen = undefined;
      this.set({ status: 'live', port: this.port, notice });
      void this.checkClaude(true);
      void this.syncStream();
      this.fit();
    } catch (e) {
      if (!stale()) this.fail(fault(e));
    }
  }

  // Target creation can report a blank page before navigation commits, even when the engine accepted a URL.
  private async reopenUrl(cdp: Cdp, id: string, url: string, signal: AbortSignal) {
    if (url === 'about:blank') return true;
    let sessionId: string | undefined;
    const ready = AbortSignal.any([signal, AbortSignal.timeout(STEP_MS)]);
    try {
      ({ sessionId } = await timed(cdp.send('Target.attachToTarget', { targetId: id, flatten: true }), STEP_MS, 'a restored tab', ready));
      const { loaderId, errorText } = await timed(cdp.send('Page.navigate', { url }, sessionId), STEP_MS, 'the restored URL', ready);
      if (errorText) throw new Error(errorText);
      for (;;) {
        ready.throwIfAborted();
        const { frameTree: { frame } } = await timed(cdp.send('Page.getFrameTree', {}, sessionId), STEP_MS, 'the committed URL', ready);
        const committed = frame.url + (frame.urlFragment ?? '');
        if (loaderId ? frame.loaderId === loaderId : committed === url) {
          if (frame.unreachableUrl || committed === 'about:blank') throw new Error('The restored URL did not load');
          const tab = this.tabs.get(id);
          if (tab) tab.url = committed;
          return !!tab;
        }
        await sleep(50);
      }
    } catch (e) {
      if (!signal.aborted) console.log(`browser: could not restore tab: ${fault(e)}`);
      return false;
    } finally {
      if (sessionId) void cdp.send('Target.detachFromTarget', { sessionId }).catch(() => {});
    }
  }

  // A Chrome killed by claim() may free the port a moment later.
  private async portReady() {
    for (let i = 0; i < 8; i++) {
      if (await portFree(this.port)) return true;
      await sleep(250);
    }
    return false;
  }

  // One server per profile: the lock keeps it, and a dead owner's leftovers are cleared once the lock is ours.
  private async claim(r: Run) {
    r.lock = await this.lock();
    await this.clearLeftovers();
    await rename(await writeAside(OWNER, { server: process.pid, run: r.run }), OWNER);
  }

  // Only call with the lock held: no live server owns the profile then, so whatever still holds it is a dead one's.
  private async clearLeftovers() {
    const prev = await readOwner();
    // Only an Xvfb on this profile's cookie file, in case its pid was reused.
    if (prev?.xvfb && prev.server !== process.pid) {
      const args = await cmdline(prev.xvfb);
      if (args[0]?.endsWith('Xvfb') && args.includes(XAUTH)) signal({ pid: prev.xvfb } as ChildProcess, false, 'SIGTERM');
    }
    const stale = await profileProcs();
    for (const pid of stale) signal({ pid } as ChildProcess, false, 'SIGTERM');
    if (stale.length) await sleep(1500);
    for (const pid of await profileProcs()) signal({ pid } as ChildProcess, false, 'SIGKILL');
    // No process holds the profile now; a lock left by a killed Chrome would make the next one hang on a hidden dialog.
    await Promise.all(['SingletonLock', 'SingletonSocket', 'SingletonCookie', 'DevToolsActivePort'].map((f) => rm(join(PROFILE, f), { force: true })));
    return prev;
  }

  // A crashed server leaves its Chrome and Xvfb running until the next start; this clears them at boot instead.
  private async sweepOrphans() {
    if (!OS || !(await access(PROFILE).then(() => true, () => false))) return;
    const lock = await takeLock().catch(() => null);
    if (!lock) return;
    try {
      const prev = await this.clearLeftovers();
      if (prev?.server && prev.server !== process.pid) await rm(OWNER, { force: true });
    } catch (e) {
      console.log(`browser: clearing leftovers failed: ${fault(e)}`);
    } finally {
      await new Promise<void>((ok) => lock.close(() => ok()));
    }
  }

  // Listening on the lock fails while another process holds it, so two servers never both own the profile.
  private async lock() {
    if (!OS) throw new Error(UNSUPPORTED);
    const s = await takeLock();
    if (s) return s.unref();
    const o = await readOwner();
    const by = o?.server && o.server !== process.pid && alive(o.server) ? ` (pid ${o.server})` : '';
    throw new Error(`Another tarcsweb server${by} is using this browser.`);
  }

  // owner.json goes only when this run wrote it; the lock goes with the socket.
  private async unlock(r: Run) {
    const s = r.lock;
    r.lock = null;
    const o = await readOwner();
    if (o?.server === process.pid && o.run === r.run) await rm(OWNER, { force: true });
    await new Promise<void>((ok) => s?.close(() => ok()) ?? ok());
  }

  // Chrome writes DevToolsActivePort only for port 0, so the fixed port is asked for its browser endpoint.
  private async waitPort(r: Run, chrome: ChildProcess, stale = () => r.run !== this.run) {
    const until = Date.now() + 30_000;
    while (Date.now() < until) {
      if (stale() || gone(chrome)) throw new Error('Chrome stopped before it was ready.');
      try {
        const v = await (await fetch(`http://127.0.0.1:${this.port}/json/version`, { signal: AbortSignal.any([r.abort.signal, AbortSignal.timeout(1000)]) })).json();
        const path = typeof v?.webSocketDebuggerUrl === 'string' ? new URL(v.webSocketDebuggerUrl).pathname : '';
        if (path) return path;
      } catch {}
      await sleep(150);
    }
    throw new Error(`Chrome did not open its DevTools port (${this.port}) within 30 s.`);
  }

  // Resolves once this run's Chrome and Xvfb are gone; a start that comes meanwhile waits behind that teardown.
  private stop() {
    ++this.run;
    if (this.idle) clearTimeout(this.idle);
    this.idle = null;
    this.crashTabs = undefined;
    const r = this.cur;
    r?.abort.abort();
    this.reset();
    this.set({ status: 'stopped', error: null, notice: null, port: null });
    void this.rec?.stop('chrome').catch(() => {});
    return (this.queue = this.queue.then(() => this.teardown(r, true)));
  }

  private fail(error: string, crashed = false) {
    const live = this.state.status === 'live';
    const r = this.cur;
    const backup = !live && r?.cef !== undefined && !this.closing;
    this.crashTabs = r?.reopen ?? (crashed && live ? [...this.tabs.values()].map(tab => ({
      url: tab.url || 'about:blank', active: tab.id === this.state.active, feedback: this.feedbackTargets.get(tab.id),
    })) : r?.cef ? [] : undefined);
    ++this.run;
    r?.abort.abort();
    this.reset();
    void this.rec?.stop('chrome').catch(() => {});
    console.log(`browser: ${error}`);
    this.queue = this.queue.then(() => this.teardown(r, false));
    if (backup) {
      this.crashTabs = r.reopen;
      void this.start(true);
      return;
    }
    this.restarts = this.restarts.filter(at => Date.now() - at < 60_000);
    if (!this.crashTabs || this.closing || this.restarts.length >= 2) {
      this.set({ status: 'error', error: crashed || this.crashTabs ? tr('The browser stopped.') : tr('Could not start the browser.'), notice: null, port: null });
      return;
    }
    this.set({ status: 'starting', error: null, notice: null, port: null });
    const failedRun = this.run;
    setTimeout(() => {
      if (this.run !== failedRun || this.closing) return;
      if (this.state.held || (![...this.viewers.values()].some(v => v.open) && !this.kept() && !this.leases.size)) return void this.stop();
      this.restarts.push(Date.now());
      void this.start();
    }, 1000 * (this.restarts.length + 1)).unref();
  }

  private reset() {
    this.cur = null;
    this.cdp = null;
    this.session = null;
    this.feedback = null;
    this.feedbackTargets.clear();
    this.worlds.clear();
    this.picking = null;
    this.clearStream();
    if (this.poll) clearInterval(this.poll);
    this.poll = null;
    for (const ws of this.adapters) ws.terminate();
    this.selected.clear();
    this.tabs.clear();
    this.state = { ...this.state, active: null, activity: null, canBack: false, canForward: false, loading: false };
  }

  // Browser.close lets Chrome save cookies; signals follow if it hangs, Xvfb goes last so Chrome never loses its display
  // mid-save, and the lock goes once both are gone.
  private async teardown(r: Run | null, graceful: boolean) {
    if (!r) return;
    try {
      const { cdp, chrome, xvfb } = r;
      if (r.cef && chrome && !gone(chrome)) {
        await r.cef.command('quit').then(reply => {
          if (!reply.shutdown) console.log('browser: missing CEF shutdown acknowledgement');
        }, e => console.log('browser: CEF shutdown', fault(e)));
      } else if (cdp && graceful && chrome && !gone(chrome)) await Promise.race([cdp.send('Browser.close').catch(() => {}), sleep(1500)]);
      cdp?.close();
      if (chrome) await end(chrome, true, graceful ? 3000 : 500);
      if (xvfb) await end(xvfb, false, 0);
    } catch (e) {
      console.log(`browser: teardown failed: ${fault(e)}`);
    } finally {
      if (r.cef) await r.cef.cleanup().catch(e => console.log('browser: CEF cleanup', fault(e)));
      if (r.lock) await this.unlock(r).catch((e) => console.log(`browser: unlock failed: ${fault(e)}`));
    }
  }

  // Opens the panel's profile as a normal window on the owner's desktop, for what the panel cannot show: the Web Store's
  // Add dialog and the extension's sign-in. The panel's own Chrome stops first, since a profile runs only once.
  private async openSetup() {
    if (this.runtime) return;
    if (this.state.setupWindow || this.closing) return;
    const f = this.found ?? (await this.detect(AbortSignal.timeout(2 * STEP_MS)).catch(() => null));
    if (this.state.setupWindow || this.closing) return;
    const why = !f?.chrome || f.display !== 'xvfb' || this.claudeWhyNot || !deskMode() ? tr('The setup window is unavailable on this machine.')
      : this.leases.size ? tr('An agent is using the browser. Try again in a moment.')
      : this.rec || this.state.rec ? tr('Stop the recording first.') : null;
    if (why) return this.set({ setupError: why });
    this.set({ setupWindow: true, setupError: null, held: false });
    void this.stop();
    const r: Run = { run: this.run, abort: new AbortController(), lock: null, xvfb: null, chrome: null, cdp: null };
    this.desk = r;
    this.deskTabs.clear();
    this.deskSeen = false;
    this.queue = this.queue.then(() => this.deskBoot(r));
  }

  // Runs in the queue behind the panel Chrome's teardown. Same engine, profile, mute flags and DevTools port as the panel.
  private async deskBoot(r: Run) {
    const stale = () => this.desk !== r;
    const signal = r.abort.signal;
    try {
      if (stale()) return;
      await mkdir(PROFILE, { recursive: true });
      await this.claim(r);
      if (stale()) return;
      if (!(await this.portReady())) throw new Error(`Setup window CDP port ${this.port} is occupied.`);
      const { chrome: found } = await this.detect(signal);
      const desk = deskMode();
      if (stale()) return;
      if (!found || !desk) throw new Error('No Chrome or desktop display was found for the setup window.');
      await nativeHost(found).catch((e) => console.log(`browser: native host setup failed: ${fault(e)}`));
      const url = await setupUrl();
      if (stale()) return;
      const engine = launch(found, this.port, 1, desk);
      let err = '';
      const chrome = spawn(engine.cmd, [...engine.args, url], { env: baseEnv(desk), detached: true, stdio: ['ignore', 'ignore', 'pipe'] });
      r.chrome = chrome;
      this.track(chrome, true);
      chrome.stderr!.on('data', (d: Buffer) => (err = (err + d).slice(-4000)));
      chrome.once('error', (e) => this.deskGone(r, e.message));
      // The owner closing the window ends Chrome; an exit before any tab showed up is a failed start.
      chrome.once('exit', (code, sig) => this.deskGone(r, this.deskSeen || code === 0 ? null : `Setup window closed (${sig ?? `exit code ${code}`}). ${tail(err)}`));
      await rename(await writeAside(OWNER, { server: process.pid, run: r.run, chrome: chrome.pid }), OWNER);
      const path = await this.waitPort(r, chrome, stale);
      const ws = await Cdp.open(`ws://127.0.0.1:${this.port}${path}`, signal);
      // Without DevTools the window's close cannot be seen, so a lost link ends the setup.
      r.cdp = new Cdp(ws, (m, p) => !stale() && this.deskEvent(m, p), () => void (!stale() && this.deskGone(r, null)));
      if (stale()) return;
      await timed(r.cdp.send('Target.setDiscoverTargets', { discover: true }), STEP_MS, 'target discovery', signal);
    } catch (e) {
      if (!stale()) this.deskGone(r, fault(e));
    }
  }

  // Tracks the window's tabs, and re-reads the setup as the owner installs the extension or signs in.
  private deskEvent(method: string, p: any) {
    const t = p?.targetInfo;
    if (method === 'Target.targetCreated' || method === 'Target.targetInfoChanged') {
      this.claudeSoon();
      if (t?.type !== 'page' || t.subtype) return;
      this.deskTabs.add(t.targetId);
      this.deskSeen = true;
    } else if (method === 'Target.targetDestroyed' && this.deskTabs.delete(p.targetId) && !this.deskTabs.size) {
      // The last tab went with its window; Chrome may stay up in the background for an extension.
      void this.closeSetup();
    }
  }

  // The teardown's Browser.close lets Chrome save a new login before any signal.
  private closeSetup() {
    return this.desk ? this.deskGone(this.desk, null) : Promise.resolve();
  }

  // The window closed, crashed or failed to open: its Chrome goes, the setup is read again once Chrome flushed its files,
  // and an open panel starts its own Chrome again behind that.
  private deskGone(r: Run, error: string | null) {
    if (this.desk !== r) return this.queue;
    this.desk = null;
    this.deskTabs.clear();
    r.abort.abort();
    if (error) console.log(`browser: ${error}`);
    this.set({ setupWindow: false, setupError: error ? tr('Could not open the setup window.') : null });
    this.queue = this.queue.then(() => this.teardown(r, true)).then(() => this.claudeRun).then(() => this.checkClaude(true));
    this.review();
    return this.queue;
  }

  private onEvent(method: string, p: any, session?: string) {
    switch (method) {
      case 'Target.targetCreated':
      case 'Target.targetInfoChanged': {
        const t = p.targetInfo;
        if (method === 'Target.targetCreated' && String(t.url).startsWith('chrome-extension://')) this.claudeSoon();
        // A subtype marks a prerender or other hidden page, not a tab.
        if (t.type !== 'page' || t.subtype) return;
        const fresh = !this.tabs.has(t.targetId);
        this.tabs.set(t.targetId, { ...this.tabs.get(t.targetId), id: t.targetId, title: t.title, url: t.url });
        if (fresh && t.openerId && this.state.status === 'live') {
          void this.serialize(() => this.select(t.targetId)).catch(() => {});
        }
        else if (t.targetId !== this.state.active) this.sweepSoon();
        return this.push();
      }
      case 'Target.targetDestroyed': {
        if (!this.tabs.delete(p.targetId)) return;
        this.feedbackTargets.delete(p.targetId);
        for (const [key, id] of this.selected) if (id === p.targetId) this.selected.delete(key);
        if (this.state.active === p.targetId) {
          this.session = null;
          this.feedback = null;
          this.worlds.clear();
          this.clearStream();
          const next = [...this.tabs.keys()].at(-1);
          this.set({ active: null });
          if (next) void this.serialize(async () => {
            if (!this.state.active && this.tabs.has(next)) await this.select(next);
          }).catch(() => {});
        }
        return this.push();
      }
      case 'Target.detachedFromTarget':
        if (p.sessionId === this.session) {
          this.session = null;
          this.feedback = null;
          this.worlds.clear();
          this.clearStream();
        }
        return;
    }
    if (!session || session !== this.session) return;
    switch (method) {
      case 'Page.screencastFrame':
        return this.frame(p, session);
      case 'Page.frameResized':
        if (this.cur?.cef?.viewing) this.fit();
        return;
      case 'Runtime.bindingCalled':
        if (p.name === CURSOR_BINDING) this.cursor(p.payload);
        return;
      case 'Page.frameNavigated':
        if (!p.frame.parentId) void this.history();
        this.feedback?.navigated(p.frame.id);
        // The old document took its world along.
        this.worlds.delete(p.frame.id);
        void this.watchCursor(session, p.frame.id);
        return;
      case 'Page.frameDetached':
        this.feedback?.navigated(p.frameId);
        this.worlds.delete(p.frameId);
        return;
      case 'Page.navigatedWithinDocument':
        if (this.feedbackTargets.get(this.state.active ?? '')?.marks) this.redrawMarks();
        this.sweepSoon();
        return void this.history();
      case 'Page.frameStartedLoading':
      case 'Page.frameStoppedLoading':
        // The main frame's id is the tab's target id.
        if (p.frameId === this.state.active) this.set({ loading: method === 'Page.frameStartedLoading' });
        if (method !== 'Page.frameStoppedLoading') return;
        if (!this.state.loading && this.feedbackTargets.get(this.state.active ?? '')?.marks) this.redrawMarks(true);
        if (p.frameId !== this.state.active) return;
        this.sweepSoon();
        this.claudeSoon();
        return;
    }
  }

  private sweepSoon() {
    if (this.sweepTimer) return;
    this.sweepTimer = setTimeout(() => {
      this.sweepTimer = null;
      void this.sweep();
    }, 150);
  }

  // Chrome sends targetInfoChanged on URL changes only, so titles are read after loads and on a slow poll while shown.
  private async sweep() {
    const cdp = this.cdp;
    if (!cdp || this.sweeping) return;
    this.sweeping = true;
    try {
      const list = await (await fetch(`http://127.0.0.1:${this.port}/json/list`, { signal: AbortSignal.timeout(1000) })).json().catch(() => null);
      if (cdp !== this.cdp || !Array.isArray(list)) return;
      let changed = false;
      for (const t of list) {
        const tab = typeof t?.id === 'string' ? this.tabs.get(t.id) : undefined;
        if (!tab || t.type !== 'page') continue;
        if (tab.title === t.title && tab.url === t.url) continue;
        this.tabs.set(t.id, { ...tab, title: String(t.title ?? ''), url: String(t.url ?? '') });
        changed = true;
      }
      if (changed) this.push();
    } catch {
    } finally {
      this.sweeping = false;
    }
  }

  // Concurrent selects of one tab share a single attach.
  private select(id: string): Promise<void> {
    if (!this.tabs.has(id)) return Promise.reject(new Error(tr('This tab is no longer available.')));
    if (this.picking?.id === id) return this.picking.p;
    if (this.state.active === id && this.session) return Promise.resolve();
    const p: Promise<void> = this.attach(id).finally(() => {
      if (this.picking?.p === p) this.picking = null;
    });
    this.picking = { id, p };
    return p;
  }

  private markTargets() {
    const targets = new Set(this.feedbackTargets.values());
    for (const tab of this.cur?.reopen ?? this.crashTabs ?? []) if (tab.feedback) targets.add(tab.feedback);
    return targets;
  }

  private redrawMarks(loaded = false) {
    const feedback = this.feedback;
    const target = this.state.active ? this.feedbackTargets.get(this.state.active) : undefined;
    const marks = target?.marks;
    return feedback?.marks(marks?.pins ?? [], marks?.color, loaded).then((missing) => {
      if (!target || !marks || target.marks !== marks || this.feedback !== feedback || !missing.length) return;
      for (const id of missing) target.anchors.delete(id);
      marks.pins = marks.pins.filter(({ id }) => !missing.includes(id));
      if (!marks.pins.length) target.marks = undefined;
    }).catch((e) => console.log(`browser: draw marks: ${fault(e)}`));
  }

  private async attach(id: string) {
    const cdp = this.cdp;
    if (!cdp) return;
    const n = ++this.picks;
    const old = this.session;
    const cleanup = this.feedback?.marks([]);
    this.feedback = null;
    this.session = null;
    this.clearStream();
    this.rec?.hideCursor();
    this.set({ active: id, loading: false });
    // The old tab's cursor scripts go off before the detach, so they keep no listeners or events in its document.
    const worlds = [...this.worlds.values()];
    this.worlds.clear();
    if (old) void Promise.all([this.cursorOff(cdp, old, worlds), timed(Promise.resolve(cleanup), 1000, 'feedback cleanup').catch(() => {})])
      .then(() => cdp.send('Target.detachFromTarget', { sessionId: old })).catch(() => {});
    if (this.cur?.cef) await this.cur.cef.command('activate', { id });
    else await cdp.send('Target.activateTarget', { targetId: id }).catch(() => {});
    const { sessionId } = await cdp.send('Target.attachToTarget', { targetId: id, flatten: true });
    // A newer select took over meanwhile.
    if (this.cdp !== cdp || n !== this.picks) return void cdp.send('Target.detachFromTarget', { sessionId }).catch(() => {});
    this.session = sessionId;
    const target: TargetFeedback = this.feedbackTargets.get(id) ?? { anchors: new Map() };
    this.feedbackTargets.set(id, target);
    this.feedback = new BrowserFeedbackLayer(cdp, sessionId, id, target.anchors);
    this.cursorToken = randomBytes(6).toString('hex');
    await cdp.send('Page.enable', {}, sessionId);
    await cdp.send('Page.bringToFront', {}, sessionId);
    const marks = sessionId === this.session && target.marks ? this.redrawMarks(!this.state.loading) : undefined;
    await Promise.all([marks, this.history(), this.syncStream(), this.watchFrames(sessionId, id)]);
  }

  // Frames already loaded get the script on attach; later documents get it from frameNavigated.
  private async watchFrames(s: string, main: string) {
    const tree = await this.cdp?.send('Page.getFrameTree', {}, s).catch(() => null);
    const ids: string[] = [];
    const walk = (n: any) => {
      if (typeof n?.frame?.id !== 'string') return;
      ids.push(n.frame.id);
      for (const c of n.childFrames ?? []) walk(c);
    };
    walk(tree?.frameTree);
    await Promise.all((ids.length ? ids : [main]).map((f) => this.watchCursor(s, f)));
  }

  // Runs on attach and on every frame's new document. Runtime stays disabled (it would stream console traffic), and then
  // a binding reaches only contexts that exist when it is added, so it is added after the world. Cross-origin frames fail.
  private async watchCursor(s: string, frameId: string) {
    const cdp = this.cdp;
    if (!cdp) return;
    try {
      const { executionContextId } = await cdp.send('Page.createIsolatedWorld', { frameId, worldName: CURSOR_WORLD }, s);
      await cdp.send('Runtime.addBinding', { name: CURSOR_BINDING, executionContextName: CURSOR_WORLD }, s);
      await cdp.send('Runtime.evaluate', { expression: cursorScript(this.cursorToken), contextId: executionContextId }, s);
      // The tab was switched meanwhile, so this copy goes off at once.
      if (s !== this.session || cdp !== this.cdp) return void this.cursorOff(cdp, s, [executionContextId]);
      // An attach and a navigation can both install into one document; only the newest copy stays on.
      const prev = this.worlds.get(frameId);
      this.worlds.set(frameId, executionContextId);
      if (prev !== undefined && prev !== executionContextId) void this.cursorOff(cdp, s, [prev]);
    } catch {}
  }

  private cursorOff(cdp: Cdp, s: string, worlds: number[]) {
    const off = (contextId: number) => cdp.send('Runtime.evaluate', { expression: `globalThis.${CURSOR_OFF}?.()`, contextId }, s).catch(() => {});
    return timed(Promise.all(worlds.map(off)), 1000, 'the cursor cleanup').catch(() => {});
  }

  // Goes to visible panels only, like frames.
  private cursor(payload: unknown) {
    const [token, kind, x, y, s] = String(payload).split(' ');
    const px = Number(x);
    const py = Number(y);
    if (token !== this.cursorToken || (kind !== 'move' && kind !== 'down') || !Number.isFinite(px) || !Number.isFinite(py)) return;
    this.rec?.cursor(kind, px, py);
    const shape: CursorShape = s === 'hand' || s === 'text' ? s : 'arrow';
    const json = JSON.stringify({ type: 'cursor', kind, x: px, y: py, shape } satisfies BrowserServerMessage);
    for (const [ws, v] of this.viewers) if (v.visible) this.sendTo(ws, json);
  }

  private async history() {
    const s = this.session;
    if (!this.cdp || !s) return;
    const h = await this.cdp.send('Page.getNavigationHistory', {}, s).catch(() => null);
    if (h && s === this.session) this.set({ canBack: h.currentIndex > 0, canForward: h.currentIndex < h.entries.length - 1 });
  }

  // Screencast limits are in device px. The recorder keeps its own output size when the viewport changes.
  private async syncStream() {
    const cdp = this.cdp;
    const s = this.session;
    const rec = this.rec;
    const visible = [...this.viewers].filter(([, v]) => v.open && v.visible);
    const shown = visible.filter(([ws]) => !this.usesSurface(ws)).map(([, v]) => v);
    const owner = this.cur?.cef ? visible.findLast(([, v]) => v.w && v.h)?.[1] : undefined;
    const scale = owner?.dpr ?? this.scale;
    const screen = this.cur?.cef ? SCREEN_MAX : this.screen;
    const step = (v: number, max: number) => Math.min(max, Math.max(320, Math.ceil(v / 64) * 64));
    const w = rec ? Math.min(screen.w, REC_SIZE.w) : step((owner?.w ?? Math.max(0, ...shown.map((v) => v.w))) || WIN.w * scale, screen.w);
    const h = rec ? Math.min(screen.h, REC_SIZE.h) : step((owner?.h ?? Math.max(0, ...shown.map((v) => v.h))) || WIN.h * scale, screen.h);
    // A recording keeps small text sharp; the panel alone follows the profile's quality.
    const q = rec ? 95 : tuning().browserQuality;
    const want = cdp && s && (shown.length || rec) && this.state.status === 'live' ? `${s}:${w}x${h}:${scale}:${q}:${!!rec}` : '';
    const poll = cdp && s && (visible.length || rec) && this.state.status === 'live';
    if (!poll && this.poll) clearInterval(this.poll);
    if (!poll) this.poll = null;
    else if (!this.poll) {
      this.poll = setInterval(() => void this.sweep(), tuning().browserTitleMs);
      this.sweepSoon();
    }
    if (want === (this.stream?.key ?? '')) return;
    const was = this.stream;
    this.clearStream();
    if (!cdp || !s) return;
    const stream: Screencast | null = want ? {
      key: want, session: s, w, h, scale, rec, ready: false, revision: 0, timestamp: -Infinity,
      lastJpeg: null, pending: null, flush: null, settle: null,
    } : null;
    this.stream = stream;
    if (was?.session === s) await cdp.send('Page.stopScreencast', {}, s).catch(() => {});
    if (!stream || this.stream !== stream) return;
    stream.ready = true;
    const params = { format: 'jpeg', quality: q, maxWidth: w, maxHeight: h, everyNthFrame: 1 };
    try {
      await cdp.send('Page.startScreencast', rec ? params : { ...params, maxFramesInFlight: 1, sendLastFrame: true }, s);
    } catch {
      if (!rec && this.stream === stream) await cdp.send('Page.startScreencast', params, s).catch(() => {});
    }
  }

  private clearStream() {
    if (this.stream?.flush) clearImmediate(this.stream.flush);
    if (this.stream?.settle) clearTimeout(this.stream.settle);
    this.stream = null;
  }

  private frame(p: ScreencastFrame, session: string) {
    const cdp = this.cdp;
    if (!cdp) return;
    const stream = this.stream;
    const ack = () => cdp.send('Page.screencastFrameAck', { sessionId: p.sessionId }, session).catch(() => {});
    if (stream?.ready && stream.rec && stream.rec === this.rec) {
      const buf = this.cacheFrame(p, session);
      stream.rec.frame(buf, p.metadata.deviceWidth);
      const sent: Promise<void>[] = [];
      for (const [ws, v] of this.viewers) if (v.visible) sent.push(new Promise((done) => this.sendFrame(ws, done)));
      void Promise.all(sent).then(() => {
        const next = () => {
          this.ackAt = Date.now();
          if (this.stream === stream) void ack();
        };
        const wait = this.ackAt + tuning().browserFrameMs - Date.now();
        if (wait > 0) setTimeout(next, wait);
        else next();
      });
      return;
    }
    void ack();
    if (!stream?.ready || stream.rec || this.rec) return;
    const timestamp = p.metadata.timestamp ?? stream.timestamp;
    if (timestamp < stream.timestamp) return;
    stream.timestamp = timestamp;
    // Chrome may emit an identical JPEG while capturing the PNG. That repaint isn't motion.
    const last = stream.lastJpeg;
    if (last?.data === p.data && last.metadata.deviceWidth === p.metadata.deviceWidth && last.metadata.deviceHeight === p.metadata.deviceHeight) return;
    stream.lastJpeg = p;
    stream.pending = p;
    stream.revision++;
    if (stream.settle) clearTimeout(stream.settle);
    stream.settle = setTimeout(() => void this.stillFrame(cdp, stream), 200);
    // A CDP read can deliver several frames in one turn. Decode only the last one.
    stream.flush ??= setImmediate(() => {
      stream.flush = null;
      const frame = stream.pending;
      stream.pending = null;
      if (!frame || this.stream !== stream) return;
      this.cacheFrame(frame, session);
      for (const ws of this.viewers.keys()) this.sendFrame(ws);
    });
  }

  private async stillFrame(cdp: Cdp, stream: Screencast) {
    stream.settle = null;
    const revision = stream.revision;
    const current = () => this.stream === stream && stream.revision === revision;
    const { session } = stream;
    try {
      const params: { format: string; clip?: { x: number; y: number; width: number; height: number; scale: number } } = { format: 'png' };
      const scale = Math.min(stream.w / (this.meta.w * stream.scale), stream.h / (this.meta.h * stream.scale));
      if (scale < 1) {
        const { cssVisualViewport: viewport } = await cdp.send('Page.getLayoutMetrics', {}, session);
        if (!current()) return;
        params.clip = { x: viewport.pageX, y: viewport.pageY, width: viewport.clientWidth, height: viewport.clientHeight, scale };
      }
      const { data } = await cdp.send<{ data: string }>('Page.captureScreenshot', params, session);
      if (!current()) return;
      this.lastFrame = { session, buf: Buffer.from(data, 'base64') };
      for (const ws of this.viewers.keys()) this.sendFrame(ws);
    } catch (e) {
      if (current()) console.log(`browser: capturing still frame failed: ${fault(e)}`);
    }
  }

  private cacheFrame(p: ScreencastFrame, session: string) {
    const w = Math.round(p.metadata.deviceWidth);
    const h = Math.round(p.metadata.deviceHeight);
    if (w !== this.meta.w || h !== this.meta.h) {
      this.meta = { w, h };
      this.broadcast(JSON.stringify({ type: 'meta', w, h } satisfies BrowserServerMessage));
    }
    const buf = Buffer.from(p.data, 'base64');
    this.lastFrame = { session, buf };
    return buf;
  }

  private usesSurface(ws: WebSocket) {
    return ws === this.nativeViewer && !!this.cur?.cef?.viewing && !!this.cur.surface && !!this.state.active;
  }

  private sendFrame(ws: WebSocket, done?: () => void) {
    const frame = this.lastFrame;
    if (this.usesSurface(ws) || !frame || frame.session !== this.session || !this.viewers.get(ws)?.visible || ws.readyState !== WebSocket.OPEN ||
      this.sendingFrame.has(ws) || ws.bufferedAmount > 4 << 20) return done?.();
    this.sendingFrame.add(ws);
    ws.send(frame.buf, { binary: true }, (error) => {
      this.sendingFrame.delete(ws);
      done?.();
      if (!error && frame !== this.lastFrame) this.sendFrame(ws);
    });
  }

  private set(patch: Partial<BrowserState>) {
    this.state = { ...this.state, ...patch };
    this.push();
    if (patch.status) this.announce();
  }

  private stateMessage(local: boolean): BrowserServerMessage {
    const state = { ...this.state, tabs: [...this.tabs.values()] };
    if (local && this.cur?.surface && state.active) state.surface = { ...this.cur.surface, target: state.active };
    return { type: 'state', state };
  }

  // Title and URL changes come in bursts; one state message per 40 ms is plenty.
  private push() {
    if (this.pushing) return;
    this.pushing = setTimeout(() => {
      this.pushing = null;
      const remote = JSON.stringify(this.stateMessage(false));
      const local = this.cur?.surface ? JSON.stringify(this.stateMessage(true)) : remote;
      for (const ws of this.viewers.keys()) this.sendTo(ws, this.local.has(ws) ? local : remote);
    }, 40);
  }

  private broadcast(json: string) {
    for (const ws of this.viewers.keys()) this.sendTo(ws, json);
  }

  private sendTo(ws: WebSocket, json: string) {
    if (ws.readyState === WebSocket.OPEN) ws.send(json);
  }
}

export const browser = new BrowserHost();
