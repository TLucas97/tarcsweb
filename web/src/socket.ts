import { tr } from './i18n.ts';
import { PROTOCOL_VERSION, type CallMessage, type ClientMessage, type ServerMessage, type SttMessage, type VoiceAudioMessage } from '../../server/protocol.ts';
import { markStale } from './Stale.tsx';
import { applyMessage, cachedSeq, selectSession, setConnected, useStore } from './store.ts';
import { answerUiPrompt } from './PluginBand.tsx';
import { applySetup, fitDefaults, resetLogin, type SetupMessage } from './setup.ts';
import { applyUpdate } from './releases.ts';
import { stamp } from './watch/open.ts';
import { bindSender, connectionLost, echoed, failSend, flush, isTracking, restoreSend } from './outbox.ts';
import { getPref } from './prefs.ts';
import { pref } from './bits.tsx';
import { setPerf } from './perf.ts';
import { setMachine } from './machine.ts';
import { setBrowserKey } from './browser/key.ts';
import { applyToolOutput } from './toolOutput.ts';
import { applyTerminal } from './terminal.ts';
import { historyClosed } from './convWindow.ts';
import { inTauri } from './tauri.ts';
import { parkBrowserWatch } from './browser/activity.ts';
import { onTheme } from './theme.ts';
import { pageTheme } from './frameDoc.ts';
import { applyLinkReply } from './linkReplies.ts';
import { applyMetrics } from './metrics/state.ts';
import { applyContent } from './content/state.ts';

let ws: WebSocket | null = null;
let retry = 0;
let retryTimer = 0;
// Set once another view engine took over: the socket closes for good.
let parked = false;
// The switch that opened this page (eg=N); reported once so the server knows this engine is on screen.
let engineGen = Number(new URLSearchParams(location.search).get('eg')) || 0;
if (engineGen) {
  const url = new URL(location.href);
  url.searchParams.delete('eg');
  history.replaceState(history.state, '', url);
}

export function park() {
  parked = true;
  clearTimeout(retryTimer);
  drop?.();
  parkBrowserWatch(true);
}

export function unpark() {
  if (!parked) return;
  parked = false;
  connect();
  parkBrowserWatch(false);
}
// The socket whose hello reply already flushed the outbox.
let flushedOn: WebSocket | null = null;
const SETUP = new Set<ServerMessage['type']>(['connect-status', 'settings', 'login', 'codex-status', 'codex-login', 'codex-models', 'codex-agent-fast', 'claude-models', 'opencode-status', 'opencode-models', 'call-voices', 'voice-preview-status', 'voice-preview', 'open-surface-result', 'engine-switch-result', 'engine-opened', 'claude-accounts', 'claude-account-login'] satisfies SetupMessage['type'][]);

