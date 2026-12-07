import { randomUUID } from 'node:crypto';
import { readFile, stat } from 'node:fs/promises';
import { basename, isAbsolute } from 'node:path';
import { createSdkMcpServer, tool, type SdkMcpToolDefinition } from '@anthropic-ai/claude-agent-sdk';
import { z } from 'zod';
import {
  APP_TOOLS, BROWSER_CHOICE, BROWSER_RECORD, CHART_MAX, CODE_TOOL, CODEX_TOOLS, OPENCODE_TOOLS, PRACTICE_TOOLS, PROTO_ROWS_MAX, PROTO_STYLES_MAX, THEME_LINE, VISUAL_MODE, acceptOf, chartCuts, checklistText, planCuts, protoText, roundKindOf, roundText, tableCuts, uploadText,
  protoPath, withStyles, VISUAL_ROWS_MAX,
} from './tools.ts';
import { browser } from './browser.ts';
import type { EndWhy, Saved } from './recorder.ts';
import {
  ASK_UPLOAD_MAX, BROWSER_DEFAULTS, CHECKLIST_MAX, CODEX_EFFORTS, MODEL_IDS, PROTO_VARIANTS_MAX, ROUND_CANCELLED, VISUAL_KINDS, acceptsFile, uploadProblem, type BrowserChoice, type Effort, type ProtoComment,
  type RoundPick, type Upload, type VisualKind, type VisualModeAnswer, type VisualModeSpec, type VisualWhere,
} from './protocol.ts';
import { config } from './config.ts';
import type { StartArgs } from './codex/agents.ts';
import type { ClaudeStartArgs } from './claudeAgents.ts';
import type { OpencodeStartArgs } from './opencode/agents.ts';
import { IMAGE_COUNT_MAX, type ImageArgs } from './codex/images.ts';
import { CODE_TOOL_NAME, codeDescription, type CodeBroker } from './codeMode/run.ts';
import { codexAccount } from './codex/account.ts';
import { codex as codexClient } from './codex/client.ts';
import { checkImage, readImage, saveAsked } from './files.ts';
import { oneLine } from './text.ts';
import { say } from './modelText.ts';
import { tr } from './i18n.ts';
import { renderUi } from './modTools.ts';
import type { LogArgs } from './commanderLog.ts';
import type { LinkBroker } from './link/manager.ts';
import { LINK_TOOL_NAMES, linkTools } from './link/tools.ts';

export type RoundInput = { title?: string; questions: { title: string; options: { label: string }[]; kind?: string }[] };
// extra: the round's optional free note, beside the per-question answers.
export type RoundSent = { picks: RoundPick[]; extra: string };
// The session side of ask_round: one pick per question, or null when the round was cancelled.
// tool: the full tool name the card's tool_use carries (ask_predict passes its own); ask_round by default.
export type RoundBroker = (round: RoundInput, signal: AbortSignal | undefined, toolUseId: string | undefined, tool?: string) => Promise<RoundSent | null>;
export type ProtoInput = { title: string; question: string; html: string; variants?: { html: string }[]; from_check?: string };
export type ProtoSent = { values: Record<string, unknown>; note: string; variant?: string | null; comments?: ProtoComment[] };
// The session side of ask_prototype: what the user sent, or null when the call was cancelled.
export type ProtoBroker = (ask: ProtoInput, signal: AbortSignal | undefined, toolUseId: string | undefined) => Promise<ProtoSent | null>;
export type ChecklistInput = { title: string; items: { label: string }[] };
export type ChecklistSent = { ticked: number[]; note: string };
// The session side of ask_checklist: what the user ticked, or null when the call was cancelled.
export type ChecklistBroker = (ask: ChecklistInput, signal: AbortSignal | undefined, toolUseId: string | undefined) => Promise<ChecklistSent | null>;
// The session side of visual_mode's card: where the user wants the visual built, or null when the call was cancelled.
export type VisualModeBroker = (mode: VisualModeSpec, signal: AbortSignal | undefined) => Promise<VisualModeAnswer | null>;
export type UploadInput = { prompt: string; accept: string[] };
// The session side of ask_upload: the files the user sent (none when they cancelled), or null when the call was cancelled.
export type UploadBroker = (ask: UploadInput, signal: AbortSignal | undefined, toolUseId: string | undefined) => Promise<Upload[] | null>;
// The session side of the Codex tools; each resolves with the text for the model and throws with one it can relay.
export type CodexBroker = {
  start: (args: StartArgs, toolUseId: string | undefined) => Promise<string>;
  message: (agentId: string, text: string) => Promise<string>;
  stop: (agentId: string) => Promise<string>;
  // Starts a background job and answers at once; its task-notification brings the pictures.
  image: (args: ImageArgs, toolUseId: string | undefined, look: boolean) => Promise<string>;
};
// The session side of the Claude subagent tools (Codex tabs only); same contract as CodexBroker.
export type ClaudeBroker = {
  start: (args: ClaudeStartArgs, toolUseId: string | undefined) => Promise<string>;
  message: (agentId: string, text: string) => Promise<string>;
  stop: (agentId: string) => Promise<string>;
};
export type OpenCodeBroker = {
  start: (args: OpencodeStartArgs, toolUseId: string | undefined) => Promise<string>;
  message: (agentId: string, text: string) => Promise<string>;
  stop: (agentId: string) => Promise<string>;
};
// open: show_url's page in the Browser panel, for this session's user.
// No handoff: the source's conversation is summarized for it. No model: the source's settings.
// files: attachments for the new session's first message.
export type SessionTransfer = { folder: string; instruction: string; handoff?: string; parent?: string; subsession?: boolean; worktree?: boolean; model?: string; effort?: Effort; files?: Upload[] };
export type ManageArgs = { action: 'list' | 'close' | 'archive' | 'unarchive' | 'delete'; session_id?: string; worktree?: boolean; limit?: number };
export type SessionBroker = {
  search?: (query: string) => Promise<string>;
  read?: (id: string) => Promise<string>;
  open: (args: SessionTransfer, signal?: AbortSignal) => Promise<string>;
  // signal: the voice call's, so a target still waking sends nothing once the call ended.
  message: (id: string, text: string, signal?: AbortSignal, files?: Upload[]) => Promise<string>;
  summary: (text?: string, report?: boolean) => Promise<string>;
  manage: (args: ManageArgs, signal?: AbortSignal) => Promise<string>;
  // Only the commander session's broker has it: it swaps the session tools for the commander's set.
  commander?: {
    log: (args: LogArgs) => Promise<string>;
    overview: (repo?: string, page?: number) => Promise<string>; read: (id: string, before?: number) => Promise<string>;
    // callId: the tool call's id, so only the commander's main thread can answer.
    answer: (sessionId: string, askId: string, decision: 'allow' | 'deny' | 'leave', reason: string, callId: string | undefined) => Promise<string>;
  };
};
// browserChoice: sets the session's browser, or
// asks the user once (ask), and returns what the model should know.
export type Brokers = {
  guardFile?: (path: string, operation: 'Read' | 'Write', signal?: AbortSignal) => Promise<void>;
  round: RoundBroker; upload: UploadBroker; prototype: ProtoBroker; checklist: ChecklistBroker; open: (url: string) => Promise<void>; codex: CodexBroker; claude?: ClaudeBroker; opencode?: OpenCodeBroker; sessions?: SessionBroker;
  browserChoice?: (choice: BrowserChoice | 'ask', signal: AbortSignal) => Promise<string>;
  // project_command: the session folder's run bar (runbar/index.ts agent()).
  commands?: (args: ProjectCommandArgs) => Promise<string>;
  // The session's ask_prototype checks, kept across its CLI restarts; without it they live as long as this server.
  protoChecks?: ProtoChecks;
  // Claude tabs only: without it (Codex, forks) visual_mode always answers here, since there is no background subagent to hand to.
  visualMode?: VisualModeBroker;
  // Code Mode on: the code tool runs a program whose inner calls pass the user's hooks and rules (codeMode/run.ts).
  code?: CodeBroker;
  // The session link's remote_* tools (link/manager.ts).
  link?: LinkBroker;
  // Practice mode's block (session/practice.ts); without it the tools answer that they run only in the live session.
  practice?: PracticeBroker;
};
export type ProjectCommandArgs = { action: 'list' | 'add' | 'update' | 'remove'; id?: string; label?: string; command?: string; cwd?: string; kind?: 'service' | 'action'; destructive?: boolean };

export type PracticeOpenInput = { topic: { id: string; title: string }; concepts: { id: string; title: string }[]; mode: 'practice' | 'check'; lang: string; planned: number };
export type PracticeItemInput = {
  blockId: string; id: string; concept: string; level: 'recognize' | 'predict'; question: string;
  options: { label: string; misconception?: string }[]; key: number; hints: string[]; cue: string; rule: string; explain: string;
  figure: { html: string; width: number; rows: number; form: 'cards' | 'plan' | 'object' | 'plates'; alt: string };
  variantOf?: string; teach?: string;
};
// The session side of the practice tools (session/practice.ts); each throws with a reason the model can act on.
export type PracticeBroker = {
  open: (args: PracticeOpenInput, toolUseId: string | undefined) => string;
  item: (args: PracticeItemInput) => string;
  wait: (blockId: string, signal: AbortSignal | undefined) => Promise<string>;
  close: (blockId: string, summary: string) => string;
  profile: (topic: string | undefined) => Promise<string>;
};
const noPractice = () => new Error(say('Practice mode runs only in the live session.', 'O modo prática só roda na sessão ao vivo.'));
// Forks and voice calls: the tools stay listed, so the prompt prefix matches the live CLI's.
const NO_PRACTICE: PracticeBroker = {
  open: () => { throw noPractice(); }, item: () => { throw noPractice(); }, close: () => { throw noPractice(); },
  wait: async () => { throw noPractice(); }, profile: async () => { throw noPractice(); },
};
// The practice tools' short names; a tab with Settings › Tutor off leaves them out.
export const PRACTICE_ONLY = Object.values(PRACTICE_TOOLS).map((n) => n.replace('mcp__app__', ''));
// Becomes a file name in the learning store, so a slug.
export const PRACTICE_TOPIC_ID = /^[a-z0-9][a-z0-9_-]{0,79}$/;
const PRACTICE_ID = z.string().trim().min(1).max(80).regex(/^\S+$/, 'no spaces');

// The app tools that need the Codex CLI; a Claude tab leaves them out when it is not installed.
export const CODEX_ONLY = ['codex_agent', 'codex_message', 'codex_stop', 'generate_image'];
// The cached install fact; unknown (before the boot probe ends) counts as installed.
export const codexInstalled = () => codexAccount.status?.installed ?? (codexClient.binary ? !!codexClient.binary.path : true);
// Called once at boot, so no message has to start a process to learn it.
export const probeCodex = () => void codexClient.checkBinary().catch(() => {});

// ROUND_CANCELLED stays English: the clients compare the card's error with it.
const NO_ANSWER = { content: [{ type: 'text' as const, text: ROUND_CANCELLED }], isError: true };
// A round sent with nothing answered: the user closed the card to talk first.
const skipped = () => say('The user closed the card without answering, to reply in the chat instead. End your turn now and wait for their message; do not pick for them.',
  'O usuário fechou o card sem responder, para responder no chat. Termine o turno agora e espere a mensagem dele; não escolha por ele.');
const said = (text: string) => ({ content: [{ type: 'text' as const, text }] });
const failed = (e: unknown) => ({ content: [{ type: 'text' as const, text: e instanceof Error ? e.message : String(e) }], isError: true });
// The abort signal and the call's id: Claude's tool_use id, or Codex's callId, which is its mcpToolCall item id (rows use `cx:<item id>`).
const callOf = (extra: unknown) => {
  const x = (extra ?? {}) as { signal?: AbortSignal; _meta?: Record<string, unknown> };
  const id = x._meta?.['claudecode/toolUseId'];
  const cx = x._meta?.callId;
  return { signal: x.signal, id: typeof id === 'string' ? id : typeof cx === 'string' ? `cx:${cx}` : undefined };
};

// Per kind: its name in visual_mode's answer, how a background subagent checks it, and how the main shows it afterwards.
const VISUAL_STEPS: Record<VisualKind, Record<'name' | 'check' | 'show', [en: string, pt: string]>> = {
  render_ui: {
    name: ['render_ui picture', 'imagem de render_ui'],
    check: ['call mcp__visual__render_ui with check: true only, never without it, and return the final check_id and the PNG path',
      'chamar mcp__visual__render_ui só com check: true, nunca sem ele, e devolver o check_id final e o caminho do PNG'],
    show: ['call mcp__visual__render_ui with only from_check set to that check_id', 'chame mcp__visual__render_ui só com from_check definido com esse check_id'],
  },
  ask_prototype: {
    name: ['ask_prototype page', 'página de ask_prototype'],
    check: ['call mcp__app__ask_prototype with check: true only, never without it, and return the final check_id and the PNG paths',
      'chamar mcp__app__ask_prototype só com check: true, nunca sem ele, e devolver o check_id final e os caminhos dos PNGs'],
    show: ['call mcp__app__ask_prototype with only from_check set to that check_id', 'chame mcp__app__ask_prototype só com from_check definido com esse check_id'],
  },
  replay: {
    name: ['replay', 'replay'],
    check: ['write the replay and call mcp__replay__open with check: true only, never without it, and return the manifest path and the PNG paths',
      'escrever o replay e chamar mcp__replay__open só com check: true, nunca sem ele, e devolver o caminho do manifesto e os caminhos dos PNGs'],
    show: ['call mcp__replay__open with that manifest path, without check', 'chame mcp__replay__open com esse caminho de manifesto, sem check'],
  },
};

// figure is the user's pick on the offered isometric figure; undefined when none was offered.
function figureText(figure: boolean | undefined, where: VisualWhere) {
  if (figure === undefined) return '';
  if (!figure) return say('\nThe user chose no isometric figure: do not load tarcsweb:iso-figure or anatomy.', '\nO usuário escolheu ficar sem figura isométrica: não carregue tarcsweb:iso-figure nem anatomy.');
  return where === 'here'
    ? say('\nThe user wants an isometric 3D figure: load the tarcsweb:iso-figure skill with the Skill tool and draw the figure with it.',
      '\nO usuário quer uma figura 3D isométrica: carregue a skill tarcsweb:iso-figure com a ferramenta Skill e desenhe a figura com ela.')
    : say('\nThe user wants an isometric 3D figure: tell the subagent to load the tarcsweb:iso-figure skill with the Skill tool and draw the figure with it.',
      '\nO usuário quer uma figura 3D isométrica: diga ao subagente para carregar a skill tarcsweb:iso-figure com a ferramenta Skill e desenhar a figura com ela.');
}

