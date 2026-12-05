import { createHash, randomUUID } from 'node:crypto';
import type { AdvisorTotals, ClaimClosing, CommanderRows, ContextUsage, HandoffState, HeadsUp, LimitKey, Limits, PeerAsk, PinnedAsk, SessionMap, SessionSummary, Status, Toast, UiNode } from '../protocol.ts';
import type { SideCalls } from './sideCalls.ts';
import { FG_SHOW_MS, type AgentTracker } from '../agents.ts';
import { APP_TOOLS, EDIT_TOOLS, VISUAL_MODE, toolName } from '../tools.ts';
import { oneLine } from '../text.ts';
import { tuning } from '../profile.ts';
import { FOREVER } from '../dismissals.ts';
import { waitingText, type Ask } from './asks.ts';
import { guard } from './util.ts';
import { diffRows } from './panelFeed.ts';
import { linkNoteText, links } from '../link/manager.ts';

export const TOAST_MS = 5000;
const CTX_WARN = 60;
// A window's reset time to the minute, so a second of jitter in the CLI's report keeps the same id.
const minute = (ms: number | null) => (ms ? Math.round(ms / 60_000) : 0);
const LIMIT_WARN = 80;
const LIMIT_LABEL: Record<LimitKey, string> = { five_hour: '5-hour', seven_day: 'weekly', seven_day_opus: 'weekly Opus', seven_day_sonnet: 'weekly Sonnet', seven_day_overage_included: 'weekly Fable' };
const tok = (n: number) => (n >= 1e6 ? `${+(n / 1e6).toFixed(1)}M` : n >= 1000 ? `${Math.round(n / 1000)}k` : String(n));
const clock = (ms: number) => new Date(ms).toLocaleString('en-US', { weekday: 'short', hour: 'numeric', minute: '2-digit' });

// The session state the map reads, taken fresh on every build.
export type MapView = {
  status: Status;
  model: string;
  activity: string;
  turnOpen: boolean;
  turnNo: number;
  stuck: boolean;
  slowFolder: boolean;
  handoff: HandoffState | null;
  ctx: ContextUsage | null;
  cost: number | null;
  tokens: number | null;
  compacting: boolean;
  advisor: AdvisorTotals | null;
  compactions: number;
  compactError: string | null;
  lastCompact: { pre: number; post: number | null; trigger: string } | null;
  above: UiNode | null;
  interrupted: string | null;
  cutTurn?: SessionMap['cutTurn'];
  claims: SideCalls['claims'];
  claimClosing: ({ id: string } & ClaimClosing) | null;
};

export type MapHost = {
  id: string;
  cwd: string;
  view: () => MapView;
  cards: () => ReadonlyMap<string, Ask>;
  tracker: () => AgentTracker;
  failedAgents: () => { id: string; name: string; error: string; endedAt: number }[];
  chapters: () => SessionMap['chapters'];
  skills: () => SessionMap['skills'];
  peers: (id: string) => SessionSummary[];
  peerAsk: (id: string) => PeerAsk | null;
  limits: () => Limits | null;
  // Account-wide heads-ups (usage limits): dismissed once for every session, and kept across restarts.
  accountDismissed: (id: string) => boolean;
  dismissAccount: (id: string) => void;
  // The commander's map only: its pinned asks and subagent rows replace the peer heads-ups.
  commander?: () => CommanderRows & { auto: boolean };
  groupPins: () => PinnedAsk[];
};

// The session map the dock and sheet show: chapters, the live line, heads-ups, usage and toasts.
export class MapFeed {
  private host: MapHost;
  private toasts: Toast[] = [];
  private dismissed = new Set<string>();
  private listeners = new Set<(json: string) => void>();
  private timer: ReturnType<typeof setTimeout> | null = null;
  // The scalar part last sent, and each sent chapter's JSON by id in order.
  private last = '';
  private sentChapters = new Map<string, string>();
  private sentAsks = new Map<string, string>();
  private sentAgents = new Map<string, string>();
  // At most PINS_MAX (100) child asks, maintained by the group's watcher.
  private sentGroupAsks = new Map<string, string>();

  constructor(host: MapHost) {
    this.host = host;
  }

  get listening() {
    return this.listeners.size > 0;
  }

  map(): SessionMap {
    const v = this.host.view();
    const c = this.host.commander?.();
    return {
      chapters: this.host.chapters(), now: this.nowText(v), need: this.host.cards().size > 0, headsUps: this.headsUps(v),
      usage: { ctx: v.ctx, cost: v.cost, tokens: v.tokens, compacting: v.compacting, ...(v.advisor ? { advisor: v.advisor } : {}) },
      handoff: v.handoff, toasts: this.toasts.filter((t) => t.until > Date.now()), above: v.above,
      ...(v.cutTurn ? { cutTurn: v.cutTurn } : {}),
      skills: this.host.skills(), ...(c ? { cmdr: { asks: c.asks, agents: c.agents }, cmdrAuto: c.auto } : {}),
      ...(!c ? { groupAsks: this.host.groupPins() } : {}),
    };
  }

