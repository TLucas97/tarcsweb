import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import { basename, join } from 'node:path';
import { CACHE_DIR } from './config.ts';
import { tr } from './i18n.ts';
import { claudeAccount, hasClaudeAccounts } from './claudeAccounts.ts';
import { say } from './modelText.ts';
import { imageUrl } from './files.ts';
import type { PairBrief, PairDraft, PairOpen, ServerEvent, TimedEvent, Upload } from './protocol.ts';
import { providerOf } from './protocol.ts';
import { mergeTimed } from './providerSwitch.ts';
import { REPORT_MAX, reportSummary, turnReport, type Report } from './pairReport.ts';
import { PAIR_ACCOUNT_TOOL } from './destructive.ts';
import { BLOCK_START, isSessionBlock, sessionAttr, sessionBlock, sessionTail, sessionWrap } from './untrusted.ts';
import type { Session } from './session.ts';
import { PairApprove, type Decision } from './pairApprove.ts';
import { evalNote } from './pairEval.ts';

const NOTEBOOK_MAX = 200;
type Card = Extract<ServerEvent, { type: 'pair-draft' | 'pair-result' }>;
type SavedCard = { controller: string; event: Card; at: number };
type Work = { keys: Set<string>; turns: Report[] | null; ok: boolean };
type OpenSettings = Omit<PairOpen, 'instruction'>;
type OpenRequest = { open: OpenSettings; ready: boolean };

type Host = {
  tab(id: string): { name: string; cwd: string; model: string; effort: string; provider: string; accountId?: string; kind?: string } | undefined;
  get(id: string): Session | undefined;
  wake(id: string): Promise<Session | undefined>;
  changed(): void;
  read(id: string, target: string, before?: number): Promise<string>;
  // Opens the session a sent open draft describes; its first turn reports back on card.
  open(controller: string, open: PairOpen, handoff: string, card: PairDraft): Promise<Session>;
  validateOpen(open: OpenSettings): Promise<OpenSettings>;
  // The folders a session may write in, for the auto-approve checker.
  roots(s: Session): string[];
  overview(id: string, repo?: string, page?: number): Promise<string>;
};

const BRIEF = new URL('../mods/tarcsweb/skills/pair-brief/SKILL.md', import.meta.url);
const family = (tab: { model: string; provider: string }) => /opus|sonnet|haiku|fable/i.exec(tab.model)?.[0].toLowerCase() ?? (tab.provider === 'codex' || /gpt/i.test(tab.model) ? 'codex' : 'other');

export class Pairs {
  private owners = new Map<string, string>();
  private file = join(CACHE_DIR, 'pairs.json');
  private cards: SavedCard[] = []; // Latest 400 cards across controllers.
  private aliases = new Map<string, string>();
  private writing = Promise.resolve();
  private scheduled: Promise<void> | null = null;
  private pending = new Map<string, { controller: string; draft: PairDraft }>();
  private messages = new Map<string, { controller: string; target: string; draft: PairDraft }>();
  // A draft's files as the user saw them, by draft id; only in memory, until its message is done.
  private uploads = new Map<string, Upload[]>();
  private active = new Map<string, Work>();
  private results = new Map<string, string>(); // Indexed from the 400 retained cards.
  private rosterNotes = new WeakMap<Session, string>();
  // The model families whose guide a controller has in context; a compaction drops it.
  private guided = new WeakMap<Session, { compactions: number; families: Set<string> }>();
  private news = new Map<string, string>();
  // Targets whose controller sends without a draft card; same-account targets only.
  private direct = new Set<string>();
  private autopilot = new Set<string>();
  // Up to 200 requests per controller, consumed in delivery order.
  private requests = new WeakMap<Session, Map<string, OpenRequest>>();
  // The shared notebook of each controller and its targets, by controller; at most NOTEBOOK_MAX entries each.
  private notebook = new Map<string, { author: string; text: string; at: number }[]>();
  private host: Host;
  readonly approve: PairApprove;

  constructor(host: Host) {
    this.host = host;
    this.approve = new PairApprove({ get: id => host.get(id), owner: id => this.owner(id), roots: s => host.roots(s), changed: id => host.get(id)?.mapChanged() });
    try {
      const data = JSON.parse(readFileSync(this.file, 'utf8'));
      this.owners = new Map(data.owners);
      this.aliases = new Map(data.aliases);
      this.cards = data.cards;
      // Results saved before the envelope existed get one now.
      // Results saved before the envelope were "\n<name>: <text>"; the name moves into the envelope.
      this.news = new Map((data.news as [string, string][]).map(([id, text]) => {
        // A first migration left the name in the body: from="" then "\n<name>: ".
        if (isSessionBlock(text)) return [id, text.replace(/<session_output from="">\n\n?([^\n:]{1,200}): /g, (_, name: string) => `<session_output from="${sessionAttr(name)}">\n`)];
        const old = /^\n?([^\n:]{1,200}): ([^]*)$/.exec(text);
        return [id, old ? sessionBlock(old[1], old[2]) : sessionBlock('', text)];
      }));
      this.direct = new Set(data.direct ?? []);
      this.autopilot = new Set(data.autopilot ?? []);
      this.notebook = new Map(data.notebook ?? []);
      // Work a target was doing when the server stopped reports when that target's next turn ends; a message still queued
      // then was lost with its process, and its card offers a resend below.
      for (const [target, w] of data.active ?? []) {
        const turns = w.turns ?? (w.reply == null ? null : w.reply ? [{ text: w.reply, summary: reportSummary(w.reply) }] : []);
        this.active.set(target, { keys: new Set(w.keys), turns, ok: w.ok });
      }
      const working = new Set([...this.active.values()].flatMap(w => [...w.keys]));
      this.messages = new Map((data.messages ?? []).filter(([key]: [string]) => working.has(key)));
      for (const { controller, event } of this.cards) {
        if (event.type === 'pair-result') {
          event.summary ??= reportSummary(event.text);
          this.results.set(controller + ' ' + event.target, event.id);
          continue;
        }
        // Signed picture links end with the process.
        if (event.files) event.files = event.files.map(({ name, kind }) => ({ name, kind }));
        // A crash took the queue with it.
        if (event.state === 'queued' || event.state === 'held') Object.assign(event,{ state: event.auto ? 'failed' : 'pending', error: tr('Message was not delivered.') });
        if (event.state !== 'pending') continue;
        if (event.error && this.owners.get(event.target) === controller) this.pending.set(event.id, { controller, draft: event });
        else event.state = 'discarded';
      }
    }
    catch (err) { if ((err as NodeJS.ErrnoException).code !== 'ENOENT') console.error('pairs: unreadable cache', err); }
  }

