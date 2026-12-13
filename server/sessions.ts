import { randomUUID } from 'node:crypto';
import { tr } from './i18n.ts';
import { accountForFolder, claudeAccount, hasClaudeAccounts, listClaudeAccounts, requireAccountRegistry } from './claudeAccounts.ts';
import { pinThread, threadAccount } from './threadAccounts.ts';
import { claudeHistory } from './claudeHistory.ts';
import { claudeModels } from './claudeModels.ts';
import { say } from './modelText.ts';
import { sessionWrap } from './untrusted.ts';
import { appendFile, mkdir } from 'node:fs/promises';
import { basename, sep } from 'node:path';
import { deleteSession, listSessions, tagSession } from '@anthropic-ai/claude-agent-sdk';
import type { SDKRateLimitInfo, SDKSessionInfo, SessionMessage } from '@anthropic-ai/claude-agent-sdk';
import { Session, oneLine, shortTitle, type Held, type Hub } from './session.ts';
import { earlierMessages, historyOf, resumePoint, subagentChecks } from './history.ts';
import { Titles } from './titles.ts';
import { Voice } from './voice.ts';
import { Phone } from './phone.ts';
import { closeNotes } from './notes.ts';
import { CommandCache } from './commands.ts';
import { Dismissals } from './dismissals.ts';
import { expand, gitBranch, hasSubdirs, isDir } from './dirs.ts';
import { config } from './config.ts';
import { removeSessionFiles } from './files.ts';
import { forgetMcp } from './mcp.ts';
import { tuning } from './profile.ts';
import { search } from './search/index.ts';
import { ARCHIVED_TAG, CODEX_EFFORTS, EFFORTS, MODEL_IDS, MODES, PROVIDER_CAPS, codexDefault, providerOf, type CodexModel, type Provider, type Effort, type Folder, type LimitKey, type Limits, type PastSession, type SessionSummary, type Settings } from './protocol.ts';
import { Workspace, interruptNote, tabSavedId, validEffort, type Tab } from './workspace.ts';
import { CodexError, codex } from './codex/client.ts';
import { codexAccount } from './codex/account.ts';
import { connectFor, connect } from './connect.ts';
import { CodexPast } from './codex/past.ts';
import { codexHistory } from './codex/history.ts';
import { archiveThread, deleteThread, forkThread, readThread, setThreadName, unarchiveThread } from './codex/threads.ts';
import type { Thread } from './codex/types.ts';
import { LineageStore, type Worktree } from './lineage.ts';
import { moveTranscript } from './branch.ts';
import { transcriptCwd, transcriptPath } from './watch.ts';
import { addBranchWorktree, addWorktree, blockedRemove, dropFreshWorktree, removeWorktree, repoKey, sourceFolder, worktreeSource } from './worktree.ts';
import { saveHandoff, visualContext, type HandoffDoc } from './session/handoff.ts';
import type { ManageArgs, SessionTransfer } from './appTools.ts';
import { GroupStore } from './groups.ts';
import { digestText, overviewText, pageText, parkedText } from './sessionText.ts';
import { CommanderWatch } from './commanderWatch.ts';
import { Pairs } from './pairs.ts';
import { awayOf, markSwitches, mergeTimed, switchLinks, type SidesRecord } from './providerSwitch.ts';
import { ColdLog } from './coldLog.ts';
import { readRollout } from './codex/rollout.ts';
import { OpencodeError, opencode } from './opencode/client.ts';
import { opencodeHistory } from './opencode/history.ts';
import { OpencodePast } from './opencode/past.ts';
import { opencodeAccount } from './opencode/account.ts';
import type { GroupState, PairBrief, ServerMessage, SessionOrigin, TimedEvent, Upload } from './protocol.ts';

type UnsentNotice = Extract<ServerMessage, { type: 'notice' }>;

// Edits made here update the cached list in place, so a re-list only picks up sessions made elsewhere.
const PAST_TTL_MS = 60_000;
const EXIT_WAIT_MS = 3000;
// Read at use time: saving settings replaces config.defaults, and resumed tabs must see the new ones.
const defaults = (): Settings => config.defaults;
// A Claude transcript always reopens on Claude, even when the default model is a Codex one.
const claudeDefaults = (): Settings => config.providerDefaults.claude;

// Claude signed out and Codex signed in: a new tab asking for Claude starts on Codex instead.
const codexOnly = (s: Settings) => providerOf(s.model) === 'claude' && connect.status?.loggedIn === false && !!codexAccount.status?.signedIn;
// Neither Claude nor Codex signed in, and OpenCode has models: a new tab asking for either starts on OpenCode.
const opencodeOnly = (s: Settings) => providerOf(s.model) !== 'opencode' && connect.status?.loggedIn === false && codexAccount.status?.signedIn === false && !!opencodeAccount.status?.connected;
export const tabDefaults = (s: Settings, models: CodexModel[] | null = codexAccount.cachedModels): Settings =>
  codexOnly(s) ? tabDefaults(config.providerDefaults.codex, models)
    : opencodeOnly(s) ? config.providerDefaults.opencode
    : providerOf(s.model) === 'codex' && !s.model && models ? codexDefault(models, s) ?? s : s;

// Distinct project folders, most recent first, skipping ones that are gone.
async function recentFolders(list: { cwd?: string }[]): Promise<Folder[]> {
  const paths = [...new Set(list.flatMap((s) => s.cwd ?? []))];
  const exists = await Promise.all(paths.map(isDir));
  // Transcripts store "HEAD" outside a repo, so ask git for the branch shown today.
  return Promise.all(
    paths.filter((_, i) => exists[i]).map(async (path) => {
      const [branch, hasChildren] = await Promise.all([gitBranch(path), hasSubdirs(path)]);
      return { path, branch, hasChildren };
    }),
  );
}

const titleOf = (s: SDKSessionInfo) => oneLine(s.customTitle || s.summary || s.firstPrompt || 'Untitled', 80);
// The id a closed session is listed under: its transcript, its Codex thread or its OpenCode session.
export const savedIdOf = (s: Session) => tabSavedId(s);

// Claude's first turn can show a file before the session marks its transcript as saved.
const fileSessionIdOf = (s: Session) => s.provider === 'claude' ? s['resumeId'] : savedIdOf(s);

// A tab's place in its group, as the agent tools word it.
const groupMain = () => say('main of a group', 'principal de um grupo');
const subOf = (main: { id: string; name: string }) => say(`sub-session of "${main.name}" (${main.id})`, `subsessão de "${main.name}" (${main.id})`);

// The thread's own model, or the catalog default when it never recorded one.
async function codexModel(t: Thread) {
  if (t.model && providerOf(t.model) === 'codex') return t.model;
  const def = (await codexAccount.models()).find((m) => m.isDefault);
  if (!def) throw new Error('Codex has no default model to resume this thread with.');
  return def.id;
}

// A saved tab's settings, or null when they no longer fit its provider.
const settingsOf = (t: Tab): Settings | null =>
  MODES.includes(t.mode) && providerOf(t.model) === t.provider && validEffort(t.provider, t.effort)
    ? { mode: t.mode, model: t.model, effort: t.effort, speed: t.speed ?? 'standard', codexAgentSpeed: t.codexAgentSpeed }
    : null;

// A restored tab keeps its browser choice, null included; one saved before the choice existed asks on its next browser call.
const choiceOf = (t: Tab) => t.browserChoice ?? null;

const parkedSummary = (t: Tab): SessionSummary => ({
  id: t.id, name: t.name, cwd: t.cwd, branch: t.branch, state: 'idle', needsYou: false, background: false, lastActive: t.lastActive, doneAt: 0,
  mode: t.mode, model: t.model, effort: t.effort, speed: t.speed ?? 'standard', mcp: [], browserChoice: choiceOf(t), provider: t.provider, caps: PROVIDER_CAPS[t.provider], fresh: !t.transcriptId && !t.codexThreadId && !t.opencodeSessionId,
  codexAgentSpeed: t.codexAgentSpeed,
  ...(t.interrupted ? { interrupted: true as const } : {}),
});

function tabOfSession(s: Session): Tab {
  const sum = s.summary();
  const workRoots = s.workRoots.saved();
  return {
    ...(workRoots.length ? { workRoots } : {}),
    ...(s.accountId !== 'main' ? { accountId: s.accountId } : {}),
    id: s.id, cwd: s.cwd, name: s.name, ...(s.spoken ? { spoken: s.spoken } : {}), branch: s.branch, provider: s.provider, transcriptId: s.transcriptId, codexThreadId: s.codexThreadId,
    ...(s.opencodeSessionId ? { opencodeSessionId: s.opencodeSessionId } : {}), mode: s.mode, model: s.model, effort: s.effort, speed: s.speed, lastActive: s.lastActive,
    codexAgentSpeed: s.codexAgentSpeed,
    interrupted: interruptNote(sum.state === 'working', sum.needsYou, sum.background) ?? s.interruptedNote, browserChoice: sum.browserChoice ?? null,
    ...(s.cutTurnNote ? { cutTurn: s.cutTurnNote } : {}),
  };
}

// Branch links a parent's summary carries, newest first; older ones drop off the list.
const BRANCH_LINKS = 12;

const LIMIT_KEYS: LimitKey[] =['five_hour', 'seven_day', 'seven_day_opus', 'seven_day_sonnet', 'seven_day_overage_included'];
// Undocumented in sdk.d.ts, but the CLI sends every window's utilization here (0-1, resetsAt in seconds).
type UnifiedWindows = Partial<Record<string, { utilization?: number; resetsAt?: number }>>;