// Voice input registers here, so this module never imports dictation.ts (no cycle). null means the socket closed.
let sttHandler: ((m: SttMessage | null) => void) | null = null;
export const onStt = (fn: (m: SttMessage | null) => void) => void (sttHandler = fn);
// The voice call registers here the same way; null means the socket closed, which ends the call on the server.
let callHandler: ((m: CallMessage | null) => void) | null = null;
export const onCall = (fn: (m: CallMessage | null) => void) => void (callHandler = fn);
type CallLevels = Extract<ServerMessage, { type: 'call-levels' }>;
let callLevelsHandler: ((m: CallLevels) => void) | null = null;
export const onCallLevels = (fn: (m: CallLevels) => void) => void (callLevelsHandler = fn);
let voiceAudioHandler: ((m: VoiceAudioMessage | null) => void) | null = null;
let voiceNative = false;
export const onVoiceAudio = (fn: (m: VoiceAudioMessage | null) => void, native: boolean) => {
  voiceAudioHandler = fn; voiceNative = native;
  send({ type: 'voice-capabilities', native });
};
// The sound engine registers when its lazy chunk starts; null when it stops.
type VoiceLine = Extract<ServerMessage, { type: 'voice-line' }>;
let voiceLineHandler: ((m: VoiceLine) => void) | null = null;
export const onVoiceLine = (fn: ((m: VoiceLine) => void) | null) => void (voiceLineHandler = fn);
// The skills library registers when its lazy chunk loads; nothing asks for these before that.
const SKILLS = new Set<ServerMessage['type']>(['skills', 'skills-suggest-step', 'skills-suggested', 'skills-organize-progress', 'skills-organized']);
type SkillsMessage = Extract<ServerMessage, { type: 'skills' | 'skills-suggest-step' | 'skills-suggested' | 'skills-organize-progress' | 'skills-organized' }>;
// The library and the slash menu's skill paths both read the catalog.
const skillsHandlers = new Set<(m: SkillsMessage) => void>();
export const onSkills = (fn: (m: SkillsMessage) => void) => void skillsHandlers.add(fn);
// The @ menu and the file picker register through mention/ask.ts, which matches answers by req.
type MentionsMessage = Extract<ServerMessage, { type: 'mentions' }>;
let mentionHandler: ((m: MentionsMessage) => void) | null = null;
export const onMentions = (fn: (m: MentionsMessage) => void) => void (mentionHandler = fn);
// Session widgets register here, so this module never imports their state (no cycle).
type PeekMessage = Extract<ServerMessage, { type: 'peek-events' }>;
let peekHandler: ((m: PeekMessage) => void) | null = null;
export const onPeek = (fn: (m: PeekMessage) => void) => void (peekHandler = fn);
// folderOpen.ts registers here, so this module never imports actions.ts through it (no cycle).
type FolderMessage = Extract<ServerMessage, { type: 'folder-menu' | 'open-folder' }>;
let folderHandler: ((m: FolderMessage) => void) | null = null;
export const onFolder = (fn: (m: FolderMessage) => void) => void (folderHandler = fn);
// The usage popover registers here, so this module never imports its component (no cycle).
type ContextDetailMessage = Extract<ServerMessage, { type: 'context-detail' }>;
let contextDetailHandler: ((m: ContextDetailMessage) => void) | null = null;
export const onContextDetail = (fn: (m: ContextDetailMessage) => void) => void (contextDetailHandler = fn);
// The run bar registers here, so this module never imports its state (no cycle).
type RunMessage = Extract<ServerMessage, { type: 'run-folder' | 'run-stats' | 'run-log' | 'run-full-log' }>;
let runHandler: ((m: RunMessage) => void) | null = null;
export const onRun = (fn: (m: RunMessage) => void) => void (runHandler = fn);
// pairing.ts registers here, so this module never imports it (no cycle).
type PairSet = Extract<ServerMessage, { type: 'pair-set' }>;
let pairSetHandler: ((m: PairSet) => void) | null = null;
export const onPairSet = (fn: (m: PairSet) => void) => void (pairSetHandler = fn);
// The quit dialog registers here while it is open.
type QuitCheck = Extract<ServerMessage, { type: 'quit-check' }>;
let quitHandler: ((m: QuitCheck) => void) | null = null;
export const onQuitCheck = (fn: ((m: QuitCheck) => void) | null) => void (quitHandler = fn);
// A session resumed for a widget opens beside the one on screen instead of replacing it.
let widgetOpened: ((id: string) => void) | null = null;
export const onWidgetOpened = (fn: (id: string) => void) => void (widgetOpened = fn);

// Subscribes to whatever session is on screen now.
export function hello() {
  const { current, lastSeq, serverId } = useStore.getState();
  send({ type: 'hello', sessionId: current, afterSeq: current ? lastSeq : 0, ...(serverId ? { serverId } : {}) });
}

// A tab coming back or the network returning skips the rest of the backoff, or checks that the open socket still works.
function reconnectNow() {
  if (parked) return;
  if (ws) return probe(ws);
  if (!retryTimer) return;
  clearTimeout(retryTimer);
  connect();
}

// Heartbeat: a ping every PING_MS; with nothing back in PONG_MS the link is dead even if the browser has not noticed.
const PING_MS = 15_000;
const PONG_MS = 10_000;
let pingTimer = 0;
let pongTimer = 0;
let drop: (() => void) | null = null;

function probe(sock: WebSocket) {
  if (sock !== ws || sock.readyState !== WebSocket.OPEN || pongTimer) return;
  sock.send('{"type":"ping"}');
  pongTimer = window.setTimeout(() => {
    pongTimer = 0;
    if (sock === ws) drop?.();
  }, PONG_MS);
}

function stopBeat() {
  clearInterval(pingTimer);
  clearTimeout(pongTimer);
  pingTimer = pongTimer = 0;
}
let watching = false;

// The session on screen survives a reload; the first hello drops it if the server no longer has it. Each embed keeps its own.
const VIEW_KEY = `view:${new URLSearchParams(location.search).get('embed') ?? 'app'}`;
function keepView() {
  const id = pref.get<string | null>(VIEW_KEY, null);
  if (id && !useStore.getState().current) selectSession(id);
  useStore.subscribe((s, prev) => s.current !== prev.current && pref.set(VIEW_KEY, s.current));
}

