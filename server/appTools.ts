import { randomUUID } from 'node:crypto';
import { readFile, stat } from 'node:fs/promises';
import { basename, isAbsolute } from 'node:path';
import { createSdkMcpServer, tool, type SdkMcpToolDefinition } from '@anthropic-ai/claude-agent-sdk';
import { z } from 'zod';
import {
  APP_TOOLS, BROWSER_CHOICE, BROWSER_RECORD, CHART_MAX, CODE_TOOL, CODEX_TOOLS, OPENCODE_TOOLS, PROTO_ROWS_MAX, PROTO_STYLES_MAX, THEME_LINE, VISUAL_MODE, acceptOf, chartCuts, checklistText, planCuts, protoText, roundKindOf, roundText, tableCuts, uploadText,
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
import { CODE_DESCRIPTION, CODE_TOOL_NAME, type CodeBroker } from './codeMode/run.ts';
import { codexAccount } from './codex/account.ts';
import { codex as codexClient } from './codex/client.ts';
import { checkImage, readImage, saveAsked } from './files.ts';
import { oneLine } from './text.ts';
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
};
export type ProjectCommandArgs = { action: 'list' | 'add' | 'update' | 'remove'; id?: string; label?: string; command?: string; cwd?: string; kind?: 'service' | 'action'; destructive?: boolean };

// The app tools that need the Codex CLI; a Claude tab leaves them out when it is not installed.
export const CODEX_ONLY = ['codex_agent', 'codex_message', 'codex_stop', 'generate_image'];
// The cached install fact; unknown (before the boot probe ends) counts as installed.
export const codexInstalled = () => codexAccount.status?.installed ?? (codexClient.binary ? !!codexClient.binary.path : true);
// Called once at boot, so no message has to start a process to learn it.
export const probeCodex = () => void codexClient.checkBinary().catch(() => {});

const NO_ANSWER = { content: [{ type: 'text' as const, text: ROUND_CANCELLED }], isError: true };
// A round sent with nothing answered: the user closed the card to talk first.
const SKIPPED = 'The user closed the card without answering, to reply in the chat instead. End your turn now and wait for their message; do not pick for them.';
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
const VISUAL_STEPS: Record<VisualKind, { name: string; check: string; show: string }> = {
  render_ui: {
    name: 'render_ui picture',
    check: 'call mcp__visual__render_ui with check: true only, never without it, and return the final check_id and the PNG path',
    show: 'call mcp__visual__render_ui with only from_check set to that check_id',
  },
  ask_prototype: {
    name: 'ask_prototype page',
    check: 'call mcp__app__ask_prototype with check: true only, never without it, and return the final check_id and the PNG paths',
    show: 'call mcp__app__ask_prototype with only from_check set to that check_id',
  },
  replay: {
    name: 'replay',
    check: 'write the replay and call mcp__replay__open with check: true only, never without it, and return the manifest path and the PNG paths',
    show: 'call mcp__replay__open with that manifest path, without check',
  },
};

// figure is the user's pick on the offered isometric figure; undefined when none was offered.
function figureText(figure: boolean | undefined, where: VisualWhere) {
  if (figure === undefined) return '';
  if (!figure) return '\nThe user chose no isometric figure: do not load tarcsweb:iso-figure or anatomy.';
  return where === 'here'
    ? '\nThe user wants an isometric 3D figure: load the tarcsweb:iso-figure skill with the Skill tool and draw the figure with it.'
    : '\nThe user wants an isometric 3D figure: tell the subagent to load the tarcsweb:iso-figure skill with the Skill tool and draw the figure with it.';
}

export function visualModeText(where: VisualWhere, kind: VisualKind, figure?: boolean) {
  const k = VISUAL_STEPS[kind];
  if (where === 'here') return `Build it here: make the ${k.name} yourself now, in this turn, and show it as usual.${figureText(figure, where)}`;
  return [
    'Build it in the background, so the chat stays free:',
    '1. Call the Agent tool once with subagent_type "general-purpose", model "opus", effort "high" and run_in_background true.',
    '2. Make its prompt self-contained, since it has none of this conversation: the facts with file:line, what to show, the hard limits (page count, variants, states, canvas size), and for a prototype of this app its real components (file paths, class names, pasted markup and CSS, the dark theme tokens).',
    `3. Tell it to ${k.check}. It never shows anything to the user and never calls mcp__app__visual_mode.`,
    `4. End your turn with one short line saying the ${k.name} is being built.`,
    `When its notification arrives, show it yourself: ${k.show}. A card shown by a subagent never reaches the chat.`,
  ].join('\n') + figureText(figure, where);
}

// Allowed without a prompt: a Codex agent asks for its own approvals under the tab's mode; browser_record and
// browser_choice go through the session's browser choice card.
// project_command only suggests; nothing runs until the user accepts and clicks. manage_session asks its own card before a delete.
export const APP_TOOL_NAMES = [...Object.values(APP_TOOLS), ...Object.values(CODEX_TOOLS), ...Object.values(OPENCODE_TOOLS), BROWSER_RECORD, BROWSER_CHOICE, VISUAL_MODE, CODE_TOOL, 'mcp__app__open_session', 'mcp__app__session_message', 'mcp__app__group_summary', 'mcp__app__manage_session', 'mcp__app__project_command', 'mcp__app__session_overview', 'mcp__app__session_read', 'mcp__app__commander_log', ...LINK_TOOL_NAMES];
// Added to the commander's allow list only; the tool refuses unless auto-approve is on.
export const PERMISSION_ANSWER = 'mcp__app__permission_answer';

const ENDED: Partial<Record<EndWhy, string>> = {
  limit: 'It had already stopped at the 15-minute limit.',
  size: 'It had already stopped at the size limit.',
  chrome: 'It stopped early because the browser stopped.',
};
// The first line is what tools.ts reads back (VIDEO_SAVED) to show the video in the conversation.
const savedReply = (s: Saved) =>
  said([`Saved video: ${s.path} (${s.w}x${s.h}, ${(s.ms / 1000).toFixed(1)} s)`, ...(ENDED[s.why] ? [ENDED[s.why]!] : []), 'The user already sees the video in the chat.'].join('\n'));

async function record(action: 'start' | 'stop', title: string | undefined) {
  if (action === 'stop') return savedReply(await browser.recordStop());
  await browser.ensure();
  await browser.recordStart(title ?? null);
  return said("Recording the Browser panel's active tab (up to 15 minutes). Drive the page now, then call browser_record with action stop.");
}