export function visualModeText(where: VisualWhere, kind: VisualKind, figure?: boolean) {
  const k = VISUAL_STEPS[kind];
  if (where === 'here') {
    return say(`Build it here: make the ${k.name[0]} yourself now, in this turn, and show it as usual.`, `Construa aqui: faça você mesmo o visual (${k.name[1]}) agora, neste turno, e mostre-o como sempre.`) + figureText(figure, where);
  }
  return say([
    'Build it in the background, so the chat stays free:',
    '1. Call the Agent tool once with subagent_type "general-purpose", model "opus", effort "high" and run_in_background true.',
    '2. Make its prompt self-contained, since it has none of this conversation: the facts with file:line, what to show, the hard limits (page count, variants, states, canvas size), and for a prototype of this app its real components (file paths, class names, pasted markup and CSS, the dark theme tokens).',
    `3. Tell it to ${k.check[0]}. It never shows anything to the user and never calls mcp__app__visual_mode.`,
    `4. End your turn with one short line saying the ${k.name[0]} is being built.`,
    `When its notification arrives, show it yourself: ${k.show[0]}. A card shown by a subagent never reaches the chat.`,
  ].join('\n'), [
    'Construa em segundo plano, para o chat ficar livre:',
    '1. Chame a ferramenta Agent uma vez com subagent_type "general-purpose", model "opus", effort "high" e run_in_background true.',
    '2. Faça o prompt dele se bastar sozinho, já que ele não tem nada desta conversa: os fatos com arquivo:linha, o que mostrar, os limites rígidos (número de páginas, variantes, estados, tamanho da tela) e, para um protótipo deste app, os componentes reais (caminhos de arquivos, nomes de classes, marcação e CSS colados, os tokens do tema escuro).',
    `3. Diga a ele para ${k.check[1]}. Ele nunca mostra nada ao usuário e nunca chama mcp__app__visual_mode.`,
    `4. Termine o turno com uma linha curta dizendo que o visual (${k.name[1]}) está sendo construído.`,
    `Quando a notificação dele chegar, mostre você mesmo: ${k.show[1]}. Um card mostrado por um subagente nunca chega ao chat.`,
  ].join('\n')) + figureText(figure, where);
}

// Allowed without a prompt: a Codex agent asks for its own approvals under the tab's mode; browser_record and
// browser_choice go through the session's browser choice card.
// project_command only suggests; nothing runs until the user accepts and clicks. manage_session asks its own card before a delete.
export const APP_TOOL_NAMES = [...Object.values(APP_TOOLS), ...Object.values(PRACTICE_TOOLS), ...Object.values(CODEX_TOOLS), ...Object.values(OPENCODE_TOOLS), BROWSER_RECORD, BROWSER_CHOICE, VISUAL_MODE, CODE_TOOL, 'mcp__app__open_session', 'mcp__app__session_message', 'mcp__app__group_summary', 'mcp__app__manage_session', 'mcp__app__project_command', 'mcp__app__session_overview', 'mcp__app__session_read', 'mcp__app__commander_log', ...LINK_TOOL_NAMES];
// Added to the commander's allow list only; the tool refuses unless auto-approve is on.
export const PERMISSION_ANSWER = 'mcp__app__permission_answer';

const ENDED: Partial<Record<EndWhy, [en: string, pt: string]>> = {
  limit: ['It had already stopped at the 15-minute limit.', 'Ela já tinha parado no limite de 15 minutos.'],
  size: ['It had already stopped at the size limit.', 'Ela já tinha parado no limite de tamanho.'],
  chrome: ['It stopped early because the browser stopped.', 'Ela parou antes porque o navegador parou.'],
};
// The first line is what tools.ts reads back (VIDEO_SAVED) to show the video in the conversation, so it stays English.
const savedReply = (s: Saved) =>
  said([`Saved video: ${s.path} (${s.w}x${s.h}, ${(s.ms / 1000).toFixed(1)} s)`, ...(ENDED[s.why] ? [say(...ENDED[s.why]!)] : []), say('The user already sees the video in the chat.', 'O usuário já vê o vídeo no chat.')].join('\n'));

async function record(action: 'start' | 'stop', title: string | undefined) {
  if (action === 'stop') return savedReply(await browser.recordStop());
  await browser.ensure();
  await browser.recordStart(title ?? null);
  return said(say("Recording the Browser panel's active tab (up to 15 minutes). Drive the page now, then call browser_record with action stop.",
    'Gravando a aba ativa do painel do navegador (até 15 minutos). Use a página agora e depois chame browser_record com action stop.'));
}

// Loaded up front, so the model needs no ToolSearch round trip before a visual.
const LOAD = { alwaysLoad: true };
// A session's ask_prototype checks by check_id, so the show call passes from_check instead of writing the pages again; the newest PROTO_CHECKS_MAX stay.
type ProtoArgs = { html?: string; path?: string; variants?: { label: string; html?: string; path?: string }[]; placeholders?: string; styles?: string[]; question?: string; title?: string; width?: number; rows?: number };
export type ProtoChecks = Map<string, ProtoArgs>;
const PROTO_CHECKS_MAX = 20;
// The card cuts to fixed limits; the reply names each cut so the model knows the user saw less.
const shown = (what: string, pt: string, cuts: (input: unknown) => string[]) => async (args: unknown) => {
  const cut = cuts(args);
  return said(`${say(`Shown to the user as a ${what}`, `Mostrado ao usuário como ${pt}`)}${cut.length ? `: ${cut.join(', ')}` : ''}.`);
};

function pageUrl(raw: string): URL | string {
  let u: URL;
  try {
    u = new URL(raw.trim());
  } catch {
    return say(`"${oneLine(raw, 200)}" is not a valid URL. Give a full address, such as https://example.com or http://localhost:5173.`,
      `"${oneLine(raw, 200)}" não é uma URL válida. Dê um endereço completo, como https://example.com ou http://localhost:5173.`);
  }
  const scheme = u.protocol.replace(/:$/, '');
  return scheme === 'http' || scheme === 'https' ? u : say(`Only http and https pages open in the Browser panel, not ${scheme}.`, `Só páginas http e https abrem no painel do navegador, não ${scheme}.`);
}

async function showImage(path: string) {
  const r = await checkImage(path);
  if (typeof r === 'string') return failed(`${r} (${oneLine(path, 300)})`);
  // The first line is what tools.ts reads back (IMAGE_SHOWN) to sign the picture for the card, so it stays English.
  return said(`Shown image: ${path}${r.w && r.h ? ` (${r.w}x${r.h})` : ''}\n${say('The user sees it in the chat.', 'O usuário a vê no chat.')}`);
}

const NAMED_MIME: Record<string, string> = { '.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg', '.gif': 'image/gif', '.webp': 'image/webp' };

async function askUpload(upload: UploadBroker, args: { prompt: string; accept?: string[] }, extra: unknown) {
  const ask = { prompt: args.prompt, accept: acceptOf(args.accept) };
  const x = callOf(extra);
  const files = await upload(ask, x.signal, x.id);
  if (!files?.length) return NO_ANSWER;
  // The card filters by accept already; this catches a client that did not. A picture it scaled down is webp now, so its name's type counts too.
  const named = (f: Upload) => (f.kind === 'image' ? NAMED_MIME[/\.\w+$/.exec(f.name.toLowerCase())?.[0] ?? ''] ?? f.mime : f.mime);
  const off = files.filter((f) => !acceptsFile(ask.accept, f.name, f.mime) && !acceptsFile(ask.accept, f.name, named(f))).map((f) => oneLine(f.name, 80));
  if (off.length) {
    const [accept, names] = [ask.accept.join(', '), off.join(', ')];
    return failed(say(`The user's files did not match accept (${accept}): ${names}.`, `Os arquivos do usuário não correspondem a accept (${accept}): ${names}.`));
  }
  try {
    return said(uploadText(await saveAsked(files.slice(0, ASK_UPLOAD_MAX))));
  } catch (e) {
    return failed(tr('The files could not be saved: {error}', { error: e instanceof Error ? e.message : String(e) }));
  }
}

// Claude subagents need a Claude main's Agent tool otherwise, so only brokers with claude get these.
// The definitions below are functions: a tool server is built in the language of the moment (say).
const agentName = () => z.string().describe(say('Short name shown in the agents panel (3-6 words)', 'Nome curto mostrado no painel de agentes (3 a 6 palavras)'));
const agentTask = (who: string) => z.string().describe(say(`The whole task: ${who} has none of this conversation, so include the goal, files, constraints and how to verify`,
  `A tarefa inteira: o ${who} não tem nada desta conversa, então inclua o objetivo, os arquivos, as restrições e como verificar`));
const agentFolder = () => z.string().optional().describe(say('Working folder, absolute or relative to the session folder; defaults to the session folder', 'Pasta de trabalho, absoluta ou relativa à pasta da sessão; o padrão é a pasta da sessão'));
const claudeAgentDef = () => ({
  description: say('Start a Claude (Anthropic) coding agent in the background, like a background subagent. Returns its agent id at once; its final report arrives later as a task-notification, so do not poll or wait for it. Several can run in parallel. It runs in this tab\'s folder under its permission mode and reports its own progress.',
    'Inicia um agente de código Claude (Anthropic) em segundo plano, como um subagente em segundo plano. Devolve o id do agente na hora; o relatório final chega depois como uma task-notification, então não fique consultando nem esperando por ele. Vários podem rodar em paralelo. Ele roda na pasta desta aba, no modo de permissão dela, e relata o próprio progresso.'),
  shape: {
    description: agentName(),
    prompt: agentTask('Claude'),
    model: z.string().optional().describe(say('Claude model id: claude-sonnet-5-5 (default), claude-opus-5-5 for hard work, claude-haiku-5-5 for quick searches and mechanical edits, claude-fable-5-2 for surgical high-stakes edits (ask the user first)',
      'Id do modelo Claude: claude-sonnet-5-5 (padrão), claude-opus-5-5 para trabalho difícil, claude-haiku-5-5 para buscas rápidas e edições mecânicas, claude-fable-5-2 para edições cirúrgicas de alto risco (pergunte antes ao usuário)')),
    effort: z.enum(['low', 'medium', 'high', 'xhigh', 'max']).optional().describe(say('Reasoning effort; use high unless the task is trivial', 'Esforço de raciocínio; use high, a menos que a tarefa seja trivial')),
  },
});
const codexAgentDef = () => ({
  description: say('Start a Codex (OpenAI) coding agent in the background, like a background subagent. Returns its agent id at once; its final report arrives later as a task-notification, so do not poll or wait for it. Several can run in parallel. It runs under this tab\'s permission mode and reports its own progress.',
    'Inicia um agente de código Codex (OpenAI) em segundo plano, como um subagente em segundo plano. Devolve o id do agente na hora; o relatório final chega depois como uma task-notification, então não fique consultando nem esperando por ele. Vários podem rodar em paralelo. Ele roda no modo de permissão desta aba e relata o próprio progresso.'),
  shape: {
    description: agentName(),
    prompt: agentTask('Codex'),
    model: z.string().optional().describe(say('Codex model id, e.g. gpt-6.1-sol or gpt-6-astra; omit for the account default', 'Id do modelo Codex, ex.: gpt-6.1-sol ou gpt-6-astra; omita para usar o padrão da conta')),
    // The levels Codex models list in supportedReasoningEfforts; max and ultra exist on some models only.
    effort: z.enum(['low', 'medium', 'high', 'xhigh', 'max', 'ultra']).optional().describe(say('Reasoning effort; omit for the model default. max and ultra exist on some models only', 'Esforço de raciocínio; omita para usar o padrão do modelo. max e ultra existem só em alguns modelos')),
    service_tier: z.enum(['default', 'fast', 'ultrafast']).optional().describe(say('Processing speed, separate from reasoning effort: default for standard speed, fast for priority processing, or ultrafast when supported by the model and account. Faster tiers can consume more quota or cost more; use when requested. Omit to use the session\'s Codex agents speed.',
      'Velocidade de processamento, separada do esforço de raciocínio: default para a velocidade padrão, fast para processamento prioritário, ou ultrafast quando o modelo e a conta permitirem. Níveis mais rápidos podem consumir mais cota ou custar mais; use quando pedirem. Omita para usar a velocidade dos agentes Codex da sessão.')),
    cwd: agentFolder(),
  },
});
const opencodeAgentDef = () => ({
  description: say('Start an OpenCode coding agent in the background. Returns its agent id at once; its final report arrives later as a task-notification, so do not poll or wait for it. Several can run in parallel. It runs under this tab\'s permission mode and reports its own progress.',
    'Inicia um agente de código OpenCode em segundo plano. Devolve o id do agente na hora; o relatório final chega depois como uma task-notification, então não fique consultando nem esperando por ele. Vários podem rodar em paralelo. Ele roda no modo de permissão desta aba e relata o próprio progresso.'),
  shape: {
    description: agentName(),
    prompt: agentTask('OpenCode'),
    model: z.string().optional().describe(say('OpenCode model id from the connected model catalog, e.g. opencode:openai/gpt-6.1-sol; omit for the account default', 'Id do modelo OpenCode no catálogo de modelos conectados, ex.: opencode:openai/gpt-6.1-sol; omita para usar o padrão da conta')),
    effort: z.string().optional().describe(say('Variant supported by this OpenCode model; omit for the model default', 'Variante aceita por este modelo OpenCode; omita para usar o padrão do modelo')),
    cwd: agentFolder(),
  },
});
const openSessionDef = () => ({
  description: say('Open a fresh tarcsweb tab ONLY when the user explicitly asks for a new session or sub-session, in the folder they name. Never initiate this yourself or choose a folder for them. A request for an agent or subagent is not a request for a session: use the Agent tool (or codex_agent) for that. Write a focused handoff of relevant status, decisions, constraints, files and next steps; do not copy raw messages or secrets. For each screenshot or prototype that matters, add one short sentence on what it shows and what the user decided about it; the app appends the files themselves. The handoff and user instruction start its first turn immediately. With subsession false (the default) the new tab is an independent session: it gets the handoff, but joins no group and shares no group summary with this one. For a standalone session sharing a repository, the app asks about a worktree on every call. For a sub-session sharing a repository, a separate worktree is mandatory. The main session coordinates and merges results. Returns the tab id for session_message.',
    'Abre uma aba nova do tarcsweb SÓ quando o usuário pede explicitamente uma nova sessão ou subsessão, na pasta que ele citar. Nunca faça isso por iniciativa própria nem escolha uma pasta por ele. Um pedido de agente ou subagente não é um pedido de sessão: para isso, use a ferramenta Agent (ou codex_agent). Escreva um handoff focado, com status, decisões, restrições, arquivos e próximos passos relevantes; não copie mensagens cruas nem segredos. Para cada captura de tela ou protótipo que importa, acrescente uma frase curta sobre o que mostra e o que o usuário decidiu a respeito; o app anexa os arquivos. O handoff e a instrução do usuário iniciam o primeiro turno dela na hora. Com subsession false (o padrão), a aba nova é uma sessão independente: recebe o handoff, mas não entra em nenhum grupo nem compartilha resumo de grupo com esta. Para uma sessão independente no mesmo repositório, o app pergunta sobre um worktree a cada chamada. Para uma subsessão no mesmo repositório, um worktree separado é obrigatório. A sessão principal coordena e junta os resultados. Devolve o id da aba para session_message.'),
  shape: {
    folder: z.string().trim().min(1).max(4096).describe(say('Folder explicitly named by the user', 'Pasta citada explicitamente pelo usuário')),
    instruction: z.string().trim().min(1).max(16000).describe(say('The user request and focus for the new session', 'O pedido do usuário e o foco da nova sessão')),
    handoff: z.string().trim().min(1).max(100000).describe(say('Focused handoff written by this source session, never raw messages', 'Handoff focado escrito por esta sessão de origem, nunca mensagens cruas')),
    subsession: z.boolean().optional().describe(say('True when the user asks for a sub-session in this session’s group. Only main sessions can create children. False or omitted: an independent session with no shared group summary.',
      'true quando o usuário pede uma subsessão no grupo desta sessão. Só sessões principais podem criar filhas. false ou omitido: uma sessão independente, sem resumo de grupo compartilhado.')),
    worktree: z.boolean().optional().describe(say('Use a separate worktree. Sub-sessions sharing a repository always require one.', 'Usa um worktree separado. Subsessões no mesmo repositório sempre exigem um.')),
    model: z.string().trim().min(1).max(64).optional().describe(say(`Model for the new tab when the user asks for one; omit to keep this session's. Claude: ${MODEL_IDS.join(', ')}. Codex: "codex" for its default model, or a Codex model id.`,
      `Modelo da aba nova quando o usuário pedir um; omita para manter o desta sessão. Claude: ${MODEL_IDS.join(', ')}. Codex: "codex" para o modelo padrão dele, ou um id de modelo Codex.`)),
    effort: z.enum(CODEX_EFFORTS as [Effort, ...Effort[]]).optional().describe(say('Reasoning effort for that model; omit to keep this session\'s when it fits.', 'Esforço de raciocínio desse modelo; omita para manter o desta sessão quando servir.')),
  },
});
const agentId = (tool: string) => z.string().describe(say(`The id ${tool} returned`, `O id que ${tool} devolveu`));
const claudeMessageDef = () => ({
  description: say('Send a follow-up to a Claude agent started with claude_agent. A running agent gets it after its current step; a finished one starts a new turn and reports again when done.',
    'Manda uma continuação a um agente Claude iniciado com claude_agent. Um agente em execução a recebe depois do passo atual; um que já terminou começa um novo turno e relata de novo quando acabar.'),
  shape: { agent_id: agentId('claude_agent'), message: z.string() },
});
const codexMessageDef = () => ({
  description: say('Send a follow-up to a Codex agent started with codex_agent. A running agent gets it mid-turn; a finished one starts a new turn and reports again when done.',
    'Manda uma continuação a um agente Codex iniciado com codex_agent. Um agente em execução a recebe no meio do turno; um que já terminou começa um novo turno e relata de novo quando acabar.'),
  shape: { agent_id: agentId('codex_agent'), message: z.string() },
});
const opencodeMessageDef = () => ({
  description: say('Send a follow-up to an OpenCode agent started with opencode_agent. A running agent queues it; a finished one starts a new turn and reports again when done.',
    'Manda uma continuação a um agente OpenCode iniciado com opencode_agent. Um agente em execução a põe na fila; um que já terminou começa um novo turno e relata de novo quando acabar.'),
  shape: { agent_id: agentId('opencode_agent'), message: z.string() },
});
const sessionMessageDef = () => ({
  description: say('Send a follow-up to an open tarcsweb tab by the id returned by open_session. Use to coordinate the work the user asked to move. Busy tabs queue it; idle tabs start a turn. This addresses tabs, not subagents.',
    'Manda uma continuação a uma aba aberta do tarcsweb, pelo id que open_session devolveu. Use para coordenar o trabalho que o usuário pediu para mover. Abas ocupadas a põem na fila; abas ociosas começam um turno. Isto fala com abas, não com subagentes.'),
  shape: { session_id: z.string().min(1).max(200), message: z.string().trim().min(1).max(100000) },
});

