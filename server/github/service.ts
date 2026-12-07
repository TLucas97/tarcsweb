import { realpath } from 'node:fs/promises';
import { tr } from '../i18n.ts';
import { relative, resolve } from 'node:path';
import { repoRoot } from '../changes/git.ts';
import type { GhAction, GhList, GhState } from '../protocol.ts';
import { failText, gh, git, NETWORK_MS, WRITE_MS, type Run } from './exec.ts';
import { BRANCHES_MAX, changedCount, localBranches, localFacts, trackedHead, validBranchName, worktreeBranches, type LocalFacts } from './local.ts';
import { ghAuth, listIssues, listPrs, repoRemote, type GhAuth, type Head } from './remote.ts';
import { repoChanges } from './changes.ts';

// Server side of the side card's GitHub pane: state, lists and actions for a session's folder. The server is the
// authority on every guard; the UI only mirrors them.
const STATE_TTL_MS = 15_000;
const LIST_TTL_MS = 60_000;
const AUTH_TTL_MS = 60_000;
const CHANGES_TTL_MS = 5000;
// Repo roots kept per cache; lists hold three kinds per root.
const CACHE_MAX = 50;

type RepoState = Omit<GhState, 'busy'>;
type ListAnswer = GhList | { kind: GhList['kind']; error: string };
type Outcome = { error: string | null; url?: string; opened?: string };
// Why the tree must not change now (a turn, agents, another session in the checkout), or null.
export type Busy = () => Promise<string | null>;
// Opens a new tab in its own worktree on that free local branch; resolves to the tab id.
export type Opener = (branch: string) => Promise<string>;
// Kinds that leave this checkout's tree alone, so they run while work is going on.
const TREE_FREE: GhAction['kind'][] = ['fetch', 'open-branch', 'open-pr', 'delete-branch'];
// Kinds that never pass a remote name to git.
const NO_REMOTE_KINDS: GhAction['kind'][] = ['checkout', 'create-branch', 'open-branch', 'delete-branch'];

// Callers share the lookup in flight; the oldest key goes first once the cap is hit. A fresh request joins a fresh
// lookup still running when nothing changed the repo since it started (same tag).
class TtlCache<T> {
  private map = new Map<string, { at: number; v: Promise<T>; tag: number; fresh: boolean; live: boolean }>();
  private ttl: number;
  private max: number;
  constructor(ttl: number, max: number) {
    this.ttl = ttl;
    this.max = max;
  }

  get(key: string, make: () => Promise<T>, fresh = false, tag = 0) {
    const hit = this.map.get(key);
    if (hit && (fresh ? hit.fresh && hit.live && hit.tag === tag : Date.now() - hit.at < this.ttl)) return hit.v;
    this.map.delete(key);
    if (this.map.size >= this.max) this.map.delete(this.map.keys().next().value!);
    const entry = { at: Date.now(), v: make(), tag, fresh, live: true };
    const settle = () => void (entry.live = false);
    entry.v.then(settle, settle);
    this.map.set(key, entry);
    return entry.v;
  }

  peek(key: string) {
    const hit = this.map.get(key);
    return hit && Date.now() - hit.at < this.ttl ? hit.v : null;
  }

  drop(key: string) {
    this.map.delete(key);
  }
}

const AUTH_ERROR: Record<Exclude<GhAuth, 'ok'>, () => string> = { missing: () => tr('gh is not installed.'), 'logged-out': () => tr('gh is logged out. Run gh auth login in a terminal.') };
// Kinds held in the lists cache; 'changes' has its own shorter one.
const KINDS: GhList['kind'][] = ['prs', 'issues', 'branches'];
const DETACHED = () => tr('HEAD is detached. Check out a branch first.');
const NO_REMOTE = () => tr('This repo has no GitHub remote.');
const NOT_GIT = () => tr('This folder is not a git repository.');
const BAD_NAME = () => tr('That is not a valid branch name.');
const NO_UPSTREAM = () => tr('This branch has no upstream yet. Push it first.');

