import { tr, trx, locale } from './i18n.ts';
import { lazy, Suspense, useEffect, useEffectEvent, useId, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent, type ReactNode, type RefObject } from 'react';
import type { GhAction, GhBranchItem, GhChanges, GhCommit, GhCurrentPr, GhDiffSpec, GhFileChange, GhIssueItem, GhList, GhPrItem, GhState } from '../../server/protocol.ts';
import { FileIcon, openFile } from './FileTree.tsx';
import { send } from './socket.ts';
import { askGhDiff, putGh, useGh, useStore, type ConfirmAsk, type GhAct, type GhListView } from './store.ts';
import { Check, CopyBtn, ExtIcon, GitBranchIcon, IssueIcon, PrIcon, XIcon, ago, pref, tilde } from './bits.tsx';
import { Led } from './led.tsx';
import { restoreDraft } from './SendToChat.tsx';
import { usePills } from './narrow.ts';
import { setFull, setMin, useSide } from './sideState.ts';
import { useLite } from './perf.ts';
import type { Gaps } from './diffs.ts';

// The app's diff renderer, loaded only when full screen shows a diff.
const DiffBody = lazy(() => import('./DiffViewer.tsx').then((m) => ({ default: m.DiffBody })));

type Kind = GhList['kind'];
// prBranch only names the pull request's branch in the checkout confirm.
type Run = (src: string, action: GhAction, prBranch?: string) => void;

// While a pull request has checks running or Changes is shown, the visible pane reloads at this pace; Lite waits longer.
const POLL_MS = 30_000;
const POLL_LITE_MS = 120_000;
const LIST_NAMES: Record<Kind, string> = { changes: tr("Changes"), prs: tr("Pull requests"), issues: tr("Issues"), branches: tr("Branches") };
// Narrow tabs use these so four of them fit one row.
const SHORT_NAMES: Record<Kind, string> = { changes: tr("Changes"), prs: tr("PRs"), issues: tr("Issues"), branches: tr("Branches") };
// Rows a list draws at most; the server already caps changes at 300.
const ROWS_MAX = 300;
const RUNNING: Record<GhAction['kind'], string> = {
  fetch: tr("Fetching"), pull: tr("Pulling"), push: tr("Pushing"), checkout: tr("Switching"), 'create-branch': tr("Creating branch"), 'checkout-pr': tr("Checking out"), 'create-pr': tr("Creating pull request"),
  'open-branch': tr("Opening"), 'open-pr': tr("Opening"), 'delete-branch': tr("Deleting"),
};
// Actions that leave this session's folder alone, so the agent working does not block them (the server agrees).
const TREE_FREE: GhAction['kind'][] = ['open-branch', 'open-pr', 'delete-branch'];
const BUSY_WHY = tr("Available once the agent finishes");
// A diff answered faster than this keeps the previous one on screen, dimmed; slower ones get a skeleton.
const DIFF_WAIT_MS = 300;
const NO_GAPS: Gaps = [];
const noAt = () => {};

const commitsText = (n: number) => tr(n === 1 ? "{n} commit" : "{n} commits", { n });
const changedFilesText = (n: number) => tr(n === 1 ? "{n} changed file" : "{n} changed files", { n });
const filesText = (n: number) => tr(n === 1 ? "{n} file" : "{n} files", { n });
const num = (n: number) => n.toLocaleString(locale);
// The remote a push goes to: the upstream's, else the GitHub remote the server picked; null means there is none.
// Remote names may contain '/', so the server sends the upstream's remote as its own field.
const remoteOf = (s: GhState) => (s.upstream ? s.upstreamRemote : s.remote);
const onDefault = (s: GhState) => !!s.branch && s.branch === s.defaultBranch;
const canPr = (s: GhState) => s.gh === 'ok' && !!s.repo && !!s.branch && !onDefault(s) && !s.pr && !!remoteOf(s);
const fromRemote = (s: GhState) => (remoteOf(s) ? tr("from {remote}", { remote: remoteOf(s)! }) : undefined);

// The composer gets the prompt as unsent text; narrow, the sheet folds so the box is in view.
function draft(text: string, narrow: boolean) {
  if (restoreDraft({ text, files: [], pastes: [], links: [] }) && narrow) setMin(true);
}

// Mirrors the server's check (git check-ref-format runs there), so a name it would refuse never leaves the pane.
function badBranch(name: string) {
  if (!name || name.length > 250 || name.startsWith('-') || /\s/.test(name)) return tr("Branch names cannot be empty, start with \"-\", contain spaces or be longer than 250 characters.");
  return null;
}

type Primary = { label: string; sub?: string; action: GhAction | null };
// One next step from the state, in the order the spec gives: busy, pull, push or publish, open a PR, fetch.
// Without a GitHub remote only Fetch is offered, and nothing when there is no remote at all.
function primary(s: GhState): Primary | null {
  if (!s.repo) return s.upstream ? { label: tr("Fetch##verb"), sub: fromRemote(s), action: { kind: 'fetch' } } : null;
  if (s.busy) return { label: tr("An agent is working"), sub: tr("Available once it finishes"), action: null };
  if (s.behind > 0) return { label: tr("Pull {commits}", { commits: commitsText(s.behind) }), sub: fromRemote(s), action: { kind: 'pull' } };
  if (s.ahead > 0) return { label: tr("Push {commits}", { commits: commitsText(s.ahead) }), sub: tr("to {remote}", { remote: remoteOf(s) ?? 'null' }), action: { kind: 'push' } };
  if (s.branch && !s.upstream && !onDefault(s) && s.remote) return { label: tr("Publish branch"), sub: tr("to {remote}", { remote: s.remote }), action: { kind: 'push' } };
  if (canPr(s) && s.upstream) return { label: tr("Create pull request"), action: { kind: 'create-pr', draft: false } };
  return { label: tr("Fetch##verb"), sub: fromRemote(s), action: { kind: 'fetch' } };
}

// What the confirm dialog says before an action that changes the repository; Fetch never asks.
// null for anything else means it has no real target (no remote), so it is not sent at all.
type Confirm = Omit<ConfirmAsk, 'run'>;
function confirmFor(a: GhAction, s: GhState, prBranch?: string): Confirm | null {
  const br = s.branch ?? tr("the current commit");
  const remote = remoteOf(s);
  const refused = s.dirty ? tr(s.dirty === 1 ? " {n} changed file is not committed, so it is refused until you commit or stash them." : " {n} changed files are not committed, so it is refused until you commit or stash them.", { n: s.dirty }) : '';
  switch (a.kind) {
    case 'fetch':
      return null;
    case 'pull':
      return s.upstream ? {
        title: s.behind ? tr("Pull {commits} into {branch}?", { commits: commitsText(s.behind), branch: br }) : tr("Pull new commits into {branch}?", { branch: br }), action: tr("Pull##verb"),
        body: tr("Brings the commits from {upstream} into the files in this session's folder.", { upstream: s.upstream ?? 'null' }) + (s.dirty ? tr(s.dirty === 1 ? " You have {n} changed file; git stops if the pull would overwrite one." : " You have {n} changed files; git stops if the pull would overwrite one.", { n: s.dirty }) : ''),
      } : null;
    case 'push':
      if (!remote) return null;
      return s.upstream
        ? { title: tr("Push {commits} to {upstream}?", { commits: commitsText(s.ahead), upstream: s.upstream }), action: tr("Push##verb"), danger: onDefault(s), body: tr("Sends {commits} from {branch} to {remote} on GitHub.", { commits: commitsText(s.ahead), branch: br, remote }) + (onDefault(s) ? tr(" {branch} is the default branch.", { branch: br }) : '') }
        : { title: tr("Publish {branch} to {remote}?", { branch: br, remote }), action: tr("Publish"), body: tr("Creates {branch} on {remote} and sends its commits there, so they show on GitHub.", { branch: br, remote }) };
    case 'checkout':
      return { title: tr("Switch to {branch}?", { branch: a.branch }), action: tr("Switch"), body: tr("Replaces the files in this session's folder with the ones on {branch}.", { branch: a.branch }) + refused };
    case 'checkout-pr':
      return { title: tr("Check out PR #{n}?", { n: a.number }), action: tr("Check out"), body: (prBranch ? tr("Switches this session's folder to {branch}, the pull request's branch, and replaces its files with that branch's.", { branch: prBranch }) : tr("Switches this session's folder to the pull request's branch, and replaces its files with that branch's.")) + refused };
    case 'create-branch':
      return { title: tr("Create branch {branch} from {base}?", { branch: a.branch, base: br }), action: tr("Create branch"), body: tr("Creates {branch} at the current commit and switches this session's folder to it. Changed files stay as they are; nothing goes to GitHub.", { branch: a.branch }) };
    case 'create-pr': {
      const what = tr(a.draft ? "draft pull request" : "pull request");
      if (!remote) return null;
      const pushFirst = !s.upstream || s.ahead > 0 ? tr(" It pushes {branch} to {remote} first.", { branch: br, remote }) : '';
      return { title: tr("Create {what} from {branch} into {base}?", { what, branch: br, base: s.defaultBranch ?? tr("the default branch") }), action: tr("Create {what}", { what }), body: tr("Opens a {what} on GitHub with the commits on {branch}.", { what, branch: br }) + pushFirst };
    }
    case 'open-branch':
      return {
        title: tr("Open {branch} in a new session?", { branch: a.branch }), action: tr("Open##verb"),
        body: tr("Creates a separate folder (a git worktree) on {branch} and opens a new session there. This session's folder does not change. Deleting that session with its worktree removes the folder; the branch stays.", { branch: a.branch }),
      };
    case 'open-pr':
      return {
        title: tr("Open PR #{n} in a new session?", { n: a.number }), action: tr("Open##verb"),
        body: tr("Downloads the pull request into a local branch {branch} (or updates it), creates a separate folder on it and opens a new session there. This session's folder does not change.", { branch: `pr/${a.number}` }),
      };
    case 'delete-branch':
      return { title: tr("Delete branch {branch}?", { branch: a.branch }), action: tr("Delete"), danger: true, body: tr("Deletes the local branch. Its copy on GitHub stays. A branch with commits that are not merged is not deleted.") };
  }
}

