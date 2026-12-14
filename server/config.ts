import { existsSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import {
  BROWSER_DEFAULTS, CLAIM_CHECKERS_MAX, MODES, OPENCODE_DEFAULT, OPEN_MODES, PERF_PROFILES, PROVIDERS, PROVIDER_EFFORTS, VISUAL_BUILDS, claimAgent, providerOf, type ClaimChecker, type ProviderDefaults, type BrowserDefault, type CallVoice, type Effort, type Mode, type OpenMode, type PerfProfile, type Settings, type VisualBuild,
} from './protocol.ts';

export const VOICE_NAME = /^[a-z0-9_-]{1,32}$/;
export const LANGUAGES = ['en', 'pt-BR'] as const;
export type Language = (typeof LANGUAGES)[number];

// Per-user settings; every key is optional and falls back to the clean defaults below.
export type Config = {
  desktopInstallDismissed: boolean;
  groupAutoCleanup: boolean;
  mcpDefaults: { keys: string[]; servers: Record<string, boolean> } | null;
  defaults: Settings;
  providerDefaults: ProviderDefaults;
  language: Language;
  agentLanguage: Language;
  voice: { name: string; speed: number };
  ntfy: { topic: string; server: string } | null;
  linkRelay: string | null;
  // Tokens at which a session hands off and compacts; false turns it off, null means the default.
  handoffAt: number | false | null;
  // A big Claude session left idle hands off just before its prompt cache expires.
  idleHandoff: boolean;
  // Claude sessions get the code tool and lose Grep, Glob and foreground Bash; read when a CLI starts.
  codeMode: boolean;
  // Hooks may swap commands inside code programs; read on each program.
  codeHookRewrites: boolean;
  // The tarcs-tutor skill's prompt and ask_predict tool; read when a session starts.
  tutor: boolean;
  showReasoning: boolean;
  // The screen stays on and the machine out of sleep while any session works.
  keepAwake: boolean;
  // Claude Code's built-in You should know mod: a side agent that adds heads-up notes. It uses the plan's limits.
  youShouldKnow: boolean;
  // After each Claude reply, a cheap side call lists claims with no evidence in that turn.
  claimAutoCheck: boolean;
  claimCheckers: ClaimChecker[] | null;
  // undefined means never chosen: it runs as standard, and a later wave may suggest lite.
  perf: PerfProfile | undefined;
  // The old Agents switch (browser.agents); nothing routes by it now, each session's browser choice does.
  browserAgents: boolean;
  // Model of the browser subagent (browser.agentModel); inherit uses the session's model. Read when a CLI starts.
  browserAgentModel: BrowserAgentModel;
  // The browser choice a new session starts with (browser.default); ask shows the card on its first browser call.
  browserDefault: BrowserDefault;
  browserEngine?: 'cef' | 'chrome';
  // The voice Codex speaks in on a voice call, read at each call start; null keeps Codex's default.
  callVoice: CallVoice | null;
  recapRenderer: 'kokoro' | 'codex';
  recapVoice: CallVoice | null;
  // Where visuals are built (visual_mode tool), read at each call; ask shows the card.
  visualBuild: VisualBuild;
  // The view engine; undefined until the user picks one, so the launcher shows the chooser.
  openMode?: OpenMode;
  // The user unticked "Remember my choice": the launcher asks again at every start.
  askEngine: boolean;
};

export const BROWSER_AGENT_MODELS = ['sonnet', 'haiku', 'inherit'] as const;
export type BrowserAgentModel = (typeof BROWSER_AGENT_MODELS)[number];

// The Kokoro voice used when the config names none.
const VOICES: Record<Language, string> = { en: 'af_heart', 'pt-BR': 'pf_dora' };

const DEFAULTS: Omit<Config, 'voice'> & { voice: { speed: number } } = {
  desktopInstallDismissed: false,
  groupAutoCleanup: true,
  mcpDefaults: null,
  defaults: { mode: 'default', model: 'claude-sonnet-5-5', effort: 'high' },
  providerDefaults: {
    claude: { mode: 'default', model: 'claude-sonnet-5-5', effort: 'high' },
    codex: { mode: 'default', model: '', effort: 'high' },
    opencode: { mode: 'default', model: OPENCODE_DEFAULT, effort: 'high' },
  },
  language: 'en',
  agentLanguage: 'en',
  voice: { speed: 1 },
  ntfy: null,
  linkRelay: null,
  handoffAt: null,
  idleHandoff: true,
  codeMode: false,
  codeHookRewrites: true,
  tutor: true,
  showReasoning: true,
  keepAwake: true,
  youShouldKnow: true,
  claimAutoCheck: false,
  claimCheckers: null,
  perf: undefined,
  browserAgents: false,
  browserAgentModel: 'sonnet',
  browserDefault: 'ask',
  callVoice: null,
  recapRenderer: 'kokoro',
  recapVoice: null,
  visualBuild: 'ask',
  askEngine: false,
};

export const CONFIG_PATH = process.env.CW_CONFIG || join(process.env.XDG_CONFIG_HOME || join(homedir(), '.config'), 'tarcsweb/config.json');

// Everything the server stores. An install from before the rename keeps its old dir, so saved image links still resolve.
export const CACHE_DIR = process.env.CW_CACHE || (() => {
  const dir = join(process.env.XDG_CACHE_HOME || join(homedir(), '.cache'), 'tarcsweb');
  const legacy = join(homedir(), '.cache/claude-web');
  // The legacy dir wins even when the new one exists: install.sh creates it for the client build.
  return existsSync(legacy) ? legacy : dir;
})();

export type Raw = Record<string, unknown>;

export function parseLinkRelay(value: unknown): string | null {
  if (typeof value !== 'string' || value.length > 2048) return null;
  const relay = value.trim();
  if (!/^wss?:\/\/[^/]/i.test(relay) || /[\s\\#]/.test(relay)) return null;
  const url = URL.parse(relay);
  return url?.hostname && !url.username && !url.password ? relay : null;
}

export function validClaimCheckers(value: unknown): value is ClaimChecker[] {
  if (!Array.isArray(value) || !value.length || value.length > CLAIM_CHECKERS_MAX) return false;
  const isChecker = (row: unknown): row is ClaimChecker => {
    const { provider, model } = obj(row);
    return PROVIDERS.includes(provider as ClaimChecker['provider'])
      && typeof model === 'string' && /^[a-z0-9][a-z0-9._:/\[\]-]{0,159}$/i.test(model);
  };
  return value.every(isChecker) && new Set(value.map(claimAgent)).size === value.length;
}
export const obj = (v: unknown): Raw => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Raw) : {});
const str = (v: unknown, fallback: string) => (typeof v === 'string' && v.trim() ? v.trim() : fallback);
const num = (v: unknown, fallback: number) => (typeof v === 'number' && v > 0 ? v : fallback);
const oneOf = <T extends string>(v: unknown, list: readonly T[], fallback: T) => (list.includes(v as T) ? (v as T) : fallback);

function readRaw(): Raw {
  try {
    return obj(JSON.parse(readFileSync(CONFIG_PATH, 'utf8')));
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code !== 'ENOENT') console.log(`config: ${CONFIG_PATH} is unreadable, using defaults (${(e as Error).message})`);
    return {};
  }
}

