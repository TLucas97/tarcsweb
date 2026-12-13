import { randomUUID } from 'node:crypto';
import type { CanUseTool, PermissionResult } from '@anthropic-ai/claude-agent-sdk';
import {
  ASK_UPLOAD_MAX, BROWSER_CHOICES, ROUND_CANCELLED, VISUAL_WHERE, type AskReply, type BrowserChoice, type Mode, type PeerAsk, type Question, type RoundPick, type ServerEvent, type UiPromptAnswer,
  type PairQuestion, type UiPromptOp, type Upload, type VisualModeAnswer, type VisualModeSpec,
} from '../protocol.ts';
import type { UiAsk } from '../surface.ts';
import type { CodexAsk } from '../codex/agents.ts';
import type { ApprovalDecision } from '../codex/threads.ts';
import type { ChecklistBroker, ChecklistSent, ProtoBroker, ProtoSent, RoundBroker, RoundSent, UploadBroker } from '../appTools.ts';
import type { Phone } from '../phone.ts';
import type { AskFacts } from '../destructive.ts';
import type { BrowserCard } from './browserGate.ts';
import { APP_TOOLS, VISUAL_MODE, cardCommand, checklistKey, checklistSpec, diffDetail, protoKey, roundKey, roundSpec, summarizeFor, toolName, toolName as displayTool } from '../tools.ts';
import { t } from '../config.ts';
import { tr } from '../i18n.ts';
import { say } from '../modelText.ts';
import { saveSettings } from '../settings.ts';
import { oneLine } from '../text.ts';
import { capAdd, guard } from './util.ts';

// Phone push titles for a wait on the user.
const waitTitle = () => t({
  en: { question: 'Claude has a question', plan: 'Claude has a plan', other: 'Claude needs you' },
  'pt-BR': { question: 'Claude tem uma pergunta', plan: 'Claude tem um plano', other: 'Claude precisa de você' },
});
// The CLI gives a composer question 5 s; answer before it gives up.
const UI_ASK_MS = 4000;
// An unanswered Codex approval is cancelled after this.
const CODEX_ASK_MS = 10 * 60_000;
// What the allow card's "Deny…" box accepts.
const DENY_REASON_MAX = 2000;
// ```ui blocks that fell back to raw JSON, held for the next prompt.
const UI_FAIL_MAX = 5;
// How much of the browser card's free text the model gets.
const BROWSER_SAID_MAX = 500;
function uiFailNote(fails: { type: string; why: string }[]) {
  const one = `(${fails[0].type}: ${fails[0].why})`;
  if (fails.length === 1) return say(`Your last reply had a ui block that did not draw ${one}. It showed as raw JSON. Use the documented shape.`, `A sua última resposta teve um bloco ui que não foi desenhado ${one}. Ele apareceu como JSON cru. Use o formato documentado.`);
  const list = fails.map((f) => `- ${f.type}: ${f.why}`).join('\n');
  return say(`Your last reply had ${fails.length} ui blocks that did not draw:\n${list}\nThey showed as raw JSON. Use the documented shapes.`, `A sua última resposta teve ${fails.length} blocos ui que não foram desenhados:\n${list}\nEles apareceram como JSON cru. Use os formatos documentados.`);
}

// card is set on plain permissions (no questions or plan), which other sessions can answer from their heads-up;
// facts go with it, uncut, for the commander's destructive list.
export type Ask = { tool: string; summary: string; at: number; detail?: PairQuestion['detail']; card?: Omit<PeerAsk, 'sessionId' | 'id'>; facts?: AskFacts };

