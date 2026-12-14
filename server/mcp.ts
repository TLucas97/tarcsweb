import { readFileSync, readdirSync, statSync } from 'node:fs';
import { mkdir, readFile, readdir, stat, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { McpServerConfig } from '@anthropic-ai/claude-agent-sdk';
import { browser } from './browser.ts';
import { CACHE_DIR } from './config.ts';
import { claudeAccount } from './claudeAccounts.ts';
import type { BrowserTool, McpGroup } from './protocol.ts';

// The optional server sets `cc <name>` loads, one JSON file each.
const DIR = join(homedir(), '.claude/mcp');
const SAVED = join(CACHE_DIR, 'mcp.json');
const TTL_MS = 10_000;

type Pack = { key: string; servers: Record<string, McpServerConfig> };

function packOfFile(name: string, text: string): Pack[] {
  try {
    const servers = JSON.parse(text).mcpServers;
    return servers && typeof servers === 'object' ? [{ key: name.slice(0, -5), servers }] : [];
  } catch {
    return [];
  }
}

const names = (all: string[]) => all.filter((f) => f.endsWith('.json')).sort();

// Read once at boot; afterwards a background check re-reads only when a file's mtime changed.
let packs: Pack[] = [];
let stamp = '';
try {
  const files = names(readdirSync(DIR));
  stamp = files.map((f) => `${f}:${statSync(join(DIR, f)).mtimeMs}`).join('|');
  packs = files.flatMap((f) => packOfFile(f, readFileSync(join(DIR, f), 'utf8')));
} catch {}
let checkedAt = Date.now();
let checking = false;

async function recheck() {
  checking = true;
  try {
    const files = names(await readdir(DIR));
    const times = await Promise.all(files.map((f) => stat(join(DIR, f)).then((s) => s.mtimeMs, () => 0)));
    const next = files.map((f, i) => `${f}:${times[i]}`).join('|');
    if (next !== stamp) {
      const texts = await Promise.all(files.map((f) => readFile(join(DIR, f), 'utf8').catch(() => '')));
      packs = files.flatMap((f, i) => packOfFile(f, texts[i]));
      stamp = next;
    }
  } catch {
    packs = [];
    stamp = '';
  } finally {
    checkedAt = Date.now();
    checking = false;
  }
}

// Built-in packs that drive the Browser panel's Chrome over its DevTools port, by pack key and by server name.
export const PANEL_PACKS = { playwright: 'playwright (panel)', devtools: 'devtools (panel)' } as const;
export const PANEL_SERVERS = { playwright: 'panel-playwright', devtools: 'panel-devtools' } as const;
const PLAYWRIGHT_OUT = join(CACHE_DIR, 'browser', 'playwright-output');
// Per call, in ms. DevTools gets more room for Lighthouse runs and performance traces.
export const PANEL_TIMEOUT = { playwright: 150_000, devtools: 300_000 } as const;

// McpMenu replaces its array on every edit. Keep the session with that exact menu, even for identical packs.
const owners = new WeakMap<string[], string>();
export function bindPanelSession(keys: string[], id: string) {
  owners.set(keys, id);
}

function panelPacks(port: number, session = ''): Pack[] {
  const url = `http://127.0.0.1:${port}`;
  const command = process.execPath;
  const prefix = [join(import.meta.dirname, '../desktop/browser-host/adapter.mjs')];
  const env = {
    CW_PANEL_URL: `ws://127.0.0.1:${Number(process.env.CW_PORT) || 24817}/ws/browser`,
    CW_PANEL_ORIGIN: (process.env.CW_ORIGINS ?? 'http://localhost:24816').split(',')[0].trim(),
    CW_PANEL_KEY: browser.adapterKey, CW_PANEL_SESSION: session,
  };
  // The CLI's default MCP timeout is hours; a hung page (evaluate, resize) would freeze the turn without a word.
  return [
    { key: PANEL_PACKS.playwright, servers: { [PANEL_SERVERS.playwright]: { type: 'stdio', command, env, args: [...prefix, '@playwright/mcp@latest', '--cdp-endpoint', url, '--caps', 'vision,devtools', '--output-dir', PLAYWRIGHT_OUT], timeout: PANEL_TIMEOUT.playwright } } },
    { key: PANEL_PACKS.devtools, servers: { [PANEL_SERVERS.devtools]: { type: 'stdio', command, env, args: [...prefix, 'chrome-devtools-mcp@latest', '--browserUrl', url, '--no-usage-statistics', '--no-performance-crux'], timeout: PANEL_TIMEOUT.devtools } } },
  ];
}

export type PanelTool = 'playwright' | 'devtools';
// The MCP packages the panel's own servers run, so the panel can stand in for any server that runs one.
const PANEL_PACKAGES: [RegExp, PanelTool][] = [[/^(@playwright\/mcp|mcp-server-playwright)(@|$)/, 'playwright'], [/^chrome-devtools-mcp(@|$)/, 'devtools']];

// Told by the package a stdio definition runs, never by its name: react-devtools or a test runner is not a browser.
// A url server, or one started through a wrapper (docker, a script, node on a path), has no package to tell, so it is null.
export function browserOf(def: unknown): PanelTool | null {
  const { command, args } = (def ?? {}) as { command?: unknown; args?: unknown };
  const words = [typeof command === 'string' ? basename(command) : '', ...(Array.isArray(args) ? args : [])].filter((w): w is string => typeof w === 'string');
  return PANEL_PACKAGES.find(([re]) => words.some((w) => re.test(w)))?.[1] ?? null;
}

// Every MCP call passes the browser hooks, since the user's own browser servers can have any name.
export const BROWSER_TOOLS = '^mcp__';
// The browser layer a tool call belongs to, for routing and the panel's badges. cwd adds that folder's config-file servers;
// live, the running CLI's own classification, covers the rest (plugins), keyed by the server part of the tool name.
export function browserToolOf(name: string, cwd?: string, live?: Record<string, PanelTool>): BrowserTool | null {
  if (name.startsWith('mcp__claude-in-chrome__')) return 'claude';
  if (name.startsWith(`mcp__${PANEL_SERVERS.playwright}__`)) return 'playwright';
  if (name.startsWith(`mcp__${PANEL_SERVERS.devtools}__`)) return 'devtools';
  const server = /^mcp__(.+?)__/.exec(name)?.[1];
  if (!server) return null;
  const pack = packs.find((p) => server in p.servers);
  return pack ? browserOf(pack.servers[server]) : configBrowser(server, cwd) ?? live?.[server] ?? null;
}

// The server part of its tools' names, as the CLI writes it: plugin:foo:bar becomes plugin_foo_bar.
export const toolServerOf = (server: string) => server.replace(/[^a-zA-Z0-9_-]/g, '_');

let all: { files: Pack[]; port: number; packs: Pack[] } | null = null;

// Called on every roster build, so it never touches the disk itself.
export function mcpPacks(): Pack[] {
  if (!checking && Date.now() - checkedAt > TTL_MS) void recheck();
  const port = browser.devtoolsPort;
  if (all?.files !== packs || all.port !== port) all = { files: packs, port, packs: [...packs, ...panelPacks(port)] };
  return all.packs;
}

export const isPanelPack = (key: string) => key === PANEL_PACKS.playwright || key === PANEL_PACKS.devtools;

// A pack's Playwright or DevTools server is swapped for the panel's, so it never opens a Chrome window of its own.
export function serversFor(keys: string[], accountId = 'main'): Record<string, McpServerConfig> {
  if (accountId !== 'main' && !claudeAccount(accountId).sharing.mcp) return {};
  const servers: Record<string, McpServerConfig> = Object.assign({}, ...mcpPacks().filter((p) => keys.includes(p.key)).map((p) => p.servers));
  if (accountId !== 'main') {
    const path = join(process.env.CLAUDE_CONFIG_DIR || homedir(), '.claude.json');
    try {
      const descriptors = JSON.parse(readFileSync(path, 'utf8')).mcpServers;
      for (const [name, descriptor] of Object.entries(descriptors ?? {})) {
        if (['app', 'agents-panel', '__proto__', 'constructor', 'prototype'].includes(name) || !descriptor || typeof descriptor !== 'object') continue;
        if (!Object.hasOwn(servers, name)) servers[name] = descriptor as McpServerConfig;
      }
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error;
    }
  }
  const panel = Object.assign({}, ...panelPacks(browser.devtoolsPort, owners.get(keys)).map((p) => p.servers));
  for (const [name, def] of Object.entries(servers)) {
    const tool = browserOf(def);
    if (tool) servers[name] = panel[PANEL_SERVERS[tool]];
    else if (process.platform === 'win32' && 'command' in def && /^npx(?:\.cmd)?$/i.test(def.command)) {
      servers[name] = { ...def, command: 'cmd', args: ['/c', 'npx', ...(def.args ?? [])] };
    }
  }
  return servers;
}

// The servers these packs run on the panel's Chrome: the panel packs, plus any pack's Playwright or DevTools server.
export const panelServersFor = (keys: string[]) => Object.entries(serversFor(keys)).filter(([, def]) => browserOf(def));

// Server name to the pack that brings it, for status and errors.
export function packOf(server: string) {
  return mcpPacks().find((p) => server in p.servers)?.key ?? null;
}

// Per session, the packs it turned on; read once at boot, newest last, capped at SAVED_MAX.
const SAVED_MAX = 500;
let saved: Record<string, string[]> = {};
try {
  saved = JSON.parse(readFileSync(SAVED, 'utf8')) ?? {};
} catch {}

// Drops the oldest entries past max; keys keep insertion order, and a save re-inserts its own.
function capOldest(o: Record<string, unknown>, max: number) {
  const keys = Object.keys(o);
  for (const k of keys.slice(0, Math.max(0, keys.length - max))) delete o[k];
}

export const savedMcp = (sessionId: string) => [...(saved[sessionId] ?? [])];

export function saveMcp(sessionId: string, keys: string[]) {
  bindPanelSession(keys, sessionId);
  if (!keys.length && !(sessionId in saved)) return;
  delete saved[sessionId];
  if (keys.length) saved[sessionId] = [...keys];
  capOldest(saved, SAVED_MAX);
  writeQueued(SAVED, saved);
}

// A deleted session's pack and server choices go with it.
export function forgetMcp(ids: string[]) {
  const packs = ids.filter((id) => id in saved);
  const servers = ids.filter((id) => id in choices);
  for (const id of packs) delete saved[id];
  for (const id of servers) delete choices[id];
  if (packs.length) writeQueued(SAVED, saved);
  if (servers.length) writeQueued(CHOICES, choices);
}

// The mods every CLI of this app loads; the menu shows them read-only.
export const MODS = ['visual', 'replay', 'agents-panel'];
// Where a mod lives; the CLI loads it from here and Codex tabs run its helper from here.
export const modDir = (name: string) => fileURLToPath(new URL(`../mods/${name}`, import.meta.url));

// Settings-loaded servers start on unless the session turned them off; a default-off list would plug in here.
export const defaultOn = (_name: string) => true;

const byName = (name: string): McpGroup => (name.startsWith('claude.ai ') ? 'claudeai' : name.startsWith('plugin:') ? 'plugin' : 'other');

// Trusts the CLI's source over the name; a server it did not report goes by its name.
export function groupOf(name: string, source?: string): McpGroup {
  if (source === 'sdk' || (source === 'plugin' && MODS.includes(name))) return 'builtin';
  if (packOf(name)) return 'pack';
  if (source === 'user') return 'user';
  if (source === 'project' || source === 'local') return 'project';
  if (source === 'claudeai' || source === 'plugin') return source;
  return byName(name);
}

// Claude Code's own config: user servers, plus per folder the local-scope servers and the ones /mcp switched off.
const CLAUDE_JSON = join(process.env.CLAUDE_CONFIG_DIR || homedir(), '.claude.json');
// browsers: the servers whose definition runs a panel package, by name.
type Browsers = Record<string, PanelTool>;
type FolderCfg = { local: string[]; disabled: string[]; browsers: Browsers };
let claudeJson: { user: string[]; browsers: Browsers; projects: Record<string, FolderCfg> } = { user: [], browsers: {}, projects: {} };
let claudeStamp = 0;
let claudeAt = 0;
let claudeLoad: Promise<void> | null = null;

const keysOf = (v: unknown) => (v && typeof v === 'object' && !Array.isArray(v) ? Object.keys(v) : []);
const strings = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []);
const browsersOf = (v: unknown): Browsers =>
  Object.fromEntries(keysOf(v).flatMap((n) => {
    const tool = browserOf((v as Record<string, unknown>)[n]);
    return tool ? [[n, tool]] : [];
  }));