const manageShape = () => ({
  action: z.enum(['list', 'close', 'archive', 'unarchive', 'delete']),
  session_id: z.string().trim().min(1).max(200).optional().describe(say('An id from list; every action but list', 'Um id de list; toda action menos list')),
  worktree: z.boolean().optional().describe(say('delete only: also remove the git worktree tarcsweb made for it (its branch stays; kept if it has uncommitted changes)', 'Só em delete: remove também o worktree git que o tarcsweb criou para ela (o branch fica; o worktree é mantido se tiver mudanças sem commit)')),
  limit: z.number().int().min(1).max(200).optional().describe(say('list only: how many saved sessions, newest first (default 30)', 'Só em list: quantas sessões salvas, das mais novas às mais antigas (padrão 30)')),
});

const SENT_IMAGES_MAX = 5;
// Under the 7 MB of base64 an image upload may carry.
const SENT_IMAGE_BYTES = 5_000_000;
const sentImagesArg = () => z.array(z.string().trim().min(1).max(4096)).max(SENT_IMAGES_MAX).optional()
  .describe(say(`Absolute paths of up to ${SENT_IMAGES_MAX} local image files (png, jpg, gif, webp) to attach. The session receives them as real images, as when the user attaches them; use this instead of writing a path in the text`,
    `Caminhos absolutos de até ${SENT_IMAGES_MAX} arquivos de imagem locais (png, jpg, gif, webp) para anexar. A sessão os recebe como imagens de verdade, como quando o usuário as anexa; use isto em vez de escrever um caminho no texto`));

// Local images as the uploads a user's message carries, so the target gets them as attachments on either provider.
async function sentImages(paths: string[] = [], guardFile?: Brokers['guardFile'], signal?: AbortSignal): Promise<Upload[]> {
  return Promise.all(paths.map(async (path) => {
    // Read once: the bytes that pass the image check are the bytes sent.
    await guardFile?.(path, 'Read', signal);
    const bytes = await readImage(path, SENT_IMAGE_BYTES);
    if (typeof bytes === 'string') throw new Error(`${bytes} (${oneLine(path, 300)})`);
    // The type comes from the bytes: a file named .png can hold a webp, and Claude refuses a wrong media type.
    const mime = bytes[0] === 0x89 ? 'image/png' : bytes[0] === 0xff ? 'image/jpeg' : bytes[0] === 0x47 ? 'image/gif' : 'image/webp';
    const file: Upload = { name: basename(path), kind: 'image', mime, data: bytes.toString('base64') };
    const why = uploadProblem(file);
    if (why) throw new Error(why);
    return file;
  }));
}

// The commander's session tools: the same handlers as a normal tab's, described for a session whose job is to run the others.
// approve adds permission_answer, which only the commander's own agent gets; a voice call's server never builds it.
function commanderTools(sessions: SessionBroker, commander: NonNullable<SessionBroker['commander']>, approve: boolean, guardFile?: Brokers['guardFile']) {
  return [
    tool('commander_log',
      say('Read or maintain short decisions and pointers to sessions, never transcripts. Read returns newest entries first. append requires text; session_id optionally names the session holding the detail. close, reopen and remove require an entry id from read. Confirm any current session state with session_overview or session_read in the same turn.',
        'Lê ou mantém decisões curtas e indicações de sessões, nunca transcrições. read devolve as entradas das mais novas às mais antigas. append exige text; session_id nomeia, se quiser, a sessão que guarda o detalhe. close, reopen e remove exigem o id de uma entrada de read. Confirme qualquer estado atual de sessão com session_overview ou session_read no mesmo turno.'),
      {
        action: z.enum(['read', 'append', 'close', 'reopen', 'remove']),
        query: z.string().optional().describe(say('Read: case-insensitive substring in text or session name', 'read: trecho do texto ou do nome da sessão, sem diferenciar maiúsculas')),
        session_id: z.string().trim().min(1).max(200).optional(),
        open_only: z.boolean().optional(),
        limit: z.number().int().min(1).max(200).optional().describe(say('Read: maximum entries, default 30', 'read: máximo de entradas, padrão 30')),
        text: z.string().trim().min(1).max(600).optional().describe(say('Append: one short entry, at most 600 characters', 'append: uma entrada curta, no máximo 600 caracteres')),
        open: z.boolean().optional().describe(say('Append: pending decision or follow-up, default false', 'append: decisão ou continuação pendente, padrão false')),
        id: z.string().optional().describe(say('Entry id to close, reopen or remove', 'Id da entrada a fechar, reabrir ou remover')),
      },
      async (args) => commander.log(args).then(said, failed), LOAD),
    tool('session_overview',
      say('Summarize every other open and parked session by repository, preserving session counts and BUSY evidence before row detail. Rows show id, name, folder, provider, state, group role, worktree, background agents or processes, last activity and latest reply. Working sessions come first, then sessions needing the user, background work, idle and parked. Omitted rows have instructions: pass the exact repository or folder path as repo and page through its rows. Without repo, page selects repository summaries if those alone exceed the reply cap; follow every summary page before deciding where work goes. Call before answering about sessions; it reads live state, not memory.',
        'Resume todas as outras sessões abertas e estacionadas por repositório, mantendo a contagem de sessões e os sinais de OCUPADO antes do detalhe das linhas. As linhas mostram id, nome, pasta, provedor, estado, papel no grupo, worktree, agentes ou processos em segundo plano, última atividade e última resposta. Vêm primeiro as sessões trabalhando, depois as que precisam do usuário, as com trabalho em segundo plano, as ociosas e as estacionadas. Linhas omitidas trazem instruções: passe o caminho exato do repositório ou da pasta em repo e avance pelas páginas de linhas. Sem repo, page escolhe resumos de repositórios se só eles já passarem do limite da resposta; siga todas as páginas de resumo antes de decidir para onde vai o trabalho. Chame antes de responder sobre sessões; ela lê o estado ao vivo, não a memória.'),
      {
        repo: z.string().min(1).optional().describe(say('Exact repository or non-git folder path from the overview; expands its session rows', 'Caminho exato do repositório ou da pasta sem git, como no resumo; expande as linhas de sessão dele')),
        page: z.number().int().min(1).optional().describe(say('Page number, default 1; with repo pages its rows, otherwise repository summaries', 'Número da página, padrão 1; com repo, pagina as linhas dele; senão, os resumos de repositórios')),
      },
      async ({ repo, page }) => commander.overview(repo, page).then(said, failed), LOAD),
    tool('session_read',
      say('Read one session by id. Without before it returns a digest: state, the pending ask with the tool and command it wants, the last user message, the last reply, the most recent steps and its subagents with status and task. With before (a cursor a previous reply gave) it returns one bounded page of older transcript events, oldest first, and says whether more exist. A parked Claude session reads a saved transcript snapshot on demand without waking it or starting a CLI or turn; live asks and subagent status are unavailable. Its first read indexes the snapshot; later pages use bounded disk reads. A parked Codex session reads its saved rollout the same way when one exists; without one it returns saved tab information only. Every reply is capped in size.',
        'Lê uma sessão pelo id. Sem before, devolve um resumo: estado, o pedido pendente com a ferramenta e o comando que ele quer, a última mensagem do usuário, a última resposta, os passos mais recentes e os subagentes dela com status e tarefa. Com before (um cursor que uma resposta anterior deu), devolve uma página limitada de eventos mais antigos da transcrição, do mais antigo ao mais novo, e diz se há mais. Uma sessão Claude estacionada lê, sob demanda, um retrato salvo da transcrição, sem acordá-la nem iniciar uma CLI ou um turno; pedidos ao vivo e status de subagentes ficam indisponíveis. A primeira leitura indexa o retrato; as páginas seguintes usam leituras limitadas do disco. Uma sessão Codex estacionada lê o rollout salvo do mesmo jeito, quando existe um; sem ele, devolve só as informações salvas da aba. Toda resposta tem limite de tamanho.'),
      {
        session_id: z.string().trim().min(1).max(200).describe(say('An id from session_overview', 'Um id de session_overview')),
        // Signed: events before a resume point have sequences at and below zero.
        before: z.number().int().optional().describe(say('Cursor from a previous session_read reply: returns the page of transcript events older than it', 'Cursor de uma resposta anterior de session_read: devolve a página de eventos da transcrição mais antigos que ele')),
      },
      async (args) => commander.read(args.session_id, args.before).then(said, failed), LOAD),
    tool('open_session',
      say('Open a new tarcsweb session (a tab with its own agent) in a folder and start it on a task. Use it when work needs a session that no open one covers. You may open one session directly when the user\'s request needs it; before opening two or more, show the user the plan (folder, task and model for each) and wait for their ok. Write a focused handoff: the goal, relevant status, decisions, constraints, files and next steps, without raw messages or secrets. The handoff and instruction start its first turn immediately. Images the session must see go in images, which attaches them to that first message. Set parent to a session id when the user wants work organised inside that session; the new tab is its sub-session and sharing a repository requires a worktree. Without parent, it is independent and the app asks about a worktree when its repository already has a session. Returns the tab id for session_message and session_read.',
        'Abre uma nova sessão do tarcsweb (uma aba com o próprio agente) em uma pasta e a inicia em uma tarefa. Use quando o trabalho precisa de uma sessão que nenhuma aberta cobre. Você pode abrir uma sessão direto quando o pedido do usuário precisa dela; antes de abrir duas ou mais, mostre ao usuário o plano (pasta, tarefa e modelo de cada uma) e espere o ok dele. Escreva um handoff focado: o objetivo, o status relevante, decisões, restrições, arquivos e próximos passos, sem mensagens cruas nem segredos. O handoff e a instrução iniciam o primeiro turno dela na hora. Imagens que a sessão precisa ver vão em images, que as anexa a essa primeira mensagem. Defina parent com o id de uma sessão quando o usuário quiser o trabalho organizado dentro dela; a aba nova é subsessão dela, e compartilhar um repositório exige um worktree. Sem parent, ela é independente, e o app pergunta sobre um worktree quando o repositório já tem uma sessão. Devolve o id da aba para session_message e session_read.'),
      {
        folder: z.string().trim().min(1).max(4096).describe(say('The project folder the session works in', 'A pasta do projeto em que a sessão trabalha')),
        instruction: z.string().trim().min(1).max(16000).describe(say('The task for the new session', 'A tarefa da nova sessão')),
        handoff: z.string().trim().min(1).max(100000).describe(say('Focused handoff you write for it, never raw messages', 'Handoff focado que você escreve para ela, nunca mensagens cruas')),
        parent: z.string().trim().min(1).max(200).optional().describe(say('Parent session id from session_overview when the user wants work organised inside that session; omit for an independent session. Its settings are the defaults.',
          'Id da sessão mãe, de session_overview, quando o usuário quiser o trabalho organizado dentro dela; omita para uma sessão independente. As configurações dela são o padrão.')),
        model: z.string().trim().min(1).max(64).optional().describe(say(`Model for the new tab; omit to use the parent's model, or yours without parent. Claude: ${MODEL_IDS.join(', ')}. Codex: "codex" for its default model, or a Codex model id.`,
          `Modelo da aba nova; omita para usar o modelo da mãe ou, sem parent, o seu. Claude: ${MODEL_IDS.join(', ')}. Codex: "codex" para o modelo padrão dele, ou um id de modelo Codex.`)),
        effort: z.enum(CODEX_EFFORTS as [Effort, ...Effort[]]).optional().describe(say('Reasoning effort; omit to keep the parent default, or yours without parent, when it fits.', 'Esforço de raciocínio; omita para manter o padrão da mãe ou, sem parent, o seu, quando servir.')),
        images: sentImagesArg(),
      },
      async ({ images, ...args }, extra) => sentImages(images, guardFile, callOf(extra).signal).then((files) => sessions.open({ ...args, files }, callOf(extra).signal)).then(said, failed), LOAD),
    tool('session_message',
      say('Submit a message to another session by id, open or parked. Use it to hand work to the session that owns a repository, to redirect it, or to ask it for a status that session_read does not show. The session sees it as coming from the commander. The receipt confirms acceptance, not delivery: a busy Claude session queues it, Codex may steer its running turn or start a new one, and preparation, handoff or compaction may hold it. A parked session loads to start a turn. Later delivery failures appear in the target tab. To pass on images (the user\'s attachments, a screenshot on disk), give their paths in images. When the target is a sub-session, the app also notes the message in its group\'s shared summary. This addresses sessions, not their subagents: to redirect a subagent, message the session that owns it.',
        'Envia uma mensagem a outra sessão pelo id, aberta ou estacionada. Use para passar trabalho à sessão dona de um repositório, para redirecioná-la ou para pedir um status que session_read não mostra. A sessão a vê como vinda do comandante. O recibo confirma o aceite, não a entrega: uma sessão Claude ocupada a põe na fila, o Codex pode encaixá-la no turno em execução ou começar um novo, e preparação, handoff ou compactação podem segurá-la. Uma sessão estacionada carrega para começar um turno. Falhas de entrega posteriores aparecem na aba de destino. Para passar imagens adiante (anexos do usuário, uma captura de tela em disco), dê os caminhos em images. Quando o destino é uma subsessão, o app também anota a mensagem no resumo compartilhado do grupo. Isto fala com sessões, não com os subagentes delas: para redirecionar um subagente, mande mensagem à sessão dona dele.'),
      { ...sessionMessageDef().shape, images: sentImagesArg() },
      async (args, extra) => sentImages(args.images, guardFile, callOf(extra).signal).then((files) => sessions.message(args.session_id, args.message, undefined, files)).then(said, failed), LOAD),
    tool('manage_session',
      say('Close, archive, unarchive or delete sessions and sub-sessions. list shows open tabs (state, group role, worktree) and recent saved sessions (archived flag) with their ids; use it for sessions that are not open. close closes an open tab; its conversation stays saved. archive closes it if open and hides it from the session list; unarchive shows it again. delete removes the conversation for good: the app asks the user in a card and deletes only if they confirm. A busy session is refused, and you cannot close, archive or delete yourself.',
        'Fecha, arquiva, desarquiva ou exclui sessões e subsessões. list mostra as abas abertas (estado, papel no grupo, worktree) e as sessões salvas recentes (marca de arquivada) com os ids delas; use-a para sessões que não estão abertas. close fecha uma aba aberta; a conversa continua salva. archive a fecha, se estiver aberta, e a esconde da lista de sessões; unarchive a mostra de novo. delete remove a conversa de vez: o app pergunta ao usuário em um card e só exclui se ele confirmar. Uma sessão ocupada é recusada, e você não pode fechar, arquivar ou excluir a si mesmo.'),
      manageShape(),
      async (args, extra) => sessions.manage(args, callOf(extra).signal).then(said, failed), LOAD),
    ...(approve ? [tool('permission_answer',
      say('Answer a permission ask waiting in another session, for the user, while auto-approve is on. Use it only in the turn an auto-approve message from the app starts, for the asks it lists. allow or deny settles the ask in that session as the user\'s buttons do, once, never as "always allow"; leave hands it back to the user with your reason on its pin. Refused when auto-approve is off, when the ask was not handed to you in this turn, when it is no longer waiting, when the app\'s checker holds it, and from a subagent.',
        'Responde, pelo usuário, a um pedido de permissão esperando em outra sessão, enquanto a aprovação automática está ligada. Use só no turno que uma mensagem de aprovação automática do app inicia, para os pedidos que ela lista. allow ou deny resolve o pedido naquela sessão como os botões do usuário fazem, uma vez, nunca como "sempre permitir"; leave o devolve ao usuário com o seu motivo no pin dele. É recusada quando a aprovação automática está desligada, quando o pedido não foi entregue a você neste turno, quando ele não está mais esperando, quando o verificador do app o segura e quando vem de um subagente.'),
      {
        session_id: z.string().trim().min(1).max(200).describe(say('The session_id the auto-approve message gave', 'O session_id que a mensagem de aprovação automática deu')),
        ask_id: z.string().trim().min(1).max(400).describe(say('The ask_id the auto-approve message gave', 'O ask_id que a mensagem de aprovação automática deu')),
        decision: z.enum(['allow', 'deny', 'leave']),
        reason: z.string().trim().min(1).max(300).describe(say('One short sentence the user reads on the record line or the pin', 'Uma frase curta que o usuário lê na linha de registro ou no pin')),
      },
      async (args, extra) => commander.answer(args.session_id, args.ask_id, args.decision, args.reason, callOf(extra).id).then(said, failed), LOAD)] : []),
  ];
}