// An AskUserQuestion input in the card's shape; a malformed one falls back to the plain permission card.
function questionsOf(input: Record<string, unknown>): Question[] | undefined {
  if (!Array.isArray(input.questions)) return undefined;
  const str = (v: unknown) => (typeof v === 'string' ? v : '');
  const out = input.questions.flatMap((q: Record<string, unknown>) =>
    q && typeof q.question === 'string' && Array.isArray(q.options)
      ? [{
          question: q.question, header: str(q.header), multiSelect: q.multiSelect === true,
          options: q.options.map((o: Record<string, unknown>) => ({ label: str(o?.label), description: str(o?.description), ...(typeof o?.preview === 'string' ? { preview: o.preview } : {}) })),
        }]
      : [],
  );
  return out.length ? out : undefined;
}
export type UiPromptAsk = { type: 'ui-prompt'; sessionId: string; id: string; op: UiPromptOp; text?: string; mode?: string };
// One pick per question (ask_round), the files sent to ask_upload (none to cancel), or what an ask_prototype, ask_checklist or visual_mode card sent.
export type AskPick = RoundSent | { files: Upload[] } | ProtoSent | ChecklistSent | VisualModeAnswer;
// An ask_round, ask_upload, ask_prototype or ask_checklist handler waiting for the user; id stays null until its tool_use is seen.
// question is what matches it to that tool_use; fits rejects a pick out of range.
type ChoiceWait = { id: string | null; tool: string; question: string; summary: string; detail?: PairQuestion['detail']; fits: (pick: AskPick) => boolean; resolve: (pick: AskPick | null) => void };

// "Waiting for you to run pnpm test": the live line for a pending permission.
export function waitingText(a: Ask) {
  if (a.tool === APP_TOOLS.round) return 'Waiting for your answers';
  if (a.tool === APP_TOOLS.predict) return 'Waiting for your answer';
  if (a.tool === APP_TOOLS.upload) return 'Waiting for your files';
  if (a.tool === APP_TOOLS.prototype) return 'Waiting for you to try the prototype';
  if (a.tool === APP_TOOLS.checklist) return 'Waiting for you to pick from the checklist';
  if (a.tool === VISUAL_MODE) return 'Waiting for you to pick where to build';
  if (a.tool === 'Bash') return `Waiting for you to run ${oneLine(a.summary, 60)}`;
  if (/^(Edit|MultiEdit|Write|NotebookEdit)$/.test(a.tool)) return `Waiting for you to allow editing ${a.summary.split('/').pop()}`;
  return `Waiting for you to allow ${toolName(a.tool)}`;
}

export type AsksHost = {
  id: string;
  cwd: string;
  phone: Phone;
  mode: () => Mode;
  // An approved plan's mode, set in the same reply.
  setMode: (m: Mode) => void;
  beforePlan: () => Mode;
  remoteWanted: () => boolean;
  stopRequested: () => boolean;
  clearActivity: () => void;
  // A pending permission shows on its agent's row.
  permission: (id: string, agentID: string | undefined, on: boolean, row?: string) => void;
  toast: (text: string) => void;
  push: (e: ServerEvent) => void;
  mapChanged: () => void;
  onChange: () => void;
  touch: () => void;
  // A permission card closed: answered here, on the phone, or cancelled because its asker stopped waiting.
  settled: (id: string, allow: boolean, how: AskSettle) => void;
};
export type AskSettle = 'answered' | 'phone' | 'cancelled';

// Everything that waits on the user: permission cards, ask_round/ask_upload, plugin composer questions, ui block failures.
export class Asks {
  private host: AsksHost;
  private pending = new Map<string, (allow: boolean, reply?: AskReply) => void>();
  readonly cards = new Map<string, Ask>();
  private choices: ChoiceWait[] = [];
  // ask_round and ask_upload tool_use ids seen before their handler ran, and clicks that came before it; cleared at turn end.
  private unclaimed: { id: string; tool: string; question: string }[] = [];
  private early = new Map<string, AskPick>();
  // Calls the user denied, for the error notes; cleared at turn end, since their results come within the turn.
  private denied = new Set<string>();
  private uiPromptListeners = new Set<(m: UiPromptAsk) => void>();
  private uiAsks = new Map<string, (a: UiPromptAnswer | null) => void>();
  // ```ui blocks the client could not draw, told to the model on the next prompt; capped at UI_FAIL_MAX and ID_CAP.
  private uiFails: { type: string; why: string }[] = [];
  private uiFailSeen = new Set<string>();