function mergeLimits(prev: Limits | null, info: SDKRateLimitInfo): Limits {
  const windows = { ...prev?.windows };
  const put = (key: string, utilization: number | undefined, resetsAt: number | undefined) => {
    if (!LIMIT_KEYS.includes(key as LimitKey)) return;
    const w = windows[key as LimitKey];
    windows[key as LimitKey] = {
      pct: typeof utilization === 'number' ? utilization * 100 : (w?.pct ?? null),
      resetsAt: typeof resetsAt === 'number' ? resetsAt * 1000 : (w?.resetsAt ?? null),
    };
  };
  const unified = (info as { unifiedWindows?: UnifiedWindows }).unifiedWindows;
  for (const [key, w] of Object.entries(unified ?? {})) put(key, w?.utilization, w?.resetsAt);
  if (info.rateLimitType) put(info.rateLimitType, info.utilization, info.resetsAt);
  return { windows, status: info.status, type: info.rateLimitType ?? null, resetsAt: info.resetsAt ? info.resetsAt * 1000 : null };
}
export class SessionManager {
  private sessions = new Map<string, Session>();
  private listeners = new Set<() => void>();
  private past: { at: number; list: SDKSessionInfo[]; folders: Folder[] } | null = null;
  private codexPast = new CodexPast();
  private codexFolders: Folder[] = [];
  private opencodePast = new OpencodePast();
  private pastLoad: Promise<void> | null = null;
  private notifyQueued = false;
  private capQueued = false;
  private resuming = new Map<string, Promise<Session>>();
  // Tabs from before a server restart: listed in the dock, loaded on first view, and no CLI until intent.
  private parked = new Map<string, Tab>();
  // Four on-demand transcript snapshots; bounded pages live on disk, dropped on wake, close or eviction.
  private parkedReads = new Map<string, { tab: Tab; log: Promise<{ log: ColdLog; limited: boolean } | null> }>();
  private waking = new Map<string, Promise<Session | undefined>>();
  // Dock order across parked and live tabs.
  private rank = new Map<string, number>();
  private ranks = 0;
  private workspace = new Workspace(() => this.tabs());
  private lineage = new LineageStore();
  readonly groups = new GroupStore();
  readonly pairs = new Pairs({
    tab: id => this.sessions.get(id) ?? this.parked.get(id), get: id => this.sessions.get(id),
    wake: id => this.wake(id), changed: () => this.changed(),
    read: (id, target, before) => this.sessionDigest(id, target, before),
    validateOpen: async ({ folder, model, effort, worktree, account }) => {
      const cwd = expand(folder);
      if (!folder.trim() || !(await isDir(cwd))) throw new Error(tr('Not a folder: {input}', { input: folder }));
      const owner = account ? claudeAccount(account) : await accountForFolder(cwd);
      const provider = providerOf(model);
      const known = validEffort(provider, effort as Effort) && (provider === 'claude'
        ? MODEL_IDS.includes(model) || (await claudeModels(owner.id)).some(m => m.id === model || m.alias === model)
        : provider === 'codex' ? (await codexAccount.models()).some(m => m.id === model)
        : (await opencodeAccount.models()).some(m => m.id === model));
      if (!known) throw new Error(tr('Choose a valid model and effort.'));
      return { folder: cwd, model, effort, worktree, account: owner.id };
    },
    open: (controller, open, handoff, card) => this.openSeeded(controller, { folder: open.folder, instruction: open.instruction, handoff, pair: true, account: open.account,
      worktree: open.worktree, model: open.model, effort: open.effort as Effort, card }, undefined, card.auto ? 'agent' : 'user'),
    roots: (s) => {
      const wt = this.madeWorktree(s.id).wt;
      return wt ? [s.cwd, wt.path] : [s.cwd];
    },
    overview: (id, repo, page) => this.overview(id, repo, page),
  });
  // Source tabs with a branch being made, so a double click cannot fork twice.
  private branching = new Set<string>();
  private limits: Limits | null = null;
  private extraLimits = new Map<string, Limits>();
  private limitListeners = new Set<(l: Limits, accountId?: string) => void>();
  private unsentListeners = new Set<(n: UnsentNotice) => void>();
  readonly titles = new Titles();
  readonly voice = new Voice();
  private phone = new Phone();
  private dismissals = new Dismissals();
  private hub: Hub = {
    titles: this.titles,
    voice: this.voice,
    phone: this.phone,
    commands: new CommandCache(),
    accountDismissed: (id) => this.dismissals.has(id),
    dismissAccount: (id) => {
      this.dismissals.add(id);
      for (const s of this.sessions.values()) s.mapChanged();
    },
    limits: id => id === 'main' ? this.limits : this.extraLimits.get(id) ?? null,
    peers: (id) => this.peers(id),
    peerAsk: (id) => this.sessions.get(id)?.plainAsk() ?? null,
    paired: (target, key) => this.pairs.paired(target, key),
    pairFailed: (id, key, why) => this.pairs.failed(id, key, why),
    pairDelivered: (id, key) => this.pairs.delivered(id, key),
    pairStopped: target => this.pairs.stopped(target),
    pairClosed: target => this.pairs.closed(target),
    pairRequeue: (id, key) => this.pairs.requeue(id, key),
    pairPrompt: (id, key) => this.pairs.prompt(id, key),
    pairNews: id => this.pairs.wakeNews(id),
    pairRows: id => this.pairs.targets(id).map(target => {
      const row = this.sessions.get(target)?.pairRow() ?? { id: target, queued: 0, agents: [], asks: [], more: 0 };
      return {
        ...row, asks: this.pairs.approve.flag(row.asks), result: this.pairs.result(id, target),
        ...(this.pairs.isDirect(target) && { direct: true }),
        ...(this.pairs.approve.isOn(target) && { auto: true }),
      };
    }),
    sessions: (id) => ({
      fileSessionId: () => {
        const session = this.sessions.get(id);
        return session ? fileSessionIdOf(session) : null;
      },
      pair: this.pairs.broker(id),
      ...(hasClaudeAccounts() ? {
        search: async (query: string) => {
          const owner = this.tabAccount(id);
          if (!owner) throw new Error(tr('That session is not open.'));

          const { hits } = await search.query(query, null, owner);
          return JSON.stringify(hits.map(({ id, name, snippet }) => ({ id, name, snippet })));
        },
        read: (target: string) => this.readSession(id, target),
      } : {}),
      open: async (args, signal) => {
        const caller = this.sessions.get(id);
        if (args.pair && caller && this.pairs.pinned(caller)) return this.draftPaired(id, args);
        // "codex" or a Codex id resolves against the account's catalog; a Claude id keeps this tab's effort when it fits.
        if (args.model) {
          const source = this.sessions.get(id);
          if (!source) throw new Error(tr('That session is not open.'));
          const base = { ...source.settings(), ...(args.effort && { effort: args.effort }) };
          // An OpenCode model is checked against its catalog at the new tab's first turn, which falls back to a variant it has.
          if (providerOf(args.model) === 'opencode') args = { ...args, effort: base.effort };
          else if (providerOf(args.model) === 'claude') args = { ...args, effort: EFFORTS.includes(base.effort) ? base.effort : 'high' };
          else {
            const models = await codexAccount.models();
            const pick = codexDefault(args.model === 'codex' ? models : models.filter((m) => m.id === args.model), base);
            if (!pick) throw new Error(say(`Unknown model ${args.model}. Claude: ${MODEL_IDS.join(', ')}. Codex: "codex" for its default, or ${models.map((m) => m.id).join(', ')}.`,
              `Modelo desconhecido: ${args.model}. Claude: ${MODEL_IDS.join(', ')}. Codex: "codex" para o padrão dele, ou ${models.map((m) => m.id).join(', ')}.`));
            args = { ...args, model: pick.model, effort: pick.effort };
          }
        }
        if (args.pair) return this.draftPaired(id, args);
        const s = await this.openSeeded(id, args, signal);
        return say(`Opened session ${s.id} in ${s.cwd}. Its first turn has the handoff and user instruction. Use session_message with this id for follow-ups.`,
          `Sessão ${s.id} aberta em ${s.cwd}. O primeiro turno dela tem o handoff e a instrução do usuário. Use session_message com este id para continuações.`);
      },
      message: async (target, text, signal, files) => {
        return this.groupMessage(id, target, text, 'agent', signal, files);
      },
      summary: async (text, report) => {
        const group = this.groups.of(id);
        // A pair keeps its own notebook; a target's report reaches the controller when its turn ends.
        if (!group && this.pairs.noteScope(id)) {
          if (!text) return this.pairs.readNotes(id) || say('The shared summary is empty.', 'O resumo compartilhado está vazio.');
          this.pairs.addNote(id, text);
          return say('Shared summary updated.', 'Resumo compartilhado atualizado.');
        }
        if (group && (group.accountId ?? 'main') !== this.tabAccount(id)) throw new Error(tr('The target session is unavailable in this Claude account.'));
        if (!text) return this.readGroup(id) || say('The shared summary is empty.', 'O resumo compartilhado está vazio.');
        if (report && group) this.pairs.checkMessage(id, group.main.id);
        const g = this.groups.append(id, text);
        if (report && g.main.id !== id && (this.sessions.has(g.main.id) || this.parked.has(g.main.id))) {
          await this.groupMessage(id, g.main.id, text, 'agent');
        }
        this.changed();
        return say('Shared summary updated.', 'Resumo compartilhado atualizado.');
      },
      manage: (args, signal) => this.manage(id, args, signal),
    }),
    rateLimit: (id, info) => {
      if (id !== 'main') {
        const limits = mergeLimits(this.extraLimits.get(id) ?? null, info);
        this.extraLimits.set(id, limits);
        for (const s of this.sessions.values()) if (s.accountId === id) s.mapChanged();
        for (const fn of this.limitListeners) fn(limits, id);
        return;
      }
      this.limits = mergeLimits(this.limits, info);
      for (const s of this.sessions.values()) s.mapChanged();
      for (const fn of this.limitListeners) fn(this.limits);
    },
    idleRoom: () => [...this.sessions.values()].filter((x) => x.idleCli).length < tuning().idleClis,
    cliIdle: () => {
      if (this.capQueued) return;
      this.capQueued = true;
      queueMicrotask(() => {
        this.capQueued = false;
        this.capIdle();
      });
    },
    groupPins: (id) => this.watch.groupPins(id),
    askSettled: (sessionId, askId, allow, how) => this.watch.settled(sessionId, askId, allow, how),
    relay: (s, e) => { this.watch.relay(s, e); this.pairs.event(s, e); },
    panelChanged: (id) => {
      const owner = this.pairs.owner(id);
      if (owner) this.sessions.get(owner)?.mapChanged();
    },
  };
  // Relays the cards of group children and paired targets to their main or controller.
  private watch = new CommanderWatch({
    groups: this.groups, session: (id) => this.sessions.get(id), parkedSession: (id) => this.parked.get(id),
    log: () => {},
    live: () => undefined,
    exists: () => false,
    on: () => false,
    sessions: () => [...this.sessions.values()].filter((s) => s.accountId === 'main'),
    parked: () => [...this.parked.values()].filter((t) => (t.accountId ?? 'main') === 'main'),
    roots: (s) => {
      const wt = this.madeWorktree(s.id).wt;
      return wt ? [s.cwd, wt.path] : [s.cwd];
    },
    pairScopes: () => this.pairs.scopes(),
    pairScope: (id) => this.pairs.scopeOf(id),
  });

  constructor() {
    for (const t of this.workspace.load()) {
      this.parked.set(t.id, t);
      this.rank.set(t.id, this.ranks++);
    }
    this.pairs.restoreAutopilot();
  }

  private byRank = (a: { id: string }, b: { id: string }) => (this.rank.get(a.id) ?? Infinity) - (this.rank.get(b.id) ?? Infinity);

  private tabs(): Tab[] {
    return [...[...this.sessions.values()].map(tabOfSession), ...this.parked.values()].sort(this.byRank);
  }

  // Least recently used first out; a session that is working, waiting on the user or running agents never counts as idle.
  // A CLI just warmed for typing ranks ahead of used ones, so another tab's turn end does not stop it.
  // One booted on a guessed intent (spare) ranks last, so it never costs another tab its CLI.
  capIdle() {
    const rank = (s: Session) => (s.spareCli ? 0 : s.warmFresh ? 2 : 1);
    const all = [...this.sessions.values()].sort((a, b) => rank(b) - rank(a) || b.usedAt - a.usedAt);
    for (const s of all.filter((x) => x.idleCli).slice(tuning().idleClis)) s.release();
    for (const s of all.filter((x) => x.idleThread).slice(tuning().idleThreads)) s.release();
  }

  // Replays what is known so far, then every change; accountId is set for extra accounts only.
  onLimits(fn: (l: Limits, accountId?: string) => void) {
    if (this.limits) fn(this.limits);
    for (const [id, l] of this.extraLimits) fn(l, id);
    this.limitListeners.add(fn);
    return () => this.limitListeners.delete(fn);
  }

  onUnsent(fn: (n: UnsentNotice) => void) {
    this.unsentListeners.add(fn);
    return () => this.unsentListeners.delete(fn);
  }

  // A message held by a tab that never started: the page that sent it puts it back in its message box.
  private notifyUnsent(h: Held, tab: string) {
    const what = oneLine(h.text || h.files.map((f) => f.name).join(', ') || 'Pasted text', 60);
    const n: UnsentNotice = { type: 'notice', message: tr('"{what}" was not sent: {tab} closed before it started.', { what, tab }), ...(h.cid ? { unsent: h.cid, restore: true as const } : {}) };
    for (const fn of this.unsentListeners) fn(n);
  }

  get(id: string) {
    return this.sessions.get(id);
  }

  // Every open session; the GitHub pane checks whether another one is working in the same checkout.
  openSessions() {
    return this.sessions.values();
  }

  cwdOf(id: string) {
    return this.sessions.get(id)?.cwd ?? this.parked.get(id)?.cwd;
  }