  toast(text: string, ms = TOAST_MS) {
    const now = Date.now();
    this.toasts = [...this.toasts.filter((t) => t.until > now).slice(-4), { id: randomUUID(), text, until: now + ms }];
    this.changed();
  }

  // The new client gets the whole map; everyone gets the same serialized patches after that.
  subscribe(fn: (json: string) => void) {
    const full = this.flush(true);
    this.listeners.add(fn);
    fn(full);
    return () => this.listeners.delete(fn);
  }

  // Existing listeners get a patch before the subscriber receives the full map.
  private flush(full: true): string;
  private flush(full?: false): void;
  private flush(full = false) {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    const { chapters, cmdr, groupAsks, ...rest } = this.map();
    const diff = diffRows(chapters, this.sentChapters);
    const asks = cmdr ? diffRows(cmdr.asks, this.sentAsks) : null;
    const agents = cmdr ? diffRows(cmdr.agents, this.sentAgents) : null;
    const group = groupAsks ? diffRows(groupAsks, this.sentGroupAsks) : null;
    const json = JSON.stringify(rest);
    const head = `{"type":"map","sessionId":${JSON.stringify(this.host.id)},${json.slice(1, -1)}`;
    const cmdrOrder = [asks?.order && `"asks":${asks.order}`, agents?.order && `"agents":${agents.order}`].filter(Boolean).join(',');
    const cmdrChanged = !!(asks?.changed.length || agents?.changed.length || cmdrOrder);
    if ((diff.changed.length || diff.order || json !== this.last || cmdrChanged || group?.changed.length || group?.order) && this.listeners.size) {
      const cmdrPart = asks && agents ? `,"cmdr":{"asks":[${asks.changed.join(',')}],"agents":[${agents.changed.join(',')}]}${cmdrOrder ? `,"cmdrOrder":{${cmdrOrder}}` : ''}` : '';
      const groupPart = group ? `,"groupAsks":[${group.changed.join(',')}]${group.order ? `,"groupAskOrder":${group.order}` : ''}` : '';
      const patch = `${head},"full":false,"chapters":[${diff.changed.join(',')}]${diff.order ? `,"chapterOrder":${diff.order}` : ''}${cmdrPart}${groupPart}}`;
      for (const fn of this.listeners) fn(patch);
    }
    this.last = json;
    if (!full) return;
    const cmdrFull = cmdr ? `,"cmdr":{"asks":[${[...this.sentAsks.values()].join(',')}],"agents":[${[...this.sentAgents.values()].join(',')}]}` : '';
    const groupFull = group ? `,"groupAsks":[${[...this.sentGroupAsks.values()].join(',')}]` : '';
    return `${head},"full":true,"chapters":[${[...this.sentChapters.values()].join(',')}]${cmdrFull}${groupFull}}`;
  }

  // Coalesced and deduplicated: streaming text only matters when the live line changes.
  changed() {
    this.timer ??= setTimeout(() => guard('map flush', () => {
      this.timer = null;
      // With nobody listening the sent chapters go stale; the next subscribe reconciles them.
      if (this.listeners.size) this.flush();
    }), tuning().mapMs);
  }

  dismiss(id: string) {
    if (id.startsWith('limit') || id.startsWith(FOREVER)) {
      this.host.dismissAccount(id);
      return;
    }
    // Closing a note's heads-up counts as having seen it, so the dock badge clears too.
    if (id.startsWith('link-note:')) return links.seen(this.host.id);
    this.dismissed.add(id);
    this.changed();
  }

  private nowText(v: MapView) {
    if (v.handoff?.phase === 'writing') return 'Writing the handoff';
    if (v.handoff?.phase === 'handing') return 'Handing over';
    if (v.compacting) return 'Compacting the conversation';
    const ask = this.host.cards().values().next().value;
    if (ask) return waitingText(ask);
    if (v.status === 'working') return v.activity || 'Thinking';
    const { running } = this.host.tracker().procState();
    return running ? `Idle · ${running} process${running > 1 ? 'es' : ''} running` : 'Idle';
  }

