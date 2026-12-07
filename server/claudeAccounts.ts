import { execFile } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, readlinkSync, realpath as callbackRealpath, renameSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { lstat, realpath, stat } from 'node:fs/promises';
import { dirname, isAbsolute, join, relative, sep } from 'node:path';
import { promisify } from 'node:util';
import { homedir, tmpdir } from 'node:os';
import { CACHE_DIR, CONFIG_PATH } from './config.ts';
import { tr } from './i18n.ts';
import type { ClaudeAccount } from './protocol.ts';
import { readOnlyPaths } from './codeMode/readOnly.ts';
import type { CanUseTool, HookCallbackMatcher } from '@anthropic-ai/claude-agent-sdk';

const git = promisify(execFile);
const physical = promisify(callbackRealpath.native);
const defaults = { instructions: false, skills: false, agentsCommands: false, hooks: false, mcp: false };
const defaultMain: ClaudeAccount = { id: 'main', name: 'Personal', folders: [], stayInside: false, sharing: { ...defaults } };
let main = defaultMain;
const root = join(dirname(CONFIG_PATH), 'claude-accounts');
const registry = join(root, 'accounts.json');
let accounts: ClaudeAccount[];
let unreadable = false;
try {
  accounts = JSON.parse(readFileSync(registry, 'utf8'));
  if (!Array.isArray(accounts) || accounts.some(a => !a || (a.id !== 'main' && !/^[a-f0-9-]{36}$/.test(a.id)) ||
    typeof a.name !== 'string' || typeof a.stayInside !== 'boolean' || !Array.isArray(a.folders) || !a.folders.every(p => typeof p === 'string' && isAbsolute(p)) ||
    !a.sharing || Object.keys(defaults).some(k => typeof a.sharing[k as keyof typeof defaults] !== 'boolean'))) throw new Error('Invalid Claude account registry');
  const savedMain = accounts.find(a => a.id === 'main');
  if (savedMain) main = { ...savedMain, stayInside: false };
  accounts = accounts.filter(a => a.id !== 'main');
} catch (error) {
  unreadable = (error as NodeJS.ErrnoException).code !== 'ENOENT';
  accounts = [];
}

export function requireAccountRegistry() {
  if (unreadable) throw new Error(tr('Cannot read the Claude account registry. Repair it and restart before opening a new session.'));
}

function save(next: ClaudeAccount[], personal = main) {
  requireAccountRegistry();
  mkdirSync(root, { recursive: true, mode: 0o700 });
  const tmp = join(root, randomUUID() + '.tmp');
  writeFileSync(tmp, JSON.stringify(personal === defaultMain ? next : [personal, ...next]), { mode: 0o600 });
  renameSync(tmp, registry);
  accounts = next;
  main = personal;
}

export const listClaudeAccounts = () => [main, ...accounts];
export const hasClaudeAccounts = () => accounts.length > 0;
export function claudeAccount(id: string) {
  const account = id === 'main' ? main : accounts.find(a => a.id === id);
  if (!account) throw new Error(tr('Claude account unavailable.'));
  return account;
}

export async function accountFolders(paths: string[]) {
  const folders = await Promise.all(paths.map(async path => {
    const folder = await realpath(path);
    if (!(await stat(folder)).isDirectory()) throw new Error(tr('Not a folder: {input}', { input: path }));
    return folder;
  }));
  return [...new Set(folders)];
}

export function privateInstructionPaths(personal: string) {
  const files = ['projects/**', 'memory/**', '.credentials.json', '.claude.json', 'history.jsonl', 'settings.json', 'settings.local.json'];
  return [...files.map(p => join(personal, p)), join(homedir(), '.claude.json')];
}