  // The open tab for an id: its own, its transcript (lineage links use those), or the Codex thread a new tab started.
  private openFor(id: string) {
    return this.sessions.get(id) ?? [...this.sessions.values()].find((s) => s.transcriptId === id || s.codexThreadId === id || s.opencodeSessionId === id);
  }

  private parkedFor(id: string) {
    return this.parked.get(id) ?? [...this.parked.values()].find((t) => t.transcriptId === id || t.codexThreadId === id || t.opencodeSessionId === id);
  }

  private isOpencode(id: string) {
    const t = this.openFor(id) ?? this.parkedFor(id);
    return t ? t.provider === 'opencode' : !!this.opencodePast.get(id);
  }

  private isCodex(id: string) {
    const s = this.openFor(id);
    if (s) return s.provider === 'codex';
    const t = this.parkedFor(id);
    return t ? t.provider === 'codex' : !!this.codexPast.get(id);
  }

  // A restored tab loads its history when first viewed; its CLI still starts only on intent.
  wake(id: string): Promise<Session | undefined> {
    const t = this.parked.get(id);
    if (!t) return Promise.resolve(this.sessions.get(id));
    this.dropParkedRead(id);
    let p = this.waking.get(id);
    if (!p) {
      p = this.unpark(t).finally(() => this.waking.delete(id));
      this.waking.set(id, p);
    }
    return p;
  }

  private async unpark(t: Tab) {
    let s: Session;
    try {
      s = await this.restoreTab(t);
    } catch (err) {
      if (this.parked.delete(t.id)) {
        this.rank.delete(t.id);
        this.changed();
      }
      throw err;
    }
    // Closed while it loaded.
    if (!this.parked.delete(t.id)) {
      void s.close();
      return undefined;
    }
    s.lastActive = t.lastActive;
    if (t.workRoots?.length) void s.workRoots.restore(t.workRoots);
    if (t.interrupted) s.markInterrupted(t.interrupted);
    if (t.cutTurn && !t.interrupted?.startsWith('The turn was cut off')) s.markCutTurn(t.cutTurn);
    return this.add(s);
  }

  private async restoreTab(t: Tab): Promise<Session> {
    const account = claudeAccount(t.accountId ?? 'main');
    if (account.id !== 'main' && t.provider === 'claude') await connectFor(account.id).check();
    if (t.provider === 'codex' && t.codexThreadId) return this.codexTab(t.codexThreadId, t);
    if (t.provider === 'opencode' && t.opencodeSessionId) return this.opencodeTab(t.opencodeSessionId, t);
    if (t.provider === 'claude') {
      // A first turn cut off by the restart left a transcript the tab had not recorded yet.
      const tid = t.transcriptId ?? t.id;
      const info = await claudeHistory(t.accountId ?? 'main', 'getSessionInfo', tid);
      if (info) return this.claudeTab(tid, info, t);
      if (t.transcriptId) throw new Error('That session was not found.');
    }
    if (!(await isDir(t.cwd))) throw new Error(`Its folder no longer exists: ${t.cwd}`);
    const settings = settingsOf(t) ?? { ...tabDefaults(defaults()), codexAgentSpeed: t.codexAgentSpeed };
    const s = new Session({ id: t.id, accountId: t.accountId, cwd: t.cwd, name: t.name, branch: await gitBranch(t.cwd), resumeId: null, browserChoice: choiceOf(t), ...settings }, this.changed, this.hub);
    // A tab with no conversation on this provider still has its other provider's turns.
    await this.seedSides(s, [], switchLinks.find(t.transcriptId ?? t.codexThreadId ?? t.opencodeSessionId ?? t.id), (list) => this.watch.withGroupRelays(list, s, t.id));
    return s;
  }

  syncHandoffAt() {
    for (const s of this.sessions.values()) s.syncHandoffAt();
  }

  syncBrowserAgents() {
    for (const s of this.sessions.values()) void s.syncBrowserAgents();
  }

  syncBrowserSupport() {
    for (const s of this.sessions.values()) s.syncBrowserSupport();
  }

  private worktrees() {
    const known = new Map(this.lineage.worktrees().map((w) => [w.path, w]));
    for (const g of this.groups.list()) for (const m of [g.main, ...g.children]) if (m.worktree) known.set(m.worktree.path, m.worktree);
    return known;
  }

  roster(): SessionSummary[] {
    for (const s of this.sessions.values()) { this.groups.bind(s.id, savedIdOf(s), s); this.pairs.bind(s.id, savedIdOf(s)); }
    const rows: [SessionSummary, string | null][] = [
      ...[...this.sessions.values()].map((s): [SessionSummary, string | null] => [s.summary(), s.transcriptId]),
      ...[...this.parked.values()].filter(t => !t.accountId || listClaudeAccounts().some(a => a.id === t.accountId)).map((t): [SessionSummary, string | null] => [parkedSummary(t), t.transcriptId]),
    ];
    const names = new Map(rows.flatMap(([r, tid]) => (tid ? [[tid, r.name] as const] : [])));
    const worktrees = this.worktrees();
    return rows.map(([r, tid]) => {
      const account = claudeAccount(this.sessions.get(r.id)?.accountId ?? this.parked.get(r.id)?.accountId ?? 'main');
      const g = this.groups.of(r.id);
      const row = { ...this.withLineage(r, tid, names, worktrees), pair: this.pairs.summary(r.id) };
      // A sub-session's or opened branch's own worktree, so its menu offers "Delete with its worktree" as a branch's does.
      const wt = row.worktree ? null : (g && [g.main, ...g.children].find((m) => m.id === r.id)?.worktree) || this.lineage.openedWorktree(r.id) || this.lineage.openedWorktree(tid);
      return { ...row, ...(hasClaudeAccounts() ? { accountId: account.id, accountName: account.name } : {}), ...(wt ? { worktree: wt.path, worktreeRepo: worktreeSource(wt, row.cwd, worktrees) } : {}), ...(g ? { group: { id: g.id, mainId: g.main.id } } : {}) };
    }).sort(this.byRank);
  }

  groupState(): GroupState[] {
    // Cleanup counts days, so activity rewrites groups.json at most once an hour per group.
    for (const s of this.sessions.values()) {
      const g = this.groups.of(s.id);
      if (g && s.lastActive - g.touchedAt >= 3600_000) this.groups.touch(g, s.lastActive);
    }
    this.groups.cleanup(config.groupAutoCleanup, new Set([...this.sessions.values()].filter((s) => s.status === 'working').map((s) => s.id)));
    const worktrees = this.worktrees();
    return this.groups.list().map(({ entries, ...g }) => {
      const [main, ...children] = [g.main, ...g.children].map((m) => {
        if (!m.worktree) return m;
        const sourceCwd = worktreeSource(m.worktree, m.cwd, worktrees);
        return sourceCwd === m.worktree.sourceCwd ? m : { ...m, worktree: { ...m.worktree, sourceCwd } };
      });
      return { ...g, main, children, unread: g.revision - g.read, cleanupAt: config.groupAutoCleanup ? g.touchedAt + 30 * 86400_000 : null, cleanupNotice: config.groupAutoCleanup && Date.now() - g.touchedAt >= 23 * 86400_000 };
    });
  }

  async groupMessage(id: string, target: string, text: string, actor: SessionOrigin['actor'], signal?: AbortSignal, files: Upload[] = []) {
    if (target === id) throw new Error(tr('Choose another session.'));
    this.requireSameAccount(id, target);
    if (actor === 'agent') this.pairs.checkMessage(id, target);
    const parked = this.parked.has(target);
    const s = await this.wake(target);
    if (!s) throw new Error(tr('That session is not open.'));
    // Waking can take a while; a sender that gave up meanwhile (a voice call that ended) sends nothing.
    if (signal?.aborted) throw new Error(say('Not sent: the call ended.', 'Não enviada: a chamada terminou.'));
    if (actor === 'agent') this.pairs.checkMessage(id, s.id);
    const g = this.groups.of(id);
    const role = g && this.groups.of(target) === g ? (g.main.id === id ? 'main' : 'child') : 'peer';
    if (role === 'main') this.watch.delegateGroup(s);
    const receipt = parked ? say('The parked session was loaded; the message is accepted to start a turn.', 'A sessão estacionada foi carregada; a mensagem foi aceita para começar um turno.')
      : s.provider === 'codex' && s.status === 'working' ? say('Accepted for Codex delivery; it may enter the running turn or wait for a new turn.', 'Aceita para entrega ao Codex; pode entrar no turno em execução ou esperar um novo.')
      : s.status === 'working' ? say('Accepted into the queue while the session is working.', 'Aceita na fila enquanto a sessão trabalha.') : say('Accepted to start a turn.', 'Aceita para começar um turno.');
    s.send(text, [], files, [], false, undefined, undefined, [], { sessionId: id, role, actor });
    if (g) this.groups.touch(g);
    this.changed();
    const n = files.length;
    return `${say('Session', 'Sessão')} ${s.id}: ${receipt}${n ? say(` Includes ${n} image${n > 1 ? 's' : ''}.`, ` Inclui ${n} ${n > 1 ? 'imagens' : 'imagem'}.`) : ''} ${say('Preparation, handoff or compaction may hold delivery until it ends. Delivery is not confirmed; later failures appear in the target tab.',
      'Preparação, handoff ou compactação podem segurar a entrega até terminarem. A entrega não está confirmada; falhas posteriores aparecem na aba de destino.')}`;
  }

  readGroup(id: string, unreadOnly = false) { const text = this.groups.read(id, unreadOnly); this.changed(); return text; }
  keepGroup(id: string) { this.groups.keep(id); this.changed(); }
  deleteGroup(id: string) { this.groups.delete(id); this.changed(); }
  // Runs after the tab closed and its roster update went out, so it announces the group change itself.
  // Without a saved id, close() already removed the opened record with its worktree, or kept both on purpose.
  private forgetMember(id: string, saved?: string | null) { this.pairs.forget(id); this.groups.forget(id); if (saved) this.lineage.forgetOpened(id, saved); this.changed(); }

  // Every session's map reads its peers on each rebuild, so a live peer's summary is rebuilt only when its peerKey changes.
  // Rows skip lineage; one entry per open session.
  private peerRows = new Map<string, { key: string; row: SessionSummary }>();
  private tabAccount(id: string) {
    if (!hasClaudeAccounts()) return 'main';
    const tab = this.openFor(id) ?? this.parkedFor(id);
    return tab ? tab.accountId ?? 'main' : null;
  }

  private requireSameAccount(caller: string, target: string) {
    if (!hasClaudeAccounts()) return;
    const own = this.tabAccount(caller);
    if (!own || own !== this.tabAccount(target)) throw new Error(tr('The target session is unavailable in this Claude account.'));
  }

  private peers(id: string): SessionSummary[] {
    if (this.peerRows.size > this.sessions.size) for (const k of this.peerRows.keys()) if (!this.sessions.has(k)) this.peerRows.delete(k);
    const out: SessionSummary[] = [];
    const accountId = this.tabAccount(id);
    for (const s of this.sessions.values()) {
      if (s.id === id || s.accountId !== accountId) continue;
      const key = s.peerKey();
      let c = this.peerRows.get(s.id);
      if (c?.key !== key) this.peerRows.set(s.id, (c = { key, row: s.summary() }));
      out.push(c.row);
    }
    for (const t of this.parked.values()) if (t.id !== id && (t.accountId ?? 'main') === accountId) out.push(parkedSummary(t));
    return out.sort(this.byRank);
  }

