import { create } from 'zustand';
import { park, send } from './socket.ts';
import { setDefaults, useStore } from './store.ts';
import { OPENCODE_DEFAULT, codexDefault, providerOf, registerClaudeModels } from '../../server/protocol.ts';
import type { ClaudeAccount, ClaudeAccountView, ClaudeModel,CodexLoginFlow, CodexLoginState, CodexModel, CodexStatus, ConnectStatus, LoginState, OpenMode, OpencodeModel, OpencodeStatus, ServerMessage, SettingsPatch, SettingsView } from '../../server/protocol.ts';
import { closeWindow, inTauri, openExternal } from './tauri.ts';
import { followLanguage, tr } from './i18n.ts';

type CodexAgentFast = Extract<ServerMessage, { type: 'codex-agent-fast' }>;
type Setup = {
  status: ConnectStatus | null; checking: boolean; login: LoginState; settings: SettingsView | null;
  codex: CodexStatus | null; codexChecking: boolean; codexLogin: CodexLoginState; codexModels: CodexModel[] | null; codexModelsError: string | null;
  codexAgentFastDefault: CodexAgentFast | null; codexAgentFastSession: CodexAgentFast | null;
  opencode: OpencodeStatus | null; opencodeChecking: boolean; opencodeModels: OpencodeModel[] | null; opencodeModelsError: string | null;
  callVoices: string[] | null;
  voicePreviewUsable: boolean;
  voicePreview: Extract<ServerMessage, { type: 'voice-preview' }> | null;
  claudeModels: ClaudeModel[] | null; claudeModelsError: string | null;
  // Main first; null until asked for, and with a server that has no accounts.
  accounts: ClaudeAccountView[] | null; accountLogins: Record<string, LoginState | undefined>;
  // Another view engine took over; this page shows the close-this-tab screen.
  engineAway: OpenMode | null;
};
const IDLE: LoginState = { state: 'idle', url: null, error: null };
const CODEX_IDLE: CodexLoginState = { state: 'idle', flow: null, url: null, code: null, error: null };
export const useSetup = create<Setup>(() => ({
  voicePreviewUsable: false, voicePreview: null,
  codexAgentFastDefault: null, codexAgentFastSession: null,
  status: null, checking: false, login: IDLE, settings: null, codex: null, codexChecking: false, codexLogin: CODEX_IDLE, codexModels: null, codexModelsError: null, callVoices: null, claudeModels: null, claudeModelsError: null,
  opencode: null, opencodeChecking: false, opencodeModels: null, opencodeModelsError: null,
  accounts: null, accountLogins: {},
  engineAway: null,
}));

// Ready when Claude or Codex is signed in or OpenCode has models; an unknown status counts as ready, so the connect screen never flashes.
export const isReady = (s: Setup) => !s.status || s.status.loggedIn || s.codex?.signedIn !== false || !!s.opencode?.connected;
// Explain and voice input run on Claude Code only.
export const useClaudeReady = () => useSetup((s) => s.status?.loggedIn !== false);

// With only Codex signed in, the Start screen and new tabs use Codex's default model.
let fittingDefaults = false;
export function fitDefaults() {
  const { status, codex, codexModels, codexModelsError, opencode } = useSetup.getState();
  const defaults = useStore.getState().defaults;
  // Neither Claude nor Codex signed in, but OpenCode has models: new tabs start on OpenCode.
  if (status?.loggedIn === false && codex?.signedIn === false && opencode?.connected && providerOf(defaults.model) !== 'opencode') {
    const saved = useSetup.getState().settings?.providerDefaults?.opencode;
    return setDefaults(saved?.model ? saved : { ...defaults, model: OPENCODE_DEFAULT });
  }
  if (status?.loggedIn !== false || !codex?.signedIn || providerOf(defaults.model) !== 'claude') return;
  if (!codexModels) {
    if (!codexModelsError) { fittingDefaults = true; loadCodexModels(); }
    return;
  }
  const saved = useSetup.getState().settings?.providerDefaults?.codex;
  const next = saved?.model ? saved : codexDefault(codexModels, saved ?? defaults);
  if (next) setDefaults(next);
}

const waiting = new Map<string, (error: string | null) => void>();
const switching = new Map<string, (r: { error: string | null; later: boolean }) => void>();
let seq = 0;

export type SetupMessage = Extract<ServerMessage, { type: 'connect-status' | 'settings' | 'login' | 'codex-status' | 'codex-login' | 'codex-models' | 'codex-agent-fast' | 'claude-models' | 'opencode-status' | 'opencode-models' | 'call-voices' | 'voice-preview-status' | 'voice-preview' | 'open-surface-result' | 'engine-switch-result' | 'engine-opened' | 'claude-accounts' | 'claude-account-login' }>;