const sameRepo = (a: { owner: string; name: string }, b: { owner: string; name: string }) =>
  a.owner.toLowerCase() === b.owner.toLowerCase() && a.name.toLowerCase() === b.name.toLowerCase();

// The tracked GitHub branch; an untracked branch is looked up under its own name in the base repo.
function headOf(local: LocalFacts): Head | null {
  if (!local.branch || !local.github) return null;
  return trackedHead(local) ?? (local.upstreamRemote ? null : { owner: local.github.owner, name: local.github.name, branch: local.branch });
}

// A remote name is passed to git as an argument, so one that reads as an option is refused.
const badRemote = (local: LocalFacts) => [local.github?.remote, local.upstreamRemote].some((r) => r?.startsWith('-'));

// at is when the read started, so the client can drop a state older than one it already has.
export function emptyState(gh: GhAuth, at: number, error?: string): RepoState {
  return {
    gh, repo: null, remote: null, root: null, branch: null, defaultBranch: null, upstream: null, upstreamRemote: null, ahead: 0, behind: 0,
    dirty: 0, pr: null, counts: { prs: 0, issues: 0, branches: 0 }, at, ...(error ? { error } : {}),
  };
}

// The repo top folder spelled through the session's own path, so a folder reached by a symlink still contains it textually.
async function rootFor(cwd: string, root: string) {
  const [realCwd, realRoot] = await Promise.all([realpath(cwd), realpath(root)]);
  return resolve(cwd, relative(realCwd, realRoot));
}

export class GitHubService {
  private auth: { at: number; v: Promise<GhAuth> } | null = null;
  private states = new TtlCache<RepoState>(STATE_TTL_MS, CACHE_MAX);
  private lists = new TtlCache<ListAnswer>(LIST_TTL_MS, CACHE_MAX * KINDS.length);
  // The working tree moves while the agent edits, so its list lives much shorter than the GitHub ones.
  private changes = new TtlCache<ListAnswer>(CHANGES_TTL_MS, CACHE_MAX);
  private localReads = new Map<string, Promise<LocalFacts>>();
  // Bumped after every action, so a fresh state never joins a build that started before the action ran.
  private epoch = 0;

  // gh login is per machine, not per repo.
  private ghAuth(cwd: string, fresh = false) {
    if (!this.auth || fresh || Date.now() - this.auth.at >= AUTH_TTL_MS) this.auth = { at: Date.now(), v: ghAuth(cwd) };
    return this.auth.v;
  }

  private readLocal(root: string) {
    const pending = this.localReads.get(root);
    if (pending) return pending;
    const read = localFacts(root).finally(() => this.localReads.delete(root));
    this.localReads.set(root, read);
    return read;
  }

  // fresh rebuilds the root's state and drops its lists; freshAuth also re-checks the gh login (a retry after gh auth login).
  async state(cwd: string, busy: boolean, fresh = false, freshAuth = fresh): Promise<GhState> {
    const at = Date.now();
    try {
      const root = await repoRoot(cwd);
      if (!root) return { ...emptyState(await this.ghAuth(cwd, freshAuth), at), busy };
      if (fresh) {
        for (const k of KINDS) this.lists.drop(`${root}\0${k}`);
        this.changes.drop(root);
      }
      // build() picks up this new lookup, so it runs alongside the git calls.
      if (freshAuth) void this.ghAuth(root, true);
      const [state, shown] = await Promise.all([this.states.get(root, () => this.build(root, fresh), fresh, this.epoch), rootFor(cwd, root)]);
      return { ...state, root: shown, busy };
    } catch (err) {
      console.error('gh state failed:', err);
      return { ...emptyState('ok', at, 'Could not read this repo.'), busy };
    }
  }

