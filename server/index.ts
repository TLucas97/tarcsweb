import { createServer, type IncomingMessage, type ServerResponse } from 'node:http';
import { tr } from './i18n.ts';
import { randomUUID } from 'node:crypto';
import { homedir } from 'node:os';
import { WebSocketServer, type RawData, type WebSocket } from 'ws';
import { SessionManager, tabDefaults } from './sessions.ts';
import * as metrics from './metrics/store.ts';
import { fileIssue } from './metrics/issues.ts';
import { CommanderWatch } from './commanderWatch.ts';
import { findDirs, listDirs } from './dirs.ts';
import { pruneImages, saveTab, serveFile } from './files.ts';
import { serveBoard } from './board/http.ts';
import { staticServer } from './static.ts';
import { findMentions, findTree, listMentions, listTree, readTree } from './tree.ts';
import { oneLine, type Session } from './session.ts';
import { repoRoot } from './changes/git.ts';
import { LogWatch } from './procLog.ts';
import { config } from './config.ts';
import { connectFor, connect } from './connect.ts';
import { Login, login } from './login.ts';
import { accountFolders, claudeAccount, createClaudeAccount, editClaudeAccount, listClaudeAccounts, removeClaudeAccount } from './claudeAccounts.ts';
import { sharingKeys } from './protocol.ts';
import { isAbsolute } from 'node:path';
import { codex } from './codex/client.ts';
import { codexAccount } from './codex/account.ts';
import { opencodeAccount } from './opencode/account.ts';
import { opencodeServer } from './opencode/server.ts';
import { stt } from './stt.ts';
import { draftCaptions } from './content/captions.ts';
import { callCodex, calls } from './voiceCall.ts';
import { callVoices, unknownCallVoice } from './callVoices.ts';
import { codexVoice } from './voiceCodex.ts';
import { browser } from './browser.ts';
import { checkPatch, onAgentsChange, saveSettings, settingsView } from './settings.ts';
import { setKeepAwake } from './keepAwake.ts';
import { updater } from './update.ts';
import { onPerfChange, perfChosen, perfForced, perfProfile, tuning } from './profile.ts';
import { machineFacts } from './machine.ts';
import { sweepCold } from './coldLog.ts';
import { search } from './search/index.ts';
import { AiSearch } from './search/ai.ts';
import { SkillOrganize, SkillSuggest, invalidateSkills, skillCatalog } from './skills.ts';
import { forgetSkillUse, skillUsage } from './skillUsage.ts';
import { serveTools, setToolBase } from './mcpHost.ts';
import { setPageTheme, stopHelper } from './modTools.ts';
import { PEEK_MAX, liteEvent, peekTail } from './peek.ts';
import { PRACTICE_TOPIC_ID, codexInstalled, probeCodex } from './appTools.ts';
import { bindContent } from './content/tools.ts';
import { answerJob, cancelJob, configure, currentJobs, initContent, providerViews } from './content/jobs.ts';
import { answerReview, reviewAnswer } from './content/reviews.ts';
import { projectOf } from './content/paths.ts';
import { addNote, assets } from './content/store.ts';
import { OWNED_ENV, terminal } from './terminal.ts';
import { hooksView, previewHooks, setHooks } from './terminalInstall.ts';
import { folderOpen } from './folderOpen.ts';
import { openSurface, openTab } from './appWindow.ts';
import { openLocal } from './openLocal.ts';
import { engineReady, onEngineOpened, switchEngine } from './engines.ts';
import { IN_TAURI, serveShell, shellAuthorized, watchShellParent } from './shell.ts';
import { findUserChrome } from './userChrome.ts';
import { emptyState, github } from './github/service.ts';
import { repoDiff } from './github/diff.ts';
import { isWslHost } from './machine.ts';
import { folderMenuView, setFolderMenu } from './folderMenu.ts';
import { runbar, validRun } from './runbar/index.ts';
import { links } from './link/manager.ts';
import { ASK_UPLOAD_MAX, BROWSER_CHOICES, CHECKLIST_MAX, CLAIM_CHECKERS_MAX, VISUAL_WHERE, PROTO_COMMENTS_MAX, PROTO_COMMENT_LEN, CODEX_EFFORTS, CODEX_MODEL, EFFORTS, MODEL_IDS, OPENCODE_MODEL, MODES, OPEN_MODES, PAGE_THEMES, PROTOCOL_VERSION, REPLY_STYLES, TAB_HTML_MAX, codexFast, providerOf, uploadProblem, type ClientMessage, type SeqEvent, type ServerMessage, type WatchTimelineMessage } from './protocol.ts';
import { claudeModels } from './claudeModels.ts';
import { DesktopInstall } from './desktopInstall.ts';

const HOST = '127.0.0.1';
const desktopInstall = new DesktopInstall();
const chromeReady = IN_TAURI ? findUserChrome() : undefined;
const PORT = Number(process.env.CW_PORT) || 24817;
setToolBase(PORT);
// Every CLI started from here inherits it, so the terminal hook skips the app's own sessions.
process.env[OWNED_ENV] = '1';
const ALLOWED_ORIGINS = new Set(
  (process.env.CW_ORIGINS ?? 'http://localhost:24816,http://127.0.0.1:24816,http://localhost:4173,http://127.0.0.1:4173')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean),
);
// The run bar never offers to stop whatever holds the app's own ports.
runbar.protect([PORT, ...[...ALLOWED_ORIGINS].map((o) => Number(new URL(o).port)).filter(Boolean)]);

const serverId = randomUUID();
const IMG_PRUNE_DELAY_MS = 3 * 60_000;
let lastClientDiagAt = 0;
const manager = new SessionManager();
const syncKeepAwake = () => setKeepAwake(config.keepAwake && manager.anyRunning());
manager.onRoster(syncKeepAwake);
// Production: this server also hosts the built client, on the page's own port.
const serveStatic = process.env.CW_DIST ? staticServer(process.env.CW_DIST) : null;

// Host names this server answers to, so a rebound DNS name cannot reach the files.
const HOSTS = new Set([`127.0.0.1:${PORT}`, `localhost:${PORT}`, ...[...ALLOWED_ORIGINS].map((o) => new URL(o).host)]);

const http = createServer((req, res) => {
  if (IN_TAURI) {
    if (!HOSTS.has(req.headers.host ?? '')) return void res.writeHead(403).end();
    serveTools(req, res)
      .then((handled) => handled || serveQuit(req, res))
      .then((handled) => handled || desktopInstall.serveShellUpdate(req, res))
      .then((handled) => handled || serveShell(req, res))
      .then((handled) => handled || calls.helpers.serve(req, res))
      .then((handled) => handled || terminal.serve(req, res))
      .then((handled) => handled || folderOpen.serve(req, res, manager))
      .then((handled) => handled || manager.voice.serve(req, res))
      .then((handled) => handled || codexVoice.serve(req, res, ALLOWED_ORIGINS))
      .then((handled) => handled || serveFile(req, res))
      .then((handled) => handled || serveBoard(req, res))
      .then((handled) => handled || (serveStatic?.(req, res) ?? false))
      .then((handled) => {
        if (!handled) res.writeHead(404).end();
      })
      .catch(() => {
        if (!res.headersSent) res.writeHead(500).end();
      });
    return;
  }
  if (!HOSTS.has(req.headers.host ?? '')) return void res.writeHead(403).end();
  serveTools(req, res)
    .then((handled) => handled || serveQuit(req, res))
    .then((handled) => handled || serveShell(req, res))
    .then((handled) => handled || (process.platform === 'linux' && calls.helpers.serve(req, res)))
    .then((handled) => handled || terminal.serve(req, res))
    .then((handled) => handled || folderOpen.serve(req, res, manager))
    .then((handled) => handled || manager.voice.serve(req, res))
    .then((handled) => handled || codexVoice.serve(req, res, ALLOWED_ORIGINS))
    .then((handled) => handled || serveFile(req, res))
    .then((handled) => handled || serveBoard(req, res))
    .then((handled) => handled || (serveStatic?.(req, res) ?? false))
    .then((handled) => {
      if (!handled) res.writeHead(404).end();
    })
    .catch(() => {
      if (!res.headersSent) res.writeHead(500).end();
    });
});

const wss = new WebSocketServer({ noServer: true, maxPayload: 40 << 20 });
function broadcastContent(message: ServerMessage) {
  const json = JSON.stringify(message);
  for (const client of wss.clients) sendRaw(client, json);
}
const incidentReaders = new Set<WebSocket>(); // One per subscribed socket, removed on close.
metrics.watchIncidents(items => {
  if (!incidentReaders.size) return;
  const json = JSON.stringify({ type: 'incidents', items } satisfies ServerMessage);
  for (const ws of incidentReaders) sendRaw(ws, json);
});

// This socket drives a coding agent, so only the local web UI may open it.
http.on('upgrade', (req, socket, head) => {
  const path = (req.url ?? '').split('?')[0];
  const origin = req.headers.origin;
  if ((IN_TAURI || process.platform === 'linux') && path === '/ws/voice-helper') return calls.helpers.upgrade(req, socket, head);
  if ((path !== '/ws' && path !== '/ws/browser') || !origin || !ALLOWED_ORIGINS.has(origin) || !HOSTS.has(req.headers.host ?? '')) {
    socket.end('HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n');
    return;
  }
  // The Browser panel's own socket carries binary frames, so they never mix with session events.
  if (path === '/ws/browser') return browser.upgrade(req, socket, head);
  wss.handleUpgrade(req, socket, head, (ws) => wss.emit('connection', ws, req));
});

// A live event object reaches every client watching its session; it is serialized once.
const wire = new WeakMap<object, string>();

function sendTo(ws: WebSocket, msg: ServerMessage) {
  if (ws.readyState !== ws.OPEN || backedUp(ws)) return;
  let json = wire.get(msg);
  if (json === undefined) wire.set(msg, (json = JSON.stringify(msg)));
  ws.send(json);
}

// The client that speaks, so two open windows never talk over each other; the value is when it was focused.
const voices = new Map<WebSocket, number>();
let speaker: WebSocket | null = null;
function setSpeaker(ws: WebSocket | null) {
  if (ws === speaker) return;
  if (speaker) sendTo(speaker, { type: 'speaker', on: false });
  speaker = ws;
  if (ws) sendTo(ws, { type: 'speaker', on: true });
}

const perfMessage = (): ServerMessage => ({ type: 'perf', perf: perfProfile(), chosen: perfChosen() });

function sendRaw(ws: WebSocket, json: string) {
  if (ws.readyState === ws.OPEN && !backedUp(ws)) ws.send(json);
}

const PONG = JSON.stringify({ type: 'pong' } satisfies ServerMessage);
// A client that stopped reading would buffer without bound. Skipping messages would break its patches, so it is
// dropped instead and resyncs on reconnect.
const BUFFER_MAX = 32 << 20;
function backedUp(ws: WebSocket) {
  if (ws.bufferedAmount <= BUFFER_MAX) return false;
  console.warn(`[ws] dropping a client with ${Math.round(ws.bufferedAmount / 1048576)} MB unsent`);
  ws.terminate();
  return true;
}

// Terminal sessions, serialized once per tick like the roster.
let terminalJson: string | null = null;
function terminalMessage() {
  if (terminalJson === null) {
    terminalJson = JSON.stringify({ type: 'terminal', sessions: terminal.view() } satisfies ServerMessage);
    queueMicrotask(() => (terminalJson = null));
  }
  return terminalJson;
}
// Several hook events can land in one tick; clients get one message for them.
let terminalQueued = false;
terminal.onChange(() => {
  if (terminalQueued) return;
  terminalQueued = true;
  setImmediate(() => {
    terminalQueued = false;
    const json = terminalMessage();
    for (const c of wss.clients) sendRaw(c, json);
  });
});

// One roster message per broadcast for every socket; dropped after the tick so a later read sees fresh rows.
let rosterJson: string | null = null;
let groupsJson: string | null = null;
function groupsMessage() {
  if (groupsJson === null) {
    groupsJson = JSON.stringify({ type: 'groups', groups: manager.groupState() } satisfies ServerMessage);
    queueMicrotask(() => (groupsJson = null));
  }
  return groupsJson;
}
function rosterMessage() {
  if (rosterJson === null) {
    rosterJson = JSON.stringify({ type: 'sessions', open: manager.roster() } satisfies ServerMessage);
    queueMicrotask(() => (rosterJson = null));
  }
  return rosterJson;
}

// A peeked live event, serialized once for every client peeking at its session; null when widgets skip it.
const peekWire = new WeakMap<object, string | null>();
function peekMessage(sessionId: string, e: SeqEvent) {
  let json = peekWire.get(e);
  if (json === undefined) {
    const lite = liteEvent(e);
    json = lite ? JSON.stringify({ type: 'peek-events', sessionId, events: [lite] } satisfies ServerMessage) : null;
    peekWire.set(e, json);
  }
  return json;
}

const str = (v: unknown): v is string => typeof v === 'string' && v.length > 0;
const short = (v: unknown, max: number) => str(v) && v.length <= max;
const accountName = (v: unknown) => typeof v === 'string' && !!v.trim() && v.length <= 100;
const validFolders = (v: unknown) => Array.isArray(v) && v.length <= 100 && v.every(p => typeof p === 'string' && p.length <= 4096 && isAbsolute(p) && !p.includes('\0'));
const accountLogins = new Map<string, Login>();
const accountClients = new WeakSet<WebSocket>();
function loginFor(id: string) {
  claudeAccount(id);
  if (id === 'main') return login;
  let flow = accountLogins.get(id);
  if (!flow) {
    flow = new Login(connectFor(id));
    flow.subscribe(login => {
      for (const c of wss.clients) if (accountClients.has(c)) sendTo(c, { type: 'claude-account-login', accountId: id, login });
    });
    flow.connection.subscribe(sendAccounts);
    accountLogins.set(id, flow);
  }
  return flow;
}
function sendAccounts() {
  const accounts = listClaudeAccounts().map((account) => {
    const status = connectFor(account.id).status;
    return { ...account, loggedIn: status?.loggedIn ?? null, email: status?.email ?? null, plan: status?.plan ?? null };
  });
  const msg: ServerMessage = { type: 'claude-accounts', accounts };
  for (const c of wss.clients) if (accountClients.has(c)) sendTo(c, msg);
}
const GH_LISTS = ['prs', 'issues', 'branches', 'changes'];
const viewRootError = () => tr('This folder is no longer available in this session.');
const GIT_WORK = {
  turn: () => tr('The agent is working. Try again when the turn ends.'),
  agents: () => tr('An agent is still running in this session.'),
  busy: () => tr('This session is busy. Try again in a moment.'),
};

