// Wire protocol shared by the server and the web client (JSON over one WebSocket at /ws).
import type { RunClientMessage, RunServerMessage } from './runbar/types.ts';
import { OPENCODE_PREFIX, type OpencodeModel, type OpencodeStatus } from './opencode/types.ts';
export type { OpencodeModel, OpencodeStatus, OpencodeIntegration } from './opencode/types.ts';
export { OPENCODE_PREFIX };

// Bump when a change would make an older open page misread the server (removed or reshaped fields); additive fields need no bump.
export const PROTOCOL_VERSION = 1;

export type Status = 'working' | 'idle';
// What the dock shows per session; 'done' means a turn ended while nobody was watching.
export type DockState = 'working' | 'waiting' | 'idle' | 'done';
export type Mode = 'default' | 'acceptEdits' | 'plan' | 'auto' | 'bypassPermissions';
// ultra is Codex only; Claude's menus and validation use EFFORTS.
export type Effort = 'low' | 'medium' | 'high' | 'xhigh' | 'max' | 'ultra';

export const MODES: Mode[] = ['default', 'acceptEdits', 'plan', 'auto', 'bypassPermissions'];
export const EFFORTS: Effort[] = ['low', 'medium', 'high', 'xhigh', 'max'];
export const CODEX_EFFORTS: Effort[] = [...EFFORTS, 'ultra'];
export type ClaudeEffort = Exclude<Effort, 'ultra'>;
export const claudeEffort = (e: Effort): ClaudeEffort => (e === 'ultra' ? 'max' : e);
export const MODEL_IDS = ['claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5', 'claude-fable-5-2', 'claude-fable-5-1'];
// A Codex model slug from model/list ("gpt-6-astra"); the catalog decides which ones exist.
export const CODEX_MODEL = /^(?!claude-)[a-z0-9][a-z0-9._-]{1,63}$/i;

// Which agent runs a tab's main thread; fixed once the tab has a message.
export type Provider = 'claude' | 'codex' | 'opencode';
export const PROVIDERS: Provider[] = ['claude', 'codex', 'opencode'];
export const PROVIDER_LABEL: Record<Provider, string> = { claude: 'Claude', codex: 'Codex', opencode: 'OpenCode' };
// The prefix alone is "OpenCode's default model": '' already means Codex's default, so it cannot name OpenCode's.
export const OPENCODE_DEFAULT = OPENCODE_PREFIX;
// `opencode:<providerID>/<modelID>`, or the prefix alone; model ids may hold more slashes.
export const OPENCODE_MODEL = /^opencode:([a-z0-9][\w.-]{0,63}\/[^\s/][^\s]{0,127})?$/i;
let claudeCatalogIds = new Set<string>();
export function registerClaudeModels(models: ClaudeModel[]) {
  claudeCatalogIds = new Set(models.flatMap((m) => [m.id, m.alias]));
}
export const providerOf = (model: string): Provider => (model.startsWith(OPENCODE_PREFIX) ? 'opencode'
  : claudeCatalogIds.has(model) || MODEL_IDS.includes(model) || model.startsWith('claude-') || /^(default|opus|sonnet|haiku|fable)(\[.*\])?$/.test(model) ? 'claude' : 'codex');
// Efforts each provider's settings accept; OpenCode's come from the model's variants, so the full list.
export const PROVIDER_EFFORTS: Record<Provider, Effort[]> = { claude: EFFORTS, codex: CODEX_EFFORTS, opencode: CODEX_EFFORTS };
// What the client may offer on a tab; Codex lacks the Claude Code features below.
export type Caps = { remote: boolean; mcpMenu: boolean; slash: boolean; voiceInput: boolean; handoff: boolean; deepExplain: boolean };
export const PROVIDER_CAPS: Record<Provider, Caps> = {
  claude: { remote: true, mcpMenu: true, slash: true, voiceInput: true, handoff: true, deepExplain: true },
  // Dictation runs on the server's Claude Code engine, so every provider has it.
  codex: { remote: false, mcpMenu: false, slash: false, voiceInput: true, handoff: false, deepExplain: false },
  opencode: { remote: false, mcpMenu: false, slash: false, voiceInput: true, handoff: false, deepExplain: false },
};

export type CodexSpeed = 'standard' | 'fast';
// advisor: Claude consults ADVISOR_MODEL at key moments; per tab, off on every new tab.
export type Settings = { mode: Mode; model: string; effort: Effort; speed?: CodexSpeed; codexAgentSpeed?: CodexSpeed; advisor?: boolean };
export const ADVISOR_MODEL = 'fable';
export type AdvisorState = 'consulting' | 'reviewed' | 'declined' | 'unavailable';
// One advisor call's own tokens; costUsd is estimated from the turn's per-model cost. billing: the plan state the CLI reported then.
export type AdvisorUsage = { input: number; output: number; costUsd: number | null };
export type AdvisorBilling = 'plan' | 'credits';
export type ProviderDefaults = Record<Provider, Settings>;
export type ClaudeModel = { id: string; alias: string; name: string; description: string; efforts: Effort[] };
// How replies are written: stretchtext (`{{short|long}}`) or full text with a TL;DR on long ones. A browser pref.
export type ReplyStyle = 'stretch' | 'summary';
export const REPLY_STYLES: ReplyStyle[] = ['stretch', 'summary'];
// Which stretches of the last reply the reader opened (short forms), sent with the next message.
export type StretchSeen = { opened: string[]; unopened: string[] };

// Whether the CLI can run: cli is the `claude` on PATH; loggedIn comes from the binary the SDK spawns.
// email and plan ("Claude Max") are for the local user's eyes only, never logged.
export type ConnectStatus = { cli: { path: string; version: string | null } | null; loggedIn: boolean; method: string | null; email: string | null; plan: string | null; error: string | null; checkedAt: number };
// `claude auth login` run by the server: url appears once the CLI prints it; error is the CLI's last failure line.
export type LoginState = { state: 'idle' | 'starting' | 'waiting' | 'verifying' | 'signing-out'; url: string | null; error: string | null };
// Codex, the second provider: installed and version come from `codex --version`, the rest from the app-server's account/read.
// resetsAt is in ms. email and plan are for the local user's eyes only, never logged.
export type CodexLimitWindow = { usedPercent: number; windowMins: number | null; resetsAt: number | null };
export type CodexStatus = {
  installed: boolean; version: string | null; versionOk: boolean; testedVersion: string;
  signedIn: boolean; method: 'chatgpt' | 'apiKey' | null; email: string | null; plan: string | null;
  limits: { primary: CodexLimitWindow | null; secondary: CodexLimitWindow | null } | null;
  error: string | null; checkedAt: number;
};
// browser gets a page whose callback lands on this machine; device gets a page and a one-time code, for remote machines.
export type CodexLoginFlow = 'browser' | 'device';
export type CodexLoginState = { state: 'idle' | 'starting' | 'waiting' | 'signing-out'; flow: CodexLoginFlow | null; url: string | null; code: string | null; error: string | null };
export type CodexModel = {
  serviceTiers?: { id: string; name: string; description: string }[];
  id: string; model: string; name: string; description: string; isDefault: boolean;
  efforts: string[]; defaultEffort: string; multiAgent: 'v1' | 'v2' | null; images: boolean;
};
export const codexFast = (model: CodexModel | undefined) => model?.serviceTiers?.some((t) => t.id === 'priority') === true;
// A new tab on Codex: the catalog default, keeping the effort when that model has it.
export function codexDefault(models: CodexModel[], s: Settings): Settings | null {
  const m = models.find((x) => x.isDefault) ?? models[0];
  if (!m) return null;
  const efforts = CODEX_EFFORTS.filter((e) => m.efforts.includes(e));
  const effort = efforts.includes(s.effort) ? s.effort : efforts.includes(m.defaultEffort as Effort) ? (m.defaultEffort as Effort) : (efforts[0] ?? 'medium');
  return { mode: s.mode, model: m.id, effort, speed: s.speed ?? 'standard', codexAgentSpeed: s.codexAgentSpeed ?? 'standard' };
}
// An OpenCode model's variants that are app efforts; the others cannot be picked yet.
export const opencodeEfforts = (m: OpencodeModel): Effort[] => CODEX_EFFORTS.filter((e) => m.efforts.includes(e));
export type ConfigLanguage = 'en' | 'pt-BR';
// Lite trims background work and visual extras for slower machines.
export const PERF_PROFILES = ['standard', 'lite'] as const;
export type PerfProfile = (typeof PERF_PROFILES)[number];
// Where a session's browser work runs: the Browser panel's windowless Chrome, or the user's own through Claude in Chrome.
export const BROWSER_CHOICES = ['background', 'chrome'] as const;
export type BrowserChoice = (typeof BROWSER_CHOICES)[number];
// What a new session starts with; ask shows the choice card on its first browser call.
export const BROWSER_DEFAULTS = ['ask', ...BROWSER_CHOICES] as const;
export type BrowserDefault = (typeof BROWSER_DEFAULTS)[number];
// Where a render_ui picture, ask_prototype page or replay is built: in the main turn, or by a background subagent.
export const VISUAL_WHERE = ['here', 'background'] as const;
export type VisualWhere = (typeof VISUAL_WHERE)[number];
// The saved choice; ask shows the visual_mode card each time until one is remembered.
export const VISUAL_BUILDS = ['ask', ...VISUAL_WHERE] as const;
export type VisualBuild = (typeof VISUAL_BUILDS)[number];
export const VISUAL_KINDS = ['render_ui', 'ask_prototype', 'replay'] as const;
export type VisualKind = (typeof VISUAL_KINDS)[number];
// What the model is about to build, and what the visual_mode card sent back.
// saved and saveError come only from the server, once a remembered pick was written to the config file.
// figure: the model offers an isometric figure (tarcsweb:iso-figure), picked per visual; fixed: where is already saved, so only that is asked.
export type VisualModeSpec = { visual: VisualKind; title: string; figure?: boolean; fixed?: VisualWhere };
// skipped: the user closed the card to reply in the chat; where is then unused.
export type VisualModeAnswer = { where: VisualWhere; remember: boolean; figure?: boolean; saved?: boolean; saveError?: string; skipped?: true };
// What the server knows about the machine it runs on; the client scores it to decide whether to suggest Lite. Missing values are null.
export type MachineFacts = {
  totalMemory: number; constrainedMemory: number | null; freeMemory: number | null; cpus: number; cpuModel: string | null;
  platform: string; arch: string; wsl: boolean; rosetta: boolean;
};
// The editable part of the config file; the ntfy topic is shown to the local user only.
// handoffAt is the threshold in effect, null when off. perf is the saved choice, null when never chosen; perfForced means CW_PROFILE overrides it.
export type SettingsView = {
  groupAutoCleanup: boolean;
  linkRelay?: string;
  linkRelayForced?: boolean;
  language: ConfigLanguage; ntfy: { topic: string; server: string } | null; handoffAt: number | null; youShouldKnow: boolean;
  // What agents reply and write in. Follows the interface language until set.
  agentLanguage?: ConfigLanguage;
  claimAutoCheck?: boolean;
  claimCheckers?: ClaimChecker[];
  // Legacy settings clients still read this name.
  claimCheck?: boolean;
  // The handoff before an idle session's prompt cache expires; absent from older servers.
  idleHandoff?: boolean;
  // Claude sessions run tool calls through the code tool; absent from older servers.
  codeMode?: boolean;
  // Hooks may swap a command for another inside code programs (false: they still block, but the command runs as written).
  codeHookRewrites?: boolean;
  // The tarcs-tutor prompt and ask_predict tool are on; absent from older servers.
  tutor?: boolean;
  showReasoning?: boolean;
  // Screen and sleep held while sessions work; absent from older servers.
  keepAwake?: boolean;
  perf: PerfProfile | null; perfForced: boolean; path: string;
  // What a new session starts with; absent from older servers.
  defaults?: Settings;
  providerDefaults?: ProviderDefaults;
  browserDefault?: BrowserDefault;
  browserEngine?: 'cef' | 'chrome';
  // The voice of a voice call; null keeps Codex's default.
  callVoice?: CallVoice | null;
  recapRenderer?: 'kokoro' | 'codex';
  recapVoice?: CallVoice | null;
  visualBuild?: VisualBuild;
  // The view engine; absent until one is chosen (the first launch asks).
  openMode?: OpenMode;
  // Ask for the engine at every launch instead of opening the saved one.
  askEngine?: boolean;
  // The engines this machine can open; absent from older servers.
  engines?: EngineInfo[];
  shell?: ShellInfo;
};
// The view engine. desktop is the Tauri window; chrome-* open the user's browser at the server's URL; native is the GPUI client.
export const OPEN_MODES = ['desktop', 'chrome-app', 'chrome-tab', 'native'] as const;
export type OpenMode = (typeof OPEN_MODES)[number];
export const OPEN_MODE_LABEL: Record<OpenMode, string> = { desktop: 'Desktop window', 'chrome-app': 'Browser app window', 'chrome-tab': 'Browser tab', native: 'Native (Rust)' };
// reason says why an engine cannot be picked on this machine.
export type EngineInfo = { mode: OpenMode; available: boolean; reason?: string };
// Who hosts this server. tauri: the desktop app started it (CW_SHELL=tauri); service: a terminal, systemd or launchd.
// chrome is the label of the user's Chrome found on this machine, null when none was found.
export type ShellInfo = { kind: 'tauri' | 'service'; os: 'linux' | 'mac' | 'windows' | 'other'; chrome: string | null; voiceHelper?: { available: boolean; reason?: 'chrome-missing' } };
// Only the keys being changed; ntfy true makes a random topic, false clears it. handoffAt false turns it off.
// defaults never saves Bypass; providerDefaults does, from Settings › New sessions. callVoice null goes back to Codex's default.
export type SettingsPatch = {
  linkRelay?: string;
  showReasoning?: boolean;
  providerDefaults?: Partial<ProviderDefaults>;
  claimAutoCheck?: boolean;
  claimCheckers?: ClaimChecker[];
  groupAutoCleanup?: boolean; language?: ConfigLanguage; agentLanguage?: ConfigLanguage; ntfy?: boolean; handoffAt?: number | false; idleHandoff?: boolean; codeMode?: boolean; codeHookRewrites?: boolean; tutor?: boolean; keepAwake?: boolean; youShouldKnow?: boolean; claimCheck?: boolean; perf?: PerfProfile; browserAgents?: boolean; defaults?: Settings;
  browserDefault?: BrowserDefault; callVoice?: CallVoice | null; visualBuild?: VisualBuild;
  browserEngine?: 'cef' | 'chrome';
  recapRenderer?: 'kokoro' | 'codex'; recapVoice?: CallVoice | null;
  openMode?: OpenMode; askEngine?: boolean;
};
// The voices every Codex accepts on realtime v3 (its v1 list); the picker uses them when the installed Codex's own list cannot load.
export const CALL_VOICES = ['juniper', 'maple', 'spruce', 'ember', 'vale', 'breeze', 'arbor', 'sol', 'cove'] as const;
// Any voice Codex lists (thread/realtime/listVoices), so a plain string.
export type CallVoice = string;

// The app's own releases (server/update.ts). canUpdate is false for a git clone or a dev server, and why says how to update instead.
// checkError is a quiet note (offline, rate limit); run is the last in-app update, with the failure reason in message.
export type UpdateStep = 'downloading' | 'installing' | 'checking' | 'restarting' | 'done' | 'failed';
export type UpdateRun = { step: UpdateStep; tag: string; at: number; message: string };
export type UpdateStatus = {
  current: string;
  repo: string;
  latest: { tag: string; version: string; url: string } | null;
  available: boolean;
  canUpdate: boolean;
  why: string | null;
  checking: boolean;
  checkedAt: number | null;
  checkError: string | null;
  run: UpdateRun | null;
  log: string;
};
export type VoiceAudioMessage =
  | { type: 'voice-audio'; id: string; state: 'start'; voice: string | null; token: string; timeoutMs: number; maxBytes: number; tailMs: number }
  | { type: 'voice-audio'; id: string; state: 'answer'; sdp: string }
  | { type: 'voice-audio'; id: string; state: 'stop' };