export function normalize(raw: Raw): Config {
  const d = obj(raw.defaults);
  const active = providerOf(typeof d.model === 'string' ? d.model : DEFAULTS.defaults.model);
  const saved = obj(raw.providerDefaults);
  const providerDefaults = Object.fromEntries(PROVIDERS.map((p) => {
    const v = { ...(p === active ? d : {}), ...obj(saved[p]) };
    const base = DEFAULTS.providerDefaults[p];
    const model = str(v.model, base.model);
    return [p, {
      mode: oneOf<Mode>(v.mode, MODES, base.mode),
      model: providerOf(model) === p ? model : base.model,
      effort: oneOf<Effort>(v.effort, PROVIDER_EFFORTS[p], base.effort),
      speed: p === 'codex' && v.speed === 'fast' ? 'fast' : 'standard',
      codexAgentSpeed: v.codexAgentSpeed === 'fast' ? 'fast' : 'standard',
    }];
  })) as ProviderDefaults;
  const v = obj(raw.voice);
  const n = obj(raw.ntfy);
  const topic = str(n.topic, '');
  const language = oneOf<Language>(raw.language, LANGUAGES, DEFAULTS.language);
  const engine = obj(raw.browser).engine ?? raw.browserEngine;
  const agentLanguage = oneOf<Language>(raw.agentLanguage, LANGUAGES, language);
  return {
    groupAutoCleanup: raw.groupAutoCleanup !== false,
    desktopInstallDismissed: raw.desktopInstallDismissed === true,
    mcpDefaults: Array.isArray(obj(raw.mcpDefaults).keys) ? {
      keys: (obj(raw.mcpDefaults).keys as unknown[]).filter((k): k is string => typeof k === 'string').slice(0, 50),
      servers: Object.fromEntries(Object.entries(obj(obj(raw.mcpDefaults).servers)).filter(([, v]) => typeof v === 'boolean').slice(0, 200)) as Record<string, boolean>,
    } : null,
    defaults: providerDefaults[active],
    providerDefaults,
    language,
    agentLanguage,
    voice: { name: str(v.name, VOICES[agentLanguage]), speed: num(v.speed, DEFAULTS.voice.speed) },
    ntfy: topic ? { topic, server: str(n.server, 'https://ntfy.sh').replace(/\/+$/, '') } : null,
    linkRelay: parseLinkRelay(raw.linkRelay),
    handoffAt: raw.handoffAt === false ? false : typeof raw.handoffAt === 'number' && raw.handoffAt > 0 ? raw.handoffAt : null,
    idleHandoff: raw.idleHandoff !== false,
    codeMode: raw.codeMode === true,
    codeHookRewrites: raw.codeHookRewrites !== false,
    tutor: raw.tutor !== false,
    showReasoning: raw.showReasoning !== false,
    keepAwake: raw.keepAwake !== false,
    youShouldKnow: raw.youShouldKnow !== false,
    claimAutoCheck: typeof raw.claimAutoCheck === 'boolean' ? raw.claimAutoCheck : raw.claimCheck === true,
    claimCheckers: validClaimCheckers(raw.claimCheckers) ? raw.claimCheckers : DEFAULTS.claimCheckers,
    perf: PERF_PROFILES.includes(raw.perf as never) ? (raw.perf as PerfProfile) : undefined,
    browserAgents: obj(raw.browser).agents === true,
    browserEngine: engine === 'cef' || engine === 'chrome' ? engine : undefined,
    browserAgentModel: oneOf<BrowserAgentModel>(obj(raw.browser).agentModel, BROWSER_AGENT_MODELS, DEFAULTS.browserAgentModel),
    browserDefault: oneOf<BrowserDefault>(obj(raw.browser).default, BROWSER_DEFAULTS, DEFAULTS.browserDefault),
    // Codex checks the name at call start; any listed voice is saved, so only its shape is checked here.
    callVoice: typeof raw.callVoice === 'string' && VOICE_NAME.test(raw.callVoice) ? raw.callVoice : DEFAULTS.callVoice,
    recapRenderer: raw.recapRenderer === 'codex' ? 'codex' : 'kokoro',
    recapVoice: typeof raw.recapVoice === 'string' && VOICE_NAME.test(raw.recapVoice) ? raw.recapVoice : null,
    visualBuild: oneOf<VisualBuild>(raw.visualBuild, VISUAL_BUILDS, DEFAULTS.visualBuild),
    openMode: OPEN_MODES.includes(raw.openMode as OpenMode) ? (raw.openMode as OpenMode) : undefined,
    askEngine: raw.askEngine === true,
  };
}