function claudeTools(claude: ClaudeBroker) {
  const run = (f: () => Promise<string>) => f().then(said, failed);
  const [start, message] = [claudeAgentDef(), claudeMessageDef()];
  return [
    tool('claude_agent', start.description, start.shape, async (args, extra) => run(() => claude.start(args, callOf(extra).id)), LOAD),
    tool(
      'claude_message', message.description, message.shape,
      async (args) => run(() => claude.message(args.agent_id, args.message)),
      LOAD,
    ),
    tool(
      'claude_stop',
      say('Stop a Claude agent started with claude_agent.', 'Para um agente Claude iniciado com claude_agent.'),
      { agent_id: agentId('claude_agent') },
      async (args) => run(() => claude.stop(args.agent_id)),
      LOAD,
    ),
  ];
}

function codexAgentTools(codex: CodexBroker) {
  const [start, message] = [codexAgentDef(), codexMessageDef()];
  return [
    tool(
      'codex_agent', start.description, start.shape,
      async (args, extra) => {
        try {
          return said(await codex.start(args, callOf(extra).id));
        } catch (e) {
          return failed(e);
        }
      },
      LOAD,
    ),
    tool(
      'codex_message', message.description, message.shape,
      async (args) => {
        try {
          return said(await codex.message(args.agent_id, args.message));
        } catch (e) {
          return failed(e);
        }
      },
      LOAD,
    ),
    tool(
      'codex_stop',
      say('Stop a Codex agent started with codex_agent and close its thread.', 'Para um agente Codex iniciado com codex_agent e fecha a thread dele.'),
      { agent_id: agentId('codex_agent') },
      async (args) => {
        try {
          return said(await codex.stop(args.agent_id));
        } catch (e) {
          return failed(e);
        }
      },
      LOAD,
    ),
  ];
}

function opencodeAgentTools(opencode: OpenCodeBroker) {
  const [start, message] = [opencodeAgentDef(), opencodeMessageDef()];
  return [
    tool('opencode_agent', start.description, start.shape,
      async (args, extra) => opencode.start(args, callOf(extra).id).then(said, failed), LOAD),
    tool('opencode_message', message.description, message.shape,
      async (args) => opencode.message(args.agent_id, args.message).then(said, failed), LOAD),
    tool('opencode_stop', say('Stop an OpenCode agent started with opencode_agent.', 'Para um agente OpenCode iniciado com opencode_agent.'),
      { agent_id: agentId('opencode_agent') },
      async (args) => opencode.stop(args.agent_id).then(said, failed), LOAD),
  ];
}

const practiceOffer = () => say('Offer a practice block under your reply: the learner sees two chips, "Practice this · N questions" and "Check what I know". Use it after a tutor explanation of something the learner will need to hold. Offer, never start: if they ignore the chips the chat goes on. Returns at once; end your turn after it. '
  + 'A click opens practice mode right away and sends you "Practice <title> · N questions" or "Check what I know: <title>"; answer that with learning_profile (when the topic may be saved) and then practice_open.',
'Oferece um bloco de prática embaixo da sua resposta: o aluno vê dois botões, "Praticar · N perguntas" e "Ver o que eu sei". Use depois de uma explicação do tutor sobre algo que o aluno vai precisar guardar. Ofereça, nunca comece: se ele ignorar os botões, o chat segue. Devolve na hora; termine o turno depois. '
  + 'Um clique abre o modo prática na hora e manda a você "Praticar <título> · N perguntas" ou "Ver o que eu sei: <título>"; responda com learning_profile (quando o tópico puder estar salvo) e depois practice_open.');
const practiceOpen = () => say('Start a practice block (a short quiz the app runs in a focus mode) once the learner asked for it, usually by clicking a practice_offer chip. Call learning_profile first when the topic may already be saved, and reuse its topic and concept ids so the profile does not fragment. '
  + 'One concept per block; a confusable concept may follow the main one. 3-6 questions. Returns the blockId at once; the learner sees one empty dash per planned question. Then call practice_item once per question, question 1 first (it shows as soon as it lands), and then practice_wait. Fails while another block is open.',
'Começa um bloco de prática (um quiz curto que o app roda em um modo de foco) depois que o aluno pediu, normalmente clicando em um botão de practice_offer. Chame learning_profile antes quando o tópico já puder estar salvo, e reutilize os ids de tópico e de conceito dele, para o perfil não se fragmentar. '
  + 'Um conceito por bloco; um conceito fácil de confundir pode vir depois do principal. 3 a 6 perguntas. Devolve o blockId na hora; o aluno vê um traço vazio por pergunta planejada. Depois chame practice_item uma vez por pergunta, a pergunta 1 primeiro (ela aparece assim que chega), e então practice_wait. Falha enquanto outro bloco está aberto.');
const practiceItem = () => say('Add one question to an open practice block. The app shows it, grades the click by your key, reveals hints and re-queues misses on its own; you only write content, and the learner never sees the key before a right answer.\n'
  + 'Write each item so that:\n'
  + '- it tests one objective, at level recognize (pick the true statement) or predict (what happens next);\n'
  + '- exactly one option is defensibly right (key, 0-based). Every wrong option comes from a real misconception, named in its misconception field, and is plausible to someone who holds it. Check each distractor before you send: would a learner with that misconception pick it? No length or wording clues: the key may not be over 50% longer than every other option;\n'
  + '- hints form a ladder, one revealed per miss: 1 points where to look in the figure ("Look at <part>."), 2 names the rule and asks what it predicts here, 3 shows one step on a different example and leaves the decisive step to the learner. No hint names the right option, rules out every alternative, or completes the solution;\n'
  + '- rule is the one line shown after a right answer ("<Rule>, so <outcome>."); explain is the fuller explanation the closing screen shows if the item stays unsolved;\n'
  + '- all text is in the block\'s language: short sentences, plain words, terms defined on first use, no praise or blame.\n'
  + 'Figure contract: figure.html is one page drawn like a render_ui picture (canvas width px by rows x 19 px, the same base style and theme variables --bg --ink --muted --faint --line --tint --accent --bad, never a hardcoded color; labels of 1-3 words, sentences stay outside the figure). It must define window.frame = (t) => { ... } that draws the situation at progress t (0 = before the outcome, 1 = after), may set window.STEPS = [0, ..., 1] for the state boundaries, and must mark the part hint 1 points at with data-cue="<cue>". '
  + 'At t = 0 it shows only the situation before the outcome, never the answer. The app calls frame(0) on load, outlines the cue on a miss (nothing moves), and drives t from 0 to 1 after a right answer, pausing at each STEPS boundary; animate only order, propagation or timing, otherwise let frame switch between the before and after states. form names the figure style; alt is its text equivalent.\n'
  + 'After practice_wait reports a miss with needs=variant, write a variant: a new id, variantOf set to the missed item\'s id, the same concept, a different example (another figure form if it helps), written one hint step further along. After a ladder event, also set teach: the principle shown on a different example before the fresh question. A rejected item comes back with the reason; fix it and call again.',
'Acrescenta uma pergunta a um bloco de prática aberto. O app a mostra, corrige o clique pela sua key, revela as dicas e recoloca os erros na fila sozinho; você só escreve conteúdo, e o aluno nunca vê a key antes de uma resposta certa.\n'
  + 'Escreva cada item de modo que:\n'
  + '- ele teste um objetivo, no nível recognize (escolher a afirmação verdadeira) ou predict (o que acontece a seguir);\n'
  + '- exatamente uma opção seja defensavelmente certa (key, a partir de 0). Toda opção errada vem de um equívoco real, nomeado no campo misconception dela, e é plausível para quem o tem. Confira cada distrator antes de enviar: um aluno com esse equívoco o escolheria? Sem pistas de tamanho ou de redação: a key não pode ser mais de 50% maior que todas as outras opções;\n'
  + '- as dicas formem uma escada, uma revelada por erro: a 1 aponta onde olhar na figura ("Olhe para <parte>."), a 2 nomeia a regra e pergunta o que ela prevê aqui, a 3 mostra um passo em um exemplo diferente e deixa o passo decisivo para o aluno. Nenhuma dica nomeia a opção certa, descarta todas as alternativas ou completa a solução;\n'
  + '- rule seja a única linha mostrada depois de uma resposta certa ("<Regra>, então <desfecho>."); explain seja a explicação mais completa que a tela de encerramento mostra se o item ficar sem solução;\n'
  + '- todo texto esteja no idioma do bloco: frases curtas, palavras simples, termos definidos no primeiro uso, sem elogio nem culpa.\n'
  + 'Contrato da figura: figure.html é uma página desenhada como uma imagem de render_ui (tela de width px por rows x 19 px, o mesmo estilo base e as mesmas variáveis de tema --bg --ink --muted --faint --line --tint --accent --bad, nunca uma cor fixa; rótulos de 1 a 3 palavras, frases ficam fora da figura). Ela precisa definir window.frame = (t) => { ... }, que desenha a situação no progresso t (0 = antes do desfecho, 1 = depois), pode definir window.STEPS = [0, ..., 1] para os limites entre estados, e precisa marcar com data-cue="<cue>" a parte que a dica 1 aponta. '
  + 'Em t = 0, ela mostra só a situação antes do desfecho, nunca a resposta. O app chama frame(0) ao carregar, contorna o cue em um erro (nada se move) e leva t de 0 a 1 depois de uma resposta certa, parando em cada limite de STEPS; anime só ordem, propagação ou tempo; fora disso, deixe frame alternar entre os estados de antes e depois. form nomeia o estilo da figura; alt é o equivalente dela em texto.\n'
  + 'Depois que practice_wait relatar um miss com needs=variant, escreva uma variante: um id novo, variantOf definido com o id do item errado, o mesmo conceito, um exemplo diferente (outra forma de figura, se ajudar), escrita um degrau de dica adiante. Depois de um evento ladder, defina também teach: o princípio mostrado em um exemplo diferente, antes da pergunta nova. Um item rejeitado volta com o motivo; corrija e chame de novo.');
