import { execFile } from 'node:child_process';
import { mkdir, realpath, rmdir } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, join, relative, sep } from 'node:path';
import { promisify } from 'node:util';
import { CACHE_DIR } from './config.ts';
import { tr } from './i18n.ts';
import { isDir } from './dirs.ts';
import type { Worktree } from './lineage.ts';

const run = promisify(execFile);
// Branch worktrees and older pairs live here.
export const WORKTREES = join(CACHE_DIR, 'worktrees');
const GIT_MS = 15_000;
// A checkout of a large repo takes a while.
const ADD_MS = 120_000;

const git = (cwd: string, args: string[], timeout = GIT_MS) => run('git', args, { cwd, timeout, maxBuffer: 8 << 20 }).then((r) => r.stdout.trim());
const errText = (e: unknown) => ((e as { stderr?: string }).stderr?.trim() || (e instanceof Error ? e.message : String(e))).split('\n')[0];

// One git process per folder per TTL; callers asking meanwhile share the lookup in flight.
const REPO_TTL_MS = 30_000;
const REPOS_MAX = 500;
const repos = new Map<string, { at: number; key: Promise<string | null> }>();

// Shared by every checkout, including linked worktrees and symlinked folders.
export function repoKey(cwd: string): Promise<string | null> {
  const hit = repos.get(cwd);
  if (hit && Date.now() - hit.at < REPO_TTL_MS) return hit.key;
  repos.delete(cwd);
  if (repos.size >= REPOS_MAX) repos.delete(repos.keys().next().value!);
  const key = git(cwd, ['rev-parse', '--path-format=absolute', '--git-common-dir']).then((dir) => realpath(dir)).catch(() => null);
  repos.set(cwd, { at: Date.now(), key });
  return key;
}

// The repo a folder sits in: its top level, the HEAD commit, and the folder's path inside it; null outside git.
export async function repoOf(cwd: string) {
  try {
    const [top, head, real] = await Promise.all([git(cwd, ['rev-parse', '--show-toplevel']), git(cwd, ['rev-parse', '--verify', 'HEAD']), realpath(cwd)]);
    const sub = relative(await realpath(top), real);
    return { top, head, sub: sub.startsWith('..') ? '' : sub };
  } catch {
    return null;
  }
}

// /tmp is RAM on some machines, so a worktree there would eat memory and vanish on reboot.
async function root() {
  await mkdir(WORKTREES, { recursive: true });
  const real = await realpath(WORKTREES);
  const tmps = new Set(['/tmp', '/dev/shm', await realpath(tmpdir()).catch(() => tmpdir())]);
  if ([...tmps].some((t) => real === t || real.startsWith(t + sep))) throw new Error(`The worktree folder ${real} is in temporary memory; set CW_CACHE to a folder on disk.`);
  return real;
}

// A new worktree on a new branch at the source's HEAD; uncommitted changes stay behind. cwd keeps the source's subfolder.
export async function addWorktree(cwd: string, short: string, sourceCwd = cwd, task?: string): Promise<{ worktree: Worktree; cwd: string }> {
  const repo = await repoOf(cwd);
  if (!repo) throw new Error('This folder is not in a git repository with a commit.');
  let path: string;
  let owner = repo.top;
  if (task !== undefined) {
    const common = await repoKey(cwd);
    if (common && basename(common) === '.git') owner = dirname(common);
    const base = owner + '-worktrees';
    await mkdir(base, { recursive: true });
    if (await realpath(base) !== base) throw new Error(tr('Choose a worktree folder without symlinks.'));
    const slug = task.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase().replace(/[^a-z0-9]+/g, '-').slice(0, 60).replace(/^-|-$/g, '') || 'session';
    for (let n = 1; ; n++) {
      path = join(base, n === 1 ? slug : `${slug}-${n}`);
      try {
        await mkdir(path);
        break;
      } catch (err) {
        if ((err as NodeJS.ErrnoException).code !== 'EEXIST') throw err;
      }
    }
  } else {
    const name = basename(repo.top).replace(/[^A-Za-z0-9._-]/g, '-').slice(0, 60) || 'repo';
    path = join(await root(), `${name}-${short}`);
  }
  const branch = `tarcsweb/branch-${short}`;
  try {
    await git(repo.top, ['worktree', 'add', '-b', branch, path, repo.head], ADD_MS);
  } catch (e) {
    if (task !== undefined) await rmdir(path).catch(() => {});
    throw new Error(`git worktree add failed: ${errText(e)}`);
  }
  const inner = repo.sub ? join(path, repo.sub) : path;
  return { worktree: { path, repo: owner, branch, sourceCwd }, cwd: (await isDir(inner)) ? inner : path };
}