export function createClaudeAccount(name: string, folders: string[]) {
  requireAccountRegistry();
  const id = randomUUID();
  const account = { id, name, folders, stayInside: true, sharing: { ...defaults } };
  mkdirSync(root, { recursive: true, mode: 0o700 });
  mkdirSync(join(root, id), { mode: 0o700 });
  const personal = process.env.CLAUDE_CONFIG_DIR || join(homedir(), '.claude');
  const excludes = privateInstructionPaths(personal);
  writeFileSync(join(root, id, 'settings.json'), JSON.stringify({ claudeMdExcludes: excludes }), { mode: 0o600, flag: 'wx' });
  save([...accounts, account]);
  return account;
}

function syncSharing(account: ClaudeAccount, sharing: ClaudeAccount['sharing'], undo: (() => void)[]) {
  const id = account.id;
  const personal = process.env.CLAUDE_CONFIG_DIR || join(homedir(), '.claude');
  const entries = new Map<string, keyof typeof defaults>();
  if (sharing.instructions !== account.sharing.instructions) {
    const rules = join(root, id, 'rules');
    if (lstatSync(rules, { throwIfNoEntry: false })?.isSymbolicLink()) throw new Error(tr('This account already has its own {file}.', { file: 'rules' }));
    mkdirSync(rules, { recursive: true, mode: 0o700 });
    const file = join(rules, 'tarcsweb-main.md');
    const include = '@' + join(personal, 'CLAUDE.md') + '\n';
    const write = () => writeFileSync(file, include, { flag: 'wx', mode: 0o600 });
    if (sharing.instructions) {
      write();
      undo.push(() => unlinkSync(file));
    } else if (lstatSync(file, { throwIfNoEntry: false })?.isFile() && readFileSync(file, 'utf8') === include) {
      unlinkSync(file);
      undo.push(write);
    }
  }
  for (const surface of ['skills', 'agents', 'commands'] as const) {
    const key = surface === 'skills' ? 'skills' : 'agentsCommands';
    if (!sharing[key] && !account.sharing[key]) continue;
    const destDir = join(root, id, surface);
    if (lstatSync(destDir, { throwIfNoEntry: false })?.isSymbolicLink()) throw new Error(tr('This account already has its own {file}.', { file: surface }));
    mkdirSync(destDir, { recursive: true, mode: 0o700 });
    const sourceDir = join(personal, surface);
    const names = sharing[key] && existsSync(sourceDir) ? readdirSync(sourceDir) : [];
    for (const name of [...names, ...readdirSync(destDir)]) {
      if (name.startsWith('.') || name === 'synced') continue;
      entries.set(join(surface, name), key);
    }
  }
  for (const [file, key] of entries) {
    const target = join(personal, file);
    const dest = join(root, id, file);
    const info = lstatSync(dest, { throwIfNoEntry: false });
    const link = () => symlinkSync(target, dest, file.endsWith('.md') ? 'file' : 'dir');
    if (sharing[key]) {
      if (info || !existsSync(target)) continue;
      link();
      undo.push(() => unlinkSync(dest));
    } else if (account.sharing[key] && info?.isSymbolicLink() && readlinkSync(dest) === target) {
      unlinkSync(dest);
      undo.push(link);
    }
  }
}

export function editClaudeAccount(id: string, patch: Partial<Omit<ClaudeAccount, 'id'>>) {
  const old = claudeAccount(id);
  if (old === main) {
    if (patch.sharing && Object.values(patch.sharing).some(Boolean)) throw new Error(tr('Choose an extra Claude account.'));
    save(accounts, { ...main, ...patch, stayInside: false });
    return;
  }
  const undo: (() => void)[] = [];
  try {
    if (patch.sharing) syncSharing(old, patch.sharing, undo);
    save(accounts.map(a => a === old ? { ...old, ...patch } : a));
  } catch (error) {
    for (const rollback of undo.reverse()) rollback();
    throw error;
  }
}