  constructor(host: AsksHost) {
    this.host = host;
  }

  // A permission card or question is waiting on the user.
  get waiting() {
    return this.pending.size > 0 || this.choices.length > 0;
  }

  // Whether the user denied this call; forgets it either way.
  wasDenied(id: string) {
    return this.denied.delete(id);
  }

  subscribeUiPrompt(fn: (m: UiPromptAsk) => void) {
    this.uiPromptListeners.add(fn);
    return () => this.uiPromptListeners.delete(fn);
  }

  answerUiPrompt(id: string, answer: UiPromptAnswer) {
    this.uiAsks.get(id)?.(answer);
  }

  // The first client showing this session answers; none in time reads as an empty, unavailable composer.
  composer(a: UiAsk): Promise<UiPromptAnswer | null> {
    if (!this.uiPromptListeners.size) return Promise.resolve(null);
    const id = randomUUID();
    return new Promise((resolve) => {
      const done = (answer: UiPromptAnswer | null) => {
        clearTimeout(timer);
        this.uiAsks.delete(id);
        resolve(answer);
      };
      const timer = setTimeout(() => done(null), UI_ASK_MS);
      this.uiAsks.set(id, done);
      for (const fn of this.uiPromptListeners) fn({ type: 'ui-prompt', sessionId: this.host.id, id, ...a });
    });
  }

  // A Codex approval as a permission card; it stays until answered, Codex or a stop settles it, or CODEX_ASK_MS passes.
  codexAsk(a: CodexAsk) {
    return new Promise<ApprovalDecision>((resolve) => {
      const id = `codex:${randomUUID()}`;
      let expiry: ReturnType<typeof setTimeout> | undefined;
      const finish = (allow: boolean, reply?: AskReply, cancelled = false) => {
        if (!this.pending.has(id)) return;
        clearTimeout(expiry);
        this.pending.delete(id);
        this.cards.delete(id);
        a.signal.removeEventListener('abort', onAbort);
        this.waitEnded();
        this.host.mapChanged();
        this.host.push({ type: 'permission-resolved', id, allow, ...(reply ? { reply } : {}), ...(cancelled ? { cancelled: true as const } : {}) });
        this.host.settled(id, allow, cancelled ? 'cancelled' : 'answered');
        this.host.onChange();
        this.host.touch();
        resolve(cancelled ? 'cancel' : !allow ? 'decline' : reply?.always ? 'acceptForSession' : 'accept');
      };
      const onAbort = () => finish(false, undefined, true);
      if (a.signal.aborted) return resolve('cancel');
      a.signal.addEventListener('abort', onAbort, { once: true });
      this.pending.set(id, finish);
      // Codex never times an approval out itself, so an unanswered one would hold its turn forever.
      expiry = setTimeout(() => guard('codex approval expiry', () => {
        if (!this.pending.has(id)) return;
        finish(false, undefined, true);
        this.host.toast(tr('{tool} approval expired', { tool: toolName(a.tool) }));
        this.host.push({ type: 'error', message: tr('The {tool} approval ({summary}) went unanswered for {n} minutes, so it was cancelled.', { tool: toolName(a.tool), summary: oneLine(a.summary, 80), n: CODEX_ASK_MS / 60_000 }) });
      }), CODEX_ASK_MS);
      this.waitStarted(waitTitle().other);
      // Command and file approvals are plain cards like Claude's, so other tabs and the commander can answer them; access grants are not.
      const card = a.tool === 'Permissions' ? undefined
        : { tool: a.tool, summary: a.summary, ...(a.command && a.command !== a.summary ? { command: a.command } : {}), ...(a.title ? { title: a.title } : {}), ...(a.detail ? { detail: a.detail } : {}) };
      this.cards.set(id, { tool: a.tool, summary: a.summary, at: Date.now(), ...(card ? { card, facts: a.facts } : {}) });
      this.host.mapChanged();
      this.host.push({ type: 'permission', id, tool: a.tool, summary: a.summary, ...(a.command ? { command: a.command } : {}), title: a.title, always: true, ...(a.detail ? { detail: a.detail } : {}) });
      this.host.onChange();
    });
  }