// Opens a popover under its trigger; align end keeps it inside the card's right edge.
function usePop(btn: RefObject<HTMLButtonElement | null>, pop: RefObject<HTMLDivElement | null>, align: 'start' | 'end', onOpen?: (open: boolean) => void) {
  const report = useEffectEvent((open: boolean) => onOpen?.(open));
  useEffect(() => {
    const p = pop.current;
    if (!p) return;
    const before = (e: Event) => {
      if ((e as ToggleEvent).newState !== 'open' || !btn.current) return;
      const r = btn.current.getBoundingClientRect();
      p.style.top = `${r.bottom + 4}px`;
      p.style.left = align === 'start' ? `${Math.max(8, r.left)}px` : 'auto';
      p.style.right = align === 'end' ? `${Math.max(8, innerWidth - r.right)}px` : 'auto';
    };
    const toggle = (e: Event) => {
      const open = (e as ToggleEvent).newState === 'open';
      // Too close to the bottom, it opens upward from the trigger instead.
      if (open && btn.current && p.getBoundingClientRect().bottom > innerHeight - 8) p.style.top = `${Math.max(8, btn.current.getBoundingClientRect().top - 4 - p.offsetHeight)}px`;
      if (open && align === 'start' && p.getBoundingClientRect().right > innerWidth - 8) p.style.left = `${Math.max(8, innerWidth - 8 - p.offsetWidth)}px`;
      report(open);
    };
    p.addEventListener('beforetoggle', before);
    p.addEventListener('toggle', toggle);
    return () => {
      p.removeEventListener('beforetoggle', before);
      p.removeEventListener('toggle', toggle);
    };
  }, [btn, pop, align]);
}

// Up and down move between the menu's enabled rows.
function menuKeys(e: KeyboardEvent<HTMLElement>) {
  if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
  e.preventDefault();
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>('.mi:not(:disabled)')];
  const i = items.indexOf(document.activeElement as HTMLElement);
  items[(i + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length]?.focus();
}

// A file picked in full screen: its row key, the file, what to diff and where it sits (for the diff's header).
type Picked = { k: string; f: GhFileChange; spec: GhDiffSpec; where: string };

export default function GitHubPane({ on, live }: { on: boolean; live: boolean }) {
  const sessionId = useStore((s) => s.current);
  const readOnly = useStore((s) => !!(s.current && s.viewRoots[s.current]));
  const home = useStore((s) => s.home);
  const connected = useStore((s) => s.connected);
  // This session's live turn blocks at once; the server still refuses on its own, and a reload follows each change.
  const working = useStore((s) => s.status === 'working');
  const view = useGh((s) => (sessionId ? s.by[sessionId] : undefined));
  const loaded = view?.state ?? null;
  // The server's busy also covers background agents and other sessions in this repo, so both count.
  const state = loaded && (loaded.busy || !working ? loaded : { ...loaded, busy: true });
  const act = view?.act ?? null;
  const running = !!act && !act.done;
  const narrow = usePills();
  const lite = useLite();
  // Full screen gets three columns; a narrow sheet keeps the compact column even when full.
  const wide = useSide((s) => s.full) && !narrow;
  const [listKind, setListKind] = useState<Kind>('changes');
  const [picked, setPicked] = useState<Picked | null>(null);
  const uid = useId();
  const remoteOk = !!state && state.gh === 'ok' && !!state.repo;
  // Changes and Branches are local git; pull requests and issues need gh and a GitHub remote.
  const kinds: Kind[] = remoteOk ? ['changes', 'prs', 'issues', 'branches'] : ['changes', 'branches'];
  const shownKind: Kind = kinds.includes(listKind) ? listKind : 'changes';

  // asked holds this session's list requests; a new session or a new socket starts it over.
  const asked = useRef(new Map<Kind, unknown>());
  useEffect(() => asked.current.clear(), [sessionId, connected]);
  // A picked file belongs to one session's repo.
  const [pickFor, setPickFor] = useState(sessionId);
  if (pickFor !== sessionId) {
    setPickFor(sessionId);
    setPicked(null);
  }

  // Loads on open, on each return to it and after a reconnect; the server answers from a short cache.
  useEffect(() => {
    if (live && sessionId && connected) send({ type: 'gh-load', sessionId });
  }, [live, sessionId, connected]);
  // The turn and the background agents both feed the server's busy, so a change in either reloads it.
  const agentState = useSide((s) => s.agentState);
  const activity = `${working}|${agentState}`;
  const lastActivity = useRef(activity);
  useEffect(() => {
    if (lastActivity.current === activity) return;
    lastActivity.current = activity;
    if (!sessionId) return;
    // The agent's edits land in the working tree, so the changes list reloads when it is next shown (now, if it is).
    putGh(sessionId, (v) => (v.lists.changes ? { lists: { ...v.lists, changes: { ...v.lists.changes, stale: true } } } : {}));
    if (live) send({ type: 'gh-load', sessionId, fresh: true });
  }, [activity, live, sessionId]);

  const pendingChecks = !!state?.pr?.checks.some((c) => c.state === 'pending');
  const changesShown = shownKind === 'changes';
  useEffect(() => {
    if (!live || !(pendingChecks || changesShown) || !sessionId) return;
    let timer = 0;
    const tick = () => {
      send({ type: 'gh-load', sessionId });
      if (changesShown) send({ type: 'gh-list', sessionId, kind: 'changes' });
    };
    const arm = () => {
      clearInterval(timer);
      if (document.visibilityState === 'visible') timer = window.setInterval(tick, lite ? POLL_LITE_MS : POLL_MS);
    };
    arm();
    document.addEventListener('visibilitychange', arm);
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', arm);
    };
  }, [live, pendingChecks, changesShown, sessionId, lite]);

  // A list loads the first time it shows and again once an action made it stale; asked remembers the entry it replaced.
  const need = (kind: Kind) => {
    if (!sessionId) return;
    const entry = useGh.getState().by[sessionId]?.lists[kind];
    if (entry && !entry.stale) return;
    if (asked.current.has(kind) && asked.current.get(kind) === entry) return;
    asked.current.set(kind, entry);
    send({ type: 'gh-list', sessionId, kind });
  };
  const shownEntry = view?.lists[shownKind];
  // A picked file that left the list (staged, committed, another branch) leaves the diff pane empty.
  const listed = picked ? stillListed(picked, view?.lists.changes?.list) : undefined;
  const pickShown = !picked || listed === null ? null : listed ? { ...picked, f: listed } : picked;
  const isRepo = !!state && !noGit(state);
  useEffect(() => {
    if (live && isRepo) need(shownKind);
  }, [live, isRepo, shownKind, shownEntry, sessionId]);
  const retryList = (kind: Kind) => sessionId && send({ type: 'gh-list', sessionId, kind });

  const send1 = (src: string, action: GhAction) => {
    if (!sessionId || running || useStore.getState().viewRoots[sessionId]) return;
    const req = crypto.randomUUID();
    const bad = action.kind === 'checkout' || action.kind === 'create-branch' ? badBranch(action.branch) : null;
    const ok = !bad && send({ type: 'gh-action', sessionId, req, action });
    putGh(sessionId, () => ({ act: ok ? { req, src, kind: action.kind, done: false } : { req, src, kind: action.kind, done: true, error: bad ?? tr("Not connected to the server.") } }));
  };
  // Every action that changes the repository waits for the app's confirm dialog; Fetch runs at once.
  const ours = useRef<{ ask: ConfirmAsk; kind: GhAction['kind'] } | null>(null);
  const run: Run = (src, action, prBranch) => {
    if (!sessionId || !state || running || readOnly) return;
    if (action.kind === 'fetch') return send1(src, action);
    const c = confirmFor(action, state, prBranch);
    if (!c) return;
    const ask: ConfirmAsk = { ...c, run: () => send1(src, action) };
    ours.current = { ask, kind: action.kind };
    useStore.setState({ confirm: ask });
    // ConfirmDialog has no backdrop dismiss; a press outside the box cancels this one, and the listener goes with it.
    const outside = (e: PointerEvent) => {
      const d = e.target;
      if (!(d instanceof HTMLDialogElement)) return;
      const r = d.getBoundingClientRect();
      if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) useStore.setState({ confirm: null });
    };
    document.addEventListener('pointerdown', outside, true);
    const back = document.activeElement;
    const stop = useStore.subscribe((s) => {
      if (s.confirm === ask) return;
      document.removeEventListener('pointerdown', outside, true);
      stop();
      // The dialog unmounts before it can hand focus back, so the control that opened it takes it again.
      setTimeout(() => {
        if (document.activeElement === document.body && back instanceof HTMLElement && back.isConnected) back.focus({ preventScroll: true });
      });
    });
  };
  // A new branch or session closes an open confirm without sending it; busy turning on closes only those it would refuse.
  const closeOurs = (keep: boolean) => {
    const open = ours.current;
    if (!open || keep) return;
    ours.current = null;
    if (useStore.getState().confirm === open.ask) useStore.setState({ confirm: null });
  };
  useEffect(() => closeOurs(false), [sessionId, state?.branch]);
  useEffect(() => closeOurs(!!ours.current && TREE_FREE.includes(ours.current.kind)), [!!state?.busy]);
  const dismiss = () => sessionId && putGh(sessionId, () => ({ act: null }));

  let body: ReactNode;
  if (!state) {
    body = <p className="ghp-wait ghp-pad-x"><Led size="sm" pattern="calm" />{tr("Reading the repository…")}</p>;
  } else if (noGit(state)) {
    body = (
      <div className="ghp-empty">
        <b>{tr("Not a git repository")}</b>
        <p>{tr("This session’s folder has no git repository, so there are no branches or pull requests to show.")}</p>
        {state.error && <p className="ghp-dim">{state.error}</p>}
      </div>
    );
  } else {
    const blocked = state.busy || running;
    const detail = wide && shownKind === 'changes';
    body = (
      <div className={`ghp-in${wide ? ' wide' : ''}${detail ? ' has-dv' : ''}`}>
        <div className="ghp-head">
          {wide && <h2 className="ghp-colh">{tr("Repository")}</h2>}
          <Notice state={state} reload={() => sessionId && send({ type: 'gh-load', sessionId, fresh: true })} />
          <div className="ghp-repo">
            {state.repo
              ? <a className="ghp-name" href={state.repo.url} target="_blank" rel="noreferrer" title={tr("{name} · open on GitHub", { name: `${state.repo.owner}/${state.repo.name}` })}>{state.repo.owner}<span className="sl">/</span><b>{state.repo.name}</b></a>
              : <span className="ghp-name"><b>{tr("Local repository")}</b></span>}
            <Sync state={state} />
          </div>
          <div className="ghp-act">
            {readOnly
              ? <span className="ghp-br"><GitBranchIcon /><span className="nm mono">{state.branch ?? tr("Detached HEAD")}</span></span>
              : <BranchPicker state={state} entry={view?.lists.branches} need={() => need('branches')} run={run} blocked={blocked} />}
            {/* No remote at all: nothing in the actions could run, so they stay out. */}
            {!readOnly && primary(state) && <Actions state={state} act={act} running={running} run={run} />}
          </div>
          <ActResult act={act} srcs={['main', 'more', 'picker']} dismiss={dismiss} />
          {remoteOk && state.branch && <PrBox key={state.pr?.number ?? 0} pr={state.pr} state={state} narrow={narrow} full={wide} />}
        </div>
        <div className="ghp-lists">
          <div className="ghp-tabs" role="tablist" aria-label={tr("Lists")}>
            {kinds.map((k) => {
              const n = k === 'changes' ? changesCount(view?.lists.changes?.list, state) : state.counts[k];
              const up = k === 'changes' ? commitsAhead(view?.lists.changes?.list, state) : 0;
              return (
                <button
                  key={k} id={`${uid}-t-${k}`} type="button" role="tab" aria-selected={shownKind === k} aria-controls={`${uid}-list`}
                  tabIndex={shownKind === k ? 0 : -1} onClick={() => setListKind(k)} onKeyDown={(e) => tabKeys(e, kinds, k, setListKind, uid)}
                  aria-label={`${LIST_NAMES[k]}, ${n}${up ? tr(", {commits} to push", { commits: commitsText(up) }) : ''}`}
                >
                  <span className="l">{LIST_NAMES[k]}</span><span className="s">{SHORT_NAMES[k]}</span><em>{num(n)}{up > 0 && <span className="up"> ↑{up}</span>}</em>
                </button>
              );
            })}
          </div>
          {shownKind === 'changes'
            ? (
              <ChangesView
                entry={shownEntry} root={state.root} retry={() => retryList('changes')} full={wide} listId={`${uid}-list`} labelledBy={`${uid}-t-changes`}
                picked={pickShown?.k ?? null} pick={setPicked}
              />
            )
            : (
              <div className="ghp-list" id={`${uid}-list`} role="tabpanel" aria-labelledby={`${uid}-t-${shownKind}`}>
                <ListBody
                  entry={shownEntry} kind={shownKind} home={home} busy={state.busy} running={running} act={act} narrow={narrow}
                  run={run} retry={() => retryList(shownKind)} dismiss={dismiss} readOnly={readOnly}
                />
              </div>
            )}
        </div>
        {detail && sessionId && <DiffPane sessionId={sessionId} picked={pickShown} root={state.root} />}
      </div>
    );
  }

  return (
    <section className="ghp" id="sc-github" role="tabpanel" aria-labelledby="sc-t-github" aria-busy={!state || running} hidden={!on}>
      {body}
    </section>
  );
}