  private async build(root: string, fresh = false): Promise<RepoState> {
    const at = Date.now();
    const [auth, local, files, branches] = await Promise.all([
      this.ghAuth(root), fresh ? localFacts(root) : this.readLocal(root), changedCount(root), localBranches(root),
    ]);
    const gr = local.github;
    const base: RepoState = {
      gh: auth, repo: gr && { owner: gr.owner, name: gr.name, url: gr.url }, remote: gr?.remote ?? null, root,
      branch: local.branch, defaultBranch: local.defaultBranch, upstream: local.upstream, upstreamRemote: local.upstreamRemote,
      ahead: local.ahead, behind: local.behind, dirty: files ?? 0, pr: null, counts: { prs: 0, issues: 0, branches: branches.length }, at,
    };
    if (auth !== 'ok' || !gr) return base;
    const r = await repoRemote(root, gr.owner, gr.name, headOf(local));
    if (!r.ok) return { ...base, error: r.error };
    const { url, defaultBranch, pr, prs, issues } = r.value;
    return { ...base, repo: { owner: gr.owner, name: gr.name, url }, defaultBranch: defaultBranch ?? base.defaultBranch, pr, counts: { ...base.counts, prs, issues } };
  }

  async list(cwd: string, kind: GhList['kind']): Promise<ListAnswer> {
    try {
      const root = await repoRoot(cwd);
      if (!root) return { kind, error: NOT_GIT() };
      if (kind === 'changes') return await this.changes.get(root, () => this.buildChanges(root));
      return await this.lists.get(`${root}\0${kind}`, () => this.buildList(root, kind));
    } catch (err) {
      console.error('gh list failed:', err);
      return { kind, error: tr('Could not load this list.') };
    }
  }

  // Local git only, so it works without gh or a GitHub remote.
  private async buildChanges(root: string): Promise<ListAnswer> {
    const items = await repoChanges(root, await this.readLocal(root));
    return items ? { kind: 'changes', items } : { kind: 'changes', error: tr('Could not read the changed files.') };
  }

  private async buildList(root: string, kind: Exclude<GhList['kind'], 'changes'>): Promise<ListAnswer> {
    if (kind === 'branches') {
      const [branches, held, local, state] = await Promise.all([localBranches(root), worktreeBranches(root), localFacts(root), this.states.peek(root)]);
      const defaultBranch = state?.defaultBranch ?? local.defaultBranch;
      const items = branches.slice(0, BRANCHES_MAX).map((b) => {
        const where = held.get(b.name);
        return { name: b.name, current: b.name === local.branch, isDefault: b.name === defaultBranch, worktree: where && where !== root ? where : null, updatedAt: b.updatedAt };
      });
      return { kind, items };
    }
    const state = await this.states.get(root, () => this.build(root));
    if (state.gh !== 'ok') return { kind, error: AUTH_ERROR[state.gh]() };
    if (!state.repo) return { kind, error: NO_REMOTE() };
    if (kind === 'prs') {
      const r = await listPrs(root, state.repo.owner, state.repo.name, headOf(await localFacts(root)));
      return r.ok ? { kind, items: r.value } : { kind, error: r.error };
    }
    const r = await listIssues(root, state.repo.owner, state.repo.name);
    return r.ok ? { kind, items: r.value } : { kind, error: r.error };
  }

  // Every action answers with the state read after it, whether it ran, failed or was refused. busy is read again
  // right before each command that changes the tree or a branch, since work can start while git or gh runs.
  async action(cwd: string, busy: Busy, action: GhAction, open: Opener): Promise<Outcome & { state: GhState }> {
    let out: Outcome;
    try {
      const root = await repoRoot(cwd);
      out = root ? await this.perform(root, busy, action, open) : { error: NOT_GIT() };
    } catch (err) {
      console.error('gh action failed:', err);
      out = { error: tr('The action failed unexpectedly.') };
    }
    this.epoch++;
    return { ...out, state: await this.state(cwd, !!(await busy()), true, false) };
  }

  private async write(busy: Busy, what: string, cmd: () => Promise<Run>): Promise<Outcome> {
    const why = await busy();
    return why ? { error: why } : this.ran(await cmd(), what);
  }

