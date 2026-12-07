import type { GhCheck, GhCurrentPr, GhIssueItem, GhPrItem } from '../protocol.ts';
import { tr } from '../i18n.ts';
import { failText, gh, NETWORK_MS } from './exec.ts';

// GitHub facts through the user's own gh login; one GraphQL call per state or list.
export type GhAuth = 'missing' | 'logged-out' | 'ok';
export type RepoRemote = { url: string; defaultBranch: string | null; prs: number; issues: number; pr: GhCurrentPr | null };
// Where a branch lives on GitHub: a fork's branch can share its name with one in the base repo.
export type Head = { owner: string; name: string; branch: string };
type Result<T> = { ok: true; value: T } | { ok: false; error: string };

const sameRepo = (nameWithOwner: string | null | undefined, h: Head) => nameWithOwner?.toLowerCase() === `${h.owner}/${h.name}`.toLowerCase();

const LIST_MAX = 30;
const CHECKS_MAX = 100;

// A failed status that only looks like a network problem keeps 'ok', so the pane shows the real error instead of a login prompt.
export async function ghAuth(cwd: string): Promise<GhAuth> {
  const r = await gh(cwd, ['auth', 'status', '--hostname', 'github.com'], NETWORK_MS);
  if (r.missing) return 'missing';
  if (r.ok) return 'ok';
  return /timeout|could not resolve|dial tcp|network/i.test(r.err + r.out) ? 'ok' : 'logged-out';
}

async function graphql<T>(cwd: string, query: string, vars: Record<string, string>, bools: Record<string, boolean> = {}): Promise<Result<T>> {
  const args = ['api', 'graphql', '--hostname', 'github.com', '-f', `query=${query}`];
  for (const [k, v] of Object.entries(vars)) args.push('-f', `${k}=${v}`);
  for (const [k, v] of Object.entries(bools)) args.push('-F', `${k}=${v}`);
  const r = await gh(cwd, args);
  if (!r.ok) return { ok: false, error: failText(r, tr('Loading from GitHub')) };
  try {
    const body = JSON.parse(r.out) as { data?: T; errors?: { message: string }[] };
    if (!body.data) return { ok: false, error: body.errors?.[0]?.message ?? 'GitHub sent an empty answer.' };
    return { ok: true, value: body.data };
  } catch {
    return { ok: false, error: tr('GitHub sent an answer that could not be read.') };
  }
}

type CheckNode = { __typename: 'CheckRun'; name: string; status: string; conclusion: string | null; detailsUrl: string | null }
  | { __typename: 'StatusContext'; context: string; state: string; targetUrl: string | null };
type PrNode = {
  number: number; title: string; url: string; state: 'OPEN' | 'MERGED' | 'CLOSED'; isDraft: boolean; mergeable: string; reviewDecision: string | null;
  headRepository: { nameWithOwner: string } | null; reviewRequests: { totalCount: number };
  commits: { nodes: { commit: { statusCheckRollup: { contexts: { nodes: CheckNode[] } } | null } }[] };
};

const STATE_QUERY = `query($owner:String!,$name:String!,$branch:String!,$hasBranch:Boolean!){
  repository(owner:$owner,name:$name){
    url defaultBranchRef{name}
    pullRequests(states:OPEN){totalCount}
    issues(states:OPEN){totalCount}
    head: pullRequests(headRefName:$branch,first:5,orderBy:{field:CREATED_AT,direction:DESC}) @include(if:$hasBranch){
      nodes{number title url state isDraft mergeable reviewDecision headRepository{nameWithOwner} reviewRequests{totalCount}
        commits(last:1){nodes{commit{statusCheckRollup{contexts(first:${CHECKS_MAX}){nodes{
          __typename ... on CheckRun{name status conclusion detailsUrl} ... on StatusContext{context state targetUrl}
        }}}}}}}
    }
  }
}`;

const FAILED = new Set(['FAILURE', 'TIMED_OUT', 'CANCELLED', 'ACTION_REQUIRED', 'STARTUP_FAILURE', 'ERROR']);

function check(n: CheckNode): GhCheck {
  if (n.__typename === 'StatusContext') {
    const state = n.state === 'SUCCESS' ? 'pass' : FAILED.has(n.state) ? 'fail' : 'pending';
    return { name: n.context, state, url: n.targetUrl };
  }
  const state = n.status !== 'COMPLETED' ? 'pending' : n.conclusion === 'SUCCESS' ? 'pass' : FAILED.has(n.conclusion ?? '') ? 'fail' : 'skipped';
  return { name: n.name, state, url: n.detailsUrl };
}

const REVIEW = { APPROVED: 'approved', CHANGES_REQUESTED: 'changes', REVIEW_REQUIRED: 'required' } as const;
const MERGEABLE = { MERGEABLE: 'yes', CONFLICTING: 'conflict' } as const;