// Arrow keys move between the list tabs and open the one they land on (one tab stop for the row).
function tabKeys(e: KeyboardEvent<HTMLButtonElement>, kinds: Kind[], k: Kind, set: (k: Kind) => void, uid: string) {
  const i = kinds.indexOf(k);
  const to = e.key === 'ArrowRight' ? kinds[(i + 1) % kinds.length] : e.key === 'ArrowLeft' ? kinds[(i + kinds.length - 1) % kinds.length]
    : e.key === 'Home' ? kinds[0] : e.key === 'End' ? kinds[kinds.length - 1] : null;
  if (!to) return;
  e.preventDefault();
  set(to);
  document.getElementById(`${uid}-t-${to}`)?.focus();
}

// The picked file as the loaded Changes list has it now: null once it left, undefined while no list is loaded.
function stillListed(p: Picked, list: GhListView | undefined): GhFileChange | null | undefined {
  if (!list || 'error' in list || list.kind !== 'changes') return undefined;
  const s = p.spec;
  const files = s.side === 'commit' ? list.items.commits.find((c) => c.sha === s.sha)?.files ?? [] : list.items.files;
  return files.find((f) => f.path === s.path && (s.side === 'commit' || f.staged === (s.side === 'staged'))) ?? null;
}

// Not a git repository: no GitHub remote and no branch of any kind.
function noGit(s: GhState) {
  return !s.repo && !s.branch && !s.upstream && !s.defaultBranch && s.counts.branches === 0;
}

function Notice({ state, reload }: { state: GhState; reload: () => void }) {
  if (state.gh === 'missing') {
    return (
      <div className="ghp-note">
        <b>{tr("GitHub CLI is not installed")}</b>
        <p>{trx("Pull requests and issues come from the {command} command. Install it from {link}, then reopen this panel.", { command: <code>gh</code>, link: <a href="https://cli.github.com" target="_blank" rel="noreferrer">cli.github.com<ExtIcon /></a> })}</p>
      </div>
    );
  }
  if (state.gh === 'logged-out') {
    return (
      <div className="ghp-note">
        <b>{tr("GitHub CLI is logged out")}</b>
        <p>{tr("Run this in a terminal, then reopen this panel:")}</p>
        <div className="ghp-cmd"><code>gh auth login</code><CopyBtn text="gh auth login" what={tr("command")} /></div>
      </div>
    );
  }
  if (!state.repo) {
    return (
      <div className="ghp-note">
        <b>{tr("No GitHub remote")}</b>
        <p>{tr("This repository has no remote on GitHub, so only local branches show here.")}</p>
      </div>
    );
  }
  if (state.error) {
    return (
      <div className="ghp-note bad">
        <p>{state.error}</p>
        <button type="button" className="ghp-go" onClick={reload}>{tr("Try again")}</button>
      </div>
    );
  }
  return null;
}

function Sync({ state }: { state: GhState }) {
  const parts = [
    state.upstream ? tr("{commits} to push, {n} to pull", { commits: commitsText(state.ahead), n: state.behind }) : tr("No upstream branch"),
    changedFilesText(state.dirty),
  ];
  return (
    <span className="ghp-sync" role="img" aria-label={parts.join(' · ')} title={parts.join(' · ')}>
      {state.upstream && <><span className={state.ahead ? 'on' : ''}>↑{state.ahead}</span><span className={state.behind ? 'on' : ''}>↓{state.behind}</span></>}
      <span className={state.dirty ? 'on' : ''}>●{state.dirty}</span>
    </span>
  );
}