export function connect() {
  if (!watching) {
    watching = true;
    keepView();
    addEventListener('online', reconnectNow);
    document.addEventListener('visibilitychange', () => !document.hidden && reconnectNow());
    // The server's check PNGs follow the theme this window shows.
    onTheme(() => send({ type: 'page-theme', theme: pageTheme() }));
  }
  retryTimer = 0;
  const url = `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`;
  const sock = new WebSocket(url);
  ws = sock;

  sock.onopen = () => {
    retry = 0;
    stopBeat();
    pingTimer = window.setInterval(() => probe(sock), PING_MS);
    hello();
    if (engineGen) send({ type: 'engine-ready', gen: engineGen });
    engineGen = 0;
    send({ type: 'settings-load' });
    send({ type: 'voice-capabilities', native: voiceNative });
    send({ type: 'page-theme', theme: pageTheme() });
    send({ type: 'list-past' });
    // A window already in front gets no focus event after a reconnect, so it claims the voice here.
    if (document.hasFocus()) send({ type: 'seen' });
  };

  sock.onmessage = (ev) => {
    // Any message proves the link is alive, so a pong stuck behind a big backlog does not count as lost.
    clearTimeout(pongTimer);
    pongTimer = 0;
    const msg = JSON.parse(ev.data) as ServerMessage;
    if (msg.type === 'pong') return;
    if (msg.type === 'notice' && msg.unsent && msg.restore) {
      const back = restoreSend(msg.unsent);
      if (back === null) return;
      if (back) return void useStore.setState({ notice: tr('{message} It is back in the message box.', { message: msg.message }), noticeInfo: true });
    }
    // The server had no session for this send; its row fails instead of a notice.
    else if (msg.type === 'notice' && msg.unsent && failSend(msg.unsent, 'closed')) return;
    // Chrome lets a page close its own window when it has no history, as the --app window does.
    // The desktop app quits when its server exits and takes its window with it, so the page leaves that to it.
    if (msg.type === 'bye') return inTauri() ? undefined : window.close();
    if (msg.type === 'quitting') return useStore.setState({ quit: 'stopping' });
    if (msg.type === 'quit-check') return quitHandler?.(msg);
    if (msg.type === 'ui-prompt') {
      const answer = answerUiPrompt(msg);
      if (answer) send(answer);
      return;
    }
    if (SETUP.has(msg.type)) return applySetup(msg as SetupMessage);
    if (msg.type === 'update') return applyUpdate(msg);
    if (msg.type === 'perf') return setPerf(msg.perf, msg.chosen);
    if (msg.type === 'machine') return setMachine(msg.facts);
    if (msg.type === 'tool-output') return applyToolOutput(msg);
    if (msg.type === 'context-detail') return contextDetailHandler?.(msg);
    if (msg.type === 'terminal' || msg.type === 'terminal-hooks' || msg.type === 'terminal-hooks-preview') return applyTerminal(msg);
    if (msg.type === 'folder-menu' || msg.type === 'open-folder') return folderHandler?.(msg);
    if (msg.type === 'pair-set') return pairSetHandler?.(msg);
    if (msg.type === 'metrics-turns' || msg.type === 'incidents' || msg.type === 'metrics-compare' || msg.type === 'incident-filed') return applyMetrics(msg);
    if (msg.type === 'content-job') {
      applyContent(msg);
      return void applyMessage(msg);
    }
    if (msg.type === 'content-providers' || msg.type === 'content-assets' || msg.type === 'content-asset') return applyContent(msg);
    if (msg.type === 'run-folder' || msg.type === 'run-stats' || msg.type === 'run-log' || msg.type === 'run-full-log') return runHandler?.(msg);
    if (msg.type === 'stt') return sttHandler?.(msg);
    if (msg.type === 'call') return callHandler?.(msg);
    if (msg.type === 'call-levels') return callLevelsHandler?.(msg);
    if (msg.type === 'voice-audio') return voiceAudioHandler?.(msg);
    if (msg.type === 'voice-line') return voiceLineHandler?.(msg);
    if (SKILLS.has(msg.type)) return skillsHandlers.forEach((fn) => fn(msg as SkillsMessage));
    if (msg.type === 'mentions') return mentionHandler?.(msg);
    if (msg.type === 'link-reveal' || msg.type === 'link-env-result' || msg.type === 'link-secret-result') return applyLinkReply(msg);
    if (msg.type === 'peek-events') {
      // A widget's own sends echo here.
      if (isTracking()) for (const e of msg.events) if (e.type === 'user') echoed(e.id);
      return peekHandler?.(msg);
    }
    if (msg.type === 'opened' && msg.widget) {
      useStore.setState({ palette: null, notice: null });
      return widgetOpened?.(msg.sessionId);
    }
    if ('seq' in msg) stamp(msg.seq, msg.at);
    landOpening(msg);
    const opened = applyMessage(msg);
    // hello carries the server's defaults, which may predate its Codex status.
    if (msg.type === 'hello') {
      fitDefaults();
      setBrowserKey(msg.browserKey);
      // A server from another build would be misread; a reload fetches the client it serves.
      if (msg.protocol !== undefined && msg.protocol !== PROTOCOL_VERSION) markStale();
    }
    if (isTracking()) {
      if (msg.type === 'user') echoed(msg.id);
      else if (msg.type === 'events') for (const e of msg.events) if (e.type === 'user') echoed(e.id);
    }
    if (msg.type === 'hello' && flushedOn !== sock) {
      flushedOn = sock;
      flush(msg.serverId);
    }
    if (opened) openSession(opened);
  };

  sock.onclose = () => {
    if (ws !== sock) return;
    ws = null;
    drop = null;
    stopBeat();
    connectionLost();
    setConnected(false);
    historyClosed();
    sttHandler?.(null);
    callHandler?.(null);
    voiceAudioHandler?.(null);
    resetLogin();
    if (useStore.getState().quit) return useStore.setState({ quit: 'stopped' });
    if (parked) return;
    retryTimer = window.setTimeout(connect, Math.min(5000, 300 * 2 ** retry++));
  };
  // A dead link's close handshake can hang, so the socket is treated as closed right away.
  drop = () => {
    const onclose = sock.onclose;
    sock.onmessage = sock.onclose = null;
    sock.close();
    onclose?.call(sock, new CloseEvent('close'));
  };
}