// Rich tool calls: the mods' visuals and the app's own MCP tools, rendered as frames instead of rows.
export type DiffLine = ['-' | '+' | ' ', string];
export type DiffDetail = { kind: 'diff'; path: string; add: number; rm: number; lines: DiffLine[]; more: number; created: boolean };
export type ChartType = 'bar' | 'line' | 'area' | 'stat';
export type ChartSpec = { type: ChartType; title: string; unit: string; labels: string[]; series: { name: string; values: number[] }[] };
export type Align = 'left' | 'right' | 'center';
export type TableSpec = { title: string; note: string; columns: string[]; rows: string[][]; align: Align[] };
export type StepStatus = 'todo' | 'doing' | 'done';
export type PlanSpec = { title: string; steps: { text: string; status: StepStatus }[] };
export type ChoiceSpec = { question: string; options: { label: string; description: string }[] };
// A non-choice question takes one typed value (in RoundPick.note) and has no options; saved rounds without kind are choice.
export type RoundKind = 'choice' | 'text' | 'number' | 'path';
// recommended is an option index (never preselected); suggested is a typed question's answer (never prefilled); why explains either.
export type RoundQuestion = {
  title: string; setup: string; options: { label: string; description: string }[]; recommended: number | null; why: string; kind?: RoundKind; placeholder?: string; suggested?: string;
};
export type RoundSpec = {
  title: string; questions: RoundQuestion[];
  // ask_predict's static picture of the situation, drawn above the questions.
  visual?: { html: string; width: number; height: number };
};
// One ask_round answer: a picked option, a note, both, or neither (unanswered).
export type RoundPick = { option: number | null; note: string };

// Practice mode (notes/tutor/practice-mode-spec.md). The server owns the block; clients render this key-free snapshot.
export type PracticePhase = 'waiting' | 'open' | 'closing' | 'closed';
export type PracticeDash = 'pending' | 'ready' | 'answered' | 'returning';
export type PracticeMark = 'understood' | 'again' | 'not-yet' | 'skipped';
export type PracticeItemView = {
  id: string; question: string; options: string[];
  figure: { html: string; width: number; height: number; alt: string };
  // Hint steps revealed so far, oldest first; cue: the figure's data-cue to outline once a hint shows.
  hints: string[]; cue: string;
  // Options already ruled out on this item (each pick that missed), and the last pick's outcome.
  missed: number[]; picked?: { option: number; right: boolean };
  // Only after a right answer.
  rule?: string;
  returning: boolean; teach?: string;
  // The learner opened Hint before answering, so a right answer will not count as unaided.
  assisted: boolean; reason?: string;
};
export type PracticeClosing = {
  rows: { concept: string; title: string; mark: PracticeMark }[];
  unsolved: { question: string; answer: string; explain: string; review: string }[];
  summary?: string; saved?: boolean;
};
export type PracticeView = {
  blockId: string; topic: string; concepts: { id: string; title: string }[]; lang: string; mode: 'practice' | 'check';
  phase: PracticePhase;
  dashes: { state: PracticeDash; current: boolean }[];
  // The wait line for the current slot when its item has not arrived; stage null = no current-step highlight.
  step?: { n: number; stage: 0 | 1 | 2 | null };
  item?: PracticeItemView;
  closing?: PracticeClosing;
  startedAt: number;
};
// ask_round's error when the round was cancelled; any other error is a rejected call the card shows.
export const ROUND_CANCELLED = 'The user did not answer.';
// What the user sent from an ask_prototype card: named controls merged with window.proto.set values; dropped keys did not fit the cap.
// variant: the label of the variant picked; comments: notes the user pinned to elements of the page.
export type ProtoAnswer = { values: Record<string, unknown>; note: string; dropped?: string[]; variant?: string; comments?: ProtoComment[] };
// on: what the element reads as (`<button.primary> "Apply"`); selector finds it again in the page.
export type ProtoComment = { variant?: string; on: string; selector: string; text: string };
export const PROTO_COMMENTS_MAX = 30;
// Field lengths the server accepts; the card keeps under them, since a refused answer never reaches the model.
export const PROTO_COMMENT_LEN = { on: 300, selector: 4000, text: 2000 };
export const PROTO_VARIANTS_MAX = 4;
// ask_checklist: items the user may tick; recommended ones are marked, never pre-ticked.
export type ChecklistSpec = { title: string; items: { label: string; note: string; recommended: boolean }[] };
// What an ask_checklist card sent: ticked item indexes, ascending; no ticks and no note means "reply in chat".
export type ChecklistAnswer = { ticked: number[]; note: string };
export const CHECKLIST_MAX = 20;
// Largest page open-html takes (UTF-16 units). Heavy \uXXXX escaping can still outgrow the socket's 40 MiB frame
// (maxPayload in index.ts), so the client also checks the sent message against TAB_BYTES_MAX.
export const TAB_HTML_MAX = 8 << 20;
export const TAB_BYTES_MAX = 32 << 20;
// wrote: KB of a visual's or prototype's input streamed so far, set only on its building card while the call streams.
export type RichDetail =
  // fit 'content': the page reflows at the column width and reports its own height; absent keeps the fixed, scaled canvas.
  | { kind: 'visual'; html: string; width: number; height: number; durationMs: number; title: string; interactive: boolean; wrote?: number; fit?: 'content' }
  // ask_prototype: a live page the user tunes, sized like render_ui; question says what to tune or pick.
  // variants replace html with 2-4 pages shown side by side; placeholders names what will not ship as drawn.
  // styled: the pages link the project's own stylesheets, so they keep the light base instead of following the app's theme.
  | { kind: 'prototype'; html: string; width: number; height: number; title: string; question: string; variants?: { label: string; html: string }[]; placeholders?: string; wrote?: number; styled?: true }
  | { kind: 'replay'; title: string; page: number }
  | { kind: 'chart'; chart: ChartSpec }
  | { kind: 'table'; table: TableSpec }
  | { kind: 'plan'; plan: PlanSpec }
  | { kind: 'choice'; choice: ChoiceSpec }
  | { kind: 'round'; round: RoundSpec }
  // practice_open's row: reopens Focus while the block runs; its result's closing lines draw the outcome after.
  | { kind: 'practice'; blockId: string; topic: string; concepts: { id: string; title: string }[] }
  // practice_offer's chips under a reply.
  | { kind: 'practice-offer'; topic: string; concept: string; title: string; questions: number }
  | { kind: 'checklist'; checklist: ChecklistSpec }
  // visual_mode's card, pushed by the server (no tool_use of its own): where to build the next visual.
  | { kind: 'visual-mode'; mode: VisualModeSpec }
  | { kind: 'image'; prompt: string; count: number }
  // show_image: signed pictures, videos and PDFs come in the result's images, in order.
  // paths: every requested file (path first), only when the call asked for more than one; old entries have none.
  | { kind: 'picture'; path: string; caption: string; paths?: string[] }
  // ask_upload: accept holds normalized patterns (see acceptsFile).
  | { kind: 'upload'; prompt: string; accept: string[] }
  // A content tool's job card; content-job messages keep it current.
  | { kind: 'content-job'; job: ContentJob }
  | { kind: 'review'; review: ReviewSpec };
export type ToolDetail = DiffDetail | RichDetail;
export type ShownMediaKind = 'video' | 'pdf' | 'audio';
// Keep the original name for display and the session copy for opening outside.
export type GenImage = { src: string; path: string; kind?: ShownMediaKind; localPath?: string };

export type ReviewAsset = {
  id: string;
  revision: number;
  kind: 'video' | 'image' | 'audio';
  path: string;
  sha256: string;
  createdAt: number;
  source?: { provider: string; model?: string; costMicroUsd?: number; jobId?: string };
};

// time-range: a video stretch, presentation timestamps of its first and last shown frames (endUs > startUs).
export type ReviewAnchor =
  | { kind: 'time'; ptsUs: number; streamId?: number }
  | { kind: 'time-range'; startUs: number; endUs: number; streamId?: number }
  | { kind: 'range'; startSample: number; endSample: number; sampleRate: number }
  | { kind: 'point'; x: number; y: number; w?: number; h?: number };

// chosenRevision tells revisions of one asset apart; older answers name the asset only.
export type ReviewPick = { id: string; candidates: { assetId: string; revision: number }[]; chosen: string; chosenRevision?: number; note?: string; at: number };
export type ReviewComment = {
  id: string; assetId: string; revision: number; anchors: ReviewAnchor[];
  text: string; author: 'owner' | 'agent'; at: number; resolved?: boolean;
};

// Content tools. Money is integer micro-USD; month is local 'YYYY-MM'.
export type ContentKind = 'video' | 'image' | 'voice' | 'sfx' | 'music' | 'transcript';
// key says where the value lives, never the value. balance: the provider's own free read, as display text.
// zeroMeansPlan: cap 0 means "use the plan's credits"; otherwise cap 0 means "ask before any spend".
export type ContentProviderView = {
  id: string; label: string; kinds: ContentKind[]; key: 'keyring' | 'file' | 'missing';
  capMicroUsd: number; spentMicroUsd: number; reservedMicroUsd: number; month: string; zeroMeansPlan?: boolean;
  // Plan credits settled this month, for providers that bill in credits.
  spentCredits?: number;
  balance?: string | null; error?: string | null;
};
export type ContentJobState = 'awaiting-approval' | 'queued' | 'running' | 'done' | 'failed' | 'cancelled';
// approval: why it waits (a paid step, or the monthly cap). output: a non-asset file such as a transcript.
export type ContentJob = {
  id: string; sessionId: string | null; toolUseId?: string; project: string;
  provider: string; model?: string; kind: ContentKind; title: string; state: ContentJobState;
  estimateMicroUsd: number; costMicroUsd?: number; free?: boolean;
  // Plan credits the provider reported (ElevenLabs), shown instead of dollars.
  creditsUsed?: number;
  approval?: { reason: 'step' | 'cap'; text: string };
  progress?: number; assetId?: string; revision?: number; output?: string; error?: string;
  createdAt: number; endedAt?: number;
};
// url is signed; size and duration come from the saved file when known.
export type ContentRevisionView = ReviewAsset & { url: string; bytes: number; note?: string; durationMs?: number; width?: number; height?: number };
export type ContentNote = { id: string; at: number; author: 'owner' | 'agent'; text: string; revision?: number };
// revisions: oldest first.
export type ContentAssetView = {
  id: string; project: string; title: string; kind: ReviewAsset['kind'];
  revisions: ContentRevisionView[]; notes: ContentNote[]; createdAt: number; updatedAt: number;
};
// content_review's card: pick chooses one of the candidates; comments pin to anchors on any of them.
// text: words approved with them (a caption, a script, an outline); a text-only review has no candidates.
export type ReviewSpec = { title: string; question?: string; pick: boolean; text?: string; candidates: ContentRevisionView[] };
export const REVIEW_TEXT_MAX = 12_000;
export type ReviewAnswer = { pick?: ReviewPick; comments: ReviewComment[]; note?: string };
export const REVIEW_CANDIDATES_MAX = 6;
export const REVIEW_COMMENTS_MAX = 40;
// A file the user gave ask_upload, saved at path; src is a signed URL for pictures only.
export type AskedFile = { path: string; name: string; bytes: number; src?: string };
export const ASK_UPLOAD_MAX = 10;
// ask_upload's accept: ".png" matches the name, "image/*" a MIME family, anything else one MIME type; empty takes any file.
export function acceptsFile(accept: string[], name: string, mime: string) {
  if (!accept.length) return true;
  const n = name.toLowerCase();
  const m = mime.toLowerCase();
  return accept.some((p) => (p.startsWith('.') ? n.endsWith(p) : p.endsWith('/*') ? m.startsWith(p.slice(0, -1)) : m === p));
}
// One agent's file changes in one user turn; owner is its agents panel row id. The full diff loads with changes-load.
export type ChangeFile = { path: string; add: number; rm: number; created: boolean; note?: string };
// kind: 'revert' holds reverts and their undos, 'shell' files git saw change with no file tool behind them.
export type ChangeCard = { id: string; turn: string; owner: string; main: boolean; name: string; files: ChangeFile[]; add: number; rm: number; more: number; kind?: 'revert' | 'shell' };
// a and b are the hunk's first line numbers before and after; note says why a file has no diff.
// lines: the old side's line count (for the last collapsed gap); revertable: a saved copy exists to go back to.
export type FileDiff = {
  path: string; add: number; rm: number; created: boolean; note: string | null; hunks: { a: number; b: number; lines: DiffLine[] }[]; truncated: boolean;
  lines?: number; revertable?: boolean;
};
// Net lines per file over the whole session; shell: only git saw it change, so the counts are against HEAD.
export type ChangeIndexFile = { path: string; add: number; rm: number; created?: boolean; shell?: true };

// A file sent with a prompt: images and PDFs go to the model as blocks, text files as text.
export type FileKind = 'image' | 'pdf' | 'text';
export type Upload = { name: string; kind: FileKind; mime: string; data: string };
// What the conversation shows for a sent file; thumb and src are signed URLs of the small and full picture.
export type Attachment = { name: string; kind: FileKind; thumb?: string; src?: string };
// A span of the prompt text [start, end) tied to an attachment; at counts files first, then pastes, from 0.
export type TextLink = { start: number; end: number; at: number };
export const IMAGE_MIMES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'];
// Why the server refuses a sent file, or null. Images and PDFs arrive as base64, text files as their text (may be empty).
// The client runs it too, so a card can say why before sending.
export function uploadProblem(f: unknown): string | null {
  if (!f || typeof f !== 'object') return 'A file could not be read';
  const u = f as Record<string, unknown>;
  if (typeof u.name !== 'string' || !u.name || u.name.length > 300) return 'A file name is empty or too long';
  const { data } = u;
  if (typeof data !== 'string') return `${u.name} could not be read`;
  const max = u.kind === 'image' ? 7_000_000 : u.kind === 'pdf' ? 30_000_000 : 2_000_000;
  const typed = u.kind === 'image' ? IMAGE_MIMES.includes(u.mime as string) : u.kind === 'pdf' ? u.mime === 'application/pdf' : u.kind === 'text' && typeof u.mime === 'string';
  if (!typed) return `${u.name} is not a supported file type`;
  if (!data && u.kind !== 'text') return `${u.name} is empty`;
  return data.length > max ? `${u.name} is too large` : null;
}
// Longest side of the server thumbnail a signed image URL serves with ?w=THUMB_SIDE.
export const THUMB_SIDE = 640;