function Actions({ state, act, running, run }: { state: GhState; act: GhAct | null; running: boolean; run: Run }) {
  const p = primary(state)!;
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const id = useId();
  usePop(btn, pop, 'end');
  const hide = () => pop.current?.hidePopover();
  const go = (src: string, action: GhAction) => {
    hide();
    run(src, action);
  };
  const ahead = state.ahead > 0;
  const remote = remoteOf(state);
  const busyWhy = tr("Available once the agent finishes");
  const pushOff = state.busy || !state.repo || !state.branch || !remote || (!!state.upstream && !ahead);
  const prOff = state.busy || !canPr(state);
  const prWhy = state.busy ? busyWhy : !state.branch ? tr("No branch checked out") : state.pr ? tr("#{n} is already open", { n: state.pr.number }) : onDefault(state) ? tr("You are on the default branch")
    : state.gh !== 'ok' || !state.repo || !remote ? tr("Needs the GitHub CLI and a GitHub remote") : state.upstream ? tr("Opens it from this branch") : tr("Pushes the branch to {remote} first", { remote: remote! });
  return (
    <>
      <button
        type="button" className="ghp-prim" disabled={!p.action || running} aria-haspopup={p.action && p.action.kind !== 'fetch' ? 'dialog' : undefined}
        title={p.sub ? `${p.label} ${p.sub}` : p.label} onClick={() => p.action && go('main', p.action)}
      >
        {running ? <><Led size="sm" pattern="calm" /><span className="lb">{RUNNING[act!.kind]}…</span></> : <><span className="lb">{p.label}</span>{p.sub && <small>{p.sub}</small>}</>}
      </button>
      <button ref={btn} type="button" className="ghp-more" popoverTarget={id} aria-haspopup="menu" aria-label={tr("More git actions")} title={tr("More git actions")} disabled={running}>
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M2.5 3.8 5 6.3l2.5-2.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
      </button>
      <div id={id} ref={pop} className="pop mpop ctx ghp-menu" popover="auto" role="menu" aria-label={tr("Git actions")} onKeyDown={menuKeys}>
        <button type="button" className="mi" role="menuitem" onClick={() => go('more', { kind: 'fetch' })}>
          <span className="nm2">{tr("Fetch##verb")}</span><small>{remote ? tr("Downloads new commits from {remote}; your files stay as they are", { remote }) : tr("Downloads new commits from the remotes; your files stay as they are")}</small>
        </button>
        <button type="button" className="mi" role="menuitem" disabled={state.busy || !state.upstream} onClick={() => go('more', { kind: 'pull' })}>
          <span className="nm2">{tr("Pull…")}</span>
          <small>{state.busy ? busyWhy : !state.upstream ? tr("No upstream branch") : state.behind ? tr("{commits} from {remote}", { commits: commitsText(state.behind), remote: remote ?? 'null' }) : tr("Up to date as of the last fetch")}</small>
        </button>
        <button type="button" className="mi" role="menuitem" disabled={pushOff} onClick={() => go('more', { kind: 'push' })}>
          <span className="nm2">{tr(state.upstream ? "Push…" : "Publish branch…")}</span>
          <small>{state.busy ? busyWhy : !state.repo || !remote ? tr("No GitHub remote") : !state.branch ? tr("No branch checked out") : onDefault(state) ? tr("Pushes to the default branch, {branch}", { branch: state.branch }) : state.upstream ? (ahead ? tr("{commits} to {remote}", { commits: commitsText(state.ahead), remote }) : tr("Nothing to push")) : tr("Pushes this branch to {remote}", { remote })}</small>
        </button>
        <div className="sep" role="none"></div>
        <button type="button" className="mi" role="menuitem" disabled={prOff} onClick={() => go('more', { kind: 'create-pr', draft: false })}>
          <span className="nm2">{tr("Create pull request…")}</span><small>{prWhy}</small>
        </button>
        <button type="button" className="mi" role="menuitem" disabled={prOff} onClick={() => go('more', { kind: 'create-pr', draft: true })}>
          <span className="nm2">{tr("Create draft pull request…")}</span><small>{prOff ? prWhy : tr("Reviewers are not asked yet")}</small>
        </button>
      </div>
    </>
  );
}

// The answer to the last action, under the control that started it.
function ActResult({ act, srcs, dismiss }: { act: GhAct | null; srcs: string[]; dismiss: () => void }) {
  if (!act?.done || !srcs.includes(act.src)) return null;
  if (act.error) {
    return (
      <p className="ghp-err" role="alert">
        <span>{act.error}</span>
        <button type="button" className="ghp-x" aria-label={tr("Dismiss")} title={tr("Dismiss")} onClick={dismiss}><XIcon /></button>
      </p>
    );
  }
  if (act.kind === 'open-branch' || act.kind === 'open-pr') {
    return (
      <p className="ghp-ok" role="status">
        <Check />{tr("Opened in a new session.")}<button type="button" className="ghp-x" aria-label={tr("Dismiss")} title={tr("Dismiss")} onClick={dismiss}><XIcon /></button>
      </p>
    );
  }
  if (act.kind === 'create-pr' && act.url) {
    return (
      <p className="ghp-ok" role="status">
        <Check />{tr("Pull request created.")}{" "}<a href={act.url} target="_blank" rel="noreferrer">{tr("Open on GitHub")}<ExtIcon /></a>
        <button type="button" className="ghp-x" aria-label={tr("Dismiss")} title={tr("Dismiss")} onClick={dismiss}><XIcon /></button>
      </p>
    );
  }
  return null;
}

function BranchPicker({ state, entry, need, run, blocked }: {
  state: GhState; entry: { list: GhListView; stale: boolean } | undefined; need: () => void; run: Run; blocked: boolean;
}) {
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const id = useId();
  const [q, setQ] = useState('');
  usePop(btn, pop, 'start', (open) => {
    if (open) {
      need();
      input.current?.focus();
    } else setQ('');
  });
  const list = entry?.list;
  const items = list && !('error' in list) && list.kind === 'branches' ? list.items : null;
  const query = q.trim();
  const shown = (items ?? []).filter((b) => b.name.toLowerCase().includes(query.toLowerCase())).slice(0, 100);
  const exact = !!items?.some((b) => b.name === query);
  const invalid = query ? badBranch(query) : null;
  const pick = (b: GhBranchItem) => {
    pop.current?.hidePopover();
    if (!b.current) run('picker', { kind: 'checkout', branch: b.name });
  };
  const create = () => {
    pop.current?.hidePopover();
    run('picker', { kind: 'create-branch', branch: query });
  };
  const onEnter = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'ArrowDown') {
      // The dialog's own arrow handler would move focus a second step.
      e.preventDefault();
      e.stopPropagation();
      pop.current?.querySelector<HTMLElement>('.mi:not(:disabled)')?.focus();
      return;
    }
    if (e.key !== 'Enter' || blocked) return;
    e.preventDefault();
    const hit = shown.find((b) => b.name === query) ?? (shown.length === 1 ? shown[0] : undefined);
    if (hit && !hit.worktree) pick(hit);
    else if (query && !exact && !invalid) create();
  };
  return (
    <>
      <button ref={btn} type="button" className="ghp-br" popoverTarget={id} aria-haspopup="dialog" title={state.branch ? tr("On {branch}. Switch or create a branch", { branch: state.branch }) : tr("Detached HEAD. Switch or create a branch")}>
        <GitBranchIcon /><span className="nm mono">{state.branch ?? tr("Detached HEAD")}</span>
        <svg className="cv" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M2.5 3.8 5 6.3l2.5-2.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
      </button>
      <div id={id} ref={pop} className="pop mpop ctx ghp-menu ghp-bpick" popover="auto" role="dialog" aria-label={tr("Switch branch")} onKeyDown={menuKeys}>
        <input
          ref={input} className="mcp-search" value={q} placeholder={tr("Find or create a branch")} aria-label={tr("Find or create a branch")}
          autoComplete="off" spellCheck={false} onChange={(e) => setQ(e.target.value)} onKeyDown={onEnter}
        />
        {state.busy && <p className="ghp-dim ghp-pad">{tr("The agent is working. Switch branches once it finishes.")}</p>}
        {state.dirty > 0 && !state.busy && <p className="ghp-dim ghp-pad">{tr(state.dirty === 1 ? "{n} changed file. Commit or stash them before switching." : "{n} changed files. Commit or stash them before switching.", { n: state.dirty })}</p>}
        <div className="ghp-blist" role="menu" aria-label={tr("Branches")}>
          {!list ? <p className="ghp-wait ghp-pad"><Led size="sm" pattern="calm" />{tr("Loading branches…")}</p>
            : 'error' in list ? <p className="ghp-dim ghp-pad">{list.error}</p>
            : shown.length === 0 && !query ? <p className="ghp-dim ghp-pad">{tr("No local branches.")}</p>
            : shown.map((b) => (
              <button
                key={b.name} type="button" className="mi" role="menuitemradio" aria-checked={b.current} disabled={blocked || !!b.worktree}
                title={b.worktree ? tr("Checked out in {path}", { path: b.worktree }) : b.current ? tr("The current branch") : tr("Switch to {branch}", { branch: b.name })} onClick={() => pick(b)}
              >
                <span className="nm2"><span className="mono">{b.name}</span>
                  {b.current && <span className="ghp-tag">{tr("current")}</span>}
                  {b.isDefault && <span className="ghp-tag">{tr("default")}</span>}
                  {b.worktree && <span className="ghp-tag">worktree</span>}
                </span>
              </button>
            ))}
          {query && !exact && (
            <button type="button" className="mi" role="menuitem" disabled={blocked || !!invalid} onClick={create}>
              <span className="nm2"><GitBranchIcon />{trx("Create branch {name}", { name: <span className="mono">{query}</span> })}</span>
              <small>{invalid ?? tr("From {branch}", { branch: state.branch ?? tr("the current commit") })}</small>
            </button>
          )}
        </div>
      </div>
    </>
  );
}

