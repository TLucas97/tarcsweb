import { realpath } from 'node:fs/promises';
import { tr } from '../i18n.ts';
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { diffHunks } from '../changes.ts';
import { repoRoot } from '../changes/git.ts';
import type { DiffLine, FileDiff, GhDiffSpec } from '../protocol.ts';
import { git } from './exec.ts';

// One file's diff for the pane's full-screen Changes view, in the FileDiff shape the app's diff viewer draws.
// Rows and line length are capped like the change cards' diffs.
const ROWS_MAX = 20_000;
const LINE_MAX = 2000;
const PATH_MAX = 4096;
const OUTSIDE = 'That path is not inside this repository.';

type Answer = { diff: FileDiff | null; error?: string };

// Paths come from the client: relative, inside the repo, never read as an option.
function safePath(root: string, p: string | undefined) {
  if (p === undefined) return true;
  if (!p || p.length > PATH_MAX || p.includes('\0') || p.startsWith('-') || isAbsolute(p) || p.split('/').includes('..')) return false;
  const rel = relative(root, resolve(root, p));
  return !!rel && !rel.startsWith('..') && !isAbsolute(rel);
}

// The path's real location, through any symlinked folder or file; a missing tail (a deleted file) keeps its name.
async function realOf(abs: string): Promise<string> {
  try {
    return await realpath(abs);
  } catch {
    const up = dirname(abs);
    return up === abs ? abs : join(await realOf(up), basename(abs));
  }
}

// Working-tree reads must not follow a symlink out of the repo; commit diffs come from git objects only.
async function staysInside(root: string, paths: (string | undefined)[]) {
  const top = await realOf(root);
  for (const p of paths) {
    if (p === undefined) continue;
    const real = await realOf(resolve(root, p.replace(/\/$/, '')));
    if (real !== top && !real.startsWith(top + sep)) return false;
  }
  return true;
}

// --literal-pathspecs: '*', '?', '[' and ':(…)' in a file name are that name, not a pattern.
const ARGS = ['--no-color', '--no-ext-diff', '-U3'];

function command(spec: GhDiffSpec, commit: string): string[] {
  const paths = spec.oldPath ? [spec.oldPath, spec.path] : [spec.path];
  switch (spec.side) {
    case 'work':
      return ['--literal-pathspecs', 'diff', ...ARGS, '--', spec.path];
    case 'staged':
      return ['--literal-pathspecs', 'diff', '--cached', ...ARGS, '--find-renames', '--', ...paths];
    // --no-index against /dev/null gives the whole file as added, and git itself spots binary files.
    case 'untracked':
      return ['diff', '--no-index', ...ARGS, '--', '/dev/null', spec.path];
    case 'commit':
      return ['--literal-pathspecs', 'show', '--format=', ...ARGS, '--find-renames', '--diff-merges=first-parent', commit, '--', ...paths];
  }
}

// A rename's old path can be a folder in the same diff, which pulls other files in; keep the sections about this file.
function ownSections(out: string, names: string[]) {
  const parts = out.split(/^(?=diff --git )/m).filter((s) => s.startsWith('diff --git '));
  if (parts.length < 2) return out;
  const marks = names.flatMap((n) => [`--- a/${n}`, `+++ b/${n}`, `rename from ${n}`, `rename to ${n}`, `diff --git a/${n} b/${n}`]);
  const kept = parts.filter((s) => s.split('\n').some((l) => marks.includes(l)));
  return kept.length ? kept.join('') : out;
}

export async function repoDiff(cwd: string, spec: GhDiffSpec): Promise<Answer> {
  const root = await repoRoot(cwd);
  if (!root) return { diff: null, error: tr('This folder is not a git repository.') };
  if (!safePath(root, spec.path) || !safePath(root, spec.oldPath)) return { diff: null, error: OUTSIDE };
  let commit = '';
  if (spec.side === 'commit') {
    // ^{commit} refuses a tree, blob or tag that does not point at a commit.
    const r = /^[0-9a-f]{7,64}$/.test(spec.sha) ? await git(root, ['rev-parse', '--verify', '-q', `${spec.sha}^{commit}`]) : null;
    commit = r?.ok ? r.out.trim() : '';
    if (!commit) return { diff: null, error: tr('That is not a commit.') };
  } else if (!(await staysInside(root, [spec.path, spec.oldPath]))) return { diff: null, error: OUTSIDE };
  const base = { path: spec.path, created: spec.side === 'untracked', hunks: [], truncated: false, add: 0, rm: 0 };
  if (spec.path.endsWith('/')) return { diff: { ...base, note: 'A new folder git does not track yet. Its files are not listed one by one.' } };
  const r = await git(root, command(spec, commit));
  // --no-index exits 1 when the files differ; an output cut at the buffer cap or the time limit still has whole hunks first.
  const cut = r.overflow || (r.timedOut && !!r.out);
  const finished = r.ok || (spec.side === 'untracked' && r.exit === 1);
  if (!finished && !cut) return { diff: null, error: r.timedOut ? tr('The diff took too long and was stopped.') : tr('Could not read this diff.') };
  const out = spec.side === 'staged' || spec.side === 'commit' ? ownSections(r.out, spec.oldPath ? [spec.path, spec.oldPath] : [spec.path]) : r.out;
  const hunks = diffHunks(out);
  if (!hunks.length) {
    const note = /^Binary files /m.test(out) ? 'Binary file' : /^@@@ /m.test(out) ? 'This file has merge conflicts. Open it to resolve them.'
      : /^rename from /m.test(out) ? 'Renamed with no line changes' : cut ? 'This diff is too long to show' : 'No line changes';
    return { diff: { ...base, note } };
  }
  // A cut output can end mid-hunk, so its last hunk is dropped rather than shown as whole.
  if (cut && hunks.length > 1) hunks.pop();
  let left = ROWS_MAX;
  let add = 0;
  let rm = 0;
  let truncated = cut;
  const shown: FileDiff['hunks'] = [];
  for (const h of hunks) {
    if (left <= 0) {
      truncated = true;
      break;
    }
    const all = h.lines.filter((l) => l[0] !== '\\');
    const lines = all.slice(0, left).map((l): DiffLine => {
      const t = l.slice(1);
      return [l[0] as DiffLine[0], t.length > LINE_MAX ? `${t.slice(0, LINE_MAX)}…` : t];
    });
    for (const [k] of lines) {
      if (k === '+') add++;
      else if (k === '-') rm++;
    }
    left -= lines.length;
    shown.push({ a: h.oldStart, b: h.newStart, lines });
    if (lines.length < all.length) truncated = true;
  }
  return { diff: { ...base, note: null, hunks: shown, truncated, add, rm } };
}