  private async perform(root: string, busy: Busy, a: GhAction, open: Opener): Promise<Outcome> {
    if (!TREE_FREE.includes(a.kind)) {
      const why = await busy();
      if (why) return { error: why };
    }
    const local = await localFacts(root);
    if (!NO_REMOTE_KINDS.includes(a.kind) && badRemote(local)) return { error: tr('A remote name starts with "-". Rename it in a terminal.') };
    switch (a.kind) {
      case 'fetch':
        return this.fetch(root, local);
      case 'pull':
        return this.pull(root, local, busy);
      case 'push':
        return this.push(root, local, busy);
      // --no-overwrite-ignore: git switch would otherwise replace ignored local files the other branch tracks.
      case 'checkout': {
        if (!(await validBranchName(root, a.branch))) return { error: BAD_NAME() };
        if (a.branch === local.branch) return { error: null };
        const why = await this.blocked(root, a.branch);
        return why ? { error: why } : this.write(busy, tr('Checkout'), () => git(root, ['switch', '--no-overwrite-ignore', a.branch], WRITE_MS));
      }
      case 'create-branch':
        if (!(await validBranchName(root, a.branch))) return { error: BAD_NAME() };
        return this.write(busy, tr('Creating the branch'), () => git(root, ['switch', '--no-overwrite-ignore', '-c', a.branch], WRITE_MS));
      case 'checkout-pr':
        return this.checkoutPr(root, local, a.number, busy);
      case 'create-pr':
        return this.createPr(root, local, a.draft, busy);
      case 'open-branch':
        if (!(await validBranchName(root, a.branch))) return { error: BAD_NAME() };
        // Without this, git worktree add would turn an unknown name into a new branch or a detached HEAD.
        if (!(await this.hasBranch(root, a.branch))) return { error: tr('No branch with this name.') };
        return this.openIn(root, a.branch, open);
      case 'open-pr':
        return this.openPr(root, local, a.number, open);
      case 'delete-branch':
        return this.deleteBranch(root, local, a.branch);
    }
  }

  private ran(r: Run, what: string): Outcome {
    return { error: r.ok ? null : failText(r, what) };
  }

  // Explicit refspecs into refs/remotes only. --refmap= stops git from also applying the configured remote.*.fetch
  // (a +refs/*:refs/* there would move or prune local branches).
  private async fetch(root: string, local: LocalFacts): Promise<Outcome> {
    const remotes = [...new Set([local.github?.remote, local.upstreamRemote].filter((r): r is string => !!r && r !== '.'))];
    if (!remotes.length) return { error: tr('This repo has no remote to fetch from.') };
    for (const r of remotes) {
      const out = this.ran(await git(root, ['fetch', '--refmap=', '--no-recurse-submodules', '--prune', r, `+refs/heads/*:refs/remotes/${r}/*`], NETWORK_MS), tr('Fetch'));
      if (out.error) return out;
    }
    return { error: null };
  }

  // A fetch of the upstream branch into its tracking ref, then a fast-forward merge; never a bare git pull.
  private async pull(root: string, local: LocalFacts, busy: Busy): Promise<Outcome> {
    if (!local.branch) return { error: DETACHED() };
    const { upstreamRemote: r, upstreamBranch: b } = local;
    if (!r || r === '.' || !b) return { error: NO_UPSTREAM() };
    const tracking = `refs/remotes/${r}/${b}`;
    const fetched = this.ran(await git(root, ['fetch', '--refmap=', '--no-recurse-submodules', '--no-tags', r, `+refs/heads/${b}:${tracking}`], NETWORK_MS), tr('Pull'));
    if (fetched.error) return fetched;
    // Another session may have switched branches while the fetch ran; merging then would move the wrong branch.
    const head = await git(root, ['symbolic-ref', '--short', '-q', 'HEAD']);
    if (!head.ok || head.out.trim() !== local.branch) return { error: tr('The branch changed during the pull. Try again.') };
    return this.write(busy, tr('Pull'), () => git(root, ['merge', '--ff-only', '--no-overwrite-ignore', tracking], WRITE_MS));
  }