  bind(id: string, saved: string | null) {
    if (!saved) return;
    const old = this.aliases.get(saved);
    if (old === id) return;
    if (old) {
      if (this.autopilot.delete(old)) this.autopilot.add(id);
      this.owners = new Map([...this.owners].map(([target, owner]) => [target === old ? id : target, owner === old ? id : owner]));
      for (const card of this.cards) {
        if (card.controller === old) card.controller = id;
        if (card.event.target === old) card.event = { ...card.event, target: id };
      }
      this.indexResults();
      for (const p of this.pending.values()) {
        if (p.controller === old) p.controller = id;
        if (p.draft.target === old) p.draft = { ...p.draft, target: id };
      }
      const note = this.news.get(old);
      if (note) { this.news.delete(old); this.news.set(id, note); }
      for (const m of this.messages.values()) {
        if (m.controller === old) m.controller = id;
        if (m.target === old) m.target = id;
      }
      const work = this.active.get(old);
      if (work) { this.active.delete(old); this.active.set(id, work); }
    } else if (!this.summary(id)) return;
    this.aliases.set(saved, id);
    void this.save().catch(console.error);
  }

  withCards(s: Session, events: TimedEvent[]) {
    const cards = this.cards.filter(c => c.controller === s.id).map(c => ({ ...c.event, at: c.at }));
    const first = events.find(e => e.at !== undefined)?.at;
    const older = first === undefined ? [] : cards.filter(c => c.at < first);
    if (older.length && s.wrapEarlier(page => mergeTimed(page, older))) return mergeTimed(events, cards.slice(older.length));
    return mergeTimed(events, cards);
  }

  private indexResults() {
    this.results.clear();
    for (const { controller, event } of this.cards) {
      if (event.type === 'pair-result') this.results.set(controller + ' ' + event.target, event.id);
    }
  }

  result(controller: string, target: string) { return this.results.get(controller + ' ' + target); }

  private emit(controller: string, event: Card) {
    const previous = this.cards.findIndex(c => c.controller === controller && c.event.type === event.type && c.event.id === event.id);
    const at = previous < 0 ? Date.now() : this.cards[previous].at;
    const card = { controller, event, at };
    if (previous < 0) this.cards.push(card);
    else this.cards[previous] = card;
    if (event.type === 'pair-result') this.results.set(controller + ' ' + event.target, event.id);
    if (this.cards.length > 400 && this.cards.shift()?.event.type === 'pair-result') this.indexResults();
    this.host.get(controller)?.pairEvent(event);
    void this.save().catch(console.error);
  }

  targets(id: string) { return [...this.owners].filter(([, owner]) => owner === id).map(([target]) => target); }
  // Each controller and its targets, in the shape the card relay watches.
  scopes() { return [...new Set(this.owners.values())].map(owner => this.scope(owner)); }
  scopeOf(id: string) {
    const owner = this.owner(id) ?? (this.targets(id).length ? id : undefined);
    return owner ? this.scope(owner) : undefined;
  }
  private scope(owner: string) { return { id: 'pair:' + owner, main: { id: owner }, children: this.targets(owner).map(id => ({ id })) }; }
  owner(id: string) { return this.owners.get(id); }
  summary(id: string) {
    const by = this.owner(id);
    if (by) return { by };
    const controls = this.targets(id);
    return this.autopilot.has(id) ? { controls, autopilot: true as const } : controls.length ? { controls } : undefined;
  }

  private requireController(id: string) {
    const tab = this.host.tab(id);
    if (!tab || tab.kind || (tab.accountId ?? 'main') !== 'main') throw new Error(tr('Only a personal session can control paired sessions.'));
    if (this.owner(id)) throw new Error(tr('A paired target cannot control sessions.'));
  }