  // The first browser call's question, as an ask_round card; see BrowserCard. A pick from the panel header aborts with the
  // choice as the reason. said: the card's note and "anything else" text, which the model gets instead of losing them.
  async browserChoice({ limit, chrome, adds }: BrowserCard, signal: AbortSignal): Promise<{ choice: BrowserChoice | null; said: string }> {
    const id = `browser:${randomUUID()}`;
    const round = { title: tr('Browser for this session'), questions: [{
      title: tr('Which Chrome should agents use?'),
      setup: limit ? tr('Here Background covers Playwright and DevTools only. {limit}', { limit }) : tr('The choice holds for this session. You can change it in the Browser panel.'),
      options: [
        { label: tr('Background##browser'), description: tr(adds
          ? 'The Browser panel, running without a window. Playwright (panel) is off in this session, so this turns it on.'
          : 'The Browser panel, running without a window. It does not open the panel or take your focus.') },
        { label: tr('My Chrome'), description: tr(chrome ? 'Your own Chrome through Claude in Chrome, with your sign-ins.' : 'Your own Chrome through Claude in Chrome, which is off in this session. Turn it on in the MCP menu.') },
      ], recommended: null, why: '',
    }] };
    const waiting = this.askRound(round, signal, id);
    this.host.push({ type: 'tool', id, name: APP_TOOLS.round, verb: 'ask', summary: round.title, detail: { kind: 'round', round } });
    const answer = await waiting;
    const header = BROWSER_CHOICES.indexOf(signal.reason);
    const picks = answer?.picks ?? (header >= 0 ? [{ option: header, note: '' }] : null);
    const extra = answer?.extra ?? '';
    this.host.push({ type: 'tool-result', id, error: null, round: picks, ...(extra ? { roundExtra: extra } : {}) });
    const said = oneLine([picks?.[0]?.note ?? '', extra].filter(Boolean).join(' — '), BROWSER_SAID_MAX);
    return { choice: BROWSER_CHOICES[picks?.[0]?.option ?? -1] ?? null, said };
  }

  // ask_round handler (ask_predict's too, by tool): waits for the round's submit in the UI, the abort signal, or an interrupt.
  askRound: RoundBroker = (round, signal, toolUseId, tool = APP_TOOLS.round) => {
    const counts = round.questions.map((q) => q.options.length);
    const fits = (p: AskPick) => 'picks' in p && p.picks.length === counts.length && p.picks.every((a, i) => a.option === null || a.option < counts[i]);
    const summary = oneLine(round.title || round.questions.map((q) => q.title).join(' · '), 120);
    const detail = tool === APP_TOOLS.round ? { kind: 'round' as const, round: roundSpec(round) } : undefined;
    return this.waitFor(tool, roundKey(round), summary, fits, signal, toolUseId, detail) as Promise<RoundSent | null>;
  };

  // ask_upload handler: same wait, settled by the card's send or cancel.
  askUpload: UploadBroker = async (ask, signal, toolUseId) => {
    const fits = (p: AskPick) => !Array.isArray(p) && 'files' in p && p.files.length <= ASK_UPLOAD_MAX;
    const pick = await this.waitFor(APP_TOOLS.upload, ask.prompt, oneLine(ask.prompt, 120), fits, signal, toolUseId);
    return pick && !Array.isArray(pick) && 'files' in pick ? pick.files : null;
  };