const practiceWait = () => say('Wait for the practice events that need you; returns every queued one at once (at once when some are already queued). One event per line:\n'
  + '- miss item=<id> chose=<0-based option> "<label>" hint=<hints shown> needs=variant: write one practice_item with variantOf=<id>.\n'
  + '- reason item=<id> "<text>": the learner\'s answer to "Why did you pick that?". The chosen option\'s misconception is only a candidate until a reason or a fresh item confirms it.\n'
  + '- ladder item=<id> needs=teach: the hints are spent; write one practice_item with variantOf=<id> and teach.\n'
  + '- report item=<id>: the learner reported the question; it is never asked again.\n'
  + '- ended answered=<n> of <m>: the block is over and its closing data follows. Call practice_close, then end your turn.\n'
  + 'Call it again after each batch of items you write, until ended arrives.',
'Espera os eventos da prática que precisam de você; devolve todos os que estiverem na fila de uma vez (na hora, quando já houver algum). Um evento por linha:\n'
  + '- miss item=<id> chose=<opção a partir de 0> "<rótulo>" hint=<dicas mostradas> needs=variant: escreva um practice_item com variantOf=<id>.\n'
  + '- reason item=<id> "<texto>": a resposta do aluno a "Por que você escolheu essa?". O equívoco da opção escolhida é só um candidato até que um reason ou um item novo o confirme.\n'
  + '- ladder item=<id> needs=teach: as dicas acabaram; escreva um practice_item com variantOf=<id> e teach.\n'
  + '- report item=<id>: o aluno denunciou a pergunta; ela nunca é feita de novo.\n'
  + '- ended answered=<n> of <m>: o bloco acabou e os dados de encerramento vêm a seguir. Chame practice_close e depois termine o turno.\n'
  + 'Chame de novo depois de cada lote de itens que você escrever, até chegar ended.');
const practiceClose = () => say('Write the one-sentence summary on the practice closing screen, after practice_wait returned ended: in the learner\'s language, what looks solid and what to come back to. No score, no praise or blame words. Then end your turn; the learner picks Save progress or Not now.',
'Escreve o resumo de uma frase na tela de encerramento da prática, depois que practice_wait devolveu ended: no idioma do aluno, o que parece sólido e a que voltar. Sem nota, sem palavras de elogio ou culpa. Depois termine o turno; o aluno escolhe Salvar progresso ou Agora não.');
const learningProfile = () => say('Read the learner\'s saved practice profile. Without topic: the saved topics and their ids. With a topic id: each concept\'s id, title, status (unassessed, practicing, demonstrated, retained, skipped), last unaided check, next review date (due when today or earlier) and candidate misconceptions, plus the questions still unsolved. '
  + 'Call it before practice_open whenever the topic may be saved, and reuse its ids. In a later chat on a saved topic, use it to say what looks solid, what needs a check and where the evidence is thin; offer practice with practice_offer, never start it.',
'Lê o perfil de prática salvo do aluno. Sem topic: os tópicos salvos e os ids deles. Com um id de tópico: o id, o título e o status de cada conceito (unassessed, practicing, demonstrated, retained, skipped), a última verificação sem ajuda, a próxima data de revisão (vencida quando é hoje ou antes) e os equívocos candidatos, mais as perguntas ainda sem solução. '
  + 'Chame antes de practice_open sempre que o tópico puder estar salvo, e reutilize os ids dele. Em um chat futuro sobre um tópico salvo, use para dizer o que parece sólido, o que precisa de verificação e onde há pouca evidência; ofereça prática com practice_offer, nunca a comece.');

function practiceTools(practice: PracticeBroker) {
  const run = (f: () => string | Promise<string>) => Promise.resolve().then(f).then(said, failed);
  const topicId = z.string().regex(PRACTICE_TOPIC_ID, say('a lowercase slug: a-z, 0-9, - and _', 'um slug em minúsculas: a-z, 0-9, - e _'))
    .describe(say('Topic id, a lowercase slug such as "event-loop"; reuse the one learning_profile lists', 'Id do tópico, um slug em minúsculas como "event-loop"; reutilize o que learning_profile lista'));
  const planned = () => z.number().int().min(3).max(6).describe(say('Planned questions, 3-6', 'Perguntas planejadas, 3 a 6'));
  return [
    tool('practice_offer', practiceOffer(), {
      topic: topicId,
      concept: PRACTICE_ID.describe(say('The main concept\'s id', 'O id do conceito principal')),
      title: z.string().trim().min(1).max(120).describe(say('What the block practices, short, in the learner\'s language', 'O que o bloco pratica, curto, no idioma do aluno')),
      questions: planned(),
    }, async (args) => said(say(`Shown to the user as two chips under your reply: "Practice this · ${args.questions} questions" and "Check what I know". End your turn now; a click sends you a message.`,
      `Mostrado ao usuário como dois botões embaixo da sua resposta: "Praticar · ${args.questions} perguntas" e "Ver o que eu sei". Termine o turno agora; um clique manda uma mensagem a você.`)), LOAD),
    tool('practice_open', practiceOpen(), {
      topic: z.object({ id: topicId, title: z.string().trim().min(1).max(120) }),
      concepts: z.array(z.object({ id: PRACTICE_ID, title: z.string().trim().min(1).max(120) })).min(1).max(3).describe(say('Main concept first; a confusable one may follow', 'O conceito principal primeiro; um fácil de confundir pode vir depois')),
      mode: z.enum(['practice', 'check']).describe(say('practice: the Practice chip; check: "Check what I know", unaided questions that place the learner', 'practice: o botão Praticar; check: "Ver o que eu sei", perguntas sem ajuda que situam o aluno')),
      lang: z.string().trim().min(2).max(35).describe(say('BCP 47 tag of the language you write the items in, e.g. "pt-BR"', 'Tag BCP 47 do idioma em que você escreve os itens, ex.: "pt-BR"')),
      planned: planned(),
    }, async (args, extra) => run(() => practice.open(args, callOf(extra).id)), LOAD),
    tool('practice_item', practiceItem(), {
      blockId: z.string().min(1).max(200),
      id: PRACTICE_ID.describe(say('Unique in the block, e.g. "q1", "q2v"', 'Único no bloco, ex.: "q1", "q2v"')),
      concept: PRACTICE_ID.describe(say('One of the block\'s concept ids', 'Um dos ids de conceito do bloco')),
      level: z.enum(['recognize', 'predict']),
      question: z.string().trim().min(1).max(600),
      options: z.array(z.object({
        label: z.string().trim().min(1).max(300),
        misconception: z.string().trim().max(500).optional().describe(say('Required on every wrong option: the belief that leads to picking it', 'Obrigatório em toda opção errada: a crença que leva a escolhê-la')),
      })).min(2).max(4).describe(say('2-4 options', '2 a 4 opções')),
      key: z.number().int().min(0).describe(say('0-based index of the right option', 'Índice da opção certa, a partir de 0')),
      hints: z.array(z.string().trim().min(1).max(600)).length(3).describe(say('Exactly 3: point where to look; name the rule and ask; one step on a different example', 'Exatamente 3: apontar onde olhar; nomear a regra e perguntar; um passo em um exemplo diferente')),
      cue: z.string().trim().min(1).max(80).describe(say('The data-cue value of the figure part hint 1 points at', 'O valor de data-cue da parte da figura que a dica 1 aponta')),
      rule: z.string().trim().min(1).max(400).describe(say('"<Rule>, so <outcome>." shown after a right answer', '"<Regra>, então <desfecho>." mostrada depois de uma resposta certa')),
      explain: z.string().trim().min(1).max(1500).describe(say('Shown on the closing screen if the item stays unsolved', 'Mostrada na tela de encerramento se o item ficar sem solução')),
      figure: z.object({
        html: z.string().min(1).max(200_000).describe(say('The page; defines window.frame(t) and marks data-cue', 'A página; define window.frame(t) e marca data-cue')),
        width: z.number().describe(say('Canvas width in px, 320-1800', 'Largura da tela em px, 320 a 1800')),
        rows: z.number().describe(say(`Height in rows of 19 px, 4-${VISUAL_ROWS_MAX}`, `Altura em linhas de 19 px, 4 a ${VISUAL_ROWS_MAX}`)),
        form: z.enum(['cards', 'plan', 'object', 'plates']),
        alt: z.string().trim().min(1).max(1000).describe(say('Text equivalent of the figure', 'Equivalente da figura em texto')),
      }),
      variantOf: PRACTICE_ID.optional().describe(say('Id of the missed item this one replaces in the queue', 'Id do item errado que este substitui na fila')),
      teach: z.string().trim().min(1).max(1500).optional().describe(say('After a ladder event: the principle on a different example, shown before the question', 'Depois de um evento ladder: o princípio em um exemplo diferente, mostrado antes da pergunta')),
    }, async (args) => run(() => practice.item(args)), LOAD),
    tool('practice_wait', practiceWait(), { blockId: z.string().min(1).max(200) },
      async (args, extra) => run(() => practice.wait(args.blockId, callOf(extra).signal)), LOAD),
    tool('practice_close', practiceClose(), { blockId: z.string().min(1).max(200), summary: z.string().trim().min(1).max(400) },
      async (args) => run(() => practice.close(args.blockId, args.summary)), LOAD),
    tool('learning_profile', learningProfile(), { topic: topicId.optional() }, async (args) => run(() => practice.profile(args.topic)), LOAD),
  ];
}

// A voice call's backing agent: the subagent and session tools, and the call's own; nothing that draws in the tab.
// The brokers given here only reach agents this call started.
export function callServer({ codex, claude, sessions, guardFile }: { guardFile?: Brokers['guardFile']; codex: CodexBroker; claude?: ClaudeBroker; sessions?: SessionBroker }, own: SdkMcpToolDefinition<any>[]) {
  const [openSession, sessionMessage] = [openSessionDef(), sessionMessageDef()];
  return createSdkMcpServer({
    name: 'app', version: '1.0.0', alwaysLoad: true, tools: [
      ...codexAgentTools(codex),
      ...(claude ? claudeTools(claude) : []),
      ...(!sessions ? [] : sessions.commander ? commanderTools(sessions, sessions.commander, false, guardFile) : [
        tool('open_session', openSession.description, openSession.shape, async (args, extra) => sessions.open(args, callOf(extra).signal).then(said, failed), LOAD),
        tool('session_message', sessionMessage.description, sessionMessage.shape, async (args) => sessions.message(args.session_id, args.message).then(said, failed), LOAD),
      ]),
      ...own,
    ],
  });
}