  // Explicit remote and refspec, so remote.<name>.mirror or a forcing remote.<name>.push never applies. Never forced.
  private async push(root: string, local: LocalFacts, busy: Busy): Promise<Outcome> {
    if (!local.branch) return { error: DETACHED() };
    if (local.upstreamRemote === '.') return { error: tr('This branch tracks a local branch. Push it in a terminal.') };
    if (local.upstreamRemote) {
      if (!local.upstreamBranch) return { error: tr('This branch tracks something that is not a branch. Push it in a terminal.') };
      const ref = `HEAD:refs/heads/${local.upstreamBranch}`;
      return this.write(busy, tr('Push'), () => git(root, ['push', local.upstreamRemote!, ref], NETWORK_MS));
    }
    if (!local.github) return { error: NO_REMOTE() };
    const remote = local.github.remote;
    return this.write(busy, tr('Push'), () => git(root, ['push', '-u', remote, `HEAD:refs/heads/${local.branch}`], NETWORK_MS));
  }

  // The PR head goes into its own new branch pr/<n> (no upstream: a fork's head is not pushable from here), then a
  // switch. gh pr checkout is not used: it can fast-forward a same-named branch and overwrite ignored files.
  private async checkoutPr(root: string, local: LocalFacts, n: number, busy: Busy): Promise<Outcome> {
    if (!local.github) return { error: NO_REMOTE() };
    const name = `pr/${n}`;
    if (local.branch === name) return { error: null };
    if (await this.hasBranch(root, name)) return { error: tr('A branch named {name} already exists. Switch to it from Branches.', { name }) };
    const dirty = await this.dirtyText(root);
    if (dirty) return { error: dirty };
    const remote = local.github.remote;
    const fetched = await this.write(busy, tr('Fetching PR #{n}', { n }), () => this.fetchPr(root, remote, n));
    if (fetched.error) return fetched;
    const sha = (await git(root, ['rev-parse', '--verify', '-q', `refs/heads/${name}`])).out.trim();
    const switched = await this.write(busy, tr('Checking out PR #{n}', { n }), () => git(root, ['switch', '--no-overwrite-ignore', name], WRITE_MS));
    // Drop the branch just made, so a retry does not trip on it; update-ref only deletes it if it still points there.
    if (switched.error && sha) await git(root, ['update-ref', '-d', `refs/heads/${name}`, sha]);
    return switched;
  }

  // The PR head into local branch pr/<n>, with no switch; an existing pr/<n> only fast-forwards (no '+').
  private fetchPr(root: string, remote: string, n: number) {
    return git(root, ['fetch', '--refmap=', '--no-recurse-submodules', '--no-tags', remote, `refs/pull/${n}/head:refs/heads/pr/${n}`], NETWORK_MS);
  }

  private async hasBranch(root: string, name: string) {
    return (await git(root, ['show-ref', '--verify', '--quiet', `refs/heads/${name}`])).ok;
  }

  // The fetch also updates a pr/<n> left by an earlier open; without '+' git only fast-forwards it.
  private async openPr(root: string, local: LocalFacts, n: number, open: Opener): Promise<Outcome> {
    if (!local.github) return { error: NO_REMOTE() };
    const name = `pr/${n}`;
    const where = (await worktreeBranches(root)).get(name);
    if (where) return { error: tr('This branch is already open in {where}.', { where }) };
    const r = await this.fetchPr(root, local.github.remote, n);
    if (!r.ok && /\(non-fast-forward\)/.test(r.err)) return { error: tr('{name} has commits that are not in the pull request. Open it from Branches, or delete it first.', { name }) };
    const fetched = this.ran(r, tr('Fetching PR #{n}', { n }));
    return fetched.error ? fetched : this.openIn(root, name, open);
  }

  // A branch held by any worktree (this checkout included) is named here; git's own refusal covers a race.
  private async openIn(root: string, branch: string, open: Opener): Promise<Outcome> {
    const where = (await worktreeBranches(root)).get(branch);
    if (where) return { error: tr('This branch is already open in {where}.', { where }) };
    try {
      return { error: null, opened: await open(branch) };
    } catch (err) {
      return { error: err instanceof Error ? err.message : String(err) };
    }
  }

