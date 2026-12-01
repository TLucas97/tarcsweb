import { mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import type { PastSession } from '../protocol.ts';
import { CACHE_DIR } from '../config.ts';
import { isDir } from '../dirs.ts';
import { oneLine } from '../text.ts';
import { codex } from './client.ts';
import { hiddenThreads } from './hidden.ts';
import type { Thread, ThreadListResponse } from './types.ts';

const TTL_MS = 5 * 60_000;
// Threads listed per archived state; the rest stay reachable through the Codex CLI.
const LIST_MAX = 500;
const PAGE = 200;
// The last listing, so the session list shows Codex rows without booting the app-server (it reads hundreds of MB to list).
const FILE = join(CACHE_DIR, 'codex-past.json');

const rowOf = (t: Thread): PastSession => ({
  id: t.id, name: oneLine(t.name || t.preview || 'Untitled', 80), cwd: t.cwd, branch: t.gitInfo?.branch || null,
  lastModified: t.updatedAt * 1000, archived: false, provider: 'codex',
});
// Subagents and ephemeral threads are not sessions of their own.
const listed = (t: Thread) => !t.ephemeral && !t.parentThreadId;

// seen holds every id the listing returned; complete says it reached the end, so a hidden id missing from it is gone.
async function listAll(archived: boolean, hidden: Set<string>) {
  const out: PastSession[] = [];
  const seen = new Set<string>();
  let cursor: string | null = null;
  do {
    const r: ThreadListResponse = await codex.peek('thread/list', { cursor, limit: PAGE, sortKey: 'updated_at', archived });
    for (const t of r.data) {
      seen.add(t.id);
      if (listed(t) && !hidden.has(t.id)) out.push({ ...rowOf(t), archived });
    }
    cursor = r.nextCursor;
  } while (cursor && out.length < LIST_MAX);
  return { rows: out, seen, complete: !cursor };
}

// The user's Codex threads from the app-server's own index, saved to disk; edits made here update it in place.
export class CodexPast {
  rows: PastSession[] = [];
  private at = 0;
  private read = false;
  // A saved listing exists, so intent alone no longer boots the app-server.
  private saved = false;
  private loading: Promise<boolean> | null = null;
  private seq = 0;

  // Reads the saved rows once; re-lists a stale list while the app-server runs anyway, or on intent when nothing was saved yet.
  refresh(intent: boolean): Promise<boolean> {
    this.loading ??= this.load(intent).finally(() => (this.loading = null));
    return this.loading;
  }

  private async load(intent: boolean) {
    let changed = false;
    if (!this.read) {
      this.read = true;
      const saved: unknown = await readFile(FILE, 'utf8').then((t) => JSON.parse(t), () => null);
      if (Array.isArray(saved)) {
        this.saved = true;
        this.rows = saved.filter((r): r is PastSession => !!r && typeof r === 'object' && typeof (r as PastSession).id === 'string').map((r) => ({ ...r, provider: 'codex' }));
        changed = true;
      }
    }
    if (Date.now() - this.at < TTL_MS || !(codex.running || (intent && !this.saved))) return changed;
    const bin = await codex.checkBinary();
    if (!bin.path || !(await isDir(process.env.CODEX_HOME || join(homedir(), '.codex')))) {
      this.at = Date.now();
      return changed;
    }
    try {
      const hidden = await hiddenThreads.all();
      const [live, archived] = await Promise.all([listAll(false, hidden), listAll(true, hidden)]);
      this.rows = [...live.rows, ...archived.rows].sort((a, b) => b.lastModified - a.lastModified);
      if (live.complete && archived.complete) void hiddenThreads.keepOnly(new Set([...live.seen, ...archived.seen])).catch(() => {});
      this.at = Date.now();
      this.save();
      return true;
    } catch (e) {
      console.warn(`[codex] could not list threads: ${e instanceof Error ? e.message : String(e)}`);
      // Back off for a full TTL, so every Start or Ctrl+K open does not boot the app-server again.
      this.at = Date.now();
      return changed;
    }
  }

  get(id: string) {
    return this.rows.find((r) => r.id === id);
  }

  // A thread closed or edited here, put back at the front without a re-list.
  put(row: PastSession) {
    this.rows = [row, ...this.rows.filter((r) => r.id !== row.id)].sort((a, b) => b.lastModified - a.lastModified);
    this.save();
  }

  drop(id: string) {
    this.rows = this.rows.filter((r) => r.id !== id);
    this.save();
  }

  // Edits made in place on a row.
  changed() {
    this.save();
  }

  private save() {
    this.saved = true;
    const tmp = `${FILE}.${process.pid}.${++this.seq}.tmp`;
    void mkdir(CACHE_DIR, { recursive: true })
      .then(() => writeFile(tmp, JSON.stringify(this.rows.slice(0, LIST_MAX * 2))))
      .then(() => rename(tmp, FILE))
      .catch((e: unknown) => console.warn(`[codex] session list not saved: ${e instanceof Error ? e.message : String(e)}`));
  }
}