  set(id: string, targets: string[]) {
    this.requireController(id);
    // A target already in this pair may be closed for now.
    for (const target of targets.filter(t => this.owner(t) !== id)) {
      const t = this.host.tab(target);
      if (!t || t.kind) throw new Error(tr('Choose an available session.'));
      if (target === id) throw new Error(tr('A session cannot pair with itself.'));
      if (this.owner(target)) throw new Error(tr('Another session already controls this target.'));
      if (this.targets(target).length) throw new Error(tr('A controller cannot be a paired target.'));
    }
    if (this.owners.size - this.targets(id).length + targets.length > 500) throw new Error(tr('Pair limit reached.'));
    const previous = this.targets(id);
    for (const target of previous) {
      this.owners.delete(target);
      if (!targets.includes(target)) {
        this.active.delete(target);
        this.direct.delete(target);
        this.approve.forget(target);
        for (const [key, message] of this.messages) if (message.target === target) {
          this.messages.delete(key);
          // It still runs there, but nothing will report on it here.
          this.emit(message.controller, { ...message.draft, state: 'sent' });
        }
      }
    }
    for (const target of targets) this.owners.set(target, id);
    if (this.autopilot.has(id)) {
      for (const target of targets) if (!previous.includes(target)) this.applyAutopilot(target, true);
    }
    for (const target of new Set([...targets, ...previous])) if (previous.includes(target) !== targets.includes(target)) this.host.get(target)?.pairRoleChanged();
    for (const [key, p] of this.pending) if (p.controller === id && !p.draft.open && this.owner(p.draft.target) !== id) this.discard(id, key);
    return this.save();
  }

  forget(id: string) {
    id = this.aliases.get(id) ?? id;
    const targets = this.targets(id);
    // An open controller's cards settle before the target goes.
    for (const [key, p] of this.messages) if (p.target === id && !this.active.get(id)?.keys.has(key)) this.failed(id, key, tr('Message was not delivered.'));
    for (const [key, p] of this.pending) if (p.draft.target === id && p.controller !== id) {
      this.pending.delete(key);
      this.emit(p.controller, { ...p.draft, state: p.draft.error ? 'failed' : 'discarded' });
    }
    this.owners.delete(id);
    this.cards = this.cards.filter(c => c.controller !== id && c.event.target !== id);
    this.indexResults();
    for (const [alias, tab] of this.aliases) if (tab === id) this.aliases.delete(alias);
    for (const [key, p] of this.pending) if (p.controller === id) this.pending.delete(key);
    for (const target of targets) {
      this.owners.delete(target);
      this.approve.forget(target);
      this.host.get(target)?.pairRoleChanged();
    }
    this.approve.forget(id);
    this.active.delete(id);
    for (const [key, p] of this.messages) if (p.controller === id || p.target === id) {
      this.messages.delete(key);
      this.removeDelivery(p.target, key);
    }
    this.news.delete(id);
    this.direct.delete(id);
    this.autopilot.delete(id);
    this.notebook.delete(id);
    void this.save().catch(console.error);
  }

  isDirect(target: string) { return this.direct.has(target); }
  isAutopilot(id: string) { return this.autopilot.has(id); }

  setAutopilot(id: string, on: boolean) {
    this.requireController(id);
    if (on) this.autopilot.add(id);
    else this.autopilot.delete(id);
    for (const target of this.targets(id)) this.applyAutopilot(target, on);
    return this.save();
  }

  // Autopilot is saved but auto-approve lives in memory: on boot, once the tabs are known, its targets get it back.
  restoreAutopilot() {
    for (const id of this.autopilot) for (const target of this.targets(id)) this.applyAutopilot(target, true);
  }

  private applyAutopilot(target: string, on: boolean) {
    const tab = this.host.tab(target);
    const enabled = on && !!tab && (tab.accountId ?? 'main') === 'main';
    if (enabled) this.direct.add(target);
    else this.direct.delete(target);
    if (this.approve.isOn(target) !== enabled) this.approve.set(target, enabled);
  }

  setDirect(id: string, target: string, direct: boolean) {
    this.require(id, target);
    if (direct && (this.host.tab(target)?.accountId ?? 'main') !== 'main') throw new Error(tr('Messages to another account always wait for you to send them.'));
    if (direct === this.direct.has(target)) return;
    if (direct) this.direct.add(target);
    else this.direct.delete(target);
    void this.save().catch(console.error);
  }

  setAuto(id: string, target: string, on: boolean) {
    this.require(id, target);
    if (on && (this.host.tab(target)?.accountId ?? 'main') !== 'main') throw new Error(tr('Auto-approve works only for sessions in your main account.'));
    this.approve.set(target, on);
    this.host.changed();
  }

  // group_summary for a pair: any member reads the controller's notebook or adds a line.
  noteScope(id: string) { return this.owner(id) ?? (this.targets(id).length ? id : undefined); }
  addNote(id: string, text: string) {
    const owner = this.noteScope(id);
    if (!owner) return false;
    const list = this.notebook.get(owner) ?? [];
    list.push({ author: id, text: text.slice(0, 32768), at: Date.now() });
    if (list.length > NOTEBOOK_MAX) list.shift();
    this.notebook.set(owner, list);
    void this.save().catch(console.error);
    return true;
  }
  readNotes(id: string) {
    const owner = this.noteScope(id);
    const list = owner ? this.notebook.get(owner) ?? [] : [];
    if (!list.length) return '';
    // Each line was written by a member's model, which may have read untrusted pages.
    return list.map(n => n.author === id ? n.text : sessionBlock(this.host.tab(n.author)?.name ?? n.author, n.text)).join('\n\n') + '\n' + sessionTail();
  }