  // Open tabs show their current names; closed ones the name saved when the branch was made.
  private withLineage(r: SessionSummary, tid: string | null, names: Map<string, string>, worktrees: ReadonlyMap<string, Worktree>): SessionSummary {
    const up = this.lineage.of(tid);
    const kids = this.lineage.childrenOf(tid);
    if (!up && !kids.length) return r;
    return {
      ...r,
      ...(up ? { parent: { id: up.parent, name: names.get(up.parent) ?? up.parentName } } : {}),
      ...(up?.worktree ? { worktree: up.worktree.path, worktreeRepo: worktreeSource(up.worktree, r.cwd, worktrees) } : {}),
      ...(kids.length ? { branches: kids.slice(-BRANCH_LINKS).reverse().map((k) => ({ id: k.child, name: names.get(k.child) ?? k.name })) } : {}),
    };
  }

  // A turn, background agents or background work in any open session.
  anyRunning() {
    for (const s of this.sessions.values()) {
      const r = s.summary();
      if (r.state === 'working' || r.background || r.backgroundWork) return true;
    }
    return false;
  }

  onRoster(fn: () => void) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  // Several changes in one tick become one roster broadcast.
  private changed = () => {
    if (this.notifyQueued) return;
    this.notifyQueued = true;
    queueMicrotask(() => {
      this.notifyQueued = false;
      this.pairs.settled();
      this.watch.tick();
      this.pairs.approve.tick();
      this.workspace.changed();
      for (const s of this.sessions.values()) this.rememberSides(s);
      // An opened tab's worktree record learns its transcript or thread id once it has one.
      for (const s of this.sessions.values()) this.lineage.bindOpened(s.id, savedIdOf(s));
      for (const fn of this.listeners) fn();
      // Other sessions' heads-up list shows this one's state.
      for (const s of this.sessions.values()) s.mapChanged();
    });
  };

  private add(s: Session) {
    if (s.accountId !== 'main' && !listClaudeAccounts().some(account => account.id === s.accountId)) {
      void s.close();
      throw new Error(tr('Claude account unavailable.'));
    }
    this.groups.bind(s.id, savedIdOf(s), s);
    this.sessions.set(s.id, s);
    this.pairs.bind(s.id, savedIdOf(s));
    if (!this.rank.has(s.id)) this.rank.set(s.id, this.ranks++);
    this.changed();
    return s;
  }

  async openNew(path: string, asked: Settings, accountOverride?: string) {
    const cwd = expand(path);
    if (!(await isDir(cwd))) throw new Error(tr('Not a folder: {input}', { input: path }));
    requireAccountRegistry();
    const account = accountOverride ? claudeAccount(accountOverride) : await accountForFolder(cwd);
    if (account.id !== 'main' && providerOf(asked.model) === 'claude') {
      const status = await connectFor(account.id).check();
      if (!status.loggedIn) throw new Error(tr('Sign in to the Claude account “{name}” to use this folder.', { name: account.name }));
    }
    const settings = account.id === 'main' ? tabDefaults(asked, codexOnly(asked) || !asked.model ? await codexAccount.models() : codexAccount.cachedModels) : asked;
    const branch = await gitBranch(cwd);
    const s = new Session({ id: randomUUID(), accountId: claudeAccount(account.id).id, cwd, name: basename(cwd) || cwd, branch, resumeId: null, newSession: true, ...settings }, this.changed, this.hub);
    return this.add(s);
  }

  // A tab that changed provider: both conversations stay linked, so reopening shows both and it can switch back.
  private rememberSides(s: Session) {
    const { away, awayProvider, owed, key } = s.sides();
    if (!away || !awayProvider) return;
    const id = savedIdOf(s);
    switchLinks.put({
      ...(s.accountId !== 'main' ? { accountId: s.accountId } : {}),
      active: s.provider, [s.provider]: { id, model: s.model, effort: s.effort, speed: s.speed, seenAt: null }, [awayProvider]: away, ...(owed ? { owed } : {}), ...(key ? { key } : {}), tab: s.id,
      codexAgentSpeed: s.codexAgentSpeed,
    } as SidesRecord, [id, away.id, s.transcriptId, s.codexThreadId, s.opencodeSessionId, s.id]);
  }

  // Confirmed gone, not a read that failed: Claude has no such transcript, or Codex's app-server answered the read
  // with an error. No answer at all (not installed, not running) is not a confirmation; OpenCode's is its HTTP 404.
  private sideMissing(provider: Tab['provider'], id: string, accountId = 'main') {
    if (provider === 'claude') return claudeHistory(accountId, 'getSessionInfo', id).then((info) => !info, () => false);
    if (provider === 'opencode') return opencode.getSession(id).then(() => false, (err) => err instanceof OpencodeError && err.status === 404);
    return readThread(id).then(() => false, (err) => err instanceof CodexError && err.code !== null);
  }

  // A model pick on an open tab. A model of the other provider takes the tab over in place, keeping its conversation.
  async setModel(s: Session, model: string, effort: Effort, speed?: Settings['speed']) {
    if (providerOf(model) === s.provider) return s.setModel(model, effort, speed);
    const error = await s.switchTo(model, effort, (from, to) => s.switchDivider(from, to));
    if (!error) this.rememberSides(s);
    return error || (speed && s.provider === 'codex' ? s.setSpeed(speed) : null);
  }

  // A tab that changed provider: its other provider's conversation merged in by time. A tab carries only the active
  // provider, so the other side comes from the record when that names this conversation. wrap adds the tab's own rows.
  private async seedSides(s: Session, events: TimedEvent[], saved: SidesRecord | null, wrap: (list: TimedEvent[]) => TimedEvent[]) {
    if (saved && (saved.accountId ?? 'main') !== s.accountId) throw new Error(tr('The target session is unavailable in this Claude account.'));
    this.pairs.bind(s.id, savedIdOf(s));
    const seed = (list: TimedEvent[]) => s.seed(this.pairs.withCards(s, wrap(list)));
    const other = saved && awayOf(saved);
    const own = saved?.[s.provider]?.id;
    const away = other && saved?.active === s.provider && (!own || own === savedIdOf(s)) ? saved[other] : undefined;
    if (!other || !away) return seed(events);
    const { id } = away;
    if (id && threadAccount(id) !== s.accountId) throw new Error(tr('The target session is unavailable in this Claude account.'));
    const theirs = id ? await (async () => {
      if (other === 'codex') return codexHistory(id, s.cwd);
      if (other === 'opencode') return opencodeHistory(id, s.cwd);
      const h = await this.claudeHistory(id, s.cwd, saved?.key, s.accountId);
      const { firstUuid } = h;
      if (!firstUuid) return { events: h.events, earlier: null };
      return {
        events: h.events,
        earlier: async () => {
          const path = await transcriptPath(s.cwd, id, s.accountId);
          const messages = path ? await earlierMessages(path, firstUuid) : [];
          return historyOf(messages, s.cwd, await subagentChecks(messages, async () => path), saved?.key).events;
        },
      };
    })().catch((err) => {
      console.log(`session ${s.id}: its ${other} conversation did not load, so its turns are not shown (${(err as Error).message})`);
      return null;
    }) : null;
    // Nothing came back: a conversation confirmed missing starts new on that provider, owed the whole history.
    const gone = !!id && !theirs?.events.length && (await this.sideMissing(other, id, s.accountId));
    const mine = { events, earlier: s.earlier };
    // Both sides show from the time both are loaded; what is older joins the history that loads on scroll.
    const start = (x: { events: TimedEvent[]; earlier: unknown }) => (x.earlier ? (x.events.find((e) => e.at !== undefined)?.at ?? -Infinity) : -Infinity);
    const from = Math.max(start(mine), theirs ? start(theirs) : -Infinity);
    const split = (list: TimedEvent[]) => {
      const i = from === -Infinity ? 0 : list.findIndex((e) => e.at !== undefined && e.at >= from);
      return i < 0 ? list.length : i;
    };
    const [a, b] = [split(events), split(theirs?.events ?? [])];
    // A divider where the turns pass to the other provider.
    const sides = { mine: { provider: s.provider, model: s.model }, theirs: { provider: other, model: away.model } };
    const merge = (mineList: TimedEvent[], theirList: TimedEvent[]) =>
      markSwitches(mergeTimed(mineList, theirList), new Set(theirList), sides.mine, sides.theirs);
    if (theirs && (mine.earlier || theirs.earlier || a || b)) {
      s.earlier = async () => merge([...(mine.earlier ? await mine.earlier() : []), ...events.slice(0, a)], [...(theirs.earlier ? await theirs.earlier() : []), ...theirs.events.slice(0, b)]);
    }
    seed(theirs ? merge(events.slice(a), theirs.events.slice(b)) : events);
    await s.restoreSides(gone ? { ...away, id: null, seenAt: null } : away, other, saved?.owed ?? null, saved?.key);
  }

  // A setting that changes what the roster message carries was saved.
  rosterChanged() {
    this.changed();
  }

  private groupRole(id: string) {
    const g = this.groups.of(id);
    return !g ? '' : g.main.id === id ? groupMain() : subOf(g.main);
  }

  // session_overview: every other open and parked tab; saved sessions stay in manage_session list.
  private async overview(caller: string, repo?: string, page?: number) {
    const accountId = this.tabAccount(caller);
    const rows = this.roster().filter((r) => r.id !== caller && (r.accountId ?? 'main') === accountId);
    const repos = await Promise.all(rows.map((r) => repoKey(r.cwd)));
    return overviewText(rows.map((row, i) => ({
      row, live: this.sessions.get(row.id), parked: this.parked.get(row.id), repo: repos[i]?.replace(/\/\.git$/, '') ?? null, role: this.groupRole(row.id), worktree: row.worktree ?? null,
    })), repo, page);
  }

  // Parked transcripts load only on a read request, without waking a session.
  private async readSession(caller: string, target: string, before?: number) {
    this.requireSameAccount(caller, target);
    return this.sessionDigest(caller, target, before);
  }

  // Another session's transcript may carry text from files or pages it read.
  private async sessionDigest(caller: string, target: string, before?: number) {
    const text = await this.digestOf(caller, target, before);
    return sessionWrap((this.openFor(target) ?? this.parkedFor(target))?.name ?? '', text);
  }

  private async digestOf(caller: string, target: string, before?: number) {
    const s = this.openFor(target);
    const t = s ? undefined : this.parkedFor(target);
    const id = (s ?? t)?.id;
    if (!id) throw new Error(say(`No open or parked session ${target}. session_overview has their ids; manage_session list covers saved ones.`, `Nenhuma sessão ${target} aberta ou estacionada. session_overview tem os ids; manage_session list cobre as salvas.`));
    if (id === caller) throw new Error(say('That is this session.', 'Essa é esta sessão.'));
    if (t) {
      let cached = this.parkedReads.get(id);
      if (cached?.tab !== t) {
        this.dropParkedRead(id);
        if (this.parkedReads.size >= 4) this.dropParkedRead(this.parkedReads.keys().next().value!);
        cached = { tab: t, log: this.parkedHistory(t) };
        this.parkedReads.set(id, cached);
      }
      const history = await cached.log;
      if (!history) return parkedText(t, this.groupRole(id));
      const { log, limited } = history;
      const page = await log.page(before ?? log.top + 1);
      const saved = { tab: t, events: page.events, older: page.older, limited };
      return before === undefined ? digestText(saved, this.groupRole(id)) : pageText(saved, before);
    }
    return before === undefined ? digestText(s!, this.groupRole(id)) : pageText(s!, before);
  }

  private dropParkedRead(id: string) {
    const cached = this.parkedReads.get(id);
    this.parkedReads.delete(id);
    if (cached) void cached.log.then((history) => history?.log.drop(), () => {});
  }