// The file as read, unknown keys included, so a settings write can merge into it.
export const rawConfig: { value: Raw } = { value: readRaw() };

// Read at boot; the settings screen updates it in place, but values copied at boot (voice) wait for a restart.
export const config = normalize(rawConfig.value);
export const linkRelayOverride = parseLinkRelay(process.env.CW_LINK_RELAY);
export const configuredLinkRelay = () => linkRelayOverride ?? config.linkRelay;

// An explicit interface choice still counts for configs that predate agentLanguage.
export const pickedLanguage = () =>
  rawConfig.value.agentLanguage === config.agentLanguage || rawConfig.value.language === config.language ? config.agentLanguage : undefined;

// Interface strings outside the translation catalog.
export const t = <T>(by: Record<Language, T>): T => by[config.language];

// Options a Claude Code mod keeps under pluginConfigs in ~/.claude/settings.json.
export function modOptions(prefix: string): Raw {
  try {
    const s = obj(JSON.parse(readFileSync(join(homedir(), '.claude/settings.json'), 'utf8')));
    const entry = Object.entries(obj(s.pluginConfigs)).find(([k]) => k.startsWith(prefix));
    return obj(obj(entry?.[1]).options);
  } catch {
    return {};
  }
}

// The context-handoff mod's own threshold, used when the config sets none.
const MOD_HANDOFF_AT = Number(modOptions('context-handoff').threshold_tokens) || 0;
export const DEFAULT_HANDOFF_AT = 350_000;

// Read live, so a change in Settings applies at the next turn end; null means off.
export function handoffAt(): number | null {
  const env = Number(process.env.CW_HANDOFF_AT);
  if (env > 0) return env;
  if (config.handoffAt === false) return null;
  return config.handoffAt || MOD_HANDOFF_AT || DEFAULT_HANDOFF_AT;
}