// A config-file server that runs a panel package, from the last catalog read; local scope wins, as in Claude Code.
function configBrowser(server: string, cwd?: string): PanelTool | null {
  const scopes: (Browsers | undefined)[] = cwd ? [claudeJson.projects[cwd]?.browsers, folderJson.get(cwd)?.browsers, claudeJson.browsers] : [claudeJson.browsers];
  return scopes.find((s) => s && server in s)?.[server] ?? null;
}

async function loadClaudeJson() {
  try {
    const { mtimeMs } = await stat(CLAUDE_JSON);
    if (mtimeMs === claudeStamp) return;
    const raw = JSON.parse(await readFile(CLAUDE_JSON, 'utf8'));
    const projects: Record<string, FolderCfg> = {};
    for (const [path, p] of Object.entries((raw.projects ?? {}) as Record<string, { mcpServers?: unknown; disabledMcpServers?: unknown }>)) {
      const local = keysOf(p?.mcpServers);
      const disabled = strings(p?.disabledMcpServers);
      if (local.length || disabled.length) projects[path] = { local, disabled, browsers: browsersOf(p?.mcpServers) };
    }
    claudeJson = { user: keysOf(raw.mcpServers), browsers: browsersOf(raw.mcpServers), projects };
    claudeStamp = mtimeMs;
  } catch {}
}