  // Index a saved snapshot once, so older-page requests read only their cursor range rather than replaying history.
  private async parkedHistory(t: Tab) {
    let events: TimedEvent[] = [];
    let limited = false;
    // No OpenCode history reader yet; the reply falls back to the saved tab information.
    if (t.provider === 'opencode') return null;
    if (t.provider === 'codex') {
      const history = t.codexThreadId ? await readRollout(t.codexThreadId, t.cwd) : null;
      if (!history) return null;
      events = history.events;
      limited = history.limited;
    } else if (t.transcriptId) {
      const h = await this.claudeHistory(t.transcriptId, t.cwd, undefined, t.accountId);
      events = h.events;
      if (h.firstUuid) {
        const path = await transcriptPath(t.cwd, t.transcriptId, t.accountId);
        if (path) {
          const messages = await earlierMessages(path, h.firstUuid);
          events = [...historyOf(messages, t.cwd, await subagentChecks(messages, async () => path)).events, ...events];
        }
      }
    }
    const log = new ColdLog(`session-read-${randomUUID()}`);
    if (!(await log.append(events.map((e, i) => ({ ...e, seq: i + 1, sessionId: t.id }))))) throw new Error('Could not index the parked transcript.');
    return { log, limited };
  }

  // An agent's open_session with pair: checks what it can now and drafts the card; the user's send opens the session.
  private async draftPaired(id: string, args: SessionTransfer & Partial<PairBrief>) {
    const caller = this.sessions.get(id);
    if (!caller) throw new Error(tr('That session is not open.'));
    if (args.subsession || caller.accountId !== 'main' || this.pairs.owner(id)) throw new Error(tr('Only a personal session can control paired sessions.'));
    const pinned = this.pairs.pinned(caller)?.[1].open;
    const cwd = pinned?.folder ?? expand(args.folder);
    if (!(await isDir(cwd))) throw new Error(tr('Not a folder: {input}', { input: args.folder }));
    let account = pinned?.account;
    const requested = args.account;
    if (!pinned && requested) {
      const accounts = listClaudeAccounts();
      const names = accounts.filter(a => a.name.toLowerCase() === requested.toLowerCase());
      account = accounts.find(a => a.id === requested)?.id ?? (names.length === 1 ? names[0].id : undefined);
      if (!account) throw new Error(say('Use a Claude account id or a unique account name.', 'Use o id de uma conta do Claude ou um nome de conta único.'));
    }
    account ??= (await accountForFolder(cwd)).id;
    const { model, effort } = { ...caller.settings(), ...(args.model && { model: args.model }), ...(args.effort && { effort: args.effort }) };
    const { points, skills, search, added } = args;
    const brief = points && skills && search && added ? { points, skills, search, added, ...(args.eval && { eval: true }) } : undefined;
    const open = { folder: cwd, model, effort, worktree: !!args.worktree, instruction: args.instruction, account };
    return this.pairs.draftOpen(id, open, args.handoff ?? '', brief);
  }

  async openSeeded(id: string, args: SessionTransfer, signal?: AbortSignal, actor: SessionOrigin['actor'] = 'agent') {
    const caller = this.sessions.get(id);
    if (!caller) throw new Error(tr('That session is not open.'));
    const source = caller;
    if (args.subsession) this.groups.canAdd(id);
    if (args.pair && (args.subsession || caller.accountId !== 'main' || this.pairs.owner(id))) throw new Error(tr('Only a personal session can control paired sessions.'));
    if (!args.handoff && source.handoffBusy) throw new Error(tr('Session is busy, try again when it finishes'));
    let cwd = expand(args.folder);
    if (!(await isDir(cwd))) throw new Error(tr('Not a folder: {input}', { input: args.folder }));
    const account = args.pair && args.account ? claudeAccount(args.account) : await accountForFolder(cwd);
    if (!args.pair && account.id !== caller.accountId) throw new Error(tr('The target session is unavailable in this Claude account.'));
    const repo = args.pair ? null : await repoKey(cwd);
    const overlaps = repo && (await Promise.all(this.tabs().map((t) => repoKey(t.cwd)))).includes(repo);
    const own = args.pair ? !!args.worktree : args.subsession ? !!overlaps || !!args.worktree : overlaps ? await source.askWorktree(cwd, signal) : false;
    signal?.throwIfAborted();
    let worktree: Worktree | null = null;
    let tab: Session | null = null;
    let doc: HandoffDoc | null;
    let stopStartup: (() => void) | undefined;
    const rollback = async () => {
      stopStartup?.();
      if (tab) {
        const unsent = tab.takePreHeld();
        await this.close(tab.id);
        this.forgetMember(tab.id);
        for (const h of unsent) this.notifyUnsent(h, tab.name);
      }
      if (worktree) await dropFreshWorktree(worktree);
    };
    try {
      if (own) ({ cwd, worktree } = await addWorktree(cwd, randomUUID().slice(0, 8), sourceFolder(cwd, this.worktrees()), args.pair ? args.instruction : undefined));
      signal?.throwIfAborted();
      tab = await this.openNew(cwd, { ...source.settings(), ...(args.model && { model: args.model, ...(providerOf(args.model) !== source.provider ? { speed: 'standard' as const } : {}) }), ...(args.effort && { effort: args.effort }) }, args.pair ? account.id : undefined);
      if (tab.accountId !== account.id) throw new Error(tr('The target session is unavailable in this Claude account.'));
      // The tab is listed before the handoff is written, so the user can keep working meanwhile.
      tab.prepare(args.handoff ? 'Starting…' : 'Writing handoff…', args.instruction);
      if (args.subsession) this.groups.add({ id, savedId: savedIdOf(source), name: source.name, cwd: source.cwd, provider: source.provider, worktree: null }, { id: tab.id, savedId: savedIdOf(tab), name: tab.name, cwd, provider: tab.provider, worktree }, source.accountId);
      if (args.pair) {
        if (worktree) this.lineage.addOpened(tab.id, worktree);
        await this.pairs.set(id, [...this.pairs.targets(id), tab.id]);
      }
      this.changed();
      // Closing the new tab, or the agent call that asked for it, stops the writer.
      const stop = signal ? AbortSignal.any([tab.prepAbort.signal, signal]) : tab.prepAbort.signal;
      stop.throwIfAborted();
      doc = args.handoff ? await saveHandoff(tab.id, args.handoff) : await source.writeHandoff(stop);
      const visuals = doc ? await visualContext(source.eventsAfter(0)) : '';
      if (doc && visuals) {
        await appendFile(doc.path, visuals);
        doc = { ...doc, text: doc.text + visuals };
      }
      if (this.sessions.get(tab.id) !== tab) throw new Error(tr('It was closed before its handoff was ready.'));
      stop.throwIfAborted();
      // Read after the awaits: of two opens racing for a new group, only the first handoff seeds its summary.
      // A group deleted meanwhile is skipped; inside the try, any failure here still rolls the tab back.
      const group = args.subsession ? this.groups.of(id) : undefined;
      if (group && doc && !group.entries.length) this.groups.append(id, doc.text.slice(0, 2000));
      const summary = args.subsession ? this.groups.read(tab.id) : '';
      if (args.subsession || worktree) {
        const seeded = tab;
        // Spawn errors arrive through consume(); output or a finished turn makes this a normal session.
        const off = seeded.subscribe((e) => {
          // seedSwitch already drained preHeld; keep the tab if closing it would lose queued input.
          if (e.type === 'user' && e.queued) return stopWatch();
          if ((e.type === 'text' && e.delta) || e.type === 'tool' || e.type === 'tool-result' || e.type === 'permission' || e.type === 'turn-end') return stopWatch();
          if (e.type !== 'error') return;
          stopWatch();
          const startup = /^(?:Native CLI binary .*not found|Failed to spawn Claude Code process|Claude Code (?:native binary|executable) (?:not found|at .*failed to launch)|spawn .*\b(?:ENOENT|EACCES|ENOEXEC)\b)/i.test(e.message);
          if (!startup || this.sessions.get(seeded.id) !== seeded) return;
          void rollback().then(() => {
            for (const fn of this.unsentListeners) fn({ type: 'notice', message: tr('"{name}" could not start and was closed: {error}', { name: seeded.name, error: e.message }) });
          }, (err) => {
            for (const fn of this.unsentListeners) fn({ type: 'notice', message: tr('"{name}" could not start: {error}. Cleanup failed: {cleanup}', { name: seeded.name, error: e.message, cleanup: err instanceof Error ? err.message : String(err) }) });
          });
        });
        const stopWatch = (): void => {
          off();
          seeded.prepAbort.signal.removeEventListener('abort', stopWatch);
        };
        stopStartup = stopWatch;
        seeded.prepAbort.signal.addEventListener('abort', stopWatch, { once: true });
      }
      if (args.subsession) this.watch.delegateGroup(tab);
      // The client's note card cuts the message at "This message was sent automatically.", so the user sees the handoff and their instruction.
      const rest = say(
        `Work in ${cwd}. Paths in the handoff may belong to the source checkout. Source session: ${caller.id}. ${args.pair ? `You are paired with "${source.name}" (${id}): your final reply goes back to it when you finish, so end with a short report. Read and append decisions with group_summary. ` : ''}${args.subsession ? `You are a sub-session of "${source.name}" (${id}). Do not create sub-sessions. Read and append decisions with group_summary; send a short report with report=true to the parent when done. Shared summary:\n${summary}\n` : ''}Start working on the user instruction now.`,
        `Trabalhe em ${cwd}. Caminhos no handoff podem ser do checkout de origem. Sessão de origem: ${caller.id}. ${args.pair ? `Você está pareada com "${source.name}" (${id}): sua resposta final volta para ela quando você terminar, então termine com um relato curto. Leia e acrescente decisões com group_summary. ` : ''}${args.subsession ? `Você é uma subsessão de "${source.name}" (${id}). Não crie subsessões. Leia e acrescente decisões com group_summary; ao terminar, mande um relato curto à sessão mãe com report=true. Resumo compartilhado:\n${summary}\n` : ''}Comece agora a trabalhar na instrução do usuário.`,
      );
      if (args.pair) this.pairs.expect(id, tab.id, args.instruction, args.card);
      tab.seedSwitch(doc, caller.provider, caller.name, [], `User instruction:\n${args.instruction}\n\n---\nThis message was sent automatically. ${rest}`, { sessionId: caller.id, role: args.subsession ? 'main' : 'peer', actor }, args.files);
    } catch (err) {
      await rollback();
      throw err;
    }
    return tab;
  }

  // A fresh tab with the source's settings in a new worktree on an existing local branch (the GitHub pane's Open).
  // The branch is the user's, so an undo removes only the worktree.
  async openBranch(id: string, branch: string) {
    const src = this.sessions.get(id);
    if (!src) throw new Error(tr('That session is not open.'));
    const { worktree, cwd } = await addBranchWorktree(src.cwd, branch, randomUUID().slice(0, 8), sourceFolder(src.cwd, this.worktrees()));
    try {
      if (src.accountId !== 'main' && (await accountForFolder(cwd)).id !== src.accountId) throw new Error(tr('The target session is unavailable in this Claude account.'));
      const tab = await this.openNew(cwd, src.settings(), src.accountId === 'main' ? 'main' : undefined);
      this.lineage.addOpened(tab.id, worktree);
      this.changed();
      return tab;
    } catch (err) {
      await removeWorktree(worktree).catch((e) => console.log(`open branch: could not undo worktree ${worktree.path}: ${String(e)}`));
      throw err;
    }
  }

  // A model of the other provider on a tab with messages: it takes the same tab over in place.
  async switchProvider(id: string, model: string, effort: Effort) {
    const s = this.sessions.get(id);
    if (!s) throw new Error(tr('That session is not open.'));
    const why = await this.setModel(s, model, effort);
    if (why) throw new Error(why);
    return s;
  }