// Why the GitHub pane must not change s's checkout now: its own work, or another open session working in the same repo top folder.
async function gitBlocked(s: Session): Promise<string | null> {
  if (s.gitWork) return GIT_WORK[s.gitWork]();
  const others = [...manager.openSessions()].filter((o) => o !== s && o.gitWork);
  if (!others.length) return null;
  const root = await repoRoot(s.cwd);
  if (!root) return null;
  const roots = await Promise.all(others.map((o) => repoRoot(o.cwd)));
  return roots.includes(root) ? tr('Another session in this folder is working.') : null;
}
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const validStyle = (v: unknown) => v === undefined || REPLY_STYLES.includes(v as never);
const shortList = (v: unknown) => Array.isArray(v) && v.length <= 50 && v.every((s) => typeof s === 'string' && s.length <= 300);
const validSeen = (v: unknown) => v === undefined || (typeof v === 'object' && v !== null && shortList((v as { opened?: unknown }).opened) && shortList((v as { unopened?: unknown }).unopened));
// Claude keeps its own list; a Codex or OpenCode model is checked against the catalog when the session uses it.
const validModel = (model: unknown, effort: unknown) => {
  if (typeof model !== 'string' || model.length > 100) return false;
  const p = providerOf(model);
  if (p === 'opencode') return OPENCODE_MODEL.test(model) && CODEX_EFFORTS.includes(effort as never);
  return p === 'claude' ? EFFORTS.includes(effort as never) : CODEX_MODEL.test(model) && CODEX_EFFORTS.includes(effort as never);
};
const validSettings = (m: Record<string, unknown>) => MODES.includes(m.mode as never) && validModel(m.model, m.effort);
const pairSettings = (open: Record<string, unknown>) => open && typeof open.folder === 'string' && open.folder.length <= 4096
  && short(open.model, 150) && short(open.effort, 32) && typeof open.worktree === 'boolean'
  && (open.account === undefined || short(open.account, 36));
const validSpeed = (v: unknown) => v === undefined || v === 'standard' || v === 'fast';

// A question's answers, or how a plan ends; a plan can never approve back into plan mode.
function validReply(r: unknown) {
  if (!r || typeof r !== 'object') return false;
  const { answers, mode, feedback, always } = r as Record<string, unknown>;
  if (always !== undefined && always !== true) return false;
  if (answers !== undefined && (!answers || typeof answers !== 'object' || Object.entries(answers).length > 4 || !Object.values(answers).every((a) => short(a, 4000)))) return false;
  if (mode !== undefined && (!MODES.includes(mode as never) || mode === 'plan')) return false;
  return feedback === undefined || short(feedback, 10_000);
}

// One ask_round answer: an option index or null, and a note that may be empty.
function validPick(p: unknown) {
  if (!p || typeof p !== 'object') return false;
  const { option, note } = p as Record<string, unknown>;
  return (option === null || (Number.isInteger(option) && (option as number) >= 0 && (option as number) < 4)) && typeof note === 'string' && note.length <= 4000;
}

// One comment pinned on an ask_prototype page.
function validComment(c: unknown) {
  if (!c || typeof c !== 'object') return false;
  const { variant, on, selector, text } = c as Record<string, unknown>;
  return (variant === undefined || short(variant, 40)) && short(on, PROTO_COMMENT_LEN.on) && short(selector, PROTO_COMMENT_LEN.selector) && short(text, PROTO_COMMENT_LEN.text);
}

const validUpload = (f: unknown) => !uploadProblem(f);

// Bounds against the text and attachments are checked when the prompt is built.
function validLink(l: unknown) {
  const k = l as Record<string, unknown> | null;
  return !!k && typeof k === 'object' && [k.start, k.end, k.at].every((n) => Number.isInteger(n) && (n as number) >= 0);
}