type OwnEvent =
  // pastes: long pasted blocks sent with the prompt, shown as chips.
  // queued: sent while Claude works; it waits until the CLI picks it up ('delivered').
  // stopped: interrupted before Claude answered it. phone: sent through Remote Control (Claude app or claude.ai).
  | { type: 'user'; id: string; text: string; origin?: SessionOrigin; pastes?: string[]; files?: Attachment[]; links?: TextLink[]; queued?: boolean; stopped?: boolean; phone?: boolean; paired?: true }
  // paired: the user sent it from the session that controls this one; its model reads a plain message.
  | { type: 'delivered'; id: string }
  | { type: 'unqueued'; id: string; unsent?: true; retryable?: boolean }
  | { type: 'text'; id: string; delta: string }
  | { type: 'thinking-delta'; id: string; delta: string; since: number }
  | { type: 'thinking'; id: string; text: string; since?: number; end?: number }
  // verb is the row label ("read", "edit", "run"); partial calls are still streaming their input; fold hides
  // this call inside the rich item with that id (a Read of a render_ui picture).
  // desc: the plain-words description the agent gave a Bash call.
  // parent: the code call that ran this one inside its program; the row nests under it.
  | { type: 'tool'; id: string; name: string; verb: string; summary: string; desc?: string; detail?: ToolDetail; partial?: boolean; fold?: string; replaces?: string; parent?: string }
  // choice is the picked option index for ask_choice (old transcripts only; null when nobody answered); png is a render_ui picture.
  // round holds ask_round's answers in question order (null when the round was cancelled); proto and checklist are ask_prototype's and ask_checklist's, the same way.
  // images: files shown by generate_image or show_image. ms: generation time. brief: a failed command's telling output line.
  // video: the recording browser_record saved. uploads: the files the user gave ask_upload. pagePngs: a replay's rendered pages, by page id.
  // theme: a render_ui or ask_prototype page made with the theme tokens, so it follows the app's theme; older results have none.
  | {
      type: 'tool-result'; id: string; error: string | null; choice?: number | null; answer?: string; round?: RoundPick[] | null; roundExtra?: string; proto?: ProtoAnswer | null; checklist?: ChecklistAnswer | null; png?: string; img?: string;
      visualMode?: VisualModeAnswer | null; images?: GenImage[]; ms?: number; brief?: string; video?: BrowserVideo; uploads?: AskedFile[]; pagePngs?: ReplayPng[]; theme?: 'auto';
      // review: content_review's answer (null when cancelled). job: a content tool's job as it ended.
      review?: ReviewAnswer | null; job?: ContentJob;
      // parent: set on calls made inside a code program, as on their tool event.
      parent?: string;
      // practice_open's late result: the block's closing data, read back from practice_wait's ended lines.
      practice?: PracticeClosing;
    }
  // id is the tool_use id, so the card replaces that tool's line.
  // questions: an AskUserQuestion call; plan: an ExitPlanMode call waiting for approval, back the mode it returns to by default.
  // always: the card also offers allowing it for the rest of the asking agent's session (Codex approvals).
  // command: a Bash call's whole command (capped at 20k), when the one-line summary cuts or flattens it.
  | { type: 'permission'; id: string; tool: string; summary: string; command?: string; title?: string; defaultToNo?: boolean; detail?: DiffDetail; questions?: Question[]; plan?: string; back?: Mode; always?: true }
  // elsewhere: answered on the phone through Remote Control first, so allow says nothing.
  // cancelled: the asker stopped waiting (a Codex agent stopped, or Codex settled the request itself).
  | { type: 'permission-resolved'; id: string; allow: boolean; reply?: AskReply; elsewhere?: boolean; cancelled?: true }
  | { type: 'turn-end'; ok: boolean; subtype: string }
  | { type: 'status'; state: Status }
  | { type: 'error'; message: string }
  // Haiku's short summary of a long answer; id is that answer's text item.
  | { type: 'tldr'; id: string; text: string; words: number }
  // A plain explanation of a failed Bash call; id is the tool_use id.
  | { type: 'tool-note'; id: string; text: string }
  // Sent again with the same id each time that agent's changes grow.
  | ({ type: 'changes' } & ChangeCard)
  // A turn the agent started on its own, sent before its first row; from: what woke it, oldest first (empty when unknown).
  | { type: 'wake'; id: string; from: Wake[] }
  // A turn an agent's report started ended with no real reply; hide: its placeholder text rows, which this notice replaces.
  | { type: 'quiet'; id: string; hide?: string[] }
  // The tab moved to the other provider at this point of its conversation; drawn by the app, never sent to a model.
  | { type: 'provider-switch'; id: string; from: ProviderSide; to: ProviderSide }
  // An advisor call, sent again with the same id as it ends and its usage lands. since: when it started (ms);
  // error: the API's error code when unavailable; text: readable advice (some advisors return it encrypted).
  | { type: 'advisor'; id: string; state: AdvisorState; since: number; model?: string; error?: string; text?: string; usage?: AdvisorUsage; billing?: AdvisorBilling }
  // The commander's own rows, drawn by the app and never sent to its model. Sent again with the same id while
  // consecutive notes of one kind collapse into it.
  | { type: 'cmdr-note'; id: string; note: CmdrNote }
  // A session-link milestone drawn as a divider line ("Ana unlinked · 17:52"); never sent to a model.
  | { type: 'link-mark'; id: string; text: string; at: number }
  // A message this session's agent wrote for a paired session; only the user's pair-send delivers it. Sent again with the same id.
  | PairDraft
  // A paired session ended a turn a pair-send started; drawn by the app, and it never starts a turn here.
  // text: the whole final report; summary: its first lines, at most 3, for the card (absent on old saves).
  | { type: 'pair-result'; id: string; target: string; name: string; ok: boolean; text: string; summary?: string[] }
  | { type: 'receipt'; id: string; receipt: TurnReceipt }
  // A background command that ended on its own soon after starting, with a non-zero code. taskId opens its log (proc-log).
  | ({ type: 'proc-exit'; id: string } & EarlyExit);

// Run metrics: open calls past their category's time limit are stuck.
export const TOOL_CATEGORIES = ['browser', 'build', 'devserver', 'capture', 'agent', 'shell', 'file', 'web', 'mcp', 'user', 'code', 'other'] as const;
export type ToolCategory = (typeof TOOL_CATEGORIES)[number];
export type ToolOutcome = 'ok' | 'error' | 'timeout' | 'interrupted';
// One call as stored; an open call has end, ms and outcome null. label: the short line shown (a tool name or a command).
// parent: the code program that ran it. background: a run_in_background command, never stuck.
export type ToolRun = {
  id: string; sessionId: string; turn: string; provider: Provider; tool: string; server?: string; category: ToolCategory; label: string;
  start: number; end: number | null; ms: number | null; outcome: ToolOutcome | null; parent?: string; background?: true; stuck?: true;
};
// The oldest call of a session open past its limit; the clients count "for N min" from since.
export type StuckCall = { id: string; tool: string; label: string; category: ToolCategory; since: number; limitMs: number };
export type EarlyExit = { name: string; code: number; ms: number; at: number; taskId?: string };
// One turn's tool time. spans: newest turns' calls, capped (more: how many were cut); totals: ms per category with overlaps
// merged; model: the turn's time with no call open.
export type TurnSpan = { id: string; category: ToolCategory; tool: string; label: string; start: number; end: number | null; outcome: ToolOutcome | null; stuck?: true };
export type TurnTimeline = { turn: string; prompt: string; start: number; end: number | null; spans: TurnSpan[]; more: number; totals: Partial<Record<ToolCategory, number>>; model: number };
export type IncidentKind = 'stuck' | 'timeout' | 'early-exit';
// open: the call is still running. logs: files tied to it (a command's output, a browser console log).
export type Incident = {
  id: string; kind: IncidentKind; sessionId: string; sessionName: string; provider: Provider; tool: string; label: string; category: ToolCategory;
  at: number; ms: number | null; outcome: ToolOutcome | null; open: boolean; logs: { label: string; path: string }[]; issue?: { url: string; number: number };
};
// week: its Monday, YYYY-MM-DD (local time). n: calls that week.
export type MetricWeek = { n: number; p50: number; p95: number };
// key: a tool name or `category:<c>`. weeks follows MetricsCompare.weeks; null where there were no calls.
// regression: the newest week's p95 is ratio times the baseline (median p95 of the weeks before), both with enough calls.
export type MetricRow = { key: string; label: string; category: ToolCategory; weeks: (MetricWeek | null)[]; regression?: { week: string; ratio: number; base: number } };
// since: the oldest stored call (null when none); minN: calls a week needs before its numbers count.
export type MetricsCompare = { weeks: string[]; rows: MetricRow[]; since: number | null; total: number; minN: number };
export type IncidentDryRun = { repo: string; command: string; title: string; body: string };

export type ReceiptCheck = { command: string; status: 'ran' | 'passed' | 'failed' };
export type ReceiptPlan = { done: number; total: number };
export type TurnReceipt = { ms: number; files: ChapterFile[]; add: number; rm: number; plan?: ReceiptPlan; checks: ReceiptCheck[] };

// text becomes what the user sent, edits included; queued: the target was working when it was sent;
// held: the target's handoff holds it until the handoff ends. open: sending it opens a new paired session, with text
// as its handoff; target stays "" until then.
// auto: went out under the controller's Autopilot without a card; clients draw it as a compact row that expands.
export type PairDraft = { type: 'pair-draft'; id: string; target: string; name: string; account?: string; text: string; files?: Attachment[]; state: 'pending' | 'sent' | 'queued' | 'held' | 'discarded' | 'failed'; error?: string; brief?: PairBrief; open?: PairOpen; auto?: true };
// Where a drafted paired session opens: folder, model and effort, its own worktree or not, and the user's request.
// account: the Claude account id it opens in; absent means the account that owns the folder (accountForFolder).
export type PairOpen = { folder: string; model: string; effort: string; worktree: boolean; instruction: string; account?: string };
// What the controller says the draft covers, checked by the user on the card: the user's points, the skills it names
// with why, the skill search it ran, and what it added on its own. eval: the user chose a grading step for this handoff.
export type PairBrief = { points: string[]; skills: { name: string; why: string }[]; search: string; added: string[]; eval?: boolean };

// The commander's conversation only: another session's card, drawn there as it is in its own tab. id is
// "<sessionId>:<the card's id there>" and event is that session's own event. cmdr-relay-end: the ask stopped waiting unanswered.
export type RelayFrom = { sessionId: string; name: string; cwd: string };
export type RelayedEvent = Extract<OwnEvent, { type: 'tool' | 'tool-result' | 'permission' | 'permission-resolved' | 'text' }>;
export type RelayEvent = { type: 'cmdr-relay'; id: string; from: RelayFrom; event: RelayedEvent } | { type: 'cmdr-relay-end'; id: string };
export type ServerEvent = OwnEvent | RelayEvent;

// A session a commander note names; text says what happened, as a phrase after its name ("finished"); at is when.
export type CmdrRef = { sessionId: string; name: string; text: string; at: number };
// Who settled a pinned ask: the user, the phone (Remote Control), nobody (its asker stopped waiting) or the commander
// under auto-approve.
export type CmdrAnswerBy = 'you' | 'phone' | 'cancelled' | 'commander';
// ask: started waiting on the user; failed: failed, stopped or cut off by a restart; done: finished its turn.
// answered: one pinned ask settled; command is what it wanted to run. allow is null when the decision is not known
// here (the phone answered it). reason: the commander's one sentence, on its own answers only.
// handoff: the commander moved to the other provider at this point of its conversation.
export type CmdrSide = ProviderSide;
export type CmdrNote =
  | { kind: 'ask' | 'failed' | 'done'; refs: CmdrRef[] }
  | { kind: 'handoff'; from: CmdrSide; to: CmdrSide }
  | { kind: 'answered'; ref: CmdrRef; allow: boolean | null; by: CmdrAnswerBy; tool: string; command: string; reason?: string };

// What woke the agent: a finished agent, a background command, a monitor event, or another notification (via null).
export type Wake = { via: 'agent' | 'command' | 'monitor' | null; name: string };

// One side of a tab's provider change: the provider and the model it ran or runs on.
export type ProviderSide = { provider: Provider; model: string };

// at: epoch ms when the server emitted it, or the transcript time in resumed history. Later chunks of a text block omit it.
export type TimedEvent = ServerEvent & { at?: number };
export type SeqEvent = TimedEvent & { seq: number; sessionId: string };

// A row holding search matches: id is the event id the client keys the row by, seq where it sits (for history-load), n the matches in it.
export type FindHit = { id: string; seq: number; n: number };

// Watch mode's compact timeline of the whole transcript, loaded with watch-load. No text, diffs or images.
// s: the file path for file tools, else a one-line summary; end: when the call's result came; turn-end ids are synthetic.
// desc: a Bash call's own description; why: the telling output line of a failed command.
// text: s is the first sentence, goal a reply's "Objective:" line. note (subagents only): a progress step s, d done of n.
// out, exit (Codex agents' commands only): the output's last lines and the exit code.
// t (agent-activity replies only): a text's whole body; cut: t stops at its cap. Older ones may drop t and keep s.
// mid (agent activity): the message a text belongs to, the id AgentText.live carries while it streams.
export type WatchKind = 'user' | 'text' | 'tool' | 'plan' | 'agent' | 'permission' | 'error' | 'turn-end' | 'note';
export type WatchEntry = {
  k: WatchKind; id: string; at: number | null; end?: number;
  verb?: string; s?: string; desc?: string; why?: string; add?: number; rm?: number; created?: true; err?: true;
  plan?: PlanSpec; state?: AgentState; goal?: string; d?: number; n?: number; out?: string; exit?: number; t?: string; cut?: true; mid?: string;
};
// A subagent's own transcript, keyed by its spawning Agent tool_use id. rev is the watch-subs cursor; more counts the
// actions dropped before entries (the server keeps the newest few hundred). Entries are all kept, or only those changed since the cursor.
export type WatchSub = { aid: string; rev: number; more: number; entries: WatchEntry[] };
// page echoes the request's before; before is the cursor for the next older page, null once this page reaches the start.
// subs: the transcripts of the agents this page spawned.
export type WatchPage = { entries: WatchEntry[]; page: number | null; before: number | null; error?: string; subs?: WatchSub[] };

// What a check command checks, read from its command line; null for other commands.
export type CheckKind = 'types' | 'tests' | 'build' | 'lint';
const CHECK_LEAD = /^(?:\w+=\S*\s+)*(?:(?:timeout\s+\S+|time|npx|bunx|pnpm\s+exec|pnpm\s+dlx|yarn\s+dlx|uv\s+run|poetry\s+run)\s+)*/;
const CHECKS: [CheckKind, RegExp][] = [
  ['tests', /^(?:vitest|jest|mocha|pytest|rspec|phpunit|playwright\s+test|cargo\s+(?:test|nextest)|go\s+test|deno\s+test|bun\s+test|(?:npm|pnpm|yarn|bun)\s+(?:run\s+)?test)\b/],
  ['types', /^(?:tsc|vue-tsc|mypy|pyright|cargo\s+check|(?:npm|pnpm|yarn|bun)\s+(?:run\s+)?(?:typecheck|type-check|tsc))\b/],
  ['lint', /^(?:eslint|biome\s+(?:check|lint)|ruff|cargo\s+clippy|prettier\s+--check|(?:npm|pnpm|yarn|bun)\s+(?:run\s+)?lint)\b/],
  ['build', /^(?:vite\s+build|next\s+build|cargo\s+build|go\s+build|tsup|webpack|(?:npm|pnpm|yarn|bun)\s+(?:run\s+)?build)\b/],
];
export function checkOf(cmd: string): CheckKind | null {
  for (const part of cmd.split(/&&|\|\||[;|]/)) {
    const seg = part.trim().replace(CHECK_LEAD, '');
    for (const [kind, re] of CHECKS) if (re.test(seg)) return kind;
  }
  return null;
}

// Narration as watch shows it: the first sentence of a text, without markdown marks; stretchtext keeps its short form.
// Headings and the objective line are skipped when a sentence follows. whole: a streaming text has finished it.
const MD_LEAD = /^(?:#{1,6}\s+|[-*+]\s+|>\s*|\d+[.)]\s+)+/;
const GOAL_LINE = /^(?:\*\*|__)?(?:Objetivo|Objective|Goal)(?:\*\*|__)?\s*:/i;
const plainOf = (s: string) => s.replace(/\{\{([^|}]*)\|[^}]*\}\}/g, '$1').replace(/\*\*|__|`/g, '');
export function firstSentence(text: string, max = 140) {
  const raw = text.slice(0, 4000).split('\n');
  let pick = -1, first = -1;
  for (let i = 0; i < raw.length; i++) {
    const l = raw[i].trim();
    if (!l || l.startsWith('```') || l.startsWith('|')) continue;
    if (first < 0) first = i;
    if (!l.startsWith('#') && !GOAL_LINE.test(l)) {
      pick = i;
      break;
    }
  }
  if (pick < 0) pick = first;
  if (pick < 0) return { s: '', whole: false };
  const flat = plainOf(raw[pick].trim().replace(MD_LEAD, '')).replace(/\s+/g, ' ').trim();
  const m = /[.!?…](?=\s)/.exec(flat) ?? /[.!?…]$/.exec(flat);
  const s = m ? flat.slice(0, m.index + 1) : flat;
  return { s: s.length > max ? s.slice(0, max - 1).trimEnd() + '…' : s, whole: pick < raw.length - 1 || (!!m && m.index + 1 < flat.length) };
}
// A reply's "Objective: …" line (also Objetivo/Goal, maybe bold) near its start, so a streaming reply is scanned only
// that far; whole says the answer is final (the line ended, or the head passed without one).
const GOAL = /^[ \t]*(?:\*\*|__)?(?:Objetivo|Objective|Goal)(?:\*\*|__)?[ \t]*:[ \t]*(?:\*\*|__)?(.+)$/im;
const GOAL_HEAD = 600;
export function goalOf(text: string, max = 160) {
  const head = text.slice(0, GOAL_HEAD);
  const m = GOAL.exec(head);
  if (!m) return { goal: '', whole: text.length > GOAL_HEAD };
  const goal = plainOf(m[1]).replace(/\s+/g, ' ').trim();
  return { goal: goal.length > max ? goal.slice(0, max - 1).trimEnd() + '…' : goal, whole: m.index + m[0].length < head.length };
}