export function accountSettings(id: string) {
  if (id === 'main') return {};
  const account = claudeAccount(id);
  const { sharing } = account;
  if (sharing.skills || sharing.agentsCommands) syncSharing(account, sharing, []);
  const personal = process.env.CLAUDE_CONFIG_DIR || join(homedir(), '.claude');
  const path = join(personal, 'settings.json');
  const hooks: unknown = sharing.hooks && existsSync(path) ? JSON.parse(readFileSync(path, 'utf8')).hooks : undefined;
  const excludes = [...privateInstructionPaths(personal), join(homedir(), 'CLAUDE.md'), join(homedir(), 'CLAUDE.local.md')];
  if (!sharing.instructions) excludes.push(join(personal, '**'), join(homedir(), '.claude/**'));
  return { claudeMdExcludes: excludes, ...(hooks && typeof hooks === 'object' ? { hooks } : {}) };
}

export function removeClaudeAccount(id: string) {
  if (claudeAccount(id) === main) throw new Error(tr('Choose an extra Claude account.'));
  save(accounts.filter(a => a.id !== id));
}

const providerEnv = new Set([
  'SELF_HOSTED_RUNNER_USE_ANTHROPIC_GH',
  'AWS_ACCESS_KEY_ID', 'AWS_SECRET_ACCESS_KEY', 'AWS_SESSION_TOKEN', 'AWS_PROFILE', 'AWS_DEFAULT_PROFILE', 'AWS_CONFIG_FILE',
  'AWS_SHARED_CREDENTIALS_FILE', 'AWS_REGION', 'AWS_DEFAULT_REGION', 'AWS_ACCOUNT_ID', 'AWS_ROLE_ARN', 'AWS_ROLE_SESSION_NAME',
  'AWS_WEB_IDENTITY_TOKEN_FILE', 'AWS_EC2_METADATA_DISABLED', 'AWS_SDK_LOAD_CONFIG', 'AWS_USE_FIPS_ENDPOINT', 'AWS_USE_DUALSTACK_ENDPOINT',
  'GOOGLE_ACCOUNTS_HOST', 'GOOGLE_APPLICATION_CREDENTIALS', 'GOOGLE_CLOUD_PROJECT', 'GOOGLE_CLOUD_QUOTA_PROJECT',
  'GOOGLE_GHA_CREDS_PATH', 'GOOGLE_IAMCRED_HOST', 'GOOGLE_OAUTH2_HOST', 'GOOGLE_OAUTH_ACCESS_TOKEN', 'GOOGLE_STS_HOST', 'GOOGLE_TOKEN_INFO_URL',
  'GCLOUD_PROJECT', 'CLOUDSDK_CONFIG', 'CLOUDSDK_ACTIVE_CONFIG_NAME', 'CLOUDSDK_CORE_ACCOUNT', 'CLOUDSDK_CORE_PROJECT',
  'AZURE_ADDITIONALLY_ALLOWED_TENANTS', 'AZURE_AUTHORITY_HOST', 'AZURE_AUTH_LOCATION', 'AZURE_CONFIG_DIR', 'AZURE_DEVOPS_EXT_PAT',
  'AZURE_FEDERATED_TOKEN_FILE', 'AZURE_POD_IDENTITY_AUTHORITY_HOST', 'AZURE_REGIONAL_AUTHORITY_NAME', 'AZURE_IDENTITY_DISABLE_MULTITENANTAUTH',
  'AZURE_TENANT_ID', 'AZURE_TOKEN_CREDENTIALS', 'AZURE_USERNAME', 'AZURE_PASSWORD', 'IDENTITY_ENDPOINT', 'IDENTITY_HEADER',
  'IDENTITY_SERVER_THUMBPRINT', 'MSI_ENDPOINT', 'MSI_SECRET', 'IMDS_ENDPOINT',
]);