function parse(raw: string, helperControls: boolean): ClientMessage | null {
  try {
    const m = JSON.parse(raw);
    if (!m || typeof m !== 'object' || typeof m.type !== 'string') return null;
    if (m.viewRoot !== undefined && !short(m.viewRoot, 4096)) return null;
    if (m.type.startsWith('run-')) return validRun(m);
    switch (m.type) {
      case 'claude-accounts-list':
        return m;
      case 'claude-account-create':
        return accountName(m.name) && validFolders(m.folders) ? m : null;
      case 'claude-account-edit': {
        const p = m.patch;
        if (!short(m.accountId, 36) || !p || Array.isArray(p) || typeof p !== 'object') return null;
        return Object.entries(p).every(([k, v]) => k === 'name' ? accountName(v) : k === 'folders' ? validFolders(v)
          : k === 'stayInside' ? typeof v === 'boolean' : k === 'sharing' && v && typeof v === 'object' &&
            Object.keys(v).length === sharingKeys.length && sharingKeys.every(key => typeof p.sharing[key] === 'boolean')) ? m : null;
      }
      case 'claude-account-remove':
      case 'claude-account-login-start':
      case 'claude-account-login-cancel':
      case 'claude-account-logout':
        return short(m.accountId, 36) ? m : null;
      case 'claude-account-login-code':
        return short(m.accountId, 36) && short(m.code, 2048) ? m : null;
      case 'client-diag': {
        if (!IN_TAURI || m.scope !== 'dictation' || Buffer.byteLength(raw) > 8192 || !Array.isArray(m.events) || m.events.length > 20) return null;
        const phases = ['idle', 'waiting', 'listening', 'transcribing'];
        const states = ['idle', 'starting', 'ready', 'recording', 'transcribing', 'unavailable'];
        const values: Record<string, readonly (string | null)[]> = {
          event: ['keydown', 'keyup', 'blur', 'visibilitychange', 'phase', 'stt-in', 'stt-out', 'diagnostic'],
          phase: phases, from: phases, to: phases, state: states, engine: states,
          holding: ['key', 'pointer', null], key: ['Space', 'Escape', 'Process', 'Unidentified', 'other'],
          reason: ['escape', 'hold-over-35s'], message: ['stt-warm', 'stt-start', 'stt-stop', 'stt-cancel'],
        };
        return m.events.every((e: Record<string, unknown>) => e && typeof e === 'object' && !Array.isArray(e)
          && Number.isSafeInteger(e.at) && typeof e.event === 'string' && Object.entries(e).every(([key, value]) => {
            if (['at', 'take', 'messageTake', 'textChars'].includes(key)) return Number.isSafeInteger(value) && (value as number) >= 0;
            if (['repeat', 'sent', 'hidden', 'error', 'cancelled', 'disconnected'].includes(key)) return typeof value === 'boolean';
            if (key === 'target') return value === null || typeof value === 'string' && /^[a-zA-Z][a-zA-Z0-9-]{0,31}$/.test(value);
            return Object.hasOwn(values, key) && values[key].includes(value as string | null);
          })) ? m : null;
      }
      case 'hello':
        return typeof m.afterSeq === 'number' && (m.sessionId === null || str(m.sessionId)) && (m.nativeCall === undefined || m.nativeCall === true) ? m : null;
      case 'peek':
        return Array.isArray(m.ids) && m.ids.length <= PEEK_MAX && m.ids.every(str) ? m : null;
      case 'ping':
        return m;
      case 'pair-set':
        return str(m.sessionId) && Array.isArray(m.targets) && m.targets.length <= 100 && m.targets.every((t: unknown) => short(t, 200)) && new Set(m.targets).size === m.targets.length ? m : null;
      case 'pair-send':
        return str(m.sessionId) && short(m.id, 200) && short(m.text, 16000) && !!m.text.trim() ? m : null;
      case 'pair-retarget':
        return str(m.sessionId) && short(m.id, 200) && (m.target === undefined ? pairSettings(m.open) : short(m.target, 200) && m.open === undefined) ? m : null;
      case 'pair-open-request':
        return str(m.sessionId) && pairSettings(m.open) && typeof m.text === 'string' && m.text.length <= 16000 ? m : null;
      case 'pair-autopilot':
        return str(m.sessionId) && typeof m.on === 'boolean' ? m : null;
      case 'pair-discard':
        return str(m.sessionId) && short(m.id, 200) ? m : null;
      case 'pair-direct':
        return str(m.sessionId) && short(m.target, 200) && typeof m.direct === 'boolean' ? m : null;
      case 'pair-auto':
        return str(m.sessionId) && short(m.target, 200) && typeof m.on === 'boolean' ? m : null;
      case 'group-open':
        return str(m.sessionId) && short(m.folder, 4096) && !!m.folder.trim() && short(m.instruction, 16000) && !!m.instruction.trim() && (m.handoff === undefined || (short(m.handoff, 16000) && !!m.handoff.trim()))
          && typeof m.worktree === 'boolean' && (m.model === undefined || validModel(m.model, m.effort)) ? m : null;
      case 'group-message':
        return str(m.sessionId) && str(m.target) && short(m.text, 16000) && !!m.text.trim() ? m : null;
      case 'group-read':
        return str(m.sessionId) ? m : null;
      case 'group-keep':
      case 'group-delete':
        return str(m.groupId) ? m : null;
      case 'send': {
        const pastes = m.pastes === undefined ? [] : m.pastes;
        if (!Array.isArray(pastes) || pastes.length > 20 || !pastes.every((p: unknown) => typeof p === 'string' && p.length <= 2_000_000)) return null;
        const files = m.files === undefined ? [] : m.files;
        const thumbs = m.thumbs === undefined ? [] : m.thumbs;
        if (!Array.isArray(files) || files.length > 10 || !files.every(validUpload)) return null;
        if (!Array.isArray(thumbs) || !thumbs.every((t: unknown) => t === null || (typeof t === 'string' && t.startsWith('data:image/') && t.length <= 200_000))) return null;
        if (m.id !== undefined && !(typeof m.id === 'string' && UUID.test(m.id))) return null;
        if (m.links !== undefined && !(Array.isArray(m.links) && m.links.length <= 50 && m.links.every(validLink))) return null;
        if (!validStyle(m.style) || !validSeen(m.seen)) return null;
        return str(m.sessionId) && typeof m.text === 'string' && (m.text.trim() || pastes.length || files.length) ? m : null;
      }
      case 'permission-answer':
        return str(m.sessionId) && str(m.id) && typeof m.allow === 'boolean' && (m.reply === undefined || validReply(m.reply)) ? m : null;
      case 'ui-block-failed':
        return str(m.sessionId) && short(m.itemId, 400) && Number.isInteger(m.index) && m.index >= 0 && m.index < 1000 && short(m.blockType, 60) && short(m.why, 500) ? m : null;
      case 'retry-unsent':
        return str(m.sessionId) && typeof m.id === 'string' && UUID.test(m.id) ? m : null;
      case 'warm':
        return str(m.sessionId) && validStyle(m.style) && (m.spare === undefined || typeof m.spare === 'boolean') ? m : null;
      case 'reload':
      case 'resume-turn':
        return str(m.sessionId) && validStyle(m.style) ? m : null;
      case 'interrupt':
      case 'force-stop':
      case 'handoff':
      case 'handoff-dismiss':
        return str(m.sessionId) ? m : null;
      case 'remote-control':
        return str(m.sessionId) && typeof m.on === 'boolean' ? m : null;
      case 'link-invite':
        return str(m.sessionId) ? m : null;
      case 'link-close':
        return short(m.sessionId, 100) ? m : null;
      case 'link-join':
        return str(m.sessionId) && short(m.code, 32) ? m : null;
      case 'link-answer':
        return str(m.sessionId) && typeof m.accept === 'boolean' && short(m.requestId, 100) ? m : null;
      case 'link-note':
        return str(m.sessionId) && short(m.text, 12_000) && !!m.text.trim() ? m : null;
      case 'link-forward':
        return str(m.sessionId) && short(m.itemId, 100) ? m : null;
      case 'link-seen':
        return str(m.sessionId) ? m : null;
      case 'link-forward-all':
        return str(m.sessionId) && Array.isArray(m.itemIds) && m.itemIds.length <= 50 && m.itemIds.every((i: unknown) => short(i, 100)) ? m : null;
      case 'link-secret':
        return str(m.sessionId) && short(m.name, 100) && short(m.value, 12_000) ? m : null;
      case 'link-wake':
        return str(m.sessionId) && typeof m.on === 'boolean' ? m : null;
      case 'link-agent':
        return str(m.sessionId) && ['off', 'tell', 'auto'].includes(m.mode) ? m : null;
      case 'link-move':
        return str(m.sessionId) && short(m.from, 100) ? m : null;
      case 'link-env':
        return str(m.sessionId) && short(m.itemId, 100) && short(m.path, 4096) && (m.replace === undefined || m.replace === true) ? m : null;
      case 'link-reveal':
        return str(m.sessionId) && short(m.itemId, 100) ? m : null;
      case 'link-draft':
        return str(m.sessionId) && short(m.itemId, 100) && typeof m.send === 'boolean' ? m : null;
      case 'claims-verify':
        return str(m.sessionId) && (m.claimId === undefined || short(m.claimId, 100)) && Array.isArray(m.agents)
          && m.agents.length > 0 && m.agents.length <= CLAIM_CHECKERS_MAX && m.agents.every((a: unknown) => short(a, 180)) ? m : null;
      case 'claims-check':
        return str(m.sessionId) && short(m.replyId, 400) ? m : null;
      case 'list-past':
        return m.fresh === undefined || typeof m.fresh === 'boolean' ? m : null;
      case 'open':
        if (m.account !== undefined && m.account !== 'main') return null;
        return validSpeed(m.speed) && validSpeed(m.codexAgentSpeed) && str(m.cwd) && (m.model === '' ? MODES.includes(m.mode) && CODEX_EFFORTS.includes(m.effort) : m.model === undefined && m.effort === undefined ? m.mode === undefined || MODES.includes(m.mode) : validSettings(m)) ? m : null;
      case 'request-session':
        return str(m.sessionId) && short(m.folder, 4096) && !!m.folder.trim() && short(m.instruction, 16000) && !!m.instruction.trim() ? m : null;
      case 'resume':
        return str(m.id) && (m.widget === undefined || m.widget === true) ? m : null;
      case 'set-mode':
        return str(m.sessionId) && MODES.includes(m.mode) && (m.req === undefined || short(m.req, 100)) ? m : null;
      case 'set-mcp': {
        const s = m.servers;
        const serversOk = s === undefined || (!!s && typeof s === 'object' && !Array.isArray(s) && Object.keys(s).length <= 200 && Object.entries(s).every(([k, v]) => short(k, 200) && typeof v === 'boolean'));
        return str(m.sessionId) && Array.isArray(m.keys) && m.keys.length <= 50 && m.keys.every((k: unknown) => short(k, 100)) && serversOk && (m.keepDefault === undefined || typeof m.keepDefault === 'boolean') ? m : null;
      }
      case 'mcp-status':
        return str(m.sessionId) ? m : null;
      case 'mcp-auth':
      case 'mcp-reconnect':
        return str(m.sessionId) && short(m.server, 200) ? m : null;
      case 'set-model':
      case 'switch-provider':
        return str(m.sessionId) && validSpeed(m.speed) && validModel(m.model, m.effort) && (m.req === undefined || short(m.req, 100)) ? m : null;
      case 'set-speed':
      case 'set-codex-agent-speed':
        return str(m.sessionId) && (m.speed === 'standard' || m.speed === 'fast') && (m.req === undefined || short(m.req, 100)) ? m : null;
      case 'set-advisor':
        return str(m.sessionId) && typeof m.on === 'boolean' && (m.req === undefined || short(m.req, 100)) ? m : null;
      case 'close':
        return str(m.sessionId) && (m.unpair === undefined || typeof m.unpair === 'boolean') ? m : null;
      case 'rename':
        return str(m.id) && short(m.title, 200) && m.title.trim() ? m : null;
      case 'retitle':
        return str(m.id) ? m : null;
      case 'archive':
        return str(m.id) && typeof m.archived === 'boolean' ? m : null;
      case 'delete':
        return str(m.id) && (m.worktree === undefined || m.worktree === true) ? m : null;
      case 'continue-in-worktree':
        return str(m.sessionId) && short(m.viewRoot, 4096) && m.viewRoot ? m : null;
      case 'list-dirs':
        return short(m.path, 4096) ? m : null;
      case 'find-dirs':
        return short(m.query, 200) ? m : null;
      case 'search':
        return short(m.query, 200) && (m.cwd === undefined || short(m.cwd, 4096)) ? m : null;
      case 'search-ai':
        return short(m.query, 300) && m.query.trim().length >= 2 && (m.cwd === undefined || short(m.cwd, 4096)) ? m : null;
      case 'search-ai-stop':
        return m;
      case 'stop-task':
        return str(m.sessionId) && short(m.taskId, 200) ? m : null;
      case 'agent-message':
        return str(m.sessionId) && short(m.agentId, 200) && short(m.text, 20_000) && m.text.trim() ? m : null;
      case 'watch-log':
        return str(m.sessionId) && (m.taskId === null || short(m.taskId, 200)) ? m : null;
      case 'dismiss':
        return str(m.sessionId) && short(m.id, 400) ? m : null;
      case 'map-open':
        return str(m.sessionId) ? m : null;
      case 'set-browser':
        return str(m.sessionId) && (m.choice === null || BROWSER_CHOICES.includes(m.choice)) ? m : null;
      case 'round-answer':
        return str(m.sessionId) && short(m.id, 200) && Array.isArray(m.answers) && m.answers.length >= 1 && m.answers.length <= 5 && m.answers.every(validPick)
          && (m.extra === undefined || (typeof m.extra === 'string' && m.extra.length <= 4000)) ? m : null;
      case 'practice-start':
        return str(m.sessionId) && typeof m.topic === 'string' && PRACTICE_TOPIC_ID.test(m.topic) && short(m.title, 200) && !!m.title.trim()
          && Number.isInteger(m.questions) && m.questions >= 3 && m.questions <= 6 && typeof m.check === 'boolean' ? m : null;
      case 'practice-answer':
        return str(m.sessionId) && short(m.blockId, 200) && short(m.itemId, 100) && Number.isInteger(m.option) && m.option >= 0 && m.option < 4 ? m : null;
      case 'practice-hint':
      case 'practice-skip':
      case 'practice-report':
        return str(m.sessionId) && short(m.blockId, 200) && short(m.itemId, 100) ? m : null;
      case 'practice-reason':
        return str(m.sessionId) && short(m.blockId, 200) && short(m.itemId, 100) && short(m.text, 2000) && !!m.text.trim() ? m : null;
      case 'practice-next':
      case 'practice-end':
        return str(m.sessionId) && short(m.blockId, 200) ? m : null;
      case 'practice-save':
        return str(m.sessionId) && short(m.blockId, 200) && typeof m.save === 'boolean' ? m : null;
      case 'page-theme':
        return PAGE_THEMES.includes(m.theme) ? m : null;
      // Values are capped where the tool builds its reply, so an oversized one still reaches the model as named cuts.
      case 'proto-answer':
        return str(m.sessionId) && short(m.id, 200) && !!m.values && typeof m.values === 'object' && !Array.isArray(m.values) && typeof m.note === 'string' && m.note.length <= 4000
          && (m.variant == null || short(m.variant, 40))
          && (m.comments === undefined || (Array.isArray(m.comments) && m.comments.length <= PROTO_COMMENTS_MAX && m.comments.every(validComment))) ? m : null;
      case 'checklist-answer':
        return str(m.sessionId) && short(m.id, 200) && Array.isArray(m.ticked) && m.ticked.length <= CHECKLIST_MAX
          && m.ticked.every((i: unknown) => Number.isInteger(i) && (i as number) >= 0 && (i as number) < CHECKLIST_MAX) && typeof m.note === 'string' && m.note.length <= 4000 ? m : null;
      case 'visual-mode-answer':
        return str(m.sessionId) && short(m.id, 200) && VISUAL_WHERE.includes(m.where) && typeof m.remember === 'boolean'
          && (m.figure === undefined || typeof m.figure === 'boolean') && (m.skipped === undefined || m.skipped === true) ? m : null;
      // Files are checked by the handler, so a refused answer gets a reply instead of silence.
      case 'content-providers-load':
        return m;
      case 'content-provider-set':
        return short(m.id, 200) && short(m.provider, 80) && (m.key == null || short(m.key, 8192))
          && (m.capMicroUsd === undefined || Number.isSafeInteger(m.capMicroUsd) && m.capMicroUsd >= 0) ? m : null;
      case 'content-assets-load':
        return short(m.folder, 4096) ? m : null;
      case 'content-asset-note':
        return short(m.project, 100) && short(m.assetId, 200) && short(m.text, 4000)
          && (m.revision === undefined || Number.isSafeInteger(m.revision) && m.revision > 0) ? m : null;
      case 'content-job-answer':
        return short(m.jobId, 200) && typeof m.approve === 'boolean' ? m : null;
      case 'content-job-cancel':
        return short(m.jobId, 200) ? m : null;
      case 'review-answer':
        if (!str(m.sessionId) || !short(m.id, 400)) return null;
        if (m.answer === undefined) return m;
        return { ...m, answer: reviewAnswer.parse(m.answer) };
      case 'upload-answer':
        return str(m.sessionId) && short(m.id, 200) && (m.files === undefined || Array.isArray(m.files)) ? m : null;
      case 'unqueue':
        return str(m.sessionId) && short(m.id, 200) && (m.then === 'remove' || m.then === 'now') ? m : null;
      case 'replay-load':
      case 'image-stop':
        return str(m.sessionId) && short(m.id, 200) ? m : null;
      case 'changes-load':
        return str(m.sessionId) && short(m.id, 400) && short(m.path, 4096) ? m : null;
      case 'metrics-load':
        return short(m.sessionId, 200) ? m : null;
      case 'incidents-load':
        return m;
      case 'metrics-compare-load':
        return m.weeks === undefined || Number.isInteger(m.weeks) ? m : null;
      case 'incident-file':
        return short(m.id, 200) && short(m.req, 200) && (m.context === undefined || short(m.context, 4000)) ? m : null;
      case 'metrics-dismiss':
        return ['incident', 'turn', 'week'].includes(m.scope) && short(m.id, 400) && (m.sessionId === undefined || short(m.sessionId, 200))
          && (m.weeks === undefined || Number.isInteger(m.weeks)) ? m : null;
      case 'metrics-clear':
        return ['incidents', 'turns', 'weeks'].includes(m.scope) && (m.sessionId === undefined || short(m.sessionId, 200))
          && (m.weeks === undefined || Number.isInteger(m.weeks)) ? m : null;
      case 'gh-load':
        return str(m.sessionId) && (m.fresh === undefined || typeof m.fresh === 'boolean') ? m : null;
      case 'gh-list':
        return str(m.sessionId) && GH_LISTS.includes(m.kind) ? m : null;
      // Paths are checked against the repo in server/github/diff.ts.
      case 'gh-diff': {
        const sp = m.spec;
        const ok = !!sp && typeof sp === 'object' && short(sp.path, 4096) && (sp.oldPath === undefined || short(sp.oldPath, 4096))
          && (['work', 'staged', 'untracked'].includes(sp.side) || (sp.side === 'commit' && short(sp.sha, 64)));
        return ok && str(m.sessionId) && short(m.key, 9000) && short(m.req, 100) ? m : null;
      }
      // Branch names get git's own check in the GitHub service.
      case 'gh-action': {
        const a = m.action;
        const named = ['checkout', 'create-branch', 'open-branch', 'delete-branch'].includes(a?.kind);
        const ok = !!a && typeof a === 'object' && (
          ['fetch', 'pull', 'push'].includes(a.kind)
          || (named && short(a.branch, 250))
          || ((a.kind === 'checkout-pr' || a.kind === 'open-pr') && Number.isSafeInteger(a.number) && a.number > 0)
          || (a.kind === 'create-pr' && typeof a.draft === 'boolean'));
        if (!str(m.sessionId) || !short(m.req, 100)) return null;
        // A malformed action is still answered (refused carries the error), so the pane never waits on it.
        return ok ? m : { ...m, refused: named ? tr('That is not a valid branch name.') : tr('That action is not valid.') };
      }
      case 'changes-revert':
        return str(m.sessionId) && short(m.id, 400) && short(m.path, 4096) && short(m.req, 100)
          && (m.hunk === undefined || (Number.isInteger(m.hunk) && m.hunk >= 0 && m.hunk < 100_000)) ? m : null;
      case 'changes-undo':
        return str(m.sessionId) && short(m.undo, 100) && short(m.req, 100) ? m : null;
      case 'changes-index':
        return str(m.sessionId) && short(m.req, 100) ? m : null;
      case 'changes-context':
        return str(m.sessionId) && short(m.id, 400) && short(m.path, 4096) && Number.isInteger(m.from) && m.from >= 1 && m.from <= 10_000_000
          && Number.isInteger(m.count) && m.count >= 1 && m.count <= 1000 ? m : null;
      case 'agent-load':
      case 'tool-output-load':
        return str(m.sessionId) && short(m.id, 400) ? m : null;
      case 'context-load':
        return str(m.sessionId) && short(m.category, 100) ? m : null;
      case 'watch-load':
        return str(m.sessionId) && (m.before === undefined || (Number.isInteger(m.before) && m.before >= 0)) ? m : null;
      case 'watch-subs':
        return str(m.sessionId) && Array.isArray(m.since) && m.since.length <= 32
          && m.since.every((p: unknown[]) => Array.isArray(p) && p.length === 2 && short(p[0], 200) && Number.isInteger(p[1]) && (p[1] as number) >= 0) ? m : null;
      case 'agent-activity':
        return str(m.sessionId) && Array.isArray(m.since) && m.since.length >= 1 && m.since.length <= 8
          && m.since.every((p: unknown[]) => Array.isArray(p) && p.length === 2 && short(p[0], 400) && Number.isInteger(p[1]) && (p[1] as number) >= 0) ? m : null;
      case 'history-load':
        return str(m.sessionId) && Number.isInteger(m.before) && (m.until === undefined || Number.isInteger(m.until)) && (m.id === undefined || short(m.id, 400)) ? m : null;
      case 'history-find':
        return str(m.sessionId) && short(m.query, 200) && m.query.trim() ? m : null;
      case 'tree-list':
      case 'tree-read':
        return str(m.sessionId) && typeof m.path === 'string' && m.path.length <= 4096 ? m : null;
      case 'tree-find':
        return str(m.sessionId) && short(m.query, 200) ? m : null;
      case 'mention-find':
        return str(m.sessionId) && typeof m.query === 'string' && m.query.length <= 200 && short(m.req, 64) ? m : null;
      case 'mention-list':
        return str(m.sessionId) && typeof m.path === 'string' && m.path.length <= 4096 && !m.path.includes('\0') && short(m.req, 64) ? m : null;
      case 'voice-set':
        return typeof m.on === 'boolean' ? m : null;
      case 'voice-capabilities':
        return typeof m.native === 'boolean' ? m : null;
      case 'voice-audio-offer':
        return short(m.id, 36) && short(m.sdp, 100_000) ? m : null;
      case 'voice-audio-ready':
        return short(m.id, 36) ? m : null;
      case 'voice-audio-failed':
        return short(m.id, 36) && short(m.error, 300) ? m : null;
      case 'voice-cancel':
        return str(m.sessionId) && short(m.id, 200) && (m.kind === 'recap' || m.kind === 'replay') ? m : null;
      case 'voice-recap':
        return str(m.sessionId) && short(m.reply, 200) && typeof m.prompt === 'string' && m.prompt.length <= 20_000 && short(m.text, 200_000) ? m : null;
      case 'voice-preview':
        return short(m.id, 64) && (m.voice === null || typeof m.voice === 'string' && /^[a-z0-9_-]{1,32}$/.test(m.voice)) ? m : null;
      case 'voice-preview-cancel':
        return short(m.id, 64) ? m : null;
      case 'replay-voice':
        return str(m.sessionId) && short(m.id, 200) ? m : null;
      case 'voice-line':
        return short(m.text, 200) && typeof m.glitch === 'boolean' ? m : null;
      case 'quit-check':
      case 'quit':
      case 'connect-check':
      case 'login-start':
      case 'login-cancel':
      case 'logout':
      case 'settings-load':
      case 'call-voices-load':
      case 'stt-warm':
      case 'codex-check':
      case 'codex-login-cancel':
      case 'codex-logout':
      case 'codex-models':
      case 'opencode-check':
      case 'opencode-models':
        return m;
      case 'codex-agent-fast':
        return m.sessionId === null || str(m.sessionId) ? m : null;
      case 'claude-models':
        return m.accountId === undefined || short(m.accountId, 36) ? m : null;
      case 'codex-login-start':
        return m.flow === 'browser' || m.flow === 'device' ? m : null;
      case 'captions-draft':
        return short(m.path, 4096) ? m : null;
      case 'stt-start':
      case 'stt-stop':
      case 'stt-cancel':
        return Number.isSafeInteger(m.take) && m.take > 0 ? m : null;
      // An offer with one audio track and a data channel is a few KB.
      case 'call-start':
        return str(m.sessionId) && short(m.callId, 100) && short(m.sdp, 64_000) && Number.isSafeInteger(m.offer) && m.offer > 0 ? m : null;
      case 'call-helper-start':
        return helperControls && str(m.sessionId) && short(m.callId, 100) ? m : null;
      case 'call-mute':
        return helperControls && short(m.callId, 100) && typeof m.muted === 'boolean' && Number.isSafeInteger(m.seq) && m.seq > 0 ? m : null;
      case 'call-meter':
        return helperControls && short(m.callId, 100) && typeof m.on === 'boolean' ? m : null;
      case 'call-stop':
      case 'call-report':
      case 'call-dismiss':
      case 'call-pause':
        return short(m.callId, 100) ? m : null;
      case 'call-warm':
        return str(m.sessionId) ? m : null;
      // [DEBUG-calltime] Fields are checked and capped in VoiceCalls.rt().
      case 'call-rt':
        return short(m.callId, 100) && Array.isArray(m.events) && m.events.length <= 100 ? m : null;
      case 'call-undo':
        return short(m.callId, 100) && short(m.id, 100) ? m : null;
      case 'login-code':
        return short(m.code, 2048) ? m : null;
      case 'engine-switch':
        return short(m.id, 100) && OPEN_MODES.includes(m.mode) && (m.path === undefined || short(m.path, 4096)) && (m.askEngine === undefined || typeof m.askEngine === 'boolean') ? m : null;
      case 'engine-ready':
        return Number.isSafeInteger(m.gen) && m.gen > 0 ? m : null;
      case 'update-check':
        return m;
      case 'update':
        return short(m.tag, 64) ? m : null;
      case 'open-surface':
        // Native opens from any client (the "Open in the Rust app" button) without changing the saved engine.
        return short(m.id, 100) && (m.mode === 'native' || IN_TAURI && ['desktop', 'chrome-app', 'chrome-tab'].includes(m.mode))
          && (m.path === undefined || short(m.path, 4096)) ? m : null;
      // The patch itself is checked when handled, so a bad value gets its reason back.
      case 'settings-set':
        return short(m.id, 64) && m.patch && typeof m.patch === 'object' ? m : null;
      case 'terminal-answer':
        return short(m.id, 100) && typeof m.allow === 'boolean' && (m.always === undefined || m.always === true) ? m : null;
      case 'terminal-hooks-load':
        return m;
      case 'terminal-hooks-preview':
        return typeof m.on === 'boolean' ? m : null;
      case 'terminal-hooks-set':
        return typeof m.on === 'boolean' && typeof m.base === 'string' && m.base.length <= 100 && short(m.req, 64) ? m : null;
      case 'folder-menu-load':
      case 'seen':
        return m;
      case 'folder-menu-set':
        return typeof m.on === 'boolean' && short(m.req, 64) ? m : null;
      case 'raise':
        return short(m.title, 400) ? m : null;
      case 'open-url':
        return short(m.url, 8192) && /^https?:\/\//i.test(m.url) && URL.canParse(m.url) ? m : null;
      case 'open-local':
        return short(m.sessionId, 100) && short(m.path, 4096) && !m.path.includes('\0') ? m : null;
      case 'open-html':
        return short(m.html, TAB_HTML_MAX) && typeof m.title === 'string' && m.title.length <= 400 ? m : null;
      case 'ui-press':
        return str(m.sessionId) && short(m.plugin, 256) && (m.key === null || short(m.key, 256)) && Array.isArray(m.path) && m.path.length <= 64
          && m.path.every((i: unknown) => Number.isInteger(i) && (i as number) >= 0) && (m.href === undefined || short(m.href, 2048)) ? m : null;
      case 'ui-prompt-answer': {
        const a = m.answer;
        if (!a || typeof a !== 'object') return null;
        const ok = (a.text === undefined || (typeof a.text === 'string' && a.text.length <= 1_000_000)) && (a.cursor === undefined || Number.isInteger(a.cursor))
          && (a.filled === undefined || typeof a.filled === 'boolean') && (a.shown === undefined || typeof a.shown === 'boolean');
        return str(m.sessionId) && short(m.id, 64) && ok ? m : null;
      }
      case 'skills-load':
        return m.sessionId === undefined || str(m.sessionId) ? m : null;
      case 'skills-suggest': {
        const d = m.deep as Record<string, unknown> | undefined;
        const deepOk = d === undefined || (!!d && typeof d === 'object' && typeof d.note === 'string' && d.note.length <= 4000 && typeof d.recent === 'boolean' && typeof d.summary === 'boolean');
        return str(m.sessionId) && typeof m.draft === 'string' && m.draft.length <= 20_000 && deepOk ? m : null;
      }
      case 'skills-forget':
        return short(m.id, 4096) ? m : null;
      case 'skills-suggest-stop':
      case 'skills-organize-stop':
        return m;
      case 'skills-organize':
        return m.sessionId === undefined || str(m.sessionId) ? m : null;
      case 'explain': {
        const turns = m.turns;
        const turnOk = (t: unknown) => !!t && typeof t === 'object' && short((t as { text?: unknown }).text, 20_000) && typeof (t as { question?: unknown }).question === 'string' && (t as { question: string }).question.length <= 4000;
        if (!Array.isArray(turns) || turns.length > 50 || !turns.every(turnOk)) return null;
        return str(m.sessionId) && short(m.thread, 64) && (m.deep === undefined || typeof m.deep === 'boolean') && typeof m.excerpt === 'string' && m.excerpt.length <= 100_000 && typeof m.question === 'string' && m.question.length <= 4000 && (m.excerpt.trim() || m.question.trim()) ? m : null;
      }
    }
  } catch {}
  return null;
}