function currentPr(nodes: PrNode[], head: Head): GhCurrentPr | null {
  // PRs from the repo the branch lives in only; an open one wins over older closed ones.
  const own = nodes.filter((n) => sameRepo(n.headRepository?.nameWithOwner, head));
  const n = own.find((p) => p.state === 'OPEN') ?? own[0];
  if (!n) return null;
  return {
    number: n.number, title: n.title, url: n.url,
    state: n.state === 'OPEN' ? (n.isDraft ? 'draft' : 'open') : n.state === 'MERGED' ? 'merged' : 'closed',
    checks: (n.commits.nodes[0]?.commit.statusCheckRollup?.contexts.nodes ?? []).map(check),
    review: REVIEW[n.reviewDecision as keyof typeof REVIEW] ?? null,
    reviewRequests: n.reviewRequests.totalCount,
    mergeable: MERGEABLE[n.mergeable as keyof typeof MERGEABLE] ?? 'unknown',
  };
}

export async function repoRemote(cwd: string, owner: string, name: string, head: Head | null): Promise<Result<RepoRemote>> {
  type Data = { repository: { url: string; defaultBranchRef: { name: string } | null; pullRequests: { totalCount: number }; issues: { totalCount: number }; head?: { nodes: PrNode[] } } | null };
  const r = await graphql<Data>(cwd, STATE_QUERY, { owner, name, branch: head?.branch ?? '' }, { hasBranch: !!head });
  if (!r.ok) return r;
  const repo = r.value.repository;
  if (!repo) return { ok: false, error: tr('GitHub has no repo {owner}/{name} you can see.', { owner, name }) };
  return {
    ok: true,
    value: {
      url: repo.url, defaultBranch: repo.defaultBranchRef?.name ?? null, prs: repo.pullRequests.totalCount, issues: repo.issues.totalCount,
      pr: head && currentPr(repo.head?.nodes ?? [], head),
    },
  };
}

const ROLLUP = { SUCCESS: 'pass', FAILURE: 'fail', ERROR: 'fail', PENDING: 'pending', EXPECTED: 'pending' } as const;

export async function listPrs(cwd: string, owner: string, name: string, head: Head | null): Promise<Result<GhPrItem[]>> {
  const query = `query($owner:String!,$name:String!){viewer{login}repository(owner:$owner,name:$name){
    pullRequests(states:OPEN,first:${LIST_MAX},orderBy:{field:UPDATED_AT,direction:DESC}){nodes{
      number title url headRefName headRepository{nameWithOwner} isDraft reviewDecision author{login}
      reviewRequests(first:20){nodes{requestedReviewer{... on User{login}}}}
      commits(last:1){nodes{commit{statusCheckRollup{state}}}}
    }}}}`;
  type Node = { number: number; title: string; url: string; headRefName: string; headRepository: { nameWithOwner: string } | null; isDraft: boolean; reviewDecision: string | null; author: { login: string } | null;
    reviewRequests: { nodes: { requestedReviewer: { login?: string } | null }[] }; commits: { nodes: { commit: { statusCheckRollup: { state: string } | null } }[] } };
  const r = await graphql<{ viewer: { login: string }; repository: { pullRequests: { nodes: Node[] } } | null }>(cwd, query, { owner, name });
  if (!r.ok) return r;
  const me = r.value.viewer.login;
  return {
    ok: true,
    value: (r.value.repository?.pullRequests.nodes ?? []).map((n) => {
      const askedMe = n.reviewRequests.nodes.some((q) => q.requestedReviewer?.login === me);
      const decision = n.reviewDecision === 'APPROVED' ? 'approved' : n.reviewDecision === 'CHANGES_REQUESTED' ? 'changes' : null;
      const rollup = n.commits.nodes[0]?.commit.statusCheckRollup?.state;
      return {
        number: n.number, title: n.title, url: n.url, branch: n.headRefName, author: n.author?.login ?? 'ghost', draft: n.isDraft,
        review: askedMe ? 'requested' : decision, checks: rollup ? (ROLLUP[rollup as keyof typeof ROLLUP] ?? null) : null,
        mine: n.author?.login === me, current: !!head && n.headRefName === head.branch && sameRepo(n.headRepository?.nameWithOwner, head),
      };
    }),
  };
}

export async function listIssues(cwd: string, owner: string, name: string): Promise<Result<GhIssueItem[]>> {
  const query = `query($owner:String!,$name:String!){viewer{login}repository(owner:$owner,name:$name){
    issues(states:OPEN,first:${LIST_MAX},orderBy:{field:UPDATED_AT,direction:DESC}){nodes{
      number title url updatedAt labels(first:10){nodes{name}} assignees(first:10){nodes{login}} comments{totalCount}
    }}}}`;
  type Node = { number: number; title: string; url: string; updatedAt: string; labels: { nodes: { name: string }[] }; assignees: { nodes: { login: string }[] }; comments: { totalCount: number } };
  const r = await graphql<{ viewer: { login: string }; repository: { issues: { nodes: Node[] } } | null }>(cwd, query, { owner, name });
  if (!r.ok) return r;
  const me = r.value.viewer.login;
  return {
    ok: true,
    value: (r.value.repository?.issues.nodes ?? []).map((n) => ({
      number: n.number, title: n.title, url: n.url, labels: n.labels.nodes.map((l) => l.name),
      assignedToMe: n.assignees.nodes.some((a) => a.login === me), comments: n.comments.totalCount, updatedAt: n.updatedAt,
    })),
  };
}
