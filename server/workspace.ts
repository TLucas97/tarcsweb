import { mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { mkdir, rename, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { CACHE_DIR } from './config.ts';
import type { SavedRoot } from './session/workRoots.ts';
import { BROWSER_CHOICES, CODEX_EFFORTS, MODES, PROVIDERS, PROVIDER_EFFORTS, type BrowserChoice, type CodexSpeed, type Effort, type Mode, type Provider } from './protocol.ts';

// The tray can opt in on custom ports; spare-port test servers stay isolated by default.
const LIVE_PORTS = [24817, 24816];
const ON = process.env.CW_LIVE === undefined ? LIVE_PORTS.includes(Number(process.env.CW_PORT) || 24817) : process.env.CW_LIVE === '1';
export const LIVE_SERVER = ON;
const FILE = join(CACHE_DIR, 'workspace.json');
const WRITE_MS = 2000;
let tmpNo = 0;
// Both live servers write here, so each temp file gets its own name.
export const tmpName = (file: string) => `${file}.${process.pid}-${++tmpNo}.tmp`;
const TABS_MAX = 40;
const CLOSED_MAX = 200;
const VERSION = 1;

// Settings absent from transcripts, by saved conversation id.
export type Closed = { id: string; model: string; effort: Effort; speed?: CodexSpeed; codexAgentSpeed?: CodexSpeed };

// One open tab as the dock showed it; the conversation itself stays in its transcript or Codex thread.
export type Tab = {
  accountId?: string;
  id: string;
  cwd: string;
  name: string;
  spoken?: string;
  branch: string | null;
  provider: Provider;
  transcriptId: string | null;
  codexThreadId: string | null;
  // Absent from manifests written before OpenCode tabs existed.
  opencodeSessionId?: string | null;
  mode: Mode;
  model: string;
  effort: Effort;
  speed?: CodexSpeed;
  codexAgentSpeed?: CodexSpeed;
  lastActive: number;
  // Set when the server stopped mid-work: the heads-up text the tab shows once restored.
  interrupted: string | null;
  cutTurn?: string;
  // Where its browser work goes; null asks on the next browser call. Absent from manifests older than the choice.
  browserChoice?: BrowserChoice | null;
  // Other checkouts it worked in (session/workRoots.ts).
  workRoots?: SavedRoot[];
};

export function interruptNote(working: boolean, waiting: boolean, background: boolean): string | null {
  const parts = [
    working && 'The turn was cut off; send a message to continue.',
    waiting && 'The questions and permission requests it was waiting on are gone; ask again if needed.',
    background && 'Its background agents and commands stopped.',
  ].filter((p): p is string => !!p);
  return parts.length ? parts.join(' ') : null;
}

// Over the cap, the least recently active tabs go; the rest keep their dock order.
function capTabs(tabs: Tab[]): Tab[] {
  if (tabs.length <= TABS_MAX) return tabs;
  const cut = tabs.map((t) => t.lastActive).sort((a, b) => b - a)[TABS_MAX - 1]!;
  let ties = tabs.filter((t) => t.lastActive > cut).length;
  return tabs.filter((t) => t.lastActive > cut || (t.lastActive === cut && ties++ < TABS_MAX));
}

const str = (v: unknown): v is string => typeof v === 'string' && v.length > 0 && v.length <= 4096;
const strOrNull = (v: unknown) => (str(v) ? v : null);

function rootsOf(v: unknown): SavedRoot[] {
  const list: Record<string, unknown>[] = Array.isArray(v) ? v.filter((r) => r && typeof r === 'object') : [];
  return list.flatMap(({ path, at, strong }) => (str(path) && typeof at === 'number' ? [{ path, at, strong: strong === true }] : []));
}

function tabOf(v: unknown): Tab | null {
  if (!v || typeof v !== 'object') return null;
  const t = v as Record<string, unknown>;
  if (!str(t.id) || !str(t.cwd) || !str(t.name) || !str(t.model) || !PROVIDERS.includes(t.provider as Provider)) return null;
  // The retired commander's tab is dropped.
  if (t.kind === 'commander') return null;
  if (!MODES.includes(t.mode as Mode) || !CODEX_EFFORTS.includes(t.effort as Effort)) return null;
  return {
    id: t.id, cwd: t.cwd, name: t.name, branch: strOrNull(t.branch), provider: t.provider as Provider, transcriptId: strOrNull(t.transcriptId),
    ...(str(t.accountId) ? { accountId: t.accountId } : {}),
    codexThreadId: strOrNull(t.codexThreadId), ...(str(t.opencodeSessionId) ? { opencodeSessionId: t.opencodeSessionId } : {}),
    mode: t.mode as Mode, model: t.model, effort: t.effort as Effort,
    speed: t.speed === 'fast' ? 'fast' : 'standard',
    codexAgentSpeed: t.codexAgentSpeed === 'fast' ? 'fast' : 'standard',
    lastActive: typeof t.lastActive === 'number' ? t.lastActive : Date.now(), interrupted: strOrNull(t.interrupted),
    ...(str(t.cutTurn) ? { cutTurn: t.cutTurn } : {}),
    ...(str(t.spoken) ? { spoken: t.spoken as string } : {}),
    ...(t.browserChoice === null || BROWSER_CHOICES.includes(t.browserChoice as BrowserChoice) ? { browserChoice: t.browserChoice as BrowserChoice | null } : {}),
    ...(t.workRoots ? { workRoots: rootsOf(t.workRoots) } : {}),
  };
}

function closedOf(v: unknown): Closed | null {
  const c = v as Record<string, unknown> | null;
  if (!c || typeof c !== 'object' || !str(c.id) || !str(c.model) || !CODEX_EFFORTS.includes(c.effort as Effort)) return null;
  return {
    id: c.id, model: c.model, effort: c.effort as Effort, speed: c.speed === 'fast' ? 'fast' : 'standard',
    codexAgentSpeed: c.codexAgentSpeed === 'fast' ? 'fast' : 'standard',
  };
}

export const validEffort = (provider: Provider, e: Effort) => PROVIDER_EFFORTS[provider].includes(e);
// The saved conversation a tab is listed under on its active provider.
export const tabSavedId = (t: Pick<Tab, 'provider' | 'transcriptId' | 'codexThreadId' | 'opencodeSessionId'>) =>
  (t.provider === 'codex' ? t.codexThreadId : t.provider === 'opencode' ? t.opencodeSessionId ?? null : t.transcriptId);

// The open tabs on disk (CACHE_DIR/workspace.json), so a restarted server lists them again.
export class Workspace {
  private timer: ReturnType<typeof setTimeout> | null = null;
  private writing: Promise<void> = Promise.resolve();
  private last = '';
  private closed = false;
  private snapshot: () => Tab[];
  // Oldest first, so the cap drops the least recently closed.
  private recent = new Map<string, Closed>();

  constructor(snapshot: () => Tab[]) {
    this.snapshot = snapshot;
  }

  // Read once at boot, before the server listens.
  load(): Tab[] {
    if (!ON) return [];
    try {
      const raw = JSON.parse(readFileSync(FILE, 'utf8')) as { version?: unknown; tabs?: unknown; closed?: unknown };
      if (raw.version !== VERSION) return [];
      for (const v of Array.isArray(raw.closed) ? raw.closed.slice(-CLOSED_MAX) : []) {
        const c = closedOf(v);
        if (c) this.recent.set(c.id, c);
      }
      const tabs = Array.isArray(raw.tabs) ? capTabs(raw.tabs.flatMap((t) => tabOf(t) ?? [])) : [];
      this.last = this.json(tabs);
      return tabs;
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== 'ENOENT') console.log(`workspace: ${FILE} is unreadable, starting empty (${(err as Error).message})`);
      return [];
    }
  }

  changed() {
    if (!ON || this.closed || this.timer) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      this.write();
    }, WRITE_MS);
    this.timer.unref();
  }

  remember(id: string, model: string, effort: Effort, speed: Closed['speed'] = 'standard', codexAgentSpeed: Closed['codexAgentSpeed'] = 'standard') {
    this.recent.delete(id);
    this.recent.set(id, { id, model, effort, speed, codexAgentSpeed });
    if (this.recent.size > CLOSED_MAX) this.recent.delete(this.recent.keys().next().value!);
    this.changed();
  }

  recall(id: string): Closed | undefined {
    return this.recent.get(id);
  }

  private json(tabs = this.snapshot()) {
    return `"tabs":${JSON.stringify(capTabs(tabs))},"closed":${JSON.stringify([...this.recent.values()])}`;
  }

  // Temp file then rename, so a crash mid-write never leaves a torn manifest.
  private write() {
    const body = this.json();
    if (body === this.last) return;
    this.last = body;
    const text = `{"version":${VERSION},"savedAt":${Date.now()},${body}}`;
    const tmp = tmpName(FILE);
    this.writing = this.writing
      .then(() => mkdir(CACHE_DIR, { recursive: true }))
      .then(() => writeFile(tmp, text))
      .then(() => (this.closed ? rm(tmp, { force: true }) : rename(tmp, FILE)))
      .catch(async (err) => {
        await rm(tmp, { force: true });
        console.log(`workspace: saving failed (${(err as Error).message})`);
      });
  }

  // At shutdown, before the sessions close: what was running is still marked busy. Later changes are ignored.
  final() {
    if (!ON || this.closed) return;
    this.closed = true;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    const tmp = tmpName(FILE);
    try {
      mkdirSync(CACHE_DIR, { recursive: true });
      writeFileSync(tmp, `{"version":${VERSION},"savedAt":${Date.now()},${this.json()}}`);
      renameSync(tmp, FILE);
    } catch (err) {
      rmSync(tmp, { force: true });
      console.log(`workspace: saving at shutdown failed (${(err as Error).message})`);
    }
  }
}