// Loaded up front, so the model needs no ToolSearch round trip before a visual.
const LOAD = { alwaysLoad: true };
// A session's ask_prototype checks by check_id, so the show call passes from_check instead of writing the pages again; the newest PROTO_CHECKS_MAX stay.
type ProtoArgs = { html?: string; path?: string; variants?: { label: string; html?: string; path?: string }[]; placeholders?: string; styles?: string[]; question?: string; title?: string; width?: number; rows?: number };
export type ProtoChecks = Map<string, ProtoArgs>;
const PROTO_CHECKS_MAX = 20;
// The card cuts to fixed limits; the reply names each cut so the model knows the user saw less.
const shown = (what: string, cuts: (input: unknown) => string[]) => async (args: unknown) => {
  const cut = cuts(args);
  return said(`Shown to the user as a ${what}${cut.length ? `: ${cut.join(', ')}` : ''}.`);
};

function pageUrl(raw: string): URL | string {
  let u: URL;
  try {
    u = new URL(raw.trim());
  } catch {
    return `"${oneLine(raw, 200)}" is not a valid URL. Give a full address, such as https://example.com or http://localhost:5173.`;
  }
  return u.protocol === 'http:' || u.protocol === 'https:' ? u : `Only http and https pages open in the Browser panel, not ${u.protocol.replace(/:$/, '')}.`;
}

async function showImage(path: string) {
  const r = await checkImage(path);
  if (typeof r === 'string') return failed(`${r} (${oneLine(path, 300)})`);
  // The first line is what tools.ts reads back (IMAGE_SHOWN) to sign the picture for the card.
  return said(`Shown image: ${path}${r.w && r.h ? ` (${r.w}x${r.h})` : ''}\nThe user sees it in the chat.`);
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
  if (off.length) return failed(`The user's files did not match accept (${ask.accept.join(', ')}): ${off.join(', ')}.`);
  try {
    return said(uploadText(await saveAsked(files.slice(0, ASK_UPLOAD_MAX))));
  } catch (e) {
    return failed(`The files could not be saved: ${e instanceof Error ? e.message : String(e)}`);
  }
}

// Claude subagents need a Claude main's Agent tool otherwise, so only brokers with claude get these.
const CLAUDE_AGENT = {
  description: 'Start a Claude (Anthropic) coding agent in the background, like a background subagent. Returns its agent id at once; its final report arrives later as a task-notification, so do not poll or wait for it. Several can run in parallel. It runs in this tab\'s folder under its permission mode and reports its own progress.',
  shape: {
    description: z.string().describe('Short name shown in the agents panel (3-6 words)'),
    prompt: z.string().describe('The whole task: Claude has none of this conversation, so include the goal, files, constraints and how to verify'),
    model: z.string().optional().describe('Claude model id: claude-sonnet-5-5 (default), claude-opus-5-5 for hard work, claude-haiku-5-5 for quick searches and mechanical edits, claude-fable-5-2 for surgical high-stakes edits (ask the user first)'),
    effort: z.enum(['low', 'medium', 'high', 'xhigh', 'max']).optional().describe('Reasoning effort; use high unless the task is trivial'),
  },
};
const CODEX_AGENT = {
  description: 'Start a Codex (OpenAI) coding agent in the background, like a background subagent. Returns its agent id at once; its final report arrives later as a task-notification, so do not poll or wait for it. Several can run in parallel. It runs under this tab\'s permission mode and reports its own progress.',
  shape: {
    description: z.string().describe('Short name shown in the agents panel (3-6 words)'),
    prompt: z.string().describe('The whole task: Codex has none of this conversation, so include the goal, files, constraints and how to verify'),
    model: z.string().optional().describe('Codex model id, e.g. gpt-6.1-sol or gpt-6-astra; omit for the account default'),
    // The levels Codex models list in supportedReasoningEfforts; max and ultra exist on some models only.
    effort: z.enum(['low', 'medium', 'high', 'xhigh', 'max', 'ultra']).optional().describe('Reasoning effort; omit for the model default. max and ultra exist on some models only'),
    service_tier: z.enum(['default', 'fast', 'ultrafast']).optional().describe('Processing speed, separate from reasoning effort: default for standard speed, fast for priority processing, or ultrafast when supported by the model and account. Faster tiers can consume more quota or cost more; use when requested. Omit to use the session\'s Codex agents speed.'),
    cwd: z.string().optional().describe('Working folder, absolute or relative to the session folder; defaults to the session folder'),
  },
};
const OPENCODE_AGENT = {
  description: 'Start an OpenCode coding agent in the background. Returns its agent id at once; its final report arrives later as a task-notification, so do not poll or wait for it. Several can run in parallel. It runs under this tab\'s permission mode and reports its own progress.',
  shape: {
    description: z.string().describe('Short name shown in the agents panel (3-6 words)'),
    prompt: z.string().describe('The whole task: OpenCode has none of this conversation, so include the goal, files, constraints and how to verify'),
    model: z.string().optional().describe('OpenCode model id from the connected model catalog, e.g. opencode:openai/gpt-6.1-sol; omit for the account default'),
    effort: z.string().optional().describe('Variant supported by this OpenCode model; omit for the model default'),
    cwd: z.string().optional().describe('Working folder, absolute or relative to the session folder; defaults to the session folder'),
  },
};
const OPEN_SESSION = {
  description: 'Open a fresh tarcsweb tab ONLY when the user explicitly asks for a new session or sub-session, in the folder they name. Never initiate this yourself or choose a folder for them. A request for an agent or subagent is not a request for a session: use the Agent tool (or codex_agent) for that. Write a focused handoff of relevant status, decisions, constraints, files and next steps; do not copy raw messages or secrets. For each screenshot or prototype that matters, add one short sentence on what it shows and what the user decided about it; the app appends the files themselves. The handoff and user instruction start its first turn immediately. With subsession false (the default) the new tab is an independent session: it gets the handoff, but joins no group and shares no group summary with this one. For a standalone session sharing a repository, the app asks about a worktree on every call. For a sub-session sharing a repository, a separate worktree is mandatory. The main session coordinates and merges results. Returns the tab id for session_message.',
  shape: {
    folder: z.string().trim().min(1).max(4096).describe('Folder explicitly named by the user'),
    instruction: z.string().trim().min(1).max(16000).describe('The user request and focus for the new session'),
    handoff: z.string().trim().min(1).max(100000).describe('Focused handoff written by this source session, never raw messages'),
    subsession: z.boolean().optional().describe('True when the user asks for a sub-session in this session’s group. Only main sessions can create children. False or omitted: an independent session with no shared group summary.'),
    worktree: z.boolean().optional().describe('Use a separate worktree. Sub-sessions sharing a repository always require one.'),
    model: z.string().trim().min(1).max(64).optional().describe(`Model for the new tab when the user asks for one; omit to keep this session's. Claude: ${MODEL_IDS.join(', ')}. Codex: "codex" for its default model, or a Codex model id.`),
    effort: z.enum(CODEX_EFFORTS as [Effort, ...Effort[]]).optional().describe('Reasoning effort for that model; omit to keep this session\'s when it fits.'),
  },
};
const CLAUDE_MESSAGE = {
  description: 'Send a follow-up to a Claude agent started with claude_agent. A running agent gets it after its current step; a finished one starts a new turn and reports again when done.',
  shape: { agent_id: z.string().describe('The id claude_agent returned'), message: z.string() },
};
const CODEX_MESSAGE = {
  description: 'Send a follow-up to a Codex agent started with codex_agent. A running agent gets it mid-turn; a finished one starts a new turn and reports again when done.',
  shape: { agent_id: z.string().describe('The id codex_agent returned'), message: z.string() },
};
const OPENCODE_MESSAGE = {
  description: 'Send a follow-up to an OpenCode agent started with opencode_agent. A running agent queues it; a finished one starts a new turn and reports again when done.',
  shape: { agent_id: z.string().describe('The id opencode_agent returned'), message: z.string() },
};
const SESSION_MESSAGE = {
  description: 'Send a follow-up to an open tarcsweb tab by the id returned by open_session. Use to coordinate the work the user asked to move. Busy tabs queue it; idle tabs start a turn. This addresses tabs, not subagents.',
  shape: { session_id: z.string().min(1).max(200), message: z.string().trim().min(1).max(100000) },
};