// Agents panel: a live snapshot per session, sent outside the replay log.
export type AgentState = 'running' | 'waiting' | 'done' | 'failed' | 'stopped';
export type FileTouch = { path: string; mode: 'edited' | 'read'; add: number; rm: number; at: number };
export type Steps = { total: number; done: number; avgMs: number | null; lastAt: number; task: string };
export type AgentRow = {
  // 'main' for the session's own thread, else the spawning Agent tool_use id.
  id: string;
  taskId: string | null;
  main: boolean;
  name: string;
  // English name for the notification voice; the panel keeps the original name.
  spoken?: string;
  model: string;
  effort: string | null;
  serviceTier?: 'priority' | 'ultrafast';
  state: AgentState;
  startedAt: number;
  endedAt: number | null;
  // Context fill of the newest model call, out of window.
  tokens: number | null;
  window: number | null;
  // Run totals: tokens used across every call and the run's duration, when the SDK reports them.
  used?: number;
  durationMs?: number;
  steps: Steps | null;
  // Step names reported through the progress tool for the current task, oldest first; last = current.
  stepLog: string[];
  now: string;
  // The model's progress summary, sent only when `now` shows a progress step instead.
  summary?: string;
  // Newest first and capped; filesMore counts the older ones left out. Empty for main.
  files: FileTouch[];
  filesMore?: number;
  // The last line it wrote; the full text, task and report load with agent-load.
  said: string;
  // Bumps whenever the long text changes, so an open detail knows to load it again.
  rev: number;
  // Messages sent to it after spawn (SendMessage): how many, and the newest as one line.
  followUpCount: number;
  lastFollowUp: string | null;
  canStop: boolean;
  // 'codex' rows are Codex threads the main agent started; canMessage: the panel can send it a message.
  // 'workflow' rows are Workflow runs; agents counts the agents the run started. 'opencode' rows are OpenCode sessions.
  kind: 'claude' | 'codex' | 'opencode' | 'workflow';
  canMessage: boolean;
  // A message to it goes through the main agent's SendMessage (Agent tool subagents), not straight to it.
  relay?: true;
  // Why a failed row failed, one line.
  error?: string;
  // Last message, tool result, stream delta or task event (rounded to 5 s), tool calls so far, and whether the last call is a shell command.
  lastAt?: number;
  toolUses?: number;
  shell?: true;
  agents?: number;
  // Agents inside a workflow run: parent is the run's row id, phase the script phase they ran in.
  parent?: string;
  phase?: string;
};
export type ProcState = 'running' | 'done' | 'failed' | 'stopped';
// exit is read from the notification summary text; the SDK has no numeric exit code field.
// label: the Bash tool's short description, when the call had one. tool: the Bash call's id, so its row in the conversation can follow the job.
// ms: how long the command ran as Claude Code measured it, foreground time included; absent until it ends or from older CLIs.
// turn: a command the turn waits on, listed once it runs long; 'code' stops alone, 'bash' only by stopping the turn.
export type ProcRow = { id: string; command: string; label: string | null; state: ProcState; startedAt: number; endedAt: number | null; summary: string | null; exit: number | null; tool?: string; ms?: number; owner?: { kind: 'main' | 'agent' | 'codex' | 'opencode'; id?: string; label: string }; turn?: 'code' | 'bash' };
export type Panel = { active: boolean; agents: AgentRow[]; procs: ProcRow[] };
// On the wire: full on subscribe, then only changed rows; an order lists every row id and comes only when the ids changed.
export type PanelPatch = { active: boolean; full: boolean; agents: AgentRow[]; procs: ProcRow[]; agentOrder?: string[]; procOrder?: string[] };
// A row's long text: the prompt a subagent got, its output so far (last 6 KB), its report ('' and null for main) and follow-ups.
// live: the newest streamed message so far (id matches its activity entry's mid, at is its first chunk), kept after it ends.
export type AgentLive = { id: string; at: number; text: string; cut?: true };
export type AgentText = { rev: number; task: string; text: string; result: string | null; followUps: { at: number; text: string }[]; live?: AgentLive | null };
// live: the CLI's own tail of the output; file: the output_file the SDK named; redirect: a file the command
// itself writes to (`> f`, `tee f`); summary: none was readable.
export type LogSource = 'live' | 'file' | 'redirect' | 'summary';
// One place a process writes to; key is 'live', 'file', 'summary' or the file path.
export type LogSourceInfo = { key: string; kind: LogSource; label: string; path?: string; bytes: number };

// Session map: one chapter per user prompt, plus heads-up notes and usage, sent as a snapshot like the panel.
export type ChapterFile = { path: string; add: number; rm: number };
export type Chapter = {
  // The id of the user event that opened it, so the client can scroll to that node.
  id: string;
  title: string;
  startedAt: number | null;
  endedAt: number | null;
  files: ChapterFile[];
  tools: number;
  reads: number;
};
// force-stop, model and challenge target the session; agent targets an agents panel row id.
export type HeadsUpAction = { kind: 'review' | 'log' | 'switch' | 'force-stop' | 'agent' | 'model' | 'challenge' | 'link' | 'link-copy'; target: string };
// A plain permission waiting in another session, answerable from this one.
export type PeerAsk = { sessionId: string; id: string; tool: string; summary: string; command?: string; title?: string; detail?: DiffDetail };
// The shared prefix keeps the one-round limit for older clients too.
export const CLAIMS_CHALLENGE_PREFIX = 'Checkers read the project and found these claims from your last reply';
export const CLAIMS_CHALLENGE = 'Checkers read local evidence and found these claims from an earlier reply wrong or only partly supported. Review the verdicts and correct the parts that need it, with evidence (path:line, command output):';
export type ClaimChecker = { provider: Provider; model: string };
export type ClaimAgent = string;
export const CLAIM_CHECKERS_MAX = 4;
export const CLAIMS_MODEL = 'claude-haiku-5-5';
export const claimAgent = (checker: ClaimChecker): ClaimAgent => `${checker.provider}:${checker.model}`;
export function claimAgentLabel(agent: ClaimAgent) {
  if (agent === 'haiku') return 'Haiku';
  const at = agent.indexOf(':');
  const provider = PROVIDER_LABEL[agent.slice(0, at) as Provider];
  return provider ? `${provider} · ${agent.slice(at + 1)}` : 'Codex';
}
// claim is the 1-based index in the heads-up's claims.
export type ClaimVerdict = { claim: number; verdict: 'confirmed' | 'partial' | 'wrong' | 'external' | 'unclear'; note: string };
export type ClaimClosingVerdict = { claim: number; verdict: 'resolved' | 'open'; note: string };
export type ClaimCheck<V = ClaimVerdict> = { agent: ClaimAgent; status: 'running' | 'done' | 'failed'; verdicts: V[]; error?: string };
export type ClaimClosing = { items: string[]; checks: ClaimCheck<ClaimClosingVerdict>[] };
export function isClaimCorrection(verdicts: readonly Pick<ClaimVerdict, 'verdict'>[]): boolean {
  return !verdicts.some((v) => v.verdict === 'confirmed') && verdicts.some((v) => v.verdict === 'wrong' || v.verdict === 'partial');
}
export type HeadsUp = {
  id: string; need: boolean; text: string; detail: string; action: HeadsUpAction | null; dismissable: boolean; ask?: PeerAsk;
  claims?: string[]; claimWhy?: string[]; checks?: ClaimCheck[]; codexReady?: boolean; final?: boolean; closing?: ClaimClosing;
  claimCheckers?: ClaimChecker[]; claimExtracting?: boolean; claimReplyId?: string;
  // A link draft card: the draft's feed item id, for Send and Discard (link-draft) on the card; action.target is the session.
  linkDraft?: string;
};
export type ContextDetail = { name: string; tokens: number; children?: ContextDetail[] };
// more: the row has a detail list, loaded with context-load so map patches carry only totals.
export type ContextCategory = { id?: string; name: string; tokens: number; kind: 'used' | 'free' | 'buffer' | 'deferred'; more?: true };
// at: when the Claude summary was taken; a context-detail answer with the same at matches these totals.
export type ContextBreakdown =
  | { provider: 'claude'; categories: ContextCategory[]; at: number }
  | { provider: 'codex' | 'opencode'; input: number; cachedInput: number; cacheWriteInput?: number; output: number; reasoning: number };
// compactAt is the SDK's auto-compact in %; handoffAt is the context-handoff mod's threshold in tokens.
export type ContextUsage = { pct: number; used: number; max: number; compactAt: number | null; handoffAt: number | null; breakdown?: ContextBreakdown };
// advisor: the Fable advisor's calls, tokens and estimated cost, apart from the session's own.
export type AdvisorTotals = { calls: number; tokens: number; cost: number };
export type SessionUsage = { ctx: ContextUsage | null; cost: number | null; tokens: number | null; compacting: boolean; advisor?: AdvisorTotals };
// The app's own context handoff: write the doc in a fork, compact, then hand it over. steps holds each phase's start time.
export type HandoffPhase = 'writing' | 'compacting' | 'handing' | 'done' | 'failed';
export type HandoffState = {
  phase: HandoffPhase; steps: Partial<Record<HandoffPhase, number>>; startedAt: number; endedAt: number | null;
  pre: number | null; post: number | null; path: string | null; error: string | null;
  // Previews of messages the user sent meanwhile; they go out once the handoff ends.
  held: string[];
};
// The hand-over message starts with this; old transcripts show it as a card too. A compaction summary starts with the other.
export const HANDOFF_PREFIX = 'The conversation was just compacted. A handoff document written right before it is at ';
export const SUMMARY_PREFIX = 'This session is being continued from a previous conversation';
// The first message of a tab opened by a provider switch.
export const SWITCH_PREFIX = 'This conversation moved here from another agent. A handoff document written right before the switch is at ';
// The first message of a session opened from another one (open_session, a sub-session), which keeps running.
export const TRANSFER_PREFIX = 'This session was opened from another session. A handoff document written for it is at ';
// The same, from a source with no conversation yet: only the task follows.
export const TASK_PREFIX = 'This session was opened from another session, which had no conversation to hand off yet.';
// The prompt of a link's wake-on-notes turn; the conversation shows it as a link row, never as a user message.
export const LINK_WAKE_PREFIX = '<linked_session_wake from="';
// The prompt of the report-only turn a controller gets when a paired session finishes; shown as a row like the link's.
export const PAIR_WAKE_PREFIX = '<paired_session_wake from="';
// The chapter and timeline label for a note message, or null for an ordinary prompt.
export const noteLabel = (text: string) =>
  text.startsWith(HANDOFF_PREFIX) ? 'Context handoff' : text.startsWith(SWITCH_PREFIX) ? 'Provider handoff' : text.startsWith(TRANSFER_PREFIX) ? 'Session handoff'
    : text.startsWith(TASK_PREFIX) ? 'Session task' : text.startsWith(SUMMARY_PREFIX) ? 'Compaction summary'
    : text.startsWith(LINK_WAKE_PREFIX) ? 'Linked session note' : text.startsWith(PAIR_WAKE_PREFIX) ? 'Paired session result' : null;
// A message typed in the agents panel for a Claude subagent; the main thread relays it with SendMessage.
export const AGENT_NOTE_PREFIX = '[Message for agent ';
export const agentNote = (name: string, agentId: string, text: string) =>
  `${AGENT_NOTE_PREFIX}"${name}" · ${agentId}]\nThe user typed this in the agents panel. Forward it to that agent word for word with SendMessage (to: "${agentId}"), then go on with what you were doing.\n\n${text}`;
// A mod's $.ui.toast, shown until `until` (epoch ms).
export type Toast = { id: string; text: string; until: number };
// A tree a plugin's ui.render hook drew for the band above the prompt; strings are text. Buttons carry the press to send back.
export type UiPress = { plugin: string; handle: number };
export type UiElement = { type: string; props?: Record<string, unknown>; children?: UiNode[]; press?: UiPress };
export type UiNode = string | UiElement;
// The CLI asks the composer through the server: read its text, fill it, or show a suggestion.
export type UiPromptOp = 'read' | 'fill' | 'suggest';
export type UiPromptAnswer = { text?: string; cursor?: number; filled?: boolean; shown?: boolean };
// A skill in the main agent's context: loaded with the Skill tool, a typed /command, or a library chip (a plain read).
// kept: a compaction re-attached it, maybe shortened; lost: a compaction dropped it (chips only).
export type ActiveSkill = { name: string; how: 'tool' | 'slash' | 'chip'; desc?: string; path?: string; kept?: true; lost?: true };
// above: plugins' band above the prompt (null when none draws).
export type SessionMap = {
  cutTurn?: { note: string; pending: boolean };
  chapters: Chapter[]; now: string; need: boolean; headsUps: HeadsUp[]; usage: SessionUsage; handoff: HandoffState | null; toasts: Toast[]; above: UiNode | null;
  skills: ActiveSkill[];
  // A main's children's plain permissions; auto-approve fields are absent.
  groupAsks?: PinnedAsk[];
  // A controller's map only: its paired sessions in pairing order, always the whole list.
  pairs?: PairRow[];
};
// One paired session; its name, account and state come from the roster. agents: live first, at most 12, more counts the rest.
// direct: the controller's messages go out without a draft card. auto: the controller judges this target's safe asks.
// now: the target's current step (its map's now line); since: when its current work started, absent while idle;
// questions: ask cards waiting there; result: the id of the latest pair-result card it sent here.
export type PairRow = { id: string; queued: number; asks: PinnedAsk[]; agents: { id: string; name: string; state: AgentState; now: string }[]; more: number; direct?: boolean; auto?: boolean; now?: string; since?: number; questions?: PairQuestion[]; result?: string };
// An ask card waiting in a paired session, answered there with that session's own message (round-answer, checklist-answer,
// permission-answer with a reply). id is the card's id in the target; detail is present for the kinds the Linked tab answers in place.
export type PairQuestion = { id: string; tool: string; title: string; at: number; detail?: Extract<ToolDetail, { kind: 'round' | 'checklist' }> | { kind: 'question'; questions: Question[] } };
// Not full: chapters and groupAsks hold changed rows; their order fields carry all ids when membership/order changed.
export type MapPatch = SessionMap & { full: boolean; chapterOrder?: string[]; groupAskOrder?: string[] };
// A plain permission waiting in another session; id is "<sessionId> <ask id>". at: when it was first pinned.
// auto, under a controller's auto-approve only: queued waits for the controller's turn to end, reviewing is with the
// controller, held and left stay with the user and why says so (the checker's match or the controller's reason).
export type PinnedAsk = { id: string; ask: PeerAsk; name: string; cwd: string; at: number; auto?: 'queued' | 'reviewing' | 'held' | 'left'; why?: string };
// A session's plan, else its main thread's reported steps: the few steps around the current one, out of total.
export type CmdrTasks = { done: number; total: number; steps: PlanSpec['steps'] };
// One session's subagents for the commander's session list (id is the session's), live ones first; more counts those left out.
// live counts every running or waiting subagent, listed or not. tasks is absent while the session has no plan or steps.
export type CmdrAgents = { id: string; agents: { id: string; name: string; state: AgentState }[]; more: number; live: number; tasks?: CmdrTasks };
// seven_day_overage_included is the CLI's key for the Fable-only weekly window.
export type LimitKey = 'five_hour' | 'seven_day' | 'seven_day_opus' | 'seven_day_sonnet' | 'seven_day_overage_included';
// pct is 0-100; resetsAt is epoch ms.
export type LimitWindow = { pct: number | null; resetsAt: number | null };
export type Limits = { windows: Partial<Record<LimitKey, LimitWindow>>; status: 'allowed' | 'allowed_warning' | 'rejected'; type: string | null; resetsAt: number | null };