// A new worktree on an existing local branch the caller checked is free; no branch is made, so undo with removeWorktree only.
export async function addBranchWorktree(cwd: string, branch: string, short: string, sourceCwd = cwd): Promise<{ worktree: Worktree; cwd: string }> {
  const repo = await repoOf(cwd);
  if (!repo) throw new Error('This folder is not in a git repository with a commit.');
  const base = await root();
  const name = basename(repo.top).replace(/[^A-Za-z0-9._-]/g, '-').slice(0, 60) || 'repo';
  // A slash would nest the folder, and only direct children of WORKTREES can be removed later.
  const path = join(base, `${name}-${branch.replace(/[^A-Za-z0-9._-]/g, '-').slice(0, 40)}-${short}`);
  try {
    // -q, so the error's first line is git's reason rather than "Preparing worktree".
    await git(repo.top, ['worktree', 'add', '-q', path, branch], ADD_MS);
  } catch (e) {
    // git can fail after registering the worktree (a failing post-checkout hook); remove it so the branch is free again.
    const listed = await git(repo.top, ['worktree', 'list', '--porcelain', '-z']).catch(() => '');
    if (listed.split('\0').includes(`worktree ${path}`)) {
      await removeWorktree({ path, repo: repo.top, branch }).catch((err) => console.log(`worktree: could not undo ${path}: ${errText(err)}`));
    }
    throw new Error(`git worktree add failed: ${errText(e)}`);
  }
  const inner = repo.sub ? join(path, repo.sub) : path;
  return { worktree: { path, repo: repo.top, branch, sourceCwd }, cwd: (await isDir(inner)) ? inner : path };
}

// Persisted ancestors keep grouping stable after an intermediate session closes.
export function sourceFolder(cwd: string, worktrees: ReadonlyMap<string, Worktree>) {
  let folder = cwd;
  let root = folder;
  while (root !== dirname(root)) {
    const parent = worktrees.get(root);
    if (parent) {
      folder = parent.sourceCwd ?? join(parent.repo, relative(parent.path, folder));
      root = folder;
    } else root = dirname(root);
  }
  return folder;
}

// Older records lack the original spelling, but their checkout-relative subfolder is recoverable.
export function worktreeSource(w: Worktree, cwd: string, worktrees: ReadonlyMap<string, Worktree>) {
  return sourceFolder(w.sourceCwd ?? join(w.repo, relative(w.path, cwd)), worktrees);
}

// A readable pair path can be reused, so also match the original branch.
async function managed({ path, repo, branch }: Worktree) {
  const [base, real] = await Promise.all([realpath(WORKTREES).catch(() => null), realpath(path).catch(() => null)]);
  if (!real) return false;
  if (base && dirname(real) === base) return true;
  return real === path && dirname(real) === repo + '-worktrees' && /^tarcsweb\/branch-[a-f0-9]{8}$/.test(branch)
    && await git(path, ['branch', '--show-current']).catch(() => '') === branch;
}

// Why the worktree cannot be removed, or null when it can.
export async function blockedRemove(w: Worktree): Promise<string | null> {
  if (!(await isDir(w.path))) return null;
  if (!(await managed(w))) return `${w.path} is not a worktree tarcsweb made, so it stays.`;
  try {
    if (await git(w.path, ['status', '--porcelain'])) return `${w.path} has uncommitted changes, so it stays.`;
  } catch (e) {
    return `Could not check ${w.path}: ${errText(e)}`;
  }
  return null;
}

// Without --force, git itself also refuses a dirty worktree. The branch stays, since it may hold commits.
export async function removeWorktree(w: Worktree) {
  const why = await blockedRemove(w);
  if (why) throw new Error(why);
  if (!(await isDir(w.path))) return;
  try {
    await git(w.repo, ['worktree', 'remove', w.path]);
  } catch (e) {
    throw new Error(`git worktree remove failed: ${errText(e)}`);
  }
}

// Undo for a worktree made moments ago that nothing used: the fresh branch goes too (-d, so only if it has no new commits).
export async function dropFreshWorktree(w: Worktree) {
  await removeWorktree(w);
  await git(w.repo, ['branch', '-d', w.branch]).catch(() => {});
}
