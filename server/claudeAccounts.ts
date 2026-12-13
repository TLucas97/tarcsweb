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

export async function outsideAccountPath(id: string, sessionCwd: string, cwd: string, tool: string, input: Record<string, unknown>, sessionId?: string, transcriptId?: string) {
  // Main only asks before it reaches other accounts' folders (their sign-ins and transcripts).
  const mainOnly = id === 'main';
  if (!accounts.length || !mainOnly && !claudeAccount(id).stayInside) return null;
  const guardOwner = (folder: string) => accountForFolder(folder).catch(() => match(folder) ?? main);

  const paths: { raw: string; from: string }[] = [];
  if (tool === 'Bash' && typeof input.command === 'string') {
    const { command } = input;
    const separator = /^(?:&&|[;&|\n])$/;
    // Quoted and bare parts join into one word, as in ~/"My folder" or 'dir'/sub.
    const tokens = command.match(/(?:"[^"]*"|'[^']*'|\\[^]|[^\s;<>&|\\"'])+|&&|[;<>&|\n]/g) ?? [];
    const word = (token: string) => token.replace(/"([^"]*)"|'([^']*)'|\\\n|\\([^])/g, (_, dq?: string, sq?: string, esc?: string) => dq ?? sq ?? esc ?? '');
    // A subshell or heredoc hides where a cd applies, so every path then resolves from the start folder.
    const follow = !/<<|[(`][^)]*\bcd\b/.test(command);
    let from = cwd;
    // The folder of `git -C folder`, until that command ends.
    let gitFrom: string | null = null;
    let moves = false;
    const enter = async (w: string, fallback: string) => {
      const target = w.replace(/^~(?=\/|$)/, homedir());
      return /^-|[$`*?"]/.test(target) ? fallback : physical((isAbsolute(target) ? target : from + sep + target) + sep + '.').catch(() => fallback);
    };
    for (const [i, token] of tokens.entries()) {
      if (separator.test(token) || token === '<' || token === '>') gitFrom = null;
      const w = word(token).replace(/^--[\w-]+=/, '');
      if (w === '.' || w === '..' || /^(?:\$TMPDIR|\$\{TMPDIR\})$/.test(w) || w.startsWith('~') || w.includes('/') && !w.includes('://')) paths.push({ raw: w, from: gitFrom ?? from });
      const starts = (at: number) => at === 0 || separator.test(tokens[at - 1]);
      if (follow && i > 0 && tokens[i - 1] === 'cd' && starts(i - 1) && /^(?:&&|[;\n])$/.test(tokens[i + 1] ?? '')) {
        moves = true;
        from = await enter(w, cwd);
      } else if (/^(?:pushd|popd)$/.test(token) && starts(i)) from = cwd;
      else if (tokens[i - 1] === '-C' && tokens[i - 2] === 'git' && starts(i - 2) && !/[`(]/.test(command)) gitFrom = await enter(w, from);
    }
    // readOnlyPaths reads one simple command and cuts a word at an escaped space; the loop above already took the whole word.
    if (!moves && !tokens.some(t => separator.test(t))) for (const raw of readOnlyPaths(command)?.paths ?? []) if (!raw.endsWith('\\')) paths.push({ raw, from: cwd });
  } else {
    const path = input.file_path ?? input.notebook_path ?? input.path;
    const base = typeof path === 'string' && path ? path : cwd;
    paths.push({ raw: base, from: cwd });
    if (tool === 'Glob' && typeof input.pattern === 'string') {
      const pattern = input.pattern;
      if (isAbsolute(pattern) || pattern.startsWith('~')) paths.push({ raw: pattern, from: cwd });
      else if (pattern.includes('/')) paths.push({ raw: base + sep + pattern, from: cwd });
    }
  }
  const ownConfig = accountEnv(id).CLAUDE_CONFIG_DIR || join(homedir(), '.claude');
  const personal = accountEnv('main').CLAUDE_CONFIG_DIR || join(homedir(), '.claude');
  const skills = [join(personal, 'skills'), join(homedir(), '.agents/skills')];
  const guarded = [homedir(), '/home', '/root', '/mnt', '/media', '/run/media'];
  const allowed = [ownConfig, tmpdir(), ...['.cargo', '.rustup', '.nvm', '.npm', '.local/share/pnpm', '.local/bin', '.cache', '.gradle', '.android', 'Android'].map(p => join(homedir(), p))];
  const sharedSkills = claudeAccount(id).sharing.skills;
  next: for (const { raw, from } of paths) {
    const expanded = raw.replace(/^(?:\w+=)?(?:~|\$HOME|\$\{HOME\})(?=\/|$)/, homedir()).replace(/^\$(?:TMPDIR|\{TMPDIR\})(?=\/|$)/, tmpdir());
    const absolute = isAbsolute(expanded) ? expanded : from + sep + expanded;
    let parent = absolute;
    let suffix = '';
    let actual: string;
    for (;;) {
      try {
        actual = join(await physical(parent), suffix);
        break;
      } catch (err) {
        // Shell words that only look like paths also fail with ENOTDIR or ENAMETOOLONG.
        const unsure = !['ENOENT', 'ENOTDIR', 'ENAMETOOLONG'].includes((err as NodeJS.ErrnoException).code ?? '') || dirname(parent) === parent
          || (await lstat(parent).catch(() => undefined))?.isSymbolicLink();
        if (!unsure) {
          suffix = join(parent.slice(dirname(parent).length).replace(/^[/\\]/, ''), suffix);
          parent = dirname(parent);
        } else if (mainOnly && !(join(absolute) + sep).startsWith(root + sep)) continue next;
        else return raw;
      }
    }
    const under = (dir: string) => actual === dir || actual.startsWith(dir + sep);
    if (mainOnly) {
      // A glob asks when the folder before its first wildcard holds the accounts folder.
      const wild = actual.search(/[*?[{]/);
      const base = wild < 0 ? null : dirname(actual.slice(0, wild) + 'x');
      const holds = (dir: string | null) => !!dir && (root + sep).startsWith(dir === sep ? sep : dir + sep);
      // So does a recursive search or copy started above it.
      const deep = tool === 'Grep' || tool === 'Bash' && typeof input.command === 'string' && /(?:^|[\s;|&(])(?:rg|find|tar|zip|rsync|grep\s+-\w*[rR]|cp\s+-\w*[rRa])\b/.test(input.command);
      if (under(root) || holds(base) || deep && holds(actual)) return raw;
      continue;
    }
    const temp = tmpdir();
    const projects = join(temp, 'claude-' + process.getuid?.());
    const handoffs = join(temp, 'claude-handoffs');
    // A glob in the temp folder asks only when it can match Claude's own folders there.
    const first = relative(temp, actual).split(sep)[0];
    const reaches = (name: string) => new RegExp('^' + first.replace(/[.+^$()|\\]/g, '\\$&').replace(/\[[^\]]*\]?|\?/g, '.').replace(/\*|\{[^}]*\}?|\]|\}/g, '.*') + '$').test(name);
    if (actual === temp || actual.startsWith(temp + sep) && /[*?\[]/.test(first) && [projects, handoffs].some(p => reaches(relative(temp, p)))) return raw;
    if (under(handoffs) && ![sessionId, transcriptId].some(s => s && relative(handoffs, actual).startsWith('handoff-' + s.slice(0, 8) + '-') && /^handoff-[\w-]+-[\dT-]+Z\.md$/.test(relative(handoffs, actual)))) return raw;
    // Loose files at the top of Claude's temp folder, such as a commit message, belong to no project.
    const loose = dirname(actual) === projects && !(await stat(actual).catch(() => undefined))?.isDirectory();
    if (under(projects) && !loose) {
      const project = (folder: string) => join(projects, folder.replace(/[^a-zA-Z0-9]/g, '-'));
      // Any session in this account's folders works on its projects, a paired controller included.
      if (![sessionId, transcriptId].some(s => s && under(join(project(sessionCwd), s))) && !claudeAccount(id).folders.some(f => under(project(f)))) return raw;
    }
    if (!guarded.some(under)) continue;
    const directory = (await stat(parent)).isDirectory() ? await physical(parent) : dirname(await physical(parent));
    const owner = (await guardOwner(directory)).id;

    // The browser tools hand the session these file names.
    if (dirname(actual) === join(CACHE_DIR, 'browser/playwright-output') && !/[*?\[{]/.test(actual)) continue;
    if (under(root) && !under(ownConfig) || under(CACHE_DIR)) return raw;
    if (owner !== id && owner !== 'main') return raw;
    // A shared skill may be a link to its real folder elsewhere.
    if (sharedSkills && (skills.some(under) || !raw.includes('..') && skills.some(s => join(absolute).startsWith(s + sep)))) continue;
    if (actual === join(homedir(), '.codex/models_cache.json')) continue;
    if (under(personal) || actual === join(homedir(), '.claude.json')) return raw;
    if (allowed.some(under)) continue;
    if (owner !== id) return raw;
  }
  return null;
}

export function accountToolHooks(id: string, cwd: string, ask: CanUseTool, arm = false, sessionId?: string): HookCallbackMatcher[] {
  if (!accounts.length && !arm) return [];
  return [{ matcher: '^(Read|Edit|MultiEdit|Write|NotebookEdit|Glob|Grep|Bash)$', onFailure: 'block', timeout: 600, hooks: [
    async (hook, toolUseID, { signal }) => {
      if (hook.hook_event_name !== 'PreToolUse') return {};
      if (id !== 'main' && hook.tool_name === 'Bash' && nestedClaude((hook.tool_input as Record<string, unknown>).command)) return { hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'deny', permissionDecisionReason: tr('Start Claude from this account’s session instead of the terminal.') } };
      const input = hook.tool_input as Record<string, unknown>;
      const path = await outsideAccountPath(id, cwd, hook.cwd, hook.tool_name, input, sessionId, hook.session_id);
      if (!path) return {};
      const title = tr('Outside account folders: {path}', { path });
      const reply = await ask(hook.tool_name, input, { signal, requestId: randomUUID(), toolUseID: toolUseID ?? randomUUID(), agentID: hook.agent_id, title });
      return reply?.behavior === 'allow' ? {} : { hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'deny', permissionDecisionReason: reply?.message ?? title } };
    },
  ] }];
}
