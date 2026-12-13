import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { isAbsolute } from 'node:path';
import { pathToFileURL } from 'node:url';
import type {
  Align, AskedFile, ChartSpec, ChartType, ChecklistAnswer, ChecklistSpec, ChoiceSpec, DiffDetail, DiffLine, PlanSpec, PracticeClosing, PracticeMark, ProtoAnswer, ProtoComment, RichDetail, RoundKind, RoundPick, RoundSpec,
  ServerEvent, StepStatus, TableSpec,
} from './protocol.ts';
import { CHECKLIST_MAX, PROTO_VARIANTS_MAX } from './protocol.ts';
import { displayPath, failBrief, oneLine } from './text.ts';
import { tr } from './i18n.ts';
import { say } from './modelText.ts';
import { imageUrl, isSessionMedia, localImageUrl, localUrl, localUrls } from './files.ts';

export const PROGRESS_TOOL = 'mcp__agents-panel__progress';
export const VISUAL_TOOL = 'mcp__visual__render_ui';
export const REPLAY_TOOL = 'mcp__replay__open';
export const APP_TOOLS = {
  chart: 'mcp__app__show_chart',
  table: 'mcp__app__show_table',
  plan: 'mcp__app__show_plan',
  round: 'mcp__app__ask_round',
  image: 'mcp__app__show_image',
  url: 'mcp__app__show_url',
  upload: 'mcp__app__ask_upload',
  prototype: 'mcp__app__ask_prototype',
  checklist: 'mcp__app__ask_checklist',
  predict: 'mcp__app__ask_predict',
} as const;
// A removed tool that old transcripts still call; its card still draws from them.
export const LEGACY_CHOICE = 'mcp__app__ask_choice';
// The app server's tools that run on Codex; codex_agent rows read as an agent spawn, generate_image as an image card.
export const CODEX_TOOLS = {
  agent: 'mcp__app__codex_agent', message: 'mcp__app__codex_message', stop: 'mcp__app__codex_stop', image: 'mcp__app__generate_image',
} as const;
// Records the Browser panel; its stop result names the saved video, which the conversation shows.
export const BROWSER_RECORD = 'mcp__app__browser_record';
// Sets or asks where this session's browser work runs.
export const BROWSER_CHOICE = 'mcp__app__browser_choice';
// Says where the next visual is built; its card is pushed by the session (Asks.visualMode), so the call itself draws no row.
export const VISUAL_MODE = 'mcp__app__visual_mode';
// Code Mode's program runner; its inner calls draw their own rows.
export const CODE_TOOL = 'mcp__app__code';
// Practice mode (session/practice.ts). open and offer draw rows; item, wait and close never do, since item's input holds the key.
export const PRACTICE_TOOLS = {
  offer: 'mcp__app__practice_offer', open: 'mcp__app__practice_open', item: 'mcp__app__practice_item', wait: 'mcp__app__practice_wait',
  close: 'mcp__app__practice_close', profile: 'mcp__app__learning_profile',
} as const;
// browser_record's line the conversation reads back: "Saved video: <path> (1280x860, 12.4 s)".
export const VIDEO_SAVED = /^Saved video: (\/.+?) \((\d+)x(\d+), ([\d.]+) s\)$/m;
// The app server's Claude subagent tools, offered on Codex tabs only.
export const CLAUDE_TOOLS = { agent: 'mcp__app__claude_agent', message: 'mcp__app__claude_message', stop: 'mcp__app__claude_stop' } as const;
export const OPENCODE_TOOLS = { agent: 'mcp__app__opencode_agent', message: 'mcp__app__opencode_message', stop: 'mcp__app__opencode_stop' } as const;
// show_url opens the Browser panel and draws nothing, so it stays a plain row.
const RICH = new Set<string>([VISUAL_TOOL, REPLAY_TOOL, CODEX_TOOLS.image, LEGACY_CHOICE, PRACTICE_TOOLS.offer, PRACTICE_TOOLS.open, ...Object.values(APP_TOOLS).filter((n) => n !== APP_TOOLS.url)]);
// generate_image's result lines the card reads back: "Generated 2 images in 41s." and "Saved: <path> (1254x1254)".
const IMAGE_TOOK = /^Generated \d+ images? in (\d+)s\./m;
const IMAGE_SAVED = /^Saved: (\/.+?)(?: \((\d+)x(\d+)\))?$/gm;
// generate_image answers at once with this line; its card waits for the job's task-notification instead.
export const IMAGE_STARTED = 'Started generating in the background.';
// A task-notification's parts, for a generate_image job read back as its call's late result.
const NOTE_TOOL = /<tool-use-id>([^<]+)<\/tool-use-id>/;
const NOTE_STATUS = /<status>([^<]+)<\/status>/;
const NOTE_RESULT = /<result>\n?([\s\S]*?)\n?<\/result>/;
// The summary codex/images.ts gives every generate_image job's note.
export const IMAGE_NOTE = /<summary>Image generation "/;
// render_ui's and ask_prototype's check results name the check a later call shows with from_check.
const CHECK_ID = /^check_id: (\S+)$/m;
export const checkIdOf = (text: string) => CHECK_ID.exec(text)?.[1];
export const BUILDERS = new Set<string>([VISUAL_TOOL, APP_TOOLS.prototype]);
// Their results carry this line once the page was made with the theme tokens; the visual mod writes it too.
// It lives in the transcript, so a reopened page still knows to follow the app's theme while older ones stay light.
export const THEME_LINE = 'theme: auto';
// Read only where the tool writes it, never from a title or diagnostics the page controls: render_ui's header right
// after duration_ms (before the title), and the last line of an ask_prototype answer.
const VISUAL_THEMED = /^[^\n]*\n(?:(?:check_)?id: \S+\n)?cells: \S+\npx: \S+\nduration_ms: \d+\ntheme: auto\b/;
const PROTO_THEMED = /\ntheme: auto$/;
// show_image's and ask_upload's result lines the cards read back.
const IMAGE_SHOWN = /^Shown (image|video|pdf|audio): ((?:\/|[a-z]:[\\/]|\\\\).+?)(?: \((\d+)x(\d+)\))?(?: \| stored: ("(?:[^"\\]|\\.)*"))?$/gim;
const FILE_SAVED = /^File \d+: (\/\S+) \((.*), (\d+) bytes\)$/gm;
const RASTER_PATH = /\.(png|jpe?g|gif|webp)$/i;
// Inputs worth streaming: these build up on screen while the model writes them; visuals and prototypes show a building card.
export const STREAMED = new Set<string>([APP_TOOLS.chart, APP_TOOLS.table, APP_TOOLS.plan, VISUAL_TOOL, APP_TOOLS.prototype]);
export const EDIT_TOOLS = /^(Edit|MultiEdit|Write|NotebookEdit)$/;

const DIFF_MAX = 400;
const LINE_MAX = 400;
const CONTEXT = 2;

type Obj = Record<string, unknown>;
const str = (v: unknown) => (typeof v === 'string' ? v : '');
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const obj = (v: unknown): Obj => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Obj) : {});
const clamp = (v: unknown, min: number, max: number, fallback: number) => {
  const n = typeof v === 'number' && Number.isFinite(v) ? Math.round(v) : fallback;
  return Math.min(max, Math.max(min, n));
};
// How ask_choice reported a typed answer instead of a picked option.
const OWN_WORDS = 'The user answered in their own words: ';

// ask_round's handler finds its tool_use by the question titles, ask_upload's by its prompt, ask_prototype's by its page, ask_checklist's by its labels.
export const roundKey = (input: unknown) => arr(obj(input).questions).map((q) => str(obj(q).title)).join('\n');
// ask_predict's one question is its round's only title, so this equals roundKey of the round its handler builds.
export const predictKey = (input: unknown) => str(obj(input).question);
export const uploadKey = (input: unknown) => str(obj(input).prompt);
// A page is its html, or the path of the file that holds it.
const protoSource = (o: Obj) => str(o.html) || str(o.path);
export const protoKey = (input: unknown) =>
  [str(obj(input).title), str(obj(input).question), protoSource(obj(input)), ...arr(obj(input).variants).map((v) => protoSource(obj(v))), str(obj(input).from_check)].join('\n');