  private save() {
    const live = new Set([...this.pending.keys(), ...[...this.messages.values()].map(m => m.draft.id)]);
    for (const id of this.uploads.keys()) if (!live.has(id)) this.uploads.delete(id);
    // Every change reaches the screen, even when it rides on a write already queued.
    this.host.changed();
    if (this.scheduled) return this.scheduled;
    const write = this.writing.then(async () => {
      this.scheduled = null;
      const active = [...this.active].map(([target, w]) => [target, { ...w, keys: [...w.keys] }]);
      const body = JSON.stringify({ owners: [...this.owners], aliases: [...this.aliases], cards: this.cards, news: [...this.news], direct: [...this.direct], autopilot: [...this.autopilot], notebook: [...this.notebook], messages: [...this.messages], active });
      await mkdir(CACHE_DIR, { recursive: true });
      await writeFile(this.file + '.tmp', body);
      await rename(this.file + '.tmp', this.file);
    });
    this.scheduled = write;
    this.writing = write.catch(() => {});
    return write;
  }

  final() { return this.writing; }

  broker(id: string) {
    const caller = this.host.tab(id);
    if (!caller || caller.kind || (caller.accountId ?? 'main') !== 'main' || this.owner(id)) return;
    return {
      // Names and agent briefs are written by the targets' own models.
      list: async () => sessionWrap('', JSON.stringify(this.targets(id).map(target => {
        const tab = this.host.tab(target);
        const live = this.host.get(target);
        return { id: target, name: tab?.name, folder: tab?.cwd, state: live?.summary().state ?? (tab ? 'parked' : 'closed'), agents: live?.agentBrief() ?? [] };
      }))),
      read: async (target: string, before?: number, agent?: string) => {
        this.require(id, target);
        let result: string;
        if (agent) {
          const session = await this.host.wake(target);
          if (!session) throw new Error(tr('That session was closed.'));
          result = JSON.stringify({ detail: session.agentText(agent), activity: await session.agentActivity([[agent, 0]]) });
          result = sessionWrap(this.host.tab(target)?.name ?? '', result);
        } else result = await this.host.read(id, target, before);
        this.require(id, target);
        return result;
      },
      guide: (target?: string, model?: string) => this.guide(id, target, model),
      link: async (action: 'pair' | 'unpair', target: string, call: string | undefined, signal: AbortSignal) => {
        const session = this.host.get(id);
        if (!session || session.provider !== 'opencode' && !session.mainAnswer(call)) throw new Error(say('Only the main thread can pair sessions.', 'Só a conversa principal pode parear sessões.'));
        const t = this.host.tab(target);
        if (action === 'unpair') {
          this.require(id, target);
          await this.set(id, this.targets(id).filter(x => x !== target));
          return say(`Unpaired ${t?.name ?? target}.`, `Despareada: ${t?.name ?? target}.`);
        }
        if (!t) throw new Error(say(`No open or parked session ${target}. manage_session list has the ids.`, `Nenhuma sessão ${target} aberta ou estacionada. manage_session list tem os ids.`));
        if (this.owner(target) === id) return say(`${t.name} is already paired here.`, `${t.name} já está pareada aqui.`);
        const account = t.accountId ?? 'main';
        if (account !== 'main') {
          const name = claudeAccount(account).name;
          const reply = await session.confirmCard(PAIR_ACCOUNT_TOOL, { session: t.name, account: name },
            tr('Pair "{name}" from the {account} account? Its conversation becomes readable here.', { name: t.name, account: name }), signal);
          if (reply?.behavior !== 'allow') throw new Error(say('Not paired: the user did not confirm.', 'Não pareada: o usuário não confirmou.'));
          // The yes covers this session in this account only.
          if ((this.host.tab(target)?.accountId ?? 'main') !== account) throw new Error(say('Not paired: that session changed account.', 'Não pareada: aquela sessão mudou de conta.'));
        }
        await this.set(id, [...this.targets(id), target]);
        return say(`Paired with ${t.name}. Use pair_guide and pair_send to pass work on.`, `Pareada com ${t.name}. Use pair_guide e pair_send para repassar trabalho.`);
      },
      received: (name: string) => this.host.get(id)?.received.findLast(f => f.name === name),
      overview: (repo?: string, page?: number) => this.host.overview(id, repo, page),
      answer: async (target: string, askId: string, decision: Decision, reason: string, call: string | undefined) => {
        const session = this.host.get(id);
        if (!session || session.provider !== 'opencode' && !session.mainAnswer(call)) throw new Error(say('permission_answer works only in the main conversation, not in a subagent.', 'permission_answer só funciona na conversa principal, não em um subagente.'));
        this.require(id, target);
        return this.approve.answer(id, target, askId, decision, reason);
      },
      send: async (target: string, text: string, files: Upload[], call?: string, brief?: PairBrief) => {
        const session = this.host.get(id);
        // OpenCode's main grant denies native subagents. Its separately started agents receive no app grant.
        if (!session || session.provider !== 'opencode' && !session.mainAnswer(call)) throw new Error(say('Only the main thread can draft a paired message.', 'Só a conversa principal pode criar uma mensagem pareada.'));
        this.require(id, target);
        const tab = this.host.tab(target);
        this.checkBrief(session, tab, brief, e => e.target === target);
        return this.draft(id, target, text, files, brief);
      },
    };
  }