export function applySetup(msg: SetupMessage) {
  if (msg.type === 'voice-preview-status') return useSetup.setState({ voicePreviewUsable: msg.usable });
  if (msg.type === 'voice-preview') return useSetup.setState({ voicePreview: msg });
  if (msg.type === 'claude-accounts') return useSetup.setState({ accounts: msg.accounts });
  if (msg.type === 'claude-account-login') return useSetup.setState((s) => ({ accountLogins: { ...s.accountLogins, [msg.accountId]: msg.login } }));
  if (msg.type === 'connect-status') {
    const moved = useSetup.getState().status?.loggedIn !== msg.status.loggedIn;
    useSetup.setState({ status: msg.status, checking: false, ...(moved ? { claudeModels: null, claudeModelsError: null } : {}) });
    return fitDefaults();
  }
  if (msg.type === 'login') return useSetup.setState({ login: msg.login });
  if (msg.type === 'codex-status') {
    // A sign-in or sign-out changes the catalog, so the model menu asks again.
    const moved = useSetup.getState().codex?.signedIn !== msg.status.signedIn;
    useSetup.setState({ codex: msg.status, codexChecking: false, ...(moved ? { codexModels: null, codexModelsError: null, codexAgentFastDefault: null, codexAgentFastSession: null } : {}) });
    return fitDefaults();
  }
  if (msg.type === 'codex-login') return codexLoginMoved(msg.login);
  if (msg.type === 'codex-agent-fast') {
    if (!msg.sessionId) return useSetup.setState({ codexAgentFastDefault: msg });
    if (msg.sessionId === useStore.getState().current) useSetup.setState({ codexAgentFastSession: msg });
    return;
  }
  if (msg.type === 'claude-models') {
    if (!msg.error) registerClaudeModels(msg.models);
    return useSetup.setState({ claudeModels: msg.error ? null : msg.models, claudeModelsError: msg.error });
  }
  if (msg.type === 'codex-models') {
    useSetup.setState({ codexModels: msg.error ? null : msg.models, codexModelsError: msg.error });
    if (fittingDefaults) { fittingDefaults = false; fitDefaults(); }
    return;
  }
  if (msg.type === 'opencode-status') {
    // A new connection or a changed catalog shows in the model menu on its next load.
    const moved = useSetup.getState().opencode?.models !== msg.status.models;
    useSetup.setState({ opencode: msg.status, opencodeChecking: false, ...(moved ? { opencodeModels: null, opencodeModelsError: null } : {}) });
    return fitDefaults();
  }
  if (msg.type === 'opencode-models') return useSetup.setState({ opencodeModels: msg.error && !msg.models.length ? null : msg.models, opencodeModelsError: msg.error });
  if (msg.type === 'call-voices') return useSetup.setState({ callVoices: msg.voices });
  if (msg.type === 'engine-switch-result') {
    switching.get(msg.id)?.({ error: msg.error, later: !!msg.later });
    return void switching.delete(msg.id);
  }
  if (msg.type === 'engine-opened') {
    const here = hereEngine();
    if (!here || here === msg.mode) return;
    // The launcher closes its own window; a desktop window attached to another server closes itself.
    if (here === 'desktop') return void (useSetup.getState().settings?.shell?.kind !== 'tauri' && closeWindow());
    park();
    // An --app window may close itself; a normal tab ignores close() and shows the screen.
    if (here === 'chrome-app') window.close();
    return useSetup.setState({ engineAway: msg.mode });
  }
  if (msg.type === 'open-surface-result') {
    waiting.get(msg.id)?.(msg.error);
    return void waiting.delete(msg.id);
  }
  useSetup.setState({ settings: msg.settings });
  if (msg.reply) {
    waiting.get(msg.reply.id)?.(msg.reply.error);
    waiting.delete(msg.reply.id);
  }
  followLanguage(msg.settings.language);
}

export function checkAgain() {
  if (send({ type: 'connect-check' })) useSetup.setState({ checking: true });
}

// The server owns the flow and echoes every step; these only show the first step at once.
export function startLogin() {
  if (send({ type: 'login-start' })) useSetup.setState({ login: { state: 'starting', url: null, error: null } });
}
export const sendLoginCode = (code: string) => send({ type: 'login-code', code });
export const cancelLogin = () => send({ type: 'login-cancel' });
export function logout() {
  if (send({ type: 'logout' })) useSetup.setState({ login: { state: 'signing-out', url: null, error: null } });
}
// Called when the socket drops; on reconnect the server re-sends a flow that is still running.
export const resetLogin = () => useSetup.setState({ accounts: null, accountLogins: {}, login: IDLE,codexLogin: CODEX_IDLE, codexAgentFastDefault: null, codexAgentFastSession: null, voicePreviewUsable: false, voicePreview: null });

export const loadAccounts = () => send({ type: 'claude-accounts-list' });
export const createAccount = (name: string, folders: string[]) => send({ type: 'claude-account-create', name, folders });
export function editAccount(accountId: string, patch: Partial<Omit<ClaudeAccount, 'id'>>) {
  if (!send({ type: 'claude-account-edit', accountId, patch })) return;
  useSetup.setState((s) => ({ accounts: s.accounts?.map((a) => (a.id === accountId ? { ...a, ...patch } : a)) ?? null }));
}
export const removeAccount = (accountId: string) => send({ type: 'claude-account-remove', accountId });
export const accountLogin = (accountId: string) => send({ type: 'claude-account-login-start', accountId });
export const accountLoginCode = (accountId: string, code: string) => send({ type: 'claude-account-login-code', accountId, code });
export const accountLoginCancel = (accountId: string) => send({ type: 'claude-account-login-cancel', accountId });
export const accountLogout = (accountId: string) => void send({ type: 'claude-account-logout', accountId });