  // ask_prototype handler: same wait, settled by the card's Send or "Reply in chat".
  askPrototype: ProtoBroker = async (ask, signal, toolUseId) => {
    const fits = (p: AskPick) => !Array.isArray(p) && 'values' in p;
    const summary = oneLine(ask.title || ask.question || 'Prototype', 120);
    const pick = await this.waitFor(APP_TOOLS.prototype, protoKey(ask), summary, fits, signal, toolUseId);
    return pick && !Array.isArray(pick) && 'values' in pick ? pick : null;
  };

  // ask_checklist handler: same wait, settled by the card's Send or "Reply in chat".
  askChecklist: ChecklistBroker = async (ask, signal, toolUseId) => {
    const count = ask.items.length;
    const fits = (p: AskPick) => 'ticked' in p && p.ticked.every((i) => i < count);
    const summary = oneLine(ask.title || ask.items.map((it) => it.label).join(' · '), 120);
    const pick = await this.waitFor(APP_TOOLS.checklist, checklistKey(ask), summary, fits, signal, toolUseId, { kind: 'checklist', checklist: checklistSpec(ask) });
    return pick && 'ticked' in pick ? pick : null;
  };

  // visual_mode's card: pushed under its own id like browserChoice's, so the PLUMBING tool call needs no row to claim.
  async visualMode(mode: VisualModeSpec, signal: AbortSignal | undefined): Promise<VisualModeAnswer | null> {
    const id = `visual:${randomUUID()}`;
    const fits = (p: AskPick) => 'where' in p && VISUAL_WHERE.includes(p.where) && typeof p.remember === 'boolean';
    const summary = oneLine(mode.title || tr('Where to build the visual'), 120);
    const waiting = this.waitFor(VISUAL_MODE, id, summary, fits, signal, id);
    this.host.push({ type: 'tool', id, name: VISUAL_MODE, verb: 'ask', summary, detail: { kind: 'visual-mode', mode } });
    const pick = await waiting;
    const asked: VisualModeAnswer | null = pick && 'where' in pick
      ? pick.skipped ? { where: pick.where, remember: false, skipped: true } : { where: mode.fixed ?? pick.where, remember: !mode.fixed && pick.remember, ...(mode.figure ? { figure: pick.figure === true } : {}) }
      : null;
    // Written before the card hears back, so it shows "Saved" only for a pick that reached the config file.
    const saveError = asked?.remember ? await saveSettings({ visualBuild: asked.where }) : null;
    const answer = asked && { ...asked, ...(asked.remember ? { saved: !saveError } : {}), ...(saveError ? { saveError } : {}) };
    this.host.push({ type: 'tool-result', id, error: answer ? null : ROUND_CANCELLED, visualMode: answer });
    return answer;
  }

  private waitFor = (tool: string, question: string, summary: string, fits: (p: AskPick) => boolean, signal: AbortSignal | undefined, toolUseId: string | undefined, detail?: PairQuestion['detail']) =>
    new Promise<AskPick | null>((resolve) => {
      let id = toolUseId ?? null;
      if (id) this.unclaimed = this.unclaimed.filter((u) => u.id !== id);
      else {
        const k = this.unclaimed.findIndex((u) => u.tool === tool && u.question === question);
        if (k >= 0) id = this.unclaimed.splice(k, 1)[0].id;
      }
      const w: ChoiceWait = {
        id, tool, question, summary, fits, detail,
        resolve: (pick) => {
          signal?.removeEventListener('abort', onAbort);
          this.choices = this.choices.filter((c) => c !== w);
          if (w.id) this.cards.delete(w.id);
          // "Asking you a question" would read as still waiting once answered.
          this.host.clearActivity();
          this.waitEnded();
          this.host.mapChanged();
          this.host.onChange();
          resolve(pick);
        },
      };
      const onAbort = () => w.resolve(null);
      if (signal?.aborted) return resolve(null);
      signal?.addEventListener('abort', onAbort, { once: true });
      this.choices.push(w);
      this.waitStarted(waitTitle().question);
      this.host.onChange();
      if (id) this.claim(w, id);
    });