const MANAGE_SHAPE = {
  action: z.enum(['list', 'close', 'archive', 'unarchive', 'delete']),
  session_id: z.string().trim().min(1).max(200).optional().describe('An id from list; every action but list'),
  worktree: z.boolean().optional().describe('delete only: also remove the git worktree tarcsweb made for it (its branch stays; kept if it has uncommitted changes)'),
  limit: z.number().int().min(1).max(200).optional().describe('list only: how many saved sessions, newest first (default 30)'),
};

const SENT_IMAGES_MAX = 5;
// Under the 7 MB of base64 an image upload may carry.
const SENT_IMAGE_BYTES = 5_000_000;
const SENT_IMAGES = z.array(z.string().trim().min(1).max(4096)).max(SENT_IMAGES_MAX).optional()
  .describe(`Absolute paths of up to ${SENT_IMAGES_MAX} local image files (png, jpg, gif, webp) to attach. The session receives them as real images, as when the user attaches them; use this instead of writing a path in the text`);

// Local images as the uploads a user's message carries, so the target gets them as attachments on either provider.
async function sentImages(paths: string[] = []): Promise<Upload[]> {
  return Promise.all(paths.map(async (path) => {
    // Read once: the bytes that pass the image check are the bytes sent.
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
function commanderTools(sessions: SessionBroker, commander: NonNullable<SessionBroker['commander']>, approve: boolean) {
  return [
    tool('commander_log',
      'Read or maintain short decisions and pointers to sessions, never transcripts. Read returns newest entries first. append requires text; session_id optionally names the session holding the detail. close, reopen and remove require an entry id from read. Confirm any current session state with session_overview or session_read in the same turn.',
      {
        action: z.enum(['read', 'append', 'close', 'reopen', 'remove']),
        query: z.string().optional().describe('Read: case-insensitive substring in text or session name'),
        session_id: z.string().trim().min(1).max(200).optional(),
        open_only: z.boolean().optional(),
        limit: z.number().int().min(1).max(200).optional().describe('Read: maximum entries, default 30'),
        text: z.string().trim().min(1).max(600).optional().describe('Append: one short entry, at most 600 characters'),
        open: z.boolean().optional().describe('Append: pending decision or follow-up, default false'),
        id: z.string().optional().describe('Entry id to close, reopen or remove'),
      },
      async (args) => commander.log(args).then(said, failed), LOAD),
    tool('session_overview',
      'Summarize every other open and parked session by repository, preserving session counts and BUSY evidence before row detail. Rows show id, name, folder, provider, state, group role, worktree, background agents or processes, last activity and latest reply. Working sessions come first, then sessions needing the user, background work, idle and parked. Omitted rows have instructions: pass the exact repository or folder path as repo and page through its rows. Without repo, page selects repository summaries if those alone exceed the reply cap; follow every summary page before deciding where work goes. Call before answering about sessions; it reads live state, not memory.',
      {
        repo: z.string().min(1).optional().describe('Exact repository or non-git folder path from the overview; expands its session rows'),
        page: z.number().int().min(1).optional().describe('Page number, default 1; with repo pages its rows, otherwise repository summaries'),
      },
      async ({ repo, page }) => commander.overview(repo, page).then(said, failed), LOAD),
    tool('session_read',
      'Read one session by id. Without before it returns a digest: state, the pending ask with the tool and command it wants, the last user message, the last reply, the most recent steps and its subagents with status and task. With before (a cursor a previous reply gave) it returns one bounded page of older transcript events, oldest first, and says whether more exist. A parked Claude session reads a saved transcript snapshot on demand without waking it or starting a CLI or turn; live asks and subagent status are unavailable. Its first read indexes the snapshot; later pages use bounded disk reads. A parked Codex session reads its saved rollout the same way when one exists; without one it returns saved tab information only. Every reply is capped in size.',
      {
        session_id: z.string().trim().min(1).max(200).describe('An id from session_overview'),
        // Signed: events before a resume point have sequences at and below zero.
        before: z.number().int().optional().describe('Cursor from a previous session_read reply: returns the page of transcript events older than it'),
      },
      async (args) => commander.read(args.session_id, args.before).then(said, failed), LOAD),
    tool('open_session',
      'Open a new tarcsweb session (a tab with its own agent) in a folder and start it on a task. Use it when work needs a session that no open one covers. You may open one session directly when the user\'s request needs it; before opening two or more, show the user the plan (folder, task and model for each) and wait for their ok. Write a focused handoff: the goal, relevant status, decisions, constraints, files and next steps, without raw messages or secrets. The handoff and instruction start its first turn immediately. Images the session must see go in images, which attaches them to that first message. Set parent to a session id when the user wants work organised inside that session; the new tab is its sub-session and sharing a repository requires a worktree. Without parent, it is independent and the app asks about a worktree when its repository already has a session. Returns the tab id for session_message and session_read.',
      {
        folder: z.string().trim().min(1).max(4096).describe('The project folder the session works in'),
        instruction: z.string().trim().min(1).max(16000).describe('The task for the new session'),
        handoff: z.string().trim().min(1).max(100000).describe('Focused handoff you write for it, never raw messages'),
        parent: z.string().trim().min(1).max(200).optional().describe('Parent session id from session_overview when the user wants work organised inside that session; omit for an independent session. Its settings are the defaults.'),
        model: z.string().trim().min(1).max(64).optional().describe(`Model for the new tab; omit to use the parent's model, or yours without parent. Claude: ${MODEL_IDS.join(', ')}. Codex: "codex" for its default model, or a Codex model id.`),
        effort: z.enum(CODEX_EFFORTS as [Effort, ...Effort[]]).optional().describe('Reasoning effort; omit to keep the parent default, or yours without parent, when it fits.'),
        images: SENT_IMAGES,
      },
      async ({ images, ...args }, extra) => sentImages(images).then((files) => sessions.open({ ...args, files }, callOf(extra).signal)).then(said, failed), LOAD),
    tool('session_message',
      'Submit a message to another session by id, open or parked. Use it to hand work to the session that owns a repository, to redirect it, or to ask it for a status that session_read does not show. The session sees it as coming from the commander. The receipt confirms acceptance, not delivery: a busy Claude session queues it, Codex may steer its running turn or start a new one, and preparation, handoff or compaction may hold it. A parked session loads to start a turn. Later delivery failures appear in the target tab. To pass on images (the user\'s attachments, a screenshot on disk), give their paths in images. When the target is a sub-session, the app also notes the message in its group\'s shared summary. This addresses sessions, not their subagents: to redirect a subagent, message the session that owns it.',
      { ...SESSION_MESSAGE.shape, images: SENT_IMAGES },
      async (args) => sentImages(args.images).then((files) => sessions.message(args.session_id, args.message, undefined, files)).then(said, failed), LOAD),
    tool('manage_session',
      'Close, archive, unarchive or delete sessions and sub-sessions. list shows open tabs (state, group role, worktree) and recent saved sessions (archived flag) with their ids; use it for sessions that are not open. close closes an open tab; its conversation stays saved. archive closes it if open and hides it from the session list; unarchive shows it again. delete removes the conversation for good: the app asks the user in a card and deletes only if they confirm. A busy session is refused, and you cannot close, archive or delete yourself.',
      MANAGE_SHAPE,
      async (args, extra) => sessions.manage(args, callOf(extra).signal).then(said, failed), LOAD),
    ...(approve ? [tool('permission_answer',
      'Answer a permission ask waiting in another session, for the user, while auto-approve is on. Use it only in the turn an auto-approve message from the app starts, for the asks it lists. allow or deny settles the ask in that session as the user\'s buttons do, once, never as "always allow"; leave hands it back to the user with your reason on its pin. Refused when auto-approve is off, when the ask was not handed to you in this turn, when it is no longer waiting, when the app\'s checker holds it, and from a subagent.',
      {
        session_id: z.string().trim().min(1).max(200).describe('The session_id the auto-approve message gave'),
        ask_id: z.string().trim().min(1).max(400).describe('The ask_id the auto-approve message gave'),
        decision: z.enum(['allow', 'deny', 'leave']),
        reason: z.string().trim().min(1).max(300).describe('One short sentence the user reads on the record line or the pin'),
      },
      async (args, extra) => commander.answer(args.session_id, args.ask_id, args.decision, args.reason, callOf(extra).id).then(said, failed), LOAD)] : []),
  ];
}

function claudeTools(claude: ClaudeBroker) {
  const run = (f: () => Promise<string>) => f().then(said, failed);
  return [
    tool('claude_agent', CLAUDE_AGENT.description, CLAUDE_AGENT.shape, async (args, extra) => run(() => claude.start(args, callOf(extra).id)), LOAD),
    tool(
      'claude_message', CLAUDE_MESSAGE.description, CLAUDE_MESSAGE.shape,
      async (args) => run(() => claude.message(args.agent_id, args.message)),
      LOAD,
    ),
    tool(
      'claude_stop',
      'Stop a Claude agent started with claude_agent.',
      { agent_id: z.string().describe('The id claude_agent returned') },
      async (args) => run(() => claude.stop(args.agent_id)),
      LOAD,
    ),
  ];
}

function codexAgentTools(codex: CodexBroker) {
  return [
    tool(
      'codex_agent', CODEX_AGENT.description, CODEX_AGENT.shape,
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
      'codex_message', CODEX_MESSAGE.description, CODEX_MESSAGE.shape,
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
      'Stop a Codex agent started with codex_agent and close its thread.',
      { agent_id: z.string().describe('The id codex_agent returned') },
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
  return [
    tool('opencode_agent', OPENCODE_AGENT.description, OPENCODE_AGENT.shape,
      async (args, extra) => opencode.start(args, callOf(extra).id).then(said, failed), LOAD),
    tool('opencode_message', OPENCODE_MESSAGE.description, OPENCODE_MESSAGE.shape,
      async (args) => opencode.message(args.agent_id, args.message).then(said, failed), LOAD),
    tool('opencode_stop', 'Stop an OpenCode agent started with opencode_agent.',
      { agent_id: z.string().describe('The id opencode_agent returned') },
      async (args) => opencode.stop(args.agent_id).then(said, failed), LOAD),
  ];
}

// A voice call's backing agent: the subagent and session tools, and the call's own; nothing that draws in the tab.
// The brokers given here only reach agents this call started.
export function callServer({ codex, claude, sessions }: { codex: CodexBroker; claude?: ClaudeBroker; sessions: SessionBroker }, own: SdkMcpToolDefinition<any>[]) {
  return createSdkMcpServer({
    name: 'app', version: '1.0.0', alwaysLoad: true, tools: [
      ...codexAgentTools(codex),
      ...(claude ? claudeTools(claude) : []),
      ...(sessions.commander ? commanderTools(sessions, sessions.commander, false) : [
        tool('open_session', OPEN_SESSION.description, OPEN_SESSION.shape, async (args, extra) => sessions.open(args, callOf(extra).signal).then(said, failed), LOAD),
        tool('session_message', SESSION_MESSAGE.description, SESSION_MESSAGE.shape, async (args) => sessions.message(args.session_id, args.message).then(said, failed), LOAD),
      ]),
      ...own,
    ],
  });
}

// The app's MCP server ("app"): in-process for Claude, over HTTP for Codex, which leaves out tools it has natively (omit).
// The web UI renders the visuals' inputs, so their handlers only acknowledge.
export function appServer({ round, upload, prototype, checklist, open, codex, claude, opencode, sessions, browserChoice, commands, protoChecks = new Map(), visualMode, code, link }: Brokers, omit: string[] = []) {
  return createSdkMcpServer({
    name: 'app',
    version: '1.0.0',
    alwaysLoad: true,
    tools: ([
      ...(link ? linkTools(link) : []),
      ...(sessions?.commander ? commanderTools(sessions, sessions.commander, true) : sessions ? [
        tool('open_session', OPEN_SESSION.description, OPEN_SESSION.shape, async (args, extra) => sessions.open(args, callOf(extra).signal).then(said, failed), LOAD),
        tool('group_summary',
          'Read the shared group summary (never other transcripts), or append a short decision. Main sessions write the high-level summary; children append decisions. On completing the assigned task, append a short report with report=true: it reaches the main session only while that tab is open. The user reads the summary too: write Markdown with one sentence for the outcome, then short bullets (files and why, what was verified, what is left), never one dense paragraph.',
          { text: z.string().trim().min(1).max(16000).optional(), report: z.boolean().optional() },
          async (args) => sessions.summary(args.text, args.report).then(said, failed), LOAD),
        tool('session_message', SESSION_MESSAGE.description, SESSION_MESSAGE.shape, async (args) => sessions.message(args.session_id, args.message).then(said, failed), LOAD),
        tool('manage_session',
          "Close, archive, unarchive or delete tarcsweb sessions and sub-sessions, as the user does from the dock and the session list. Use ONLY when the user asks for that action on sessions they named; never tidy up on your own. list shows open tabs (state, group role, worktree) and recent saved sessions (archived flag) with their ids. close closes an open tab; its conversation stays saved. archive closes it if open and hides it from the session list; unarchive shows it again. delete removes the conversation for good: the app asks the user in a card and deletes only if they confirm. You cannot close, archive or delete your own session, or a busy one.",
          MANAGE_SHAPE,
          async (args, extra) => sessions.manage(args, callOf(extra).signal).then(said, failed), LOAD),
      ] : []),
      tool(
        'show_chart',
        'Show a chart in the conversation. Use for comparing numbers: bar (categories), line or area (a trend over labels), stat (a few headline numbers). labels name each point; each series has one value per label.',
        {
          type: z.enum(['bar', 'line', 'area', 'stat']),
          title: z.string().describe('Short title shown above the chart'),
          unit: z.string().optional().describe('Unit of the values, e.g. "s", "%", "ms"'),
          labels: z.array(z.string()).describe('One label per point or bar'),
          series: z.array(z.object({ name: z.string().optional(), values: z.array(z.number()) })).min(1).describe(`1-${CHART_MAX.series} series; more are cut`),
        },
        shown('chart', chartCuts),
        LOAD,
      ),
      tool(
        'show_table',
        'Show a table in the conversation. Use for facts that fit rows and columns. Cells are plain text; cells reading passed, failed or skipped get a status pill.',
        {
          title: z.string().describe('Short title shown above the table'),
          note: z.string().optional().describe('Short note on the right of the title, e.g. "46 tests · 3.2s"'),
          columns: z.array(z.string()),
          rows: z.array(z.array(z.union([z.string(), z.number(), z.boolean(), z.null()]))),
          align: z.array(z.enum(['left', 'right', 'center'])).optional().describe('Per column; numbers align right by default'),
        },
        shown('table', tableCuts),
        LOAD,
      ),
      tool(
        'show_plan',
        'Show a step list with progress. Use for a plan of several steps; call it again with updated statuses as work moves on.',
        {
          title: z.string().optional(),
          steps: z.array(z.object({ text: z.string(), status: z.enum(['todo', 'doing', 'done']) })).min(1),
        },
        shown('plan', planCuts),
        LOAD,
      ),
      tool(
        'ask_round',
        'Ask the user 1-5 questions in one card and wait until they submit it. Use it only when you are blocked on a choice that is the user\'s, after the prose that explains it; never to ask permission for a fix you just recommended, and never right after the user explained something or asked whether you understood; the user never sees your thinking, so the explanation and any answer they asked for go in that prose, not in setup. Each answer is an option, a note, both, or unanswered; ask unanswered ones again in a later turn if they still matter, never decide them yourself. A text, number or path question takes one typed value and no options: an open answer, a name, a URL, a number; put your own answer in suggested when you have one.',
        {
          title: z.string().optional().describe('Short title of the round'),
          questions: z.array(z.object({
            title: z.string().describe('The question, short'),
            kind: z.enum(['choice', 'text', 'number', 'path']).optional().describe('choice (default) picks one of 2-4 options; text, number and path take one typed value'),
            setup: z.string().optional().describe('The situation that forces the decision, short'),
            options: z.array(z.object({ label: z.string(), description: z.string().optional() })).max(4).optional().describe('2-4 options; choice questions only'),
            placeholder: z.string().optional().describe('Hint inside the input of a text, number or path question'),
            suggested: z.string().optional().describe('Your suggested answer to a text, number or path question; shown with a button that fills it in, never prefilled. why explains it'),
            recommended: z.number().int().min(0).optional().describe('0-based index of the option you recommend; shown highlighted, never preselected'),
            why: z.string().optional().describe('One or two sentences on the recommended pick'),
          })).min(1).max(5),
        },
        async (args, extra) => {
          const bad = args.questions.findIndex((q) => roundKindOf(q.kind) === 'choice' && (q.options?.length ?? 0) < 2);
          if (bad >= 0) return failed(`Question ${bad + 1} is a choice question and needs 2-4 options; for one typed value set kind to text, number or path.`);
          // Typed questions carry no options, so the session's answer check allows only option null for them.
          const input = { ...args, questions: args.questions.map((q) => ({ ...q, options: roundKindOf(q.kind) === 'choice' ? q.options ?? [] : [] })) };
          const x = callOf(extra);
          const sent = await round(input, x.signal, x.id);
          if (sent === null) return NO_ANSWER;
          if (sent.picks.every((p) => p.option === null && !p.note.trim()) && !sent.extra.trim()) return said(SKIPPED);
          return { content: [{ type: 'text' as const, text: roundText(input, sent.picks, sent.extra) }] };
        },
        LOAD,
      ),
      tool(
        'ask_predict',
        'Teach by prediction: show a static picture of a situation above ONE question and wait for the user\'s answer. The picture shows the moment BEFORE the outcome and never the answer itself, not even a hint of it. It is static, drawn like a render_ui picture (same canvas, base style and theme variables): no animation, no controls. One question per call: give 2-4 options to pick from, or none for a free-text answer. '
          + 'After the user answers, judge the answer yourself. Reveal the outcome (for example an animation with render_ui) only when the answer is right or after 2-3 failed tries; otherwise ask a narrower question with a new call.',
        {
          title: z.string().optional().describe('Short title of the card'),
          question: z.string().min(1).describe('The question, short, e.g. what happens next?'),
          html: z.string().min(1).describe('The static picture of the situation before the outcome: a fragment or a full document, as for render_ui'),
          width: z.number().optional().describe('Canvas width in px, 320-1800 (default 960)'),
          rows: z.number().optional().describe(`Height in rows of 19 px, 4-${VISUAL_ROWS_MAX} (default 20); nothing scrolls`),
          options: z.array(z.object({ label: z.string(), description: z.string().optional() })).min(2).max(4).optional().describe('2-4 options to pick from; leave out for a free-text answer'),
          setup: z.string().optional().describe('One short line of context above the question'),
        },
        async (args, extra) => {
          // Same answer path as ask_round: a one-question round, typed when it has no options.
          const input = { title: args.title, questions: [{ title: args.question, options: args.options ?? [], kind: args.options ? 'choice' : 'text' }] };
          const x = callOf(extra);
          const sent = await round(input, x.signal, x.id, APP_TOOLS.predict);
          if (sent === null) return NO_ANSWER;
          if (sent.picks.every((p) => p.option === null && !p.note.trim()) && !sent.extra.trim()) return said(SKIPPED);
          return said(roundText(input, sent.picks, sent.extra));
        },
        LOAD,
      ),
      tool(
        'ask_prototype',
        'Show an HTML prototype in a live card and wait until the user tunes or reacts to it and clicks Send; returns the values they set. Every input, select and textarea with a name attribute comes back (range and number as numbers, checkbox as true/false, radio as the checked value, others as text). For anything else, such as a drag path, call window.proto.set(key, value) from the page with a JSON value. Start every control at your own best guess. The canvas is width px by rows x 19 px, and unlike a render_ui picture the page scrolls: rows is only the visible height, so build a full page or screen at its real length with its real amount of content. The user can also pin comments to elements of the page; they come back with a CSS selector for each element.\n\n'
          + 'For 2-4 directions, pass variants instead of html: tabs show one page at a time at its own width; the user picks one. Values return prefixed with its label ("Quiet.speed"). Explore distinct positions on layout, density, personality, motion or interaction axes. Color/copy changes alone count as one direction; replace duplicates. Each must fully work with realistic product copy, names and numbers, no lorem ipsum or dead controls. Show real-size surroundings: toast over page, card among siblings, button in form. If directions converge, cut one and say so; two distinct directions beat three padded ones. Before the card, give one prose line per variant in the same turn: when to choose it and its cost. Another round after a pick diverges around that direction.\n\n'
          + 'An approved prototype settles structure, copy and tuned values, never the finish. In a project with its own UI, pass its built CSS in styles and imitate its custom controls; name any raw control you keep in placeholders, so the user does not approve a look nobody will ship.\n\n'
          + 'Without styles the page follows the app\'s light or dark theme: paint it with the base style\'s CSS variables (--bg, --ink, --muted, --faint, --line, --tint, --accent, --bad), never a hardcoded color, SVG fills and strokes included, and put --bg text on an --ink or --accent fill; the check PNG shows the dark theme. With styles the page keeps the project\'s own look on a light base, and the variables are still there. A page or screen of a product that has its own identity is a styles job even when the project ships no built CSS: write its tokens, fonts and logo colors to a .css file, pass it in styles and build the page in that look, instead of falling back to the theme variables.\n\n'
          + 'Check before you show: a card you replace with a fixed version flashes on the user\'s screen and makes them answer twice. First call with check: true; it renders the page (each variant) in the background, returns the PNG path, the problems (console errors, failed requests, content past the right edge) and a check_id, and shows no card. Read the PNG, fix, check again until it is right, then call once without check and without html or variants, passing from_check set to that check_id: the pages are not written twice, and the other params default to the checked call\'s values.\n\n'
          + 'Effort follows intent: a prototype the user wants to see as they imagine it is a fidelity job, so match it closely and take the time it needs; never simplify it just to finish sooner. Build the variants and states asked for, not extra ones, and load only the skills the request names. Within them hold nothing back: a page or screen carries its real identity (logo, type, color), a realistic amount of content, and the motion and visuals the request describes; a wireframe is not a prototype. '
          + 'Never show a page with a defect you already know about: fix it and check again, as many rounds as it takes, until it matches what was asked.\n\n'
          + 'For a full page or screen, write it to an .html file and pass path instead of html (per variant too): the file is read each time the page is drawn, so a fix is a small edit to the file and a new check, not the whole page sent again. Inside such a file, name other local files by absolute file:// URL; relative URLs do not load.',
        {
          html: z.string().optional().describe('A fragment or a full document, as for render_ui: inline <style>/<script>, CDN scripts and file:// URLs work. Required unless path, variants or from_check is given'),
          path: z.string().optional().describe('Absolute path of an .html file holding the page, in place of html'),
          from_check: z.string().optional().describe('The check_id of an earlier check: true call: shows its pages without sending them again. Params given here override the checked ones'),
          variants: z.array(z.object({
            label: z.string().describe('Direction name shown above the variant, e.g. "Quiet", "Dense", "Playful", never "A", "B" or "Option 1"'),
            html: z.string().optional().describe('The variant\'s page, as for html'),
            path: z.string().optional().describe('Absolute path of an .html file holding the variant\'s page, in place of html'),
          })).min(2).max(PROTO_VARIANTS_MAX).optional().describe(`2-${PROTO_VARIANTS_MAX} distinct directions shown one at a time behind tabs for the user to pick one; replaces html. width is each page's width`),
          placeholders: z.string().optional().describe('One short line naming what in the prototype will not ship as drawn, e.g. "native selects and date inputs stand in for the app\'s Select and DatePicker"'),
          styles: z.array(z.string()).max(PROTO_STYLES_MAX).optional().describe('Absolute paths of the project\'s .css files (tokens, a built stylesheet), linked before the page\'s own CSS. Plain CSS only: Tailwind or Sass sources are not compiled, and relative url() fonts or images inside them do not load (absolute file:// URLs do)'),
          question: z.string().optional().describe('One short line above the frame saying what to tune or pick'),
          title: z.string().optional().describe('Short title of the card'),
          width: z.number().optional().describe('Canvas width in px, 320-1800 (default 960)'),
          rows: z.number().optional().describe(`Visible height in rows of 19 px, 4-${PROTO_ROWS_MAX} (default 20); the page itself may be longer and scrolls`),
          check: z.boolean().optional().describe('Render in the background and report the PNG, problems and a check_id without showing a card or waiting. Check first, then call once without it, passing from_check.'),
        },
        async (asked, extra) => {
          const from = asked.from_check !== undefined ? protoChecks.get(asked.from_check) : undefined;
          if (asked.from_check !== undefined && !from) return failed(`No check with check_id ${asked.from_check}; call again with html, path or variants.`);
          // The checked call's params, overridden by the ones given here; check never carries over.
          const args = from ? { ...from, ...asked, check: asked.check } : asked;
          const variants = args.variants ?? [];
          // Each page as text: its html, or the file its path names.
          const sources: string[] = [];
          for (const src of variants.length ? variants : [args]) {
            if (src.html?.trim()) sources.push(src.html);
            else if (src.path === undefined) return failed(variants.length ? 'Every variant needs a non-empty `html` string or a `path`.' : 'ask_prototype needs a non-empty `html` string, a `path`, `variants` or `from_check`.');
            else if (!protoPath(src.path)) return failed(`path takes the absolute path of an .html file: ${src.path}`);
            else {
              const text = await readFile(src.path, 'utf8').catch(() => '');
              if (!text.trim()) return failed(`No page at ${src.path}`);
              sources.push(text);
            }
          }
          if (new Set(variants.map((v) => v.label.trim())).size < variants.length) return failed('Variant labels must be unique.');
          const styles = args.styles ?? [];
          for (const p of styles) {
            if (!isAbsolute(p) || !p.toLowerCase().endsWith('.css')) return failed(`styles takes absolute paths of .css files: ${p}`);
            if (!(await stat(p).then((s) => s.isFile(), () => false))) return failed(`No such stylesheet: ${p}`);
          }
          if (args.check) {
            const page = (h: string) => renderUi({ html: withStyles(h, styles), width: args.width, rows: args.rows, title: args.title, interactive: true, check: true, light: styles.length > 0 }, 'ask_prototype');
            const checks = await Promise.all(sources.map(page));
            const id = `proto-${Date.now().toString(36)}-${randomUUID().slice(0, 8)}`;
            const { check: _, from_check: __, ...kept } = args;
            protoChecks.set(id, kept);
            if (protoChecks.size > PROTO_CHECKS_MAX) protoChecks.delete(protoChecks.keys().next().value!);
            // tools.ts reads the check_id line back, so the shown card draws these pages.
            const head = `check_id: ${id}\nTo show it, call ask_prototype once without check and without html, path or variants, passing from_check: "${id}".`;
            const pages = checks.flatMap((c, i) => [...(variants.length ? [{ type: 'text' as const, text: `Variant ${variants[i].label}:` }] : []), ...c.content]);
            return { content: [{ type: 'text' as const, text: head }, ...pages], isError: checks.some((c) => 'isError' in c) };
          }
          const x = callOf(extra);
          // The page fields as called, so the key matches the one the session takes from the tool_use input.
          const sent = await prototype({ title: asked.title ?? '', question: asked.question ?? '', html: asked.html || asked.path || '', variants: (asked.variants ?? []).map((v) => ({ html: v.html || v.path || '' })), from_check: asked.from_check }, x.signal, x.id);
          // A cancel carries the theme line too, so a reopened transcript draws the page as it was shown.
          if (sent === null) return { ...NO_ANSWER, content: [{ type: 'text' as const, text: `${ROUND_CANCELLED}\n${THEME_LINE}` }] };
          // The theme line keeps the card's page following the app's theme when the transcript is reopened.
          const themed = (text: string) => said(`${text}\n${THEME_LINE}`);
          if (!Object.keys(sent.values).length && !sent.note.trim() && !sent.variant && !sent.comments?.length) return themed(SKIPPED);
          return themed(protoText(sent));
        },
        LOAD,
      ),
      tool(
        'ask_checklist',
        'Show a checklist card and wait until the user ticks the items they want and clicks Send; returns every item marked ticked or not, plus an optional note. Use it for picks that are not mutually exclusive: what is left or next at the end of a task, a batch of cleanups or permissions (delete temp files, optional follow-ups). Work on the ticked items only. For a single-choice decision use ask_round.',
        {
          title: z.string().optional().describe('Short title of the card'),
          items: z.array(z.object({
            label: z.string().describe('The item, short'),
            note: z.string().optional().describe('One short line of detail'),
            recommended: z.boolean().optional().describe('Shown highlighted, never pre-ticked'),
          })).min(1).max(CHECKLIST_MAX).describe(`1-${CHECKLIST_MAX} items`),
        },
        async (args, extra) => {
          const x = callOf(extra);
          const sent = await checklist({ title: args.title ?? '', items: args.items }, x.signal, x.id);
          if (sent === null) return NO_ANSWER;
          if (!sent.ticked.length && !sent.note.trim()) return said(SKIPPED);
          return said(checklistText(args.items, sent.ticked, sent.note));
        },
        LOAD,
      ),
      tool(
        'visual_mode',
        'Call once before you build a render_ui picture, an ask_prototype page or a replay. It says where to build it: here in this turn, or in a background subagent so the chat stays free. It may ask the user first in a card. Follow its answer exactly. Not needed for ```ui blocks, for a call that only passes from_check, or inside a subagent that was asked to build a visual. '
          + 'Never load tarcsweb:iso-figure or anatomy on your own: offer the figure through figure: true and let the user pick.',
        {
          kind: z.enum(VISUAL_KINDS).describe('What you are about to build'),
          title: z.string().optional().describe('Its short title, shown on the card'),
          figure: z.boolean().optional().describe('true when an isometric 3D figure (tarcsweb:iso-figure) would explain the idea better: a spatial, layered or physical mechanism, or the user asked for 3D. The card then lets the user pick it for this visual. Leave it out for lists, comparisons, plain flows and component prototypes.'),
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
          if (sent.skipped) return said(SKIPPED);
          return said(visualModeText(sent.where, args.kind, sent.figure) + (sent.saveError ? `\nTell the user their choice was not saved: ${sent.saveError}` : ''));
        },
        LOAD,
      ),
      tool(
        'show_image',
        'Show a local image file in the conversation as a card the user can open full size. Use it for a picture the user should look at (a screenshot, a generated asset, a chart image). Returns only a confirmation, not the picture.',
        {
          path: z.string().describe('Absolute path of a png, jpg, gif or webp file'),
          caption: z.string().optional().describe('Short caption shown above the picture'),
        },
        async (args) => showImage(args.path),
        LOAD,
      ),
      tool(
        'browser_choice',
        "Where this session's browser work runs. background: the Browser panel's Chrome, which runs without a window and never takes the user's focus. chrome: the user's own Chrome through Claude in Chrome. ask returns the session's choice, first showing the user the choice card if they have not picked yet. Call it with ask before you drive a browser outside the browser tools, and with background or chrome when the user asks to switch.",
        { choice: z.enum(BROWSER_DEFAULTS) },
        async ({ choice }, extra) => (browserChoice
          ? browserChoice(choice, callOf(extra).signal ?? new AbortController().signal).then(said, failed)
          : failed('The browser choice is not available here.')),
        LOAD,
      ),
      tool(
        'show_url',
        'Open a web page in the Browser panel for the user to look at and use, such as a local dev server or a docs page. Nothing from the page comes back to you; to read or test a page, use the browser tools instead.',
        { url: z.string().describe('Full http or https URL, e.g. http://localhost:5173') },
        async (args) => {
          const u = pageUrl(args.url);
          if (typeof u === 'string') return failed(u);
          try {
            await open(u.href);
          } catch (e) {
            return failed(`The Browser panel could not open the page: ${e instanceof Error ? e.message : String(e)}`);
          }
          return said(`Opened ${u.href} in the Browser panel.`);
        },
        LOAD,
      ),
      tool(
        'ask_upload',
        `Ask the user for files in a card with a drop zone and a file picker, and wait until they send or cancel. Takes images, PDFs and text files, up to ${ASK_UPLOAD_MAX}. Returns the absolute paths where the files were saved, with their names and sizes; read them from there. Use it when you need a file the user has (a screenshot, a log, a document), not for typed values.`,
        {
          prompt: z.string().describe('What you need and why, shown on the card'),
          accept: z.array(z.string()).max(20).optional().describe('Allowed types: extensions like ".png" or MIME patterns like "image/*"; omit to take any image, PDF or text file'),
        },
        async (args, extra) => askUpload(upload, args, extra),
        LOAD,
      ),
      ...codexAgentTools(codex),
      ...(opencode ? opencodeAgentTools(opencode) : []),
      tool(
        'generate_image',
        'Generate raster images (illustrations, photos, mockups, icons, textures) with Codex\'s built-in image model, or edit/restyle local images given as references. Returns at once and runs in the background (usually 30-90s) while the chat shows progress and then the images; a task-notification brings the saved paths when it ends, so do not poll or wait for it. With look: true, Read those paths to see the images. Never overwrites a file. Each call spends the user\'s Codex image quota: one call per requested deliverable, no silent retries or variants.',
        {
          prompt: z.string().describe('The full image brief: subject, composition, style, palette, any exact text. With references, name them Image 1, Image 2… in the order given and say what each is for'),
          filename: z.string().optional().describe('File name for the result, e.g. "hero-banner.png"; defaults to one made from the prompt. A taken name gets -2, -3…'),
          output_dir: z.string().optional().describe('Folder to save into, absolute or relative to the session folder; defaults to "AI Images" on the user\'s desktop'),
          reference_images: z.array(z.string()).optional().describe('Absolute paths of local images to edit or use as references, in order'),
          count: z.number().int().min(1).max(IMAGE_COUNT_MAX).optional().describe('How many images to make (default 1); only when the user asked for several'),
          look: z.boolean().optional().describe('The task-notification asks you to Read the saved pictures, to check or describe them (default false: paths only, the user still sees them)'),
        },
        async ({ look, ...args }, extra) => codex.image(args, callOf(extra).id, look === true).then(said, failed),
        LOAD,
      ),
      tool(
        'browser_record',
        "Record a video of the Browser panel's active tab: the panel's own Chrome, where Playwright (panel) and Chrome DevTools (panel) run, and Claude in Chrome too when the session uses Background. With My Chrome, Claude in Chrome acts in the user's own Chrome, which this does not record. action start begins (the browser starts if needed); drive the page, then action stop saves the video and returns its path and length, and the user sees it in the chat. One recording at a time, up to 15 minutes; it follows tab switches and shows your mouse pointer and clicks.",
        {
          action: z.enum(['start', 'stop']),
          title: z.string().optional().describe('Short name for the file, e.g. "checkout flow"; start only'),
        },
        async (args, extra) => {
          try {
            // A start is a browser call like any other: the session's first one asks where browser work runs.
            if (args.action === 'start') {
              if (!browserChoice) return failed('Recording is not available here.');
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
        "Manage the buttons in the user's project commands card (the pill beside the message box) for this session's folder. list shows every command with its id. add suggests a new button: a dev server or watcher (kind service) or a one-shot chore such as seeding or resetting a database (kind action). update changes a shortcut you or another agent added; remove deletes one. Added and updated buttons wait as suggestions until the user accepts them, and nothing runs until they click. Add one when the user asks for a shortcut, or when they will clearly run the same command again. Set destructive for anything that deletes data.",
        {
          action: z.enum(['list', 'add', 'update', 'remove']),
          id: z.string().max(200).optional().describe('From list; update and remove only'),
          label: z.string().max(60).optional().describe('Short button name, e.g. "Seed database"'),
          command: z.string().max(2000).optional().describe('The exact shell command'),
          cwd: z.string().max(4096).optional().describe('Folder to run it in, relative to the session folder; omit for the folder itself'),
          kind: z.enum(['service', 'action']).optional().describe('service: long-running (dev server, watcher); action: runs once and exits'),
          destructive: z.boolean().optional().describe('True when it deletes or resets data; the button then asks before every run'),
        },
        async (args) => commands(args).then(said, failed),
        LOAD,
      )] : []),
      ...(code ? [tool(CODE_TOOL_NAME, CODE_DESCRIPTION,
        {
          code: z.string().min(1).max(100_000).describe('The body of an async function; use await and return'),
          description: z.string().max(200).optional().describe('What the program does in 5-10 words; shown to the user'),
          timeout: z.number().int().min(1000).max(600_000).optional().describe('Overall limit in ms, permission waits included; default and max 600000'),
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
