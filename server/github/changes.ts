import type { GhChanges, GhCommit, GhFileChange } from '../protocol.ts';
import { git } from './exec.ts';
import type { LocalFacts } from './local.ts';

// The pane's Changes list: working tree files (staged and unstaged apart) and the commits the remote lacks.
// Paths are relative to the repo's top folder and always come from -z output.
const FILES_MAX = 300;
const COMMITS_MAX = 50;
const COMMIT_FILES_MAX = 100;

type Status = GhFileChange['status'];
const LETTER: Record<string, Status> = { M: 'modified', T: 'modified', A: 'added', D: 'deleted', R: 'renamed', C: 'added' };

// Path to [add, del] from `--numstat -z`; binary files give nulls. A rename is "a\td\t" followed by old and new path.
function numstat(out: string) {
  const map = new Map<string, [number | null, number | null]>();
  const parts = out.split('\u0000');
  for (let i = 0; i < parts.length; i++) {
    const m = /^\n?(\d+|-)\t(\d+|-)\t(.*)$/s.exec(parts[i]);
    if (!m) continue;
    const path = m[3] || ((i += 2), parts[i]);
    if (path === undefined) break;
    map.set(path, count(m));
  }
  return map;
}

const count = (m: RegExpExecArray): [number | null, number | null] => [m[1] === '-' ? null : Number(m[1]), m[2] === '-' ? null : Number(m[2])];

const nth = (s: string, n: number) => {
  let at = -1;
  for (let k = 0; k < n; k++) at = s.indexOf(' ', at + 1);
  return s.slice(at + 1);
};

async function workingTree(root: string) {
  const status = ['status', '--porcelain=v2', '-z'];
  const [all, unstaged, staged] = await Promise.all([
    git(root, [...status, '--untracked-files=all']),
    git(root, ['diff', '--numstat', '-z']),
    git(root, ['diff', '--cached', '--numstat', '-z']),
  ]);
  // New files are listed one by one; a huge untracked tree falls back to one row per new folder ("dir/").
  const st = all.ok ? all : await git(root, [...status, '--untracked-files=normal']);
  if (!st.ok) return null;
  const counts = { true: numstat(staged.out), false: numstat(unstaged.out) };
  const files: GhFileChange[] = [];
  const add = (path: string, status: Status, staged: boolean, oldPath?: string) => {
    const n = status === 'untracked' || status === 'conflict' ? undefined : counts[`${staged}`].get(path);
    files.push({ path, ...(oldPath ? { oldPath } : {}), status, staged, add: n?.[0] ?? null, del: n?.[1] ?? null });
  };
  const parts = st.out.split('\u0000');
  for (let i = 0; i < parts.length; i++) {
    const e = parts[i];
    // v2 lines: "1 XY …(6 fields) path", "2 XY …(7 fields) path" then the old path, "u XY …(8 fields) path", "? path".
    if (e.startsWith('? ')) add(e.slice(2), 'untracked', false);
    else if (e.startsWith('u ')) add(nth(e, 10), 'conflict', false);
    else if (e.startsWith('1 ') || e.startsWith('2 ')) {
      const rename = e[0] === '2';
      const path = nth(e, rename ? 9 : 8);
      const oldPath = rename ? parts[++i] : undefined;
      if (rename && oldPath === undefined) break;
      const [x, y] = [e[2], e[3]];
      if (x !== '.') add(path, LETTER[x] ?? 'modified', true, oldPath);
      if (y !== '.') add(path, LETTER[y] ?? 'modified', false);
    }
  }
  return files;
}

// The upstream, or the remote's default branch when the branch tracks nothing; null when neither is known.
async function baseRef(root: string, local: LocalFacts) {
  if (local.upstream) return local.upstream;
  for (const remote of new Set([local.github?.remote, 'origin'].filter((r): r is string => !!r))) {
    const r = await git(root, ['symbolic-ref', '--short', '-q', `refs/remotes/${remote}/HEAD`]);
    if (r.ok && r.out.trim()) return r.out.trim();
  }
  return null;
}