  private headsUps(v: MapView): HeadsUp[] {
    const out: HeadsUp[] = [];
    const add = (h: Omit<HeadsUp, 'dismissable'>, dismissable = true) => out.push({ ...h, dismissable });
    for (const [id, a] of this.host.cards()) {
      if (a.tool === APP_TOOLS.round || a.tool === APP_TOOLS.predict || a.tool === APP_TOOLS.upload || a.tool === APP_TOOLS.prototype || a.tool === APP_TOOLS.checklist || a.tool === VISUAL_MODE) {
        const text = a.tool === APP_TOOLS.round ? 'Some questions are waiting for you' : a.tool === APP_TOOLS.predict ? 'A question is waiting for you' : a.tool === APP_TOOLS.upload ? 'A file request is waiting for you'
          : a.tool === APP_TOOLS.checklist ? 'A checklist is waiting for you' : a.tool === VISUAL_MODE ? 'Pick where to build a visual' : 'A prototype is waiting for you';
        add({ id: `choice:${id}`, need: true, text, detail: a.summary, action: { kind: 'review', target: id } }, false);
        continue;
      }
      const what = a.tool === 'Bash' ? 'A command' : EDIT_TOOLS.test(a.tool) ? 'A file edit' : toolName(a.tool);
      add({ id: `perm:${id}`, need: true, text: `${what} is waiting for you`, detail: `${toolName(a.tool)} · ${a.summary}`, action: { kind: 'review', target: id } }, false);
    }
    if (v.claims) {
      const { id, items, why, checks, checkers, extracting, replyId } = v.claims;
      const n = items.length;
      const description = `${n} claim${n === 1 ? '' : 's'}`;
      add({
        id, need: false, text: extracting ? 'Finding checkable claims…' : replyId ? `Reply check · ${description}` : `${description} worth checking`, detail: items[0] ?? '',
        action: { kind: 'challenge', target: this.host.id }, claims: items, claimWhy: why, checks,
        claimCheckers: checkers, claimExtracting: extracting, claimReplyId: replyId, codexReady: checkers.some((c) => c.provider === 'codex'),
      });
    }
    if (v.claimClosing) {
      const { id, items, checks } = v.claimClosing;
      const running = checks.some((check) => check.status === 'running');
      const resolved = items.filter((_, i) => checks.every((check) =>
        check.status === 'done' && check.verdicts.some((v) => v.claim === i + 1 && v.verdict === 'resolved'),
      )).length;
      const text = running ? 'Closing the round…' : `Round closed: ${resolved} resolved, ${items.length - resolved} still open`;
      add({ id, need: false, text, detail: '', action: null, closing: { items, checks } });
    }
    if (v.interrupted && !v.cutTurn) add({ id: 'interrupted', need: false, text: 'Interrupted by a server restart', detail: v.interrupted, action: null });
    // Shown by the app alone: no agent turn starts when a note arrives.
    const unread = links.unread(this.host.id);
    if (unread) {
      const text = unread.count > 1 ? `${unread.name} sent ${unread.count} notes` : `${unread.name} sent a note`;
      add({ id: `link-note:${unread.latest.id}`, need: false, text, detail: oneLine(linkNoteText(unread.latest, unread.name), 160), action: { kind: 'link', target: this.host.id } });
    }
    // One per secret until it expires; the client copies the value it already holds, and the card names it only.
    const live = links.liveSecrets(this.host.id);
    for (const s of live?.secrets ?? []) {
      add({ id: `link-secret:${s.id}`, need: false, text: `${live!.peer} sent ${s.name}`, detail: '', action: { kind: 'link-copy', target: s.id } });
    }
    if (v.stuck && (v.status === 'working' || v.turnOpen)) {
      add({
        id: `stop-stuck:${v.turnNo}`, need: true, text: 'Claude Code is not responding',
        detail: 'Force stop ends its process, and background agents stop with it. The conversation is kept.', action: { kind: 'force-stop', target: this.host.id },
      });
    }
    // The commander shows other sessions through its pinned asks and conversation notes instead.
    const peers = this.host.commander ? [] : this.host.peers(this.host.id);
    for (const p of peers.filter((x) => x.interrupted)) {
      add({ id: `peer:${p.id}:interrupted`, need: false, text: `${p.name} was interrupted`, detail: 'The server restarted while it was working', action: { kind: 'switch', target: p.id } });
    }
    for (const p of peers.filter((x) => x.needsYou)) {
      const ask = this.host.peerAsk(p.id);
      const detail = ask ? `${ask.tool} · ${ask.summary}` : 'Another session is waiting for a permission';
      // Keyed by the ask, so dismissing one never hides the peer's next ask.
      add({ id: `peer:${p.id}:waiting${ask ? `:${ask.id}` : ''}`, need: true, text: `${p.name} needs you`, detail, action: { kind: 'switch', target: p.id }, ...(ask ? { ask } : {}) });
    }
    const limits = this.host.limits();
    if (limits?.status === 'rejected' && limits.type === 'seven_day_overage_included') {
      add({ id: `limit-rejected:${limits.type}:${minute(limits.resetsAt)}`, need: true, text: 'Fable weekly limit reached', detail: `${limits.resetsAt ? `Resets ${clock(limits.resetsAt)} · ` : ''}Other models are still available`, action: null });
    } else if (limits?.status === 'rejected') {
      const label = LIMIT_LABEL[limits.type as LimitKey] ?? 'usage';
      add({ id: `limit-rejected:${limits.type}:${minute(limits.resetsAt)}`, need: true, text: 'Usage limit reached', detail: `The ${label} limit${limits.resetsAt ? ` resets ${clock(limits.resetsAt)}` : ' is used up'}`, action: null });
    }
    for (const p of this.host.tracker().procState().failed) {
      // A Codex or OpenCode agent handles its own quick failures; only a long command is worth a notice.
      const external = p.owner?.kind === 'codex' || p.owner?.kind === 'opencode';
      if (external && (p.ms ?? (p.endedAt ?? 0) - p.startedAt) < FG_SHOW_MS) continue;
      const detail = [external ? oneLine(p.command, 80) : '', p.exit !== null ? `Exit code ${p.exit}` : '', p.summary ?? ''].filter(Boolean).join(' · ') || 'See the log';
      const text = external ? `Command failed in ${p.owner!.label}` : `${oneLine(p.command, 60)} failed`;
      add({ id: `proc:${p.id}`, need: false, text, detail, action: { kind: 'log', target: p.id } });
    }
    for (const a of this.host.failedAgents()) {
      add({ id: `agent-failed:${a.id}:${a.endedAt}`, need: false, text: `${oneLine(a.name, 60)} failed`, detail: oneLine(a.error, 160), action: { kind: 'agent', target: a.id } });
    }
    if (v.slowFolder) {
      const id = `${FOREVER}${createHash('sha1').update(this.host.cwd).digest('hex').slice(0, 16)}`;
      add({ id, need: false, text: 'Slow folder: move it into your Linux home', detail: 'This project is on the Windows drive, where file access from WSL is slow. Moving it into your Linux home folder makes everything faster.', action: null });
    }
    for (const p of peers.filter((x) => x.state === 'done')) {
      add({ id: `peer:${p.id}:done:${p.doneAt}`, need: false, text: `${p.name} finished`, detail: 'A turn ended in another session', action: { kind: 'switch', target: p.id } });
    }
    if (v.compacting) add({ id: 'compacting', need: false, text: 'Compacting the conversation', detail: 'Older turns are being summarized', action: null }, false);
    else if (v.compactError) add({ id: `compact-failed:${v.compactions}`, need: false, text: 'Compaction failed', detail: oneLine(v.compactError, 120), action: null });
    else if (v.lastCompact) {
      const c = v.lastCompact;
      const how = c.trigger === 'handoff' ? 'with a handoff' : c.trigger === 'manual' ? 'by request' : 'automatic';
      const detail = `${tok(c.pre)}${c.post !== null ? ` → ${tok(c.post)}` : ''} tokens · ${how}`;
      add({ id: `compacted:${v.compactions}`, need: false, text: 'Context compacted', detail, action: null });
    }
    if (v.ctx && v.ctx.pct >= CTX_WARN) {
      const band = Math.floor(v.ctx.pct / 10) * 10;
      const at = v.ctx.compactAt !== null ? ` · compacts at ${v.ctx.compactAt}%` : '';
      add({ id: `ctx:${band}`, need: false, text: 'Context is filling up', detail: `${v.ctx.pct}% used${at}`, action: null });
    }
    if (limits && limits.status !== 'rejected') {
      const near = (key: LimitKey) => {
        const w = limits.windows[key];
        return !!w && ((limits.status === 'allowed_warning' && limits.type === key) || (w.pct !== null && w.pct >= LIMIT_WARN));
      };
      for (const [key, w] of Object.entries(limits.windows) as [LimitKey, { pct: number | null; resetsAt: number | null }][]) {
        if (!near(key)) continue;
        // The Fable-only window matters only to a session on Fable, and the overall weekly warning covers it.
        if (key === 'seven_day_overage_included' && (!/fable/.test(v.model) || near('seven_day'))) continue;
        const pct = w.pct !== null ? `${Math.round(w.pct)}% used` : 'Getting close';
        add({
          id: `limit:${key}:${minute(w.resetsAt)}:${w.pct !== null ? Math.floor(w.pct / 10) : 'w'}`, need: false, text: `Close to the ${LIMIT_LABEL[key]} limit`,
          detail: `${pct}${w.resetsAt ? ` · resets ${clock(w.resetsAt)}` : ''}`, action: key === 'seven_day_overage_included' ? { kind: 'model', target: this.host.id } : null,
        });
      }
    }
    return out.filter((h) => !this.dismissed.has(h.id) && !this.host.accountDismissed(h.id));
  }
}
