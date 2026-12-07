import { randomUUID, type UUID } from 'node:crypto';
import { tr } from '../i18n.ts';
import { copyFile, mkdir, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { query, type Options, type Query } from '@anthropic-ai/claude-agent-sdk';
import type { HandoffPhase, HandoffState, ProtoAnswer, Provider, SeqEvent, ServerEvent, Status, TextLink, Upload } from '../protocol.ts';
import { HANDOFF_PREFIX, PROVIDER_LABEL, SWITCH_PREFIX, TASK_PREFIX, TRANSFER_PREFIX } from '../protocol.ts';
import { fullText } from '../stretch.ts';
import { CACHE_DIR, config, handoffAt } from '../config.ts';
import { fileUrls } from '../files.ts';
import { say } from '../modelText.ts';
import { oneLine } from '../text.ts';
import { guard } from './util.ts';

// From the context-handoff mod, plus the screenshots line: the app appends the files but cannot say what they mean.
const HANDOFF_EN = `Write a handoff document summarising this conversation so a fresh agent can continue the work exactly where it stands.

Include:
- Objective and current status (done, in progress, blocked)
- Decisions taken and why, including the user's preferences and constraints
- Files touched or relevant, by path
- For each screenshot or prototype that matters, one short sentence on what it shows and what the user decided about it (the app attaches the files)
- The exact next steps, most urgent first
- Open questions waiting on the user
- A "suggested skills" section naming which skills the next agent should load

Do not duplicate content already captured in other artifacts (specs, plans, ADRs, issues, commits, diffs); reference them by path or URL.
Redact any sensitive information such as API keys, passwords or personal data.
Answer with the document only, in Markdown, in English.

Do not call any tool or skill here. Answer with the handoff document itself, as plain text.`;
const HANDOFF_PT = `Escreva um documento de handoff que resume esta conversa, para que um novo agente continue o trabalho exatamente de onde ele está.

Inclua:
- Objetivo e status atual (feito, em andamento, bloqueado)
- Decisões tomadas e por quê, incluindo as preferências e restrições do usuário
- Arquivos alterados ou relevantes, por caminho
- Para cada captura de tela ou protótipo que importa, uma frase curta sobre o que mostra e o que o usuário decidiu a respeito (o app anexa os arquivos)
- Os próximos passos exatos, do mais urgente ao menos
- Perguntas em aberto que esperam o usuário
- Uma seção "skills sugeridas" dizendo quais skills o próximo agente deve carregar

Não duplique conteúdo já registrado em outros artefatos (especificações, planos, ADRs, issues, commits, diffs); aponte para eles por caminho ou URL.
Oculte qualquer informação sensível, como chaves de API, senhas ou dados pessoais.
Responda só com o documento, em Markdown, em português do Brasil.

Não chame nenhuma ferramenta ou skill aqui. Responda com o próprio documento de handoff, em texto simples.`;
const handoffPrompt = () => say(HANDOFF_EN, HANDOFF_PT);
const compactInstructions = () => say(
  'A detailed handoff document was written just before this compaction and will be handed to you. Keep this summary short: the task in progress, the files open and any request from the user still pending.',
  'Um documento de handoff detalhado foi escrito logo antes desta compactação e será entregue a você. Mantenha este resumo curto e em português do Brasil: a tarefa em andamento, os arquivos abertos e qualquer pedido do usuário ainda pendente.');
const HANDOFF_DIR = process.platform === 'win32' ? join(tmpdir(), 'claude-handoffs') : '/tmp/claude-handoffs';
// The clients cut the note card at this English sentence (web/src/handoff.ts, desktop conversation/notes.rs), so it stays in both languages.
export const AUTO_SENT = 'This message was sent automatically.';
const TAIL_EN = `${AUTO_SENT} Reply only with "Handoff loaded." and wait for the next message.`;
const TAIL_PT = `${AUTO_SENT} Responda só com "Handoff carregado." e espere a próxima mensagem.`;
const handoffTail = () => say(TAIL_EN, TAIL_PT);
// A hand-over message of either language; saved conversations keep the one it was sent in.
export const endsInHandoff = (text: string) => text.endsWith(TAIL_EN) || text.endsWith(TAIL_PT);
const handoffGoOn = () => `${AUTO_SENT} ${say('The task was still in progress: continue it from where it stopped, without asking the user first.', 'A tarefa ainda estava em andamento: continue de onde parou, sem perguntar antes ao usuário.')}`;
// A compaction must free at least this much before another handoff can start.
const HANDOFF_GAIN = 10_000;
const HANDOFF_TRIES = 2;
// Deadlines for compaction completion and hand-over acceptance; resumed work has no handoff deadline.
const COMPACT_MS = 10 * 60_000;
const HAND_OVER_MS = 5 * 60_000;
// An idle session this big hands off this long (at most half the cache TTL) before its prompt cache expires; below it a cold re-read is cheap.
const IDLE_MIN = 200_000;
const IDLE_LEAD = 5 * 60_000;

export type CacheCreation = { ephemeral_1h_input_tokens?: number; ephemeral_5m_input_tokens?: number } | null | undefined;

export type HandoffDoc = { path: string; text: string };
export type Held = { text: string; pastes: string[]; files: Upload[]; thumbs: (string | null)[]; cid?: string; links?: TextLink[]; origin?: import('../protocol.ts').SessionOrigin };

export async function saveHandoff(id: string, text: string): Promise<HandoffDoc> {
  await mkdir(HANDOFF_DIR, { recursive: true });
  const path = `${HANDOFF_DIR}/handoff-${id.slice(0, 8)}-${new Date().toISOString().replace(/[:.]/g, '-')}.md`;
  await writeFile(path, text);
  return { path, text };
}

// Copies of what a handoff lists, since the originals sit in pruned caches; only the newest MEDIA_KEEP folders stay.
const MEDIA_DIR = join(CACHE_DIR, 'handoff-media');
const MEDIA_KEEP = 30;
const IMAGES_MAX = 8;
const VISUALS_MAX = 6;

type Shown = { kind: 'Render' | 'Prototype'; title: string; question: string; pages: { label?: string; html: string }[]; png?: string; answer?: ProtoAnswer | null };

function answerText(a: ProtoAnswer | null | undefined) {
  if (a === undefined) return say('no answer yet', 'ainda sem resposta');
  if (a === null) return say('no answer', 'sem resposta');
  return [
    a.variant && `${say('picked variant', 'variante escolhida')} ${JSON.stringify(a.variant)}`,
    Object.keys(a.values).length && `${say('values', 'valores')} ${JSON.stringify(a.values).slice(0, 2000)}`,
    a.note.trim() && `${say('note', 'nota')} ${JSON.stringify(a.note.trim())}`,
    a.comments?.length && `${say('comments', 'comentários')} ${JSON.stringify(a.comments.map((c) => `${c.on}: ${c.text}`))}`,
  ].filter(Boolean).join('; ') || say('nothing (answered in chat)', 'nada (respondeu no chat)');
}

// The "Visual context" section for a new tab: the source's newest attached images, prototypes and renders, copied to disk. Empty with none.
export async function visualContext(events: readonly SeqEvent[]): Promise<string> {
  const images: { path: string; name: string }[] = [];
  const shown = new Map<string, Shown>();
  for (const e of events) {
    if (e.type === 'user') {
      for (const f of e.files ?? []) if (f.kind === 'image' && f.src?.startsWith('/files/local/')) images.push({ path: fileURLToPath(fileUrls(f.src)), name: f.name });
    } else if (e.type === 'tool' && e.detail?.kind === 'visual') {
      if (e.replaces) shown.delete(e.replaces);
      shown.set(e.id, { kind: 'Render', title: e.detail.title, question: '', pages: [] });
    } else if (e.type === 'tool' && e.detail?.kind === 'prototype') {
      const d = e.detail;
      shown.set(e.id, { kind: 'Prototype', title: d.title, question: d.question, pages: d.variants ?? [{ html: d.html }] });
    } else if (e.type === 'tool-result') {
      for (const u of e.uploads ?? []) if (u.src) images.push({ path: u.path, name: u.name });
      const s = shown.get(e.id);
      if (s?.kind === 'Render' && e.error) shown.delete(e.id);
      else if (s && e.png) s.png = e.png;
      else if (s && e.proto !== undefined) s.answer = e.proto;
    }
  }
  const pics = images.slice(-IMAGES_MAX);
  const visuals = [...shown.values()].slice(-VISUALS_MAX);
  if (!pics.length && !visuals.length) return '';
  const dir = join(MEDIA_DIR, `${Date.now().toString(36)}-${randomUUID().slice(0, 8)}`);
  await mkdir(dir, { recursive: true });
  void readdir(MEDIA_DIR).then((names) => Promise.all(names.sort().slice(0, -MEDIA_KEEP).map((n) => rm(join(MEDIA_DIR, n), { recursive: true, force: true })))).catch(() => {});
  // A source a cache already pruned is left out.
  const copy = (from: string, name: string) => copyFile(from, join(dir, name)).then(() => join(dir, name), () => null);
  const lines = ['', '', say('## Visual context', '## Contexto visual'), '', say(`Added by the app: what the user showed in the source session, copied to ${dir}. Open or Read the files before working on what they show.`,
    `Acrescentado pelo app: o que o usuário mostrou na sessão de origem, copiado para ${dir}. Abra ou leia os arquivos antes de trabalhar no que eles mostram.`)];
  const picLines: string[] = [];
  for (const [i, p] of pics.entries()) {
    const path = await copy(p.path, `image-${i + 1}${extname(p.path)}`);
    if (path) picLines.push(`- ${path} (${JSON.stringify(p.name)})`);
  }
  if (picLines.length) lines.push('', say('Images the user attached, oldest first:', 'Imagens que o usuário anexou, da mais antiga à mais nova:'), ...picLines);
  const visLines: string[] = [];
  for (const [i, v] of visuals.entries()) {
    const n = i + 1;
    const files: string[] = [];
    if (v.png) {
      const png = await copy(v.png, `render-${n}.png`);
      // The visual mod saves the page beside its picture.
      const html = await copy(v.png.replace(/\.png$/, '.html'), `render-${n}.html`);
      files.push(...[png, html].filter((f) => f !== null));
    }
    for (const [j, p] of v.pages.entries()) {
      const path = join(dir, `prototype-${n}${p.label ? `-${String.fromCharCode(97 + j)}` : ''}.html`);
      await writeFile(path, fileUrls(p.html));
      files.push(p.label ? `${path} (${say('variant', 'variante')} ${JSON.stringify(p.label)})` : path);
    }
    if (!files.length) continue;
    const kind = v.kind === 'Render' ? 'Render' : say('Prototype', 'Protótipo');
    const head = `- ${kind}${v.title ? ` ${JSON.stringify(v.title)}` : ''}${v.question ? `, ${say('asked', 'perguntou')}: ${v.question}` : ''}`;
    visLines.push(head, ...files.map((f) => `  - ${f}`), ...(v.kind === 'Prototype' ? [`  - ${say('The user sent', 'O usuário enviou')}: ${answerText(v.answer)}`] : []));
  }
  if (visLines.length) lines.push('', say('Prototypes and renders shown, oldest first:', 'Protótipos e renders mostrados, do mais antigo ao mais novo:'), ...visLines);
  return picLines.length || visLines.length ? lines.join('\n') : '';
}

export type HandoffHost = {
  id: string;
  provider: () => Provider;
  resumeId: () => string | null;
  persisted: () => boolean;
  codexThreadId: () => string | null;
  status: () => Status;
  setStatus: (s: Status) => void;
  ctxUsed: () => number | null;
  // A permission card or question is waiting on the user.
  waiting: () => boolean;
  agentsRunning: () => boolean;
  // A cut turn waits on the Resume button; a handoff's turn would clear it.
  resumable: () => boolean;
  // Pushes a prompt that opens a turn of its own.
  startTurn: (uuid: UUID, text: string) => void;
  q: () => Query | null;
  requestStop: () => void;
  push: (e: ServerEvent) => void;
  chapter: (id: string, label: string) => void;
  send: (h: Held) => void;
  sendText: (text: string, origin?: import('../protocol.ts').SessionOrigin, files?: Upload[]) => void;
  flushCodexHeld: () => void;
  // The live CLI's options, with no brokers, for the fork that writes the doc.
  baseOptions: () => Options;
  codexHandoff: (prompt: string, signal: AbortSignal) => Promise<{ text: string; ephemeral: boolean }>;
  nameSwitched: (name: string) => void;
  mapChanged: () => void;
  onChange: () => void;
};

// The context handoff and session transfers: write a doc, compact, hand it to the next turn or tab.
export class Handoff {
  private host: HandoffHost;
  state: HandoffState | null = null;
  // A written doc kept for the retry when a later phase failed.
  private doc: HandoffDoc | null = null;
  private tries = 0;
  private post: number | null = null;
  private abortCtl: AbortController | null = null;
  // Resolved by the /compact result, then the hand-over prompt's lifecycle 'started'.
  // started flips on the command's lifecycle 'started', so a result from a turn that ran before it is not taken for its own.
  private wait: { uuid: string; started: boolean; resolve: () => void; reject: (err: Error) => void } | null = null;
  // The last TodoWrite or show_plan still had a step not done; a handoff then tells the agent to go on.
  planOpen = false;
  private compactedNow = false;
  private held: Held[] = [];
  // Messages moved here by a provider switch; they go out when the seed turn ends.
  afterSeed: Held[] = [];
  // When the main thread's prompt cache expires, from its last request; a fully cached request keeps the last TTL.
  private cacheTtl: number | null = null;
  private cacheEnd: number | null = null;
  private idle: ReturnType<typeof setTimeout> | null = null;
  // The session closed; a turn end that resolves later must not arm anything.
  private disposed = false;

  constructor(host: HandoffHost) {
    this.host = host;
  }

  get running() {
    const p = this.state?.phase;
    return p === 'writing' || p === 'compacting' || p === 'handing';
  }

  // The result being handled answers the turn this handoff pushed.
  get ours() {
    return !!this.wait?.started;
  }

  // Past the threshold at a turn end: hand off, unless a prompt may still be queued or the last compaction freed too little.
  maybe(queued: boolean) {
    this.stopIdle();
    if (this.disposed) return;
    const used = this.host.ctxUsed() ?? 0;
    const at = handoffAt();
    if (at === null || used < at) {
      this.tries = 0;
      this.doc = null;
      if (!queued) this.armIdle(used);
      return;
    }
    if (queued || this.host.status() === 'working' || this.running || !this.host.resumeId() || this.tries >= HANDOFF_TRIES) return;
    // Background work reports with a new turn; the turn end after it tries again. A dev server left running does not block it.
    if (this.host.waiting() || this.host.agentsRunning() || this.host.resumable()) return;
    if (this.post !== null && used < this.post + HANDOFF_GAIN) return;
    void this.run(used);
  }

  // A main-thread request started; its cache lives for the TTL its usage reports.
  cacheUsed(creation: CacheCreation) {
    this.stopIdle();
    const ttl = creation?.ephemeral_1h_input_tokens ? 60 * 60_000 : creation?.ephemeral_5m_input_tokens ? 5 * 60_000 : this.cacheTtl;
    this.cacheTtl = ttl;
    this.cacheEnd = ttl === null ? null : Date.now() + ttl;
  }

  // Past IDLE_MIN at a turn end: hand off shortly before the cache expires; any new request clears the timer.
  private armIdle(used: number) {
    const end = this.cacheEnd;
    if (this.disposed || !config.idleHandoff || used < IDLE_MIN || end === null || this.host.provider() !== 'claude') return;
    if (this.post !== null && used < this.post + HANDOFF_GAIN) return;
    const wait = end - IDLE_LEAD - Date.now();
    if (wait <= 0) return;
    this.idle = setTimeout(() => guard('idle handoff', () => {
      this.idle = null;
      if (this.disposed || !config.idleHandoff || this.running || this.host.provider() !== 'claude' || this.host.status() !== 'idle') return;
      if (this.host.waiting() || this.host.agentsRunning() || this.host.resumable() || !this.host.resumeId()) return;
      console.info(`idle handoff: ${this.host.id.slice(0, 8)} at ${this.host.ctxUsed() ?? used} tokens`);
      void this.run(this.host.ctxUsed() ?? used, true);
    }), wait);
  }

  private stopIdle() {
    if (this.idle) clearTimeout(this.idle);
    this.idle = null;
  }

  private set(patch: Partial<HandoffState>, phase?: HandoffPhase) {
    if (!this.state) return;
    const now = Date.now();
    const next = { ...this.state, ...patch };
    if (phase) {
      next.phase = phase;
      next.steps = { ...next.steps, [phase]: now };
      if (phase === 'done' || phase === 'failed') next.endedAt = now;
    }
    this.state = next;
    this.host.mapChanged();
    this.host.onChange();
  }

  // Waits for compaction completion or hand-over acceptance; past ms the handoff fails.
  private turn(text: string, ms: number, late: string) {
    return new Promise<void>((resolve, reject) => {
      const uuid = randomUUID();
      const timer = setTimeout(() => guard('handoff deadline', () => {
        if (this.wait?.uuid === uuid) this.stopWait(new Error(late));
      }), ms);
      this.wait = {
        uuid, started: false,
        resolve: () => {
          clearTimeout(timer);
          resolve();
        },
        reject: (err) => {
          clearTimeout(timer);
          reject(err);
        },
      };
      this.host.startTurn(uuid, text);
    });
  }

  // Fails the pending wait and takes its prompt back from the CLI: out of the queue, or by stopping its turn.
  private stopWait(err: Error) {
    const w = this.wait;
    if (!w) return;
    this.wait = null;
    w.reject(err);
    const q = this.host.q() as (Query & { cancelAsyncMessage?: (uuid: string) => Promise<boolean> }) | null;
    if (!w.started) return void q?.cancelAsyncMessage?.(w.uuid).catch(() => false);
    this.host.requestStop();
    void q?.interrupt().catch(() => {});
  }

  // The card's "Try again" and the tab menu's "Hand off now": skips the tries cap and the gain guard. Returns why it can't.
  now(): string | null {
    if (this.host.provider() === 'codex') return tr('Codex compacts the conversation on its own');
    if (this.host.provider() === 'opencode') return tr('Handoff is not available on OpenCode tabs yet');
    if (this.running) return tr('A handoff is already running');
    if (!this.host.resumeId()) return tr('Nothing to hand off yet; send a message first');
    if (this.host.status() === 'working' || this.host.waiting()) return tr('Session is busy, try again when it finishes');
    void this.run(this.host.ctxUsed() ?? null);
    return null;
  }

  // The card's close button: a live handoff stops and ends failed ("Stopped"); a finished card clears in every window.
  dismiss() {
    if (!this.state) return;
    if (!this.running) {
      this.state = null;
      this.host.mapChanged();
      return;
    }
    this.abortCtl?.abort();
    this.stopWait(new Error(tr('Stopped##handoff')));
  }

  private async run(pre: number | null, idle = false) {
    if (this.disposed) return;
    this.stopIdle();
    // Decided before the compaction, which drops what the agent was doing. An idle handoff never resumes work on its own.
    const midTask = !idle && (this.planOpen || this.host.agentsRunning());
    const now = Date.now();
    this.state = {
      phase: 'writing', steps: { writing: now }, startedAt: now, endedAt: null, pre, post: null, path: this.doc?.path ?? null, error: null, held: [],
    };
    const abort = this.abortCtl = new AbortController();
    this.compactedNow = false;
    this.host.mapChanged();
    this.host.onChange();
    try {
      const doc = this.doc ?? await this.write(abort);
      abort.signal.throwIfAborted();
      this.doc = doc;
      this.set({ path: doc.path }, 'compacting');
      await this.turn(`/compact ${compactInstructions()}`, COMPACT_MS, tr('The compaction took more than 10 minutes'));
      abort.signal.throwIfAborted();
      this.set({}, 'handing');
      const lead = midTask ? say('Continue the work from it, together with the compaction summary above.', 'Continue o trabalho a partir dele, junto com o resumo da compactação acima.')
        : say('Read it together with the compaction summary above; it is the context for the next message.', 'Leia-o junto com o resumo da compactação acima; ele é o contexto da próxima mensagem.');
      const text = [`${HANDOFF_PREFIX}${doc.path}.`, lead, '', doc.text, '', '---', midTask ? handoffGoOn() : handoffTail()].join('\n');
      const id = randomUUID();
      this.host.push({ type: 'user', id, text });
      this.host.chapter(id, tr('Context handoff'));
      await this.turn(text, HAND_OVER_MS, tr('Claude Code did not start the hand-over turn within 5 minutes'));
      abort.signal.throwIfAborted();
      this.doc = null;
      this.tries = 0;
      this.post = this.state?.post ?? this.host.ctxUsed() ?? null;
      this.set({}, 'done');
    } catch (err) {
      if (this.disposed) return;
      this.tries++;
      const aborted = abort.signal.aborted;
      this.set({ error: aborted ? tr('Stopped##handoff') : err instanceof Error ? err.message : String(err) }, 'failed');
      if (this.host.status() === 'working' && !this.wait) this.host.setStatus('idle');
    } finally {
      this.abortCtl = null;
      this.wait = null;
      const held = this.held;
      this.held = [];
      if (!this.disposed) {
        for (const h of held) this.host.send(h);
        this.host.flushCodexHeld();
      }
    }
  }

  // A throwaway fork of the transcript writes the doc. Tools are denied; the spare turns let it answer after a denied call.
  private async write(abort: AbortController): Promise<HandoffDoc> {
    const id = this.host.resumeId()!;
    const fork = query({
      prompt: handoffPrompt(),
      options: {
        ...this.host.baseOptions(),
        resume: id, forkSession: true, persistSession: false, maxTurns: 3, abortController: abort, permissionMode: 'default',
        canUseTool: async () => ({ behavior: 'deny', message: say('Tools are off here; answer with the handoff document as plain text.', 'As ferramentas estão desligadas aqui; responda com o documento de handoff em texto simples.') }),
      },
    });
    let text = '';
    let failure = '';
    for await (const m of fork) {
      if (m.type !== 'result') continue;
      if (m.subtype === 'success' && !m.is_error) text = fullText(m.result);
      else failure = m.subtype;
    }
    if (!text.trim()) throw new Error(failure ? tr('The handoff could not be written ({reason})', { reason: failure }) : tr('The handoff came back empty'));
    return saveHandoff(id, text);
  }

  // A sub-session opened by the user: only the doc, with no card or held messages here. Null with no conversation yet.
  writeOnly(signal: AbortSignal): Promise<HandoffDoc | null> {
    // A listener never fires for a signal that was already aborted.
    if (signal.aborted) return Promise.reject(new Error(tr('Stopped##handoff')));
    const abort = new AbortController();
    signal.addEventListener('abort', () => abort.abort(), { once: true });
    if (this.host.provider() === 'codex') return this.host.codexThreadId() ? this.writeCodex(abort.signal) : Promise.resolve(null);
    if (this.host.provider() === 'opencode') return Promise.reject(new Error(tr('Handoffs from OpenCode sessions are not available yet.')));
    return this.host.persisted() && this.host.resumeId() ? this.write(abort) : Promise.resolve(null);
  }

  private async writeCodex(signal: AbortSignal): Promise<HandoffDoc> {
    const { text, ephemeral } = await this.host.codexHandoff(handoffPrompt(), signal);
    console.info(`[codex] handoff written by ${ephemeral ? 'an ephemeral fork' : 'a saved fork, now hidden and archived'}`);
    return saveHandoff(this.host.codexThreadId() ?? this.host.id, text);
  }

  // A tab opened by a provider switch: its first turn reads the handoff; messages held meanwhile follow once that turn ends.
  // With an instruction it is a transfer instead: the source keeps running beside it.
  // A null doc (a source with no conversation yet) sends the instruction alone, under its own note prefix.
  seedSwitch(doc: HandoffDoc | null, from: Provider, name: string, held: Held[], instruction?: string, origin?: import('../protocol.ts').SessionOrigin, files?: Upload[]) {
    if (instruction === undefined) this.host.nameSwitched(name);
    const who = PROVIDER_LABEL[from];
    const text = !doc ? [TASK_PREFIX, '', instruction ?? ''].join('\n') : instruction === undefined
      ? [`${SWITCH_PREFIX}${doc.path}.`, say(`${who} held this conversation until now and wrote it for you. Continue the work from it.`, `${who} conduziu esta conversa até agora e o escreveu para você. Continue o trabalho a partir dele.`), '', doc.text, '', '---', handoffTail()].join('\n')
      : [`${TRANSFER_PREFIX}${doc.path}.`, say(`The session "${name}" wrote it for you and keeps running.`, `A sessão "${name}" o escreveu para você e continua rodando.`), '', doc.text, '', '---', instruction].join('\n');
    this.afterSeed = held;
    this.host.sendText(text, origin, files);
  }

  // A message sent while the handoff runs waits for it; false when none runs.
  hold(h: Held) {
    if (!this.running || !this.state) return false;
    if (h.cid && this.held.some((x) => x.cid === h.cid)) return true;
    this.held.push(h);
    const preview = oneLine(h.text || h.files.map((f) => f.name).join(', ') || tr('Pasted text'), 80);
    this.state = { ...this.state, held: [...this.state.held, preview] };
    this.host.mapChanged();
    return true;
  }

  abort() {
    this.stopIdle();
    this.abortCtl?.abort();
  }

  dispose() {
    this.disposed = true;
    this.abort();
  }

  // Ends a pending wait; clear drops it at once instead of leaving it for the run's own cleanup.
  failWait(why: string, clear: boolean) {
    const w = this.wait;
    if (clear) this.wait = null;
    w?.reject(new Error(why));
  }

  // A command's lifecycle: the pushed prompt started, or the CLI never took it.
  lifecycle(uuid: string | undefined, state: string | undefined) {
    const w = this.wait;
    if (!w || uuid !== w.uuid) return;
    if (state === 'started') {
      w.started = true;
      // A background turn's result may have set idle while this command waited in the queue.
      this.host.setStatus('working');
      if (this.state?.phase === 'handing') {
        this.wait = null;
        w.resolve();
      }
    } else if (state === 'cancelled' || state === 'discarded' || state === 'refused') {
      this.wait = null;
      w.reject(new Error(tr(state === 'cancelled' ? 'The handoff was stopped' : 'Claude Code did not take the handoff')));
    }
  }

  // The /compact command's own result is not a turn of the conversation.
  isCompactResult(ours: boolean) {
    return this.state?.phase === 'compacting' && !!this.wait && ours;
  }

  compactResult(ok: boolean, compactError: string | null) {
    const w = this.wait!;
    this.wait = null;
    if (this.compactedNow) w.resolve();
    else w.reject(new Error(compactError ?? tr(ok ? 'The compaction did not run' : 'The compaction was stopped')));
  }

  compacted(pre: number, post: number | null) {
    if (!this.state) return;
    this.compactedNow = true;
    this.state = { ...this.state, pre, post };
  }
}