// call: a command the user confirmed on a voice call about this same session. commander: sent by the commander session.
// To the commander only, from the app: delegated says a task it handed to sessionId ended; consult is the user's
// "Ask commander" about an ask waiting in sessionId; approval hands it asks to answer under auto-approve, sessionId
// being the first one's session.
export type SessionOrigin = { sessionId: string; role: 'main' | 'child' | 'peer' | 'call' | 'commander' | 'delegated' | 'consult' | 'approval'; actor: 'user' | 'agent' };
export type GroupMember = { id: string; savedId: string | null; name: string; cwd: string; provider: Provider; worktree: { path: string; repo: string; branch: string; sourceCwd?: string } | null };
export type SessionGroup = { id: string; accountId?: string; main: GroupMember; children: GroupMember[]; entries: { seq: number; author: string; text: string; at: number }[]; revision: number; read: number; touchedAt: number };
export type GroupState = Omit<SessionGroup, 'entries'> & { unread: number; cleanupAt: number | null; cleanupNotice: boolean };
export type WorkRoot = { path: string; branch: string | null; at: number; canContinue?: true };
export type SessionSummary = Settings & {
  accountId?: string;
  accountName?: string;
  group?: { id: string; mainId: string };
  // Pairing: the sessions this one controls, or the one that controls it; never both.
  // autopilot: this controller's pair_send and open_session go out without the user's card.
  pair?: { controls: string[]; autopilot?: true } | { by: string };
  activity?: string;
  cost?: number | null;
  lastReply?: string;
  id: string;
  name: string;
  // The name in English, which the notification voice reads instead.
  spoken?: string;
  cwd: string;
  branch: string | null;
  workRoots?: WorkRoot[];
  state: DockState;
  needsYou: boolean;
  // Incoming link notes the user has not opened yet.
  linkUnread?: number;
  // Background agents still running after the turn ended.
  background: boolean;
  // Background work of any kind, except recognized persistent services (a dev server).
  backgroundWork?: boolean;
  // Background commands still running, dev servers left out: how many, and the longest running one's name and start.
  backgroundProcs?: { count: number; name: string; since: number };
  // A tool call open past its category's limit; absent otherwise.
  stuck?: StuckCall;
  // The newest early exit of a background command this turn or since; cleared when the next turn starts.
  earlyExit?: EarlyExit;
  lastActive: number;
  // When the last turn ended; unlike lastActive, background agents do not move it.
  doneAt: number;
  mcp: McpPack[];
  // null until the first browser call's card is answered; absent from older servers.
  browserChoice?: BrowserChoice | null;
  // The MCP chip: servers on (built-ins excluded) and whether one failed. Absent from older servers.
  mcpCount?: { on: number; bad: boolean };
  // Absent while Remote Control is off.
  remote?: RemoteState;
  // Work a server restart cut off; absent otherwise.
  interrupted?: true;
  // The last turn failed and nobody has opened the session since; absent otherwise.
  failed?: true;
  provider: Provider;
  caps: Caps;
  // No message sent yet, so picking a model of the other provider switches the tab.
  fresh: boolean;
  // Lineage, by transcript id: the conversation this tab was branched from, and the branches made from this one.
  parent?: BranchLink;
  branches?: BranchLink[];
  // The worktree tarcsweb made for this branch; deleting the tab can remove it.
  worktree?: string;
  // The source session's folder, preserving subfolders and symlink spelling for grouping.
  worktreeRepo?: string;
};

export type BranchLink = { id: string; name: string };

// What quitting the app would cut off: open sessions with work running, and project commands still running.
export type QuitWork = {
  sessions: { id: string; name: string; turn: boolean; agents: number; codex: number; procs: number }[];
  runs: { folder: string; label: string }[];
};

// Remote Control: the session continues on claude.ai/code or the Claude app. url is its page there, once known.
export type RemoteState = { state: 'connecting' | 'on' | 'error'; url: string | null; error?: string };

// Session link: two tarcsweb sessions on different machines share status and notes through an end-to-end encrypted relay.
// sas: the 4 emojis both sides derive from the shared key; they match only when nobody sits in the middle.
export type LinkPeer = {
  name: string;
  title: string;
  state: 'working' | 'waiting' | 'idle' | 'offline';
  line: string | null;
  // ms; when the peer was last connected, for "Last seen".
  lastSeen: number;
  // Both sessions are in the same git repository; branch and files are only exchanged then.
  sameRepo: boolean;
  branch: string | null;
  // Repo-relative paths the peer's session changed (capped at 50); overlap: the ones this session changed too.
  files: string[];
  overlap: string[];
};
// author 'app': the app wrote it (Linked, Unlinked). held: an incoming note waiting for "Send to my agent" (every mode).
// delivered: an incoming note already handed to this session's agent. seen: the user opened the link view since it came.
// draft: an agent note waiting for the user's Send or Discard (kind secret: an agent secret, value via link-reveal).
// secret: name is the secret's name and text is always ''; live marks a received one whose value can still be fetched
// with link-reveal (until expiresAt, ms).
export type LinkFeedItem = {
  id: string;
  at: number;
  from: 'me' | 'peer';
  author: 'user' | 'agent' | 'app';
  kind: 'note' | 'waiting' | 'tests' | 'event' | 'secret';
  text: string;
  name?: string;
  expiresAt?: number;
  held?: true;
  delivered?: true;
  seen?: true;
  draft?: true;
  live?: true;
};
export type LinkState =
  // The host shows code until expiresAt (ms). request: a guest passed the code check and waits for Accept (id goes back in link-answer).
  | { phase: 'inviting'; code: string; relay?: string; expiresAt: number; request: { id: string; name: string; sas: string[] } | null }
  // status failed carries the one error copy the UI shows.
  | { phase: 'joining'; code: string; status: 'connecting' | 'waiting-approval' | 'failed'; sas: string[] | null; error?: string }
  // feed: newest first, capped at 50. agent: off = no wake, agent notes are drafts; tell = a new note starts a
  // report-only turn, notes are drafts; auto = wake, and agent notes go out without a draft (agent secrets stay drafts).
  // wake: agent !== 'off', kept for older clients.
  | { phase: 'linked'; peer: LinkPeer; sas: string[]; feed: LinkFeedItem[]; agent: LinkAgentMode; wake?: true };
export type LinkAgentMode = 'off' | 'tell' | 'auto';

// One optional MCP set from ~/.claude/mcp; state is the worst status of its servers once known.
export type McpPack = { key: string; on: boolean; state?: 'connected' | 'pending' | 'failed' | 'needs-auth'; error?: string };

// Where an MCP server comes from: a ~/.claude/mcp pack, ~/.claude.json, the folder (.mcp.json or local scope), claude.ai, a plugin, or the app itself.
export type McpGroup = 'pack' | 'user' | 'project' | 'claudeai' | 'plugin' | 'other' | 'builtin';
// One row of the MCP menu. key is the pack key for packs, the server name otherwise.
// locked: built-ins, and servers switched off in Claude Code's own /mcp for this folder ('disabled').
// pending: the choice is saved but the running Claude Code still has the old one until it restarts.
export type McpRow = {
  key: string; group: McpGroup; on: boolean; locked?: boolean;
  active?: boolean;
  state?: McpPack['state'] | 'disabled'; error?: string; tools?: number; pending?: true;
  // Why a pack cannot run now (it stays locked until that changes).
  needs?: string;
};
// What the session's Claude Code is doing about MCP: booting, restarting for a change, or waiting for the turn to end first.
export type McpPhase = 'starting' | 'restarting' | 'waiting';
// A sign-in answer: url opens in a browser tab; manual means the app must reconnect once the user is back (claude.ai connectors).
export type McpAuthReply = { url?: string; manual?: true; checked?: true; error?: string };

// A Codex row's id is its thread id.
export type PastSession = { id: string; name: string; cwd: string; branch: string | null; lastModified: number; archived: boolean; provider: Provider; accountId?: string; accountName?: string };
// A saved conversation whose text matches a palette search; snippet wraps each match in \u0002 and \u0003.
export type SearchHit = PastSession & { source: string; snippet: string };
// A session the AI search picked; why says in a few words what fits the question.
export type AiHit = SearchHit & { why: string };
export type Folder = { path: string; branch: string | null; hasChildren: boolean };
export type Dir = Folder & { name: string };
// Sessions tagged with this are hidden from the palette's normal list.
export const ARCHIVED_TAG = 'archived';

// A permission ask from a claude session in a terminal, held until answered there, here, or timed out. always: the
// terminal offered "don't ask again" rules, so Always can apply them.
export type TerminalAsk = { id: string; tool: string; summary: string; command?: string; title?: string; detail?: DiffDetail; always: boolean; at: number };
// A claude session running outside the app, known through its hooks. id is its transcript id; name is null until known.
export type TerminalSession = { id: string; cwd: string; name: string | null; state: DockState; lastActive: number; asks: TerminalAsk[] };
// The hooks in Claude Code's user settings: partial means some of them are missing; error says the file cannot be read.
export type TerminalHooksView = { installed: boolean; partial: boolean; path: string; error: string | null };
// The file manager's right-click items. platform is null when this desktop is not supported; entries are the exact files
// and registry keys the switch creates and removes; note is a platform caveat; error says the state cannot be read.
export type FolderMenuPlatform = 'kde' | 'gnome' | 'wsl' | 'mac';
export type FolderMenuView = {
  platform: FolderMenuPlatform | null; where: string; installed: boolean; partial: boolean; entries: string[]; note: string | null; error: string | null;
};

export type DesktopInstallState = {
  phase: 'checking' | 'ready' | 'unavailable' | 'downloading' | 'opening' | 'done' | 'failed';
  progress?: number;
  message?: string;
  platform?: 'linux' | 'macos' | 'wsl';
};

export type DesktopInstallMessage = { type: 'desktop-install'; state: DesktopInstallState; dismissed: boolean };
// The desktop app hosting this server, for a Chrome window it opened; status mirrors the shell's update events.
export type DesktopPart = 'server' | 'web' | 'tauri' | 'native';
export type DesktopPartVersion = { commit: string; dirty: boolean; builtAt: string };
export type DesktopShellBuild = {
  version: string;
  kind: 'source' | 'release';
  canRebuild: boolean;
  parts: Partial<Record<DesktopPart, DesktopPartVersion>>;
};
export type DesktopShellStatus = {
  phase: 'idle' | 'checking' | 'available' | 'latest' | 'building' | 'downloading' | 'installing' | 'restarting' | 'failed';
  version?: string;
  progress?: number;
  message?: string;
  logPath?: string;
};
export type DesktopShellMessage = { type: 'desktop-shell'; build: DesktopShellBuild; status: DesktopShellStatus };

// GitHub pane of the side card, for the session's folder. Data comes from the user's own `gh` login and local git.
// gh: 'missing' (not installed), 'logged-out', 'ok'. repo is null outside a git repo or without a GitHub remote.
export type GhCheck = { name: string; state: 'pass' | 'fail' | 'pending' | 'skipped'; url: string | null };
export type GhCurrentPr = {
  number: number; title: string; url: string; state: 'open' | 'draft' | 'merged' | 'closed';
  checks: GhCheck[]; review: 'approved' | 'changes' | 'required' | null; reviewRequests: number; mergeable: 'yes' | 'conflict' | 'unknown';
};
export type GhState = {
  gh: 'missing' | 'logged-out' | 'ok';
  repo: { owner: string; name: string; url: string } | null;
  // remote: the GitHub remote a publish/push without upstream goes to; root: absolute repo top folder (Changes paths are relative to it).
  remote: string | null; root: string | null;
  // null when HEAD is detached; upstream null when the branch tracks no remote branch.
  branch: string | null; defaultBranch: string | null; upstream: string | null;
  // The upstream's remote name as git config has it (it may contain '/'); null without upstream.
  upstreamRemote: string | null;
  ahead: number; behind: number; dirty: number;
  pr: GhCurrentPr | null;
  counts: { prs: number; issues: number; branches: number };
  // The session is mid-turn: checkout and pull are refused until it ends.
  busy: boolean;
  at: number;
  error?: string;
};
export type GhPrItem = {
  number: number; title: string; url: string; branch: string; author: string; draft: boolean;
  review: 'requested' | 'approved' | 'changes' | null; checks: 'pass' | 'fail' | 'pending' | null; mine: boolean; current: boolean;
};
export type GhIssueItem = { number: number; title: string; url: string; labels: string[]; assignedToMe: boolean; comments: number; updatedAt: string };
// worktree: the folder where this branch is checked out elsewhere (it cannot be checked out here).
export type GhBranchItem = { name: string; current: boolean; isDefault: boolean; worktree: string | null; updatedAt: string | null };
// A file in the working tree (staged or not) or in a commit; add/del are null for binary or untracked files.
export type GhFileChange = {
  path: string; oldPath?: string; status: 'modified' | 'added' | 'deleted' | 'renamed' | 'untracked' | 'conflict'; staged: boolean;
  add: number | null; del: number | null;
};
// Commits on this branch the remote does not have: against the upstream, or the default branch when there is none.
export type GhCommit = { sha: string; subject: string; author: string; at: string; files: GhFileChange[]; moreFiles: number };
export type GhChanges = { files: GhFileChange[]; moreFiles: number; commits: GhCommit[]; moreCommits: number; base: string | null };
export type GhList =
  | { kind: 'changes'; items: GhChanges }
  | { kind: 'prs'; items: GhPrItem[] } | { kind: 'issues'; items: GhIssueItem[] } | { kind: 'branches'; items: GhBranchItem[] };
// One file's diff for the full-screen Changes view: work = index to working tree, staged = HEAD to index,
// untracked = the whole file as added, commit = what that commit changed. Paths are relative to the repo's top folder.
export type GhDiffSpec = { side: 'work' | 'staged' | 'untracked'; path: string; oldPath?: string } | { side: 'commit'; sha: string; path: string; oldPath?: string };
export type GhAction =
  | { kind: 'fetch' | 'pull' | 'push' }
  | { kind: 'checkout'; branch: string }
  | { kind: 'create-branch'; branch: string }
  | { kind: 'checkout-pr'; number: number }
  | { kind: 'create-pr'; draft: boolean }
  // A new session in its own worktree on that branch (or on pr/<n> fetched from the PR); this session's folder stays as is.
  | { kind: 'open-branch'; branch: string }
  | { kind: 'open-pr'; number: number }
  // Local branch only, git branch -d: an unmerged branch is refused, and GitHub's copy stays.
  | { kind: 'delete-branch'; branch: string };