  // A new tab whose transcript is a saved fork of this one, moved to one of its work roots; the source stays as it is.
  async continueInWorktree(id: string, path: string) {
    const src = this.sessions.get(id);
    if (!src) throw new Error(tr('That session is not open.'));
    if (this.branching.has(id)) throw new Error(tr('A branch of this session is already being made.'));
    this.branching.add(id);
    try {
      const root = await src.workRoots.authorize(path);
      if (!root || root === src.cwd) throw new Error(tr('That worktree is not available for this session.'));
      if (this.sessions.get(id) !== src || !src.canContinueInWorktree(root)) throw new Error(tr('This session cannot continue in that worktree right now.'));
      const cwd = root;
      const title = `${src.name} (branch)`;
      requireAccountRegistry();
      if (src.accountId !== 'main' && cwd !== src.cwd && (await accountForFolder(cwd)).id !== src.accountId) throw new Error(tr('The target session is unavailable in this Claude account.'));
      const settings = src.settings();
      if (src.provider === 'codex' && src.codexThreadId) {
        const { thread } = await forkThread(src.codexThreadId, { ...settings, accountId: src.accountId, cwd, ephemeral: false });
        await thread.close();
        try {
          if (thread.cwd !== cwd) throw new Error(tr('Codex saved the fork in a different folder.'));
          await setThreadName(thread.id, title);
          return this.add(await this.codexTab(thread.id, undefined, settings));
        } catch (err) {
          await deleteThread(thread.id).catch(() => {});
          throw err;
        }
      }
      const tid = src.transcriptId;
      if (!tid) throw new Error(tr('Nothing is saved yet. Send a message first.'));
      const { sessionId: fork } = await claudeHistory(src.accountId, 'forkSession', tid, { dir: src.cwd, title });
      try {
        await moveTranscript(fork, src.cwd, cwd, src.accountId);
      } catch (e) {
        await claudeHistory(src.accountId, 'deleteSession', fork).catch(() => {});
        throw e;
      }
      const info = await claudeHistory(src.accountId, 'getSessionInfo', fork, { dir: cwd });
      if (!info) throw new Error(tr('The branch was saved but could not be read back. Open it from the session list.'));
      pinThread(fork, src.accountId);
      const tab = this.add(await this.claudeTab(fork, info, undefined, settings, true, src.sides().key));
      // Earlier messages still name the source checkout; edits there would land outside this branch.
      tab.noteOnce(say(`This conversation was branched into a git worktree. Work in ${cwd} from now on; paths under ${src.cwd} in earlier messages belong to the original checkout, so do not edit files there.`,
        `Esta conversa foi ramificada para uma worktree do git. Trabalhe em ${cwd} daqui em diante; os caminhos em ${src.cwd} das mensagens anteriores são do checkout original, então não edite arquivos lá.`));
      return tab;
    } finally {
      this.branching.delete(id);
    }
  }

  resume(id: string): Promise<Session> {
    const open = this.openFor(id);
    if (open) return Promise.resolve(open);
    const t = this.parkedFor(id);
    if (t) return this.wake(t.id).then((s) => s ?? Promise.reject(new Error(tr('That session was closed.'))));
    // The away side of a tab that changed provider reopens through the side it moved to.
    // Before its first message there, the side it moved to has no id yet, but its tab may still be open.
    const link = switchLinks.find(id);
    const tab = link?.tab && (this.openFor(link.tab) ?? this.parkedFor(link.tab)) ? link.tab : undefined;
    const active = link?.[link.active]?.id ?? tab;
    if (active && active !== id) return this.resume(active);
    // Two clicks on the same row must not start two processes.
    let p = this.resuming.get(id);
    if (!p) {
      p = this.load(id).finally(() => this.resuming.delete(id));
      this.resuming.set(id, p);
    }
    return p;
  }

  private async load(id: string) {
    if (this.codexPast.get(id)) return this.loadCodex(id);
    // OpenCode 2.x session ids start with ses_, so a row the list has not loaded yet still opens.
    if (this.opencodePast.get(id) || id.startsWith('ses_')) return this.add(await this.opencodeTab(id));
    const owner = threadAccount(id);
    const info = await claudeHistory(owner, 'getSessionInfo', id);
    if (!info) for (const account of listClaudeAccounts().slice(1)) {
      if (account.id === owner) continue;
      const other = await claudeHistory(account.id, 'getSessionInfo', id);
      if (other) {
        pinThread(id, account.id);
        return this.add(await this.claudeTab(id, other));
      }
    }
    // Not a transcript: maybe a Codex thread the cached list has not seen yet.
    if (!info && (await codex.checkBinary()).path) return this.loadCodex(id);
    if (!info) throw new Error('That session was not found.');
    return this.add(await this.claudeTab(id, info));
  }

  // Closed conversations keep settings that are absent from the transcript.
  private keepSettings(t: Pick<Tab, 'provider' | 'transcriptId' | 'codexThreadId' | 'opencodeSessionId' | 'model' | 'effort' | 'speed' | 'codexAgentSpeed'>) {
    const id = tabSavedId(t);
    if (id) this.workspace.remember(id, t.model, t.effort, t.speed, t.codexAgentSpeed);
  }

  // The mode is not kept, so a reopened session never starts in Bypass unasked.
  private closedSettings(id: string): Settings | null {
    const c = this.workspace.recall(id);
    return c && providerOf(c.model) === 'claude' && EFFORTS.includes(c.effort) ? { ...claudeDefaults(), model: c.model, effort: c.effort, codexAgentSpeed: c.codexAgentSpeed } : null;
  }

  // A restored tab keeps its own id, name, settings and browser choice; a branch takes its source's settings and starts
  // from the Settings browser default.
  // replayKey: a branch's source key, since the fork's new id has no switch record of its own.
  private async claudeTab(id: string, info: SDKSessionInfo, tab?: Tab, from?: Settings, newSession = false, replayKey?: string) {
    const accountId = claudeAccount(tab?.accountId ?? threadAccount(id)).id;
    if (accountId !== 'main' && !connectFor(accountId).status) await connectFor(accountId).check();
    const cwd = info.cwd || (await transcriptCwd(id, accountId));
    if (!cwd || !(await isDir(cwd))) throw new Error(`Its folder no longer exists: ${cwd ?? 'unknown'}`);
    const link = switchLinks.find(id);
    const { events, chapters, tools, firstUuid, stopped } = await this.claudeHistory(id, cwd, replayKey ?? link?.key, accountId);
    // The transcript's branch is stale (and "HEAD" outside a repo), so read it live.
    const branch = await gitBranch(cwd);
    const settings = (tab && settingsOf(tab)) || from || this.closedSettings(id) || { ...claudeDefaults(), codexAgentSpeed: link?.codexAgentSpeed };
    const s = new Session(
      {
        id: tab?.id ?? id, accountId, cwd, name: tab?.name ?? shortTitle(titleOf(info)), ...(tab?.spoken ? { spoken: tab.spoken } : {}), branch, resumeId: id, newSession, chapters, tools, firstUuid,
        ...(tab ? { browserChoice: choiceOf(tab) } : {}), ...settings,
      },
      this.changed, this.hub,
    );
    await this.seedSides(s, events, link, (list) => this.watch.withGroupRelays(list, s, id));
    if (stopped && !newSession) s.markCutTurn('You stopped the turn.');
    return s;
  }

  // A Claude transcript as events; firstUuid is set when it starts at a compaction summary, with older messages before it.
  // replayKey: set on tabs that changed provider, so their replay blocks stay out of the user rows.
  private async claudeHistory(id: string, cwd: string, replayKey?: string, accountId = 'main') {
    const messages = await claudeHistory(accountId, 'getSessionMessages', id, { dir: cwd });
    const first = messages[0] as (SessionMessage & { isCompactSummary?: boolean }) | undefined;
    return { ...historyOf(messages, cwd, await subagentChecks(messages, () => transcriptPath(cwd, id, accountId)), replayKey), firstUuid: first?.isCompactSummary ? first.uuid : undefined, stopped: !!resumePoint(messages).at };
  }

  // A Codex thread as a tab whose id is the thread id; its newest turns show now, older ones load as the reader scrolls up.
  private async loadCodex(id: string) {
    return this.add(await this.codexTab(id));
  }

  private async codexTab(id: string, tab?: Tab, from?: Settings) {
    const accountId = claudeAccount(threadAccount(id)).id;
    if (tab && (tab.accountId ?? 'main') !== accountId) throw new Error(tr('The target session is unavailable in this Claude account.'));
    const t = await readThread(id).catch(() => {
      throw new Error('That session was not found.');
    });
    if (!(await isDir(t.cwd))) throw new Error(`Its folder no longer exists: ${t.cwd}`);
    const [history, branch, model] = await Promise.all([codexHistory(id, t.cwd), gitBranch(t.cwd), from?.model ?? codexModel(t)]);
    const name = tab?.name ?? shortTitle(oneLine(t.name || this.codexPast.get(id)?.name || t.preview || 'Untitled', 80));
    const effort = CODEX_EFFORTS.includes(t.reasoningEffort as Effort) ? (t.reasoningEffort as Effort) : 'medium';
    const { events, chapters, tools, earlier } = history;
    const recall = this.workspace.recall(id);
    const link = switchLinks.find(id);
    const settings = (tab && settingsOf(tab)) || from || { mode: defaults().mode, model, effort, speed: recall?.speed ?? 'standard', codexAgentSpeed: link?.codexAgentSpeed ?? recall?.codexAgentSpeed };
    const s = new Session(
      {
        id: tab?.id ?? id, accountId, cwd: t.cwd, name, ...(tab?.spoken ? { spoken: tab.spoken } : {}), branch, resumeId: null, codexThreadId: id, chapters, tools, ...(earlier ? { earlier } : {}),
        ...(tab ? { browserChoice: choiceOf(tab) } : {}), ...settings,
      },
      this.changed, this.hub,
    );
    await this.seedSides(s, events, link, (list) => this.watch.withGroupRelays(list, s, id));
    return s;
  }

  // An OpenCode session as a tab; a history that cannot be read (OpenCode down) leaves the tab empty instead of closing it.
  private async opencodeTab(id: string, tab?: Tab) {
    const accountId = claudeAccount(threadAccount(id)).id;
    if (tab && (tab.accountId ?? 'main') !== accountId) throw new Error(tr('The target session is unavailable in this Claude account.'));
    const row = this.opencodePast.get(id);
    const info = await opencode.getSession(id).then((r) => r.data, (err: unknown) => {
      if (err instanceof OpencodeError && err.status === 404) throw new Error('That session was not found.');
      console.log(`opencode: session ${id} not read (${err instanceof Error ? err.message : String(err)})`);
      return null;
    });
    const cwd = info?.location.directory ?? tab?.cwd ?? row?.cwd;
    if (!cwd || !(await isDir(cwd))) throw new Error(`Its folder no longer exists: ${cwd ?? 'unknown'}`);
    const [history, branch] = await Promise.all([
      info ? opencodeHistory(id, cwd).catch((err: unknown) => (console.log(`opencode: history of ${id} not read (${err instanceof Error ? err.message : String(err)})`), null)) : null,
      gitBranch(cwd),
    ]);
    const model = info?.model ? `opencode:${info.model.providerID}/${info.model.id}` : config.providerDefaults.opencode.model;
    const recall = this.workspace.recall(id);
    const settings = (tab && settingsOf(tab)) || { mode: defaults().mode, model, effort: recall && providerOf(recall.model) === 'opencode' ? recall.effort : config.providerDefaults.opencode.effort, speed: 'standard' as const, codexAgentSpeed: recall?.codexAgentSpeed };
    const s = new Session(
      {
        id: tab?.id ?? id, accountId, cwd, name: tab?.name ?? shortTitle(oneLine(info?.title || row?.name || 'Untitled', 80)), ...(tab?.spoken ? { spoken: tab.spoken } : {}), branch, resumeId: null, opencodeSessionId: id,
        ...(history ? { chapters: history.chapters, tools: history.tools, ...(history.earlier ? { earlier: history.earlier } : {}) } : {}),
        ...(tab ? { browserChoice: choiceOf(tab) } : {}), ...settings,
      },
      this.changed, this.hub,
    );
    const events = history?.events ?? [];
    await this.seedSides(s, events, switchLinks.find(id), (list) => this.watch.withGroupRelays(list, s, id));
    return s;
  }