// The account the composer's chip asked Settings to show; Settings takes it when it opens.
let wanted: string | null = null;
export const wantAccount = (id: string) => void (wanted = id);
export const accountWanted = () => wanted !== null;
export function takeAccount() {
  const id = wanted;
  // Cleared after this render, so a repeated initial render reads the same id.
  queueMicrotask(() => { wanted = null; });
  return id;
}

export function checkCodex() {
  if (send({ type: 'codex-check' })) useSetup.setState({ codexChecking: true });
}
export const loadCodexModels = () => send({ type: 'codex-models' });
export const loadClaudeModels = () => send({ type: 'claude-models' });

export function checkOpencode() {
  if (send({ type: 'opencode-check' })) useSetup.setState({ opencodeChecking: true });
}
export const loadOpencodeModels = () => send({ type: 'opencode-models' });

// Only the window that clicked opens the sign-in page, and only once.
let openCodexPage = false;
export function startCodexLogin(flow: CodexLoginFlow) {
  if (!send({ type: 'codex-login-start', flow })) return;
  openCodexPage = flow === 'browser';
  useSetup.setState({ codexLogin: { ...CODEX_IDLE, state: 'starting', flow } });
}
export const cancelCodexLogin = () => send({ type: 'codex-login-cancel' });
export function codexLogout() {
  if (send({ type: 'codex-logout' })) useSetup.setState({ codexLogin: { ...CODEX_IDLE, state: 'signing-out' } });
}

function codexLoginMoved(login: CodexLoginState) {
  useSetup.setState({ codexLogin: login });
  if (login.state === 'idle') openCodexPage = false;
  if (!openCodexPage || login.state !== 'waiting' || !login.url) return;
  openCodexPage = false;
  if (inTauri()) return openExternal(login.url);
  // Still inside the click's activation window in most cases; the card keeps a link for when it is blocked.
  window.open(login.url, '_blank', 'noopener');
}

export const loadSettings = () => send({ type: 'settings-load' });
// Boots the call's Codex on the server, so only the Language pane asks, when it opens.
export const loadCallVoices = () => send({ type: 'call-voices-load' });

// Resolves with the server's error, or null once the file is written.
export function saveSettings(patch: SettingsPatch): Promise<string | null> {
  const id = `s${++seq}`;
  if (!send({ type: 'settings-set', id, patch })) return Promise.resolve(tr('Not connected to the server'));
  return new Promise((done) => {
    const timer = setTimeout(() => {
      waiting.delete(id);
      done(tr('The server did not answer'));
    }, 8000);
    waiting.set(id, (error) => {
      clearTimeout(timer);
      done(error);
    });
  });
}

// Opens tarcsweb in that mode (path: a page such as /?resume=<id>); resolves with the server's error, or null once it opened.
export function openSurface(mode: OpenMode, path?: string): Promise<string | null> {
  const id = `o${++seq}`;
  if (!send({ type: 'open-surface', id, mode, ...(path ? { path } : {}) })) return Promise.resolve(tr('Not connected to the server'));
  // Starting Chrome can take a few seconds on a cold disk.
  return new Promise((done) => {
    const timer = setTimeout(() => {
      waiting.delete(id);
      done(tr('The server did not answer'));
    }, 15_000);
    waiting.set(id, (error) => {
      clearTimeout(timer);
      done(error);
    });
  });
}

// Saves the view engine and opens it now; later means it opens at the desktop app's next launch.
// The server waits up to 30 s for the new client, so this waits a little longer.
export function switchEngine(mode: OpenMode, path?: string): Promise<{ error: string | null; later: boolean }> {
  const id = `e${++seq}`;
  if (!send({ type: 'engine-switch', id, mode, ...(path ? { path } : {}) })) return Promise.resolve({ error: tr('Not connected to the server'), later: false });
  return new Promise((done) => {
    const timer = setTimeout(() => {
      switching.delete(id);
      done({ error: tr('The server did not answer'), later: false });
    }, 40_000);
    switching.set(id, (r) => {
      clearTimeout(timer);
      done(r);
    });
  });
}

// The engine this page runs in.
export const hereEngine = (): OpenMode | null => inTauri() ? 'desktop' : matchMedia('(display-mode: standalone)').matches ? 'chrome-app' : 'chrome-tab';

// A launch error such as "spawn xdg-open ENOENT" reads as one plain sentence; the raw text stays for a tooltip.
export const plainOpenError = (raw: string) => (/\b(spawn|E[A-Z]{3,})\b/.test(raw) ? tr('The browser could not be started on this computer.') : raw);

// The page this window shows, so another surface opens on the same session.
export const herePath = () => {
  const id = useStore.getState().current;
  return id ? `/?resume=${encodeURIComponent(id)}` : '/';
};