export const sharingKeys = ['instructions', 'skills', 'agentsCommands', 'hooks', 'mcp'] as const;
export type ClaudeSharing = { instructions: boolean; skills: boolean; agentsCommands: boolean; hooks: boolean; mcp: boolean };
export type ClaudeAccount = { id: string; name: string; folders: string[]; stayInside: boolean; sharing: ClaudeSharing };
// loggedIn is null until the first sign-in check answers.
export type ClaudeAccountView = { id: string; name: string; folders: string[]; stayInside: boolean; sharing: ClaudeSharing; loggedIn: boolean | null; email: string | null; plan: string | null };
export type ServerMessage =
  // Main first. Sent to clients that asked for the list, on every change.
  | { type: 'claude-accounts'; accounts: ClaudeAccountView[] }
  | { type: 'claude-account-login'; accountId: string; login: LoginState }
  // A session's link changed; null when it has none. Sent to every client on change and after hello.
  | { type: 'link'; sessionId: string; link: LinkState | null }
  // The session's practice block, on every change and after hello; null closes Focus mode.
  | { type: 'practice'; sessionId: string; view: PracticeView | null }
  // Replies to the one socket that asked. reveal: the value, null once expired or gone.
  | { type: 'link-reveal'; sessionId: string; itemId: string; value: string | null }
  // confirm replace: NAME already has a line in path; ask, then send link-env again with replace.
  | { type: 'link-env-result'; sessionId: string; itemId: string; path: string; ok: boolean; message: string; confirm?: 'replace' }
  | { type: 'link-secret-result'; sessionId: string; ok: boolean; error?: string }
  | DesktopInstallMessage
  | DesktopShellMessage
  | { type: 'desktop-shell-unavailable' }
  | VoiceAudioMessage
  | SeqEvent
  // Project commands (runbar/types.ts).
  | RunServerMessage
  // The backlog after a hello, applied in one render. replace: drop what is held and start from these (the log's newest
  // part); older is then the history-load cursor, null at the start. status is the session's state now, which a
  // status event trimmed off the in-memory log can no longer tell.
  | { type: 'events'; sessionId: string; events: SeqEvent[]; replace?: true; older?: number | null; status?: Status }
  // A peeked session's light stream (session widgets); replace starts it over from a short tail.
  | { type: 'peek-events'; sessionId: string; events: SeqEvent[]; replace?: true }
  // Answer to history-load, oldest first; before echoes the request, older is the cursor for the next page.
  | { type: 'history'; sessionId: string; before: number; events: SeqEvent[]; older: number | null; error?: string }
  // Answer to history-find over the whole session, oldest first; more: the match cap cut the list.
  | { type: 'history-found'; sessionId: string; query: string; hits: FindHit[]; more: boolean; error?: string }
  // Reply to a subscribe, sent before the replay. A new serverId means every log restarted.
  // defaults: the settings a new session starts with, from the user's config. protocol: the server's PROTOCOL_VERSION.
  | { type: 'hello'; serverId: string; reset: boolean; sessionId: string | null; found: boolean; defaults: Settings; browserKey: string; protocol?: number; nativeCall?: true }
  | { type: 'sessions'; open: SessionSummary[] }
  | { type: 'groups'; groups: GroupState[] }
  | { type: 'group-summary'; sessionId: string; text: string }
  // Sessions in a terminal, sent on connect and to every client on each change.
  | { type: 'terminal'; sessions: TerminalSession[] }
  // Answer to terminal-hooks-load, or to terminal-hooks-set with its req; backup is the copy made before writing.
  | { type: 'terminal-hooks'; hooks: TerminalHooksView; reply?: { req: string; error: string | null; backup: string | null } }
  // What terminal-hooks-set would write; base names the file read, so the write refuses a file changed since.
  | { type: 'terminal-hooks-preview'; on: boolean; diff: DiffDetail | null; base: string; error: string | null }
  // Answer to folder-menu-load, or to folder-menu-set with its req.
  | { type: 'folder-menu'; menu: FolderMenuView; reply?: { req: string; error: string | null } }
  // A folder picked in the file manager's right-click menu: resume names the session to continue, null opens a new one.
  | { type: 'open-folder'; cwd: string; resume: string | null }
  | { type: 'past'; sessions: PastSession[]; folders: Folder[]; home: string }
  // widget: resumed for a session widget, so the client keeps the session it shows.
  | { type: 'opened'; sessionId: string; widget?: true }
  | { type: 'dirs'; path: string; branch: string | null; dirs: Dir[] }
  | { type: 'dirs'; path: string; error: string }
  | { type: 'found'; query: string; dirs: Dir[] }
  // indexing: the first index build has not finished, so hits may be missing.
  | { type: 'search-found'; query: string; cwd: string | null; hits: SearchHit[]; indexing: boolean }
  // Answer to search-ai, best pick first; a superseded request gets no answer.
  | { type: 'search-ai-found'; query: string; cwd: string | null; hits: AiHit[]; error?: string }
  // No tone means an error. unsent: the id of a send whose session is gone; that outbox row fails instead.
  // restore: the page that sent it puts it back in its message box; other pages ignore the notice.
  | { type: 'notice'; message: string; tone?: 'info'; unsent?: string; restore?: true }
  // The server stopped on a signal (a service restart), so the page closes instead of reconnecting.
  | { type: 'bye' }
  // Quit tarcsweb ran (from a page or POST /api/quit): the page shows the stopped screen and stops reconnecting.
  | { type: 'quitting' }
  | { type: 'quit-check'; work: QuitWork }
  | { type: 'pong' }
  | ({ type: 'panel'; sessionId: string } & PanelPatch)
  // null when that row is gone from the panel.
  | { type: 'agent-detail'; sessionId: string; id: string; detail: AgentText | null }
  // Answer to tool-output-load: a failed command's last lines (null once no longer kept); more: older lines were cut.
  | { type: 'tool-output'; sessionId: string; id: string; lines: string[] | null; more: boolean }
  // Answer to context-load: one Claude category's list from the summary taken at `at`; null when there is none.
  | { type: 'context-detail'; sessionId: string; category: string; at: number; items: ContextDetail[] | null }
  // text comes only when the shown source changed since the last message. quiet: ms since the newest output across
  // sources; not exact when output older than the watch has no time, then it counts from when watching began.
  | {
    type: 'proc-log'; sessionId: string; taskId: string; ended: boolean; sources: LogSourceInfo[]; shown: string; source: LogSource; path?: string;
    text?: string; truncated?: boolean; quiet: { ms: number; exact: boolean } | null;
  }
  | ({ type: 'map'; sessionId: string } & MapPatch)
  // Plan limits are account-wide, so they go to every client; no accountId means the main account.
  | { type: 'limits'; limits: Limits; accountId?: string }
  | ({ type: 'replay'; sessionId: string; id: string } & ReplayInfo)
  // Spoken recaps go to every client, but only the speaker takes new ones; the global switch too.
  | VoiceClip
  | ReplayVoice
  // Preference and renderer availability are separate; null is accepted from older servers.
  | { type: 'voice-on'; on: boolean | null; available?: boolean; kokoro?: boolean }
  // Only one client speaks the robot's lines and plays new recaps: the window focused last.
  | { type: 'speaker'; on: boolean }
  // Answers one client's voice-line; url is null when it could not be rendered.
  | { type: 'voice-line'; text: string; glitch: boolean; url: string | null }
  | SttMessage
  | CaptionsDraft
  | CallMessage
  | { type: 'call-levels'; callId: string; mic: number; out: number }
  // Sent on connect and after each check; the server checks only at boot and on connect-check.
  | { type: 'connect-status'; status: ConnectStatus }
  // Goes to every client whenever the sign-in or sign-out flow moves.
  | { type: 'login'; login: LoginState }
  // Sent on connect once known and after each check; the server reads it only on codex-check.
  | { type: 'codex-status'; status: CodexStatus }
  // Goes to every client whenever the Codex sign-in or sign-out moves.
  | { type: 'codex-login'; login: CodexLoginState }
  // Answer to codex-models; the server caches the list until the account changes.
  | { type: 'codex-models'; models: CodexModel[]; error: string | null }
  | { type: 'codex-agent-fast'; sessionId: string | null; installed: boolean; available: boolean }
  | { type: 'claude-models'; models: ClaudeModel[]; error: string | null }
  // Sent on connect once known and after each opencode-check. Sign-in stays in OpenCode (`opencode auth login`).
  | { type: 'opencode-status'; status: OpencodeStatus }
  // Answer to opencode-models; error is set when the catalog could not be read.
  | { type: 'opencode-models'; models: OpencodeModel[]; error: string | null }
  // Answer to call-voices-load: the voices the installed Codex accepts, or the v1 list when it cannot say.
  | { type: 'call-voices'; voices: string[] }
  | { type: 'voice-preview-status'; usable: boolean }
  | { type: 'voice-preview'; id: string; state: 'preparing' | 'ready' | 'failed'; url?: string; error?: string }
  // Answer to settings-load, or to settings-set with its id; error is null when it saved.
  | { type: 'settings'; settings: SettingsView; reply?: { id: string; error: string | null } }
  // Sent on connect and to every client whenever a check or an update moves.
  | { type: 'update'; update: UpdateStatus }
  // Content tools: providers answer content-providers-load and content-provider-set (reply carries its id).
  | { type: 'content-providers'; providers: ContentProviderView[]; reply?: { id: string; error: string | null } }
  | { type: 'content-assets'; folder: string; project: string; assets: ContentAssetView[] }
  | { type: 'content-asset'; asset: ContentAssetView }
  | { type: 'content-job'; job: ContentJob }
  | { type: 'open-surface-result'; id: string; error: string | null }
  // Answer to engine-switch; later means it was saved and opens at the next launch.
  | { type: 'engine-switch-result'; id: string; error: string | null; later?: boolean }
  // Sent to every client once switch gen opened its engine; clients of other engines close or step aside.
  | { type: 'engine-opened'; mode: OpenMode; gen: number }
  // Answer to set-mode or set-model with a req: the settings in effect after it, and why it failed (null when applied).
  | { type: 'settings-result'; sessionId: string; req: string; settings: Settings; error: string | null }
  // The performance profile in effect; sent on connect and to every client when it changes. chosen is false until the user picks one.
  | { type: 'perf'; perf: PerfProfile; chosen: boolean }
  // Sent once per connection, only while no profile was chosen or forced; its arrival means the client may suggest Lite.
  | { type: 'machine'; facts: MachineFacts }
  // Answers to this client's explain requests; outside the replay log.
  | ExplainEvent
  // A plugin asks the composer of a client showing this session; answered with ui-prompt-answer.
  | { type: 'ui-prompt'; sessionId: string; id: string; op: UiPromptOp; text?: string; mode?: string }
  // The composer's slash menu; sent on subscribe and whenever the CLI's list changes.
  | { type: 'commands'; sessionId: string; commands: SlashItem[] }
  // The MCP menu, sent on mcp-status and whenever it changes; live is false while no CLI runs, so states are unknown.
  | { type: 'mcp'; sessionId: string; servers: McpRow[]; live: boolean; phase?: McpPhase; error?: string }
  // Answers this client's mcp-auth or mcp-reconnect.
  | ({ type: 'mcp-auth'; sessionId: string; server: string } & McpAuthReply)
  // The file tree: one folder or one file of the session folder; path is relative to it, '' for the root.
  | ({ type: 'tree'; sessionId: string; path: string; viewRoot?: string } & ({ entries: TreeEntry[]; more: number } | { error: string }))
  | ({ type: 'tree-file'; sessionId: string; path: string; viewRoot?: string } & TreeFile)
  // Answer to tree-find: the best matching file paths; more means some were left out. git: the list follows .gitignore.
  | ({ type: 'tree-found'; sessionId: string; query: string; viewRoot?: string } & ({ paths: string[]; more: boolean; git: boolean } | { error: string }))
  | { type: 'changes-detail'; sessionId: string; id: string; path: string; diff: FileDiff | null }
  // Run metrics, answers to the loads below. turns: newest first, at most 30.
  | { type: 'metrics-turns'; sessionId: string; turns: TurnTimeline[] }
  // items: newest first, at most 200. Sent again to every client that loaded them when one is added or changes.
  | { type: 'incidents'; items: Incident[] }
  | ({ type: 'metrics-compare' } & MetricsCompare)
  // dryRun: set when CW_INCIDENT_DRY_RUN=1; the gh command that would have run, and what it would have filed.
  | { type: 'incident-filed'; id: string; req: string; url: string | null; error: string | null; dryRun?: IncidentDryRun }
  // Answers to gh-load, gh-list and gh-action; an action answer carries the fresh state when it ran.
  | { type: 'gh-state'; sessionId: string; viewRoot?: string; state: GhState }
  | ({ type: 'gh-list'; sessionId: string; viewRoot?: string } & (GhList | { kind: GhList['kind']; error: string }))
  // opened: the new tab's id after open-branch or open-pr.
  | { type: 'gh-done'; sessionId: string; viewRoot?: string; req: string; error: string | null; url?: string; state?: GhState; opened?: string }
  // key and req echo the request's; diff is null with error set when git could not give one.
  | { type: 'gh-diff'; sessionId: string; viewRoot?: string; key: string; req: string; diff: FileDiff | null; error?: string }
  // Answer to changes-revert and changes-undo; undo is the token that takes this revert back (null after an undo or an error).
  | { type: 'changes-reverted'; sessionId: string; req: string; error: string | null; undo: string | null }
  | { type: 'changes-indexed'; sessionId: string; req: string; files: ChangeIndexFile[] }
  // Answer to changes-context; null when the old side is not kept.
  | { type: 'changes-context-lines'; sessionId: string; id: string; path: string; from: number; lines: string[] | null }
  // Answer to mention-find and mention-list. List only: abs is the listed folder, base how a mention names it.
  | { type: 'mentions'; req: string; entries: MentionEntry[]; more: boolean; abs?: string; base?: string; error?: string }
  // Answer to skills-load.
  | { type: 'skills'; catalog: SkillCatalog; used: SkillUse[] }
  // Answer to skills-suggest; a superseded request gets no answer. A deep one reports each step first.
  | { type: 'skills-suggest-step'; sessionId: string; step: number }
  | { type: 'skills-suggested'; sessionId: string; picks: SkillPick[]; error?: string }
  // Organize: progress after each batch, then one final answer; a fresh catalog follows it (and a stop).
  | { type: 'skills-organize-progress'; done: number; total: number }
  | { type: 'skills-organized'; found: number; checked: number; sorted?: number; error?: string }
  // Answer to pair-set.
  | { type: 'pair-set'; sessionId: string; error: string | null }
  | WatchTimelineMessage
  | WatchSubsMessage
  | AgentActivityMessage;

// Answer to agent-activity, in the watch-subs shape; aid is the panel row id.
// Joins ServerMessage together with its case in web/src/store.ts.
export type AgentActivityMessage = { type: 'agent-activity'; sessionId: string; subs: WatchSub[] };

// Answer to watch-load, oldest first.
export type WatchTimelineMessage = { type: 'watch-timeline'; sessionId: string } & WatchPage;
// Answer to watch-subs: only the subagents with something new since the cursors asked for.
export type WatchSubsMessage = { type: 'watch-subs'; sessionId: string; subs: WatchSub[] };

// path is what a mention writes: relative inside the session folder, else "~/…" or absolute; folders end in "/".
export type MentionEntry = { name: string; path: string; dir: boolean; mtime?: number };
// ignored: git ignores it in the session's repo.
export type TreeEntry = { name: string; dir: boolean; link?: true; ignored?: true };
// text is null for binary, too large or failed reads.
export type TreeFile = { text: string | null; size: number; binary: boolean; tooLarge: boolean; error?: string };

// A /command the composer offers; skill marks one defined by a user, project, plugin or MCP server.
export type SlashItem = { name: string; description: string; hint: string; aliases?: string[]; skill?: boolean };

// Skills library: the tree's first level. key is what SkillInfo.origin points at.
export type SkillOriginKind = 'user' | 'project' | 'plugin' | 'synced' | 'codex' | 'codex-plugin';
export type SkillOrigin = { key: string; label: string; kind: SkillOriginKind };
// One SKILL.md. key is unique: the /command when the slash menu has it, else a made-up name; parent is the key of the
// skill folder a nested one lives in. link is the skill's source page, only when one is known.
// authorInferred: the author came from Organize reading the skill, not from its frontmatter or repo.
// theme: one of SKILL_THEMES, set by Organize on top-level skills only.
export type SkillInfo = { key: string; name: string; desc: string; path: string; origin: string; parent?: string; cmd?: string; link?: string; author?: string; authorInferred?: true; theme?: string };
// authorsPending / themesPending: skills Organize has not read yet for that field.
export type SkillCatalog = { origins: SkillOrigin[]; skills: SkillInfo[]; authorsPending: number; themesPending: number };
export const SKILL_THEMES = [
  'Animation & motion', 'UI & design', 'Frontend & mobile', 'Video & media', 'Illustration & 3D', 'Writing & voice',
  'Review & verify', 'Planning & workflow', 'APIs & integrations', 'Auth', 'Docs & office files', 'Browser & automation', 'Other',
] as const;
// A skill the main agent loaded live, across sessions. id is the path when known, else the name the agent used.
export type SkillUse = { id: string; name: string; path?: string; count: number; last: number };
// The extra input of a deep suggestion; recent and summary pick which parts of the chat it reads.
export type SkillDeep = { note: string; recent: boolean; summary: boolean };
// A suggested skill: key from the catalog, why in the user's language.
export type SkillPick = { key: string; why: string };

// The explain panel: an answer's text comes first, its drawing (an SVG) may follow and be replaced once reviewed.
export type ExplainTurn = { question: string; text: string };
type ExplainBase = { sessionId: string; thread: string; index: number };
export type ExplainEvent =
  | (ExplainBase & { type: 'explain-answer'; text: string })
  | (ExplainBase & { type: 'explain-drawing'; svg: string })
  | (ExplainBase & { type: 'explain-error'; error: string });

// A spoken recap of one reply (reply is its item id); url is null until ready, 'dropped' means failed, superseded or evicted.
export type VoiceState = 'preparing' | 'ready' | 'dropped';
export type VoiceClip = { type: 'voice'; sessionId: string; id: string; reply: string; state: VoiceState; url: string | null; text: string; words: number };
// A spoken summary of a whole replay (id is its tool call id). step names the running part while preparing; 'dropped' means evicted.
export type ReplayVoice = {
  type: 'replay-voice'; sessionId: string; id: string; state: 'preparing' | 'ready' | 'failed' | 'dropped';
  step: 'script' | 'audio' | null; url: string | null; text: string; words: number; error: string | null;
};

// Voice input (hold Space). Hold states, text and errors reach only the client holding; engine states reach every client.
// take is the client's take id: a message with it is about that take, one without it is an engine state.
// Every take ends with exactly one message carrying text, error or cancelled.
export type SttState = 'idle' | 'starting' | 'ready' | 'recording' | 'transcribing' | 'unavailable';
export type CaptionSegment = { text: string; startMs: number; endMs: number };
export type CaptionsDraft = { type: 'captions-draft'; path: string; durationMs?: number; segments?: CaptionSegment[]; error?: string };
export type SttMessage = { type: 'stt'; state: SttState; take?: number; text?: string; error?: string; cancelled?: true };

// A voice call with Codex realtime, one per socket, named by the client's callId. offer numbers its SDP offers: sdp
// answers one, and reconnecting with an offer means that one is gone and the client should send a newer one.
export type CallState = 'connecting' | 'live' | 'reconnecting' | 'ended' | 'error';
export type CallLine = { role: 'user' | 'assistant'; text: string; at: number };
export type CallReport = { state: 'working' } | { state: 'ready'; text: string; file: string } | { state: 'failed'; error: string };
// One line of what the agent behind the voice does; a later entry with the same id replaces it, and one with no text removes it.
// [DEBUG-calltime] One oai-events message as metadata: deltas counts the .delta events skipped since the previous one.
export type CallRtEvent = {
  age: number; type: string; deltas?: number; response?: string; status?: string; reason?: string; items?: string[]; item?: string; role?: string; name?: string; code?: string;
};