export function accountEnv(id: string): NodeJS.ProcessEnv {
  if (id === 'main') return process.env;
  claudeAccount(id);
  const env = { ...process.env };
  for (const key of Object.keys(env)) {
    if (providerEnv.has(key.toUpperCase()) || /^(?:ANTHROPIC|CLAUDE|CCR_|AWS_(?:BEARER_TOKEN_|CONTAINER_|CREDENTIAL_|ENDPOINT_URL|EC2_METADATA_SERVICE_ENDPOINT)|AZURE_CLIENT_|GOOGLE_EXTERNAL_ACCOUNT_|CLOUDSDK_AUTH_|VERTEX_REGION_)/i.test(key)) delete env[key];
  }
  env.CLAUDE_CONFIG_DIR = join(root, id);
  return env;
}

function match(folder: string) {
  let best: ClaudeAccount | undefined;
  let depth = -1;
  for (const account of listClaudeAccounts()) for (const path of account.folders) {
    const sub = relative(path, folder);
    if (path.length > depth && sub !== '..' && !sub.startsWith('..' + sep) && !isAbsolute(sub)) {
      best = account;
      depth = path.length;
    }
  }
  return best;
}

export async function accountForFolder(cwd: string) {
  requireAccountRegistry();
  if (!accounts.length) return main;
  const real = await realpath(cwd);
  const options = { cwd: real, timeout: 5000, env: { PATH: process.env.PATH, HOME: process.env.HOME, USERPROFILE: process.env.USERPROFILE, LC_ALL: 'C', SystemRoot: process.env.SystemRoot } };
  const result = await git('git', ['rev-parse', '--path-format=absolute', '--git-dir', '--git-common-dir', '--show-toplevel'], options).catch(error => {
    // No git, no repo or no work tree (a bare repo): the folder's own account. A timeout still fails, so a worktree never guesses.
    if (error.code === 128 || error.code === 'ENOENT') return null;
    throw error;
  });
  if (result) {
    const [dir, common, top] = result.stdout.trimEnd().split('\n');
    if (dir !== common) {
      const list = await git('git', ['worktree', 'list', '--porcelain', '-z'], options);
      const first = list.stdout.split('\0')[0].slice('worktree '.length);
      const source = match(join(await realpath(first), relative(await realpath(top), real)));
      return source ?? main;
    }
  }
  return match(real) ?? main;
}

export const nestedClaude = (command: unknown) => typeof command === 'string' && /(?:^|[;|&(\n]|-l?c\s+['"])\s*(?:(?:env|exec|command|nohup|sudo|npx)\s+|\w+=\S*\s+)*(?:[^\s;|&'"]*\/)?claude(?:\.exe)?(?=$|[\s;'")|&])/.test(command);