const errText = (err: unknown) => (err instanceof Error ? err.message : String(err));
const LOG_POLL_MS = 1000;

wss.on('connection', (ws, req) => {
  if (new URL(req.url ?? '/', 'http://localhost').searchParams.has('desktop-install')) {
    const off = desktopInstall.subscribe((m) => { if (ws.readyState === ws.OPEN) ws.send(JSON.stringify(m)); });
    ws.on('close', off);
    ws.on('message', (data) => {
      if (data.toString().length > 128) return;
      let type: ClientMessage['type'];
      try { type = JSON.parse(data.toString()).type; } catch { return; }
      if (IN_TAURI) {
        if (type === 'desktop-install-status' || type === 'desktop-shell-status') void desktopInstall.shellInfo();
        if (type === 'desktop-shell-rebuild') desktopInstall.shellAction('rebuild');
        if (type === 'desktop-shell-check-update') desktopInstall.shellAction('check-update');
        if (type === 'desktop-shell-install-update') desktopInstall.shellAction('install-update');
        return;
      }
      if (type === 'desktop-shell-status') ws.send(JSON.stringify({ type: 'desktop-shell-unavailable' } satisfies ServerMessage));
      if (type === 'desktop-install-status') void desktopInstall.status();
      if (type === 'desktop-install-start') void desktopInstall.install();
      if (type === 'desktop-install-dismiss') void desktopInstall.dismiss();
    });
    return;
  }
  // A page that reconnects mid-quit shows the stopped screen too.
  if (quitting) sendTo(ws, { type: 'quitting' });
  for (const job of currentJobs()) sendTo(ws, { type: 'content-job', job: { ...job } });
  let unsubscribe: (() => void) | null = null;
  const seat = folderOpen.join((m) => sendTo(ws, m));
  voices.set(ws, 0);
  if (!speaker) setSpeaker(ws);
  // Bumped per hello, so one that waited for a restored tab to load never subscribes over a newer one.
  let helloNo = 0;
  // Browser WebSockets cannot set this header.
  const nativeClient = process.platform === 'linux' && req.headers['x-tarcsweb-client'] === 'gpui';
  let nativeCall = false;
  // Session widgets: the peeked sessions' unsubscribes, by session id.
  const peeks = new Map<string, () => void>();
  const stopPeeks = () => {
    for (const off of peeks.values()) off();
    peeks.clear();
  };
  let logTimer: ReturnType<typeof setTimeout> | null = null;
  let logWatch: LogWatch | null = null;
  // Bumped on every (re)start, so a read still in flight never schedules a second loop.
  let logGen = 0;
  const stopLog = () => {
    if (logTimer) clearTimeout(logTimer);
    logTimer = null;
    logWatch = null;
    logGen++;
  };
  // Polls one task's output while this client shows it; after the task ends it reads once more and stops.
  const pollLog = (w: LogWatch) => {
    if (logTimer) clearTimeout(logTimer);
    const gen = ++logGen;
    const tick = async () => {
      const probe = manager.get(w.sessionId)?.logProbe(w.taskId);
      if (!probe) return;
      const { msg, sig } = await w.tick(probe);
      if (gen !== logGen || ws.readyState !== ws.OPEN) return;
      sendTo(ws, msg);
      if (sig) w.sent(sig);
      logTimer = msg.ended ? null : setTimeout(tick, LOG_POLL_MS);
    };
    logTimer = setTimeout(tick, 0);
  };
  // A source pick keeps the watch (and what it already sent); opening a log starts a fresh one.
  const watchLog = (sessionId: string, taskId: string, source?: string) => {
    const same = logWatch?.sessionId === sessionId && logWatch.taskId === taskId;
    if (!same || source === undefined) logWatch = new LogWatch(sessionId, taskId);
    if (source !== undefined) logWatch!.choose(source);
    pollLog(logWatch!);
  };
  const sendRoster = () => { sendRaw(ws, rosterMessage()); sendRaw(ws, groupsMessage()); };
  // Cached Codex rows go out at once; a refresh (on intent, or with the app-server already up) sends the list again.
  const sendPast = async (intent = false) => {
    try {
      sendTo(ws, { type: 'past', ...(await manager.ownerHistory()), home: homedir() });
      const [codexRows, opencodeRows] = await Promise.all([manager.refreshCodex(intent), manager.refreshOpencode()]);
      if (codexRows || opencodeRows) sendTo(ws, { type: 'past', ...(await manager.ownerHistory()), home: homedir() });
    } catch (err) {
      sendTo(ws, { type: 'notice', message: tr('Could not list sessions: {error}', { error: errText(err) }) });
    }
  };
  // Session edits are optimistic in the client; the fresh list afterwards settles any mismatch.
  const mutate = async (failure: (error: string) => string, fn: () => Promise<void>) => {
    try {
      await fn();
    } catch (err) {
      sendTo(ws, { type: 'notice', message: failure(errText(err)) });
    }
    await sendPast();
  };
  const offRoster = manager.onRoster(sendRoster);
  const runs = runbar.join((m) => sendTo(ws, m));
  sendRoster();
  sendRaw(ws, terminalMessage());
  const aiSearch = new AiSearch();
  const skillSuggest = new SkillSuggest();
  const skillOrganize = new SkillOrganize();
  const offLimits = manager.onLimits((limits, accountId) => sendTo(ws, { type: 'limits', limits, ...(accountId ? { accountId } : {}) }));
  const voiceState = () => {
    sendTo(ws, { type: 'voice-on', on: manager.voice.on, available: manager.voice.availableFor(ws), kokoro: manager.voice.available });
    sendTo(ws, { type: 'voice-preview-status', usable: codexVoice.usable(ws) });
  };
  const offVoice = manager.voice.subscribe((m) => m.type === 'voice-on' ? voiceState() : sendTo(ws, m));
  voiceState();
  const sendSettings = () => sendTo(ws, { type: 'settings', settings: settingsView() });
  if (chromeReady) void chromeReady.then(sendSettings);
  else sendSettings();
  sendTo(ws, perfMessage());
  if (!perfChosen() && !perfForced()) void machineFacts().then((facts) => sendTo(ws, { type: 'machine', facts }));
  const offStt = stt.subscribe((m, to) => (!to || to === ws) && sendTo(ws, m));
  const offCalls = calls.subscribe((m, to) => to === ws && sendTo(ws, m));
  const offConnect = connect.subscribe((status) => sendTo(ws, { type: 'connect-status', status }));
  if (connect.status) sendTo(ws, { type: 'connect-status', status: connect.status });
  if (login.state.state !== 'idle') sendTo(ws, { type: 'login', login: login.state });
  sendTo(ws, { type: 'update', update: updater.status });
  if (codexAccount.status) sendTo(ws, { type: 'codex-status', status: codexAccount.status });
  if (codexAccount.login.state !== 'idle') sendTo(ws, { type: 'codex-login', login: codexAccount.login });
  if (opencodeAccount.status) sendTo(ws, { type: 'opencode-status', status: opencodeAccount.status });

  const onMessage = async (data: RawData) => {
    const msg = parse(data.toString(), IN_TAURI || nativeCall);
    if (!msg) return;
    if (msg.type.startsWith('claude-account')) accountClients.add(ws);
    if (msg.type !== 'ping') seat?.touch();
    if (msg.type.startsWith('run-')) return runs.handle(msg as Parameters<typeof runs.handle>[0]);
    switch (msg.type) {
      case 'claude-accounts-list':
      case 'claude-account-create':
      case 'claude-account-edit':
      case 'claude-account-remove': {
        if (msg.type === 'claude-account-create') createClaudeAccount(msg.name.trim(), await accountFolders(msg.folders));
        if (msg.type === 'claude-account-edit') {
          const patch = { ...msg.patch };
          if (patch.folders) patch.folders = await accountFolders(patch.folders);
          if (patch.name) patch.name = patch.name.trim();
          editClaudeAccount(msg.accountId, patch);
        }
        if (msg.type === 'claude-account-remove') {
          if (manager.roster().some(row => row.accountId === msg.accountId)) throw new Error(tr('Close this account’s sessions before removing it.'));
          const flow = accountLogins.get(msg.accountId);
          if (flow && flow.state.state !== 'idle') throw new Error(tr('Finish signing in or out before removing this account.'));
          removeClaudeAccount(msg.accountId);
          accountLogins.delete(msg.accountId);
        }
        sendAccounts();
        for (const account of listClaudeAccounts()) {
          const flow = loginFor(account.id);
          if (flow.state.state !== 'idle') sendTo(ws, { type: 'claude-account-login', accountId: account.id, login: flow.state });
          // Each check answers through the connection's own push.
          if (!flow.connection.status) void flow.connection.check();
        }
        return;
      }
      case 'claude-account-login-start':
        await loginFor(msg.accountId).start();
        return;
      case 'claude-account-login-cancel':
        loginFor(msg.accountId).cancel();
        return;
      case 'claude-account-login-code':
        loginFor(msg.accountId).code(msg.code);
        return;
      case 'claude-account-logout':
        await loginFor(msg.accountId).logout();
        return;
      // The dialog closes on submit and the new row appears in the sidebar; no "opened", so the user stays where they are.
      case 'group-open':
        try {
          await manager.wake(msg.sessionId);
          // The dialog opens a paired session now; sub-sessions remain only for existing groups.
          await manager.openSeeded(msg.sessionId, { ...msg, pair: true, account: undefined }, undefined, 'user');
        } catch (err) {
          sendTo(ws, { type: 'notice', message: tr('Can\'t open the paired session: {error}', { error: errText(err) }) });
        }
        return;
      case 'pair-set': {
        let error: string | null = null;
        try { await manager.pairs.set(msg.sessionId, msg.targets); } catch (err) { error = errText(err); }
        sendTo(ws, { type: 'pair-set', sessionId: msg.sessionId, error });
        return;
      }
      case 'pair-direct':
        try { manager.pairs.setDirect(msg.sessionId, msg.target, msg.direct); } catch (err) { sendTo(ws, { type: 'notice', message: errText(err) }); }
        return;
      case 'pair-auto':
        try { manager.pairs.setAuto(msg.sessionId, msg.target, msg.on); } catch (err) { sendTo(ws, { type: 'notice', message: errText(err) }); }
        return;
      case 'pair-send':
        await manager.pairs.send(msg.sessionId, msg.id, msg.text);
        return;
      case 'pair-retarget':
      case 'pair-open-request':
      case 'pair-autopilot':
        try {
          if (msg.type === 'pair-retarget') await manager.pairs.retarget(msg.sessionId, msg.id, msg.target, msg.open);
          else if (msg.type === 'pair-open-request') await manager.pairs.requestOpen(msg.sessionId, msg.open, msg.text);
          else await manager.pairs.setAutopilot(msg.sessionId, msg.on);
        } catch (err) { sendTo(ws, { type: 'notice', message: errText(err) }); }
        return;
      case 'pair-discard':
        manager.pairs.discard(msg.sessionId, msg.id);
        return;
      case 'group-message':
        await manager.groupMessage(msg.sessionId, msg.target, msg.text, 'user');
        return;
      case 'group-read':
        sendTo(ws, { type: 'group-summary', sessionId: msg.sessionId, text: manager.readGroup(msg.sessionId) });
        return;
      case 'group-keep':
        manager.keepGroup(msg.groupId);
        return;
      case 'group-delete':
        manager.deleteGroup(msg.groupId);
        return;
      case 'ping':
        return sendRaw(ws, PONG);
      case 'seen':
        voices.set(ws, Date.now());
        setSpeaker(ws);
        return;
      case 'hello': {
        nativeCall = nativeClient && msg.nativeCall === true;
        unsubscribe?.();
        unsubscribe = null;
        stopLog();
        const gen = ++helloNo;
        // A tab restored after a server restart loads its history on its first view.
        const s = msg.sessionId
          ? (manager.get(msg.sessionId) ?? (await manager.wake(msg.sessionId).catch((err) => void sendTo(ws, { type: 'notice', message: errText(err) }))))
          : undefined;
        if (gen !== helloNo) return;
        const reset = msg.serverId !== serverId;
        sendTo(ws, { type: 'hello', serverId, reset, sessionId: msg.sessionId, found: !!s, defaults: tabDefaults(config.defaults), browserKey: browser.key, protocol: PROTOCOL_VERSION, ...(nativeCall ? { nativeCall: true } : {}) });
        for (const [sessionId, link] of links.all()) sendTo(ws, { type: 'link', sessionId, link });
        if (!s) return;
        const group = manager.groups.of(s.id);
        if (group?.main.id === s.id && group.revision > group.read) {
          const text = manager.readGroup(s.id, true);
          s.noteOnce(`Shared group summary updates:\n${text}`);
          sendTo(ws, { type: 'group-summary', sessionId: s.id, text });
        }
        // Viewing does not start the CLI; typing does (warm), or the first send.
        const { events, replace, older } = s.backlog(reset ? 0 : msg.afterSeq);
        // Sent even when empty: a client switching to a cached session waits for it before showing the session.
        sendTo(ws, { type: 'events', sessionId: s.id, events, status: s.status, ...(replace ? { replace: true as const, older } : {}) });
        const offEvents = s.subscribe((e) => sendTo(ws, e));
        const id = s.id;
        const offPanel = s.subscribePanel((json) => sendRaw(ws, json));
        // Subscribing sends the whole map first; patches follow.
        const offMap = s.subscribeMap((json) => sendRaw(ws, json));
        const offUi = s.subscribeUiPrompt((m) => sendTo(ws, m));
        sendTo(ws, { type: 'commands', sessionId: id, commands: s.commands() });
        const offCommands = s.subscribeCommands((commands) => sendTo(ws, { type: 'commands', sessionId: id, commands }));
        // The MCP menu loads on mcp-status; changes after that follow here.
        const offMcp = s.subscribeMcp((json) => sendRaw(ws, json));
        // Sends the session's practice view (or null) now, then each change.
        const offPractice = s.subscribePractice((json) => sendRaw(ws, json));
        unsubscribe = () => {
          offEvents();
          offPanel();
          offMap();
          offUi();
          offCommands();
          offMcp();
          offPractice();
        };
        return;
      }
      case 'peek': {
        const want = new Set(msg.ids);
        for (const [id, off] of peeks) if (!want.has(id)) off(), peeks.delete(id);
        for (const id of want) {
          const s = peeks.has(id) ? undefined : manager.get(id);
          if (!s) continue;
          sendTo(ws, { type: 'peek-events', sessionId: id, events: peekTail(s.eventsAfter(0)), replace: true });
          peeks.set(id, s.subscribe((e) => {
            const json = peekMessage(id, e);
            if (json) sendRaw(ws, json);
          }));
        }
        return;
      }
      case 'send': {
        // A restored tab wakes on a send (a widget can send without viewing it); a closed one fails the client's row.
        const s = manager.get(msg.sessionId) ?? (await manager.wake(msg.sessionId).catch(() => undefined));
        if (!s) {
          sendTo(ws, { type: 'notice', message: 'This session was closed elsewhere', ...(msg.id ? { unsent: msg.id } : {}) });
          return;
        }
        s.setStyle(msg.style);
        s.send(msg.text, msg.pastes, msg.files, msg.thumbs, false, msg.id, msg.seen, msg.links);
        return;
      }
      case 'warm': {
        const s = manager.get(msg.sessionId);
        if (msg.spare) return s?.warmSpare(msg.style);
        s?.setStyle(msg.style);
        s?.warm();
        return;
      }
      case 'permission-answer':
        manager.get(msg.sessionId)?.answerPermission(msg.id, msg.allow, msg.reply);
        return;
      case 'ui-block-failed':
        manager.get(msg.sessionId)?.uiBlockFailed(msg.itemId, msg.index, msg.blockType, msg.why);
        return;
      case 'interrupt':
        void manager.get(msg.sessionId)?.interrupt();
        return;
      case 'retry-unsent': {
        const s = manager.get(msg.sessionId);
        const error = s ? s.retryBootMessage(msg.id) : tr('This session is no longer open.');
        if (error) sendTo(ws, { type: 'notice', message: error });
        return;
      }
      case 'resume-turn': {
        const s = manager.get(msg.sessionId);
        if (!s) return;
        s.setStyle(msg.style);
        const error = await s.resumeTurn();
        if (error) sendTo(ws, { type: 'notice', message: error });
        return;
      }
      case 'force-stop':
        manager.get(msg.sessionId)?.forceStop();
        return;
      case 'claims-verify':
        manager.get(msg.sessionId)?.verifyClaims(msg.agents, msg.claimId);
        return;
      case 'claims-check': {
        const notice = (message: string) => sendTo(ws, { type: 'notice', tone: 'info', message });
        const session = manager.get(msg.sessionId);
        if (session) session.checkReply(msg.replyId, notice);
        else notice(tr('This reply is not available to check.'));
        return;
      }
      case 'reload': {
        const s = manager.get(msg.sessionId);
        if (!s) return;
        s.setStyle(msg.style);
        const busy = await s.reload();
        sendTo(ws, { type: 'notice', tone: 'info', message: busy ?? 'Session reloaded' });
        return;
      }
      case 'handoff': {
        const why = manager.get(msg.sessionId)?.handoffNow();
        if (why) sendTo(ws, { type: 'notice', tone: 'info', message: tr('Can\'t hand off: {why}', { why }) });
        return;
      }
      case 'handoff-dismiss':
        manager.get(msg.sessionId)?.dismissHandoff();
        return;
      case 'remote-control': {
        const why = await manager.get(msg.sessionId)?.setRemoteControl(msg.on);
        if (why) sendTo(ws, { type: 'notice', message: tr('Remote Control is off: {why}', { why }) });
        return;
      }
      case 'link-invite':
      case 'link-join': {
        const s = manager.get(msg.sessionId);
        if (!s) return sendTo(ws, { type: 'notice', message: tr('That session is not open.') });
        const why = msg.type === 'link-join' ? await links.join(s.linkHost, msg.code, msg.relay) : await links.invite(s.linkHost);
        if (why) sendTo(ws, { type: 'notice', message: why });
        return;
      }
      case 'link-answer':
        links.answer(msg.sessionId, msg.accept, msg.requestId!);
        return;
      case 'link-note':
        links.note(msg.sessionId, msg.text);
        return;
      case 'link-forward':
        links.forward(msg.sessionId, [msg.itemId]);
        return;
      case 'link-seen':
        links.seen(msg.sessionId);
        return;
      case 'link-forward-all':
        links.forward(msg.sessionId, msg.itemIds!);
        return;
      case 'link-secret': {
        const why = links.secret(msg.sessionId, msg.name, msg.value);
        sendTo(ws, { type: 'link-secret-result', sessionId: msg.sessionId, ok: !why, ...(why ? { error: tr('Not sent: {why}', { why }) } : {}) });
        return;
      }
      case 'link-wake':
        links.setAgent(msg.sessionId, msg.on ? 'tell' : 'off');
        return;
      case 'link-agent':
        links.setAgent(msg.sessionId, msg.mode);
        return;
      case 'link-draft':
        links.settleDraft(msg.sessionId, msg.itemId, msg.send);
        return;
      // The value goes to this socket only, never to the broadcast.
      case 'link-reveal':
        sendTo(ws, { type: 'link-reveal', sessionId: msg.sessionId, itemId: msg.itemId, value: links.reveal(msg.sessionId, msg.itemId) });
        return;
      case 'link-move': {
        const s = manager.get(msg.sessionId);
        const why = s ? links.move(s.linkHost, msg.from) : tr('That session is not open.');
        if (why) sendTo(ws, { type: 'notice', message: why });
        return;
      }
      case 'link-env': {
        const r = await links.env(msg.sessionId, msg.itemId, msg.path, msg.replace === true);
        sendTo(ws, { type: 'link-env-result', sessionId: msg.sessionId, itemId: msg.itemId, path: msg.path, ...r });
        return;
      }
      case 'link-close':
        links.close(msg.sessionId);
        return;
      case 'set-mode':
      case 'set-speed':
      case 'set-codex-agent-speed':
      case 'set-advisor':
      case 'set-model': {
        const s = manager.get(msg.sessionId);
        if (!s) return;
        const error = await (msg.type === 'set-mode' ? s.setMode(msg.mode)
          : msg.type === 'set-speed' ? s.setSpeed(msg.speed)
          : msg.type === 'set-codex-agent-speed' ? s.setCodexAgentSpeed(msg.speed)
          : msg.type === 'set-advisor' ? s.setAdvisor(msg.on)
          : manager.setModel(s, msg.model, msg.effort, msg.speed));
        if (msg.req) sendTo(ws, { type: 'settings-result', sessionId: s.id, req: msg.req, settings: s.settings(), error });
        return;
      }
      case 'set-mcp':
        void manager.get(msg.sessionId)?.setMcp(msg.keys, msg.servers, msg.keepDefault);
        return;
      case 'set-browser': {
        // A restored tab shows its choice before it wakes, so a pick from the panel wakes it.
        const s = manager.get(msg.sessionId) ?? (await manager.wake(msg.sessionId).catch(() => undefined));
        s?.setBrowser(msg.choice);
        return;
      }
      case 'mcp-status': {
        const s = manager.get(msg.sessionId);
        if (!s) return;
        sendRaw(ws, await s.mcpMenu());
        void s.refreshMcp();
        return;
      }
      case 'mcp-auth':
      case 'mcp-reconnect': {
        const s = manager.get(msg.sessionId);
        // Always answer, or the row would wait forever.
        if (!s) return sendTo(ws, { type: 'mcp-auth', sessionId: msg.sessionId, server: msg.server, ...(msg.type === 'mcp-reconnect' ? { checked: true as const } : {}), error: tr('That session is not open.') });
        const reply = msg.type === 'mcp-auth' ? await s.mcpAuth(msg.server) : await s.mcpReconnect(msg.server);
        sendTo(ws, { type: 'mcp-auth', sessionId: s.id, server: msg.server, ...reply });
        return;
      }
      // The source writes a focused handoff through the same tool used by a chat request.
      case 'request-session': {
        const s = await manager.wake(msg.sessionId);
        if (!s) return sendTo(ws, { type: 'notice', message: tr('That session is not open.') });
        s.send(`I want to take work to a new session in ${JSON.stringify(msg.folder)}.\nFocus and instruction: ${msg.instruction}\n\nWrite a focused handoff of the relevant context, without copying raw messages, and call the app open_session tool with this folder and instruction. The new session should start working right away. Keep this source session open.`);
        return;
      }
      // Older clients still send this; the tab changes provider in place.
      case 'switch-provider':
        try {
          const s = await manager.switchProvider(msg.sessionId, msg.model, msg.effort);
          sendTo(ws, { type: 'opened', sessionId: s.id });
        } catch (err) {
          sendTo(ws, { type: 'notice', message: tr('Can\'t switch: {error}', { error: errText(err) }) });
        }
        return;
      // The asking client moves to the new tab; the source tab is untouched.
      case 'continue-in-worktree':
        try {
          const s = await manager.continueInWorktree(msg.sessionId, msg.viewRoot);
          sendTo(ws, { type: 'opened', sessionId: s.id });
        } catch (err) {
          sendTo(ws, { type: 'notice', message: tr('Can\'t continue in worktree: {error}', { error: errText(err) }) });
        }
        return;
      case 'list-past':
        return sendPast(!!msg.fresh);
      case 'stop-task':
        void manager.get(msg.sessionId)?.stopTask(msg.taskId);
        return;
      case 'agent-message':
        void manager.get(msg.sessionId)?.messageAgent(msg.agentId, msg.text);
        return;
      case 'watch-log':
        if (msg.taskId) watchLog(msg.sessionId, msg.taskId, typeof msg.source === 'string' ? msg.source : undefined);
        else stopLog();
        return;
      case 'dismiss':
        manager.get(msg.sessionId)?.dismiss(msg.id);
        return;
      case 'map-open':
        manager.get(msg.sessionId)?.mapOpened();
        return;
      case 'round-answer':
        manager.get(msg.sessionId)?.answerChoice(msg.id, { picks: msg.answers.map((a) => ({ option: a.option, note: a.note.trim() })), extra: (msg.extra ?? '').trim() });
        return;
      case 'practice-start':
      case 'practice-answer':
      case 'practice-hint':
      case 'practice-skip':
      case 'practice-report':
      case 'practice-reason':
      case 'practice-next':
      case 'practice-end':
      case 'practice-save':
        manager.get(msg.sessionId)?.practiceMessage(msg);
        return;
      case 'page-theme':
        setPageTheme(msg.theme);
        return;
      case 'proto-answer':
        manager.get(msg.sessionId)?.answerChoice(msg.id, { values: msg.values, note: msg.note.trim(), variant: msg.variant ?? null, comments: msg.comments ?? [] });
        return;
      case 'checklist-answer':
        manager.get(msg.sessionId)?.answerChoice(msg.id, { ticked: [...new Set(msg.ticked)].sort((a, b) => a - b), note: msg.note.trim() });
        return;
      case 'visual-mode-answer':
        manager.get(msg.sessionId)?.answerChoice(msg.id, msg.skipped ? { where: msg.where, remember: false, skipped: true } : { where: msg.where, remember: msg.remember, ...(msg.figure !== undefined ? { figure: msg.figure } : {}) });
        return;
      case 'content-providers-load':
        return sendTo(ws, { type: 'content-providers', providers: await providerViews(true) });
      case 'content-provider-set': {
        const error = await configure(msg.provider, msg.key, msg.capMicroUsd);
        return sendTo(ws, { type: 'content-providers', providers: await providerViews(true), reply: { id: msg.id, error } });
      }
      case 'content-assets-load': {
        const project = projectOf(msg.folder);
        return sendTo(ws, { type: 'content-assets', folder: msg.folder, project, assets: await assets(project) });
      }
      case 'content-asset-note': {
        const [asset] = await addNote(msg.project, msg.assetId, msg.text, msg.revision);
        return broadcastContent({ type: 'content-asset', asset });
      }
      case 'content-job-answer':
        return answerJob(msg.jobId, msg.approve);
      case 'content-job-cancel':
        return cancelJob(msg.jobId);
      case 'review-answer':
        if (answerReview(msg.sessionId, msg.id, msg.answer) === false) sendTo(ws, { type: 'notice', message: tr('Could not submit this review.') });
        return;
      case 'upload-answer': {
        const files = msg.files ?? [];
        // The ask stays open, so the user can fix the pick or cancel.
        const why = files.length > ASK_UPLOAD_MAX ? `${ASK_UPLOAD_MAX} files max` : files.map(uploadProblem).find(Boolean);
        if (why) return sendTo(ws, { type: 'notice', message: `Files not sent: ${why}` });
        manager.get(msg.sessionId)?.answerChoice(msg.id, { files });
        return;
      }
      case 'unqueue':
        void manager.get(msg.sessionId)?.unqueue(msg.id, msg.then);
        return;
      case 'image-stop':
        manager.get(msg.sessionId)?.stopImage(msg.id);
        return;
      case 'replay-load': {
        // A card relayed into a group main or controller can outlive its session being open; it then says so instead of loading forever.
        const info = (await manager.get(msg.sessionId)?.replay(msg.id)) ?? { title: tr('Replay'), pages: [], error: tr('This replay is not available while its session is not open') };
        sendTo(ws, { type: 'replay', sessionId: msg.sessionId, id: msg.id, ...info });
        return;
      }
      case 'changes-load': {
        const s = manager.get(msg.sessionId);
        if (s) sendTo(ws, { type: 'changes-detail', sessionId: msg.sessionId, id: msg.id, path: msg.path, diff: await s.changeDetail(msg.id, msg.path) });
        return;
      }
      case 'metrics-load':
        return sendTo(ws, { type: 'metrics-turns', sessionId: msg.sessionId, turns: await metrics.turns(msg.sessionId) });
      case 'incidents-load':
        incidentReaders.add(ws);
        return sendTo(ws, { type: 'incidents', items: await metrics.incidents() });
      case 'metrics-compare-load':
        return sendTo(ws, { type: 'metrics-compare', ...await metrics.comparison(Math.min(26, Math.max(1, msg.weeks ?? 8))) });
      case 'incident-file':
        return sendTo(ws, await fileIssue(msg));
      // Incidents go back to every reader through the watcher; turns and weeks answer this client with the fresh view.
      case 'metrics-dismiss':
      case 'metrics-clear': {
        const scope = msg.scope === 'incident' || msg.scope === 'incidents' ? 'incidents' : msg.scope === 'turn' || msg.scope === 'turns' ? 'turns' : 'weeks';
        if (msg.type === 'metrics-dismiss') await metrics.dismiss(msg.scope, msg.id, msg.sessionId);
        else await metrics.clear(msg.scope, msg.sessionId);
        if (scope === 'turns' && msg.sessionId) sendTo(ws, { type: 'metrics-turns', sessionId: msg.sessionId, turns: await metrics.turns(msg.sessionId) });
        if (scope === 'weeks') sendTo(ws, { type: 'metrics-compare', ...await metrics.comparison(Math.min(26, Math.max(1, msg.weeks ?? 8))) });
        return;
      }
      case 'gh-load': {
        const s = manager.get(msg.sessionId);
        const cwd = await s?.workRoots.authorize(msg.viewRoot);
        const state = s && cwd
          ? await github.state(cwd, cwd !== s.cwd || !!(await gitBlocked(s)), msg.fresh === true)
          : { ...emptyState('missing', Date.now(), viewRootError()), busy: true };
        sendTo(ws, { type: 'gh-state', sessionId: msg.sessionId, viewRoot: msg.viewRoot, state });
        return;
      }
      case 'gh-list': {
        const s = manager.get(msg.sessionId);
        const cwd = await s?.workRoots.authorize(msg.viewRoot);
        const list = cwd ? await github.list(cwd, msg.kind) : { kind: msg.kind, error: viewRootError() };
        sendTo(ws, { type: 'gh-list', sessionId: msg.sessionId, viewRoot: msg.viewRoot, ...list });
        return;
      }
      case 'gh-diff': {
        const s = manager.get(msg.sessionId);
        const cwd = await s?.workRoots.authorize(msg.viewRoot);
        const r = cwd ? await repoDiff(cwd, msg.spec).catch((err) => (console.error('gh diff failed:', err), { diff: null, error: tr('Could not read this diff.') })) : { diff: null, error: viewRootError() };
        sendTo(ws, { type: 'gh-diff', sessionId: msg.sessionId, viewRoot: msg.viewRoot, key: msg.key, req: msg.req, ...r });
        return;
      }
      case 'gh-action': {
        const refused = (msg as { refused?: string }).refused;
        const reply = { type: 'gh-done', sessionId: msg.sessionId, viewRoot: msg.viewRoot, req: msg.req } as const;
        if (refused) return sendTo(ws, { ...reply, error: refused });
        const s = manager.get(msg.sessionId);
        if (!s) return sendTo(ws, { ...reply, error: tr('This session is closed.') });
        const cwd = await s.workRoots.authorize(msg.viewRoot);
        if (!cwd) return sendTo(ws, { ...reply, error: viewRootError() });
        if (cwd !== s.cwd) return sendTo(ws, { ...reply, error: tr('This folder is open for viewing only.') });
        const r = await github.action(s.cwd, () => gitBlocked(s), msg.action, async (branch) => (await manager.openBranch(s.id, branch)).id);
        if (!r.error && ['checkout', 'checkout-pr', 'create-branch'].includes(msg.action.kind)) s.refreshBranch();
        sendTo(ws, { ...reply, ...r });
        // The asking client moves to the new tab, as after a branch.
        if (r.opened) sendTo(ws, { type: 'opened', sessionId: r.opened });
        return;
      }
      case 'changes-revert':
      case 'changes-undo': {
        const s = manager.get(msg.sessionId);
        const r = !s ? { error: tr('This session is closed'), undo: null }
          : msg.type === 'changes-revert' ? await s.revertChange(msg.id, msg.path, msg.hunk ?? null) : await s.undoRevert(msg.undo);
        sendTo(ws, { type: 'changes-reverted', sessionId: msg.sessionId, req: msg.req, ...r });
        return;
      }
      case 'changes-index': {
        const s = manager.get(msg.sessionId);
        if (s) sendTo(ws, { type: 'changes-indexed', sessionId: msg.sessionId, req: msg.req, files: await s.changeIndex() });
        return;
      }
      case 'changes-context': {
        const s = manager.get(msg.sessionId);
        if (s) sendTo(ws, { type: 'changes-context-lines', sessionId: msg.sessionId, id: msg.id, path: msg.path, from: msg.from, lines: await s.changeContext(msg.id, msg.path, msg.from, msg.count) });
        return;
      }
      case 'agent-load': {
        const s = manager.get(msg.sessionId);
        if (s) sendTo(ws, { type: 'agent-detail', sessionId: msg.sessionId, id: msg.id, detail: s.agentText(msg.id) });
        return;
      }
      case 'tool-output-load': {
        const out = manager.get(msg.sessionId)?.toolOutput(msg.id) ?? null;
        sendTo(ws, { type: 'tool-output', sessionId: msg.sessionId, id: msg.id, lines: out?.lines ?? null, more: out?.more ?? false });
        return;
      }
      case 'context-load': {
        const d = manager.get(msg.sessionId)?.contextDetail(msg.category) ?? { at: 0, items: null };
        sendTo(ws, { type: 'context-detail', sessionId: msg.sessionId, category: msg.category, ...d });
        return;
      }
      case 'watch-load': {
        const s = manager.get(msg.sessionId);
        const reply: WatchTimelineMessage | null = s ? { type: 'watch-timeline', sessionId: msg.sessionId, ...(await s.watchPage(msg.before)) } : null;
        if (reply) sendRaw(ws, JSON.stringify(reply));
        return;
      }
      case 'watch-subs': {
        const s = manager.get(msg.sessionId);
        sendRaw(ws, JSON.stringify({ type: 'watch-subs', sessionId: msg.sessionId, subs: s ? await s.watchSubs(msg.since) : [] } satisfies ServerMessage));
        return;
      }
      case 'agent-activity': {
        const s = manager.get(msg.sessionId);
        sendRaw(ws, JSON.stringify({ type: 'agent-activity', sessionId: msg.sessionId, subs: s ? await s.agentActivity(msg.since) : [] } satisfies ServerMessage));
        return;
      }
      case 'history-load': {
        const { sessionId, before, until, id } = msg;
        const s = manager.get(sessionId);
        const reply: ServerMessage = await (s ? s.history(before, until, id) : Promise.reject(new Error(tr('The session is closed')))).then(
          (page) => ({ type: 'history', sessionId, before, ...page }),
          (err) => ({ type: 'history', sessionId, before, events: [], older: before, error: String(err) }),
        );
        sendRaw(ws, JSON.stringify(reply));
        return;
      }
      case 'history-find': {
        const { sessionId, query } = msg;
        const s = manager.get(sessionId);
        const reply: ServerMessage = await (s ? s.find(query) : Promise.reject(new Error(tr('The session is closed')))).then(
          (r) => ({ type: 'history-found', sessionId, query, ...r }),
          (err) => ({ type: 'history-found', sessionId, query, hits: [], more: false, error: String(err) }),
        );
        sendRaw(ws, JSON.stringify(reply));
        return;
      }
      case 'tree-list':
      case 'tree-read': {
        const { sessionId, path, viewRoot } = msg;
        const s = manager.get(sessionId);
        const cwd = await s?.workRoots.authorize(viewRoot);
        const error = { error: viewRootError() };
        if (msg.type === 'tree-list') sendTo(ws, { type: 'tree', sessionId, path, viewRoot, ...(cwd ? await listTree(cwd, path) : error) });
        else sendTo(ws, { type: 'tree-file', sessionId, path, viewRoot, ...(cwd ? await readTree(cwd, path) : { ...error, text: null, size: 0, binary: false, tooLarge: false }) });
        return;
      }
      case 'tree-find': {
        const s = manager.get(msg.sessionId);
        const cwd = await s?.workRoots.authorize(msg.viewRoot);
        sendTo(ws, { type: 'tree-found', sessionId: msg.sessionId, viewRoot: msg.viewRoot, query: msg.query, ...(cwd ? await findTree(cwd, msg.query) : { error: viewRootError() }) });
        return;
      }
      case 'mention-find':
      case 'mention-list': {
        const s = manager.get(msg.sessionId);
        if (!s) return sendTo(ws, { type: 'mentions', req: msg.req, entries: [], more: false, error: tr('The session is closed') });
        const r = msg.type === 'mention-find' ? await findMentions(s.cwd, msg.query) : await listMentions(s.cwd, msg.path);
        sendTo(ws, 'error' in r ? { type: 'mentions', req: msg.req, entries: [], more: false, error: r.error } : { type: 'mentions', req: msg.req, ...r });
        return;
      }
      case 'voice-set':
        manager.voice.setOn(msg.on);
        return;
      case 'stt-warm':
        return stt.warm(ws);
      case 'client-diag':
        if (Date.now() - lastClientDiagAt < 10_000) return;
        lastClientDiagAt = Date.now();
        console.log(`[client-diag] ${JSON.stringify({ scope: msg.scope, events: msg.events })}`);
        return;
      case 'captions-draft':
        void draftCaptions(msg.path).then((reply) => sendTo(ws, reply));
        return;
      case 'stt-start':
        return stt.start(ws, msg.take);
      case 'stt-stop':
        return stt.stop(ws, msg.take);
      case 'stt-cancel':
        return stt.cancel(ws, msg.take);
      case 'call-start':
        if ((IN_TAURI || nativeCall) && calls.helperOwned(ws)) return;
        return calls.start(ws, msg.sessionId, msg.callId, msg.sdp, msg.offer, () =>
          manager.get(msg.sessionId) ?? manager.wake(msg.sessionId).catch((err) => void sendTo(ws, { type: 'notice', message: errText(err) })));
      case 'call-helper-start':
        if (process.platform !== 'linux') return;
        return calls.startHelper(ws, msg.sessionId, msg.callId, nativeCall, () =>
          manager.get(msg.sessionId) ?? manager.wake(msg.sessionId).catch((err) => void sendTo(ws, { type: 'notice', message: errText(err) })));
      case 'call-mute':
        return calls.mute(ws, msg.callId, msg.muted, msg.seq);
      case 'call-meter':
        return calls.meter(ws, msg.callId, msg.on);
      case 'call-stop':
        return calls.stop(ws, msg.callId);
      case 'call-report':
        return calls.report(ws, msg.callId);
      case 'call-dismiss':
        return calls.drop(ws, msg.callId);
      case 'call-pause':
        if (IN_TAURI && !nativeCall && calls.helperOwned(ws)) return;
        return calls.pause(ws, msg.callId);
      case 'call-rt': // [DEBUG-calltime]
        if ((IN_TAURI || nativeCall) && calls.helperOwned(ws)) return;
        return calls.rt(ws, msg.callId, msg.events);
      // Only a session already open: a hover never wakes one.
      case 'call-warm':
        return calls.warm(manager.get(msg.sessionId));
      case 'call-undo':
        return calls.undo(ws, msg.callId, msg.id);
      case 'voice-recap': {
        const s = manager.get(msg.sessionId);
        if (s) manager.voice.request(msg.sessionId, msg.reply, msg.prompt, msg.text, s.provider, ws, s.accountId);
        return;
      }
      case 'voice-preview': {
        const error = await unknownCallVoice(msg.voice);
        if (error) sendTo(ws, { type: 'voice-preview', id: msg.id, state: 'failed', error });
        else manager.voice.preview(ws, msg.id, msg.voice);
        return;
      }
      case 'voice-preview-cancel':
        manager.voice.cancelPreview(ws, msg.id); return;
      case 'replay-voice': {
        const s = manager.get(msg.sessionId);
        if (s) manager.voice.narrate(msg.sessionId, msg.id, () => s.replayText(msg.id), s.provider, ws, s.accountId);
        return;
      }
      case 'voice-line': {
        const { text, glitch } = msg;
        // Not awaited: a render takes seconds and must not hold this socket's other messages.
        void manager.voice.say(text, glitch).then((url) => sendTo(ws, { type: 'voice-line', text, glitch, url }));
        return;
      }
      case 'voice-capabilities':
        codexVoice.capability(ws, msg.native); voiceState(); return;
      case 'voice-audio-offer':
        return codexVoice.offer(ws, msg.id, msg.sdp);
      case 'voice-audio-ready':
        return codexVoice.ready(ws, msg.id);
      case 'voice-audio-failed':
        codexVoice.fail(ws, msg.id, msg.error); return;
      case 'voice-cancel':
        manager.voice.cancel(ws, msg.sessionId, msg.id, msg.kind); return;
      case 'quit-check':
        sendTo(ws, { type: 'quit-check', work: { sessions: manager.quitWork(), runs: runbar.live() } });
        return;
      case 'quit':
        shutdown('quit');
        return;
      case 'connect-check':
        void connect.check();
        return;
      case 'login-start':
        void login.start();
        return;
      case 'login-code':
        login.code(msg.code);
        return;
      case 'login-cancel':
        login.cancel();
        return;
      case 'logout':
        void login.logout();
        return;
      case 'codex-check':
        void codexAccount.check();
        return;
      case 'codex-login-start':
        void codexAccount.startLogin(msg.flow);
        return;
      case 'codex-login-cancel':
        codexAccount.cancelLogin();
        return;
      case 'codex-logout':
        void codexAccount.logout();
        return;
      case 'codex-agent-fast': {
        const { sessionId } = msg;
        const cwd = sessionId ? manager.cwdOf(sessionId) : undefined;
        if (sessionId && !cwd) return;
        await codex.checkBinary();
        const installed = codexInstalled();
        const available = installed && await codexAccount.agentModel(undefined, cwd).then(codexFast, () => false);
        sendTo(ws, { type: 'codex-agent-fast', sessionId, installed, available });
        return;
      }
      case 'codex-models':
        try {
          sendTo(ws, { type: 'codex-models', models: await codexAccount.models(), error: null });
          if (!config.claimCheckers && codexAccount.status?.signedIn) sendTo(ws, { type: 'settings', settings: settingsView() });
        } catch (err) {
          sendTo(ws, { type: 'codex-models', models: [], error: errText(err) });
        }
        return;
      case 'claude-models':
        try {
          sendTo(ws, { type: 'claude-models', models: await claudeModels(msg.accountId), error: null });
        } catch (err) {
          sendTo(ws, { type: 'claude-models', models: [], error: errText(err) });
        }
        return;
      // The status reaches every client through opencodeAccount.subscribe below.
      case 'opencode-check':
        void opencodeAccount.check().catch(() => {});
        return;
      case 'opencode-models':
        try {
          const models = await opencodeAccount.models();
          sendTo(ws, { type: 'opencode-models', models, error: opencodeAccount.status?.error ?? null });
        } catch (err) {
          sendTo(ws, { type: 'opencode-models', models: [], error: errText(err) });
        }
        return;
      case 'settings-load':
        sendTo(ws, { type: 'settings', settings: settingsView() });
        return;
      case 'call-voices-load':
        sendTo(ws, { type: 'call-voices', voices: await callVoices() });
        return;
      case 'open-surface': {
        if (!IN_TAURI && msg.mode !== 'native') return;
        sendTo(ws, { type: 'open-surface-result', id: msg.id, error: await openSurface(msg.mode, msg.path, await isWslHost()) });
        return;
      }
      case 'engine-switch': {
        const r = await switchEngine(msg.mode, msg.path, msg.askEngine === undefined ? {} : { askEngine: msg.askEngine });
        sendTo(ws, { type: 'engine-switch-result', id: msg.id, error: r.error, ...(r.later && { later: true }) });
        if (!r.error) for (const c of wss.clients) sendTo(c, { type: 'settings', settings: settingsView() });
        return;
      }
      case 'engine-ready':
        engineReady(msg.gen);
        return;
      case 'settings-set': {
        const error = checkPatch(msg.patch) ?? (await unknownCallVoice(msg.patch.callVoice)) ?? (await unknownCallVoice(msg.patch.recapVoice)) ?? (await saveSettings(msg.patch));
        if (!error) voiceState();
        if (!error && msg.patch.handoffAt !== undefined) manager.syncHandoffAt();
        if (!error && msg.patch.keepAwake !== undefined) syncKeepAwake();
        const settings = settingsView();
        sendTo(ws, { type: 'settings', settings, reply: { id: msg.id, error } });
        if (!error && (msg.patch.linkRelay !== undefined || msg.patch.language !== undefined || msg.patch.agentLanguage !== undefined)) {
          const update: ServerMessage = { type: 'settings', settings };
          for (const c of wss.clients) if (c !== ws) sendTo(c, update);
        }
        return;
      }
      case 'update-check':
        void updater.check(true);
        return;
      case 'update': {
        const why = updater.update(msg.tag);
        if (why) sendTo(ws, { type: 'notice', message: `Can't update: ${why}` });
        return;
      }
      case 'terminal-answer':
        terminal.answer(msg.id, msg.allow, !!msg.always);
        return;
      case 'terminal-hooks-load':
        sendTo(ws, { type: 'terminal-hooks', hooks: await hooksView() });
        return;
      case 'terminal-hooks-preview':
        sendTo(ws, { type: 'terminal-hooks-preview', on: msg.on, ...(await previewHooks(msg.on)) });
        return;
      case 'terminal-hooks-set': {
        const r = await setHooks(msg.on, msg.base);
        sendTo(ws, { type: 'terminal-hooks', hooks: await hooksView(), reply: { req: msg.req, ...r } });
        return;
      }
      case 'folder-menu-load':
        sendTo(ws, { type: 'folder-menu', menu: await folderMenuView() });
        return;
      case 'folder-menu-set': {
        const error = await setFolderMenu(msg.on);
        sendTo(ws, { type: 'folder-menu', menu: await folderMenuView(), reply: { req: msg.req, error } });
        return;
      }
      case 'raise':
        return folderOpen.raise(msg.title);
      case 'open-url': {
        const error = await openTab(msg.url, await isWslHost());
        if (error) sendTo(ws, { type: 'notice', message: error });
        return;
      }
      case 'open-local': {
        const live = manager.get(msg.sessionId);
        const parked = live ? undefined : manager['parked'].get(msg.sessionId);
        const session = live ?? parked;
        const error = session
          ? await openLocal(session.cwd, [session.id, live?.['resumeId'] ?? session.transcriptId, session.codexThreadId, session.opencodeSessionId, live?.sides().away?.id], msg.path)
          : tr('That session is no longer open');
        if (error) sendTo(ws, { type: 'notice', message: error });
        return;
      }
      // Served by this server itself, so the URL holds whether the page came through Vite or not.
      case 'open-html': {
        const error = await openTab(`http://localhost:${PORT}${await saveTab(msg.html, msg.title)}`, await isWslHost());
        if (error) sendTo(ws, { type: 'notice', message: error });
        return;
      }
      case 'ui-press':
        manager.get(msg.sessionId)?.uiPress(msg.plugin, msg.key, msg.path, msg.href);
        return;
      case 'ui-prompt-answer':
        manager.get(msg.sessionId)?.answerUiPrompt(msg.id, msg.answer);
        return;
      case 'explain': {
        const { sessionId, thread, excerpt, turns, question, deep } = msg;
        const s = manager.get(sessionId);
        if (!s) return sendTo(ws, { type: 'explain-error', sessionId, thread, index: turns.length, error: tr('That session is no longer open') });
        void s.explain({ thread, excerpt, turns, question }, !!deep, (e) => sendTo(ws, e));
        return;
      }
      case 'skills-load': {
        const s = msg.sessionId ? manager.get(msg.sessionId) : undefined;
        try {
          const catalog = await skillCatalog(s?.cwd ?? null, s?.commands().map((c) => c.name) ?? [], s?.accountId);
          sendRaw(ws, JSON.stringify({ type: 'skills', catalog, used: await skillUsage() } satisfies ServerMessage));
        } catch (err) {
          sendTo(ws, { type: 'notice', message: tr('Could not list skills: {error}', { error: errText(err) }) });
        }
        return;
      }
      case 'skills-suggest': {
        const { sessionId, draft, deep } = msg;
        const s = manager.get(sessionId);
        if (!s) return sendTo(ws, { type: 'skills-suggested', sessionId, picks: [], error: tr('That session is no longer open') });
        try {
          if (deep) sendTo(ws, { type: 'skills-suggest-step', sessionId, step: 0 });
          const catalog = await skillCatalog(s.cwd, s.commands().map((c) => c.name), s.accountId);
          // Deep: the toggles choose the parts of the chat; the session summary is its chapter titles.
          const ctx = deep ? { draft, titles: deep.summary ? s.skillContext().titles : [], turns: deep.recent ? s.skillContext(6).turns : [] } : { draft, ...s.skillContext() };
          const r = deep
            ? await skillSuggest.runDeep(catalog, ctx, deep, s.provider, (step) => sendTo(ws, { type: 'skills-suggest-step', sessionId, step }), s.accountId)
            : await skillSuggest.run(catalog, ctx, s.provider, s.accountId);
          if (r) sendTo(ws, { type: 'skills-suggested', sessionId, ...r });
        } catch (err) {
          sendTo(ws, { type: 'skills-suggested', sessionId, picks: [], error: errText(err) });
        }
        return;
      }
      case 'skills-suggest-stop':
        skillSuggest.stop();
        return;
      case 'skills-forget':
        await forgetSkillUse(msg.id);
        return;
      case 'skills-organize': {
        const s = msg.sessionId ? manager.get(msg.sessionId) : undefined;
        const cwd = s?.cwd ?? null;
        const slash = s?.commands().map((c) => c.name) ?? [];
        try {
          const catalog = await skillCatalog(cwd, slash, s?.accountId);
          const r = await skillOrganize.run(catalog, s?.provider, (done, total) => sendTo(ws, { type: 'skills-organize-progress', done, total }), s?.accountId);
          if (r) sendTo(ws, { type: 'skills-organized', ...r });
        } catch (err) {
          sendTo(ws, { type: 'skills-organized', found: 0, checked: 0, error: errText(err) });
        }
        // Stopped or not, what earlier batches stored shows at once.
        invalidateSkills();
        try {
          sendRaw(ws, JSON.stringify({ type: 'skills', catalog: await skillCatalog(cwd, slash, s?.accountId), used: await skillUsage() } satisfies ServerMessage));
        } catch {}
        return;
      }
      case 'skills-organize-stop':
        skillOrganize.stop();
        return;
      case 'close':
        return mutate((error) => tr('Close failed: {error}', { error }), async () => {
          if (msg.unpair) await manager.unpairTarget(msg.sessionId);
          return manager.close(msg.sessionId);
        });
      case 'rename':
        return mutate((error) => tr('Rename failed: {error}', { error }), () => manager.rename(msg.id, oneLine(msg.title, 80)));
      case 'retitle':
        return mutate((error) => tr('New title failed: {error}', { error }), () => manager.retitle(msg.id));
      case 'archive':
        return mutate((error) => tr(msg.archived ? 'Archive failed: {error}' : 'Unarchive failed: {error}', { error }), () => manager.setArchived(msg.id, msg.archived));
      case 'delete':
        // Clients match this prefix and translate it when they draw it.
        return mutate((error) => `Delete failed: ${error}`, () => manager.remove(msg.id, !!msg.worktree));
      case 'find-dirs':
        sendTo(ws, { type: 'found', query: msg.query, dirs: await findDirs(msg.query) });
        return;
      case 'search':
        sendTo(ws, { type: 'search-found', query: msg.query, cwd: msg.cwd ?? null, ...(await search.query(msg.query, msg.cwd ?? null)) });
        return;
      case 'search-ai': {
        const r = await aiSearch.run(msg.query, msg.cwd ?? null);
        if (r) sendTo(ws, { type: 'search-ai-found', query: msg.query, cwd: msg.cwd ?? null, ...r });
        return;
      }
      case 'search-ai-stop':
        aiSearch.stop();
        return;
      case 'list-dirs':
        try {
          sendTo(ws, { type: 'dirs', ...(await listDirs(msg.path)) });
        } catch (err) {
          sendTo(ws, { type: 'dirs', path: msg.path, error: errText(err) });
        }
        return;
      case 'open':
      case 'resume':
        try {
          const s =
            msg.type === 'open'
              ? await manager.openNew(msg.cwd, {
                ...(msg.model !== undefined ? config.providerDefaults[providerOf(msg.model)] : config.defaults),
                ...(msg.mode ? { mode: msg.mode } : {}), ...(msg.model !== undefined ? { model: msg.model } : {}), ...(msg.effort ? { effort: msg.effort } : {}),
                ...(msg.speed ? { speed: msg.speed } : {}),
                ...(msg.codexAgentSpeed ? { codexAgentSpeed: msg.codexAgentSpeed } : {}),
              }, msg.account)
              : await manager.resume(msg.id);
          sendTo(ws, { type: 'opened', sessionId: s.id, ...(msg.type === 'resume' && msg.widget ? { widget: true as const } : {}) });
        } catch (err) {
          sendTo(ws, { type: 'notice', message: errText(err) });
        }
        return;
    }
  };
  // One bad message gets a notice instead of an unhandled rejection.
  ws.on('message', (data) => {
    onMessage(data).catch((err) => {
      console.log(`ws message failed: ${err instanceof Error ? err.stack ?? err.message : String(err)}`);
      sendTo(ws, { type: 'notice', message: tr('Something went wrong: {error}', { error: errText(err) }) });
    });
  });

  ws.on('close', () => {
    incidentReaders.delete(ws);
    manager.voice.disconnect(ws);
    // A hello still waiting on a restored tab must not subscribe for this closed socket.
    helloNo++;
    seat?.leave();
    voices.delete(ws);
    if (speaker === ws) {
      speaker = null;
      setSpeaker([...voices].sort((a, b) => b[1] - a[1])[0]?.[0] ?? null);
    }
    aiSearch.stop();
    skillSuggest.stop();
    skillOrganize.stop();
    stopLog();
    unsubscribe?.();
    stopPeeks();
    offRoster();
    runs.leave();
    offLimits();
    offVoice();
    offStt();
    stt.drop(ws);
    offCalls();
    calls.drop(ws);
    offConnect();
  });
});