  // Saved OpenCode rows come from the last listing; they refresh only while the OpenCode server runs anyway.
  async refreshOpencode() {
    return this.opencodePast.refresh();
  }

  // Codex rows refresh only on intent or while the app-server runs anyway; true when the caller should send the list again.
  async refreshCodex(intent: boolean) {
    if (!(await this.codexPast.refresh(intent))) return false;
    this.codexFolders = await recentFolders(this.codexPast.rows.filter((r) => !r.archived));
    return true;
  }

  async pastSessions(accountId = 'main'): Promise<{ sessions: PastSession[]; folders: Folder[] }> {
    if (accountId === 'main' && (!this.past || Date.now() - this.past.at > PAST_TTL_MS)) {
      this.pastLoad ??= (async () => {
        const list = await listSessions({ limit: 500 });
        this.past = { at: Date.now(), list, folders: await recentFolders(list) };
      })().finally(() => (this.pastLoad = null));
      await this.pastLoad;
    }
    const parked = [...this.parked.values()];
    // A tab that changed provider lists once, under the side it is on now.
    const listed = new Set([...this.sessions.keys(), ...parked.flatMap((t) => [t.id, t.transcriptId ?? t.id, t.codexThreadId ?? t.id, t.opencodeSessionId ?? t.id]), ...switchLinks.awayIds()]);
    const source = accountId === 'main' ? this.past!.list : await claudeHistory(accountId, 'listSessions', { limit: 500 });
    if (accountId !== 'main') for (const row of source) pinThread(row.sessionId, accountId);
    const sessions: PastSession[] = source
      .filter((s) => !listed.has(s.sessionId))
      .map((s) => ({
        id: s.sessionId, name: titleOf(s), cwd: s.cwd ?? '', branch: s.gitBranch && s.gitBranch !== 'HEAD' ? s.gitBranch : null,
        lastModified: s.lastModified, archived: s.tag === ARCHIVED_TAG, provider: 'claude',
        ...(accountId !== 'main' && { accountId }),
      }));
    if (accountId === 'main' && !this.codexPast.rows.length && !this.opencodePast.rows.length) return { sessions, folders: this.past!.folders };
    const open = new Set([...listed, ...[...this.sessions.values()].flatMap((s) => [s.codexThreadId ?? [], s.opencodeSessionId ?? []].flat())]);
    const providerRows = [...this.codexPast.rows, ...this.opencodePast.rows].filter(r => !open.has(r.id) && threadAccount(r.id) === accountId);
    const all = [...sessions, ...providerRows.map(r => accountId === 'main' ? r : { ...r, accountId })].sort((a, b) => b.lastModified - a.lastModified);
    if (accountId !== 'main') return { sessions: all, folders: await recentFolders(all.filter(s => !s.archived)) };
    // Folders from both lists, most recent first; open tabs count too, since the lists leave them out.
    const at = new Map<string, number>();
    for (const s of all) if (!s.archived) at.set(s.cwd, Math.max(at.get(s.cwd) ?? 0, s.lastModified));
    for (const s of [...this.sessions.values(), ...parked]) at.set(s.cwd, Math.max(at.get(s.cwd) ?? 0, s.lastActive));
    const claude = new Set(this.past!.folders.map((f) => f.path));
    const folders = [...this.past!.folders, ...this.codexFolders.filter((f) => !claude.has(f.path))].sort((a, b) => (at.get(b.path) ?? 0) - (at.get(a.path) ?? 0));
    return { sessions: all, folders };
  }

  // The owner can list every account. Agent tools keep their separate history view.
  async ownerHistory() {
    const past = await this.pastSessions();
    if (!hasClaudeAccounts()) return past;
    const sessions: PastSession[] = past.sessions.map(s => ({ ...s, accountId: 'main', accountName: claudeAccount('main').name }));
    for (const account of listClaudeAccounts().slice(1)) {
      // One account's unreadable history must not hide the others.
      try {
        const history = await this.pastSessions(account.id);
        sessions.push(...history.sessions.map(s => ({ ...s, accountName: account.name })));
      } catch (e) {
        console.error(`history of account ${account.id} not listed: ${e instanceof Error ? e.message : String(e)}`);
      }
    }
    sessions.sort((a, b) => b.lastModified - a.lastModified);
    const known = new Set(past.folders.map(f => f.path));
    return { sessions, folders: [...past.folders, ...await recentFolders(sessions.filter(s => !s.archived && !known.has(s.cwd)))] };
  }

  // The cached past entry for a transcript, if the list is loaded.
  private pastEntry(tid: string) {
    return this.past?.list.find((x) => x.sessionId === tid);
  }

  // A closed session goes back into the cached list (and its folder to the front) instead of forcing a re-list.
  private async remember(s: Session) {
    const tid = savedIdOf(s);
    if (tid && s.provider === 'codex') {
      const old = this.codexPast.get(tid);
      const lastModified = Math.max(old?.lastModified ?? 0, s.wroteAt) || Date.now();
      this.codexPast.put({ id: tid, name: s.name, cwd: s.cwd, branch: s.branch, lastModified, archived: old?.archived ?? false, provider: 'codex' });
    }
    if (tid && s.provider === 'opencode') {
      const old = this.opencodePast.get(tid);
      const lastModified = Math.max(old?.lastModified ?? 0, s.wroteAt) || Date.now();
      this.opencodePast.put({ id: tid, name: s.name, cwd: s.cwd, branch: s.branch, lastModified, archived: old?.archived ?? false, provider: 'opencode' });
    }
    const past = this.past;
    if (!past || !tid || s.accountId !== 'main') return;
    if (s.provider === 'claude') {
      const old = past.list.find((x) => x.sessionId === tid);
      const lastModified = Math.max(old?.lastModified ?? 0, s.wroteAt) || Date.now();
      const entry: SDKSessionInfo = { ...old, sessionId: tid, summary: old?.summary ?? s.name, lastModified, cwd: s.cwd, ...(s.branch ? { gitBranch: s.branch } : {}) };
      past.list = [entry, ...past.list.filter((x) => x !== old)].sort((a, b) => b.lastModified - a.lastModified);
    }
    const folder = past.folders.find((f) => f.path === s.cwd);
    if (folder && !s.wroteAt) return;
    const moved = folder ?? { path: s.cwd, branch: s.branch, hasChildren: await hasSubdirs(s.cwd) };
    past.folders = [moved, ...past.folders.filter((f) => f.path !== s.cwd)];
  }

  // Frees the CLI process and drops the session from the dock; the transcript stays.
  async unpairTarget(id: string) {
    const owner = this.pairs.owner(id);
    if (owner) await this.pairs.set(owner, this.pairs.targets(owner).filter(t => t !== id));
  }

  async close(id: string) {
    const live = this.sessions.get(id);
    const p = this.parked.get(id);
    const tab = live ?? p;
    const orphan = tab && !tabSavedId(tab) ? this.lineage.unsavedOpened(id) : undefined;
    try {
      await this.closeTab(id, live, p);
    } finally {
      if (orphan && tab) await this.dropUnsavedWorktree(id, tab.name, orphan);
    }
  }

  // A tab closed before its first message leaves no saved row to delete it from, so its worktree goes now (the branch stays).
  private async dropUnsavedWorktree(id: string, name: string, w: Worktree) {
    try {
      const why = this.worktreeShared(w, id, id);
      if (why) throw new Error(why);
      await removeWorktree(w);
      this.lineage.forgetOpened(id);
    } catch (err) {
      const message = `Closed "${name}". ${err instanceof Error ? err.message : String(err)}`;
      console.log(`open branch: ${message}`);
      for (const fn of this.unsentListeners) fn({ type: 'notice', message });
    }
  }

  private async closeTab(id: string, live: Session | undefined, p: Tab | undefined) {
    this.dropParkedRead(id);
    if (live) { this.groups.bind(id, savedIdOf(live), live); this.pairs.bind(id, savedIdOf(live)); }
    // With no conversation it can never reopen, so its pair would be stuck.
    const tab = live ?? p;
    if (tab && !tab.transcriptId && !tab.codexThreadId && !tab.opencodeSessionId) this.pairs.forget(id);
    if (p) {
      this.parked.delete(id);
      this.rank.delete(id);
      this.keepSettings(p);
      this.changed();
      return;
    }
    const s = this.sessions.get(id);
    if (!s) return;
    this.keepSettings(s);
    // Its asks abort only after the next tick has dropped their pins, so they are recorded here.
    this.watch.closing(id);
    this.sessions.delete(id);
    this.rank.delete(id);
    this.changed();
    this.voice.clear(id);
    await this.remember(s);
    await Promise.race([s.close(), new Promise((r) => setTimeout(r, EXIT_WAIT_MS))]);
  }

  // A parked tab loads its history first, since the new name is read from every chapter.
  async retitle(id: string) {
    const s = this.openFor(id) ?? (await this.wake(this.parkedFor(id)?.id ?? id));
    if (!s) throw new Error(tr('That session was closed.'));
    const r = await s.nameWhole();
    await this.rename(id, r.name, r.spoken);
  }

  async rename(id: string, title: string, spoken: string | null = null) {
    const s = this.openFor(id);
    const p = s ? undefined : this.parkedFor(id);
    if (s) await s.rename(title, spoken);
    else if (p) {
      p.name = title;
      this.changed();
      if (p.provider === 'codex' && p.codexThreadId) await setThreadName(p.codexThreadId, title);
      else if (p.provider === 'opencode' && p.opencodeSessionId) await opencode.updateSession(p.opencodeSessionId, { title });
      else if (p.provider === 'claude' && p.transcriptId) await claudeHistory(p.accountId ?? 'main', 'renameSession', p.transcriptId, title);
    } else if (this.codexPast.get(id)) await setThreadName(id, title);
    else if (this.opencodePast.get(id)) await opencode.updateSession(id, { title });
    else await claudeHistory(threadAccount(id), 'renameSession', id, title);
    const row = this.codexPast.get(s?.codexThreadId ?? p?.codexThreadId ?? id);
    if (row) {
      row.name = title;
      this.codexPast.changed();
    }
    const ocRow = this.opencodePast.get(s?.opencodeSessionId ?? p?.opencodeSessionId ?? id);
    if (ocRow) {
      ocRow.name = title;
      this.opencodePast.changed();
    }
    const e = this.pastEntry(s?.transcriptId ?? p?.transcriptId ?? id);
    if (e) e.customTitle = title;
    this.lineage.rename(s?.transcriptId ?? p?.transcriptId ?? id, title);
  }

  // Archiving an open session closes it first; unarchiving leaves it running.
  async setArchived(id: string, archived: boolean) {
    const codexTab = this.isCodex(id);
    const ocTab = !codexTab && this.isOpencode(id);
    const tid = archived ? await this.detach(id) : ((codexTab ? this.openFor(id)?.codexThreadId : ocTab ? this.openFor(id)?.opencodeSessionId : this.sessions.get(id)?.transcriptId) ?? id);
    if (!tid) return;
    if (ocTab) {
      await opencode.updateSession(tid, { archived });
      const row = this.opencodePast.get(tid);
      if (row) {
        row.archived = archived;
        this.opencodePast.changed();
      }
      return;
    }
    if (codexTab) {
      await (archived ? archiveThread(tid) : unarchiveThread(tid));
      const row = this.codexPast.get(tid);
      if (row) {
        row.archived = archived;
        this.codexPast.changed();
      }
      return;
    }
    await claudeHistory(threadAccount(tid), 'tagSession', tid, archived ? ARCHIVED_TAG : null);
    const e = this.pastEntry(tid);
    if (e) e.tag = archived ? ARCHIVED_TAG : undefined;
  }