  private claim(w: ChoiceWait, id: string) {
    w.id = id;
    this.cards.set(id, { tool: w.tool, summary: w.summary, at: Date.now(), detail: w.detail });
    this.host.mapChanged();
    const early = this.early.get(id);
    if (early !== undefined) {
      this.early.delete(id);
      if (w.fits(early)) w.resolve(early);
    }
  }

  choiceSeen(id: string, tool: string, question: string) {
    // A Codex call can reach the handler, with its id, before its item event.
    if (this.choices.some((c) => c.id === id)) return;
    const w = this.choices.find((c) => c.id === null && c.tool === tool && c.question === question);
    if (w) this.claim(w, id);
    else this.unclaimed.push({ id, tool, question });
  }

  // pick is a round's answers, an upload's files or a prototype's values.
  answerChoice(id: string, pick: AskPick) {
    const w = this.choices.find((c) => c.id === id);
    if (!w) {
      if (this.unclaimed.some((u) => u.id === id)) this.early.set(id, pick);
      return;
    }
    if (w.fits(pick)) w.resolve(pick);
  }

  cancelChoices() {
    for (const w of [...this.choices]) w.resolve(null);
    this.unclaimed = [];
    this.early.clear();
  }

  // A tool_use whose handler never ran, or a denied call with no error note, is left over by now.
  turnEnded() {
    this.denied.clear();
    if (this.choices.length) return;
    this.unclaimed = [];
    this.early.clear();
  }

  // phone-ping: a permission or question still unanswered after the delay pushes to the phone.
  private waitStarted(title: string) {
    this.host.phone.schedule(this.host.id, title, (t) => this.host.toast(t));
  }

  private waitEnded() {
    if (!this.pending.size && !this.choices.length) this.host.phone.cancel(this.host.id);
  }

  answerPermission(id: string, allow: boolean, reply?: AskReply) {
    this.pending.get(id)?.(allow, reply);
  }

  // Every open client and the turn-end check (uiCheck.ts) report the same block, so it is kept once.
  uiBlockFailed(itemId: string, index: number, type: string, why: string) {
    const key = `${itemId}#${index}`;
    if (this.uiFailSeen.has(key)) return;
    capAdd(this.uiFailSeen, key);
    this.uiFails.push({ type: oneLine(type, 40), why: oneLine(why, 300) });
    if (this.uiFails.length > UI_FAIL_MAX) this.uiFails.shift();
  }

  // Consumed by the next prompt, on either provider.
  takeUiFailNote() {
    if (!this.uiFails.length) return null;
    const note = uiFailNote(this.uiFails);
    this.uiFails = [];
    return note;
  }

  canUseTool: CanUseTool = (toolName, input, opts) => this.askTool(toolName, input, opts, null);