export function send(msg: ClientMessage) {
  if (ws?.readyState !== WebSocket.OPEN) return false;
  // Whatever may start a CLI says which reply style this browser wants.
  const out = msg.type === 'send' || msg.type === 'warm' || msg.type === 'reload' || msg.type === 'resume-turn' ? { ...msg, style: getPref('replyStyle') }
    : msg.type === 'gh-load' || msg.type === 'gh-list' || msg.type === 'gh-diff' || msg.type === 'gh-action'
      ? { ...msg, viewRoot: useStore.getState().viewRoots[msg.sessionId] }
      : msg;
  ws.send(JSON.stringify(out));
  if (msg.type === 'interrupt') useStore.setState((s) => ({ stops: s.stops + 1 }));
  return true;
}
bindSender(send);

// A cached session switches in once its missed events land, so its first frame already holds them. Past this, it
// switches anyway and the events follow.
const OPEN_WAIT = 250;
let opening: { id: string; timer: number } | null = null;

function stopOpening() {
  if (opening) clearTimeout(opening.timer);
  opening = null;
}

function switchTo(id: string | null) {
  stopOpening();
  selectSession(id);
  hello();
}

// Shows a session and subscribes to its events from where this client left off.
export function openSession(id: string) {
  // Back to the session on screen before another one landed: drop that switch and watch this one again.
  if (useStore.getState().current === id) return void (opening && switchTo(id));
  if (opening?.id === id) return;
  const seq = cachedSeq(id);
  const { serverId } = useStore.getState();
  if (seq === null || !send({ type: 'hello', sessionId: id, afterSeq: seq, ...(serverId ? { serverId } : {}) })) return switchTo(id);
  stopOpening();
  opening = { id, timer: window.setTimeout(() => switchTo(id), OPEN_WAIT) };
}

// The reply to openSession's early hello: switch and apply the backlog in the same render.
function landOpening(msg: ServerMessage) {
  if (!opening || !('sessionId' in msg) || msg.sessionId !== opening.id) return;
  // A restarted server or a closed session takes the plain path, which handles both.
  if (msg.type === 'hello' && (msg.reset || !msg.found)) switchTo(opening.id);
  else if (msg.type === 'events') {
    stopOpening();
    selectSession(msg.sessionId);
  }
}

// Back to the Start screen. The session keeps running; this window only stops watching it.
export function showStart() {
  if (!useStore.getState().current && !opening) return;
  switchTo(null);
}