// Codex is read at boot only when Claude cannot run, so the connect screen can offer it and new tabs can use it.
connect.subscribe((s) => {
  if (!s.loggedIn && !codexAccount.status) void codexAccount.check().catch(() => {});
});
void connect.check();
probeCodex();
void sweepCold();
search.start();
// One message object per change, so sendTo serializes it once for every client.
onEngineOpened((mode, gen) => {
  const msg: ServerMessage = { type: 'engine-opened', mode, gen };
  for (const c of wss.clients) sendTo(c, msg);
});
connect.subscribe(sendAccounts);
login.subscribe((state) => {
  const msg: ServerMessage = { type: 'login', login: state };
  for (const c of wss.clients) {
    sendTo(c, msg);
    if (accountClients.has(c)) sendTo(c, { type: 'claude-account-login', accountId: 'main', login: state });
  }
});
updater.subscribe((update) => {
  const msg: ServerMessage = { type: 'update', update };
  for (const c of wss.clients) sendTo(c, msg);
});
void updater.start();
// Codex starts only when a client asks (codex-check, sign-in, models) or Claude is signed out.
let claimDefaultsCodexSignedIn = codexAccount.status?.signedIn;
codexAccount.subscribe((status) => {
  const msg: ServerMessage = { type: 'codex-status', status };
  const settings: ServerMessage | null = !config.claimCheckers && claimDefaultsCodexSignedIn !== status.signedIn
    ? { type: 'settings', settings: settingsView() } : null;
  claimDefaultsCodexSignedIn = status.signedIn;
  for (const c of wss.clients) {
    sendTo(c, msg);
    if (settings) sendTo(c, settings);
    sendTo(c, { type: 'voice-on', on: manager.voice.on, available: manager.voice.availableFor(c), kokoro: manager.voice.available });
    sendTo(c, { type: 'voice-preview-status', usable: codexVoice.usable(c) });
  }
  // New tabs will start on Codex, so the catalog their defaults come from loads now.
  if (status.signedIn && connect.status?.loggedIn === false) void codexAccount.models().catch(() => {});
});
// OpenCode is checked only when a client asks (opencode-check, opencode-models).
opencodeAccount.subscribe((status) => {
  const msg: ServerMessage = { type: 'opencode-status', status };
  for (const c of wss.clients) sendTo(c, msg);
});
codexAccount.subscribeLogin((state) => {
  const msg: ServerMessage = { type: 'codex-login', login: state };
  for (const c of wss.clients) sendTo(c, msg);
});
onAgentsChange(() => manager.syncBrowserAgents());
browser.onSupport(() => manager.syncBrowserSupport());
// The server does not know which window sent a held message, so every window hears it.
manager.onUnsent((n) => {
  for (const c of wss.clients) sendTo(c, n);
});
links.subscribe((sessionId, link) => {
  const msg: ServerMessage = { type: 'link', sessionId, link };
  for (const c of wss.clients) sendTo(c, msg);
});