// The app's MCP server ("app"): in-process for Claude, over HTTP for Codex, which leaves out tools it has natively (omit).
// The web UI renders the visuals' inputs, so their handlers only acknowledge.
export function appServer({ guardFile, round, upload, prototype, checklist, open, codex, claude, opencode, sessions, browserChoice, commands, protoChecks = new Map(), visualMode, code, link, practice = NO_PRACTICE }: Brokers, omit: string[] = []) {
  const [openSession, sessionMessage] = [openSessionDef(), sessionMessageDef()];
  const cardTitle = () => z.string().optional().describe(say('Short title of the card', 'Título curto do card'));
  const canvasWidth = () => z.number().optional().describe(say('Canvas width in px, 320-1800 (default 960)', 'Largura da tela em px, 320 a 1800 (padrão 960)'));
  return createSdkMcpServer({
    name: 'app',
    version: '1.0.0',
    alwaysLoad: true,
    tools: ([
      ...(link ? linkTools(link) : []),
      ...(sessions?.search ? [tool('session_search', 'Search conversations in this session’s Claude account.', { query: z.string().trim().min(1).max(500) }, ({ query }) => sessions.search!(query).then(said, failed), LOAD)] : []),
      ...(sessions?.read && !sessions.commander ? [tool('session_read', 'Read an open or parked conversation in this session’s Claude account.', { session_id: z.string().min(1).max(200) }, ({ session_id }) => sessions.read!(session_id).then(said, failed), LOAD)] : []),
      ...(sessions?.commander ? commanderTools(sessions, sessions.commander, true, guardFile) : sessions ? [
        tool('open_session', openSession.description, openSession.shape, async (args, extra) => sessions.open(args, callOf(extra).signal).then(said, failed), LOAD),
        tool('group_summary',
          say('Read the shared group summary (never other transcripts), or append a short decision. Main sessions write the high-level summary; children append decisions. On completing the assigned task, append a short report with report=true: it reaches the main session only while that tab is open. The user reads the summary too: write Markdown with one sentence for the outcome, then short bullets (files and why, what was verified, what is left), never one dense paragraph.',
            'Lê o resumo compartilhado do grupo (nunca outras transcrições) ou acrescenta uma decisão curta. Sessões principais escrevem o resumo geral; as filhas acrescentam decisões. Ao concluir a tarefa recebida, acrescente um relatório curto com report=true: ele só chega à sessão principal enquanto aquela aba está aberta. O usuário também lê o resumo: escreva em Markdown, com uma frase para o resultado e depois marcadores curtos (arquivos e por quê, o que foi verificado, o que falta), nunca um parágrafo denso.'),
          { text: z.string().trim().min(1).max(16000).optional(), report: z.boolean().optional() },
          async (args) => sessions.summary(args.text, args.report).then(said, failed), LOAD),
        tool('session_message', sessionMessage.description, sessionMessage.shape, async (args) => sessions.message(args.session_id, args.message).then(said, failed), LOAD),
        tool('manage_session',
          say("Close, archive, unarchive or delete tarcsweb sessions and sub-sessions, as the user does from the dock and the session list. Use ONLY when the user asks for that action on sessions they named; never tidy up on your own. list shows open tabs (state, group role, worktree) and recent saved sessions (archived flag) with their ids. close closes an open tab; its conversation stays saved. archive closes it if open and hides it from the session list; unarchive shows it again. delete removes the conversation for good: the app asks the user in a card and deletes only if they confirm. You cannot close, archive or delete your own session, or a busy one.",
            'Fecha, arquiva, desarquiva ou exclui sessões e subsessões do tarcsweb, como o usuário faz pela dock e pela lista de sessões. Use SÓ quando o usuário pedir essa ação em sessões que ele citou; nunca arrume por conta própria. list mostra as abas abertas (estado, papel no grupo, worktree) e as sessões salvas recentes (marca de arquivada) com os ids delas. close fecha uma aba aberta; a conversa continua salva. archive a fecha, se estiver aberta, e a esconde da lista de sessões; unarchive a mostra de novo. delete remove a conversa de vez: o app pergunta ao usuário em um card e só exclui se ele confirmar. Você não pode fechar, arquivar ou excluir a sua própria sessão, nem uma ocupada.'),
          manageShape(),
          async (args, extra) => sessions.manage(args, callOf(extra).signal).then(said, failed), LOAD),
      ] : []),
      tool(
        'show_chart',
        say('Show a chart in the conversation. Use for comparing numbers: bar (categories), line or area (a trend over labels), stat (a few headline numbers). labels name each point; each series has one value per label.',
          'Mostra um gráfico na conversa. Use para comparar números: bar (categorias), line ou area (uma tendência ao longo dos rótulos), stat (alguns números principais). labels nomeia cada ponto; cada série tem um valor por rótulo.'),
        {
          type: z.enum(['bar', 'line', 'area', 'stat']),
          title: z.string().describe(say('Short title shown above the chart', 'Título curto mostrado acima do gráfico')),
          unit: z.string().optional().describe(say('Unit of the values, e.g. "s", "%", "ms"', 'Unidade dos valores, ex.: "s", "%", "ms"')),
          labels: z.array(z.string()).describe(say('One label per point or bar', 'Um rótulo por ponto ou barra')),
          series: z.array(z.object({ name: z.string().optional(), values: z.array(z.number()) })).min(1).describe(say(`1-${CHART_MAX.series} series; more are cut`, `1 a ${CHART_MAX.series} séries; as demais são cortadas`)),
        },
        shown('chart', 'um gráfico', chartCuts),
        LOAD,
      ),
      tool(
        'show_table',
        say('Show a table in the conversation. Use for facts that fit rows and columns. Cells are plain text; cells reading passed, failed or skipped get a status pill.',
          'Mostra uma tabela na conversa. Use para fatos que cabem em linhas e colunas. As células são texto simples; células com passed, failed ou skipped ganham uma etiqueta de status.'),
        {
          title: z.string().describe(say('Short title shown above the table', 'Título curto mostrado acima da tabela')),
          note: z.string().optional().describe(say('Short note on the right of the title, e.g. "46 tests · 3.2s"', 'Nota curta à direita do título, ex.: "46 testes · 3,2s"')),
          columns: z.array(z.string()),
          rows: z.array(z.array(z.union([z.string(), z.number(), z.boolean(), z.null()]))),
          align: z.array(z.enum(['left', 'right', 'center'])).optional().describe(say('Per column; numbers align right by default', 'Por coluna; números ficam à direita por padrão')),
        },
        shown('table', 'uma tabela', tableCuts),
        LOAD,
      ),
      tool(
        'show_plan',
        say('Show a step list with progress. Use for a plan of several steps; call it again with updated statuses as work moves on.',
          'Mostra uma lista de passos com progresso. Use para um plano de vários passos; chame de novo com os status atualizados conforme o trabalho anda.'),
        {
          title: z.string().optional(),
          steps: z.array(z.object({ text: z.string(), status: z.enum(['todo', 'doing', 'done']) })).min(1),
        },
        shown('plan', 'um plano', planCuts),
        LOAD,
      ),
      tool(
        'ask_round',
        say('Ask the user 1-5 questions in one card and wait until they submit it. Use it only when you are blocked on a choice that is the user\'s, after the prose that explains it; never to ask permission for a fix you just recommended, and never right after the user explained something or asked whether you understood; the user never sees your thinking, so the explanation and any answer they asked for go in that prose, not in setup. Each answer is an option, a note, both, or unanswered; ask unanswered ones again in a later turn if they still matter, never decide them yourself. A text, number or path question takes one typed value and no options: an open answer, a name, a URL, a number; put your own answer in suggested when you have one.',
          'Faz ao usuário de 1 a 5 perguntas em um card e espera até ele enviar. Use só quando você está bloqueado em uma escolha que é do usuário, depois da prosa que a explica; nunca para pedir permissão para uma correção que você acabou de recomendar, e nunca logo depois que o usuário explicou algo ou perguntou se você entendeu; o usuário nunca vê o seu raciocínio interno, então a explicação e qualquer resposta que ele pediu vão nessa prosa, não em setup. Cada resposta é uma opção, uma nota, as duas ou nenhuma; pergunte de novo, em um turno futuro, as que ficaram sem resposta, se ainda importarem, e nunca as decida você mesmo. Uma pergunta text, number ou path recebe um valor digitado e não tem opções: uma resposta aberta, um nome, uma URL, um número; ponha a sua própria resposta em suggested quando tiver uma.'),
        {
          title: z.string().optional().describe(say('Short title of the round', 'Título curto da rodada')),
          questions: z.array(z.object({
            title: z.string().describe(say('The question, short', 'A pergunta, curta')),
            kind: z.enum(['choice', 'text', 'number', 'path']).optional().describe(say('choice (default) picks one of 2-4 options; text, number and path take one typed value', 'choice (padrão) escolhe uma de 2 a 4 opções; text, number e path recebem um valor digitado')),
            setup: z.string().optional().describe(say('The situation that forces the decision, short', 'A situação que força a decisão, curta')),
            options: z.array(z.object({ label: z.string(), description: z.string().optional() })).max(4).optional().describe(say('2-4 options; choice questions only', '2 a 4 opções; só em perguntas choice')),
            placeholder: z.string().optional().describe(say('Hint inside the input of a text, number or path question', 'Dica dentro do campo de uma pergunta text, number ou path')),
            suggested: z.string().optional().describe(say('Your suggested answer to a text, number or path question; shown with a button that fills it in, never prefilled. why explains it', 'A sua resposta sugerida para uma pergunta text, number ou path; mostrada com um botão que a preenche, nunca já preenchida. why a explica')),
            recommended: z.number().int().min(0).optional().describe(say('0-based index of the option you recommend; shown highlighted, never preselected', 'Índice, a partir de 0, da opção que você recomenda; mostrada em destaque, nunca já marcada')),
            why: z.string().optional().describe(say('One or two sentences on the recommended pick', 'Uma ou duas frases sobre a escolha recomendada')),
          })).min(1).max(5),
        },
        async (args, extra) => {
          const bad = args.questions.findIndex((q) => roundKindOf(q.kind) === 'choice' && (q.options?.length ?? 0) < 2);
          if (bad >= 0) return failed(say(`Question ${bad + 1} is a choice question and needs 2-4 options; for one typed value set kind to text, number or path.`,
            `A pergunta ${bad + 1} é do tipo choice e precisa de 2 a 4 opções; para um valor digitado, defina kind como text, number ou path.`));
          // Typed questions carry no options, so the session's answer check allows only option null for them.
          const input = { ...args, questions: args.questions.map((q) => ({ ...q, options: roundKindOf(q.kind) === 'choice' ? q.options ?? [] : [] })) };
          const x = callOf(extra);
          const sent = await round(input, x.signal, x.id);
          if (sent === null) return NO_ANSWER;
          if (sent.picks.every((p) => p.option === null && !p.note.trim()) && !sent.extra.trim()) return said(skipped());
          return { content: [{ type: 'text' as const, text: roundText(input, sent.picks, sent.extra) }] };
        },
        LOAD,
      ),
      tool(
        'ask_predict',
        say('Teach by prediction: show a static picture of a situation above ONE question and wait for the user\'s answer. The picture shows the moment BEFORE the outcome and never the answer itself, not even a hint of it. It is static, drawn like a render_ui picture (same canvas, base style and theme variables): no animation, no controls. One question per call: give 2-4 options to pick from, or none for a free-text answer. '
          + 'After the user answers, judge the answer yourself. Reveal the outcome (for example an animation with render_ui) only when the answer is right or after 2-3 failed tries; otherwise ask a narrower question with a new call.',
          'Ensina por previsão: mostra uma imagem estática de uma situação acima de UMA pergunta e espera a resposta do usuário. A imagem mostra o momento ANTES do desfecho e nunca a própria resposta, nem uma pista dela. É estática, desenhada como uma imagem de render_ui (mesma tela, estilo base e variáveis de tema): sem animação, sem controles. Uma pergunta por chamada: dê de 2 a 4 opções para escolher, ou nenhuma para uma resposta em texto livre. '
          + 'Depois que o usuário responder, julgue a resposta você mesmo. Revele o desfecho (por exemplo, uma animação com render_ui) só quando a resposta estiver certa ou depois de 2 a 3 tentativas erradas; fora disso, faça uma pergunta mais estreita em uma nova chamada.'),
        {
          title: cardTitle(),
          question: z.string().min(1).describe(say('The question, short, e.g. what happens next?', 'A pergunta, curta, ex.: o que acontece a seguir?')),
          html: z.string().min(1).describe(say('The static picture of the situation before the outcome: a fragment or a full document, as for render_ui', 'A imagem estática da situação antes do desfecho: um fragmento ou um documento inteiro, como em render_ui')),
          width: canvasWidth(),
          rows: z.number().optional().describe(say(`Height in rows of 19 px, 4-${VISUAL_ROWS_MAX} (default 20); nothing scrolls`, `Altura em linhas de 19 px, 4 a ${VISUAL_ROWS_MAX} (padrão 20); nada rola`)),
          options: z.array(z.object({ label: z.string(), description: z.string().optional() })).min(2).max(4).optional().describe(say('2-4 options to pick from; leave out for a free-text answer', '2 a 4 opções para escolher; omita para uma resposta em texto livre')),
          setup: z.string().optional().describe(say('One short line of context above the question', 'Uma linha curta de contexto acima da pergunta')),
        },
        async (args, extra) => {
          // Same answer path as ask_round: a one-question round, typed when it has no options.
          const input = { title: args.title, questions: [{ title: args.question, options: args.options ?? [], kind: args.options ? 'choice' : 'text' }] };
          const x = callOf(extra);
          const sent = await round(input, x.signal, x.id, APP_TOOLS.predict);
          if (sent === null) return NO_ANSWER;
          if (sent.picks.every((p) => p.option === null && !p.note.trim()) && !sent.extra.trim()) return said(skipped());
          return said(roundText(input, sent.picks, sent.extra));
        },
        LOAD,
      ),
      ...practiceTools(practice),
      tool(
        'ask_prototype',
        say('Show an HTML prototype in a live card and wait until the user tunes or reacts to it and clicks Send; returns the values they set. Every input, select and textarea with a name attribute comes back (range and number as numbers, checkbox as true/false, radio as the checked value, others as text). For anything else, such as a drag path, call window.proto.set(key, value) from the page with a JSON value. Start every control at your own best guess. The canvas is width px by rows x 19 px, and unlike a render_ui picture the page scrolls: rows is only the visible height, so build a full page or screen at its real length with its real amount of content. The user can also pin comments to elements of the page; they come back with a CSS selector for each element.\n\n'
          + 'For 2-4 directions, pass variants instead of html: tabs show one page at a time at its own width; the user picks one. Values return prefixed with its label ("Quiet.speed"). Explore distinct positions on layout, density, personality, motion or interaction axes. Color/copy changes alone count as one direction; replace duplicates. Each must fully work with realistic product copy, names and numbers, no lorem ipsum or dead controls. Show real-size surroundings: toast over page, card among siblings, button in form. If directions converge, cut one and say so; two distinct directions beat three padded ones. Before the card, give one prose line per variant in the same turn: when to choose it and its cost. Another round after a pick diverges around that direction.\n\n'
          + 'An approved prototype settles structure, copy and tuned values, never the finish. In a project with its own UI, pass its built CSS in styles and imitate its custom controls; name any raw control you keep in placeholders, so the user does not approve a look nobody will ship.\n\n'
          + 'Without styles the page follows the app\'s light or dark theme: paint it with the base style\'s CSS variables (--bg, --ink, --muted, --faint, --line, --tint, --accent, --bad), never a hardcoded color, SVG fills and strokes included, and put --bg text on an --ink or --accent fill; the check PNG shows the dark theme. With styles the page keeps the project\'s own look on a light base, and the variables are still there. A page or screen of a product that has its own identity is a styles job even when the project ships no built CSS: write its tokens, fonts and logo colors to a .css file, pass it in styles and build the page in that look, instead of falling back to the theme variables.\n\n'
          + 'Check before you show: a card you replace with a fixed version flashes on the user\'s screen and makes them answer twice. First call with check: true; it renders the page (each variant) in the background, returns the PNG path, the problems (console errors, failed requests, content past the right edge) and a check_id, and shows no card. Read the PNG, fix, check again until it is right, then call once without check and without html or variants, passing from_check set to that check_id: the pages are not written twice, and the other params default to the checked call\'s values.\n\n'
          + 'Effort follows intent: a prototype the user wants to see as they imagine it is a fidelity job, so match it closely and take the time it needs; never simplify it just to finish sooner. Build the variants and states asked for, not extra ones, and load only the skills the request names. Within them hold nothing back: a page or screen carries its real identity (logo, type, color), a realistic amount of content, and the motion and visuals the request describes; a wireframe is not a prototype. '
          + 'Never show a page with a defect you already know about: fix it and check again, as many rounds as it takes, until it matches what was asked.\n\n'
          + 'For a full page or screen, write it to an .html file and pass path instead of html (per variant too): the file is read each time the page is drawn, so a fix is a small edit to the file and a new check, not the whole page sent again. Inside such a file, name other local files by absolute file:// URL; relative URLs do not load.',
          'Mostra um protótipo HTML em um card ao vivo e espera até o usuário ajustá-lo ou reagir a ele e clicar em Enviar; devolve os valores que ele definiu. Todo input, select e textarea com atributo name volta (range e number como números, checkbox como true/false, radio como o valor marcado, os demais como texto). Para qualquer outra coisa, como o caminho de um arraste, chame window.proto.set(key, value) da página com um valor JSON. Comece todo controle no seu melhor palpite. A tela tem width px por rows x 19 px e, ao contrário de uma imagem de render_ui, a página rola: rows é só a altura visível, então construa uma página ou tela inteira no tamanho real, com a quantidade real de conteúdo. O usuário também pode fixar comentários em elementos da página; eles voltam com um seletor CSS para cada elemento.\n\n'
          + 'Para 2 a 4 direções, passe variants em vez de html: abas mostram uma página de cada vez, na própria largura; o usuário escolhe uma. Os valores voltam com o rótulo dela como prefixo ("Quiet.speed"). Explore posições distintas nos eixos de layout, densidade, personalidade, movimento ou interação. Mudanças só de cor ou texto contam como uma direção; troque as duplicatas. Cada uma precisa funcionar por completo, com textos, nomes e números realistas do produto, sem lorem ipsum nem controles mortos. Mostre o entorno em tamanho real: o toast sobre a página, o card entre os vizinhos, o botão no formulário. Se as direções convergirem, corte uma e diga; duas direções distintas valem mais que três infladas. Antes do card, dê uma linha de prosa por variante no mesmo turno: quando escolhê-la e o que ela custa. Outra rodada depois de uma escolha diverge em torno daquela direção.\n\n'
          + 'Um protótipo aprovado define a estrutura, o texto e os valores ajustados, nunca o acabamento. Em um projeto com interface própria, passe o CSS compilado dele em styles e imite os controles próprios dele; nomeie em placeholders qualquer controle cru que você mantiver, para o usuário não aprovar um visual que ninguém vai entregar.\n\n'
          + 'Sem styles, a página segue o tema claro ou escuro do app: pinte-a com as variáveis CSS do estilo base (--bg, --ink, --muted, --faint, --line, --tint, --accent, --bad), nunca com uma cor fixa, incluindo fills e strokes de SVG, e use texto --bg sobre um preenchimento --ink ou --accent; o PNG da verificação mostra o tema escuro. Com styles, a página mantém o visual do próprio projeto sobre uma base clara, e as variáveis continuam lá. Uma página ou tela de um produto com identidade própria é um caso de styles mesmo quando o projeto não entrega CSS compilado: escreva os tokens, as fontes e as cores do logo dele em um arquivo .css, passe-o em styles e construa a página com esse visual, em vez de recorrer às variáveis de tema.\n\n'
          + 'Verifique antes de mostrar: um card que você troca por uma versão corrigida pisca na tela do usuário e o faz responder duas vezes. Primeiro chame com check: true; isso renderiza a página (cada variante) em segundo plano, devolve o caminho do PNG, os problemas (erros de console, requisições que falharam, conteúdo além da borda direita) e um check_id, e não mostra card. Leia o PNG, corrija, verifique de novo até ficar certo e então chame uma vez sem check e sem html ou variants, passando from_check com esse check_id: as páginas não são escritas duas vezes, e os outros parâmetros assumem os valores da chamada verificada.\n\n'
          + 'O esforço segue a intenção: um protótipo que o usuário quer ver como imagina é um trabalho de fidelidade, então siga-o de perto e leve o tempo de que precisar; nunca o simplifique só para terminar antes. Construa as variantes e os estados pedidos, não outros, e carregue só as skills que o pedido nomear. Dentro deles, não economize: uma página ou tela leva a identidade real (logo, tipografia, cor), uma quantidade realista de conteúdo e o movimento e os visuais que o pedido descreve; um wireframe não é um protótipo. '
          + 'Nunca mostre uma página com um defeito que você já conhece: corrija e verifique de novo, quantas rodadas forem precisas, até ela corresponder ao que foi pedido.\n\n'
          + 'Para uma página ou tela inteira, escreva-a em um arquivo .html e passe path em vez de html (por variante também): o arquivo é lido a cada vez que a página é desenhada, então uma correção é uma edição pequena no arquivo e uma nova verificação, não a página inteira enviada de novo. Dentro desse arquivo, cite outros arquivos locais por URL file:// absoluta; URLs relativas não carregam.'),
        {
          html: z.string().optional().describe(say('A fragment or a full document, as for render_ui: inline <style>/<script>, CDN scripts and file:// URLs work. Required unless path, variants or from_check is given',
            'Um fragmento ou um documento inteiro, como em render_ui: <style>/<script> inline, scripts de CDN e URLs file:// funcionam. Obrigatório, a menos que path, variants ou from_check seja dado')),
          path: z.string().optional().describe(say('Absolute path of an .html file holding the page, in place of html', 'Caminho absoluto de um arquivo .html com a página, no lugar de html')),
          from_check: z.string().optional().describe(say('The check_id of an earlier check: true call: shows its pages without sending them again. Params given here override the checked ones',
            'O check_id de uma chamada anterior com check: true: mostra as páginas dela sem enviá-las de novo. Parâmetros dados aqui substituem os verificados')),
          variants: z.array(z.object({
            label: z.string().describe(say('Direction name shown above the variant, e.g. "Quiet", "Dense", "Playful", never "A", "B" or "Option 1"', 'Nome da direção mostrado acima da variante, ex.: "Calma", "Densa", "Lúdica", nunca "A", "B" ou "Opção 1"')),
            html: z.string().optional().describe(say('The variant\'s page, as for html', 'A página da variante, como em html')),
            path: z.string().optional().describe(say('Absolute path of an .html file holding the variant\'s page, in place of html', 'Caminho absoluto de um arquivo .html com a página da variante, no lugar de html')),
          })).min(2).max(PROTO_VARIANTS_MAX).optional().describe(say(`2-${PROTO_VARIANTS_MAX} distinct directions shown one at a time behind tabs for the user to pick one; replaces html. width is each page's width`,
            `2 a ${PROTO_VARIANTS_MAX} direções distintas, mostradas uma de cada vez em abas para o usuário escolher uma; substitui html. width é a largura de cada página`)),
          placeholders: z.string().optional().describe(say('One short line naming what in the prototype will not ship as drawn, e.g. "native selects and date inputs stand in for the app\'s Select and DatePicker"',
            'Uma linha curta dizendo o que no protótipo não vai ser entregue como desenhado, ex.: "selects e campos de data nativos no lugar do Select e do DatePicker do app"')),
          styles: z.array(z.string()).max(PROTO_STYLES_MAX).optional().describe(say('Absolute paths of the project\'s .css files (tokens, a built stylesheet), linked before the page\'s own CSS. Plain CSS only: Tailwind or Sass sources are not compiled, and relative url() fonts or images inside them do not load (absolute file:// URLs do)',
            'Caminhos absolutos dos arquivos .css do projeto (tokens, uma folha de estilos compilada), ligados antes do CSS da própria página. Só CSS puro: fontes Tailwind ou Sass não são compiladas, e fontes ou imagens com url() relativa dentro delas não carregam (URLs file:// absolutas carregam)')),
          question: z.string().optional().describe(say('One short line above the frame saying what to tune or pick', 'Uma linha curta acima do quadro dizendo o que ajustar ou escolher')),
          title: cardTitle(),
          width: canvasWidth(),
          rows: z.number().optional().describe(say(`Visible height in rows of 19 px, 4-${PROTO_ROWS_MAX} (default 20); the page itself may be longer and scrolls`, `Altura visível em linhas de 19 px, 4 a ${PROTO_ROWS_MAX} (padrão 20); a página em si pode ser maior e rola`)),
          check: z.boolean().optional().describe(say('Render in the background and report the PNG, problems and a check_id without showing a card or waiting. Check first, then call once without it, passing from_check.',
            'Renderiza em segundo plano e relata o PNG, os problemas e um check_id, sem mostrar card nem esperar. Verifique primeiro e depois chame uma vez sem ele, passando from_check.')),
        },
        async (asked, extra) => {
          const from = asked.from_check !== undefined ? protoChecks.get(asked.from_check) : undefined;
          if (asked.from_check !== undefined && !from) return failed(say(`No check with check_id ${asked.from_check}; call again with html, path or variants.`, `Nenhuma verificação com check_id ${asked.from_check}; chame de novo com html, path ou variants.`));
          // The checked call's params, overridden by the ones given here; check never carries over.
          const args = from ? { ...from, ...asked, check: asked.check } : asked;
          const variants = args.variants ?? [];
          // Each page as text: its html, or the file its path names.
          const sources: string[] = [];
          for (const src of variants.length ? variants : [args]) {
            if (src.html?.trim()) sources.push(src.html);
            else if (src.path === undefined) return failed(variants.length ? say('Every variant needs a non-empty `html` string or a `path`.', 'Toda variante precisa de uma string `html` não vazia ou de um `path`.')
              : say('ask_prototype needs a non-empty `html` string, a `path`, `variants` or `from_check`.', 'ask_prototype precisa de uma string `html` não vazia, de um `path`, de `variants` ou de `from_check`.'));
            else if (!protoPath(src.path)) return failed(say(`path takes the absolute path of an .html file: ${src.path}`, `path recebe o caminho absoluto de um arquivo .html: ${src.path}`));
            else {
              await guardFile?.(src.path, 'Read', callOf(extra).signal);
              const text = await readFile(src.path, 'utf8').catch(() => '');
              if (!text.trim()) return failed(say(`No page at ${src.path}`, `Nenhuma página em ${src.path}`));
              sources.push(text);
            }
          }
          if (new Set(variants.map((v) => v.label.trim())).size < variants.length) return failed(say('Variant labels must be unique.', 'Os rótulos das variantes precisam ser únicos.'));
          const styles = args.styles ?? [];
          for (const p of styles) {
            if (!isAbsolute(p) || !p.toLowerCase().endsWith('.css')) return failed(say(`styles takes absolute paths of .css files: ${p}`, `styles recebe caminhos absolutos de arquivos .css: ${p}`));
            await guardFile?.(p, 'Read', callOf(extra).signal);
            if (!(await stat(p).then((s) => s.isFile(), () => false))) return failed(say(`No such stylesheet: ${p}`, `Folha de estilos não encontrada: ${p}`));
          }
          if (args.check) {
            const page = (h: string) => renderUi({ html: withStyles(h, styles), width: args.width, rows: args.rows, title: args.title, interactive: true, check: true, light: styles.length > 0 }, 'ask_prototype');
            const checks = await Promise.all(sources.map(page));
            const id = `proto-${Date.now().toString(36)}-${randomUUID().slice(0, 8)}`;
            const { check: _, from_check: __, ...kept } = args;
            protoChecks.set(id, kept);
            if (protoChecks.size > PROTO_CHECKS_MAX) protoChecks.delete(protoChecks.keys().next().value!);
            // tools.ts reads the check_id line back, so the shown card draws these pages.
            const head = `check_id: ${id}\n${say(`To show it, call ask_prototype once without check and without html, path or variants, passing from_check: "${id}".`, `Para mostrar, chame ask_prototype uma vez sem check e sem html, path ou variants, passando from_check: "${id}".`)}`;
            const pages = checks.flatMap((c, i) => [...(variants.length ? [{ type: 'text' as const, text: `${say('Variant', 'Variante')} ${variants[i].label}:` }] : []), ...c.content]);
            return { content: [{ type: 'text' as const, text: head }, ...pages], isError: checks.some((c) => 'isError' in c) };
          }
          const x = callOf(extra);
          // The page fields as called, so the key matches the one the session takes from the tool_use input.
          const sent = await prototype({ title: asked.title ?? '', question: asked.question ?? '', html: asked.html || asked.path || '', variants: (asked.variants ?? []).map((v) => ({ html: v.html || v.path || '' })), from_check: asked.from_check }, x.signal, x.id);
          // A cancel carries the theme line too, so a reopened transcript draws the page as it was shown.
          if (sent === null) return { ...NO_ANSWER, content: [{ type: 'text' as const, text: `${ROUND_CANCELLED}\n${THEME_LINE}` }] };
          // The theme line keeps the card's page following the app's theme when the transcript is reopened.
          const themed = (text: string) => said(`${text}\n${THEME_LINE}`);
          if (!Object.keys(sent.values).length && !sent.note.trim() && !sent.variant && !sent.comments?.length) return themed(skipped());
          return themed(protoText(sent));
        },
        LOAD,
      ),
      tool(
        'ask_checklist',
        say('Show a checklist card and wait until the user ticks the items they want and clicks Send; returns every item marked ticked or not, plus an optional note. Use it for picks that are not mutually exclusive: what is left or next at the end of a task, a batch of cleanups or permissions (delete temp files, optional follow-ups). Work on the ticked items only. For a single-choice decision use ask_round.',
          'Mostra um card de checklist e espera até o usuário marcar os itens que quer e clicar em Enviar; devolve cada item como marcado ou não, mais uma nota opcional. Use para escolhas que não se excluem: o que falta ou vem a seguir no fim de uma tarefa, um lote de limpezas ou permissões (excluir arquivos temporários, continuações opcionais). Trabalhe só nos itens marcados. Para uma decisão de escolha única, use ask_round.'),
        {
          title: cardTitle(),
          items: z.array(z.object({
            label: z.string().describe(say('The item, short', 'O item, curto')),
            note: z.string().optional().describe(say('One short line of detail', 'Uma linha curta de detalhe')),
            recommended: z.boolean().optional().describe(say('Shown highlighted, never pre-ticked', 'Mostrado em destaque, nunca já marcado')),
          })).min(1).max(CHECKLIST_MAX).describe(say(`1-${CHECKLIST_MAX} items`, `1 a ${CHECKLIST_MAX} itens`)),
        },
        async (args, extra) => {
          const x = callOf(extra);
          const sent = await checklist({ title: args.title ?? '', items: args.items }, x.signal, x.id);
          if (sent === null) return NO_ANSWER;
          if (!sent.ticked.length && !sent.note.trim()) return said(skipped());
          return said(checklistText(args.items, sent.ticked, sent.note));
        },
        LOAD,
      ),
      tool(
        'visual_mode',
        say('Call once before you build a render_ui picture, an ask_prototype page or a replay. It says where to build it: here in this turn, or in a background subagent so the chat stays free. It may ask the user first in a card. Follow its answer exactly. Not needed for ```ui blocks, for a call that only passes from_check, or inside a subagent that was asked to build a visual. '
          + 'Never load tarcsweb:iso-figure or anatomy on your own: offer the figure through figure: true and let the user pick.',
          'Chame uma vez antes de construir uma imagem de render_ui, uma página de ask_prototype ou um replay. Ela diz onde construir: aqui, neste turno, ou em um subagente em segundo plano, para o chat ficar livre. Pode perguntar antes ao usuário em um card. Siga a resposta à risca. Não é preciso para blocos ```ui, para uma chamada que só passa from_check, nem dentro de um subagente a quem pediram para construir um visual. '
          + 'Nunca carregue tarcsweb:iso-figure ou anatomy por conta própria: ofereça a figura por figure: true e deixe o usuário escolher.'),
        {
          kind: z.enum(VISUAL_KINDS).describe(say('What you are about to build', 'O que você está prestes a construir')),
          title: z.string().optional().describe(say('Its short title, shown on the card', 'O título curto, mostrado no card')),
          figure: z.boolean().optional().describe(say('true when an isometric 3D figure (tarcsweb:iso-figure) would explain the idea better: a spatial, layered or physical mechanism, or the user asked for 3D. The card then lets the user pick it for this visual. Leave it out for lists, comparisons, plain flows and component prototypes.',
            'true quando uma figura 3D isométrica (tarcsweb:iso-figure) explicaria melhor a ideia: um mecanismo espacial, em camadas ou físico, ou o usuário pediu 3D. O card então deixa o usuário escolhê-la para este visual. Omita para listas, comparações, fluxos simples e protótipos de componentes.')),
        },
        async (args, extra) => {
          // Read per call, so a change in Settings applies without a restart.
          const saved = config.visualBuild;
          const figure = args.figure === true;
          // Codex tabs have no card, so an offered figure is skipped.
          if (!visualMode) return said(visualModeText('here', args.kind));
          if (saved !== 'ask' && !figure) return said(visualModeText(saved, args.kind));
          const spec = { visual: args.kind, title: oneLine(args.title ?? '', 120), ...(figure ? { figure } : {}), ...(saved !== 'ask' ? { fixed: saved } : {}) };
          const sent = await visualMode(spec, callOf(extra).signal);
          if (!sent) return NO_ANSWER;
          if (sent.skipped) return said(skipped());
          return said(visualModeText(sent.where, args.kind, sent.figure) + (sent.saveError ? `\n${say('Tell the user their choice was not saved', 'Avise o usuário que a escolha dele não foi salva')}: ${sent.saveError}` : ''));
        },
        LOAD,
      ),
      tool(
        'show_image',
        say('Show a local image file in the conversation as a card the user can open full size. Use it for a picture the user should look at (a screenshot, a generated asset, a chart image). Returns only a confirmation, not the picture.',
          'Mostra um arquivo de imagem local na conversa, como um card que o usuário pode abrir em tamanho real. Use para uma imagem que o usuário deve olhar (uma captura de tela, um asset gerado, a imagem de um gráfico). Devolve só uma confirmação, não a imagem.'),
        {
          path: z.string().describe(say('Absolute path of a png, jpg, gif or webp file', 'Caminho absoluto de um arquivo png, jpg, gif ou webp')),
          caption: z.string().optional().describe(say('Short caption shown above the picture', 'Legenda curta mostrada acima da imagem')),
        },
        async (args, extra) => {
          await guardFile?.(args.path, 'Read', callOf(extra).signal);
          return showImage(args.path);
        },
        LOAD,
      ),
      tool(
        'browser_choice',
        say("Where this session's browser work runs. background: the Browser panel's Chrome, which runs without a window and never takes the user's focus. chrome: the user's own Chrome through Claude in Chrome. ask returns the session's choice, first showing the user the choice card if they have not picked yet. Call it with ask before you drive a browser outside the browser tools, and with background or chrome when the user asks to switch.",
          'Onde roda o trabalho de navegador desta sessão. background: o Chrome do painel do navegador, que roda sem janela e nunca tira o foco do usuário. chrome: o Chrome do próprio usuário pelo Claude in Chrome. ask devolve a escolha da sessão, mostrando antes ao usuário o card de escolha se ele ainda não escolheu. Chame com ask antes de controlar um navegador fora das ferramentas de navegador, e com background ou chrome quando o usuário pedir para trocar.'),
        { choice: z.enum(BROWSER_DEFAULTS) },
        async ({ choice }, extra) => (browserChoice
          ? browserChoice(choice, callOf(extra).signal ?? new AbortController().signal).then(said, failed)
          : failed(say('The browser choice is not available here.', 'A escolha de navegador não está disponível aqui.'))),
        LOAD,
      ),
      tool(
        'show_url',
        say('Open a web page in the Browser panel for the user to look at and use, such as a local dev server or a docs page. Nothing from the page comes back to you; to read or test a page, use the browser tools instead.',
          'Abre uma página web no painel do navegador para o usuário olhar e usar, como um servidor de desenvolvimento local ou uma página de documentação. Nada da página volta para você; para ler ou testar uma página, use as ferramentas de navegador.'),
        { url: z.string().describe(say('Full http or https URL, e.g. http://localhost:5173', 'URL http ou https completa, ex.: http://localhost:5173')) },
        async (args) => {
          const u = pageUrl(args.url);
          if (typeof u === 'string') return failed(u);
          try {
            await open(u.href);
          } catch (e) {
            return failed(`${say('The Browser panel could not open the page', 'O painel do navegador não conseguiu abrir a página')}: ${e instanceof Error ? e.message : String(e)}`);
          }
          return said(say(`Opened ${u.href} in the Browser panel.`, `${u.href} aberta no painel do navegador.`));
        },
        LOAD,
      ),
      tool(
        'ask_upload',
        say(`Ask the user for files in a card with a drop zone and a file picker, and wait until they send or cancel. Takes images, PDFs and text files, up to ${ASK_UPLOAD_MAX}. Returns the absolute paths where the files were saved, with their names and sizes; read them from there. Use it when you need a file the user has (a screenshot, a log, a document), not for typed values.`,
          `Pede arquivos ao usuário em um card com área de soltar e seletor de arquivos, e espera até ele enviar ou cancelar. Aceita imagens, PDFs e arquivos de texto, até ${ASK_UPLOAD_MAX}. Devolve os caminhos absolutos onde os arquivos foram salvos, com os nomes e tamanhos; leia-os de lá. Use quando precisar de um arquivo que o usuário tem (uma captura de tela, um log, um documento), não para valores digitados.`),
        {
          prompt: z.string().describe(say('What you need and why, shown on the card', 'Do que você precisa e por quê, mostrado no card')),
          accept: z.array(z.string()).max(20).optional().describe(say('Allowed types: extensions like ".png" or MIME patterns like "image/*"; omit to take any image, PDF or text file', 'Tipos aceitos: extensões como ".png" ou padrões MIME como "image/*"; omita para aceitar qualquer imagem, PDF ou arquivo de texto')),
        },
        async (args, extra) => askUpload(upload, args, extra),
        LOAD,
      ),
      ...codexAgentTools(codex),
      ...(opencode ? opencodeAgentTools(opencode) : []),
      tool(
        'generate_image',
        say('Generate raster images (illustrations, photos, mockups, icons, textures) with Codex\'s built-in image model, or edit/restyle local images given as references. Returns at once and runs in the background (usually 30-90s) while the chat shows progress and then the images; a task-notification brings the saved paths when it ends, so do not poll or wait for it. With look: true, Read those paths to see the images. Never overwrites a file. Each call spends the user\'s Codex image quota: one call per requested deliverable, no silent retries or variants.',
          'Gera imagens raster (ilustrações, fotos, mockups, ícones, texturas) com o modelo de imagem embutido do Codex, ou edita e reestiliza imagens locais dadas como referência. Devolve na hora e roda em segundo plano (normalmente 30 a 90 s) enquanto o chat mostra o progresso e depois as imagens; uma task-notification traz os caminhos salvos quando terminar, então não fique consultando nem esperando por ela. Com look: true, abra esses caminhos com Read para ver as imagens. Nunca sobrescreve um arquivo. Cada chamada gasta a cota de imagens do Codex do usuário: uma chamada por entrega pedida, sem novas tentativas ou variantes silenciosas.'),
        {
          prompt: z.string().describe(say('The full image brief: subject, composition, style, palette, any exact text. With references, name them Image 1, Image 2… in the order given and say what each is for',
            'O briefing completo da imagem: assunto, composição, estilo, paleta, qualquer texto exato. Com referências, chame-as de Image 1, Image 2… na ordem dada e diga para que serve cada uma')),
          filename: z.string().optional().describe(say('File name for the result, e.g. "hero-banner.png"; defaults to one made from the prompt. A taken name gets -2, -3…', 'Nome do arquivo do resultado, ex.: "hero-banner.png"; o padrão é um nome feito a partir do prompt. Um nome já usado ganha -2, -3…')),
          output_dir: z.string().optional().describe(say('Folder to save into, absolute or relative to the session folder; defaults to "AI Images" on the user\'s desktop', 'Pasta onde salvar, absoluta ou relativa à pasta da sessão; o padrão é "AI Images" na área de trabalho do usuário')),
          reference_images: z.array(z.string()).optional().describe(say('Absolute paths of local images to edit or use as references, in order', 'Caminhos absolutos de imagens locais para editar ou usar como referência, em ordem')),
          count: z.number().int().min(1).max(IMAGE_COUNT_MAX).optional().describe(say('How many images to make (default 1); only when the user asked for several', 'Quantas imagens fazer (padrão 1); só quando o usuário pediu várias')),
          look: z.boolean().optional().describe(say('The task-notification asks you to Read the saved pictures, to check or describe them (default false: paths only, the user still sees them)',
            'A task-notification pede que você abra as imagens salvas com Read, para conferi-las ou descrevê-las (padrão false: só os caminhos; o usuário as vê do mesmo jeito)')),
        },
        async ({ look, ...args }, extra) => {
          const { signal, id } = callOf(extra);
          for (const path of args.reference_images ?? []) await guardFile?.(path, 'Read', signal);
          if (args.output_dir) await guardFile?.(args.output_dir, 'Write', signal);
          return codex.image(args, id, look === true).then(said, failed);
        },
        LOAD,
      ),
      tool(
        'browser_record',
        say("Record a video of the Browser panel's active tab: the panel's own Chrome, where Playwright (panel) and Chrome DevTools (panel) run, and Claude in Chrome too when the session uses Background. With My Chrome, Claude in Chrome acts in the user's own Chrome, which this does not record. action start begins (the browser starts if needed); drive the page, then action stop saves the video and returns its path and length, and the user sees it in the chat. One recording at a time, up to 15 minutes; it follows tab switches and shows your mouse pointer and clicks.",
          'Grava um vídeo da aba ativa do painel do navegador: o Chrome do próprio painel, onde rodam o Playwright (painel) e o Chrome DevTools (painel), e também o Claude in Chrome quando a sessão usa Segundo plano. Com Meu Chrome, o Claude in Chrome age no Chrome do próprio usuário, que isto não grava. action start começa (o navegador inicia, se preciso); use a página e depois action stop salva o vídeo e devolve o caminho e a duração, e o usuário o vê no chat. Uma gravação de cada vez, até 15 minutos; ela acompanha as trocas de aba e mostra o seu ponteiro do mouse e os cliques.'),
        {
          action: z.enum(['start', 'stop']),
          title: z.string().optional().describe(say('Short name for the file, e.g. "checkout flow"; start only', 'Nome curto para o arquivo, ex.: "fluxo de checkout"; só em start')),
        },
        async (args, extra) => {
          try {
            // A start is a browser call like any other: the session's first one asks where browser work runs.
            if (args.action === 'start') {
              if (!browserChoice) return failed(say('Recording is not available here.', 'A gravação não está disponível aqui.'));
              await browserChoice('ask', callOf(extra).signal ?? new AbortController().signal);
            }
            return await record(args.action, args.title);
          } catch (e) {
            return failed(e);
          }
        },
        LOAD,
      ),
      ...(commands ? [tool(
        'project_command',
        say("Manage the buttons in the user's project commands card (the pill beside the message box) for this session's folder. list shows every command with its id. add suggests a new button: a dev server or watcher (kind service) or a one-shot chore such as seeding or resetting a database (kind action). update changes a shortcut you or another agent added; remove deletes one. Added and updated buttons wait as suggestions until the user accepts them, and nothing runs until they click. Add one when the user asks for a shortcut, or when they will clearly run the same command again. Set destructive for anything that deletes data.",
          'Gerencia os botões do card de comandos do projeto do usuário (a pílula ao lado da caixa de mensagem) para a pasta desta sessão. list mostra cada comando com o id dele. add sugere um botão novo: um servidor de desenvolvimento ou watcher (kind service) ou uma tarefa avulsa, como popular ou zerar um banco de dados (kind action). update muda um atalho que você ou outro agente acrescentou; remove exclui um. Botões acrescentados e atualizados esperam como sugestões até o usuário aceitá-los, e nada roda até ele clicar. Acrescente um quando o usuário pedir um atalho, ou quando ele claramente for rodar o mesmo comando de novo. Defina destructive para qualquer coisa que exclua dados.'),
        {
          action: z.enum(['list', 'add', 'update', 'remove']),
          id: z.string().max(200).optional().describe(say('From list; update and remove only', 'De list; só em update e remove')),
          label: z.string().max(60).optional().describe(say('Short button name, e.g. "Seed database"', 'Nome curto do botão, ex.: "Popular banco"')),
          command: z.string().max(2000).optional().describe(say('The exact shell command', 'O comando de shell exato')),
          cwd: z.string().max(4096).optional().describe(say('Folder to run it in, relative to the session folder; omit for the folder itself', 'Pasta onde rodar, relativa à pasta da sessão; omita para a própria pasta')),
          kind: z.enum(['service', 'action']).optional().describe(say('service: long-running (dev server, watcher); action: runs once and exits', 'service: de longa duração (servidor de desenvolvimento, watcher); action: roda uma vez e termina')),
          destructive: z.boolean().optional().describe(say('True when it deletes or resets data; the button then asks before every run', 'true quando exclui ou zera dados; o botão então pergunta antes de cada execução')),
        },
        async (args) => commands(args).then(said, failed),
        LOAD,
      )] : []),
      ...(code ? [tool(CODE_TOOL_NAME, codeDescription(),
        {
          code: z.string().min(1).max(100_000).describe(say('The body of an async function; use await and return', 'O corpo de uma função assíncrona; use await e return')),
          description: z.string().max(200).optional().describe(say('What the program does in 5-10 words; shown to the user', 'O que o programa faz, em 5 a 10 palavras; mostrado ao usuário')),
          timeout: z.number().int().min(1000).max(600_000).optional().describe(say('Overall limit in ms, permission waits included; default and max 600000', 'Limite total em ms, incluindo esperas de permissão; padrão e máximo 600000')),
        },
        async (args, extra) => {
          const { signal, id } = callOf(extra);
          return code(args, id, signal).then((r) => ({ content: [{ type: 'text' as const, text: r.text }], ...(r.isError ? { isError: true } : {}) }), failed);
        },
        LOAD,
      )] : []),
      ...(claude ? claudeTools(claude) : []),
    ]).filter((t) => !omit.includes(t.name)),
  });
}