export const checklistKey = (input: unknown) => [str(obj(input).title), ...arr(obj(input).items).map((x) => str(obj(x).label))].join('\n');

// ask_upload's accept, lowercased: "png" becomes ".png"; at most 20 patterns.
export const acceptOf = (v: unknown) =>
  arr(v).flatMap((p) => {
    const s = str(p).trim().toLowerCase();
    return s && s.length <= 100 ? [s.includes('/') || s.startsWith('.') ? s : `.${s}`] : [];
  }).slice(0, 20);

// What ask_upload returns to the model, one line per saved file; the card reads it back with FILE_SAVED.
export const uploadText = (files: AskedFile[]) =>
  [say(`The user sent ${files.length} file${files.length > 1 ? 's' : ''}, saved at:`, files.length > 1 ? `O usuário enviou ${files.length} arquivos, salvos em:` : 'O usuário enviou 1 arquivo, salvo em:'), ...files.map((f, i) => `File ${i + 1}: ${f.path} (${oneLine(f.name, 200)}, ${f.bytes} bytes)`)].join('\n');

// Questions without kind (older calls and transcripts) are choice questions.
const ROUND_KINDS: RoundKind[] = ['choice', 'text', 'number', 'path'];
export const roundKindOf = (k: unknown): RoundKind => (ROUND_KINDS.includes(k as RoundKind) ? (k as RoundKind) : 'choice');

type RoundInput = { questions: { title: string; options: { label: string }[]; kind?: string }[] };
const unanswered = () => say('unanswered — ask again in a later turn if it still matters', 'sem resposta — pergunte de novo em um turno futuro se ainda importar');
// Only a free message came back: the model used to answer it in thinking and reopen the same card.
const roundTalk = () => say('No question was answered: the user wrote a message instead. Treat it as a chat message: answer it in prose and end your turn. Do not call ask_round or ask_predict again in this turn.',
  'Nenhuma pergunta foi respondida: o usuário escreveu uma mensagem. Trate-a como uma mensagem de chat: responda em prosa e termine o turno. Não chame ask_round nem ask_predict de novo neste turno.');
// Saved answers are in the language of their time, so both are read back.
const ROUND_LINE = /^Q(\d+) .*?: (?:(?:option|opção) (\d+) ".*?"(?: — (?:note|nota): (.*))?|(?:own words|com as próprias palavras): (.*)|(?:value|valor): (.*)|(?:unanswered|sem resposta) — .*)$/;
const flat = (s: string) => s.replace(/\s+/g, ' ').trim();

// What ask_round returns to the model, one line per question; roundPicks reads it back for the card.
export function roundText(input: RoundInput, picks: RoundPick[], extra = '') {
  let skipped = 0;
  const lines = input.questions.map((q, i) => {
    const p = picks[i];
    const note = flat(p?.note ?? '');
    const head = `Q${i + 1} ${flat(q.title)}: `;
    if (roundKindOf(q.kind) !== 'choice' && note) return `${head}${say('value', 'valor')}: ${note}`;
    if (p && p.option !== null) return `${head}${say('option', 'opção')} ${p.option + 1} "${flat(q.options[p.option]?.label ?? '')}"${note ? ` — ${say('note', 'nota')}: ${note}` : ''}`;
    if (note) return `${head}${say('own words', 'com as próprias palavras')}: ${note}`;
    skipped++;
    return head + unanswered();
  });
  const also = flat(extra) ? [`${say(EXTRA_HEAD_EN, EXTRA_HEAD_PT)}${flat(extra)}`] : [];
  const tail = also.length && skipped === lines.length
    ? [roundTalk()]
    : [...(skipped ? [say('Do not decide the unanswered ones for the user.', 'Não decida pelo usuário as que ficaram sem resposta.')] : []),
      ...(also.length ? [say('Reply to their message in prose, not inside a new card.', 'Responda à mensagem dele em prosa, não dentro de um card novo.')] : [])];
  return [say('The user submitted the round:', 'O usuário enviou a rodada:'), ...lines, ...also, ...tail].join('\n');
}

const EXTRA_HEAD_EN = 'Also from the user: ';
const EXTRA_HEAD_PT = 'O usuário também escreveu: ';
function roundExtra(text: string) {
  for (const l of text.split('\n')) for (const head of [EXTRA_HEAD_EN, EXTRA_HEAD_PT]) if (l.startsWith(head)) return l.slice(head.length);
  return '';
}

function roundPicks(text: string): RoundPick[] {
  const out: RoundPick[] = [];
  for (const line of text.split('\n')) {
    const m = ROUND_LINE.exec(line);
    if (m) out[Number(m[1]) - 1] = { option: m[2] ? Number(m[2]) - 1 : null, note: m[3] ?? m[4] ?? m[5] ?? '' };
  }
  return Array.from(out, (p) => p ?? { option: null, note: '' });
}

// ask_prototype's values as JSON stay under this; keys past it are left out whole, so the JSON still parses.
export const PROTO_VALUES_MAX = 64 * 1024;
const PROTO_VALUES = /^values: (\{.*\})$/m;
const PROTO_LEFT = /^left out \(over 64 KB\): (\[.*\])$/m;
const PROTO_NOTE = /^note: (.*)$/m;
const PROTO_PICKED = /^picked variant: (".*")$/m;
const PROTO_COMMENTS = /^comments: (\[.*\])$/m;
// Builds kept copying a prototype's raw controls into apps that have their own; this travels with every answer.
const protoScope = () => say('This settles the structure, the copy and the values above, not the finish. When you build it into a project, take each control, motion and finish from the project\'s own components; the prototype\'s raw controls are placeholders.',
  'Isto define a estrutura, o texto e os valores acima, não o acabamento. Quando for construir em um projeto, tire cada controle, movimento e acabamento dos componentes do próprio projeto; os controles crus do protótipo só guardam o lugar.');

// What ask_prototype returns to the model; protoAnswer reads the "key: JSON" lines back for the card, so those stay English.
export function protoText({ values, note, variant, comments }: { values: Record<string, unknown>; note: string; variant?: string | null; comments?: ProtoComment[] }) {
  const kept: Record<string, unknown> = {};
  const dropped: string[] = [];
  let size = 2;
  for (const [k, v] of Object.entries(values)) {
    const part = JSON.stringify(k).length + JSON.stringify(v ?? null).length + 2;
    if (size + part > PROTO_VALUES_MAX) dropped.push(k);
    else {
      kept[k] = v ?? null;
      size += part;
    }
  }
  return [
    say('The user sent the prototype:', 'O usuário enviou o protótipo:'),
    ...(variant ? [`picked variant: ${JSON.stringify(variant)}`] : []),
    ...(Object.keys(kept).length ? [`values: ${JSON.stringify(kept)}`] : []),
    ...(dropped.length ? [`left out (over 64 KB): ${JSON.stringify(dropped)}`] : []),
    ...(comments?.length ? [`comments: ${JSON.stringify(comments)}`] : []),
    ...(flat(note) ? [`note: ${flat(note)}`] : []),
    protoScope(),
  ].join('\n');
}

const isComment = (v: unknown): v is ProtoComment =>
  !!v && typeof v === 'object' && typeof (v as ProtoComment).on === 'string' && typeof (v as ProtoComment).selector === 'string' && typeof (v as ProtoComment).text === 'string';

function jsonOr<T>(s: string | undefined, ok: (v: unknown) => v is T, fallback: T): T {
  try {
    const v: unknown = s ? JSON.parse(s) : fallback;
    return ok(v) ? v : fallback;
  } catch {
    return fallback;
  }
}