  // How to write for this target: the pair-brief skill, with only the section for its model. No target: a session
  // open_session will open, on model (this session's when omitted).
  private async guide(id: string, target?: string, model?: string) {
    const session = this.host.get(id);
    if (target) this.require(id, target);
    const self = this.host.tab(id);
    const pin = !target && session ? this.pinned(session)?.[1].open : undefined;
    model = pin?.model ?? model;
    const tab = target ? this.host.tab(target) : self && { ...self, name: say('the new paired session', 'a nova sessão pareada'),
      ...(model && { model, provider: providerOf(model) }), ...(pin && { effort: pin.effort }) };
    if (!session || !tab) throw new Error(tr('That session was closed.'));
    const compactions = session.compactions;
    const text = (await readFile(BRIEF, 'utf8')).replace(/^---\n[^]*?\n---\n/, '');
    const [body, models = ''] = text.split('\n## Models\n');
    const own = models.split(/\n### /).find(s => s.startsWith(family(tab) + '\n'));
    const known = this.guided.get(session);
    const families = known?.compactions === compactions ? known.families : new Set<string>();
    this.guided.set(session, { compactions, families: families.add(family(tab)) });
    const waiting = [...this.pending.values()].filter(p => p.controller === id && p.draft.target === (target ?? '')).map(p => p.draft.text.slice(0, 200));
    return [
      `Target: ${tab.name}, ${tab.model}, effort ${tab.effort}, ${target ? this.host.get(target)?.summary().state ?? 'parked' : 'not opened yet: open_session with pair drafts its first message'}`,
      waiting.length && `Drafts the user has not sent yet: fold their points into the new message and tell the user it replaces them.\n${JSON.stringify(waiting)}`,
      body.trim(), own && `## Writing for ${own.trim()}`,
    ].filter(Boolean).join('\n\n');
  }

  // A draft needs pair_guide read for the target's model and, unless the session has none, a technique_search since
  // the last draft that `last` matches: it is the step controllers skip most.
  private checkBrief(session: Session, tab: { model: string; provider: string } | undefined, brief: PairBrief | undefined, last: (e: PairDraft) => boolean) {
    const guided = this.guided.get(session);
    if (tab && (guided?.compactions !== session.compactions || !guided.families.has(family(tab)))) throw new Error(say('Not drafted. Read pair_guide for this session, rework the message with it, and call again.', 'Não rascunhado. Leia pair_guide para esta sessão, refaça a mensagem com ele e chame de novo.'));
    if (brief && !/no technique_search|não tem technique_search/i.test(brief.search)) {
      const events = session.eventsAfter(0);
      const from = events.findLastIndex(e => e.type === 'pair-draft' && last(e));
      if (!events.slice(from + 1).some(e => e.type === 'tool' && /technique_search/.test(e.name))) throw new Error(say('Not drafted: no technique_search ran for this message. Search the facets of this task (keywords and a short paraphrase, in English), pick what fits, and call again.',
        'Não rascunhado: nenhum technique_search rodou para esta mensagem. Busque as facetas desta tarefa (palavras-chave e uma paráfrase curta, em inglês), escolha o que serve e chame de novo.'));
    }
  }

  async requestOpen(id: string, settings: OpenSettings, text: string) {
    this.requireController(id);
    const open = await this.host.validateOpen(settings);
    const session = await this.host.wake(id);
    if (!session) throw new Error(tr('That session is not open.'));
    this.requireController(id);
    const requests = this.requests.get(session) ?? new Map<string, OpenRequest>();
    if (requests.size >= 200) throw new Error(tr('Pair limit reached.'));
    const key = randomUUID();
    requests.set(key, { open, ready: false });
    this.requests.set(session, requests);
    const mark = tr('New linked session in {folder} · {model}', { folder: open.folder, model: open.model });
    try {
      session.send([text.trim(), mark].filter(Boolean).join('\n\n'), [], [], [], false, key);
    } catch (err) {
      requests.delete(key);
      throw err;
    }
  }

  pinned(session: Session) {
    for (const entry of this.requests.get(session) ?? []) if (entry[1].ready) return entry;
  }

  async draftOpen(id: string, open: PairOpen, handoff: string, brief: PairBrief | undefined) {
    const session = this.host.get(id);
    if (!session) throw new Error(tr('That session is not open.'));
    this.requireController(id);
    const pinned = this.pinned(session);
    if (pinned) open = { ...pinned[1].open, instruction: open.instruction };
    if (!brief) throw new Error(say('Not drafted: a paired session\'s first message needs points, skills, search and added, as pair_send\'s. Follow pair_guide (no session, with the model), show the user the summary and open points first, then call again.',
      'Não rascunhado: a primeira mensagem de uma sessão pareada precisa de points, skills, search e added, como a do pair_send. Siga o pair_guide (sem session, com o modelo), mostre antes o resumo e os pontos em aberto ao usuário e chame de novo.'));
    this.checkBrief(session, { model: open.model, provider: providerOf(open.model) }, brief, e => !!e.open);
    if (this.pending.size >= 200) throw new Error(tr('Discard a pending draft first.'));
    const account = hasClaudeAccounts() ? claudeAccount(open.account ?? 'main').name : undefined;
    const draft: PairDraft = { type: 'pair-draft', id: randomUUID(), target: '', name: basename(open.folder), account, text: handoff, state: 'pending', brief, open };
    if (pinned) this.requests.get(session)!.delete(pinned[0]);
    // A worktree proposed by the agent still needs the user's card confirmation.
    if (this.autopilot.has(id) && (open.account ?? 'main') === 'main' && (!open.worktree || pinned)) {
      const error = await this.deliverDraft(id, { ...draft, auto: true });
      return error ? say(`Not opened: ${error}`, `Não abriu: ${error}`)
        : say('Opened and sent. The result comes back here when the session finishes. End your turn.', 'Sessão aberta e mensagem enviada. O resultado volta aqui quando ela terminar. Encerre seu turno.');
    }
    this.pending.set(draft.id, { controller: id, draft });
    this.emit(id, draft);
    return say('Drafted. The session opens only when the user sends this card; its result then comes back here. End your turn.',
      'Rascunhado. A sessão só abre quando o usuário enviar este card; depois o resultado volta para cá. Encerre seu turno.');
  }

  checkMessage(from: string, to: string) {
    if (this.owner(to) === from) throw new Error(say('Use pair_send to draft a message for this target.', 'Use pair_send para criar uma mensagem para esta sessão.'));
    if (this.owner(from) === to) throw new Error(say('The controller receives your result when your work finishes.', 'A sessão controladora recebe seu resultado quando o trabalho termina.'));
  }

  require(id: string, target: string) {
    const controller = this.host.tab(id);
    if (!controller || this.owner(target) !== id || (controller.accountId ?? 'main') !== 'main') throw new Error(tr('This session does not control that target.'));
  }

  async draft(id: string, target: string, text: string, files: Upload[] = [], brief?: PairBrief) {
    this.require(id, target);
    const t = this.host.tab(target);
    if (!t) throw new Error(tr('That session was closed.'));
    if (this.pending.size >= 200) throw new Error(tr('Discard a pending draft first.'));
    const account = hasClaudeAccounts() ? claudeAccount(t.accountId ?? 'main').name : undefined;
    const draft: PairDraft = { type: 'pair-draft', id: randomUUID(), target, name: t.name, account, text, state: 'pending', ...(brief && { brief }) };
    if (files.length) {
      draft.files = files.map(f => ({ name: f.name, kind: f.kind, src: f.kind === 'image' ? imageUrl(f.mime, f.data) ?? undefined : undefined }));
      this.uploads.set(draft.id, files);
    }
    const main = (t.accountId ?? 'main') === 'main';
    if (main && this.direct.has(target) && this.autopilot.has(id)) {
      const error = await this.deliverDraft(id, { ...draft, auto: true });
      if (error) return say(`Not sent: ${error}`, `Não enviada: ${error}`);
    } else {
      this.pending.set(draft.id, { controller: id, draft });
      this.emit(id, draft);
      if (!main || !this.direct.has(target)) return say('The user decides whether to send this draft. End your turn.', 'O usuário decide se envia este rascunho. Encerre seu turno.');
      await this.send(id, draft.id, text);
      const card = this.pending.get(draft.id)?.draft;
      if (card) return say(`Not sent: ${card.error}. The draft waits for the user.`, `Não enviada: ${card.error}. O rascunho espera o usuário.`);
    }
    return say('Sent. The result comes back here when that session finishes. End your turn.', 'Enviada. O resultado volta aqui quando aquela sessão terminar. Encerre seu turno.');
  }

  async retarget(id: string, key: string, target?: string, open?: OpenSettings) {
    const pending = this.pending.get(key);
    if (!pending || pending.controller !== id) throw new Error(tr('That draft is no longer pending here.'));
    const draft = pending.draft;
    let next: PairDraft;
    try {
      this.requireController(id);
      if (draft.open && open && !target) {
        const settings = await this.host.validateOpen(open);
        this.requireController(id);
        const account = hasClaudeAccounts() ? claudeAccount(settings.account ?? 'main').name : undefined;
        next = { ...draft, name: basename(settings.folder), account, open: { ...settings, instruction: draft.open.instruction }, error: undefined };
      } else if (!draft.open && target && !open) {
        this.require(id, target);
        const tab = this.host.tab(target);
        if (!tab) throw new Error(tr('That session was closed.'));
        const account = hasClaudeAccounts() ? claudeAccount(tab.accountId ?? 'main').name : undefined;
        next = { ...draft, target, name: tab.name, account, error: undefined };
      } else throw new Error(tr('Choose an available session.'));
    } catch (err) {
      next = { ...draft, error: err instanceof Error ? err.message : String(err) };
    }
    if (this.pending.get(key)?.draft !== draft) return;
    pending.draft = next;
    this.emit(id, next);
  }

  private take(id: string, key: string) {
    const p = this.pending.get(key);
    if (!p || p.controller !== id) throw new Error(tr('That draft is no longer pending here.'));
    this.pending.delete(key);
    return p.draft;
  }

  discard(id: string, key: string) {
    const draft = this.take(id, key);
    this.emit(id, { ...draft, state: 'discarded' });
  }

  async send(id: string, key: string, text: string) {
    const draft = { ...this.take(id, key), text, error: undefined };
    await this.deliverDraft(id, draft);
  }

  private async deliverDraft(id: string, draft: PairDraft) {
    const key = draft.id;
    const text = draft.text;
    if (draft.open) {
      try {
        await this.host.open(id, draft.open, text, draft);
      } catch (err) {
        return this.unsent(id, draft, err instanceof Error ? err.message : String(err));
      }
      return;
    }
    const files = this.uploads.get(key) ?? [];
    // A resend needs a message id of its own.
    const sent = randomUUID();
    try {
      if (files.length !== (draft.files?.length ?? 0)) throw new Error(tr('The attachments were lost. Ask for this message again.'));
      this.require(id, draft.target);
      const target = await this.host.wake(draft.target);
      this.require(id, draft.target);
      if (!target) throw new Error(tr('That session was closed.'));
      if (draft.auto && (target.accountId ?? 'main') !== 'main') throw new Error(tr('Messages to another account always wait for you to send them.'));
      if (this.messages.size >= 200) throw new Error(tr('Pair limit reached.'));
      const held = target.handoffHolds;
      const queued = target.status === 'working';
      this.messages.set(sent, { controller: id, target: target.id, draft });
      if (files.length) this.uploads.set(key, files);
      target.send(text, [], files, [], false, sent);
      if (this.messages.has(sent)) this.emit(id, { ...draft, state: held ? 'held' : queued ? 'queued' : 'sent' });
      else return tr('Message was not delivered.');
    } catch (err) {
      this.messages.delete(sent);
      if (files.length) this.uploads.set(key, files);
      return this.unsent(id, draft, err instanceof Error ? err.message : String(err));
    }
  }

  // Back to an editable draft with the reason, while the pair stands.
  private unsent(controller: string, draft: PairDraft, error: string) {
    const again = !draft.auto && (!!draft.open || this.owner(draft.target) === controller);
    const card: PairDraft = { ...draft, state: again ? 'pending' : 'failed', error };
    if (again) this.pending.set(card.id, { controller, draft: card });
    this.emit(controller, card);
    return error;
  }

  // A target opened by this controller: its first turn reports back like a sent message.
  // card: the open draft the user sent, which becomes the sent card.
  expect(controller: string, target: string, text: string, card?: PairDraft) {
    const t = this.host.tab(target);
    const key = randomUUID();
    const draft: PairDraft = card ? { ...card, target, name: t?.name ?? card.name, state: 'sent', error: undefined } : { type: 'pair-draft', id: randomUUID(), target, name: t?.name ?? '', text, state: 'sent' };
    this.messages.set(key, { controller, target, draft });
    this.active.set(target, { keys: new Set([key]), turns: null, ok: true });
    this.emit(controller, draft);
  }

  paired(target: string, key: string) { return this.messages.get(key)?.target === target; }

  requeue(target: string, key: string) {
    const p = this.messages.get(key);
    if (!p || p.target !== target) return;
    const next = randomUUID();
    this.messages.delete(key);
    this.removeDelivery(target, key);
    this.messages.set(next, p);
    void this.save().catch(console.error);
    return next;
  }

  failed(target: string, key: string, error: string) {
    const session = this.host.get(target);
    if (session) this.requests.get(session)?.delete(key);
    const p = this.messages.get(key);
    if (!p || p.target !== target) return;
    this.messages.delete(key);
    this.removeDelivery(target, key);
    this.unsent(p.controller, p.draft, error);
  }

  private removeDelivery(target: string, key: string) {
    const work = this.active.get(target);
    if (work?.keys.delete(key) && !work.keys.size) this.active.delete(target);
  }

  delivered(target: string, key: string) {
    const session = this.host.get(target);
    const request = session && this.requests.get(session)?.get(key);
    if (request) request.ready = true;
    const p = this.messages.get(key);
    if (p?.target !== target) return;
    const work = this.active.get(target) ?? { keys: new Set<string>(), turns: null, ok: true };
    work.keys.add(key);
    this.active.set(target, work);
    const waiting = this.cards.some(({ event }) => event.type === 'pair-draft' && event.id === p.draft.id && (event.state === 'queued' || event.state === 'held'));
    if (waiting) this.emit(p.controller, { ...p.draft, state: 'sent' });
    else void this.save().catch(console.error);
  }

  closed(s: Session) {
    this.finish(s, false);
    for (const [key, p] of this.messages) if (p.target === s.id) this.failed(s.id, key, tr('Message was not delivered.'));
  }

  // Agents or queued messages still going report through settled() once they end.
  stopped(s: Session) {
    const work = this.active.get(s.id);
    if (!work) return;
    work.ok = false;
    work.turns ??= [];
    const left = s.completionBlockers;
    if (!left.background && !left.queued) this.finish(s, false);
  }

  settled() {
    for (const [target, work] of this.active) {
      const s = this.host.get(target);
      if (s?.settled && work.turns !== null) this.finish(s, work.ok);
    }
  }

  finish(s: Session, ok: boolean) {
    const work = this.active.get(s.id);
    if (!work) return;
    this.active.delete(s.id);
    const key = work.keys.values().next().value!;
    const controller = this.messages.get(key)?.controller;
    const graded = [...work.keys].flatMap(id => { const d = this.messages.get(id)?.draft; return d?.brief?.eval ? [d] : []; });
    for (const id of work.keys) this.messages.delete(id);
    if (!controller || this.owner(s.id) !== controller) return;
    const turns = work.turns ?? [];
    const text = turns.map(t => t.text).join('\n\n');
    const summary = turns.flatMap(t => t.summary).slice(0, 3);
    const tab = this.host.tab(s.id);
    const worker = { id: s.id, model: tab?.model ?? '', family: tab ? family(tab) : 'other' };
    // The eval note sits after the report block, outside it: the brief is the controller's own text.
    const block = sessionBlock(s.name, text) + graded.map(d => evalNote(d, controller, worker)).join('');
    let news = (this.news.get(controller) ?? '') + '\n' + block;
    // Cut at a block start, so no result loses its opening tag.
    // Room for two full reports, so the newest one always fits whole.
    if (news.length > REPORT_MAX * 2) {
      const cut = news.indexOf(BLOCK_START, news.length - REPORT_MAX * 2);
      news = cut < 0 ? block : news.slice(cut);
    }
    this.news.set(controller, news);
    this.emit(controller, { type: 'pair-result', id: key, target: s.id, name: s.name, ok, text, summary });
    const owner = this.host.get(controller);
    owner?.callReport(say(`Paired session "${s.name}" ${ok ? 'finished' : 'stopped or failed'}.`, `A sessão pareada "${s.name}" ${ok ? 'terminou' : 'parou ou falhou'}.`)
      + (text ? `\n\n${sessionBlock(s.name, text.length > 1500 ? `…${text.slice(-1500)}` : text)}` : ''));
    owner?.pairWake();
  }

  // The results waiting for a controller's wake turn, taken so the next prompt does not repeat them.
  wakeNews(id: string) {
    const news = this.news.get(id);
    if (!news || !this.news.delete(id)) return null;
    void this.save().catch(console.error);
    const names = [...new Set([...news.matchAll(/<session_output from="([^"]*)">/g)].map(m => m[1]).filter(Boolean))].join(', ') || say('A paired session', 'Uma sessão pareada');
    return { names, text: [say('Finished sessions:', 'Sessões concluídas:'), news, sessionTail()].join('\n') };
  }

  event(s: Session, e: ServerEvent) {
    if (e.type === 'user' || e.type === 'unqueued') {
      const request = this.requests.get(s)?.get(e.id);
      if (request) {
        if (e.type === 'user') request.ready = !e.queued;
        else if (e.unsent) this.requests.get(s)?.delete(e.id);
        return;
      }
      const p = this.messages.get(e.id);
      // Only turns the controller started report back; what the user types in the target stays there.
      if (!p || p.target !== s.id) return;
      if (e.type === 'unqueued' && e.unsent) {
        this.failed(s.id, e.id, tr('Message was not delivered.'));
      } else if (e.type === 'user' && !e.queued) this.delivered(s.id, e.id);
      return;
    }
    if (e.type !== 'turn-end') return;
    const work = this.active.get(s.id);
    // A turn that only acknowledged a handoff ended no work.
    if (!work || e.ok && s.handoffInput) return;
    const events = s.eventsAfter(0);
    const beforeEnd = events.at(-1)?.type === 'turn-end' ? events.slice(0, -1) : events;
    const turn = beforeEnd.slice(beforeEnd.findLastIndex(row => row.type === 'turn-end') + 1);
    // The whole final reply, its tables, cards and ui blocks as text.
    const report = turnReport(turn);
    const turns = work.turns ??= [];
    if (report.text) {
      turns.push(report);
      let length = turns.reduce((n, t) => n + t.text.length + 2, -2);
      let drop = 0;
      while (length > REPORT_MAX) length -= turns[drop++].text.length + 2;
      if (drop) turns.splice(0, drop);
    }
    work.ok = e.ok;
    if (!e.ok) this.stopped(s);
    void this.save().catch(console.error);
  }

  prompt(id: string, key: string) {
    const targets = this.targets(id);
    const session = this.host.get(id);
    if (!session) return '';
    const names = targets.map(t => { const tab = this.host.tab(t); return [t, tab?.name, tab?.cwd].filter(Boolean).join(' '); });
    const roster = JSON.stringify(names);
    const changed = roster !== (this.rosterNotes.get(session) ?? '[]');
    if (changed) this.rosterNotes.set(session, roster);
    const news = this.news.get(id);
    if (this.news.delete(id)) void this.save().catch(console.error);
    const instructions = targets.length ? say('Heavy work in these folders belongs to their paired sessions unless the user wants it here, but pass work on only when the user clearly asks; feedback alone is not a request. Write self-contained task instructions without mentioning the planning conversation, and attach the images and files a task needs with pair_send files. Only read a worktree while its target edits it.',
      'O trabalho pesado nessas pastas é das sessões pareadas, salvo se o usuário o quiser aqui, mas só repasse quando o usuário pedir com clareza; feedback sozinho não é um pedido. Escreva instruções autossuficientes sem mencionar a conversa de planejamento e anexe as imagens e os arquivos de que a tarefa precisa com files em pair_send. Apenas leia a worktree enquanto a sessão pareada a edita.') : say('No paired sessions.', 'Nenhuma sessão pareada.');
    const open = this.requests.get(session)?.get(key)?.open;
    const note = open && say(
      `The user wants a new paired session. Use their text as the request. Follow pair_guide for this model, then draft with open_session pair=true using these exact settings without asking again: ${JSON.stringify(open)}`,
      `O usuário quer uma nova sessão pareada. Use o texto dele como pedido. Siga pair_guide para este modelo e faça o rascunho com open_session pair=true, sem perguntar de novo sobre estes valores exatos: ${JSON.stringify(open)}`);
    return [...(changed ? [instructions, ...names] : []), news && say('Finished sessions:', 'Sessões concluídas:'), news, news && sessionTail(), note].filter(Boolean).join('\n');
  }
}