// Files per commit from `log -z --format=commit %H --raw --numstat`: a "commit <sha>" token, then raw rows (status,
// then one path or old+new) and numstat rows. Every path token is consumed by its row, so none is read as a header.
function commitFiles(out: string) {
  const byCommit = new Map<string, { files: GhFileChange[]; counts: Map<string, [number | null, number | null]> }>();
  let cur: { files: GhFileChange[]; counts: Map<string, [number | null, number | null]> } | null = null;
  const parts = out.split('\u0000');
  for (let i = 0; i < parts.length; i++) {
    const p = parts[i].replace(/^\n/, '');
    const head = /^commit ([0-9a-f]{40,64})$/.exec(p);
    const raw = /^:\d+ \d+ \S+ \S+ ([A-Z])\d*$/.exec(p);
    const ns = /^(\d+|-)\t(\d+|-)\t(.*)$/s.exec(p);
    if (head) byCommit.set(head[1], (cur = { files: [], counts: new Map() }));
    else if (raw && cur) {
      const oldPath = raw[1] === 'R' || raw[1] === 'C' ? parts[++i] : undefined;
      const path = parts[++i];
      if (path === undefined) break;
      cur.files.push({ path, ...(oldPath ? { oldPath } : {}), status: LETTER[raw[1]] ?? 'modified', staged: true, add: null, del: null });
    } else if (ns && cur) {
      const path = ns[3] || ((i += 2), parts[i]);
      if (path === undefined) break;
      cur.counts.set(path, count(ns));
    }
  }
  const files = new Map<string, { files: GhFileChange[]; more: number }>();
  for (const [sha, c] of byCommit) {
    const list = c.files.slice(0, COMMIT_FILES_MAX).map((f) => {
      const n = c.counts.get(f.path);
      return n ? { ...f, add: n[0], del: n[1] } : f;
    });
    files.set(sha, { files: list, more: Math.max(0, c.files.length - COMMIT_FILES_MAX) });
  }
  return files;
}

// One log call for the commit list, one for all their files (--raw for status, --numstat for counts).
async function commitsAhead(root: string, base: string) {
  const range = `${base}..HEAD`;
  const [list, total, files] = await Promise.all([
    git(root, ['log', '-z', '--format=%H%x00%s%x00%an%x00%aI', `--max-count=${COMMITS_MAX}`, range, '--']),
    git(root, ['rev-list', '--count', range, '--']),
    // first-parent: a merge commit lists what it brought in, matching the diff gh-diff shows for it.
    git(root, ['log', '-z', '--format=commit %H', '--raw', '--numstat', '--diff-merges=first-parent', `--max-count=${COMMITS_MAX}`, range, '--']),
  ]);
  if (!list.ok) return { commits: [], more: 0 };
  const byCommit = files.ok ? commitFiles(files.out) : new Map<string, { files: GhFileChange[]; more: number }>();
  // With -z each commit is four NUL-ended fields; none of them can hold a NUL.
  const parts = list.out.split('\u0000');
  const commits: GhCommit[] = [];
  for (let i = 0; i + 3 < parts.length; i += 4) {
    const [sha, subject, author, at] = parts.slice(i, i + 4);
    const f = byCommit.get(sha);
    commits.push({ sha, subject, author, at, files: f?.files ?? [], moreFiles: f?.more ?? 0 });
  }
  const count = total.ok ? Number(total.out.trim()) : commits.length;
  return { commits, more: Math.max(0, count - commits.length) };
}

export async function repoChanges(root: string, local: LocalFacts): Promise<GhChanges | null> {
  const base = await baseRef(root, local);
  const [files, ahead] = await Promise.all([workingTree(root), base ? commitsAhead(root, base) : { commits: [], more: 0 }]);
  if (!files) return null;
  return { files: files.slice(0, FILES_MAX), moreFiles: Math.max(0, files.length - FILES_MAX), commits: ahead.commits, moreCommits: ahead.more, base };
}