  // The worktree tarcsweb made for a branch or a sub-session, and the transcript id lineage is keyed by.
  private madeWorktree(id: string) {
    const own = this.openFor(id)?.transcriptId ?? this.parkedFor(id)?.transcriptId ?? id;
    const tabId = (this.openFor(id) ?? this.parkedFor(id))?.id ?? id;
    const g = this.groups.of(tabId) ?? this.groups.of(own);
    const member = g && [g.main, ...g.children].find((m) => m.id === tabId || m.id === id || (m.savedId && (m.savedId === id || m.savedId === own)));
    return { own, wt: this.lineage.of(own)?.worktree ?? member?.worktree ?? this.lineage.openedWorktree(tabId) ?? this.lineage.openedWorktree(own) ?? null };
  }

  // Why the worktree cannot go with the session, or null when it can.
  private async worktreeBlocked(id: string) {
    const { own, wt } = this.madeWorktree(id);
    if (!wt) return 'This session has no worktree made by tarcsweb.';
    return this.worktreeShared(wt, id, own) ?? (await blockedRemove(wt));
  }

  // withWorktree also removes a branch's or sub-session's managed worktree; it is checked before anything closes, so a dirty one keeps the tab.
  // guard: a last check the caller runs right before the tab closes (manage_session's busy refusal).
  async remove(id: string, withWorktree = false, guard?: () => void) {
    const { wt: made } = this.madeWorktree(id);
    const wt = withWorktree ? made : null;
    if (withWorktree) {
      const why = await this.worktreeBlocked(id);
      if (why) throw new Error(why);
    }
    guard?.();
    const codexTab = this.isCodex(id);
    const ocTab = !codexTab && this.isOpencode(id);
    // MCP choices are saved under the tab id, which can differ from the transcript or thread id.
    const live = this.openFor(id);
    const tabId = (live ?? this.parkedFor(id))?.id ?? id;
    const fileSession = live ? fileSessionIdOf(live) : null;
    const tid = await this.detach(id);
    // Its switch record goes too, so the other provider's side lists on its own again.
    switchLinks.forget([id, tabId, tid]);
    // A tab that never sent a message has no transcript but may still have its own worktree.
    if (!tid) {
      if (wt) await removeWorktree(wt);
      if (fileSession) await removeSessionFiles(fileSession);
      this.forgetMember(tabId);
      return forgetMcp([id, tabId]);
    }
    if (codexTab) {
      // Before the thread, as on the Claude path: a worktree git refuses to remove leaves the conversation in place.
      if (wt) await removeWorktree(wt);
      await deleteThread(tid);
      await removeSessionFiles(tid);
      this.forgetMember(tabId, tid);
      this.codexPast.drop(tid);
      return forgetMcp([id, tabId, tid]);
    }
    if (ocTab) {
      if (wt) await removeWorktree(wt);
      await opencode.deleteSession(tid).catch((err: unknown) => {
        if (!(err instanceof OpencodeError && err.status === 404)) throw err;
      });
      await removeSessionFiles(tid);
      this.forgetMember(tabId, tid);
      this.opencodePast.drop(tid);
      return forgetMcp([id, tabId, tid]);
    }
    if (wt) await removeWorktree(wt);
    await claudeHistory(threadAccount(tid), 'deleteSession', tid);
    await removeSessionFiles(tid);
    this.forgetMember(tabId, tid);
    forgetMcp([id, tabId, tid]);
    this.lineage.forget(tid);
    search.forget(tid);
    const past = this.past;
    const gone = this.pastEntry(tid);
    if (!past || !gone) return;
    past.list = past.list.filter((x) => x !== gone);
    if (!past.list.some((x) => x.cwd === gone.cwd)) past.folders = past.folders.filter((f) => f.path !== gone.cwd);
  }

  // Why another session still needs the worktree folder: an open tab working in it, or a branch made without its own worktree.
  private worktreeShared(wt: Worktree, id: string, tid: string): string | null {
    const self = this.openFor(id) ?? this.parkedFor(id);
    const other = [...this.sessions.values(), ...this.parked.values()].find((t) => t !== self && (t.cwd === wt.path || t.cwd.startsWith(wt.path + sep)));
    const name = other?.name ?? this.lineage.childrenOf(tid).find((l) => !l.worktree)?.name;
    return name ? tr('"{name}" still works in {path}, so the worktree stays.', { name, path: wt.path }) : null;
  }

  // manage_session: the dock's actions for an agent in tab caller. Busy tabs are refused rather than stopped mid-turn.
  private async manage(caller: string, args: ManageArgs, signal?: AbortSignal): Promise<string> {

    if (args.action === 'list') return this.listForAgent(caller, args.limit ?? 30);
    const target = args.session_id;
    if (!target) throw new Error(say('Give session_id, from list.', 'Informe session_id, vindo de list.'));
    const open = this.openFor(target);
    const parked = open ? undefined : this.parkedFor(target);
    const tab = open ?? parked;
    const callerAccount = this.tabAccount(caller);
    if (!callerAccount) throw new Error(tr('That session is not open.'));
    const saved = tab ? undefined : (await this.pastSessions(callerAccount)).sessions.find((s) => s.id === target);
    if ((tab || saved) && (tab?.accountId ?? saved?.accountId ?? 'main') !== this.tabAccount(caller)) throw new Error(tr('The target session is unavailable in this Claude account.'));
    if (!tab && !saved) throw new Error(say(`No session ${target}. Call list for the ids.`, `Não há sessão ${target}. Chame list para ver os ids.`));
    const name = tab?.name ?? saved!.name;
    const cwd = tab?.cwd ?? saved!.cwd;
    // The saved id outlives the tab, so one closed or reopened while the delete card is up still resolves.
    const key = (tab && tabSavedId(tab)) || target;
    if (args.action === 'unarchive') {
      await this.setArchived(target, false);
      return say(`Unarchived "${name}"; it shows in the session list again.`, `"${name}" desarquivada; ela voltou à lista de sessões.`);
    }
    if (tab?.id === caller) throw new Error(say('A session cannot close, archive or delete itself.', 'Uma sessão não pode fechar, arquivar nem excluir a si mesma.'));
    const refuseBusy = () => {
      const s = this.openFor(key)?.summary();
      if (s && (s.state === 'working' || s.state === 'waiting' || s.background)) {
        throw new Error(say(`"${name}" is busy (a turn, a question for the user or background agents). Ask the user to stop it or wait until it finishes.`,
          `"${name}" está ocupada (um turno, uma pergunta ao usuário ou agentes em segundo plano). Peça ao usuário que a pare ou espere ela terminar.`));
      }
    };
    refuseBusy();
    if (args.action === 'close') {
      if (!tab) throw new Error(say(`"${name}" is not open.`, `"${name}" não está aberta.`));
      await this.close(tab.id);
      return say(`Closed "${name}". Its conversation stays saved.`, `"${name}" fechada. A conversa dela continua salva.`);
    }
    if (args.action === 'archive') {
      await this.setArchived(target, true);
      return say(`Archived "${name}"${tab ? ' and closed its tab' : ''}. unarchive brings it back.`, `"${name}" arquivada${tab ? ' e aba fechada' : ''}. unarchive a traz de volta.`);
    }
    // A worktree that cannot go (dirty, shared, not ours) keeps only itself; the session is still deleted.
    let kept = args.worktree ? await this.worktreeBlocked(target) : null;
    const wt = args.worktree && !kept ? this.madeWorktree(target).wt : null;
    const asker = this.sessions.get(caller);
    if (!asker) throw new Error(say('This session is not open.', 'Esta sessão não está aberta.'));
    const gone = wt
      ? tr('Removes its conversation and the worktree folder {path} (its git branch stays). This cannot be undone.', { path: wt.path })
      : tr('Removes its conversation. This cannot be undone.');
    // Autopilot means the user already trusts this session's agent with deletes they asked for.
    const yes = this.pairs.isAutopilot(caller) || await asker.confirmDelete(tr(kept ? 'Delete the session "{name}" in {cwd}? Only the conversation goes: {kept}' : 'Delete the session "{name}" in {cwd}?', { name, cwd, kept: kept ?? '' }), gone, signal);
    if (!yes) throw new Error(say(`The user kept "${name}"; nothing was deleted.`, `O usuário manteve "${name}"; nada foi excluído.`));
    // The card can stay up a while: the tab may have started a turn, or the worktree may have changed.
    if (wt) kept = await this.worktreeBlocked(key);
    await this.remove(key, !!wt && !kept, refuseBusy);
    if (kept) return say(`Deleted "${name}". ${kept}`, `"${name}" excluída. ${kept}`);
    return say(`Deleted "${name}"${wt ? ` and its worktree ${wt.path}` : ''}.`, `"${name}" excluída${wt ? `, com a worktree ${wt.path}` : ''}.`);
  }

  private async listForAgent(caller: string, limit: number) {
    const role = (id: string, saved: string | null) => {
      const g = this.groups.of(id) ?? (saved ? this.groups.of(saved) : undefined);
      if (!g) return '';
      return ` · ${g.main.id === id || (!!saved && g.main.savedId === saved) ? groupMain() : subOf(g.main)}`;
    };
    const wt = (id: string) => {
      const w = this.madeWorktree(id).wt;
      return w ? ` · worktree ${w.path}` : '';
    };
    const accountId = this.tabAccount(caller);
    const tabs = this.tabs().filter((t) => (t.accountId ?? 'main') === accountId).map((t) => {
      const s = this.sessions.get(t.id);
      const saved = tabSavedId(t);
      const state = s ? s.summary().state : 'idle';
      return `- ${t.id} · "${t.name}" · ${t.cwd} · ${t.provider} · ${state}${role(t.id, saved)}${wt(t.id)}${t.id === caller ? say(' · this session', ' · esta sessão') : ''}`;
    });
    const sessions = accountId ? (await this.pastSessions(accountId)).sessions : [];
    const past = sessions.slice(0, limit).map((p) =>
      `- ${p.id} · "${p.name}" · ${p.cwd} · ${p.provider} · ${new Date(p.lastModified).toISOString().slice(0, 16).replace('T', ' ')}${p.archived ? say(' · archived', ' · arquivada') : ''}${role(p.id, p.id)}${wt(p.id)}`);
    return [
      `${say('Open tabs', 'Abas abertas')} (${tabs.length}):`, ...tabs,
      '', say(`Saved sessions, newest first (${past.length} of ${sessions.length}):`, `Sessões salvas, das mais novas para as mais antigas (${past.length} de ${sessions.length}):`), ...(past.length ? past : [say('- none', '- nenhuma')]),
    ].join('\n');
  }

  // Closes the session if open; returns its transcript or thread id, or null when nothing was saved yet.
  private async detach(id: string) {
    const s = this.openFor(id);
    const p = s ? undefined : this.parkedFor(id);
    if (p) {
      await this.close(p.id);
      return tabSavedId(p);
    }
    if (!s) return id;
    const tid = savedIdOf(s);
    await this.close(s.id);
    return tid;
  }

  quitWork() {
    return [...this.sessions.values()].flatMap((s) => s.quitWork() ?? []);
  }

  // Resolves once every session's CLI process is gone.
  async closeAll() {
    this.workspace.final();
    this.lineage.final();
    void this.groups.final();
    void this.pairs.final();
    this.titles.close();
    this.voice.close();
    this.phone.close();
    closeNotes();
    await Promise.all([...this.sessions.values()].map((s) => s.close()));
    for (const id of this.parkedReads.keys()) this.dropParkedRead(id);
    await this.watch.finish();
    await this.pairs.final();
  }
}