// The folder's .mcp.json server names, a few folders at a time.
const FOLDERS_MAX = 32;
const folderJson = new Map<string, { at: number; names: string[]; browsers: Browsers }>();

async function loadFolder(cwd: string) {
  let names: string[] = [];
  let browsers: Browsers = {};
  try {
    const servers = JSON.parse(await readFile(join(cwd, '.mcp.json'), 'utf8')).mcpServers;
    names = keysOf(servers);
    browsers = browsersOf(servers);
  } catch {}
  folderJson.delete(cwd);
  folderJson.set(cwd, { at: Date.now(), names, browsers });
  if (folderJson.size > FOLDERS_MAX) folderJson.delete(folderJson.keys().next().value!);
  return names;
}

export type Catalog = { user: string[]; project: string[]; disabled: string[] };

// What a CLI in this folder would load from config files; re-read at most every TTL_MS.
export async function catalog(cwd: string): Promise<Catalog> {
  if (Date.now() - claudeAt > TTL_MS) {
    claudeLoad ??= loadClaudeJson().finally(() => {
      claudeAt = Date.now();
      claudeLoad = null;
    });
    await claudeLoad;
  }
  const f = folderJson.get(cwd);
  const project = f && Date.now() - f.at < TTL_MS ? f.names : await loadFolder(cwd);
  const p = claudeJson.projects[cwd];
  return { user: claudeJson.user, project: [...project, ...(p?.local ?? [])], disabled: p?.disabled ?? [] };
}