export async function outsideAccountPath(id: string, sessionCwd: string, cwd: string, tool: string, input: Record<string, unknown>) {
  if (!accounts.length || (id !== 'main' && !claudeAccount(id).stayInside)) return null;
  const guardOwner = (folder: string) => accountForFolder(folder).catch(() => match(folder) ?? main);
  if (id === 'main' && (await guardOwner(await realpath(sessionCwd))).id !== 'main') return null;
  let paths: string[];
  if (tool === 'Bash' && typeof input.command === 'string') {
    const words = input.command.match(/"[^"]*"|'[^']*'|[^\s;<>&|]+/g) ?? [];
    const literal = words.map(w => w.replace(/^['"]|['"]$/g, '').replace(/^--[\w-]+=/, ''))
      .filter(w => w === '..' || w.startsWith('~') || w.includes('/') && !w.includes('://'));
    paths = [...new Set([...literal, ...(readOnlyPaths(input.command)?.paths ?? [])])];
  } else {
    const path = input.file_path ?? input.notebook_path ?? input.path;
    paths = [typeof path === 'string' && path ? path : cwd];
    if (tool === 'Glob' && typeof input.pattern === 'string') {
      const base = paths[0];
      const pattern = input.pattern;
      if (isAbsolute(pattern) || pattern.startsWith('~')) paths.push(pattern);
      else if (pattern.includes('/')) paths.push(base + sep + pattern);
    }
  }
  const ownConfig = accountEnv(id).CLAUDE_CONFIG_DIR || join(homedir(), '.claude');
  const personal = accountEnv('main').CLAUDE_CONFIG_DIR || join(homedir(), '.claude');
  const skills = [join(personal, 'skills'), join(homedir(), '.agents/skills')];
  const guarded = [homedir(), '/home', '/root', '/mnt', '/media', '/run/media'];
  const allowed = [ownConfig, tmpdir(), ...['.cargo', '.rustup', '.nvm', '.npm', '.local/share/pnpm', '.local/bin', '.cache', '.gradle', '.android', 'Android'].map(p => join(homedir(), p))];
  const sharedSkills = id === 'main' || claudeAccount(id).sharing.skills;
  for (const raw of paths) {
    const expanded = raw.replace(/^(?:\w+=)?(?:~|\$HOME|\$\{HOME\})(?=\/|$)/, homedir());
    const absolute = isAbsolute(expanded) ? expanded : cwd + sep + expanded;
    let parent = absolute;
    let suffix = '';
    let actual: string;
    for (;;) {
      try {
        actual = join(await physical(parent), suffix);
        break;
      } catch (err) {
        // Shell words that only look like paths also fail with ENOTDIR or ENAMETOOLONG.
        if (!['ENOENT', 'ENOTDIR', 'ENAMETOOLONG'].includes((err as NodeJS.ErrnoException).code ?? '') || dirname(parent) === parent) return raw;
        if ((await lstat(parent).catch(() => undefined))?.isSymbolicLink()) return raw;
        suffix = join(parent.slice(dirname(parent).length).replace(/^[/\\]/, ''), suffix);
        parent = dirname(parent);
      }
    }
    const under = (dir: string) => actual === dir || actual.startsWith(dir + sep);
    if (!guarded.some(under)) continue;
    const directory = (await stat(parent)).isDirectory() ? await physical(parent) : dirname(await physical(parent));
    const owner = (await guardOwner(directory)).id;
    if (id === 'main') {
      if (owner !== 'main' || under(root)) return raw;
      continue;
    }
    if (under(root) && !under(ownConfig) || under(CACHE_DIR)) return raw;
    if (owner !== id && owner !== 'main') return raw;
    if (sharedSkills && skills.some(under)) continue;
    if (id !== 'main' && (under(personal) || actual === join(homedir(), '.claude.json'))) return raw;
    if (allowed.some(under)) continue;
    if (owner !== id) return raw;
  }
  return null;
}

export function accountToolHooks(id: string, cwd: string, ask: CanUseTool, arm = false): HookCallbackMatcher[] {
  if (!accounts.length && !arm) return [];
  return [{ matcher: '^(Read|Edit|MultiEdit|Write|NotebookEdit|Glob|Grep|Bash)$', onFailure: 'block', timeout: 600, hooks: [
    async (hook, toolUseID, { signal }) => {
      if (hook.hook_event_name !== 'PreToolUse') return {};
      if (id !== 'main' && hook.tool_name === 'Bash' && nestedClaude((hook.tool_input as Record<string, unknown>).command)) return { hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'deny', permissionDecisionReason: tr('Start Claude from this account’s session instead of the terminal.') } };
      const input = hook.tool_input as Record<string, unknown>;
      const path = await outsideAccountPath(id, cwd, hook.cwd, hook.tool_name, input);
      if (!path) return {};
      const title = tr('Outside account folders: {path}', { path });
      const reply = await ask(hook.tool_name, input, { signal, requestId: randomUUID(), toolUseID: toolUseID ?? randomUUID(), agentID: hook.agent_id, title });
      return reply?.behavior === 'allow' ? {} : { hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'deny', permissionDecisionReason: reply?.message ?? title } };
    },
  ] }];
}