  // sub: a claude_agent run asking; its card names it and its row shows the wait.
  askTool(
    toolName: string, input: Record<string, unknown>, { signal, title: asked, defaultToNo, toolUseID, agentID }: Parameters<CanUseTool>[2], sub: { row: string; name: string } | null,
  ) {
    const title = sub ? `Claude · ${sub.name}${asked ? ` — ${asked}` : ''}` : asked;
    return new Promise<PermissionResult>((resolve) => {
      const id = toolUseID || randomUUID();
      const finish = (allow: boolean, reply?: AskReply, elsewhere = false, aborted = false) => {
        this.pending.delete(id);
        this.cards.delete(id);
        // An allowed command keeps its "Running …" line; an answered question does not.
        if (!sub && (toolName === 'AskUserQuestion' || toolName === 'ExitPlanMode')) this.host.clearActivity();
        if (!allow && !elsewhere) this.denied.add(id);
        this.waitEnded();
        this.host.mapChanged();
        this.host.permission(id, agentID, false, sub?.row);
        signal.removeEventListener('abort', onAbort);
        const result = this.decide(toolName, input, allow, reply);
        this.host.push({ type: 'permission-resolved', id, allow, ...(reply ? { reply } : {}), ...(elsewhere ? { elsewhere } : {}) });
        this.host.settled(id, allow, elsewhere ? 'phone' : aborted ? 'cancelled' : 'answered');
        this.host.onChange();
        this.host.touch();
        resolve(result);
      };
      // With Remote Control on, the CLI cancels this ask when the phone answers it first.
      const onAbort = () => finish(false, undefined, this.host.remoteWanted() && !this.host.stopRequested(), true);
      if (signal.aborted) return finish(false);
      signal.addEventListener('abort', onAbort, { once: true });
      this.pending.set(id, finish);
      this.waitStarted(waitTitle()[toolName === 'AskUserQuestion' ? 'question' : toolName === 'ExitPlanMode' ? 'plan' : 'other']);
      const summary = summarizeFor(this.host.cwd, toolName, input);
      const detail = diffDetail(this.host.cwd, toolName, input);
      const questions = toolName === 'AskUserQuestion' ? questionsOf(input) : undefined;
      // The CLI puts the plan file's text into the input before asking.
      const plan = toolName === 'ExitPlanMode' ? (typeof input.plan === 'string' ? input.plan : '') : undefined;
      const mode = this.host.mode();
      const command = cardCommand(this.host.cwd, toolName, input);
      const plain = toolName !== 'AskUserQuestion' && toolName !== 'ExitPlanMode';
      const card = plain ? { tool: displayTool(toolName), summary, ...(command && command !== summary ? { command } : {}), ...(title ? { title } : {}), ...(detail ? { detail } : {}) } : undefined;
      const facts = { tool: toolName, ...(typeof input.command === 'string' ? { command: input.command } : {}), paths: [input.file_path, input.notebook_path, input.path].filter((v) => typeof v === 'string') };
      this.cards.set(id, { tool: toolName, summary, at: Date.now(), detail: questions ? { kind: 'question', questions } : undefined, ...(card ? { card, facts } : {}) });
      this.host.mapChanged();
      this.host.permission(id, agentID, true, sub?.row);
      this.host.push({
        type: 'permission', id, tool: displayTool(toolName), summary, ...(command && command !== summary ? { command } : {}),
        ...(title ? { title } : {}), ...(defaultToNo ? { defaultToNo } : {}), ...(detail ? { detail } : {}),
        ...(questions ? { questions } : {}), ...(plan !== undefined ? { plan, back: mode === 'plan' ? this.host.beforePlan() : mode } : {}),
      });
      this.host.onChange();
    });
  }

  // Answers go back inside the input; an approved plan switches the mode in the same reply.
  private decide(tool: string, input: Record<string, unknown>, allow: boolean, reply?: AskReply): PermissionResult {
    if (!allow) {
      if (tool === 'ExitPlanMode' && reply?.feedback) return { behavior: 'deny', message: `${say('The user wants to keep planning. Revise the plan with this feedback:', 'O usuário quer continuar planejando. Revise o plano com este feedback:')} ${reply.feedback}` };
      // The deny box is one line; index.ts allows plan-sized feedback, so a reason is cut to DENY_REASON_MAX here.
      if (tool !== 'AskUserQuestion' && reply?.feedback) return { behavior: 'deny', message: `${say('The user denied this action and said:', 'O usuário negou esta ação e disse:')} ${reply.feedback.slice(0, DENY_REASON_MAX)}` };
      return { behavior: 'deny', message: tool === 'AskUserQuestion' ? say('The user chose not to answer.', 'O usuário preferiu não responder.') : say('The user denied this action.', 'O usuário negou esta ação.') };
    }
    if (tool === 'AskUserQuestion') return { behavior: 'allow', updatedInput: { ...input, answers: reply?.answers ?? {} } };
    if (tool === 'ExitPlanMode' && reply?.mode) {
      this.host.setMode(reply.mode);
      return { behavior: 'allow', updatedInput: input, updatedPermissions: [{ type: 'setMode', mode: reply.mode, destination: 'session' }] };
    }
    return { behavior: 'allow', updatedInput: input };
  }
}