let writing = Promise.resolve();
function writeQueued(path: string, data: unknown) {
  const text = JSON.stringify(data);
  writing = writing.then(() => mkdir(CACHE_DIR, { recursive: true })).then(() => writeFile(path, text)).catch((err) => console.error('saving MCP state failed', err));
}

// claude.ai connectors and plugin servers are known only once a CLI ran; the last ones seen stand in until then.
const SEEN = join(CACHE_DIR, 'mcp-seen.json');
const SEEN_MAX = 80;
let seen: Record<string, McpGroup> = {};
try {
  seen = JSON.parse(readFileSync(SEEN, 'utf8'));
} catch {}

export const seenServers = () => seen;

// hidden: servers the session turned off, which the CLI no longer reports.
export function rememberSeen(live: [string, McpGroup][], hidden: Set<string>) {
  const next: Record<string, McpGroup> = Object.fromEntries(live.slice(0, SEEN_MAX));
  for (const [n, g] of Object.entries(seen)) if (hidden.has(n) && !(n in next)) next[n] = g;
  if (JSON.stringify(next) === JSON.stringify(seen)) return;
  seen = next;
  writeQueued(SEEN, next);
}

// Per session, the settings-loaded servers whose on/off differs from defaultOn. Kept apart from SAVED so older servers still read it.
// Newest last, capped at CHOICES_MAX.
const CHOICES = join(CACHE_DIR, 'mcp-servers.json');
const CHOICES_MAX = 500;
let choices: Record<string, Record<string, boolean>> = {};
try {
  choices = JSON.parse(readFileSync(CHOICES, 'utf8')) ?? {};
} catch {}

export const savedChoices = (sessionId: string): Record<string, boolean> => ({ ...choices[sessionId] });

export function saveChoices(sessionId: string, map: Record<string, boolean>) {
  if (!Object.keys(map).length && !(sessionId in choices)) return;
  delete choices[sessionId];
  if (Object.keys(map).length) choices[sessionId] = map;
  capOldest(choices, CHOICES_MAX);
  writeQueued(CHOICES, choices);
}