  // git branch -d only, never forced: git itself refuses an unmerged branch.
  private async deleteBranch(root: string, local: LocalFacts, branch: string): Promise<Outcome> {
    if (!(await validBranchName(root, branch))) return { error: BAD_NAME() };
    if (branch === local.branch) return { error: tr('This is the current branch. Switch to another branch first.') };
    if (branch === (await this.defaultBranch(root, local))) return { error: tr('This is the default branch, so it cannot be deleted here.') };
    const where = (await worktreeBranches(root)).get(branch);
    if (where) return { error: tr('This branch is checked out in {where}.', { where }) };
    return this.ran(await git(root, ['branch', '-d', '--', branch]), tr('Deleting the branch'));
  }

  // GitHub's answer when the state has one, else the remote's HEAD; a stale state is rebuilt so the guard never skips it.
  private async defaultBranch(root: string, local: LocalFacts) {
    return (await this.states.get(root, () => this.build(root, true))).defaultBranch ?? local.defaultBranch;
  }

  // The --head gh pr create needs: where the branch lives, as owner:branch when that is not the base repo.
  private prHeadArg(local: LocalFacts): string | Outcome {
    const head = headOf(local);
    if (!head) return { error: tr('This branch tracks a remote that is not on GitHub.') };
    return sameRepo(head, local.github!) ? head.branch : `${head.owner}:${head.branch}`;
  }

  private async createPr(root: string, local: LocalFacts, draft: boolean, busy: Busy): Promise<Outcome> {
    if (!local.branch) return { error: DETACHED() };
    const repo = await this.ghRepo(root, local);
    if (typeof repo !== 'string') return repo;
    if (local.branch === (await this.defaultBranch(root, local))) return { error: tr('This is the default branch. Create a branch for the pull request first.') };
    // Checked before pushing, so a branch that tracks a non-GitHub remote is not pushed for nothing.
    const head = this.prHeadArg(local);
    if (typeof head !== 'string') return head;
    if (!local.upstream || local.ahead > 0) {
      const pushed = await this.push(root, local, busy);
      if (pushed.error) return pushed;
    }
    const why = await busy();
    if (why) return { error: why };
    const r = await gh(root, ['pr', 'create', '--fill', ...(draft ? ['--draft'] : []), '-R', repo, '--head', head]);
    const url = /https:\/\/github\.com\/\S+?\/pull\/\d+/.exec(`${r.out}\n${r.err}`)?.[0];
    if (r.ok) return url ? { error: null, url } : { error: null };
    const error = /already exists/i.test(r.err) ? tr('A pull request for this branch already exists.') : failText(r, tr('Creating the pull request'));
    return url ? { error, url } : { error };
  }

  // github.com/owner/name for gh -R (the host pinned), or the refusal when gh or the remote is missing.
  private async ghRepo(root: string, local: LocalFacts): Promise<string | Outcome> {
    if (!local.github) return { error: NO_REMOTE() };
    const auth = await this.ghAuth(root);
    if (auth !== 'ok') return { error: AUTH_ERROR[auth]() };
    return `github.com/${local.github.owner}/${local.github.name}`;
  }

  // Read fresh, not from the shared status cache; a failed read refuses.
  private async dirtyText(root: string) {
    const n = await changedCount(root);
    if (n === null) return tr('Could not read the changed files. Try again.');
    return n ? tr(n === 1 ? '{n} changed file. Commit or stash them first.' : '{n} changed files. Commit or stash them first.', { n }) : null;
  }

  // Why switching to branch is refused here: another worktree holds it, or there are uncommitted files.
  private async blocked(root: string, branch: string) {
    const where = (await worktreeBranches(root)).get(branch);
    if (where && where !== root) return tr('{branch} is checked out in {where}.', { branch, where });
    return this.dirtyText(root);
  }
}

export const github = new GitHubService();