function protoAnswer(text: string): ProtoAnswer {
  const values = jsonOr(PROTO_VALUES.exec(text)?.[1], (v): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v), {});
  const dropped = jsonOr(PROTO_LEFT.exec(text)?.[1], (v): v is string[] => Array.isArray(v) && v.every((k) => typeof k === 'string'), []);
  const variant = jsonOr(PROTO_PICKED.exec(text)?.[1], (v): v is string => typeof v === 'string', '');
  const comments = jsonOr(PROTO_COMMENTS.exec(text)?.[1], (v): v is ProtoComment[] => Array.isArray(v) && v.every(isComment), []);
  return {
    values, note: PROTO_NOTE.exec(text)?.[1] ?? '', ...(dropped.length ? { dropped } : {}), ...(variant ? { variant } : {}), ...(comments.length ? { comments } : {}),
  };
}

const CHECK_TICKED = /^\[x\] (\d+)\. /gm;
// A note with nothing ticked is a chat message, as with ask_round.
const checkTalk = () => say('Nothing was ticked: the user wrote a message instead. Treat it as a chat message: answer it in prose and end your turn. Do not call ask_checklist again in this turn.',
  'Nada foi marcado: o usuário escreveu uma mensagem. Trate-a como uma mensagem de chat: responda em prosa e termine o turno. Não chame ask_checklist de novo neste turno.');

// What ask_checklist returns to the model, one line per item; checklistAnswer reads it back for the card.
export function checklistText(items: { label: string }[], ticked: number[], note: string) {
  const on = new Set(ticked);
  const said = flat(note);
  const lines = items.map((it, i) => `[${on.has(i) ? 'x' : ' '}] ${i + 1}. ${flat(it.label)}`);
  const tail = !on.size ? [checkTalk()] : [say('Do the ticked items only. Leave the unticked ones alone unless the user asks for them later.', 'Faça só os itens marcados. Deixe os não marcados como estão, a menos que o usuário os peça depois.')];
  return [say('The user sent the checklist ([x] ticked, [ ] not ticked):', 'O usuário enviou a checklist ([x] marcado, [ ] não marcado):'), ...lines, ...(said ? [`note: ${said}`] : []), ...tail].join('\n');
}

function checklistAnswer(text: string): ChecklistAnswer {
  return { ticked: [...text.matchAll(CHECK_TICKED)].map((m) => Number(m[1]) - 1), note: PROTO_NOTE.exec(text)?.[1] ?? '' };
}

const escRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// Absolute paths inside text (a shell command) shown relative to the session folder, and home as ~.
export function relText(cwd: string, text: string) {
  const home = homedir();
  let out = text.split(cwd + '/').join('');
  out = out.replace(new RegExp(`${escRe(cwd)}(?=$|[\\s'"):;])`, 'g'), '.');
  return home ? out.split(home + '/').join('~/') : out;
}

const CARD_COMMAND_MAX = 20_000;
// The whole Bash command for a permission card, so a long tail like "&& rm -rf …" is never cut off.
export function cardCommand(cwd: string, name: string, input: unknown): string | undefined {
  if (name !== 'Bash') return undefined;
  const cmd = relText(cwd, str(obj(input).command)).replace(/^cd \.\s*&&\s*/, '').trim();
  return cmd.length > CARD_COMMAND_MAX ? cmd.slice(0, CARD_COMMAND_MAX - 1) + '…' : cmd;
}

// One line describing a call, with paths relative to the session folder.
export function summarizeFor(cwd: string, name: string, input: unknown): string {
  const o = obj(input);
  const path = str(o.file_path) || str(o.notebook_path);
  if (path) return displayPath(cwd, path);
  if (name === 'Grep' || name === 'Glob') {
    const where = str(o.path) ? ` in ${displayPath(cwd, str(o.path))}` : '';
    return oneLine(`${str(o.pattern)}${where}`);
  }
  // "cd <session folder> && " is noise once paths are shown relative to that folder.
  if (name === 'Bash') return oneLine(relText(cwd, str(o.command)).replace(/^cd \.\s*&&\s*/, ''));
  if (name === VISUAL_TOOL) return oneLine(str(o.title) || 'Visual');
  if (name === LEGACY_CHOICE) return oneLine(str(o.question));
  if (name === APP_TOOLS.image) return oneLine(str(o.caption) || displayPath(cwd, str(o.path) || str(arr(o.paths)[0])));
  if (name === APP_TOOLS.round) return oneLine(str(o.title) || arr(o.questions).map((q) => str(obj(q).title)).join(' · '));
  if (name === APP_TOOLS.prototype) return oneLine(str(o.title) || str(o.question) || 'Prototype');
  if (name === APP_TOOLS.predict) return oneLine(str(o.title) || str(o.question));
  if (name === APP_TOOLS.checklist) return oneLine(str(o.title) || arr(o.items).map((x) => str(obj(x).label)).join(' · '));
  if (name === APP_TOOLS.chart || name === APP_TOOLS.table || name === APP_TOOLS.plan || name === PRACTICE_TOOLS.offer) return oneLine(str(o.title));
  if (name === PRACTICE_TOOLS.open) return oneLine(str(obj(o.topic).title));
  if (name === CODEX_TOOLS.message || name === CLAUDE_TOOLS.message || name === OPENCODE_TOOLS.message) return oneLine(str(o.message));
  if (name === BROWSER_RECORD) return oneLine(`${str(o.action) === 'stop' ? tr('Stop recording') : tr('Record the browser')}${str(o.title) ? ` · ${str(o.title)}` : ''}`);
  for (const key of ['command', 'path', 'url', 'query', 'description', 'prompt', 'skill']) {
    if (typeof o[key] === 'string') return oneLine(relText(cwd, o[key] as string));
  }
  const first = Object.values(o).find((v) => typeof v === 'string');
  return typeof first === 'string' ? oneLine(relText(cwd, first)) : '';
}

// Tools that only load schemas, report progress, route a visual or feed practice mode; never shown as work.
export const PLUMBING = new Set([PROGRESS_TOOL, 'ToolSearch', VISUAL_MODE, PRACTICE_TOOLS.item, PRACTICE_TOOLS.wait, PRACTICE_TOOLS.close]);

const words = (s: string) => s.replace(/[_-]+/g, ' ').trim();
const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

// "Navigate · claude-in-chrome" for an MCP tool, so raw mcp__ ids never reach the screen.
export function toolName(name: string) {
  if (!name.startsWith('mcp__')) return name;
  const [, server = '', ...rest] = name.split('__');
  const tool = words(rest.join(' '));
  return tool ? `${cap(tool)} · ${server}` : server;
}

const NAMED: Record<string, string> = {
  [APP_TOOLS.chart]: 'Drawing a chart', [APP_TOOLS.table]: 'Showing a table', [APP_TOOLS.plan]: 'Updating the plan',
  [LEGACY_CHOICE]: 'Asking you a question', [APP_TOOLS.round]: 'Asking you a few questions', [VISUAL_TOOL]: 'Drawing a visual', [REPLAY_TOOL]: 'Opening a replay',
  [APP_TOOLS.image]: 'Showing an image', [APP_TOOLS.url]: 'Opening a page in the Browser panel', [APP_TOOLS.upload]: 'Asking you for files',
  [APP_TOOLS.prototype]: 'Asking you to try a prototype', [APP_TOOLS.checklist]: 'Asking you to pick from a checklist',
  [APP_TOOLS.predict]: 'Asking you to predict what happens',
  [PRACTICE_TOOLS.offer]: 'Offering practice', [PRACTICE_TOOLS.open]: 'Opening practice', [PRACTICE_TOOLS.profile]: 'Reading your learning profile',
  TodoWrite: 'Updating the plan', ExitPlanMode: 'Presenting a plan', AskUserQuestion: 'Asking you a question',
  BashOutput: 'Reading process output', KillShell: 'Stopping a process', TaskStop: 'Stopping a process',
  [CODEX_TOOLS.message]: 'Messaging a Codex agent', [CODEX_TOOLS.stop]: 'Stopping a Codex agent', [CODEX_TOOLS.image]: 'Generating an image',
  [CLAUDE_TOOLS.message]: 'Messaging a Claude agent', [CLAUDE_TOOLS.stop]: 'Stopping a Claude agent',
  [OPENCODE_TOOLS.message]: 'Messaging an OpenCode agent', [OPENCODE_TOOLS.stop]: 'Stopping an OpenCode agent',
  // A linked peer sees this line, so it must never carry an unsent draft.
  mcp__app__remote_send: 'Writing a note',
};