// Every window follows the same profile.
onPerfChange((profile, prev) => {
  if (profile !== prev && profile === 'lite') {
    manager.capIdle();
    stt.releaseIdle();
    codex.closeIdle();
  }
  const msg = perfMessage();
  for (const c of wss.clients) sendTo(c, msg);
});

try {
  await initContent(broadcastContent);
  // guardFile is unique to each live tab, including those without a saved transcript.
  bindContent(guard => {
    const session = [...manager['sessions'].values()].find(s => s['guardFile'] === guard);
    if (!session) return;
    return {
      id: session.id, cwd: session.cwd,
      push: event => { if (!session.isClosed) session['push'](event); },
      notify: text => { if (!session.isClosed) session['codexReport'](text); },
    };
  });
} catch {
  console.error('Content tools disabled: could not load local job or spend records.');
}

http.listen(PORT, HOST, () => {
  if (IN_TAURI || process.platform === 'linux') {
    const address = http.address();
    if (address && typeof address !== 'string') calls.helpers.configure(address.port);
  }
  console.log(`tarcsweb server on http://${HOST}:${PORT} (ws: /ws)${serveStatic ? `, client from ${process.env.CW_DIST}` : ''}`);
  terminal.publish(PORT).catch((err) => console.log(`terminal hook file: ${errText(err)}`));
  // Well after boot, so session opens and history loads come first.
  setTimeout(() => void pruneImages(), IMG_PRUNE_DELAY_MS).unref();
});

