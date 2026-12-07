import { randomUUID } from 'node:crypto';
import { tr } from '../i18n.ts';
import { say } from '../modelText.ts';
import { mkdir, readFile, readdir, rename, writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import type { ClientMessage, PracticeClosing, PracticeDash, PracticeItemView, PracticeMark, PracticeView, ServerEvent } from '../protocol.ts';
import type { PracticeBroker, PracticeItemInput, PracticeOpenInput } from '../appTools.ts';
import { CONFIG_PATH } from '../config.ts';
import { localUrls } from '../files.ts';
import { canvasOf, practiceClosingText, type ClosingAttempt } from '../tools.ts';
import { oneLine } from '../text.ts';

// Caps per block: items the agent may add, dashes, queued events and attempts.
const ITEMS_MAX = 40;
const SLOTS_MAX = 40;
const EVENTS_MAX = 100;
const ATTEMPTS_MAX = 400;
// A missed item comes back after this many other items, or at the end when fewer remain (R8).
const REQUEUE_GAP = 2;
const HINTS = 3;
const REASON_MAX = 2000;
// Saved profile caps: the attempt history, misconceptions per concept and their attempt ids, unsolved items.
const PROFILE_ATTEMPTS_MAX = 2000;
const MISCONCEPTIONS_MAX = 20;
const MISCONCEPTION_ATTEMPTS_MAX = 10;
const PROFILE_UNSOLVED_MAX = 30;
const REVIEW_DAYS = [1, 3, 7, 14, 30];

export type PracticeClientMessage = Extract<ClientMessage, { type: `practice-${string}` }>;
type Attempt = ClosingAttempt & { concept: string; at: number; reason?: string };
type Item = PracticeItemInput & { html: string; width: number; height: number };
// One showing of an item: picked and reason reset each time its slot comes up; missed stays across showings.
type ItemState = { item: Item; root: string; picked?: { option: number; right: boolean }; reason?: string; missed: number[] };
// An item and the variants that replace it; depth counts the hints earned so far.
type Lineage = { root: string; concept: string; latest: string; depth: number; tries: number; solved: boolean; clean: boolean; skipped: boolean; reported: boolean };
// A dash. item null: not written yet; waits: held for a variant (or a teach item) of that lineage.
type Slot = { item: string | null; waits?: { root: string; teach: boolean }; returning: boolean; done: boolean };
type Block = {
  id: string;
  // The practice_open call this block is bound to; a practice-start block has none until then.
  bound: boolean;
  // Ids the clients may still send: the practice-start id a bind replaced.
  aliases: Set<string>;
  topic: { id: string; title: string }; concepts: { id: string; title: string }[]; mode: 'practice' | 'check'; lang: string; planned: number;
  phase: 'waiting' | 'open' | 'closing';
  startedAt: number;
  items: Map<string, ItemState>;
  lineages: Map<string, Lineage>;
  slots: Slot[];
  cursor: number;
  events: string[];
  attempts: Attempt[];
  // The agent stopped serving (its turn ended): misses fall back to the same item with the next hint.
  offline: boolean;
  waiter: ((text: string | null) => void) | null;
  closing?: PracticeClosing;
  closingText?: string;
  saving?: boolean;
  // The ended text reached the agent, or its row got the closing data directly.
  delivered: boolean;
};

export type PracticeHost = {
  accountId: string;
  id: string;
  // A chip's click speaks for the learner.
  send: (text: string) => void;
  // A late result on practice_open's row when no practice_wait will carry it.
  push: (e: ServerEvent) => void;
  toast: (text: string) => void;
};

const fold = (s: string) => s.toLowerCase().replace(/\s+/g, ' ').trim();
const q = (s: string) => JSON.stringify(s);
const pad = (n: number) => String(n).padStart(2, '0');
const dayOf = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const daysFromNow = (n: number) => {
  const d = new Date();
  d.setDate(d.getDate() + n);
  return dayOf(d);
};
const escRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// The figure runtime (spec "Figure contract"): the page defines window.frame(t), optional window.STEPS, and [data-cue];
// the client posts {practice:1, op:'cue'|'play'|'step'|'reset', k?, cue?}. It tells the parent {practice:1, event:'ready'|'played'}.
const RUNTIME = `<script>(()=>{const W=window,D=document;let raf=0,tm=0,box=[],last='';
const ease=x=>{const bx=t=>1.2*t*(1-t)*(1-t)+.9*t*t*(1-t)+t*t*t,by=t=>.15*t*(1-t)*(1-t)+3*t*t*(1-t)+t*t*t;let lo=0,hi=1,t=x;for(let i=0;i<30;i++){const v=bx(t);if(Math.abs(v-x)<1e-5)break;if(v<x)lo=t;else hi=t;t=(lo+hi)/2}return by(t)};
const bounds=()=>{const s=Array.isArray(W.STEPS)?W.STEPS.filter(n=>typeof n==='number'&&n>=0&&n<=1):[];return [...new Set([0,...s,1])].sort((a,b)=>a-b)};
const draw=t=>{if(typeof W.frame==='function')try{W.frame(t)}catch(e){console.error(e)}};
const stop=()=>{cancelAnimationFrame(raf);clearTimeout(tm);raf=0;tm=0};
const tell=m=>{try{parent.postMessage(Object.assign({practice:1},m),'*')}catch{}};
const reduced=()=>!!W.matchMedia&&W.matchMedia('(prefers-reduced-motion: reduce)').matches;
const uncue=()=>{for(const b of box)b.remove();box=[]};
const cue=name=>{uncue();last=name;for(const el of D.querySelectorAll('[data-cue]')){if(name&&el.getAttribute('data-cue')!==name)continue;const r=el.getBoundingClientRect();if(!r.width&&!r.height)continue;
const d=D.createElement('div');d.setAttribute('aria-hidden','true');Object.assign(d.style,{position:'absolute',left:(r.left+scrollX-4)+'px',top:(r.top+scrollY-4)+'px',width:(r.width+8)+'px',height:(r.height+8)+'px',border:'2px dashed var(--accent)',borderRadius:'6px',pointerEvents:'none',boxSizing:'border-box',zIndex:'2147483647'});D.body.appendChild(d);box.push(d)}};
const play=()=>{stop();uncue();const b=bounds();if(reduced()){draw(b[b.length-1]);tell({event:'played'});return}let i=0;draw(0);
const seg=()=>{const a=b[i],z=b[i+1],ms=3000+3000*Math.min(1,z-a),t0=performance.now();const tick=now=>{const p=Math.min(1,(now-t0)/ms);draw(a+(z-a)*ease(p));if(p<1){raf=requestAnimationFrame(tick);return}raf=0;i++;if(i<b.length-1)tm=setTimeout(seg,600);else tell({event:'played'})};raf=requestAnimationFrame(tick)};seg()};
addEventListener('message',e=>{const m=e.data;if(!m||m.practice!==1||!m.op)return;if(m.op==='cue')cue(typeof m.cue==='string'?m.cue:'');else if(m.op==='play')play();
else if(m.op==='step'){const b=bounds();stop();draw(b[Math.max(0,Math.min(b.length-1,Number(m.k)|0))])}else if(m.op==='reset'){stop();draw(0)}});
addEventListener('resize',()=>{if(box.length)cue(last)});
const init=()=>{draw(0);tell({event:'ready',steps:bounds().length-1})};if(D.readyState==='loading')D.addEventListener('DOMContentLoaded',init);else init()})()</script>`;

// The runtime goes first, so its listener exists before the page's own scripts run; clients then wrap the page like render_ui's.
function withRuntime(html: string) {
  const head = /<head(\s[^>]*)?>/i.exec(html) ?? /<html(\s[^>]*)?>/i.exec(html);
  return head ? html.slice(0, head.index + head[0].length) + RUNTIME + html.slice(head.index + head[0].length) : RUNTIME + html;
}

// The mechanical checks of spec "practice_item"; the reason goes back to the model as the call's error.
function itemProblem(a: PracticeItemInput, b: Block): string | null {
  if (b.items.has(a.id)) return say(`Item id ${a.id} is already in this block; give every item its own id.`, `O id de item ${a.id} já está neste bloco; dê a cada item o seu próprio id.`);
  const ids = b.concepts.map((c) => c.id);
  if (!ids.includes(a.concept)) return say(`Concept ${a.concept} is not in this block; use one of: ${ids.join(', ')}.`, `O conceito ${a.concept} não está neste bloco; use um destes: ${ids.join(', ')}.`);
  if (a.key >= a.options.length) return say(`key ${a.key} is out of range for ${a.options.length} options (0-based).`, `key ${a.key} está fora do intervalo para ${a.options.length} opções (a partir de 0).`);
  const labels = a.options.map((o) => fold(o.label));
  if (new Set(labels).size < labels.length) return say('Two options have the same label; make every option distinct.', 'Duas opções têm o mesmo rótulo; deixe todas as opções distintas.');
  const bare = a.options.findIndex((o, i) => i !== a.key && !o.misconception?.trim());
  if (bare >= 0) {
    const label = oneLine(a.options[bare].label, 80);
    return say(`Option ${bare} ("${label}") is wrong but has no misconception; name the belief that leads to it, or replace it with one built from a real misconception.`,
      `A opção ${bare} ("${label}") está errada mas não tem misconception; nomeie a crença que leva a ela, ou troque-a por uma feita a partir de um equívoco real.`);
  }
  const key = labels[a.key];
  if (key.length >= 3) {
    const leak = a.hints.findIndex((h) => fold(h).includes(key));
    if (leak >= 0) return say(`Hint ${leak + 1} contains the right option's label; a hint points the way without naming the answer.`, `A dica ${leak + 1} contém o rótulo da opção certa; uma dica aponta o caminho sem nomear a resposta.`);
  }
  const others = labels.filter((_, i) => i !== a.key).map((l) => l.length);
  if (key.length > 1.5 * Math.max(...others)) return say('The right option is over 50% longer than every other option, which gives it away; even out the lengths.', 'A opção certa é mais de 50% maior que todas as outras, o que a entrega; iguale os tamanhos.');
  const html = a.figure.html;
  const cue = new RegExp(`data-cue\\s*=\\s*(["']?)${escRe(a.cue)}\\1(?=[\\s>/])`).test(html)
    // A page that sets the attribute from script names it and the value as strings.
    || (/dataset\.cue|["']data-cue["']/.test(html) && new RegExp(`(["'\`])${escRe(a.cue)}\\1`).test(html));
  if (!cue) return say(`figure.html has no element with data-cue="${oneLine(a.cue, 80)}"; mark the part hint 1 points at.`, `figure.html não tem nenhum elemento com data-cue="${oneLine(a.cue, 80)}"; marque a parte que a dica 1 aponta.`);
  if (!/(?:(?:window|self|globalThis)\.frame\s*=|function\s+frame\s*\(|var\s+frame\s*=)/.test(html)) return say('figure.html does not define window.frame; add window.frame = (t) => { ... } drawing the situation at progress t (0 before, 1 after).', 'figure.html não define window.frame; acrescente window.frame = (t) => { ... } desenhando a situação no progresso t (0 antes, 1 depois).');
  if (a.variantOf !== undefined) {
    const root = b.items.get(a.variantOf)?.root;
    const lin = root ? b.lineages.get(root) : undefined;
    if (!lin) return say(`variantOf ${a.variantOf} is not an item of this block.`, `variantOf ${a.variantOf} não é um item deste bloco.`);
    if (lin.concept !== a.concept) return say(`A variant keeps its item's concept (${lin.concept}).`, `Uma variante mantém o conceito do item dela (${lin.concept}).`);
    const slot = b.slots.find((s) => !s.item && s.waits?.root === root);
    if (!slot) return say(`No slot waits for a variant of ${a.variantOf}: write variants only for the misses practice_wait reports.`, `Nenhum lugar espera uma variante de ${a.variantOf}: escreva variantes só para os erros que practice_wait relata.`);
    if (slot.waits?.teach && !a.teach) return say(`The hints for ${a.variantOf} are spent: set teach to the principle on a different example.`, `As dicas de ${a.variantOf} acabaram: defina teach com o princípio em um exemplo diferente.`);
  }
  return null;
}

export class Practice {
  private host: PracticeHost;
  private readonly directory: string;
  private block: Block | null = null;
  private listeners = new Set<(json: string) => void>();
  private json = '';

  constructor(host: PracticeHost) {
    this.host = host;
    this.directory = join(dirname(CONFIG_PATH), 'learning', host.accountId === 'main' ? '' : host.accountId);
    this.json = this.message();
  }

  // The tools' side; arrow fields so the broker keeps this.
  readonly broker: PracticeBroker = {
    open: (args, toolUseId) => this.open(args, toolUseId),
    item: (args) => this.item(args),
    wait: (blockId, signal) => this.wait(blockId, signal),
    close: (blockId, summary) => this.close(blockId, summary),
    profile: (topic) => (topic === undefined ? listTopics(this.directory) : topicText(this.directory, topic)),
  };

  // Sends the current view at once, then every change; null clears Focus mode.
  subscribe(fn: (json: string) => void) {
    this.listeners.add(fn);
    fn(this.json);
    return () => this.listeners.delete(fn);
  }

  handle(m: PracticeClientMessage) {
    if (m.type === 'practice-start') return this.start(m.topic, m.title, m.questions, m.check);
    const b = this.find(m.blockId);
    if (!b) return;
    switch (m.type) {
      case 'practice-answer': return this.answer(b, m.itemId, m.option);
      case 'practice-hint': return this.hint(b, m.itemId);
      case 'practice-skip': return this.skip(b, m.itemId);
      case 'practice-report': return this.report(b, m.itemId);
      case 'practice-reason': return this.reason(b, m.itemId, m.text);
      case 'practice-next': return this.next(b);
      case 'practice-end': return this.end(b);
      case 'practice-save': return void this.save(b, m.save);
    }
  }

  // The agent's turn ended (done, stopped or its CLI died): the block keeps working with the items it has.
  turnEnded() {
    const b = this.block;
    if (!b) return;
    b.waiter?.(null);
    if (b.phase === 'closing') {
      if (!b.delivered) this.deliver(b);
      return;
    }
    if (!b.bound) return;
    // Opened but nothing written: there is nothing to practice, so Focus closes.
    if (!b.items.size) {
      this.block = null;
      return this.changed();
    }
    b.offline = true;
    this.fallback(b);
    this.changed();
  }

  // Stop: a pending practice_wait ends now, so the turn can stop even if the call's own signal never fires.
  cancelWait() {
    this.block?.waiter?.(null);
  }

  dispose() {
    this.block?.waiter?.(null);
    this.listeners.clear();
  }

  private find(id: string) {
    const b = this.block;
    return b && (b.id === id || b.aliases.has(id)) ? b : null;
  }

  private newBlock(id: string, topic: { id: string; title: string }, planned: number, mode: 'practice' | 'check'): Block {
    return {
      id, bound: false, aliases: new Set(), topic, concepts: [], mode, lang: '', planned, phase: 'waiting', startedAt: Date.now(),
      items: new Map(), lineages: new Map(), slots: Array.from({ length: planned }, () => ({ item: null, returning: false, done: false })), cursor: 0,
      events: [], attempts: [], offline: false, waiter: null, delivered: false,
    };
  }

  // An offer chip: Focus opens in its wait state now, and the message asks the agent for the block.
  private start(topic: string, title: string, questions: number, check: boolean) {
    const b = this.block;
    if (b && b.phase !== 'closing') return this.changed(true);
    b?.waiter?.(null);
    this.block = this.newBlock(`pending-${randomUUID()}`, { id: topic, title: oneLine(title, 120) }, questions, check ? 'check' : 'practice');
    this.changed();
    const name = oneLine(title, 120);
    this.host.send(check ? say(`Check what I know: ${name}`, `Ver o que eu sei: ${name}`) : say(`Practice ${name} · ${questions} questions`, `Praticar ${name} · ${questions} perguntas`));
  }

  private open(a: PracticeOpenInput, toolUseId: string | undefined) {
    const ids = a.concepts.map((c) => c.id);
    if (new Set(ids).size < ids.length) throw new Error(say('Two concepts share an id; give each its own.', 'Dois conceitos têm o mesmo id; dê a cada um o seu.'));
    let b = this.block;
    if (b && b.bound && b.phase !== 'closing') {
      throw new Error(say(`Block ${b.id} is still open. Keep serving it with practice_item and practice_wait; a new block opens only after the learner ends it.`, `O bloco ${b.id} ainda está aberto. Continue atendendo-o com practice_item e practice_wait; um bloco novo só abre depois que o aluno encerrar este.`));
    }
    const id = toolUseId ?? `block-${randomUUID()}`;
    if (b && !b.bound) {
      // A practice-start view: keep its dashes' wait time, take the agent's plan.
      if (b.id !== id) b.aliases.add(b.id);
      b.id = id;
      b.planned = a.planned;
      b.slots = Array.from({ length: a.planned }, () => ({ item: null, returning: false, done: false }));
    } else {
      b?.waiter?.(null);
      b = this.newBlock(id, a.topic, a.planned, a.mode);
      this.block = b;
    }
    Object.assign(b, { bound: true, topic: { id: a.topic.id, title: oneLine(a.topic.title, 120) }, concepts: a.concepts.map((c) => ({ id: c.id, title: oneLine(c.title, 120) })), mode: a.mode, lang: a.lang, offline: false });
    this.changed();
    return [
      `blockId: ${b.id}`,
      say(`The learner sees practice mode with ${a.planned} empty dashes. Call practice_item for question 1 now (it shows as soon as it lands), then the others, then practice_wait.`,
        `O aluno vê o modo prática com ${a.planned} traços vazios. Chame practice_item para a pergunta 1 agora (ela aparece assim que chega), depois as outras, e então practice_wait.`),
    ].join('\n');
  }

  private item(a: PracticeItemInput) {
    const b = this.find(a.blockId);
    if (!b || !b.bound) throw new Error(say(`No open practice block ${a.blockId}; call practice_open first.`, `Nenhum bloco de prática ${a.blockId} aberto; chame practice_open antes.`));
    if (b.phase === 'closing') throw new Error(say('The learner already ended this block. Call practice_wait to get its closing data.', 'O aluno já encerrou este bloco. Chame practice_wait para receber os dados de encerramento.'));
    if (b.items.size >= ITEMS_MAX) throw new Error(say(`This block already holds ${ITEMS_MAX} items.`, `Este bloco já tem ${ITEMS_MAX} itens.`));
    const problem = itemProblem(a, b);
    if (problem) throw new Error(problem);
    b.offline = false;
    const canvas = canvasOf({ width: a.figure.width, rows: a.figure.rows });
    const item: Item = { ...a, html: localUrls(withRuntime(a.figure.html)), ...canvas };
    let slot: Slot | undefined;
    let root = a.id;
    if (a.variantOf !== undefined) {
      root = b.items.get(a.variantOf)!.root;
      slot = b.slots.find((s) => !s.item && s.waits?.root === root)!;
      const lin = b.lineages.get(root)!;
      lin.latest = a.id;
      // Teaching starts the ladder over on a fresh application (R9).
      if (a.teach) lin.depth = 0;
    } else {
      b.lineages.set(root, { root, concept: a.concept, latest: a.id, depth: 0, tries: 0, solved: false, clean: false, skipped: false, reported: false });
      slot = b.slots.find((s) => !s.item && !s.waits);
      if (!slot) {
        if (b.slots.length >= SLOTS_MAX) throw new Error(say(`This block already has ${SLOTS_MAX} questions.`, `Este bloco já tem ${SLOTS_MAX} perguntas.`));
        slot = { item: null, returning: false, done: false };
        b.slots.push(slot);
      }
    }
    b.items.set(a.id, { item, root, missed: [] });
    slot.item = a.id;
    delete slot.waits;
    if (b.phase === 'waiting' && b.slots[b.cursor]?.item) b.phase = 'open';
    this.changed();
    const ready = b.slots.filter((s) => s.item && !s.done).length;
    const pending = b.slots.filter((s) => !s.item).length;
    return a.variantOf !== undefined || !pending
      ? say(`Added ${a.id}. Call practice_wait for the next events.`, `${a.id} acrescentado. Chame practice_wait para os próximos eventos.`)
      : say(`Added ${a.id} (${ready} ready, ${pending} still to write). Write the next one.`, `${a.id} acrescentado (${ready} prontos, ${pending} por escrever). Escreva o próximo.`);
  }

  private async wait(blockId: string, signal: AbortSignal | undefined) {
    const b = this.find(blockId);
    if (!b || !b.bound) throw new Error(say(`No practice block ${blockId}.`, `Nenhum bloco de prática ${blockId}.`));
    b.offline = false;
    if (!b.events.length && b.phase === 'closing' && b.delivered) return say('The block already ended. End your turn.', 'O bloco já acabou. Termine o turno.');
    if (!b.events.length) {
      b.waiter?.(null);
      const text = await new Promise<string | null>((resolve) => {
        const done = (t: string | null) => {
          signal?.removeEventListener('abort', onAbort);
          if (b.waiter === done) b.waiter = null;
          resolve(t);
        };
        const onAbort = () => done(null);
        if (signal?.aborted) return resolve(null);
        signal?.addEventListener('abort', onAbort, { once: true });
        b.waiter = done;
      });
      if (text === null) throw new Error(say('The wait was stopped.', 'A espera foi interrompida.'));
    }
    const lines = b.events.splice(0);
    const ended = lines.some((l) => l.startsWith('ended '));
    if (ended) b.delivered = true;
    const tail = ended
      ? say('Call practice_close with one summary sentence in the learner\'s language, then end your turn.', 'Chame practice_close com uma frase de resumo no idioma do aluno e depois termine o turno.')
      : lines.some((l) => / needs=/.test(l)) ? say('Write one practice_item per needs= line (variantOf set), then call practice_wait again.', 'Escreva um practice_item por linha needs= (com variantOf definido) e chame practice_wait de novo.') : say('Call practice_wait again.', 'Chame practice_wait de novo.');
    return [...lines, tail].join('\n');
  }

  private close(blockId: string, summary: string) {
    const b = this.find(blockId);
    if (!b || b.phase !== 'closing' || !b.closing) throw new Error(say('The block is still running; call practice_wait until it reports ended.', 'O bloco ainda está rodando; chame practice_wait até ele relatar ended.'));
    b.closing.summary = oneLine(summary, 400);
    this.changed();
    return say('Shown on the closing screen. End your turn now; the learner picks Save progress or Not now.', 'Mostrado na tela de encerramento. Termine o turno agora; o aluno escolhe Salvar progresso ou Agora não.');
  }

  // Queues an event for practice_wait; none while the agent is away, since the fallback already covered it.
  private event(b: Block, line: string) {
    if (b.offline) return;
    b.events.push(line);
    if (b.events.length > EVENTS_MAX) b.events.shift();
    b.waiter?.('');
  }

  private current(b: Block, itemId: string) {
    const slot = b.slots[b.cursor];
    if (b.phase !== 'open' || !slot || slot.item !== itemId) return null;
    const st = b.items.get(itemId)!;
    return { slot, st, lin: b.lineages.get(st.root)! };
  }

  private answer(b: Block, itemId: string, option: number) {
    const cur = this.current(b, itemId);
    if (!cur || cur.st.picked || option >= cur.st.item.options.length || cur.st.missed.includes(option)) return;
    const { st, lin } = cur;
    const it = st.item;
    const right = option === it.key;
    const kind = lin.tries === 0 && !lin.skipped ? 'first' : 'retry';
    lin.tries++;
    b.attempts.push({ itemId, concept: lin.concept, at: Date.now(), correct: right, kind, hintDepth: lin.depth, ...(right ? {} : { chose: option }) });
    if (b.attempts.length > ATTEMPTS_MAX) b.attempts.shift();
    st.picked = { option, right };
    if (right) {
      lin.solved = true;
      if (kind === 'first' && lin.depth === 0) lin.clean = true;
      return this.changed();
    }
    st.missed.push(option);
    const ladder = lin.depth >= HINTS;
    if (!ladder) lin.depth++;
    this.event(b, `miss item=${itemId} chose=${option} ${q(it.options[option].label)} hint=${lin.depth}${ladder ? '' : ' needs=variant'}`);
    if (ladder) this.event(b, `ladder item=${itemId} needs=teach`);
    if (b.slots.length < SLOTS_MAX) {
      const at = Math.min(b.cursor + 1 + REQUEUE_GAP, b.slots.length);
      b.slots.splice(at, 0, b.offline ? { item: itemId, returning: true, done: false } : { item: null, waits: { root: lin.root, teach: ladder }, returning: true, done: false });
    }
    this.changed();
  }

  // Hint before answering: the next step of the ladder, and the answer no longer counts as unaided.
  private hint(b: Block, itemId: string) {
    const cur = this.current(b, itemId);
    if (!cur || cur.st.picked || cur.lin.depth >= HINTS) return;
    cur.lin.depth++;
    this.changed();
  }

  // The item goes to the end of the row and counts as not yet (D4).
  private skip(b: Block, itemId: string) {
    const cur = this.current(b, itemId);
    if (!cur || cur.st.picked) return;
    cur.lin.skipped = true;
    b.slots.splice(b.cursor, 1);
    b.slots.push({ ...cur.slot, returning: true });
    this.enter(b);
    this.changed();
  }

  // Out of mastery counts and never asked again (D4); its queued variant slots go too.
  private report(b: Block, itemId: string) {
    const cur = this.current(b, itemId);
    if (!cur) return;
    cur.lin.reported = true;
    b.slots = b.slots.filter((s, i) => i === b.cursor || s.done || (s.waits?.root !== cur.lin.root && (!s.item || b.items.get(s.item)!.root !== cur.lin.root)));
    b.slots.splice(b.cursor, 1);
    this.event(b, `report item=${itemId}`);
    if (b.cursor >= b.slots.length) return this.finish(b);
    this.enter(b);
    this.changed();
  }

  private reason(b: Block, itemId: string, text: string) {
    const cur = this.current(b, itemId);
    const said = oneLine(text, REASON_MAX);
    if (!cur || !cur.st.picked || cur.st.picked.right || !said) return;
    cur.st.reason = said;
    const last = b.attempts.findLast((a) => a.itemId === itemId);
    if (last) last.reason = said;
    this.event(b, `reason item=${itemId} ${q(said)}`);
    this.changed();
  }

  private next(b: Block) {
    const slot = b.slots[b.cursor];
    if (b.phase !== 'open' || !slot?.item || !b.items.get(slot.item)!.picked) return;
    slot.done = true;
    b.cursor++;
    if (b.cursor >= b.slots.length) return this.finish(b);
    this.enter(b);
    this.changed();
  }

  // End practice mid-block, or Back to chat from the closing screen; a chip's view with no block yet just closes.
  private end(b: Block) {
    if (b.phase === 'closing' || !b.bound) {
      b.waiter?.(null);
      this.block = null;
      return this.changed();
    }
    this.finish(b);
  }

  // A slot becoming current starts a fresh showing of its item.
  private enter(b: Block) {
    const id = b.slots[b.cursor]?.item;
    const st = id ? b.items.get(id) : undefined;
    if (!st) return;
    delete st.picked;
    delete st.reason;
  }

  // With the agent away, held slots get the same item again (its hints already moved one step) and unwritten ones drop.
  private fallback(b: Block) {
    const showing = !!b.slots[b.cursor]?.item;
    b.slots = b.slots.filter((s, i) => s.item || s.waits || i < b.cursor);
    for (const s of b.slots) {
      if (s.item || !s.waits) continue;
      s.item = b.lineages.get(s.waits.root)!.latest;
      delete s.waits;
    }
    if (b.phase === 'waiting' && b.slots[b.cursor]?.item) b.phase = 'open';
    if (b.cursor >= b.slots.length) return this.finish(b);
    // An item already on screen keeps its answer.
    if (!showing) this.enter(b);
  }

  private finish(b: Block) {
    // End right after a pick, before Next: that question was answered.
    const cur = b.slots[b.cursor];
    if (cur?.item && b.items.get(cur.item)!.picked) cur.done = true;
    const answered = b.slots.filter((s) => s.done).length;
    const total = b.slots.length;
    b.phase = 'closing';
    b.slots = b.slots.filter((s) => s.item);
    const review = daysFromNow(REVIEW_DAYS[0]);
    const tried = (l: Lineage) => (l.tries > 0 || l.skipped) && !l.reported;
    const mark = (concept: string): PracticeMark => {
      const ls = [...b.lineages.values()].filter((l) => l.concept === concept && tried(l));
      if (!ls.length) return b.mode === 'check' ? 'skipped' : 'not-yet';
      if (ls.some((l) => !l.solved)) return 'not-yet';
      const clean = ls.filter((l) => l.clean).length;
      return clean >= 2 && clean === ls.length ? 'understood' : 'again';
    };
    const open = [...b.lineages.values()].filter((l) => tried(l) && !l.solved).map((l) => b.items.get(l.latest)!.item);
    b.closing = {
      rows: b.concepts.map((c) => ({ concept: c.id, title: c.title, mark: mark(c.id) })),
      unsolved: open.map((it) => ({ question: it.question, answer: it.options[it.key].label, explain: it.explain, review })),
    };
    const reported = new Set([...b.lineages.values()].filter((l) => l.reported).map((l) => l.root));
    const attempts = b.attempts.filter((a) => !reported.has(b.items.get(a.itemId)!.root));
    b.closingText = practiceClosingText(b.closing, open.map((it) => it.id), attempts);
    // Offline the line still goes in: a later practice_wait from the agent picks it up.
    b.events.push(`ended answered=${answered} of ${total}`, b.closingText);
    b.waiter?.('');
    if (b.offline) this.deliver(b);
    this.changed();
  }

  // No practice_wait carries the ended text, so practice_open's row gets the closing data directly (not in the transcript).
  private deliver(b: Block) {
    b.delivered = true;
    if (b.closing && b.bound && !b.id.startsWith('block-')) this.host.push({ type: 'tool-result', id: b.id, error: null, practice: b.closing });
  }

  private async save(b: Block, save: boolean) {
    if (b.phase !== 'closing' || !b.closing || b.closing.saved !== undefined || b.saving) return;
    if (!save) {
      b.closing.saved = false;
      return this.changed();
    }
    b.saving = true;
    try {
      await saveProfile(this.directory, b);
      b.closing.saved = true;
    } catch (e) {
      console.error(`practice profile not saved: ${e instanceof Error ? e.message : String(e)}`);
      this.host.toast(tr('Progress could not be saved'));
    }
    b.saving = false;
    // Sent even when nothing changed: a new snapshot frees the client's buttons after a failure.
    this.changed(true);
  }

  private view(): PracticeView | null {
    const b = this.block;
    if (!b) return null;
    const live = b.phase !== 'closing';
    const dashes = b.slots.map((s, i): { state: PracticeDash; current: boolean } => ({
      state: s.done ? 'answered' : s.returning ? 'returning' : s.item ? 'ready' : 'pending', current: live && i === b.cursor,
    }));
    const slot = live ? b.slots[b.cursor] : undefined;
    const st = slot?.item ? b.items.get(slot.item) : undefined;
    return {
      blockId: b.id, topic: b.topic.title, concepts: b.concepts.map((c) => ({ ...c })), lang: b.lang, mode: b.mode, phase: b.phase, dashes,
      ...(slot && !st ? { step: { n: b.cursor + 1, stage: null } } : {}),
      ...(slot && st ? { item: itemView(st, b.lineages.get(st.root)!, slot) } : {}),
      ...(b.closing ? { closing: { rows: b.closing.rows.map((r) => ({ ...r })), unsolved: b.closing.unsolved.map((u) => ({ ...u })), ...(b.closing.summary ? { summary: b.closing.summary } : {}), ...(b.closing.saved !== undefined ? { saved: b.closing.saved } : {}) } } : {}),
      startedAt: b.startedAt,
    };
  }

  private message() {
    return JSON.stringify({ type: 'practice', sessionId: this.host.id, view: this.view() });
  }

  // force: resend an unchanged view (a second chip click while Focus is already open).
  private changed(force = false) {
    const json = this.message();
    if (json === this.json && !force) return;
    this.json = json;
    for (const fn of this.listeners) fn(json);
  }
}

// Picked field by field, so the key, an unearned rule and the misconceptions never reach a client.
function itemView(st: ItemState, lin: Lineage, slot: Slot): PracticeItemView {
  const it = st.item;
  return {
    id: it.id, question: it.question, options: it.options.map((o) => o.label),
    figure: { html: it.html, width: it.width, height: it.height, alt: it.figure.alt },
    hints: it.hints.slice(0, lin.depth), cue: it.cue, missed: [...st.missed],
    ...(st.picked ? { picked: { ...st.picked } } : {}),
    ...(st.picked?.right ? { rule: it.rule } : {}),
    returning: slot.returning, ...(it.teach ? { teach: it.teach } : {}),
    assisted: lin.depth > 0, ...(st.reason ? { reason: st.reason } : {}),
  };
}

// The learner profile store (spec "Profile store"): one file per topic next to config.json, written only on Save progress.
type ConceptState = {
  title: string;
  status: 'unassessed' | 'practicing' | 'demonstrated' | 'retained' | 'skipped';
  firstTries: { right: number; total: number };
  lastIndependent?: string;
  ladder: number;
  nextReview?: string;
  reviews: number;
  misconceptions: { text: string; attempts: string[] }[];
};
type Profile = {
  version: 1;
  topic: { id: string; title: string; lang: string };
  concepts: Record<string, ConceptState>;
  attempts: (Omit<Attempt, 'chose'> & { blockId: string })[];
  unsolved: { itemId: string; concept: string; question: string; answer: string; explain: string }[];
};


const profilePath = (dir: string, topic: string) => join(dir, `${topic}.json`);

async function readProfile(dir: string, topic: string): Promise<Profile | null> {
  let text: string;
  try {
    text = await readFile(profilePath(dir, topic), 'utf8');
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code === 'ENOENT') return null;
    throw e;
  }
  const p = JSON.parse(text) as Profile;
  if (p?.version !== 1 || !p.concepts || !Array.isArray(p.attempts)) throw new Error(`${profilePath(dir, topic)} is not a version 1 learning profile`);
  return p;
}

async function saveProfile(dir: string, b: Block) {
  const today = dayOf(new Date());
  const p: Profile = (await readProfile(dir, b.topic.id)) ?? { version: 1, topic: { ...b.topic, lang: b.lang }, concepts: {}, attempts: [], unsolved: [] };
  p.topic = { id: b.topic.id, title: b.topic.title, lang: b.lang };
  const kept = [...b.lineages.values()].filter((l) => !l.reported);
  const root = (itemId: string) => b.items.get(itemId)!.root;
  const live = new Set(kept.map((l) => l.root));
  const own = b.attempts.filter((a) => live.has(root(a.itemId)));
  for (const c of b.concepts) {
    const s = (p.concepts[c.id] ??= { title: c.title, status: 'unassessed', firstTries: { right: 0, total: 0 }, ladder: -1, reviews: 0, misconceptions: [] });
    s.title = c.title;
    const prior = s.ladder >= 0;
    const mine = own.filter((a) => a.concept === c.id).map((a) => ({ ...a, kind: a.kind === 'first' && prior ? 'review' as const : a.kind }));
    // Assisted answers never count (R24): a hint shown before the answer makes hintDepth > 0.
    const unaided = mine.filter((a) => a.kind !== 'retry' && a.hintDepth === 0);
    s.firstTries.total += unaided.length;
    s.firstTries.right += unaided.filter((a) => a.correct).length;
    const success = unaided.some((a) => a.correct);
    const slip = mine.some((a) => !a.correct || a.hintDepth > 0) || kept.some((l) => l.concept === c.id && l.skipped && !l.solved);
    if (mine.length) {
      if (!prior) {
        if (success) Object.assign(s, { ladder: 0, lastIndependent: today, nextReview: daysFromNow(REVIEW_DAYS[0]) });
      } else if (slip) {
        Object.assign(s, { ladder: 0, nextReview: daysFromNow(REVIEW_DAYS[0]), ...(success ? { lastIndependent: today } : {}) });
      } else if (success) {
        s.lastIndependent = today;
        // Only a review that was due moves up the ladder (R23).
        if (!s.nextReview || s.nextReview <= today) {
          s.reviews++;
          s.ladder = Math.min(s.ladder + 1, REVIEW_DAYS.length - 1);
          s.nextReview = daysFromNow(REVIEW_DAYS[s.ladder]);
        }
      }
    }
    for (const a of mine) {
      if (a.correct || a.chose === undefined) continue;
      const text = b.items.get(a.itemId)!.item.options[a.chose]?.misconception?.trim();
      if (!text) continue;
      let m = s.misconceptions.find((x) => fold(x.text) === fold(text));
      if (!m) {
        m = { text, attempts: [] };
        s.misconceptions.push(m);
        if (s.misconceptions.length > MISCONCEPTIONS_MAX) s.misconceptions.shift();
      }
      m.attempts.push(`${b.id}/${a.itemId}/${a.at}`);
      if (m.attempts.length > MISCONCEPTION_ATTEMPTS_MAX) m.attempts.shift();
    }
    p.attempts.push(...mine.map(({ chose: _, ...a }) => ({ ...a, blockId: b.id })));
    const history = p.attempts.filter((a) => a.concept === c.id);
    const clean = new Set(history.filter((a) => a.correct && a.kind !== 'retry' && a.hintDepth === 0).map((a) => `${a.blockId}/${a.itemId}`));
    // demonstrated: 2 unaided right first attempts on distinct items; retained: 3 spaced reviews, each on a freshly written item (R22).
    if (s.reviews >= 3) s.status = 'retained';
    else if (clean.size >= 2) s.status = 'demonstrated';
    else if (history.length) s.status = 'practicing';
    else if (b.mode === 'check' && s.status === 'unassessed') s.status = 'skipped';
  }
  if (p.attempts.length > PROFILE_ATTEMPTS_MAX) p.attempts.splice(0, p.attempts.length - PROFILE_ATTEMPTS_MAX);
  for (const l of kept) {
    if (!((l.tries > 0 || l.skipped) && !l.solved)) continue;
    const it = b.items.get(l.latest)!.item;
    p.unsolved = p.unsolved.filter((u) => fold(u.question) !== fold(it.question));
    p.unsolved.push({ itemId: `${b.id}/${it.id}`, concept: l.concept, question: it.question, answer: it.options[it.key].label, explain: it.explain });
  }
  if (p.unsolved.length > PROFILE_UNSOLVED_MAX) p.unsolved.splice(0, p.unsolved.length - PROFILE_UNSOLVED_MAX);
  const file = profilePath(dir, b.topic.id);
  await mkdir(dirname(file), { recursive: true });
  const tmp = `${file}.${process.pid}.${randomUUID().slice(0, 8)}.tmp`;
  await writeFile(tmp, JSON.stringify(p, null, 2));
  await rename(tmp, file);
}

async function listTopics(dir: string) {
  const names = await readdir(dir).catch(() => [] as string[]);
  const today = dayOf(new Date());
  const lines: string[] = [];
  for (const n of names.filter((f) => f.endsWith('.json')).sort()) {
    const p = await readProfile(dir, n.slice(0, -5)).catch(() => null);
    if (!p) continue;
    const cs = Object.values(p.concepts);
    const due = cs.filter((c) => c.nextReview && c.nextReview <= today).length;
    lines.push(`- ${p.topic.id} ${q(p.topic.title)} · ${cs.length} ${say(`concept${cs.length === 1 ? '' : 's'}`, `conceito${cs.length === 1 ? '' : 's'}`)}${due ? ` · ${due} ${say('due for review', 'para revisar')}` : ''}`);
  }
  return lines.length ? [`${say('Saved topics', 'Tópicos salvos')} (${lines.length}):`, ...lines, say('Call learning_profile with a topic id for its concepts.', 'Chame learning_profile com um id de tópico para ver os conceitos dele.')].join('\n') : say('No saved topics yet.', 'Ainda não há tópicos salvos.');
}

async function topicText(dir: string, topic: string) {
  const p = await readProfile(dir, topic);
  if (!p) return say(`No saved profile for ${topic}. Pick a new topic id and keep it for this topic from now on.`, `Nenhum perfil salvo para ${topic}. Escolha um id de tópico novo e mantenha-o para este tópico daqui em diante.`);
  const today = dayOf(new Date());
  const lines = [`${say('Topic', 'Tópico')} ${p.topic.id} ${q(p.topic.title)} (${say('lang', 'idioma')} ${p.topic.lang || say('unknown', 'desconhecido')})`];
  for (const [id, c] of Object.entries(p.concepts)) {
    const review = c.nextReview ? ` · ${say('next review', 'próxima revisão')} ${c.nextReview}${c.nextReview <= today ? say(' (due)', ' (vencida)') : ''}` : '';
    lines.push(`${say('concept', 'conceito')} ${id} ${q(c.title)}: ${c.status} · ${say('unaided first tries', 'primeiras tentativas sem ajuda')} ${c.firstTries.right}/${c.firstTries.total}${c.lastIndependent ? ` · ${say('last unaided check', 'última verificação sem ajuda')} ${c.lastIndependent}` : ''}${review}`);
    for (const m of c.misconceptions) {
      const n = m.attempts.length;
      lines.push(`  ${say('candidate misconception', 'equívoco candidato')}: ${q(m.text)} (${say(`${n} attempt${n === 1 ? '' : 's'}`, `${n} tentativa${n === 1 ? '' : 's'}`)})`);
    }
  }
  for (const u of p.unsolved) lines.push(`${say('unsolved', 'sem solução')} (${u.concept}): ${q(u.question)} · ${say('answer', 'resposta')} ${q(u.answer)}`);
  lines.push(say('Reuse these topic and concept ids in practice_open. A due concept is worth a short review block, offered with practice_offer.', 'Reutilize estes ids de tópico e de conceito em practice_open. Um conceito vencido merece um bloco curto de revisão, oferecido com practice_offer.'));
  return lines.join('\n');
}