// Keep activityOf and activity_of in sync with localized step verbs.
export function describeTool(cwd: string, name: string, input: unknown): string {
  if (BUILDERS.has(name) && obj(input).check === true) return tr(name === VISUAL_TOOL ? 'Checking the visual' : 'Checking the prototype');
  if (NAMED[name]) return tr(NAMED[name]);
  const o = obj(input);
  if (name === CODE_TOOL) return tr('Running code: {description}', { description: oneLine(str(o.description) || tr('program'), 70) });
  const path = str(o.file_path) || str(o.notebook_path);
  if (name === 'Read' && path) return tr('Reading {path}', { path: displayPath(cwd, path) });
  if (name === 'Write' && path) return tr('Writing {path}', { path: displayPath(cwd, path) });
  if (EDIT_TOOLS.test(name) && path) return tr('Editing {path}', { path: displayPath(cwd, path) });
  if (name === 'Bash') return tr('Running {name}', { name: oneLine(summarizeFor(cwd, name, o), 80) });
  if (name === 'Grep' || name === 'Glob') return tr('Searching for {pattern}', { pattern: oneLine(str(o.pattern), 60) });
  if (name === 'WebSearch') return tr('Searching the web for {query}', { query: oneLine(str(o.query), 60) });
  if (name === 'WebFetch') return tr('Fetching {url}', { url: oneLine(str(o.url).replace(/^https?:\/\//, ''), 60) });
  if (name === 'Agent' || name === 'Task') return tr('Starting an agent: {task}', { task: oneLine(str(o.description) || str(o.subagent_type) || tr('agent'), 60) });
  const provider = name === CODEX_TOOLS.agent ? 'Codex' : name === CLAUDE_TOOLS.agent ? 'Claude' : name === OPENCODE_TOOLS.agent ? 'OpenCode' : null;
  if (provider) return tr('Starting a {provider} agent: {task}', { provider, task: oneLine(str(o.description) || tr('agent'), 60) });
  if (name === 'Skill') return tr('Using the {skill} skill', { skill: oneLine(str(o.skill), 40) });
  const label = name.startsWith('mcp__') ? cap(words(name.split('__').slice(2).join(' ')) || toolName(name)) : name;
  return oneLine(`${label} ${summarizeFor(cwd, name, o)}`.trim(), 90);
}

// The short label a tool row starts with: "read", "edit", "run".
export function verbOf(name: string) {
  if (name === 'Read') return 'read';
  if (name === 'Write') return 'write';
  if (EDIT_TOOLS.test(name)) return 'edit';
  if (name === 'Bash' || name === 'BashOutput') return 'run';
  if (name === 'Grep' || name === 'Glob') return 'search';
  if (name === 'WebFetch') return 'fetch';
  if (name === 'WebSearch') return 'web';
  if (name === 'Agent' || name === 'Task' || name === CODEX_TOOLS.agent || name === CLAUDE_TOOLS.agent || name === OPENCODE_TOOLS.agent) return 'agent';
  if (name === 'TodoWrite') return 'todo';
  if (name === CODEX_TOOLS.image || name === APP_TOOLS.image) return 'image';
  if (name === APP_TOOLS.url) return 'open';
  if (name === APP_TOOLS.upload) return 'upload';
  const short = name.startsWith('mcp__') ? name.split('__').pop() || name : name;
  return short.toLowerCase().replace(/_/g, ' ').slice(0, 16);
}

const lines = (s: string) => (s ? s.replace(/\n$/, '').split('\n') : []);
const cut = (s: string) => (s.length > LINE_MAX ? s.slice(0, LINE_MAX) + '…' : s);

// Changed lines of one replacement, with a little unchanged context around them.
function hunk(before: string, after: string, out: DiffLine[]) {
  const a = lines(before);
  const b = lines(after);
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  for (const l of a.slice(Math.max(0, start - CONTEXT), start)) out.push([' ', l]);
  for (const l of a.slice(start, a.length - end)) out.push(['-', l]);
  for (const l of b.slice(start, b.length - end)) out.push(['+', l]);
  for (const l of a.slice(a.length - end, a.length - end + CONTEXT)) out.push([' ', l]);
}

// The diff a file tool call would make, computed from its input alone.
export function diffDetail(cwd: string, name: string, input: unknown): DiffDetail | null {
  const o = obj(input);
  const path = str(o.file_path) || str(o.notebook_path);
  if (!path || !EDIT_TOOLS.test(name)) return null;
  const all: DiffLine[] = [];
  if (name === 'Edit') hunk(str(o.old_string), str(o.new_string), all);
  else if (name === 'MultiEdit') {
    arr(o.edits).forEach((e, i) => {
      if (i > 0) all.push([' ', '⋯']);
      hunk(str(obj(e).old_string), str(obj(e).new_string), all);
    });
  } else if (name === 'Write') for (const l of lines(str(o.content))) all.push(['+', l]);
  else if (o.edit_mode === 'delete') all.push(['-', '(cell deleted)']);
  else for (const l of lines(str(o.new_source))) all.push(['+', l]);
  const add = all.filter((l) => l[0] === '+').length;
  const rm = all.filter((l) => l[0] === '-').length;
  const shown = all.slice(0, DIFF_MAX).map(([k, t]) => [k, cut(t)] as DiffLine);
  return { kind: 'diff', path: displayPath(cwd, path), add, rm, lines: shown, more: all.length - shown.length, created: name === 'Write' };
}

const CHART_TYPES: ChartType[] = ['bar', 'line', 'area', 'stat'];
const toNum = (v: unknown) => (typeof v === 'number' ? v : typeof v === 'string' && v.trim() ? Number(v) : NaN);

// Card limits: the spec builders cut to them and the tool replies say what was cut (see *Cuts below).
export const CHART_MAX = { series: 4, points: 60, label: 60 } as const;
export const TABLE_MAX = { columns: 12, rows: 200, cell: 300 } as const;
export const PLAN_STEPS_MAX = 30;

function chartSpec(o: Obj): ChartSpec {
  return {
    type: CHART_TYPES.includes(o.type as ChartType) ? (o.type as ChartType) : 'bar',
    title: oneLine(str(o.title), 120),
    unit: oneLine(str(o.unit), 24),
    labels: arr(o.labels).slice(0, CHART_MAX.points).map((l) => oneLine(String(l ?? ''), CHART_MAX.label)),
    series: arr(o.series).slice(0, CHART_MAX.series).map((s) => ({
      name: oneLine(str(obj(s).name), 40),
      values: arr(obj(s).values).slice(0, CHART_MAX.points).map(toNum).filter(Number.isFinite),
    })),
  };
}

const cellText = (c: unknown) => (c === null || c === undefined ? '' : typeof c === 'object' ? JSON.stringify(c) : String(c));

function tableSpec(o: Obj): TableSpec {
  const cell = (c: unknown) => cellText(c).slice(0, TABLE_MAX.cell);
  return {
    title: oneLine(str(o.title), 120),
    note: oneLine(str(o.note), 80),
    columns: arr(o.columns).slice(0, TABLE_MAX.columns).map(cell),
    rows: arr(o.rows).slice(0, TABLE_MAX.rows).map((r) => arr(r).slice(0, TABLE_MAX.columns).map(cell)),
    align: arr(o.align).slice(0, TABLE_MAX.columns).map((a) => (a === 'right' || a === 'center' ? a : 'left') as Align),
  };
}

function planSpec(o: Obj): PlanSpec {
  const ok = (s: unknown): StepStatus => (s === 'doing' || s === 'done' ? s : 'todo');
  return {
    title: oneLine(str(o.title), 120),
    steps: arr(o.steps).slice(0, PLAN_STEPS_MAX).map((s) => ({ text: oneLine(str(obj(s).text), 200), status: ok(obj(s).status) })),
  };
}

// "200 of 340 rows": what a card left out, for the tool's reply.
const ofN = (n: number, max: number, what: string) => (n > max ? [`${max} ${say('of', 'de')} ${n} ${what}`] : []);
const longs = (n: number, what: [en: string, one: string, many: string], max: number) =>
  (n ? [say(`${n} ${what[0]}${n > 1 ? 's' : ''} cut to ${max} characters`, n > 1 ? `${n} ${what[2]} cortados em ${max} caracteres` : `1 ${what[1]} cortado em ${max} caracteres`)] : []);

export function chartCuts(input: unknown): string[] {
  const o = obj(input);
  const series = arr(o.series);
  const labels = arr(o.labels);
  const points = Math.max(labels.length, ...series.slice(0, CHART_MAX.series).map((s) => arr(obj(s).values).length));
  const long = labels.slice(0, CHART_MAX.points).filter((l) => String(l ?? '').trim().length > CHART_MAX.label).length;
  return [...ofN(series.length, CHART_MAX.series, say('series', 'séries')), ...ofN(points, CHART_MAX.points, say('points', 'pontos')), ...longs(long, ['label', 'rótulo', 'rótulos'], CHART_MAX.label)];
}

export function tableCuts(input: unknown): string[] {
  const o = obj(input);
  const rows = arr(o.rows);
  const columns = Math.max(arr(o.columns).length, ...rows.map((r) => arr(r).length));
  const kept = [o.columns, ...rows.slice(0, TABLE_MAX.rows)].flatMap((r) => arr(r).slice(0, TABLE_MAX.columns));
  const long = kept.filter((c) => cellText(c).length > TABLE_MAX.cell).length;
  return [...ofN(rows.length, TABLE_MAX.rows, say('rows', 'linhas')), ...ofN(columns, TABLE_MAX.columns, say('columns', 'colunas')), ...longs(long, ['cell', 'campo', 'campos'], TABLE_MAX.cell)];
}

export const planCuts = (input: unknown): string[] => ofN(arr(obj(input).steps).length, PLAN_STEPS_MAX, say('steps', 'passos'));

// TodoWrite's list in show_plan's shape; the step text is `content`, which stays the same as a step's status moves.
function todoSpec(o: Obj): PlanSpec | null {
  const status = (s: unknown): StepStatus => (s === 'completed' ? 'done' : s === 'in_progress' ? 'doing' : 'todo');
  const steps = arr(o.todos).slice(0, PLAN_STEPS_MAX).flatMap((t) => {
    const text = oneLine(str(obj(t).content), 200);
    return text ? [{ text, status: status(obj(t).status) }] : [];
  });
  return steps.length ? { title: '', steps } : null;
}

// The plan a call carries (show_plan or TodoWrite); null while it has no step.
export function planOf(name: string, input: unknown): PlanSpec | null {
  const plan = name === APP_TOOLS.plan ? planSpec(obj(input)) : name === 'TodoWrite' ? todoSpec(obj(input)) : null;
  return plan?.steps.length ? plan : null;
}

function choiceSpec(o: Obj): ChoiceSpec {
  return {
    question: oneLine(str(o.question), 200),
    options: arr(o.options).slice(0, 6).map((x) => ({ label: oneLine(str(obj(x).label), 80), description: oneLine(str(obj(x).description), 200) })),
  };
}

export function roundSpec(o: Obj): RoundSpec {
  const questions = arr(o.questions).slice(0, 5).map((x) => {
    const q = obj(x);
    const kind = roundKindOf(q.kind);
    const options = kind === 'choice' ? arr(q.options).slice(0, 4).map((y) => ({ label: oneLine(str(obj(y).label), 80), description: oneLine(str(obj(y).description), 200) })) : [];
    const rec = q.recommended;
    const recommended = typeof rec === 'number' && Number.isInteger(rec) && rec >= 0 && rec < options.length ? rec : null;
    const placeholder = kind === 'choice' ? '' : oneLine(str(q.placeholder), 120);
    const suggested = kind === 'choice' ? '' : oneLine(str(q.suggested), 400);
    return {
      title: oneLine(str(q.title), 200), setup: oneLine(str(q.setup), 400), options, recommended, why: oneLine(str(q.why), 400), kind,
      ...(placeholder ? { placeholder } : {}), ...(suggested ? { suggested } : {}),
    };
  });
  return { title: oneLine(str(o.title), 120), questions };
}

export function checklistSpec(o: Obj): ChecklistSpec {
  const items = arr(o.items).slice(0, CHECKLIST_MAX).map((x) => {
    const it = obj(x);
    return { label: oneLine(str(it.label), 200), note: oneLine(str(it.note), 400), recommended: it.recommended === true };
  });
  return { title: oneLine(str(o.title), 120), items };
}

// A render_ui-sized canvas: width px and rows of 19 px. 60 rows fits a 390x844 phone screen at real size.
export const VISUAL_ROWS_MAX = 60;
export const PROTO_ROWS_MAX = 60;
export const canvasOf = (o: Obj, maxRows = VISUAL_ROWS_MAX) => ({ width: Math.ceil(clamp(o.width, 320, 1800, 960) / 9) * 9, height: clamp(o.rows, 4, maxRows, 20) * 19 });

// ask_prototype's path: an absolute .html file, read each time the page is drawn so an edit shows without resending it.
export const protoPath = (p: string) => isAbsolute(p) && /\.html?$/i.test(p);
function protoPage(o: Obj) {
  const html = str(o.html);
  if (html || !protoPath(str(o.path))) return html;
  try {
    return readFileSync(str(o.path), 'utf8');
  } catch {
    return '';
  }
}

// ask_prototype's styles: absolute paths of the project's .css files, linked before the page's own CSS.
export const PROTO_STYLES_MAX = 8;
export const stylesOf = (o: Obj) => arr(o.styles).map(str).filter((p) => isAbsolute(p) && p.toLowerCase().endsWith('.css')).slice(0, PROTO_STYLES_MAX);
export function withStyles(html: string, styles: string[]) {
  if (!styles.length) return html;
  // localUrls stops at ( ) and ', which encodeURI keeps; Next.js route groups put them in paths.
  const links = styles.map((p) => `<link rel="stylesheet" href="${(process.platform === 'win32' ? pathToFileURL(p).href : `file://${encodeURI(p)}`).replace(/[()']/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`)}">`).join('');
  const head = /<head(\s[^>]*)?>/i.exec(html) ?? /<html(\s[^>]*)?>/i.exec(html);
  return head ? html.slice(0, head.index + head[0].length) + links + html.slice(head.index + head[0].length) : links + html;
}

function visualDetail(o: Obj, partial: boolean): Extract<RichDetail, { kind: 'visual' }> {
  return {
    kind: 'visual', html: partial ? '' : localUrls(str(o.html)), ...canvasOf(o), durationMs: clamp(o.duration_ms, 0, 20000, 0), title: oneLine(str(o.title), 80),
    interactive: o.interactive === true, ...(o.fit === 'content' ? { fit: 'content' as const } : {}),
  };
}

function protoDetail(o: Obj, partial: boolean): Extract<RichDetail, { kind: 'prototype' }> {
  const styles = stylesOf(o);
  // An empty page (its file is gone) stays empty, so the card shows its error instead of a bare stylesheet.
  const page = (html: string) => (partial || !html ? '' : localUrls(withStyles(html, styles)));
  // Labels key each variant's values and comments, so ones that match after the cut get a number.
  const seen = new Set<string>();
  const variants = arr(o.variants).slice(0, PROTO_VARIANTS_MAX).map((v, i) => {
    let label = oneLine(str(obj(v).label), 40) || String.fromCharCode(65 + i);
    if (seen.has(label)) label = `${label} ${i + 1}`;
    seen.add(label);
    return { label, html: page(protoPage(obj(v))) };
  });
  const placeholders = oneLine(str(o.placeholders), 300);
  return {
    kind: 'prototype', html: page(protoPage(o)), ...canvasOf(o, PROTO_ROWS_MAX), title: oneLine(str(o.title), 80), question: oneLine(str(o.question), 200),
    ...(variants.length > 1 ? { variants } : {}), ...(placeholders ? { placeholders } : {}), ...(styles.length ? { styled: true as const } : {}),
  };
}

// practice_wait's closing data, one line per concept, unsolved item and attempt; practiceClosing reads it back for the row.
// Free text is JSON-quoted, so quotes and newlines round-trip.
export type ClosingAttempt = { itemId: string; kind: 'first' | 'retry' | 'review'; correct: boolean; hintDepth: number; chose?: number };
const Q = '"(?:[^"\\\\]|\\\\.)*"';
const P_ENDED = /^ended answered=\d+ of \d+$/m;
const P_CONCEPT = new RegExp(`^concept (\\S+) (${Q}): (understood|again|not-yet|skipped)$`);
const P_UNSOLVED = new RegExp(`^unsolved \\S+ (${Q}) answer=(${Q}) explain=(${Q}) review=(\\d{4}-\\d\\d-\\d\\d)$`);
export function practiceClosingText(c: PracticeClosing, unsolvedIds: string[], attempts: ClosingAttempt[]) {
  const q = (s: string) => JSON.stringify(s);
  return [
    ...c.rows.map((r) => `concept ${r.concept} ${q(r.title)}: ${r.mark}`),
    ...c.unsolved.map((u, i) => `unsolved ${unsolvedIds[i]} ${q(u.question)} answer=${q(u.answer)} explain=${q(u.explain)} review=${u.review}`),
    ...attempts.map((a) => `attempt ${a.itemId} ${a.kind} ${a.correct ? 'right' : 'wrong'} hint=${a.hintDepth}${a.chose === undefined ? '' : ` chose=${a.chose}`}`),
  ].join('\n');
}

export function practiceClosing(text: string): PracticeClosing | null {
  if (!P_ENDED.test(text)) return null;
  const s = (v: string) => {
    const x: unknown = JSON.parse(v);
    return typeof x === 'string' ? x : '';
  };
  const out: PracticeClosing = { rows: [], unsolved: [] };
  for (const line of text.split('\n')) {
    const c = P_CONCEPT.exec(line);
    if (c) out.rows.push({ concept: c[1], title: s(c[2]), mark: c[3] as PracticeMark });
    const u = P_UNSOLVED.exec(line);
    if (u) out.unsolved.push({ question: s(u[1]), answer: s(u[2]), explain: s(u[3]), review: u[4] });
  }
  return out;
}

// The frame a rich tool renders; the mod's own clamps keep the size the same as in the terminal.
// id: the call's, which practice_open's row carries as its block id.
function richDetail(name: string, o: Obj, partial: boolean, id = ''): RichDetail | null {
  switch (name) {
    case PRACTICE_TOOLS.open:
      return {
        kind: 'practice', blockId: id, topic: oneLine(str(obj(o.topic).title), 120),
        concepts: arr(o.concepts).slice(0, 8).map((c) => ({ id: oneLine(str(obj(c).id), 80), title: oneLine(str(obj(c).title), 120) })),
      };
    case PRACTICE_TOOLS.offer:
      return { kind: 'practice-offer', topic: oneLine(str(o.topic), 80), concept: oneLine(str(o.concept), 80), title: oneLine(str(o.title), 120), questions: clamp(o.questions, 3, 6, 4) };
    case VISUAL_TOOL:
      return visualDetail(o, partial);
    case APP_TOOLS.prototype:
      return protoDetail(o, partial);
    case REPLAY_TOOL:
      return { kind: 'replay', title: '', page: clamp(o.page, 1, 999, 1) };
    case APP_TOOLS.chart:
      return { kind: 'chart', chart: chartSpec(o) };
    case APP_TOOLS.table:
      return { kind: 'table', table: tableSpec(o) };
    case APP_TOOLS.plan:
      return { kind: 'plan', plan: planSpec(o) };
    case LEGACY_CHOICE:
      return { kind: 'choice', choice: choiceSpec(o) };
    case APP_TOOLS.round:
      return { kind: 'round', round: roundSpec(o) };
    case APP_TOOLS.predict: {
      // One question, typed when it has no options; the picture is sized and wrapped like a render_ui frame.
      const question = { title: o.question, setup: o.setup, options: o.options, kind: arr(o.options).length ? 'choice' : 'text' };
      const { html, width, height } = visualDetail(o, partial);
      return { kind: 'round', round: { ...roundSpec({ title: o.title, questions: [question] }), visual: { html, width, height } } };
    }
    case APP_TOOLS.checklist:
      return { kind: 'checklist', checklist: checklistSpec(o) };
    case APP_TOOLS.image: {
      const paths = [...new Set([str(o.path), ...arr(o.paths).map(str)].filter(Boolean).map((p) => p.slice(0, 4096)))].slice(0, 12);
      return { kind: 'picture', path: paths[0] ?? '', caption: oneLine(str(o.caption), 200), ...(paths.length > 1 ? { paths } : {}) };
    }
    case APP_TOOLS.upload:
      return { kind: 'upload', prompt: oneLine(str(o.prompt), 400), accept: acceptOf(o.accept) };
    case CODEX_TOOLS.image:
      return { kind: 'image', prompt: oneLine(str(o.prompt), 300), count: clamp(o.count, 1, 4, 1) };
  }
  return null;
}

export function resultText(content: unknown) {
  if (typeof content === 'string') return content;
  return arr(content).map((b) => str(obj(b).text)).join('\n');
}

// Each ToolLog map keeps its newest TOOL_LOG_MAX entries; older calls lose only their late result and fold-ins.
const TOOL_LOG_MAX = 2000;
const FAILED_MAX = 50;
const FAILED_BYTES = 64 * 1024;
const FAILED_LINES = 80;
// Same cap as a manifest's pages (PAGES_MAX in files.ts).
const REPLAY_PNGS_MAX = 60;
// Checked visual and prototype inputs, each carrying its HTML; few calls check, so a small cap.
const CHECKS_MAX = 30;
function capSet<V>(m: Map<string, V>, k: string, v: V, max = TOOL_LOG_MAX) {
  m.set(k, v);
  if (m.size > max) m.delete(m.keys().next().value!);
}

// Per-session memory of tool calls, shared by live events and transcript replay.
export class ToolLog {
  private cwd: string;
  // Tool name by call id, for its result; capped at TOOL_LOG_MAX.
  private names = new Map<string, string>();
  // render_ui pictures by path, so a later Read of one folds into its frame; capped at TOOL_LOG_MAX.
  private pngs = new Map<string, string>();
  // Replay manifest by call id; capped at TOOL_LOG_MAX.
  private replays = new Map<string, string>();
  // render_ui ids from the result's `id:` line, so a later call's `replace` hides that frame; capped at TOOL_LOG_MAX.
  private renders = new Map<string, string>();
  // Failed Bash output by call id, for tool-output-load: the newest FAILED_MAX results, each cut to its last FAILED_BYTES.
  private failed = new Map<string, string>();
  // A visual or prototype check's input by call id until its result names the check; capped at CHECKS_MAX.
  private checking = new Map<string, Obj>();
  // Inputs and prototype pictures by check_id; capped at CHECKS_MAX.
  private checks = new Map<string, { input: Obj; pictures?: (string | undefined)[] }>();
  // Checked pictures by shown prototype call id; capped at TOOL_LOG_MAX.
  private prototypePictures = new Map<string, NonNullable<Extract<ServerEvent, { type: 'tool-result' }>['pagePngs']>>();
  // Subagents' code call ids; capped at TOOL_LOG_MAX.
  private subCode = new Map<string, true>();
  // practice_wait calls (hidden) by id, with their block id: an ended result fills practice_open's row; capped at TOOL_LOG_MAX.
  private practiceWaits = new Map<string, string>();

  constructor(cwd: string) {
    this.cwd = cwd;
  }

  // The checked call's input, overridden by what this call gives; check never carries over.
  private withCheck(name: string, input: unknown) {
    const o = obj(input);
    const fromId = BUILDERS.has(name) ? str(o.from_check) : '';
    const from = fromId ? this.checks.get(fromId) : undefined;
    return { o: from ? { ...from.input, ...o, check: o.check } : o, fromId, from };
  }

  // A check's result names its check_id; the input waiting under the call id moves there.
  private settle(id: string, text: string) {
    const asked = this.checking.get(id);
    if (!asked) return;
    this.checking.delete(id);
    const check = checkIdOf(text);
    if (!check) return;
    const pictures = check.startsWith('proto-')
      ? (arr(asked.variants).length
        ? text.split(/^(?:Variant|Variante) .*:$/m).slice(1, PROTO_VARIANTS_MAX + 1)
        : [text]).map((page) => /^png: (\/[^\r\n]+\.png)\r?\nhtml: /m.exec(page)?.[1])
      : undefined;
    capSet(this.checks, check, { input: asked, pictures }, CHECKS_MAX);
  }

  // A subagent's render_ui or ask_prototype check: no row, but kept so the main's later from_check call draws its page.
  subCall(id: string, name: string, input: unknown) {
    if (BUILDERS.has(name) && obj(input).check === true) capSet(this.checking, id, this.withCheck(name, input).o, CHECKS_MAX);
    if (name === CODE_TOOL) capSet(this.subCode, id, true);
  }

  // A subagent's code program: its inner rows have no parent row in the chat.
  isSubCode(id: string) {
    return this.subCode.has(id);
  }

  // A check with page problems is an error result that still names its check_id.
  subResult(id: string, content: unknown) {
    this.settle(id, resultText(content));
  }

  call(id: string, name: string, input: unknown, partial = false): Extract<ServerEvent, { type: 'tool' }> | null {
    if (name === PRACTICE_TOOLS.wait && !partial) capSet(this.practiceWaits, id, str(obj(input).blockId));
    // Plumbing the reader does not need: progress goes to the agents panel, ToolSearch only loads tool schemas.
    if (PLUMBING.has(name)) return null;
    const { o, fromId, from } = this.withCheck(name, input);
    const summary = summarizeFor(this.cwd, name, o);
    // A background command answers at once; the verb keeps the row from reading as finished.
    const verb = name === 'Bash' && o.run_in_background === true ? 'background' : verbOf(name);
    if (!partial) capSet(this.names, id, name);
    if (name === 'Read' && this.pngs.has(str(o.file_path))) return { type: 'tool', id, name, verb, summary, fold: this.pngs.get(str(o.file_path)) };
    if (name === REPLAY_TOOL) {
      // The input is tiny, and a partial one cannot tell an open from a check yet.
      if (partial) return null;
      // A check renders pages for the agent's own review; it stays a plain tool row, never a card.
      if (o.check === true) return { type: 'tool', id, name, verb: 'Checking the replay', summary };
      const path = str(o.path);
      // Opening the same manifest again replaces the earlier card instead of stacking a second one.
      const replaces = path ? [...this.replays].findLast(([, p]) => p === path)?.[0] : undefined;
      if (path) capSet(this.replays, id, path);
      const detail = richDetail(name, o, false);
      return { type: 'tool', id, name, verb, summary, ...(detail ? { detail } : {}), ...(replaces ? { replaces } : {}) };
    }
    if (BUILDERS.has(name)) {
      // While the input streams, the stream shows a building card (building()); a partial input cannot tell a show from a check.
      if (partial) return null;
      // A check renders in the background for the agent's own review; it stays a plain row, never a card.
      if (o.check === true) {
        capSet(this.checking, id, o, CHECKS_MAX);
        return { type: 'tool', id, name, verb: name === VISUAL_TOOL ? 'Checking the visual' : 'Checking the prototype', summary };
      }
      // Its check is not in this log (it came before a compaction): no page to draw, so a plain row.
      if (fromId && !from) return { type: 'tool', id, name, verb, summary: tr('{summary} (checked page not kept)', { summary }) };
    }
    // TodoWrite is not streamed; a list without steps stays a plain row instead of an empty plan.
    if (name === 'TodoWrite') {
      const plan = partial ? null : todoSpec(o);
      return { type: 'tool', id, name, verb, summary, ...(plan ? { detail: { kind: 'plan', plan } } : {}) };
    }
    if (RICH.has(name)) {
      const detail = richDetail(name, o, partial, id);
      if (detail?.kind === 'prototype' && from?.pictures) {
        const checked = arr(from.input.variants);
        const shown = arr(o.variants);
        const pages = detail.variants ? shown : [o];
        const pictures = pages.flatMap((page, i) => {
          const src = obj(page);
          const index = detail.variants
            ? checked.findIndex((entry) => str(obj(entry).label) === str(src.label) && protoSource(obj(entry)) === protoSource(src))
            : !checked.length && protoSource(from.input) === protoSource(src) ? 0 : -1;
          const png = from.pictures?.[index];
          return png ? [{ id: detail.variants?.[i]?.label ?? '', png }] : [];
        });
        if (pictures.length) capSet(this.prototypePictures, id, pictures);
      }
      const replaces = name === VISUAL_TOOL && !partial ? this.renders.get(str(o.replace)) : undefined;
      return { type: 'tool', id, name, verb, summary, ...(detail ? { detail } : {}), ...(partial ? { partial: true } : {}), ...(replaces ? { replaces } : {}) };
    }
    const diff = partial ? null : diffDetail(this.cwd, name, o);
    const desc = name === 'Bash' ? oneLine(str(o.description), 100) : '';
    return { type: 'tool', id, name, verb, summary, ...(desc ? { desc } : {}), ...(diff ? { detail: diff } : {}) };
  }

  // A visual or prototype whose input is still streaming: a building card with the KB written so far; the complete call replaces it.
  building(id: string, name: string, kb: number): Extract<ServerEvent, { type: 'tool' }> {
    const detail = name === VISUAL_TOOL ? { ...visualDetail({}, true), wrote: kb } : { ...protoDetail({}, true), wrote: kb };
    return { type: 'tool', id, name, verb: verbOf(name), summary: summarizeFor(this.cwd, name, {}), detail, partial: true };
  }

  // A generate_image job's task-notification, read back as its call's late result so the card shows the pictures.
  imageNote(text: string): Extract<ServerEvent, { type: 'tool-result' }> | null {
    const id = NOTE_TOOL.exec(text)?.[1];
    if (!id || this.names.get(id) !== CODEX_TOOLS.image) return null;
    const body = NOTE_RESULT.exec(text)?.[1] ?? '';
    // A job stopped after some pictures were saved still shows them.
    return this.result(id, body, NOTE_STATUS.exec(text)?.[1] !== 'completed' && !/^Saved: /m.test(body));
  }

  result(id: string, content: unknown, isError: boolean): Extract<ServerEvent, { type: 'tool-result' }> | null {
    const block = this.practiceWaits.get(id);
    if (block !== undefined) {
      this.practiceWaits.delete(id);
      // The block id is practice_open's call id, so the closing data lands on that row as its late result.
      const practice = isError || this.names.get(block) !== PRACTICE_TOOLS.open ? null : practiceClosing(resultText(content));
      return practice ? { type: 'tool-result', id: block, error: null, practice } : null;
    }
    const name = this.names.get(id);
    if (!name) return null;
    const text = resultText(content);
    if (BUILDERS.has(name)) this.settle(id, text);
    if (name === CODEX_TOOLS.image && !isError && text.startsWith(IMAGE_STARTED)) return null;
    // A prototype's cancel also ends in the theme line; strip it so the error still reads as the cancel.
    const themedProto = name === APP_TOOLS.prototype && PROTO_THEMED.test(text);
    const body = themedProto ? text.replace(PROTO_THEMED, '') : text;
    const error = isError ? oneLine(body.replace(/<\/?tool_use_error>/g, ''), 200) || tr('Failed') : null;
    const ev: Extract<ServerEvent, { type: 'tool-result' }> = { type: 'tool-result', id, error };
    if (name === 'Bash' && isError) {
      ev.brief = failBrief(text);
      this.keepFailed(id, text);
    }
    if ((!isError && name === VISUAL_TOOL && VISUAL_THEMED.test(text)) || themedProto) ev.theme = 'auto';
    if (name === VISUAL_TOOL && !isError) {
      const png = /\bpng: (\/\S+?\.png)/.exec(text)?.[1];
      const render = /^id: (\S+)$/m.exec(text)?.[1];
      if (render) capSet(this.renders, render, id);
      if (png) {
        capSet(this.pngs, png, id);
        ev.png = png;
      }
    }
    // Replay page PNGs fold into the replay card too, so the agent's self-check stays out of the transcript.
    if (name === REPLAY_TOOL && !isError) {
      for (const m of text.matchAll(/\bpng (\/\S+?\.png)/g)) capSet(this.pngs, m[1], id);
      // Report lines read "P1 Title: png /path.png"; the card offers each picture to the chat.
      const pages = [...text.matchAll(/^(\S+) .*: png (\/.+?\.png)$/gm)].slice(0, REPLAY_PNGS_MAX).map((m) => ({ id: m[1], png: m[2] }));
      if (pages.length) ev.pagePngs = pages;
    }
    // An image the Read tool returned: cached and served so the transcript can show it.
    if (name === 'Read' && !isError) {
      const b = arr(content).map(obj).find((x) => x.type === 'image');
      const src = obj(b?.source);
      const url = src.type === 'base64' ? imageUrl(str(src.media_type), str(src.data)) : null;
      if (url) ev.img = url;
    }
    if (name === LEGACY_CHOICE) {
      const n = /^The user chose option (\d+)/.exec(text);
      ev.choice = n && !isError ? Number(n[1]) - 1 : null;
      if (!isError && text.startsWith(OWN_WORDS)) ev.answer = text.slice(OWN_WORDS.length);
    }
    if (name === APP_TOOLS.round || name === APP_TOOLS.predict) {
      ev.round = isError ? null : roundPicks(text);
      if (!isError && roundExtra(text)) ev.roundExtra = roundExtra(text);
    }
    if (name === APP_TOOLS.prototype) {
      ev.proto = isError ? null : protoAnswer(text);
      const pictures = this.prototypePictures.get(id);
      this.prototypePictures.delete(id);
      if (pictures) {
        ev.pagePngs = pictures;
        ev.png = pictures.find(({ id }) => id === (ev.proto?.variant ?? ''))?.png ?? pictures[0].png;
      }
    }
    if (name === APP_TOOLS.checklist) ev.checklist = isError ? null : checklistAnswer(text);
    if (name === APP_TOOLS.image && !isError) {
      const shown: NonNullable<typeof ev.images> = [];
      for (const [, kind, path, w, h, stored] of text.matchAll(IMAGE_SHOWN)) {
        let copy = path;
        if (stored) {
          try { copy = JSON.parse(stored); } catch { continue; }
          if (!isSessionMedia(copy)) continue;
        } else if (kind !== 'image') continue;
        if (kind === 'video' || kind === 'audio') shown.push({ path, src: localUrl(copy), kind, localPath: copy });
        else if (kind === 'pdf') shown.push({ path, src: localUrl(copy), kind, localPath: copy });
        else shown.push({ path, src: localImageUrl(copy, Number(w ?? 0), Number(h ?? 0)) });
      }
      if (shown.length) ev.images = shown;
    }
    if (name === APP_TOOLS.upload && !isError) {
      ev.uploads = [...text.matchAll(FILE_SAVED)].map((m) => ({ path: m[1], name: m[2], bytes: Number(m[3]), ...(RASTER_PATH.test(m[1]) ? { src: localUrl(m[1]) } : {}) }));
    }
    if (name === CODEX_TOOLS.image && !isError) {
      ev.images = [...text.matchAll(IMAGE_SAVED)].map((m) => ({ path: m[1], src: localImageUrl(m[1], Number(m[2] ?? 0), Number(m[3] ?? 0)) }));
      const took = IMAGE_TOOK.exec(text);
      if (took) ev.ms = Number(took[1]) * 1000;
    }
    const v = name === BROWSER_RECORD && !isError ? VIDEO_SAVED.exec(text) : null;
    if (v) {
      const poster = v[1].replace(/\.(mp4|webm)$/, '.jpg');
      ev.video = { path: v[1], src: localUrl(v[1]), poster: poster === v[1] ? null : localUrl(poster), w: Number(v[2]), h: Number(v[3]), ms: Math.round(Number(v[4]) * 1000) };
    }
    return ev;
  }

  // The last `max` lines of a failed command's output; null once it is no longer kept.
  // Also fed by Codex tabs, whose commands never pass through result().
  keepFailed(id: string, text: string) {
    this.failed.delete(id);
    this.failed.set(id, text.slice(-FAILED_BYTES));
    if (this.failed.size > FAILED_MAX) this.failed.delete(this.failed.keys().next().value!);
  }

  failedOutput(id: string, max = FAILED_LINES): { lines: string[]; more: boolean } | null {
    const text = this.failed.get(id);
    if (text === undefined) return null;
    const all = text.replace(/<\/?tool_use_error>/g, '').replace(/\n+$/, '').split('\n');
    return { lines: all.slice(-max), more: all.length > max || text.length >= FAILED_BYTES };
  }

  replayPath(id: string) {
    return this.replays.get(id) ?? null;
  }
}

// Best-effort parse of a JSON prefix: close what is open, or fall back to the last clean cut.
export function parsePartial(src: string): unknown {
  try {
    return JSON.parse(src);
  } catch {}
  const stack: string[] = [];
  const cuts: { at: number; close: string }[] = [];
  let inStr = false;
  let esc = false;
  const closers = () => stack.slice().reverse().join('');
  for (let i = 0; i < src.length; i++) {
    const c = src[i];
    if (inStr) {
      if (esc) esc = false;
      else if (c === '\\') esc = true;
      else if (c === '"') inStr = false;
      continue;
    }
    if (c === '"') inStr = true;
    else if (c === '{' || c === '[') {
      stack.push(c === '{' ? '}' : ']');
      cuts.push({ at: i + 1, close: closers() });
    } else if (c === '}' || c === ']') {
      stack.pop();
      cuts.push({ at: i + 1, close: closers() });
    } else if (c === ',') cuts.push({ at: i, close: closers() });
  }
  const tries = [inStr ? src.replace(/\\$/, '') + '"' + closers() : src + closers(), ...cuts.slice(-4).reverse().map((k) => src.slice(0, k.at) + k.close)];
  for (const t of tries) {
    try {
      return JSON.parse(t);
    } catch {}
  }
  return undefined;
}