const PR_STATE = { open: tr("Open##pr"), draft: tr("Draft"), merged: tr("Merged"), closed: tr("Closed##pr") } as const;

// The one status the summary line shows: what most needs attention first.
function prStatus(pr: GhCurrentPr): [string, '' | 'bad' | 'ok'] {
  const fail = pr.checks.filter((c) => c.state === 'fail').length;
  const wait = pr.checks.filter((c) => c.state === 'pending').length;
  if (pr.state === 'merged' || pr.state === 'closed') return [PR_STATE[pr.state], ''];
  if (fail) return [tr(fail === 1 ? "{n} check failing" : "{n} checks failing", { n: fail }), 'bad'];
  if (pr.mergeable === 'conflict') return [tr("Conflicts"), 'bad'];
  if (pr.review === 'changes') return [tr("Changes requested"), 'bad'];
  if (wait) return [tr(wait === 1 ? "{n} check running" : "{n} checks running", { n: wait }), ''];
  if (pr.review === 'approved') return [tr("Approved"), 'ok'];
  if (pr.state === 'draft') return [PR_STATE.draft, ''];
  if (pr.checks.length) return [tr("Checks passed"), 'ok'];
  return [PR_STATE.open, ''];
}

// The branch's pull request: one summary line that opens in place to the full card, open on its own while checks fail.
// Full screen always shows the card. Keyed by PR number, so a new PR starts from the automatic state.
function PrBox({ pr, state, narrow, full }: { pr: GhCurrentPr | null; state: GhState; narrow: boolean; full: boolean }) {
  const id = useId();
  const failing = pr ? pr.checks.filter((c) => c.state === 'fail').length : 0;
  // null follows the checks; a click pins it open or closed until more checks fail.
  const [open, setOpen] = useState<boolean | null>(null);
  const [seen, setSeen] = useState(failing);
  if (seen !== failing) {
    setSeen(failing);
    if (failing > seen) setOpen(null);
  }
  if (!pr) {
    const text = tr(onDefault(state) ? "On the default branch. Pull requests start from another branch." : "No pull request for this branch");
    return (
      <div className="ghp-prl none" title={text}>
        <PrIcon />
        <span>{text}</span>
      </div>
    );
  }
  const shown = full || (open ?? failing > 0);
  const [status, tone] = prStatus(pr);
  return (
    <div className={`ghp-pr${shown ? ' open' : ''}${full ? ' full' : ''}`}>
      {full ? (
        <div className="ghp-pr-t">
          <PrIcon />
          <a className="ttl" href={pr.url} target="_blank" rel="noreferrer"><b>{pr.title}</b> <span className="n">#{pr.number}</span></a>
        </div>
      ) : (
        <button type="button" className="ghp-prl" aria-expanded={shown} aria-controls={id} title={`#${pr.number} ${pr.title}`} onClick={() => setOpen(!shown)}>
          <PrIcon />
          <span className="t"><span className="n">#{pr.number}</span> {pr.title}</span>
          <span className={`ghp-chip ${tone}`}>{status}</span>
          <svg className="cv" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M2.5 3.8 5 6.3l2.5-2.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
        </button>
      )}
      {shown && <PrDetails id={id} pr={pr} narrow={narrow} />}
    </div>
  );
}