// Warns when the loop stalls over 2 s, at most once a minute. performance.now() skips suspend, so sleep is not a stall.
let loopAt = performance.now();
let loopWarnAt = -Infinity;
setInterval(() => {
  const now = performance.now();
  const late = now - loopAt - 1000;
  loopAt = now;
  if (late > 2000 && now - loopWarnAt > 60_000) {
    loopWarnAt = now;
    console.log(`event loop blocked for ${Math.round(late)} ms`);
  }
}, 1000).unref();

// The one way out. 'quit' is Quit tarcsweb (a page or POST /api/quit): it also stops the run bar's processes.
// A signal (service restart, logout) leaves runs for the next boot. Both exit 0, so the service is not restarted.
let stopping = false;
let quitting = false;
function shutdown(why: 'quit' | NodeJS.Signals) {
  if (stopping) return;
  stopping = true;
  const quit = (quitting = why === 'quit');
  const bye = JSON.stringify((quit ? { type: 'quitting' } : { type: 'bye' }) satisfies ServerMessage);
  // Wait until every page got its message (or 800 ms), so open windows close or show the stopped screen instead of reconnecting.
  // A restart for an update skips it: the pages reconnect to the new version.
  const clients = updater.restarting() ? [] : [...wss.clients];
  const sent = clients.map((c) => new Promise<void>((done) => c.send(bye, () => done())));
  const cliGone = manager.closeAll();
  terminal.close();
  login.close();
  for (const flow of accountLogins.values()) flow.close();
  codex.close();
  stopHelper();
  stt.close();
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
  // Chrome gets a few seconds to save its profile before Xvfb goes, a recording longer to finish its file; the exit
  // handler signals whatever is left. A voice call stops its realtime session and saves its conversation first.
  const closing = [
    manager.groups.final(), Promise.race([Promise.all(sent), wait(800)]), Promise.race([browser.close(), wait(browser.recording ? 30_000 : 6000)]),
    // After the sessions closed their threads, so their MCP registrations go first; stop() waits for the child's exit.
    Promise.race([cliGone.catch(() => {}), wait(4000)]).then(() => opencodeServer.stop()),
    Promise.race([calls.close(), wait(tuning().callShutdownMs)]).then(() => callCodex.close()),
  ];
  // Every exit reserves the last second of the existing five-second CLI budget for final watcher persistence.
  closing.push((async () => {
    const ended = await Promise.race([cliGone.then(() => true, (err) => { console.error('session shutdown failed:', err); return false; }), wait(4000).then(() => false)]);
    if (!ended) console.error('shutdown: sessions did not finish within their budget; freezing and saving current watcher state');
    const saved = await Promise.race([CommanderWatch.finishAll().then(() => true, (err) => { console.error('final watcher persistence failed:', err); return false; }), wait(1000).then(() => false)]);
    if (!saved) console.error('shutdown: final watcher persistence did not complete within its budget; recent changes may not be saved');
  })());
  // Desktop and Windows servers also stop project commands on a plain stop: no restart adopts them there.
  if (IN_TAURI || process.platform === 'win32') {
    if (quit || process.platform !== 'linux') closing.push(runbar.stopAll());
  } else if (quit) closing.push(runbar.stopAll());
  void Promise.all(closing).then(() => metrics.drain()).finally(() => {
    wss.close();
    http.close();
    console.log(quit ? 'quit: stopped sessions and project commands' : `stopped on ${why}`);
    process.exit(0);
  });
}

// POST /api/quit, for a launcher or tray's Quit. Same token file and rule as the terminal hook: Bearer <token> from
// <cache>/terminal-hook/<port>.json (mode 0600, this user only) and no Origin header, so a web page can never call it.
function serveQuit(req: IncomingMessage, res: ServerResponse) {
  if ((req.url ?? '').split('?')[0] !== '/api/quit') return false;
  if (IN_TAURI && shellAuthorized(req)) {
    const status = req.method !== 'POST' ? 405 : 202;
    res.writeHead(status).end();
    if (status === 202) shutdown('quit');
    return true;
  }
  const status = req.method !== 'POST' ? 405 : !terminal.authorized(req) ? 401 : 202;
  res.writeHead(status).end();
  if (status === 202) shutdown('quit');
  return true;
}
// A stray rejection from a background task must not take the server down.
process.on('unhandledRejection', (err) => console.log(`unhandled rejection: ${err instanceof Error ? err.stack ?? err.message : String(err)}`));
process.on('SIGINT', () => shutdown('SIGINT'));
process.on('SIGTERM', () => shutdown('SIGTERM'));
if (IN_TAURI) watchShellParent(() => shutdown('quit'));
