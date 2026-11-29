import { git } from './exec.ts';

// Local git facts for the GitHub pane; every call runs in the repo's top folder.
export type GitHubRemote = { remote: string; owner: string; name: string; url: string };
// upstreamRemote/upstreamBranch come from the branch's config, so they stay set when the remote branch is gone.
export type LocalFacts = {
  branch: string | null; upstream: string | null; upstreamRemote: string | null; upstreamBranch: string | null; ahead: number; behind: number;
  github: GitHubRemote | null; remotes: GitHubRemote[]; defaultBranch: string | null;
};
export type LocalBranch = { name: string; updatedAt: string | null };

// Branch rows sent at most; counts still cover every branch.
export const BRANCHES_MAX = 200;

const GITHUB_URL = /^(?:https?:\/\/(?:[^@/]+@)?github\.com\/|(?:ssh:\/\/)?git@github\.com[:/])([\w.-]+)\/([\w.-]+?)(?:\.git)?\/?$/i;

export function parseGitHub(remote: string, url: string): GitHubRemote | null {
  const m = GITHUB_URL.exec(url.trim());
  return m ? { remote, owner: m[1], name: m[2], url: `https://github.com/${m[1]}/${m[2]}` } : null;
}

const gitHubRemotes = (config: string) =>
  config.split('\n').flatMap((l) => {
    const m = /^remote\.(.+)\.url (.+)$/.exec(l);
    const r = m && parseGitHub(m[1], m[2]);
    return r ? [r] : [];
  });

export async function localFacts(root: string): Promise<LocalFacts> {
  const [head, up, config] = await Promise.all([
    git(root, ['symbolic-ref', '--short', '-q', 'HEAD']),
    git(root, ['rev-parse', '--abbrev-ref', '--symbolic-full-name', '@{u}']),
    git(root, ['config', '--get-regexp', '^remote\\..*\\.url$']),
  ]);
  const branch = (head.ok && head.out.trim()) || null;
  const upstream = (branch && up.ok && up.out.trim()) || null;
  const remotes = config.ok ? gitHubRemotes(config.out) : [];
  // origin wins when it points at GitHub; otherwise the first GitHub remote.
  const github = remotes.find((r) => r.remote === 'origin') ?? remotes[0] ?? null;
  const [counts, originHead, tracking] = await Promise.all([
    upstream ? git(root, ['rev-list', '--left-right', '--count', '@{u}...HEAD']) : null,
    github ? git(root, ['symbolic-ref', '--short', '-q', `refs/remotes/${github.remote}/HEAD`]) : null,
    branch ? git(root, ['for-each-ref', '--format=%(refname)%00%(upstream:remotename)%00%(upstream:remoteref)', `refs/heads/${branch}`]) : null,
  ]);
  const [behind, ahead] = counts?.ok ? counts.out.trim().split(/\s+/).map(Number) : [0, 0];
  const prefix = `${github?.remote}/`;
  const defaultBranch = originHead?.ok && originHead.out.startsWith(prefix) ? originHead.out.trim().slice(prefix.length) : null;
  // for-each-ref also matches refs below the name (feat matches feat/x), so the exact ref is picked.
  const row = tracking?.ok ? tracking.out.split('\n').map((l) => l.split('\u0000')).find((f) => f[0] === `refs/heads/${branch}`) : undefined;
  const upstreamRemote = row?.[1] || null;
  const upstreamBranch = row?.[2]?.startsWith('refs/heads/') ? row[2].slice(11) : null;
  return { branch, upstream, upstreamRemote, upstreamBranch, ahead: ahead || 0, behind: behind || 0, github, remotes, defaultBranch };
}

// The GitHub repo and branch the current branch tracks; null without a GitHub upstream.
export function trackedHead(local: LocalFacts) {
  const r = local.remotes.find((x) => x.remote === local.upstreamRemote);
  return r && local.upstreamBranch ? { owner: r.owner, name: r.name, branch: local.upstreamBranch } : null;
}

// Changed files counted fresh for a guard, untracked included; null when git cannot tell.
export async function changedCount(root: string) {
  const r = await git(root, ['status', '--porcelain', '-z', '--untracked-files=normal']);
  if (!r.ok) return null;
  const parts = r.out.split('\u0000');
  let n = 0;
  for (let i = 0; i < parts.length; i++) {
    if (parts[i].length < 4) continue;
    n++;
    // A rename or copy is followed by its old path.
    if (parts[i][0] === 'R' || parts[i][0] === 'C') i++;
  }
  return n;
}

// Local branches, newest commit first.
export async function localBranches(root: string): Promise<LocalBranch[]> {
  const r = await git(root, ['for-each-ref', '--sort=-committerdate', '--format=%(refname:short)%00%(committerdate:iso-strict)', 'refs/heads']);
  if (!r.ok) return [];
  return r.out.split('\n').filter(Boolean).map((l) => {
    const [name, at] = l.split('\u0000');
    return { name, updatedAt: at || null };
  });
}

// Branch name to the folder of the worktree that has it checked out.
export async function worktreeBranches(root: string) {
  const map = new Map<string, string>();
  const r = await git(root, ['worktree', 'list', '--porcelain', '-z']);
  if (!r.ok) return map;
  let path = '';
  for (const f of r.out.split('\u0000')) {
    if (f.startsWith('worktree ')) path = f.slice(9);
    else if (f.startsWith('branch refs/heads/')) map.set(f.slice(18), path);
  }
  return map;
}

// check-ref-format --branch also expands @{-1}, so the name must come back unchanged.
export async function validBranchName(root: string, name: string) {
  if (!name || name.startsWith('-') || name.length > 250) return false;
  const r = await git(root, ['check-ref-format', '--branch', name]);
  return r.ok && r.out.trim() === name;
}