// A request heads the steps of one delegated turn; title is the tooltip (the full request, or the command a step ran).
// until: a held command row goes out at this time (ms) unless call-undo takes it back.
// usage: a request's tokens since its turn began, and its length in ms once it ended.
export type CallActivity = {
  id: string; kind: 'request' | 'step' | 'agent' | 'command'; text: string; title?: string; state: 'running' | 'done' | 'failed'; at: number; until?: number;
  usage?: { input: number; cached: number; output: number; ms: number | null };
};
// Running totals of the agent behind the voice; limit* are the Codex usage limit's percent used at call start and now.
// credits/usd: Codex's own estimate for the backing thread, null until it has one.
export type CallUsage = {
  agentInput: number; agentCached: number; agentOutput: number; limitAtStart: number | null; limitNow: number | null; credits: number | null; usd: number | null;
};
// The state plus only what changed; file is the saved conversation once the call ended. busy: the agent behind the voice is in a turn.
export type CallMessage = {
  transport?: 'helper'; media?: HelperMedia; helperOffer?: number; fallback?: 'browser';
  type: 'call'; sessionId: string; callId: string; state: CallState; sdp?: string; offer?: number; line?: CallLine; error?: string; file?: string;
  report?: CallReport; activity?: CallActivity; busy?: boolean; usage?: CallUsage;
  // chime: a subagent's report arrived. held: reports wait for the user's next pause, which the client answers with call-pause.
  chime?: true; held?: boolean;
};

export type HelperMedia = { offer: number; peer: RTCPeerConnectionState; playback: 'pending' | 'playing' | 'blocked'; muted: boolean; seq: number };
export type HelperClientMessage =
  | { type: 'helper-hello'; version: 1; runId: string; token: string }
  | { type: 'helper-offer'; runId: string; offer: number; sdp: string }
  | ({ type: 'helper-media'; runId: string } & HelperMedia)
  | { type: 'helper-levels'; runId: string; mic: number; out: number }
  | { type: 'helper-pause'; runId: string }
  | { type: 'helper-rt'; runId: string; events: CallRtEvent[] }
  | { type: 'helper-error'; runId: string; code: string; message: string };
export type HelperServerMessage =
  | { type: 'helper-ready'; callId: string; runId: string; muted: boolean; seq: number; meter: boolean; held: boolean; levelsMs: number }
  | { type: 'helper-answer'; runId: string; offer: number; sdp: string }
  | { type: 'helper-redial'; runId: string; offer: number }
  | { type: 'helper-control'; runId: string; muted?: boolean; seq?: number; meter?: boolean; held?: boolean }
  | { type: 'helper-stop'; runId: string };

// The CLI's AskUserQuestion input, trimmed to what the card shows.
export type Question = { question: string; header: string; multiSelect: boolean; options: { label: string; description: string; preview?: string }[] };
// answers is keyed by question text; mode is the mode an approved plan runs in; feedback sends a plan back.
// always: allowed for the rest of the asking agent's session.
export type AskReply = { answers?: Record<string, string>; mode?: Mode; feedback?: string; always?: true };

// A replay manifest, loaded on demand; page urls are served read-only from the manifest's folder.
export type ReplayPage = { id: string; title: string; url: string; width: number; height: number };
// quiz: the quiz.json beside the manifest, when there is one; the viewer names it as the answer key, never a page's path.
// theme: the manifest's "theme": "auto", so its pages follow the app's theme; without it they stay light.
export type ReplayInfo = { title: string; pages: ReplayPage[]; error: string | null; quiz?: string; theme?: 'auto' };
// A page picture the replay tool rendered for its report; old results without png lines have none.
export type ReplayPng = { id: string; png: string };

// carbon is a skin over dark: pages get data-theme=dark plus data-skin=carbon.
export const PAGE_THEMES = ['light', 'dark', 'carbon'] as const;
export type PageThemeName = (typeof PAGE_THEMES)[number];

export type ClientMessage =
  | { type: 'claude-accounts-list' }
  | { type: 'claude-account-create'; name: string; folders: string[] }
  | { type: 'claude-account-edit'; accountId: string; patch: Partial<Omit<ClaudeAccount, 'id'>> }
  | { type: 'claude-account-remove' | 'claude-account-login-start' | 'claude-account-login-cancel' | 'claude-account-logout'; accountId: string }
  | { type: 'claude-account-login-code'; accountId: string; code: string }
  | { type: 'desktop-install-status' | 'desktop-install-start' | 'desktop-install-dismiss' }
  | { type: 'desktop-shell-status' | 'desktop-shell-rebuild' | 'desktop-shell-check-update' | 'desktop-shell-install-update' }
  | { type: 'voice-capabilities'; native: boolean }
  | { type: 'voice-audio-offer'; id: string; sdp: string }
  | { type: 'voice-audio-ready'; id: string }
  | { type: 'voice-audio-failed'; id: string; error: string }
  | { type: 'voice-cancel'; sessionId: string; id: string; kind: 'recap' | 'replay' }
  | RunClientMessage
  // Without handoff the server writes one from the source's conversation; model and effort come together.
  | { type: 'group-open'; sessionId: string; folder: string; instruction: string; handoff?: string; worktree: boolean; model?: string; effort?: Effort }
  | { type: 'group-message'; sessionId: string; target: string; text: string }
  | { type: 'group-read'; sessionId: string }
  | { type: 'group-keep' | 'group-delete'; groupId: string }
  // Replaces the list of sessions sessionId controls; answered with pair-set. Empty unpairs all.
  | { type: 'pair-set'; sessionId: string; targets: string[] }
  // The user's answer to a pending pair-draft (id) in the controller sessionId.
  | { type: 'pair-send'; sessionId: string; id: string; text: string }
  | { type: 'pair-discard'; sessionId: string; id: string }
  // The controller sessionId's send mode for one target: direct sends without a draft card.
  | { type: 'pair-direct'; sessionId: string; target: string; direct: boolean }
  // The controller sessionId's auto-approve for one target: on, asks the checker passes go to the controller's model.
  | { type: 'pair-auto'; sessionId: string; target: string; on: boolean }
  // The user's edit of a pending draft before sending: target moves a pair_send draft to another session the controller
  // controls; open replaces an open_session draft's folder, model, effort and worktree. A refusal comes back as the draft's error.
  | { type: 'pair-retarget'; sessionId: string; id: string; target?: string; open?: Omit<PairOpen, 'instruction'> }
  // The composer's "New linked session" popover: asks the controller's agent to draft an open_session with these values
  // fixed; text is what the user typed, sent along as the request (may be empty).
  | { type: 'pair-open-request'; sessionId: string; open: Omit<PairOpen, 'instruction'>; text: string }
  // The controller sessionId's Autopilot: on, its pair_send and open_session deliver without a card. Kept per session.
  | { type: 'pair-autopilot'; sessionId: string; on: boolean }
  | { type: 'hello'; sessionId: string | null; afterSeq: number; serverId?: string; nativeCall?: true }
  // App-level heartbeat: the server answers pong, so the client notices a link the browser still thinks is open.
  | { type: 'ping' }
  // Every session this client peeks at besides the one on screen; replaces the previous set.
  | { type: 'peek'; ids: string[] }
  // id becomes the message's id, so the client can match the echo to what it shows as sending.
  // style starts the CLI with that reply style; seen becomes a note to the model on this turn.
  | { type: 'send'; sessionId: string; text: string; pastes?: string[]; files?: Upload[]; thumbs?: (string | null)[]; links?: TextLink[]; id?: string; style?: ReplyStyle; seen?: StretchSeen }
  | { type: 'permission-answer'; sessionId: string; id: string; allow: boolean; reply?: AskReply }
  // A ```ui block of the latest reply that fell back to raw JSON; index is its order among the reply's ui blocks.
  | { type: 'ui-block-failed'; sessionId: string; itemId: string; index: number; blockType: string; why: string }
  | { type: 'interrupt'; sessionId: string }
  | { type: 'resume-turn'; sessionId: string; style?: ReplyStyle }
  // Ends a CLI that did not answer a stop; the transcript stays and the next send resumes it.
  | { type: 'force-stop'; sessionId: string }
  // Runs the chosen read-only checkers on the last reply's flagged claims.
  | { type: 'claims-verify'; sessionId: string; agents: ClaimAgent[]; claimId?: string }
  | { type: 'claims-check'; sessionId: string; replyId: string }
  // Restarts the session's CLI so new instructions, settings and skills apply; the transcript stays.
  | { type: 'reload'; sessionId: string; style?: ReplyStyle }
  // Runs the context handoff now, past the automatic retry limit; refused while the session works.
  | { type: 'handoff'; sessionId: string }
  // The handoff card's ×: stops a live handoff, or clears a finished card.
  | { type: 'handoff-dismiss'; sessionId: string }
  // Turns Remote Control on or off; a refusal comes back as a notice.
  | { type: 'remote-control'; sessionId: string; on: boolean }
  // Session link. invite: new code (replaces an open invite). close: cancels an invite or join, or unlinks.
  // answer: the host's Accept/Decline on a request. forward: hands a held note to this session's agent.
  | { type: 'link-invite' | 'link-close'; sessionId: string }
  | { type: 'link-join'; sessionId: string; code: string; relay?: string }
  // requestId: the inviting request's id the user saw; the server requires it and ignores a stale one.
  | { type: 'link-answer'; sessionId: string; accept: boolean; requestId?: string }
  | { type: 'link-note'; sessionId: string; text: string }
  | { type: 'link-forward'; sessionId: string; itemId: string }
  | { type: 'link-seen'; sessionId: string }
  // secret: a named value for the peer, answered with link-secret-result. move: takes session from's live link into
  // sessionId. env: writes a received secret's NAME=value line to path, answered with link-env-result; replace confirms
  // overwriting an existing NAME line.
  | { type: 'link-secret'; sessionId: string; name: string; value: string }
  // Older clients' Wake on notes switch: on maps to agent 'tell', off to 'off'.
  | { type: 'link-wake'; sessionId: string; on: boolean }
  | { type: 'link-agent'; sessionId: string; mode: LinkAgentMode }
  | { type: 'link-move'; sessionId: string; from: string }
  // itemIds: the held notes the client showed; required by the server, only the ones still held are forwarded.
  | { type: 'link-forward-all'; sessionId: string; itemIds?: string[] }
  | { type: 'link-env'; sessionId: string; itemId: string; path: string; replace?: true }
  // A received secret's (or an agent secret draft's) value, answered with link-reveal to the asking socket only.
  | { type: 'link-reveal'; sessionId: string; itemId: string }
  // An agent draft: send it to the peer, or discard it.
  | { type: 'link-draft'; sessionId: string; itemId: string; send: boolean }
  // fresh: the user is looking at the list (Ctrl+K, Start), so stale Codex rows may boot the app-server to refresh.
  | { type: 'list-past'; fresh?: boolean }
  | { type: 'find-dirs'; query: string }
  // Full-text search over saved conversations, answered with search-found; cwd limits it to one folder.
  | { type: 'search'; query: string; cwd?: string }
  // A question in plain words; Haiku picks matching sessions from local candidates. One in flight per client.
  | { type: 'search-ai'; query: string; cwd?: string }
  // The question changed before the answer came; ends the model call.
  | { type: 'search-ai-stop' }
  // Omitted settings come from the server's defaults for new tabs.
  // account main: the main Claude account, even in a folder an extra account owns.
  | ({ type: 'open'; cwd: string; account?: 'main' } & Partial<Settings>)
  | { type: 'resume'; id: string; widget?: true }
  // req asks for a settings-result answer.
  | { type: 'set-mode'; sessionId: string; mode: Mode; req?: string }
  // keys name files in ~/.claude/mcp; servers maps other server names to on/off. mcp-status asks for the menu with fresh states.
  | { type: 'set-mcp'; sessionId: string; keys: string[]; servers?: Record<string, boolean>; keepDefault?: boolean }
  | { type: 'mcp-status'; sessionId: string }
  // The panel header's pick for this session; null asks again on the next browser call.
  | { type: 'set-browser'; sessionId: string; choice: BrowserChoice | null }
  // Starts a server's sign-in, or reconnects it once the user signed in elsewhere.
  | { type: 'mcp-auth' | 'mcp-reconnect'; sessionId: string; server: string }
  | { type: 'set-model'; sessionId: string; model: string; effort: Effort; speed?: CodexSpeed; req?: string }
  | { type: 'set-advisor'; sessionId: string; on: boolean; req?: string }
  | { type: 'set-speed'; sessionId: string; speed: CodexSpeed; req?: string }
  | { type: 'set-codex-agent-speed'; sessionId: string; speed: CodexSpeed; req?: string }
  // A model of the other provider on a tab with messages: a new tab on it, seeded with a handoff of this one.
  | { type: 'switch-provider'; sessionId: string; model: string; effort: Effort }
  | { type: 'request-session'; sessionId: string; folder: string; instruction: string }
  // Close stops the live query; the transcript stays.
  // unpair: a paired target leaves its controller's pair before it closes.
  | { type: 'close'; sessionId: string; unpair?: boolean }
  | { type: 'rename'; id: string; title: string }
  // A new title written from the whole conversation so far.
  | { type: 'retitle'; id: string }
  | { type: 'archive'; id: string; archived: boolean }
  // worktree: also remove the managed worktree of a branch tab (refused when it has uncommitted changes).
  | { type: 'delete'; id: string; worktree?: true }
  | { type: 'continue-in-worktree'; sessionId: string; viewRoot: string }
  | { type: 'list-dirs'; path: string }
  | { type: 'stop-task'; sessionId: string; taskId: string }
  | { type: 'agent-message'; sessionId: string; agentId: string; text: string }
  // Streams one process log to this client; null stops it. source pins one of its sources (a LogSourceInfo key).
  | { type: 'watch-log'; sessionId: string; taskId: string | null; source?: string }
  | { type: 'dismiss'; sessionId: string; id: string }
  // The sheet opened: old chapters may get Haiku titles now.
  | { type: 'map-open'; sessionId: string }
  // id is the ask_round tool_use id; one answer per question, in order.
  | { type: 'round-answer'; sessionId: string; id: string; answers: RoundPick[]; extra?: string }
  // Practice mode clicks; the server grades and answers with a new practice snapshot.
  // start: an offer chip opened Focus before the agent's practice_open arrived.
  | { type: 'practice-start'; sessionId: string; topic: string; title: string; questions: number; check: boolean }
  | { type: 'practice-answer'; sessionId: string; blockId: string; itemId: string; option: number }
  | { type: 'practice-hint' | 'practice-skip' | 'practice-report'; sessionId: string; blockId: string; itemId: string }
  | { type: 'practice-reason'; sessionId: string; blockId: string; itemId: string; text: string }
  | { type: 'practice-next' | 'practice-end'; sessionId: string; blockId: string }
  | { type: 'practice-save'; sessionId: string; blockId: string; save: boolean }
  // The theme the client paints model pages in, so the server's check PNGs match it.
  | { type: 'page-theme'; theme: PageThemeName }
  // id is the ask_prototype tool_use id; empty values and note means "reply in chat".
  | { type: 'proto-answer'; sessionId: string; id: string; values: Record<string, unknown>; note: string; variant?: string | null; comments?: ProtoComment[] }
  // id is the ask_checklist tool_use id; no ticks and no note means "reply in chat".
  | { type: 'checklist-answer'; sessionId: string; id: string; ticked: number[]; note: string }
  // id is the visual_mode card's id; remember saves where as the visualBuild setting.
  | { type: 'visual-mode-answer'; sessionId: string; id: string; where: VisualWhere; remember: boolean; figure?: boolean; skipped?: true }
  // id is the ask_upload tool_use id; no files cancels the ask.
  | { type: 'upload-answer'; sessionId: string; id: string; files?: Upload[] }
  // Content tools. key: a new value for the keyring, never echoed back; null removes it.
  | { type: 'content-providers-load' }
  | { type: 'content-provider-set'; id: string; provider: string; key?: string | null; capMicroUsd?: number }
  // folder: the session's folder; the server maps it to its content project.
  | { type: 'content-assets-load'; folder: string }
  | { type: 'content-asset-note'; project: string; assetId: string; revision?: number; text: string }
  | { type: 'content-job-answer'; jobId: string; approve: boolean }
  | { type: 'content-job-cancel'; jobId: string }
  // id is the content_review tool_use id; no answer cancels the review.
  | { type: 'review-answer'; sessionId: string; id: string; answer?: ReviewAnswer }
  // Takes a queued message back before Claude reads it; now sends it again as an interrupting message.
  | { type: 'retry-unsent'; sessionId: string; id: string }
  | { type: 'unqueue'; sessionId: string; id: string; then: 'remove' | 'now' }
  | { type: 'replay-load'; sessionId: string; id: string }
  // Stops a generate_image job still running; id is its tool_use id.
  | { type: 'image-stop'; sessionId: string; id: string }
  | { type: 'changes-load'; sessionId: string; id: string; path: string }
  // GitHub pane: load on open (fresh skips the cache), lists on demand, actions answered by gh-done with the same req.
  // Run metrics. incidents-load also subscribes the socket to later incidents messages; incident-file runs only on the user's click.
  | { type: 'metrics-load'; sessionId: string }
  | { type: 'incidents-load' }
  | { type: 'metrics-compare-load'; weeks?: number }
  // An agent writes the issue from the incident (context: the user's optional note) and files it to the build's repo.
  | { type: 'incident-file'; id: string; req: string; context?: string }
  // Removes one entry (a false positive) or a whole history. turn needs sessionId; week hides a row by its key.
  | { type: 'metrics-dismiss'; scope: 'incident' | 'turn' | 'week'; id: string; sessionId?: string; weeks?: number }
  | { type: 'metrics-clear'; scope: 'incidents' | 'turns' | 'weeks'; sessionId?: string; weeks?: number }
  | { type: 'gh-load'; sessionId: string; viewRoot?: string; fresh?: boolean }
  | { type: 'gh-list'; sessionId: string; viewRoot?: string; kind: GhList['kind'] }
  | { type: 'gh-action'; sessionId: string; viewRoot?: string; req: string; action: GhAction }
  // req tells a late answer from the newest one for the same key.
  | { type: 'gh-diff'; sessionId: string; viewRoot?: string; key: string; req: string; spec: GhDiffSpec }
  // Puts a card's file back as it was before the turn, or only one hunk (its index in changes-detail); refused mid-turn.
  | { type: 'changes-revert'; sessionId: string; id: string; path: string; hunk?: number; req: string }
  // Takes a revert back by the undo token changes-reverted gave.
  | { type: 'changes-undo'; sessionId: string; undo: string; req: string }
  | { type: 'changes-index'; sessionId: string; req: string }
  // Unchanged old-side lines [from, from + count) of a card's file, 1-based, for a collapsed gap.
  | { type: 'changes-context'; sessionId: string; id: string; path: string; from: number; count: number }
  | { type: 'agent-load'; sessionId: string; id: string }
  // A failed command row's output; id is its tool_use id.
  | { type: 'tool-output-load'; sessionId: string; id: string }
  // The usage popover's detail for one context category id (memory files, MCP servers, skills…).
  | { type: 'context-load'; sessionId: string; category: string }
  // The agents panel's detail: [row id, rev cursor] pairs, at most 8; Claude subagents read from their transcripts, Codex agents from memory.
  | { type: 'agent-activity'; sessionId: string; since: [string, number][] }
  // Watch mode's timeline: the newest page without before, then older pages with the reply's before.
  | { type: 'watch-load'; sessionId: string; before?: number }
  // Watch mode polls running subagents: [spawning tool_use id, rev cursor] pairs, at most 32.
  | { type: 'watch-subs'; sessionId: string; since: [string, number][] }
  // Events older than seq before, about a page, starting at a prompt; until (a seq) or id (an event id) stretches the page back to include it.
  // Seqs of a resumed session's history before its last compaction are 0 or below.
  | { type: 'history-load'; sessionId: string; before: number; until?: number; id?: string }
  // Searches every event of the session, loaded by this client or not.
  | { type: 'history-find'; sessionId: string; query: string }
  // The user started typing: the server starts that session's CLI so the first reply skips its boot.
  // spare: a guessed intent (focus, a restored draft, dictation) that boots only into a free idle slot, never in Lite.
  | { type: 'warm'; sessionId: string; style?: ReplyStyle; spare?: boolean }
  | { type: 'tree-list' | 'tree-read'; sessionId: string; viewRoot?: string; path: string }
  // Go to file: paths of the session folder matching query.
  | { type: 'tree-find'; sessionId: string; viewRoot?: string; query: string }
  // The composer's @ menu and file picker: find searches the session folder's files and folders; list reads one folder
  // anywhere (relative paths start at the session folder, "~" is home). req pairs the answer with its ask.
  | { type: 'mention-find'; sessionId: string; query: string; req: string }
  | { type: 'mention-list'; sessionId: string; path: string; req: string }
  | { type: 'voice-set'; on: boolean }
  // Voice input: warm boots the engine on composer intent; start and stop follow the Space hold, cancel drops a take.
  | { type: 'stt-warm' }
  | { type: 'stt-start' | 'stt-stop' | 'stt-cancel'; take: number }
  // Draft captions for a local audio or video file, transcribed by ElevenLabs.
  | { type: 'captions-draft'; path: string }
  | { type: 'client-diag'; scope: 'dictation'; events: Record<string, string | number | boolean | null | undefined>[] }
  // Voice call: call-start opens this socket's call; for the running call, a higher offer number redials it.
  | { type: 'call-start'; sessionId: string; callId: string; sdp: string; offer: number }
  | { type: 'call-helper-start'; sessionId: string; callId: string }
  | { type: 'call-mute'; callId: string; muted: boolean; seq: number }
  | { type: 'call-meter'; callId: string; on: boolean }
  // call-pause: the mic went quiet while reports were held; repeated each quiet second until they are said.
  | { type: 'call-stop' | 'call-report' | 'call-dismiss' | 'call-pause'; callId: string }
  // The pointer is on the call button: the server summarizes that session ahead of the click.
  | { type: 'call-warm'; sessionId: string }
  // [DEBUG-calltime] Metadata of the realtime service's oai-events (types, statuses, function names), never text; age is ms since it arrived.
  | { type: 'call-rt'; callId: string; events: CallRtEvent[] }
  // call-undo: take back a held command row (CallActivity.until) by its id.
  | { type: 'call-undo'; callId: string; id: string }
  // The Listen button: reply is the agent item id, text its raw reply and prompt the request that led to it.
  | { type: 'voice-recap'; sessionId: string; reply: string; prompt: string; text: string }
  | { type: 'voice-preview'; id: string; voice: CallVoice | null }
  | { type: 'voice-preview-cancel'; id: string }
  // The replay viewer's Listen button: one spoken summary of the whole replay, made once and cached.
  | { type: 'replay-voice'; sessionId: string; id: string }
  // The sound robot's live part of a line (what finished, by name), in its own voice.
  | { type: 'voice-line'; text: string; glitch: boolean }
  // Quit tarcsweb: quit-check asks what would be cut off, quit shuts the app down.
  | { type: 'quit-check' | 'quit' }
  | { type: 'connect-check' }
  | { type: 'login-start' | 'login-cancel' | 'logout' }
  // The code the sign-in page shows, written to the waiting CLI's stdin.
  | { type: 'login-code'; code: string }
  // codex-check starts Codex's app-server if needed and reads the account.
  | { type: 'codex-check' | 'codex-login-cancel' | 'codex-logout' | 'codex-models' }
  | { type: 'codex-agent-fast'; sessionId: string | null }
  | { type: 'claude-models'; accountId?: string }
  // opencode-check reads the install, integrations and catalog again.
  | { type: 'opencode-check' | 'opencode-models' }
  | { type: 'codex-login-start'; flow: CodexLoginFlow }
  | { type: 'settings-load' }
  // Starts the call's Codex app-server if it is not running; the answer is cached for minutes.
  | { type: 'call-voices-load' }
  | { type: 'settings-set'; id: string; patch: SettingsPatch }
  // update-check asks GitHub now; update installs that release tag and restarts the app.
  | { type: 'update-check' }
  | { type: 'update'; tag: string }
  // Opens the app now in this mode (Settings' Open now); the reply is an 'open-surface-result'.
  | { type: 'open-surface'; id: string; mode: OpenMode; path?: string }
  // Opens the engine, waits for its client, then saves it and tells the other clients; the reply is an 'engine-switch-result'.
  | { type: 'engine-switch'; id: string; mode: OpenMode; path?: string; askEngine?: boolean }
  // A client opened by switch gen is on screen (web: the eg URL parameter; native: TARCSWEB_ENGINE_GEN).
  | { type: 'engine-ready'; gen: number }
  | { type: 'terminal-answer'; id: string; allow: boolean; always?: true }
  | { type: 'terminal-hooks-load' }
  | { type: 'terminal-hooks-preview'; on: boolean }
  | { type: 'terminal-hooks-set'; on: boolean; base: string; req: string }
  | { type: 'folder-menu-load' }
  | { type: 'folder-menu-set'; on: boolean; req: string }
  // The window gained focus, so it is the one a right-click open goes to.
  | { type: 'seen' }
  // Brings the window with this title to the front, right after an open-folder.
  | { type: 'raise'; title: string }
  // Opens an http(s) page in the user's own Chrome.
  | { type: 'open-url'; url: string }
  | { type: 'open-local'; sessionId: string; path: string }
  // A composed visual (render_ui, ask_prototype) opened the same way; the server stores it and opens its signed URL.
  | { type: 'open-html'; html: string; title: string }
  // thread groups one panel's follow-ups; turns is what the panel already shows.
  // deep: answer from a fork of the whole conversation with the session's model instead of the recent messages with Sonnet.
  | { type: 'explain'; sessionId: string; thread: string; excerpt: string; turns: ExplainTurn[]; question: string; deep?: boolean }
  // A click in the plugin band; key names the element, path finds a keyless one; href is a clicked link.
  | { type: 'ui-press'; sessionId: string; plugin: string; key: string | null; path: number[]; href?: string }
  | { type: 'ui-prompt-answer'; sessionId: string; id: string; answer: UiPromptAnswer }
  // The skills library: the catalog (with the session's project skills and slash names), and a model's picks for this chat.
  // draft is the composer's unsent text. One suggestion in flight per client; stop ends it.
  | { type: 'skills-load'; sessionId?: string }
  | { type: 'skills-suggest'; sessionId: string; draft: string; deep?: SkillDeep }
  | { type: 'skills-suggest-stop' }
  // Drops one entry from the Recent list.
  | { type: 'skills-forget'; id: string }
  // Finds authors and themes for skills that have none, with the tab's provider (none: the signed-in default). One run per client.
  | { type: 'skills-organize'; sessionId?: string }
  | { type: 'skills-organize-stop' };