function PrDetails({ id, pr, narrow }: { id: string; pr: GhCurrentPr; narrow: boolean }) {
  const fail = pr.checks.filter((c) => c.state === 'fail');
  const wait = pr.checks.filter((c) => c.state === 'pending');
  const total = pr.checks.length;
  return (
    <div className="ghp-prd" id={id}>
      <div className="ghp-chips">
        <span className="ghp-chip">{PR_STATE[pr.state]}</span>
        {total > 0 && (fail.length ? <span className="ghp-chip bad">{tr(total === 1 ? "{current} of {total} checks failing##singular" : "{current} of {total} checks failing", { current: fail.length, total })}</span>
          : wait.length ? <span className="ghp-chip">{tr(total === 1 ? "{current} of {total} checks running##singular" : "{current} of {total} checks running", { current: wait.length, total })}</span>
          : <span className="ghp-chip ok">{tr(total === 1 ? "All {n} check passed" : "All {n} checks passed", { n: total })}</span>)}
        {pr.review === 'approved' ? <span className="ghp-chip ok">{tr("Approved")}</span>
          : pr.review === 'changes' ? <span className="ghp-chip bad">{tr("Changes requested")}</span>
          : pr.reviewRequests > 0 ? <span className="ghp-chip">{tr(pr.reviewRequests === 1 ? "{n} review requested" : "{n} reviews requested", { n: pr.reviewRequests })}</span>
          : pr.review === 'required' ? <span className="ghp-chip">{tr("Review required")}</span> : null}
        {pr.mergeable === 'conflict' ? <span className="ghp-chip bad">{tr("Conflicts")}</span> : pr.mergeable === 'yes' ? <span className="ghp-chip ok">{tr("No conflicts")}</span> : null}
        <a className="ghp-ext" href={pr.url} target="_blank" rel="noreferrer" aria-label={tr("Open pull request #{n} on GitHub", { n: pr.number })}>GitHub<ExtIcon /></a>
      </div>
      {fail.length + wait.length > 0 && (
        <ul className="ghp-checks">
          {[...fail, ...wait].map((c) => (
            <li key={`${c.state}:${c.name}`} className={c.state}>
              <i className="dot" aria-hidden="true" />
              {c.url ? <a href={c.url} target="_blank" rel="noreferrer" className="nm" title={c.name}>{c.name}</a> : <span className="nm" title={c.name}>{c.name}</span>}
              {c.state === 'fail'
                ? <button type="button" className="ghp-go" title={tr("Puts a prompt about this check in the message box")} onClick={() => draft(`CI check "${c.name}" failed on PR #${pr.number} (${pr.url}). Read its log and fix it.`, narrow)}>{tr("Send to agent")}</button>
                : <span className="st">{tr("running")}</span>}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

// Uncommitted files once the list has loaded; until then the state's changed-file count.
function changesCount(list: GhListView | undefined, s: GhState) {
  return list && list.kind === 'changes' && !('error' in list) ? list.items.files.length + list.items.moreFiles : s.dirty;
}
// Commits the remote lacks: the list's (it also compares a branch with no upstream to the default), else the state's.
function commitsAhead(list: GhListView | undefined, s: GhState) {
  return list && list.kind === 'changes' && !('error' in list) ? list.items.commits.length + list.items.moreCommits : s.ahead;
}

const FILE_STATUS: Record<GhFileChange['status'], { letter: string; label: string }> = {
  modified: { letter: 'M', label: tr("Modified") }, added: { letter: 'A', label: tr("Added##attachment") }, deleted: { letter: 'D', label: tr("Deleted") },
  renamed: { letter: 'R', label: tr("Renamed") }, untracked: { letter: 'U', label: tr("Untracked") }, conflict: { letter: '!', label: tr("Conflict") },
};

// The Changes view as one tree, like VS Code's Source Control: sections, then folders (tree mode) or files (list mode),
// and the unpushed commits with their files. Nodes are built once per list and mode; rows come from walking the open ones.
type Mode = 'list' | 'tree';
type NodeKind = 'sec' | 'dir' | 'file' | 'commit' | 'more';
type TNode = {
  k: string; kind: NodeKind; label: string; count?: number; extra?: string; note?: string;
  f?: GhFileChange; spec?: GhDiffSpec; where?: string; c?: GhCommit; kids?: TNode[];
};
type Row = TNode & { d: number; parent: string | null; open?: boolean; wave?: number };
// Sections and folders start open, commits closed; toggled holds the keys flipped from that.
const OPEN_FIRST: Record<NodeKind, boolean> = { sec: true, dir: true, commit: false, file: false, more: false };
const MODE_KEY = 'ghChangesView';

const baseOf = (p: string) => {
  const cut = p.lastIndexOf('/', p.length - 2);
  return p.slice(cut + 1);
};
const dirOf = (p: string) => {
  const cut = p.lastIndexOf('/', p.length - 2);
  return cut >= 0 ? p.slice(0, cut) : '';
};

function leaf(pre: string, f: GhFileChange, spec: GhDiffSpec, where: string): TNode {
  return { k: `${pre}f:${f.oldPath ?? ''}>${f.path}`, kind: 'file', label: baseOf(f.path), f, spec, where };
}

type Dir = { dirs: Map<string, Dir>; files: GhFileChange[]; count: number };
const byName = (a: [string, Dir], b: [string, Dir]) => a[0].localeCompare(b[0]);
function fileNodes(pre: string, files: GhFileChange[], mode: Mode, spec: (f: GhFileChange) => GhDiffSpec, where: string): TNode[] {
  if (mode === 'list') return files.map((f) => leaf(pre, f, spec(f), where));
  const top: Dir = { dirs: new Map(), files: [], count: 0 };
  for (const f of files) {
    const segs = f.path.replace(/\/$/, '').split('/');
    let d = top;
    d.count++;
    for (const s of segs.slice(0, -1)) {
      let n = d.dirs.get(s);
      if (!n) d.dirs.set(s, (n = { dirs: new Map(), files: [], count: 0 }));
      n.count++;
      d = n;
    }
    d.files.push(f);
  }
  const walk = (d: Dir, path: string): TNode[] => {
    const out: TNode[] = [];
    for (const [first, n0] of [...d.dirs].sort(byName)) {
      // A folder whose only child is a folder folds into one row (apps/api).
      let name = first;
      let n = n0;
      while (!n.files.length && n.dirs.size === 1) {
        const [child, cd] = n.dirs.entries().next().value!;
        name += `/${child}`;
        n = cd;
      }
      const p = path ? `${path}/${name}` : name;
      out.push({ k: `${pre}d:${p}`, kind: 'dir', label: name, count: n.count, extra: p, kids: walk(n, p) });
    }
    for (const f of [...d.files].sort((a, b) => a.path.localeCompare(b.path))) out.push(leaf(pre, f, spec(f), where));
    return out;
  };
  return walk(top, '');
}

function changeNodes(ch: GhChanges, mode: Mode): TNode[] {
  const files = ch.files.slice(0, ROWS_MAX);
  const staged = files.filter((f) => f.staged);
  const work = files.filter((f) => !f.staged);
  const more = ch.moreFiles + Math.max(0, ch.files.length - ROWS_MAX);
  const moreRow = (pre: string, n: number, label: string): TNode[] => (n > 0 ? [{ k: `${pre}more`, kind: 'more', label }] : []);
  const out: TNode[] = [];
  if (staged.length) {
    out.push({ k: 's:', kind: 'sec', label: tr("Staged"), count: staged.length, kids: fileNodes('s:', staged, mode, (f) => ({ side: 'staged', path: f.path, ...(f.oldPath ? { oldPath: f.oldPath } : {}) }), tr("Staged")) });
  }
  if (work.length || !staged.length) {
    out.push({
      k: 'w:', kind: 'sec', label: tr("Changes"), count: work.length, note: work.length || more ? undefined : tr("Nothing to commit"),
      kids: fileNodes('w:', work, mode, (f) => ({ side: f.status === 'untracked' ? 'untracked' : 'work', path: f.path }), tr("Not staged")),
    });
  }
  // The server lists the first 300 files and does not say which group the rest belong to, so they get one row of their own.
  out.push(...moreRow('x:', more, tr(more === 1 ? "+{n} more changed files not listed##singular" : "+{n} more changed files not listed", { n: num(more) })));
  const commits = ch.commits.slice(0, ROWS_MAX);
  const moreCommits = ch.moreCommits + Math.max(0, ch.commits.length - ROWS_MAX);
  out.push({
    k: 'c:', kind: 'sec', label: tr("Committed, not pushed"), count: commits.length + moreCommits, extra: ch.base ? tr("vs {base}", { base: ch.base }) : undefined,
    note: !ch.base ? tr("No remote branch to compare with") : commits.length ? undefined : tr("Nothing to push"),
    kids: [
      ...commits.map((c): TNode => {
        const pre = `c:${c.sha}:`;
        const where = tr("Commit {sha}", { sha: c.sha.slice(0, 7) });
        const cf = c.files.slice(0, ROWS_MAX);
        const moreFiles = c.moreFiles + Math.max(0, c.files.length - ROWS_MAX);
        return {
          k: pre, kind: 'commit', label: c.subject, c, count: c.files.length + c.moreFiles,
          kids: [...fileNodes(pre, cf, mode, (f) => ({ side: 'commit', sha: c.sha, path: f.path, ...(f.oldPath ? { oldPath: f.oldPath } : {}) }), where), ...moreRow(pre, moreFiles, tr(moreFiles === 1 ? "+{n} more files##singular" : "+{n} more files", { n: num(moreFiles) }))],
        };
      }),
      ...moreRow('c:', moreCommits, tr(moreCommits === 1 ? "+{n} more commits##singular" : "+{n} more commits", { n: num(moreCommits) })),
    ],
  });
  return out;
}

// fresh: the key just opened; its new rows get a short entrance, capped so a big folder never staggers.
function rowsOf(nodes: TNode[], toggled: Set<string>, fresh: string | null): Row[] {
  const rows: Row[] = [];
  let wave = 0;
  const go = (list: TNode[], d: number, parent: string | null, waving: boolean) => {
    for (const n of list) {
      const open = n.kids?.length ? OPEN_FIRST[n.kind] !== toggled.has(n.k) : undefined;
      rows.push({ ...n, d, parent, open, ...(waving ? { wave: Math.min(wave++, 2) } : {}) });
      if (open) go(n.kids!, d + 1, n.k, waving || n.k === fresh);
    }
  };
  go(nodes, 0, null, false);
  return rows;
}

const Chev = () => (
  <svg className="cv" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M3.8 2.5 6.3 5 3.8 7.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
);

function ChangesView({ entry, root, retry, full, listId, labelledBy, picked, pick }: {
  entry: { list: GhListView; stale: boolean } | undefined; root: string | null; retry: () => void; full: boolean; listId: string; labelledBy: string;
  picked: string | null; pick: (p: Picked) => void;
}) {
  const [mode, setMode] = useState<Mode>(() => (pref.get<string>(MODE_KEY, 'tree') === 'list' ? 'list' : 'tree'));
  const choose = (m: Mode) => {
    setMode(m);
    pref.set(MODE_KEY, m);
  };
  const list = entry?.list;
  const ch = list && !('error' in list) && list.kind === 'changes' ? list.items : null;
  const totals = useMemo(() => {
    if (!ch) return null;
    let add = 0;
    let del = 0;
    for (const f of ch.files) (add += f.add ?? 0, del += f.del ?? 0);
    return { files: ch.files.length + ch.moreFiles, add, del };
  }, [ch]);
  return (
    <div className="ghp-ch">
      <div className="ghp-tb">
        <span className="ghp-tb-sum">
          {totals && (totals.files
            ? <>{tr(totals.files === 1 ? "{n} file not committed" : "{n} files not committed", { n: totals.files })}<span className="ct"><span className="add">+{num(totals.add)}</span><span className="del">−{num(totals.del)}</span></span></>
            : tr("Working tree clean"))}
        </span>
        <div className="ghp-view" role="group" aria-label={tr("Show changes as")}>
          <button type="button" aria-pressed={mode === 'list'} aria-label={tr("List")} title={tr("Show as a list")} onClick={() => choose('list')}>
            <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" aria-hidden="true"><path d="M2.5 3.5h9M2.5 7h9M2.5 10.5h9" /></svg>
          </button>
          <button type="button" aria-pressed={mode === 'tree'} aria-label={tr("Tree")} title={tr("Show as a folder tree")} onClick={() => choose('tree')}>
            <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M2.5 2.5h4M4.5 2.5v8h2.5M4.5 6.5h2.5M9 6.5h2.5M9 10.5h2.5" /></svg>
          </button>
        </div>
      </div>
      <div className="ghp-list" id={listId} role="tabpanel" aria-labelledby={labelledBy}>
        {!list ? <p className="ghp-wait ghp-pad-x"><Led size="sm" pattern="calm" />{tr("Loading changes…")}</p>
          : 'error' in list ? (
            <div className="ghp-note bad ghp-pad-m">
              <p>{list.error}</p>
              <button type="button" className="ghp-go" onClick={retry}>{tr("Try again")}</button>
            </div>
          )
          : ch && <ChangeTree ch={ch} mode={mode} root={root} full={full} picked={picked} pick={pick} />}
      </div>
    </div>
  );
}

function ChangeTree({ ch, mode, root, full, picked, pick }: { ch: GhChanges; mode: Mode; root: string | null; full: boolean; picked: string | null; pick: (p: Picked) => void }) {
  // The diff column needs full screen, which a narrow window lacks; a click opens the file there instead.
  const diffs = !usePills();
  const nodes = useMemo(() => changeNodes(ch, mode), [ch, mode]);
  const [toggled, setToggled] = useState(() => new Set<string>());
  const [fresh, setFresh] = useState<string | null>(null);
  const rows = useMemo(() => rowsOf(nodes, toggled, fresh), [nodes, toggled, fresh]);
  const at = useMemo(() => new Map(rows.map((r, i) => [r.k, i])), [rows]);
  const [active, setActive] = useState<string | null>(null);
  const [miss, setMiss] = useState<string | null>(null);
  const tree = useRef<HTMLDivElement>(null);
  const uid = useId();
  const tabStop = active !== null && at.has(active) ? active : rows[0]?.k;

  const toggle = (r: Row) => {
    if (r.open === undefined) return;
    setFresh(r.open ? null : r.k);
    setToggled((t) => {
      const n = new Set(t);
      if (n.has(r.k)) n.delete(r.k);
      else n.add(r.k);
      return n;
    });
  };
  const activate = (r: Row, from: HTMLElement) => {
    if (r.open !== undefined) return toggle(r);
    if (r.kind !== 'file' || !r.f) return;
    if (diffs) {
      pick({ k: r.k, f: r.f, spec: r.spec!, where: r.where! });
      if (!full) setFull(true);
      return;
    }
    // Deleted files and new folders (listed as one "dir/" row when git lists too many new files) have nothing to open.
    if (r.f.status === 'deleted' || r.f.path.endsWith('/')) return;
    // Paths are relative to the repo's top folder; openFile resolves absolute ones against the session folder.
    if (openFile(root ? `${root.replace(/\/$/, '')}/${r.f.path}` : r.f.path, undefined, from)) return;
    setMiss(r.k);
    window.setTimeout(() => setMiss((m) => (m === r.k ? null : m)), 2400);
  };
  const rowAt = (el: EventTarget) => {
    const t = (el as Element).closest<HTMLElement>('[data-i]');
    return t ? { r: rows[Number(t.dataset.i)], el: t } : null;
  };
  const focusRow = (i: number) => (tree.current?.children[i] as HTMLElement | undefined)?.focus();
  const onClick = (e: MouseEvent) => {
    const hit = rowAt(e.target);
    if (hit?.r) activate(hit.r, hit.el);
  };
  // WAI-ARIA tree keys: arrows move and open or close, Home and End jump, Enter and Space act.
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const hit = rowAt(e.target);
    if (!hit?.r) return;
    const { r } = hit;
    const i = at.get(r.k)!;
    let to: number | null = null;
    if (e.key === 'ArrowDown') to = Math.min(rows.length - 1, i + 1);
    else if (e.key === 'ArrowUp') to = Math.max(0, i - 1);
    else if (e.key === 'Home') to = 0;
    else if (e.key === 'End') to = rows.length - 1;
    else if (e.key === 'ArrowRight') {
      if (r.open === false) toggle(r);
      else if (r.open) to = i + 1;
    } else if (e.key === 'ArrowLeft') {
      if (r.open) toggle(r);
      else if (r.parent !== null) to = at.get(r.parent) ?? null;
    } else if (e.key === 'Enter' || e.key === ' ') activate(r, hit.el);
    else return;
    e.preventDefault();
    if (to !== null) focusRow(to);
  };

  return (
    <div
      ref={tree} className={`ghp-tree ${mode}`} role="tree" aria-label={tr("Changes")} onClick={onClick} onKeyDown={onKey}
      onFocus={(e) => {
        const hit = rowAt(e.target);
        if (hit?.r) setActive(hit.r.k);
      }}
    >
      {rows.map((r, i) => {
        const id = `${uid}-${i}`;
        const common = {
          role: 'treeitem', 'data-i': i, tabIndex: r.k === tabStop ? 0 : -1, 'aria-level': r.d + 1,
          'aria-expanded': r.open, 'aria-labelledby': `${id}n`,
          style: { '--d': r.d, ...(r.wave !== undefined ? { '--w': r.wave } : {}) } as CSSProperties,
        };
        const cls = `ghp-tr ${r.kind}${r.wave !== undefined ? ' in' : ''}`;
        if (r.kind === 'sec') {
          return (
            <div key={r.k} {...common} className={cls} aria-describedby={`${id}d`}>
              {r.open !== undefined ? <Chev /> : <i className="cv" />}
              <span className="nm" id={`${id}n`}>{r.label}</span>
              <small id={`${id}d`}>{r.note ?? r.extra}</small>
              {r.count ? <em>{num(r.count)}</em> : null}
            </div>
          );
        }
        if (r.kind === 'dir') {
          return (
            <div key={r.k} {...common} className={cls} title={r.extra} aria-describedby={`${id}d`}>
              <Chev />
              <FileIcon name={r.label.slice(r.label.lastIndexOf('/') + 1)} dir open={!!r.open} />
              <span className="nm" id={`${id}n`}>{r.label}</span>
              <em id={`${id}d`} aria-label={filesText(r.count ?? 0)}>{num(r.count ?? 0)}</em>
            </div>
          );
        }
        if (r.kind === 'commit') {
          const c = r.c!;
          return (
            <div key={r.k} {...common} className={cls} title={c.subject} aria-describedby={`${id}d`}>
              <Chev />
              <span className="m">
                <span className="nm" id={`${id}n`}>{c.subject}</span>
                <small id={`${id}d`}><span className="mono">{c.sha.slice(0, 7)}</span> · {c.author} · {ago(Date.parse(c.at))} · {filesText(r.count ?? 0)}</small>
              </span>
            </div>
          );
        }
        if (r.kind === 'more') {
          return <div key={r.k} {...common} className={cls} aria-disabled="true"><i className="cv" /><span className="nm" id={`${id}n`}>{r.label}</span></div>;
        }
        const f = r.f!;
        const st = FILE_STATUS[f.status];
        const dir = dirOf(f.path);
        const from = f.oldPath ? `${f.oldPath} → ` : '';
        const folder = f.path.endsWith('/');
        const inert = !diffs && (f.status === 'deleted' || folder);
        const open = diffs ? tr("Show the changes in") : f.status === 'deleted' ? tr("Deleted:") : folder ? tr("New folder:") : tr("Open##verb");
        return (
          <div
            key={r.k} {...common} className={`${cls} ${f.status}`} aria-describedby={`${id}d`} aria-selected={full ? picked === r.k : undefined}
            aria-disabled={inert || undefined} title={`${open} ${from}${f.path}`}
          >
            <i className="cv" />
            <FileIcon name={baseOf(f.path).replace(/\/$/, '')} dir={f.path.endsWith('/')} open={false} />
            <span className="p">
              <span className="nm" id={`${id}n`}>{r.label}</span>
              <span className="dir" id={`${id}d`}>
                {miss === r.k ? <span className="ghp-fnote" role="status">{tr("Not in this session’s folder")}</span>
                  : <span className={mode === 'tree' ? 'ub-sr' : undefined}>{dir}{f.oldPath && <span className="from"> ← {f.oldPath}</span>}</span>}
                <span className="ub-sr">{`, ${st.label}${f.add !== null ? tr(", {n} added", { n: f.add }) : ''}${f.del !== null ? tr(", {n} removed", { n: f.del }) : ''}`}</span>
              </span>
            </span>
            <span className="ct" aria-hidden="true">
              {f.add !== null && <span className="add">+{num(f.add)}</span>}
              {f.del !== null && <span className="del">−{num(f.del)}</span>}
            </span>
            <span className={`ub-fl-st ${f.status}`} aria-hidden="true" title={st.label}>{st.letter}</span>
          </div>
        );
      })}
    </div>
  );
}

const SK_WIDTHS = [62, 48, 74, 30, 0, 56, 81, 44, 67, 22, 0, 52, 70, 38];

// Full screen's right column: the picked file's diff. A quick answer keeps the last diff dimmed in place; a slow one
// gets line-height skeleton rows.
function DiffPane({ sessionId, picked, root }: { sessionId: string; picked: Picked | null; root: string | null }) {
  const connected = useStore((s) => s.connected);
  const key = picked ? JSON.stringify(picked.spec) : '';
  const entry = useGh((s) => (key ? s.by[sessionId]?.diffs[key] : undefined));
  const need = !!picked && (!entry || entry.stale);
  useEffect(() => {
    if (!need || !connected || !picked) return;
    const req = crypto.randomUUID();
    askGhDiff(sessionId, key, req);
    send({ type: 'gh-diff', sessionId, key, req, spec: picked.spec });
  }, [need, connected, sessionId, key]);
  const [last, setLast] = useState<{ key: string; entry: NonNullable<typeof entry> } | null>(null);
  if (entry && (last?.key !== key || last.entry !== entry)) setLast({ key, entry });
  const [slowFor, setSlowFor] = useState('');
  const waiting = !!picked && !entry;
  useEffect(() => {
    if (!waiting) return;
    const t = window.setTimeout(() => setSlowFor(key), DIFF_WAIT_MS);
    return () => clearTimeout(t);
  }, [waiting, key]);
  const [layout, setLayout] = useState<'split' | 'unified'>(() => (pref.get<string>('diffLayout', 'split') === 'unified' ? 'unified' : 'split'));
  const pickLayout = (l: 'split' | 'unified') => {
    setLayout(l);
    pref.set('diffLayout', l);
  };

  if (!picked) {
    return (
      <div className="ghp-dvp">
        <h2 className="ghp-colh">{tr("Diff")}</h2>
        <div className="ghp-dv-none"><p>{tr("Select a file to see its changes")}</p></div>
      </div>
    );
  }
  const f = picked.f;
  const shownEntry = entry ?? (slowFor === key ? null : last?.entry ?? null);
  const d = shownEntry?.diff ?? null;
  // The list's counts cover the whole file; a capped diff's own counts stop at the cap.
  const add = f.add ?? entry?.diff?.add ?? null;
  const rm = f.del ?? entry?.diff?.rm ?? null;
  const skeleton = (
    <div className="dv-code mono ghp-sk" aria-hidden="true">
      {SK_WIDTHS.map((w, i) => <div key={i}><i style={{ width: `${w}%` }} /></div>)}
    </div>
  );
  return (
    <div className="ghp-dvp">
      <h2 className="ghp-colh">{tr("Diff")}</h2>
      <section className="dv-main ghp-dv" aria-busy={waiting} aria-label={tr("Changes in {path}", { path: f.path })}>
        <header className="dv-head ghp-dvh">
          <FileIcon name={baseOf(f.path).replace(/\/$/, '')} dir={f.path.endsWith('/')} open={false} />
          <span className="dv-path mono" title={f.oldPath ? `${f.oldPath} → ${f.path}` : f.path}><b>{baseOf(f.path)}</b> <span>{dirOf(f.path)}</span></span>
          <CopyBtn text={f.path} what={tr("path")} label={false} />
          <span className="dv-tag">{picked.where}</span>
          {(add !== null || rm !== null) && <span className="mono"><span className="dv-add">+{num(add ?? 0)}</span> <span className="dv-rm">−{num(rm ?? 0)}</span></span>}
          <span className="ghp-dvh-act">
            {f.status !== 'deleted' && picked.spec.side !== 'commit' && (
              <button type="button" className="dv-open" onClick={(e) => openFile(root ? `${root.replace(/\/$/, '')}/${f.path}` : f.path, undefined, e.currentTarget)}>{tr("Open file")}</button>
            )}
            <span className="dv-seg" role="group" aria-label={tr("Diff layout")}>
              <button type="button" aria-pressed={layout === 'split'} onClick={() => pickLayout('split')} title={tr("Old and new side by side")}>{tr("Split")}</button>
              <button type="button" aria-pressed={layout === 'unified'} onClick={() => pickLayout('unified')} title={tr("One column, removed lines above added ones")}>{tr("Unified")}</button>
            </span>
          </span>
        </header>
        {!shownEntry ? (waiting && slowFor === key ? skeleton : null)
          : shownEntry.error ? <div className="dv-empty">{shownEntry.error}</div>
          : d ? (
            <div className={entry ? undefined : 'ghp-dim-dv'}>
              <Suspense fallback={skeleton}>
                <DiffBody key={entry ? key : last?.key} d={d} gaps={NO_GAPS} layout={layout} jump={null} onAt={noAt} onGap={null} />
              </Suspense>
            </div>
          )
          : <div className="dv-empty">{tr("No diff for this file")}</div>}
      </section>
    </div>
  );
}

const EMPTY: Record<Kind, string> = { changes: tr("Nothing to commit."), prs: tr("No open pull requests."), issues: tr("No open issues."), branches: tr("No local branches.") };

type RowItem = { label: string; sub: string; off?: string; go: () => void };

// One visible action and a menu for the rest, joined as one control; the menu is the header's popover, so keys and focus match.
function RowActs({ name, prim, items, busy, running }: { name: string; prim: RowItem; items: RowItem[]; busy: string | null; running: boolean }) {
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const id = useId();
  usePop(btn, pop, 'end', (open) => open && pop.current?.querySelector<HTMLElement>('.mi:not(:disabled)')?.focus({ preventScroll: true }));
  return (
    <>
      <span className="ghp-split" role="group" aria-label={tr("Actions for {name}", { name })}>
        <button type="button" className="ghp-go" aria-haspopup="dialog" disabled={running || !!prim.off} title={prim.off ?? prim.sub} onClick={prim.go}>
          {busy ? <><Led size="sm" pattern="calm" />{busy}…</> : prim.label}
        </button>
        <button ref={btn} type="button" className="ghp-go ghp-mr" popoverTarget={id} aria-haspopup="menu" aria-label={tr("More actions for {name}", { name })} title={tr("More actions")} disabled={running}>
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M2.5 3.8 5 6.3l2.5-2.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
        </button>
      </span>
      <div id={id} ref={pop} className="pop mpop ctx ghp-menu" popover="auto" role="menu" aria-label={tr("Actions for {name}", { name })} onKeyDown={menuKeys}>
        {items.map((it) => (
          <button
            key={it.label} type="button" className="mi" role="menuitem" disabled={!!it.off} title={it.off ?? it.sub}
            onClick={() => {
              pop.current?.hidePopover();
              // The confirm dialog hands focus back to what had it, and the hidden item cannot take it.
              btn.current?.focus({ preventScroll: true });
              it.go();
            }}
          >
            <span className="nm2">{it.label}</span><small>{it.off ?? it.sub}</small>
          </button>
        ))}
      </div>
    </>
  );
}

function ListBody({ entry, kind, home, busy, running, act, narrow, run, retry, dismiss, readOnly }: {
  entry: { list: GhListView; stale: boolean } | undefined; kind: Kind; home: string; busy: boolean; running: boolean; act: GhAct | null; narrow: boolean;
  run: Run; retry: () => void; dismiss: () => void; readOnly: boolean;
}) {
  const list = entry?.list;
  if (!list) return <p className="ghp-wait ghp-pad-x"><Led size="sm" pattern="calm" />{tr(kind === 'prs' ? "Loading pull requests…" : kind === 'issues' ? "Loading issues…" : kind === 'branches' ? "Loading branches…" : "Loading changes…")}</p>;
  if ('error' in list) {
    return (
      <div className="ghp-note bad ghp-pad-m">
        <p>{list.error}</p>
        <button type="button" className="ghp-go" onClick={retry}>{tr("Try again")}</button>
      </div>
    );
  }
  if (list.kind === 'changes') return null;
  if (!list.items.length) return <p className="ghp-dim ghp-none">{EMPTY[kind]}</p>;
  const busyOn = (src: string) => (act && !act.done && act.src === src ? RUNNING[act.kind] : null);
  const result = (src: string) => <ActResult act={act} srcs={[src]} dismiss={dismiss} />;
  return (
    <ul className="ghp-rows" aria-label={LIST_NAMES[kind]}>
      {list.kind === 'prs' && list.items.map((p: GhPrItem) => (
        <li key={p.number}>
          <div className="ghp-row">
            <PrIcon />
            <div className="m">
              <a href={p.url} target="_blank" rel="noreferrer" title={tr("{name} · open on GitHub", { name: p.title })}>{p.title}</a>
              {/* The number leads the meta line so a clamped title never hides it. */}
              <small>{[`#${p.number}`, p.branch, p.mine ? tr("you") : p.author, p.draft && tr("draft"), p.checks === 'fail' ? tr("checks failing") : p.checks === 'pending' && tr("checks running"), p.review === 'requested' ? tr("review requested") : p.review === 'approved' ? tr("approved") : p.review === 'changes' && tr("changes requested")].filter(Boolean).join(' · ')}</small>
            </div>
            {p.current ? <span className="ghp-tag">{tr("this branch")}</span> : !readOnly && (
              <RowActs
                name={`#${p.number}`} busy={busyOn(`pr:${p.number}`)} running={running}
                prim={{ label: tr("New session"), sub: tr("Open #{n} in a new session, in its own folder", { n: p.number }), go: () => run(`pr:${p.number}`, { kind: 'open-pr', number: p.number }) }}
                items={[{
                  label: tr("Check out here…"), sub: tr("Switches this session's folder to the PR"), off: busy ? BUSY_WHY : undefined,
                  go: () => run(`pr:${p.number}`, { kind: 'checkout-pr', number: p.number }, p.branch),
                }]}
              />
            )}
          </div>
          {result(`pr:${p.number}`)}
        </li>
      ))}
      {list.kind === 'issues' && list.items.map((i: GhIssueItem) => (
        <li key={i.number}>
          <div className="ghp-row">
            <IssueIcon />
            <div className="m">
              <a href={i.url} target="_blank" rel="noreferrer" title={tr("{name} · open on GitHub", { name: i.title })}>{i.title}</a>
              <small>{[`#${i.number}`, i.labels.join(', '), i.assignedToMe && tr("assigned to you"), i.comments > 0 && tr(i.comments === 1 ? "{n} comment" : "{n} comments", { n: i.comments }), tr("updated {when}", { when: ago(Date.parse(i.updatedAt)) })].filter(Boolean).join(' · ')}</small>
            </div>
            <button type="button" className="ghp-go" title={tr("Puts a prompt about this issue in the message box")} onClick={() => draft(`Work on issue #${i.number}: ${i.title} (${i.url})`, narrow)}>{tr("Work on it")}</button>
          </div>
        </li>
      ))}
      {list.kind === 'branches' && list.items.map((b: GhBranchItem) => (
        <li key={b.name}>
          <div className="ghp-row">
            <GitBranchIcon />
            <div className="m">
              <span className="mono" title={b.name}>{b.name}</span>
              <small>{[b.isDefault && 'default', b.updatedAt && ago(Date.parse(b.updatedAt))].filter(Boolean).join(' · ')}</small>
            </div>
            {/* git refuses to switch to, open or delete a branch checked out in any folder, so these rows only say where. */}
            {b.current ? <span className="ghp-tag" title={tr("Checked out in this session's folder, so it cannot be switched to, opened in a new session or deleted")}>{tr("current")}</span>
              : b.worktree ? <span className="ghp-tag off" aria-disabled="true" title={tr("Open in {path}. Checked out there, so it cannot be switched to, opened in a new session or deleted here", { path: tilde(b.worktree, home) })}>{tr("in worktree")}</span>
              : !readOnly && (
                <RowActs
                  name={b.name} busy={busyOn(`br:${b.name}`)} running={running}
                  prim={{ label: tr("Switch"), sub: tr("Switch to {branch}", { branch: b.name }), off: busy ? BUSY_WHY : undefined, go: () => run(`br:${b.name}`, { kind: 'checkout', branch: b.name }) }}
                  items={[
                    { label: tr("Open in a new session…"), sub: tr("In its own folder; this session's folder stays"), go: () => run(`br:${b.name}`, { kind: 'open-branch', branch: b.name }) },
                    {
                      label: tr("Delete branch…"), sub: tr("Local branch only; GitHub's copy stays"), off: b.isDefault ? tr("Not available for the default branch") : undefined,
                      go: () => run(`br:${b.name}`, { kind: 'delete-branch', branch: b.name }),
                    },
                  ]}
                />
              )}
          </div>
          {result(`br:${b.name}`)}
        </li>
      ))}
    </ul>
  );
}