// Browser panel. It talks over its own socket (/ws/browser); live frames arrive there as binary JPEG messages.
export type BrowserStatus = 'stopped' | 'starting' | 'live' | 'error';
export type BrowserTab = { id: string; title: string; url: string; owner?: string | null };
// The tool layers that can drive the panel's Chrome, one header badge each.
export type BrowserTool = 'claude' | 'playwright' | 'devtools';
// engine names the Chrome in use; port is its DevTools port, which the panel packs attach to. held: stopped by the owner,
// so an open panel waits for Start instead of starting it again. tools: layers some running session has on. agents: the
// owner's switch that lets agents use the panel; off, they never start or route to it. unavailable: layers the panel
// cannot run on this machine, with the reason shown to the owner.
// rec: the running recording (since: epoch ms; saving once stopped, until the file is written). saved: the newest
// finished one. recWhy: why recording cannot run here; recError: why the last recording failed.
// setupWindow: the panel's profile is open as a normal Chrome window on the desktop, so the panel shows no page until it
// closes. setupError: why the last setup window could not open or closed with an error.
export type BrowserState = {
  surface?: { memfd: string; socket: string; target: string } | null;
  activity?: { session: string; text: string; at: number } | null;
  notice?: { text: string; at: number } | null;
  status: BrowserStatus; error: string | null; engine: string | null; port: number | null; held: boolean; agents: boolean;
  tabs: BrowserTab[]; active: string | null; canBack: boolean; canForward: boolean; loading: boolean; tools: BrowserTool[];
  unavailable: Partial<Record<BrowserTool, string>>;
  rec: { since: number; title: string | null; saving?: boolean } | null; saved: BrowserVideo | null; recWhy: string | null; recError: string | null;
  claude: BrowserClaudeSetup | null; setupWindow: boolean; setupError: string | null;
  // An agent's tool call is running on this Chrome.
  driving: boolean;
};
// How far Claude in Chrome is set up in the panel's profile, read from its files; null until checked or when the panel
// cannot host it here. host: Claude Code's native host is reachable. signedIn: the extension stored its bridge device id.
// flatpak: the panel runs Flatpak Chrome, which /chrome does not set up. desktop: a setup window can open on the desktop.
// checked: epoch ms of the last check.
export type BrowserClaudeSetup = { extension: boolean; host: boolean; signedIn: boolean; flatpak: boolean; desktop: boolean; checked: number };
// A saved recording of the panel: src and poster (its first frame) are signed URLs; ms is its length.
export type BrowserVideo = { path: string; src: string; poster: string | null; ms: number; w: number; h: number; bytes?: number; title?: string | null };
// A finished recording in the panel's library; at is when it started (epoch ms).
export type BrowserRecording = BrowserVideo & { at: number };
// What keeps Chrome running: an open panel, a session with a panel pack on, a recording, or nothing (it stops once idle).
export type BrowserWhy = 'panel' | 'session' | 'recording' | 'idle';
// meta: the viewport size in CSS px that the next frames show; input coordinates use it.
// activity and run go only to watch sockets (/ws/browser?watch=1): a session's tool call on a layer, turn counting that
// session's turns; and whether Chrome runs, for the header icon.
// cursor: an agent moved or pressed the mouse in the shown tab, at viewport CSS px; the owner's own input never sends it.
// shape is the page's cursor at that point: a link hand, a text I-beam, or the arrow for everything else.
export type CursorShape = 'arrow' | 'hand' | 'text';
export type BrowserFeedback = { id: string; src: string; text: string; name: string };
export type BrowserServerMessage =
  | { type: 'feedback'; item?: BrowserFeedback; error?: string }
  | { type: 'state'; state: BrowserState }
  | { type: 'meta'; w: number; h: number }
  | { type: 'cursor'; kind: 'move' | 'down'; x: number; y: number; shape: CursorShape }
  // Answer to record-list, then pushed again to that socket whenever the library changes; newest first.
  | { type: 'recordings'; list: BrowserRecording[] }
  | { type: 'activity'; tool: BrowserTool; session: string; turn: number }
  // show_url opened a page for that session's user to look at.
  | { type: 'show'; session: string }
  | { type: 'run'; status: BrowserStatus; why: BrowserWhy | null; agents: boolean };
export type BrowserButton = 'none' | 'left' | 'middle' | 'right';
// Longest text message; even at 6 JSON bytes per char it stays under the socket's 1 MiB frame cap.
export const BROWSER_TEXT_MAX = 100_000;
// mods is the CDP bitmask: Alt 1, Ctrl 2, Meta 4, Shift 8.
export type BrowserClientMessage =
  | { type: 'feedback'; action: 'area'; x: number; y: number; w: number; h: number }
  | { type: 'feedback'; action: 'marks'; ids: string[]; color?: string }
  | { type: 'feedback'; action: 'hover' | 'pick' | 'screenshot' | 'off'; x?: number; y?: number; color?: string }
  // open keeps Chrome alive; visible streams frames, at most w x h device px. dpr turns that back into the CSS size the window takes.
  // sw x sh is the panel's monitor in CSS px, which sizes the hidden screen.
  | { type: 'view'; open: boolean; visible: boolean; w: number; h: number; dpr?: number; sw?: number; sh?: number }
  | { type: 'start' | 'stop' | 'back' | 'forward' | 'reload' | 'tab-new' }
  | { type: 'navigate'; url: string }
  // tab-open opens url in a new tab and shows it; claude-check re-reads the Claude in Chrome setup now.
  | { type: 'tab-open'; url: string }
  | { type: 'claude-check' }
  // Opens or closes the setup window: the panel's profile as a normal Chrome window on the desktop.
  | { type: 'setup-window'; open: boolean }
  // The agents switch, saved in the config; watch sockets may send it too.
  | { type: 'agents'; on: boolean }
  // Starts or stops recording the active tab; record-delete removes a saved recording.
  | { type: 'record'; on: boolean }
  | { type: 'record-delete'; path: string }
  // record-list asks for the library (and its later changes); record-clear deletes every finished recording.
  | { type: 'record-list' | 'record-clear' }
  | { type: 'tab-select' | 'tab-close'; id: string }
  | { type: 'mouse'; kind: 'move' | 'down' | 'up' | 'wheel'; x: number; y: number; button: BrowserButton; buttons: number; clicks: number; mods: number; dx: number; dy: number }
  | { type: 'key'; kind: 'down' | 'up'; key: string; code: string; keyCode: number; text: string; mods: number; location: number; repeat: boolean }
  | { type: 'text'; text: string };
