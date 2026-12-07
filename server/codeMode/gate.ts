import { lstat, readdir, realpath, stat } from 'node:fs/promises';
import { homedir } from 'node:os';
import { basename, dirname, join, relative, resolve, sep } from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { say } from '../modelText.ts';
import { readOnlyPaths } from './readOnly.ts';
import { inside, object, settingsFor } from './settingsFiles.ts';
import { accountEnv } from '../claudeAccounts.ts';
import type { Hook, HookEvent, Rule, Settings } from './settingsFiles.ts';
import { approveRead, failure, findRg, normalize, readTarget, resolveToolPath, runProcess, SHELL } from './tools.ts';
import type { Decision, GateContext, InnerCall, ToolOutput } from './types.ts';

type Kind = 'allow' | 'deny' | 'ask';
type Match = 'yes' | 'no' | 'unknown' | 'exclude';
// complex: something can hide a command or path from the parser ($VAR, unknown $(…), backticks, subshells, control flow).
type Shell = { commands: string[]; complex: boolean; redirects: { path: string; write: boolean }[] };
type Target = { paths: string[]; directory: boolean; unresolved: boolean; listing?: boolean };
type Facts = { shell?: Shell; target?: Target; bashPaths: Target[]; uncertainBashPaths: boolean; base?: string };
type HookResult = {
  decision?: 'allow' | 'deny' | 'ask' | 'defer';
  reason?: string;
  input?: Record<string, unknown>;
  context?: string;
  replacement?: { data: unknown };
  withhold?: boolean;
};

const cancelled = () => say('Tool call interrupted.', 'Chamada de ferramenta interrompida.');
// One fixed line, so a program's many rewritten commands add a single note.
const rewriteNote = () => say('A PreToolUse hook replaced some $ commands before they ran (see the rows the user sees), so their output may not be in the plain command\'s format. When exact output matters, use read(), grep() or glob(), or check the output before parsing it.',
  'Um hook PreToolUse trocou alguns comandos $ antes de rodarem (veja as linhas que o usuário vê), então a saída deles pode não estar no formato do comando puro. Quando a saída exata importar, use read(), grep() ou glob(), ou confira a saída antes de interpretá-la.');
const offTip = () => say('Turn Code Mode off or use the normal tool.', 'Desligue o Code Mode ou use a ferramenta normal.');
const badJson = () => say('The hook returned invalid JSON.', 'O hook devolveu um JSON inválido.');
const escapeRegex = (text: string) => text.replace(/[\\^$.*+?()[\]{}|]/g, '\\$&');

function wildcard(pattern: string, value: string) {
  return new RegExp('^' + pattern.split('*').map(escapeRegex).join('[\\s\\S]*') + '$').test(value);
}

// Substitutions whose output is a ref, hash or plain value, never a file name.
const SAFE_SUBST = /^\s*(?:git(?:\s+-C\s+(?:'[^']*'|"[^"$`]*"|[^\s'"`$()]+))?\s+(?:merge-base|describe|symbolic-ref|rev-list\s+--count|branch\s+--show-current|config\s+--get|rev-parse(?!.*--(?:show|git|absolute|path|local|shared|resolve)))|date|whoami|hostname|uname|nproc|id\s+-[ug])(?:\s+(?:[^\s`$();&|<>'"]+|'[^']*'|"[^"$`]*"))*\s*$/;

function splitShell(source: string, depth = 0): Shell {
  if (depth > 8) return { commands: [], complex: true, redirects: [] };
  const commands: string[] = [];
  const nested: string[] = [];
  const redirects: Shell['redirects'] = [];
  let quote = '';
  let chunk = '';
  let complex = false;
  let expectsCommand = false;
  for (let index = 0; index < source.length; index++) {
    const char = source[index];
    const next = source[index + 1];
    const wordStart = !chunk || /[\s(]$/.test(chunk);
    if (!quote && (index === 0 || /\s/.test(source[index - 1]))) {
      // Discarding output or merging stderr reads and writes no file, so it is left out of the analysis.
      const redirect = /^(?:[12]?>>?[ \t]*\/dev\/null|[12]>&[12])(?=[\s;&|]|$)/.exec(source.slice(index));
      if (redirect) {
        index += redirect[0].length - 1;
        continue;
      }
    }
    if (char === '\\' && quote !== "'") {
      if (next === '\n' && !quote) {
        index++;
      } else if (quote || next === '(' || next === ')') {
        // Inside double quotes an escape only keeps a character literal; `\(` is find's grouping.
        chunk += char + (next ?? '');
        index++;
      } else {
        // An escaped character at a command's start could dodge a Bash rule (`\rm`); elsewhere it is a quoted letter.
        if (!chunk.trim() || next === undefined) complex = true;
        chunk += next === "'" ? `"'"` : `'${next ?? ''}'`;
        index++;
      }
    } else if (char === quote) {
      quote = '';
      chunk += char;
    } else if (quote !== "'" && char === '$') {
      if (next === '(' && source[index + 2] === '(') {
        complex = true;
      } else if (next === '(') {
        let level = 1;
        let end = index + 2;
        for (; end < source.length && level; end++) {
          if (source[end] === '(') level++;
          else if (source[end] === ')') level--;
        }
        const inner = source.slice(index + 2, end - 1);
        if (!level && SAFE_SUBST.test(inner)) {
          nested.push(inner);
          chunk += 'SUBST';
          index = end - 1;
          continue;
        }
        complex = true;
      } else if (next !== undefined && /[\w{@*#?!$'"-]/.test(next)) {
        complex = true;
      }
      chunk += char;
    } else if (quote !== "'" && char.charCodeAt(0) === 96) {
      complex = true;
      chunk += char;
    } else if (!quote && char === '#' && wordStart) {
      // A comment runs to the end of the line.
      const end = source.indexOf('\n', index);
      index = (end < 0 ? source.length : end) - 1;
    } else if (!quote && (char === '<' || char === '>')) {
      const rest = source.slice(index);
      const dup = /^[<>]&(?:\d+|-)/.exec(rest);
      const op = /^(?:>>|>\||<>|>|<)(?![<(&])/.exec(rest);
      if (dup) {
        chunk = chunk.replace(/(^|\s)\d+$/, '$1');
        index += dup[0].length - 1;
        continue;
      }
      if (!op) {
        // Heredocs, here-strings and process substitution.
        complex = true;
        chunk += char;
        continue;
      }
      const target = /^[ \t]*('[^']*'|"[^"$`\\]*"|[^\s;&|<>()'"`$\\*?[{]+)(?=[\s;&|)]|$)/.exec(source.slice(index + op[0].length));
      if (!target) {
        complex = true;
        chunk += char;
        continue;
      }
      chunk = chunk.replace(/(^|\s)\d+$/, '$1');
      redirects.push({ path: target[1].replace(/^(['"])(.*)\1$/s, '$2'), write: op[0] !== '<' });
      index += op[0].length + target[0].length - 1;
    } else if (!quote && (char === '(' || char === ')')) {
      // Mid-word too: zsh glob qualifiers (`*(e:cmd:)`, `*(+cmd)`) and `=(cmd)` run programs.
      complex = true;
      chunk += char;
    } else if (!quote && (char === '{' || char === '}') && wordStart && (next === undefined || /[\s;&|]/.test(next))) {
      // A `{ …; }` group; braces inside a word are brace expansion or literal text.
      complex = true;
      chunk += char;
    } else if (!quote && (char === "'" || char === '"')) {
      quote = char;
      chunk += char;
    } else if (!quote && /[;&|\n]/.test(char)) {
      if (chunk.trim()) {
        commands.push(chunk.trim());
        expectsCommand = false;
      } else if (char !== '\n') {
        complex = true;
      }
      chunk = '';
      const paired = (char === '|' && (next === '|' || next === '&')) || (char === '&' && next === '&');
      if (paired) index++;
      if (paired || char === '|') expectsCommand = true;
      if (char === '&' && !paired) complex = true;
    } else {
      // Globs in arguments are expanded and checked by factsFor; one in the command name could be any program.
      if (!quote && /[*?[\]]/.test(char) && !/\s/.test(chunk.trim())) complex = true;
      chunk += char;
    }
  }
  if (chunk.trim()) commands.push(chunk.trim());
  else if (expectsCommand) complex = true;
  if (quote || commands.length === 0) complex = true;
  for (const inner of nested) commands.push(...splitShell(inner, depth + 1).commands);
  if (complex) {
    // Nested commands are only candidates for restrictive rule matching.
    for (const match of source.matchAll(/\$\(([^()]*)\)|\(([^()]*)\)|\x60([^\x60]*?)\x60/g)) {
      commands.push(...splitShell(match[1] ?? match[2] ?? match[3], depth + 1).commands);
    }
  }
  if (commands.some((command) => /^(?:if|then|elif|else|for|while|until|do|case|function)\s/.test(command))) complex = true;
  return { commands, complex, redirects };
}

const GLOB_CHARS = /[*?[]/;

// Brace expansion as bash and zsh do it: `{a,b}` and `{1..3}`; other braces stay literal. Undefined past the cap.
function braceExpand(word: string, cap = 256): string[] | undefined {
  for (let open = word.indexOf('{'); open >= 0; open = word.indexOf('{', open + 1)) {
    let level = 0;
    let close = -1;
    const commas: number[] = [];
    for (let i = open; i < word.length; i++) {
      if (word[i] === '{') level++;
      else if (word[i] === '}' && --level === 0) {
        close = i;
        break;
      } else if (word[i] === ',' && level === 1) commas.push(i);
    }
    if (close < 0) return [word];
    const body = word.slice(open + 1, close);
    let parts: string[] = [];
    if (commas.length) {
      let from = open + 1;
      for (const comma of commas) {
        parts.push(word.slice(from, comma));
        from = comma + 1;
      }
      parts.push(word.slice(from, close));
    } else {
      const range = /^(-?\d+)\.\.(-?\d+)$|^([a-zA-Z])\.\.([a-zA-Z])$/.exec(body);
      if (!range) continue;
      const [a, b] = range[1] ? [Number(range[1]), Number(range[2])] : [range[3].charCodeAt(0), range[4].charCodeAt(0)];
      if (Math.abs(b - a) > cap) return undefined;
      for (let n = a; a <= b ? n <= b : n >= b; n += a <= b ? 1 : -1) parts.push(range[1] ? String(n) : String.fromCharCode(n));
    }
    const out: string[] = [];
    for (const part of parts) {
      const more = braceExpand(word.slice(0, open) + part + word.slice(close + 1), cap);
      if (!more) return undefined;
      out.push(...more);
      if (out.length > cap) return undefined;
    }
    return out;
  }
  return [word];
}

// Every existing path a glob can expand to, dotfiles included so the check is never narrower than the shell.
async function globExpand(pattern: string, cap = 2000): Promise<string[] | undefined> {
  const parts = pattern.split('/');
  if (parts.some((part) => part === '**' || /\*\*/.test(part))) return undefined;
  let found = [parts[0] === '' ? '/' : '.'];
  for (const part of parts.slice(parts[0] === '' ? 1 : 0)) {
    if (!part) continue;
    if (!GLOB_CHARS.test(part)) {
      found = found.map((dir) => join(dir, part));
      continue;
    }
    let source = '';
    for (let i = 0; i < part.length; i++) {
      const c = part[i];
      if (c === '*') source += '[^/]*';
      else if (c === '?') source += '[^/]';
      else if (c === '[') {
        const end = part.indexOf(']', i + 2);
        if (end < 0) source += '\\[';
        else {
          source += '[' + part.slice(i + 1, end).replace(/^!/, '^').replace(/\\/g, '\\\\') + ']';
          i = end;
        }
      } else source += escapeRegex(c);
    }
    let match: RegExp;
    try {
      match = new RegExp('^' + source + '$');
    } catch {
      return undefined;
    }
    const next: string[] = [];
    for (const dir of found) {
      for (const name of await readdir(dir).catch(() => [] as string[])) if (match.test(name)) next.push(join(dir, name));
      if (next.length > cap) return undefined;
    }
    found = next;
  }
  return found;
}

// Expands brace and glob arguments of one command the way the shell will, quoting each result. Undefined when it cannot.
async function expandCommand(command: string, base: string): Promise<string | undefined> {
  const words = command.match(/(?:[^\s'"\\]+|\\.|"(?:[^"\\]|\\.)*"|'[^']*')+/g) ?? [];
  const out: string[] = [];
  for (const [index, word] of words.entries()) {
    const bare = word.replace(/'[^']*'|"(?:[^"\\]|\\.)*"|\\./g, '');
    const braced = /\{[^}]*(?:,|\.\.)[^}]*\}/.test(bare);
    if (index === 0 || word.startsWith('-') || (!GLOB_CHARS.test(bare) && !braced)) {
      out.push(word);
      continue;
    }
    if (bare !== word) return undefined;
    const variants = braced ? braceExpand(word) : [word];
    if (!variants) return undefined;
    for (const variant of variants) {
      if (!GLOB_CHARS.test(variant)) {
        out.push(`'${variant.replace(/'/g, `'\\''`)}'`);
        continue;
      }
      const hits = await globExpand(resolveToolPath(base, variant));
      if (!hits) return undefined;
      // No match: zsh fails the command and bash passes a name no file has, so nothing is read either way.
      for (const hit of hits) out.push(`'${hit.replace(/'/g, `'\\''`)}'`);
    }
  }
  return out.join(' ');
}

function shellVariants(command: string, kind: Kind) {
  const variants = [command];
  const assignments = kind === 'allow'
    ? /^(?:(?:LANG|LC_ALL|NODE_ENV|CI|TZ|TERM)=[\w./-]+\s+)+/
    : /^(?:[A-Za-z_]\w*=(?:[^ \t'"]|"[^"]*"|'[^']*')*\s+)+/;
  const wrappers = /^(?:(?:command|builtin|noglob|nohup|xargs)\s+(?!-)|time\s+(?:-p\s+)?|timeout\s+(?:--(?:foreground|preserve-status)\s+)*\d+(?:\.\d+)?[smhd]?\s+|nice\s+(?:-n\s+[+-]?\d+\s+)?(?!-)|stdbuf\s+(?:-[ioe]\S+\s+)+)/;
  for (let count = 0; count < 12; count++) {
    const stripped = command.replace(assignments, '').replace(wrappers, '').trimStart();
    if (!stripped || stripped === command) break;
    variants.push(stripped);
    command = stripped;
  }
  return variants;
}

function bashMatch(pattern: string, command: string, kind: Kind) {
  const normalized = pattern.replace(/:\*$/, ' *');
  if (kind === 'allow' && normalized.includes('*') && mentionsFind(command)) return false;
  return shellVariants(command, kind).some((variant) => {
    if (kind === 'allow' && normalized.includes('*')) {
      if (/^(?:watch|setsid|ionice|flock)(?:\s|$)/.test(variant)) return false;
    }
    return wildcard(normalized, variant) || (normalized.endsWith(' *') &&
      normalized.indexOf('*') === normalized.length - 1 && normalized.slice(0, -2) === variant);
  });
}

function mentionsFind(command: string): boolean {
  // Include quoted words and wrapper arguments whose command position is uncertain.
  return command.replace(/['"]/g, '').split(/\s+/).some((word) => basename(word) === 'find');
}

async function canonical(path: string, rejectDanglingLink = false): Promise<string | undefined> {
  let parent = path;
  while (true) {
    try {
      return resolve(await realpath(parent), relative(parent, path));
    } catch (cause) {
      if ((cause as NodeJS.ErrnoException).code !== 'ENOENT') return undefined;
      if (rejectDanglingLink && (await lstat(parent).catch(() => undefined))?.isSymbolicLink()) return undefined;
      const next = dirname(parent);
      if (next === parent) return undefined;
      parent = next;
    }
  }
}

async function targetFor(path: string, search: boolean, rejectDanglingLink = false): Promise<Target> {
  if (/^[\\/]{2}[^\\/]/.test(path)) return { paths: [path], directory: search, unresolved: true };
  const [actual, info] = await Promise.all([canonical(path, rejectDanglingLink), search ? stat(path).catch(() => undefined) : undefined]);
  return {
    paths: actual && actual !== path ? [path, actual] : [path],
    directory: search && (info?.isDirectory() ?? true),
    unresolved: actual === undefined,
  };
}

async function factsFor(call: InnerCall, cwd: string, settings: Settings): Promise<Facts> {
  const facts: Facts = { bashPaths: [], uncertainBashPaths: false };
  if (call.tool !== 'Bash') {
    const path = call.input[call.tool === 'Read' ? 'file_path' : 'path'];
    if (typeof path === 'string' || call.tool !== 'Read') {
      facts.target = await targetFor(typeof path === 'string' && path ? path : cwd, call.tool !== 'Read');
    }
    return facts;
  }
  if (typeof call.input.command !== 'string') return facts;
  facts.shell = splitShell(call.input.command);
  // `$`.cwd(dir)` sends `cd 'dir' && …`; later commands run only if the cd worked, so their paths resolve from dir.
  const leadingCd = !facts.shell.complex && facts.shell.commands.length > 1 &&
    /^\s*cd[ \t]+(?:'[^']*'|"[^"]*"|[^\s'";&|])+[ \t]*&&/.test(call.input.command) &&
    /^cd[ \t]+(?:'[^']+'|"[^"]+"|[^\s'"-][^\s'"]*)$/.exec(facts.shell.commands[0]);
  if (leadingCd) facts.base = resolveToolPath(cwd, facts.shell.commands[0].slice(2).trim().replace(/^(['"])(.*)\1$/, '$2'));
  const base = facts.base ?? cwd;
  // Later checks see the globbed names the shell will pass, so a glob can neither hide nor fake a protected path.
  for (const [index, command] of facts.shell.commands.entries()) {
    if (facts.shell.complex || (index === 0 && facts.base)) continue;
    const expanded = await expandCommand(command, base);
    if (expanded === undefined) facts.shell.complex = true;
    else facts.shell.commands[index] = expanded;
  }
  const fileRules = [...settings.rules.deny, ...settings.rules.ask].some(({ text }) => /^(?:Read|Edit)\(/.test(text.trim()));
  if (!settings.blockOutside && !fileRules) return facts;
  if (facts.shell.complex) facts.uncertainBashPaths = true;
  const candidates = new Map<string, boolean>();
  const lists = new Set<string>();
  const read = new Set<string>();
  if (facts.base) candidates.set(facts.base, false);
  for (const { path } of facts.shell.redirects) candidates.set(resolveToolPath(base, path), false);
  for (const [index, command] of facts.shell.commands.entries()) {
    if (index === 0 && facts.base) continue;
    // These run commands or open files whose names the parser never sees (`find … | xargs cat`, `sh -c '…'`).
    if (shellVariants(command, 'deny').some((variant) => /^(?:\S*\/)?(?:xargs|parallel|eval)(?:\s|$)|^(?:\S*\/)?(?:sh|bash|zsh|dash|ksh)\s+(?:-\w+\s+)*-\w*c/.test(variant)) ||
        /(?:^|\s)(?:\S*\/)?xargs\s/.test(command)) {
      facts.uncertainBashPaths = true;
    }
    const inner = shellVariants(command, 'deny').at(-1) ?? command;
    const [program, ...args] = inner.match(/(?:[^\s'"]+|"[^"]*"|'[^']*')+/g) ?? [];
    if (!program) continue;
    const name = basename(program.replace(/^(['"])(.*)\1$/, '$2'));
    const executable = process.platform === 'win32' ? name.replace(/\.exe$/i, '') : name;
    const paths = args.map((arg) => arg.replace(/'([^']*)'|"([^"]*)"/g, (_, single, double) => single ?? double));
    if (!/^(?:cat|head|tail|sed|less|more|wc|stat|ls|cd|grep|rg|find|du|tee|cp|mv|rm|rmdir|touch|mkdir|diff|sort|cut|tr|awk|file|readlink|realpath)$/.test(executable)) {
      // An unknown program may open any argument as a file, so the file rules check each one as a path.
      // Archivers and sync tools read whole folders, so a folder argument is checked for protected files inside.
      const tree = /^(?:tar|bsdtar|zip|7z|7za|rsync|scp|rclone)$/.test(executable);
      if (fileRules) {
        let options = true;
        for (const arg of paths) {
          if (arg === '--' && options) {
            options = false;
            continue;
          }
          const path = !options || !arg.startsWith('-') ? arg
            : arg.startsWith('--') ? /^--[^=]+=(.*)$/s.exec(arg)?.[1] : arg.slice(2);
          if (!path) continue;
          // `git show rev:path` prints a file from history.
          const blob = /^[^:/\s]*:(?!\/\/)(.+)$/.exec(path)?.[1];
          for (const each of blob ? [path, blob] : [path]) {
            const absolute = resolveToolPath(base, each);
            if (tree || !candidates.has(absolute)) candidates.set(absolute, tree || candidates.get(absolute) === true);
          }
        }
      }
      continue;
    }
    const search = /^(?:grep|rg|find)$/.test(executable);
    const parsed = search ? readOnlyPaths(executable + inner.slice(program.length)) : undefined;
    const operands = parsed?.paths;
    // A listing (find without -exec, rg --files) prints names only, so denied descendants stay unread.
    const reads = search && !parsed?.listsOnly;
    // A recursive copy, a move or a recursive removal touches every file under a folder argument.
    const recursive = executable === 'mv' || (/^(?:cp|rm)$/.test(executable) &&
      paths.some((arg) => /^-[^-]*[rRa]/.test(arg) || arg === '--recursive' || arg === '--archive'));
    if (facts.shell.complex || (search && !operands) || executable === 'cd') facts.uncertainBashPaths = true;
    for (const arg of operands ?? paths) {
      // Parsed operands are already paths, including names starting with '-' after `--`.
      if (!arg || (!operands && arg.startsWith('-'))) continue;
      const absolute = resolveToolPath(base, arg);
      if (search && !reads) lists.add(absolute);
      candidates.set(absolute, search || recursive || candidates.get(absolute) === true);
      if (reads) read.add(absolute);
    }
  }
  facts.bashPaths = await Promise.all([...candidates].map(async ([path, search]) => {
    const target = await targetFor(path, search);
    return lists.has(path) && !read.has(path) ? { ...target, listing: true } : target;
  }));
  return facts;
}

function pathExpression(pattern: string, kind: Kind): RegExp {
  let source = '';
  for (let i = 0; i < pattern.length; i++) {
    const char = pattern[i];
    if (char === '\\') {
      if (++i === pattern.length) throw new Error('Invalid path escape.');
      source += escapeRegex(pattern[i]);
    } else if (char === '*') {
      if (pattern.slice(i, i + 3) === '**/' && (i === 0 || pattern[i - 1] === '/')) {
        source += '(?:[^/]+/)*';
        i += 2;
      } else {
        source += '[^/]*';
      }
    } else if (char === '?') {
      source += '[^/]';
    } else if (char === '[') {
      const end = pattern.indexOf(']', i + 1);
      if (end === -1 || /[/[\\^]/.test(pattern.slice(i + 1, end))) throw new Error('Unsupported path character class.');
      source += '(?!/)[' + pattern.slice(i + 1, end).replace(/^!/, '^') + ']';
      i = end;
    } else {
      source += escapeRegex(char);
    }
  }
  return new RegExp('^(?:' + source + ')$', process.platform === 'win32' && kind !== 'allow' ? 'i' : '');
}

async function matchPath(spec: string, root: string, cwd: string, target: Target, kind: Kind, shell = false): Promise<Match> {
  if (target.unresolved) return 'unknown';
  const negative = spec.startsWith('!');
  if (negative) spec = spec.slice(1);
  const anchored = /^(?:\/|~\/)/.test(spec);
  if (negative && (anchored || kind === 'allow')) return 'no';
  const drive = process.platform === 'win32' && /^\/\/([a-z]):?\//i.exec(spec);
  const anchor = drive ? drive[1] + ':/' : spec.startsWith('//') ? resolveToolPath(cwd, '/')
    : spec.startsWith('~/') ? homedir() : spec.startsWith('/') ? root : cwd;
  const raw = (drive ? spec.slice(drive[0].length) : spec.replace(/^(?:\/\/|~\/|\/|\.\/)/, '')).replace(/(?<!\\) +$/, '');
  const pattern = raw.replace(/(?:\/\*\*|\/)$/, '');
  if (!pattern || pattern.includes('\0') || pattern.split('/').some((part) => !part || part === '..' || part === '.')) return 'unknown';
  const atAnyDepth = !anchored && !pattern.includes('/') && (!raw.endsWith('/**') || kind !== 'allow');
  let exact: RegExp;
  try {
    exact = pathExpression(atAnyDepth ? '**/' + pattern : pattern, kind);
  } catch {
    return 'unknown';
  }
  const fixed = [];
  if (!atAnyDepth) {
    for (const part of pattern.split('/')) {
      if (/[*?[\]\\]/.test(part)) break;
      fixed.push(part);
    }
  }
  const fixedPath = resolve(anchor, ...fixed);
  const realAnchor = !negative && kind !== 'allow' ? await canonical(fixedPath) : undefined;
  const matches = (path: string) => {
    const named = realAnchor && fixedPath !== realAnchor && inside(realAnchor, path)
      ? resolve(fixedPath, relative(realAnchor, path)) : path;
    if (!inside(anchor, named)) return false;
    // Rule patterns use '/', so Windows separators are converted before matching.
    const rel = relative(anchor, named).split(sep).join('/');
    if ((!raw.endsWith('/') || target.directory) && exact.test(rel)) return true;
    if (negative) return false;
    const parts = rel.split('/');
    return parts.slice(1).some((_, index) => exact.test(parts.slice(0, index + 1).join('/')));
  };
  const matched = kind === 'allow' || negative ? target.paths.every(matches) : target.paths.some(matches);
  if (matched) return negative ? 'exclude' : 'yes';
  if (shell && kind === 'deny' && target.directory && !target.listing && !negative &&
      target.paths.some((path) => inside(path, fixedPath) || inside(fixedPath, path) ||
        (realAnchor !== undefined && (inside(path, realAnchor) || inside(realAnchor, path))))) {
    // Shell searches cannot filter denied descendants, so the part of the folder the rule covers is walked for any that exist.
    const roots = new Set(target.paths.map((path) => inside(path, fixedPath) ? fixedPath
      : realAnchor !== undefined && inside(path, realAnchor) ? realAnchor : path));
    const folder = raw.endsWith('/') || raw.endsWith('/**');
    const rest = pattern.split('/').slice(fixed.length).join('/');
    const last = pattern.split('/').at(-1)!;
    for (const root of roots) {
      // rg gets a glob that is never narrower than the rule, relative to where the walk starts; JS then checks each hit.
      const glob = atAnyDepth ? '**/' + pattern + (folder ? '/**' : '')
        : root === fixedPath ? (rest ? rest + (folder ? '/**' : '') : undefined)
        : folder || last.includes('**') ? undefined : last;
      if (await deniedDescendant(root, matches, glob)) return 'yes';
    }
  }
  return 'no';
}

const WALK_MS = 3000;

// Lists files the way `grep -r` reaches them (hidden and ignored included); a slow or failed walk counts as a hit.
async function deniedDescendant(root: string, matches: (path: string) => boolean, glob?: string): Promise<boolean> {
  if (!(await stat(root).catch(() => undefined))?.isDirectory()) return false;
  const rg = await findRg();
  if (!rg) return true;
  const found = new AbortController();
  let rest = '';
  // Our rule syntax has no braces or leading negation, so both stay literal for rg.
  const filter = glob ? [process.platform === 'win32' ? '--iglob' : '--glob', glob.replace(/^!|[{}]/g, '\\$&')] : [];
  const result = await runProcess(rg, ['--no-config', '--no-follow', '--no-ignore', '--hidden', '--files', '--null', ...filter, '--', '.'], {
    cwd: root, signal: found.signal, timeout: WALK_MS, cap: 4096, async onStdout(chunk) {
      const files = (rest + chunk).split('\0');
      rest = files.pop() ?? '';
      if (files.some((file) => matches(resolve(root, file)))) found.abort();
    },
  });
  if (found.signal.aborted) return true;
  return result.timedOut || Boolean(result.error) || (result.exitCode !== 0 && result.exitCode !== 1) ||
    (rest !== '' && matches(resolve(root, rest)));
}

async function matchRule(rule: Rule, kind: Kind, call: InnerCall, facts: Facts, cwd: string): Promise<Match> {
  const text = rule.text.trim();
  const name = /^[\w*]+/.exec(text)?.[0];
  if (!name || (kind === 'allow' && name.includes('*'))) return 'no';
  const direct = wildcard(name, call.tool);
  const readSearch = kind !== 'allow' && wildcard(name, 'Read') && (call.tool === 'Glob' || call.tool === 'Grep');
  const bashFile = kind !== 'allow' && (name === 'Read' || name === 'Edit') && call.tool === 'Bash';
  if (!direct && !readSearch && !bashFile) return 'no';
  if (text === name || text === name + '(*)') {
    return (direct || (kind === 'deny' && readSearch)) && !(kind === 'allow' && facts.shell?.commands.some(mentionsFind)) ? 'yes' : 'no';
  }
  if (!text.startsWith(name + '(') || !text.endsWith(')')) return 'unknown';
  const spec = text.slice(name.length + 1, -1);
  if (!spec) return 'unknown';
  const parameter = /^([-\w]+)\s*:\s*(.+)$/.exec(spec);
  if (parameter && (call.tool !== 'Bash' || !spec.endsWith(':*') || ['command', 'timeout', 'description'].includes(parameter[1]))) {
    const [, key, pattern] = parameter;
    if (!direct || ['command', 'file_path', 'path'].includes(key)) return 'unknown';
    if (!['description', 'timeout', 'offset', 'limit', 'pattern', 'glob', 'type', 'output_mode', '-i', '-n', '-A', '-B', '-C', 'multiline', 'head_limit'].includes(key)) return 'unknown';
    return Object.hasOwn(call.input, key) && wildcard(pattern, String(call.input[key])) ? 'yes' : 'no';
  }
  if (call.tool === 'Bash' && direct && facts.shell) {
    const hit = kind === 'allow'
      ? !facts.shell.complex && !facts.shell.redirects.some((r) => r.write) && facts.shell.commands.every((command) => bashMatch(spec, command, kind))
      : facts.shell.commands.some((command) => bashMatch(spec, command, kind));
    return hit ? 'yes' : 'no';
  }
  if (bashFile) {
    for (const target of facts.bashPaths) {
      const hit = await matchPath(spec, rule.root, cwd, target, kind, true);
      if (hit !== 'no') return hit;
    }
    return 'no';
  }
  if ((name === 'Read' || (kind === 'deny' && (call.tool === 'Read' || readSearch) && wildcard(name, 'Read'))) && facts.target) {
    return matchPath(spec, rule.root, cwd, facts.target, kind);
  }
  return direct && call.tool !== 'Glob' && call.tool !== 'Grep' ? 'unknown' : 'no';
}

async function rulesFor(settings: Settings, kind: Kind, call: InnerCall, facts: Facts, cwd: string): Promise<{ match?: Rule; unknown?: Rule }> {
  if (kind === 'allow' && facts.shell && !facts.shell.complex && facts.shell.commands.length > 1) {
    const each = await Promise.all(facts.shell.commands.map((command) => rulesFor(
      settings, kind, call, { ...facts, shell: { commands: [command], complex: false, redirects: facts.shell!.redirects } }, cwd,
    )));
    return { match: each.every((result) => result.match) ? each[0].match : undefined };
  }
  const matched: Rule[] = [];
  let unknown: Rule | undefined;
  for (const rule of settings.rules[kind]) {
    const hit = await matchRule(rule, kind, call, facts, cwd);
    if (hit === 'yes') matched.push(rule);
    else if (hit === 'exclude') {
      for (let i = matched.length - 1; i >= 0; i--) {
        if (matched[i].source === rule.source && /^Read\((?!\/|~\/|\*\))/.test(matched[i].text.trim()) &&
            !matched[i].text.trim().endsWith('/**)') && !matched[i].text.trim().endsWith('/)')) matched.splice(i, 1);
      }
    } else if (hit === 'unknown') unknown ??= rule;
  }
  return { match: matched[0], unknown };
}

function hookMatches(matcher: unknown, tool: string): Match {
  if (matcher === undefined || matcher === '' || matcher === '*') return 'yes';
  if (typeof matcher !== 'string') return 'unknown';
  if (/^[A-Za-z0-9_,| -]+$/.test(matcher)) return matcher.split(/[|,]/).some((entry) => entry.trim() === tool) ? 'yes' : 'no';
  try {
    return new RegExp(matcher).test(tool) ? 'yes' : 'no';
  } catch {
    return 'unknown';
  }
}

async function runHooks(event: HookEvent, call: InnerCall, ctx: GateContext, settings: Settings, out?: ToolOutput) {
  const jobs = new Map<string, { hook: Hook; command: string; args?: string[] }>();
  const results: HookResult[] = [];
  let facts: Facts | undefined;
  for (const hook of settings.hooks[event]) {
    const match = hookMatches(hook.matcher, call.tool);
    if (match === 'no') continue;
    const { config, source } = hook;
    if (config.if !== undefined) {
      const condition = typeof config.if === 'string' ? config.if : '';
      facts ??= await factsFor(call, ctx.cwd, settings);
      const hit = condition ? await matchRule({ text: condition, root: ctx.cwd, source }, 'ask', call, facts, ctx.cwd) : 'unknown';
      if (hit === 'no' && (!facts.shell?.complex || !/^Bash\(/.test(condition))) continue;
      if (hit !== 'yes' && !(hit === 'no' && /^Bash\(/.test(condition) && facts.shell?.complex)) {
        const kind = typeof config.type === 'string' ? config.type : 'unknown';
        results.push({ decision: 'deny', withhold: event === 'PostToolUse',
          reason: say('Code Mode cannot evaluate a matching ' + kind + ' ' + event + ' hook. ', 'O Code Mode não consegue avaliar um hook ' + event + ' (' + kind + ') que se aplica. ') + offTip() });
        continue;
      }
    }
    const args = config.args;
    if (match === 'unknown' || config.type !== 'command' || typeof config.command !== 'string' ||
        (args !== undefined && (!Array.isArray(args) || args.some((arg) => typeof arg !== 'string'))) ||
        (config.shell !== undefined && config.shell !== 'bash' && args === undefined) ||
        config.asyncRewake === true || (hook.pluginRoot && JSON.stringify(config).includes('$' + '{user_config.'))) {
      const kind = typeof config.type === 'string' ? config.type : 'unknown';
      results.push({ decision: 'deny', withhold: event === 'PostToolUse',
        reason: say('Code Mode cannot run a matching ' + kind + ' ' + event + ' hook. ', 'O Code Mode não consegue rodar um hook ' + event + ' (' + kind + ') que se aplica. ') + offTip() });
      continue;
    }
    const key = JSON.stringify([source, hook.pluginRoot, config.command, args, config.shell, config.async]);
    const existing = jobs.get(key);
    if (existing?.hook.config.onFailure === 'block' && config.onFailure !== 'block') continue;
    jobs.set(key, { hook, command: config.command, args: args as string[] | undefined });
  }
  if (!jobs.size) return results;
  const payload = JSON.stringify({
    session_id: ctx.sessionId, transcript_path: ctx.transcriptPath, cwd: ctx.cwd, permission_mode: ctx.mode,
    hook_event_name: event, tool_name: call.tool, tool_input: call.input, tool_use_id: call.id,
    ...(event === 'PermissionRequest' ? { permission_suggestions: [] } : {}),
    ...(out ? { tool_response: out.data } : {}),
  }) + '\n';
  const finished = await Promise.all([...jobs.values()].map(async ({ hook, command, args }): Promise<HookResult> => {
    const env = { ...accountEnv(ctx.accountId ?? 'main'), CLAUDE_PROJECT_DIR: ctx.cwd, CLAUDE_PLUGIN_ROOT: hook.pluginRoot };
    const substitute = (text: string) => text.replace(/\$\{(CLAUDE_PROJECT_DIR|CLAUDE_PLUGIN_ROOT)\}/g,
      (placeholder, name: 'CLAUDE_PROJECT_DIR' | 'CLAUDE_PLUGIN_ROOT') => env[name] ?? placeholder);
    const timeout = typeof hook.config.timeout === 'number' && hook.config.timeout > 0
      ? Math.min(2_147_483_647, hook.config.timeout * 1000) : 600_000;
    const background = hook.config.async === true;
    // An async hook outlives the program, so only its own timeout stops it.
    const pending = runProcess(args ? substitute(command) : hook.config.shell === 'bash' ? 'bash' : 'sh',
      args ? args.map(substitute) : ['-c', command], {
        cwd: ctx.cwd, signal: background ? new AbortController().signal : ctx.signal, env, timeout,
        stdin: payload, cap: 262_144,
      });
    if (background) {
      void pending;
      return {};
    }
    const result = await pending;
    const failed = (reason: string, abnormal: boolean): HookResult => {
      if (event === 'PermissionRequest' && result.exitCode === 2) return {};
      console.warn('Code Mode ' + event + ' hook: ' + reason);
      if (event === 'PostToolUse' && abnormal) return { withhold: true };
      if (hook.config.onFailure === 'block' ||
          (event === 'PreToolUse' && abnormal && hook.config.onFailure !== 'continue')) return { decision: 'deny', reason };
      return {};
    };
    if (event === 'PostToolUse' && result.truncated) return failed(say('The hook output exceeded the size limit.', 'A saída do hook passou do limite de tamanho.'), true);
    if (result.exitCode === 2 && event !== 'PermissionRequest') {
      return { decision: 'deny', reason: result.stderr.trim() || say('A hook blocked the call.', 'Um hook bloqueou a chamada.') };
    }
    const abnormal = Boolean(result.error || result.timedOut || result.signaled ||
      result.interrupted || result.exitCode === 126 || result.exitCode === 127 || result.exitCode > 128);
    if (abnormal || (result.exitCode !== 0 && result.exitCode !== 2 && hook.config.onFailure === 'block')) {
      return failed(result.timedOut ? say('The hook did not finish.', 'O hook não terminou.') : say('The hook failed (exit ' + result.exitCode + ').', 'O hook falhou (saída ' + result.exitCode + ').'), abnormal);
    }
    const stdout = result.stdout.trim();
    const looksLikePostJson = event === 'PostToolUse' && result.exitCode === 0 &&
      (stdout.startsWith('{') || stdout.startsWith('['));
    if (!looksLikePostJson && (!stdout.startsWith('{') || !stdout.endsWith('}'))) {
      return result.exitCode === 0 || (event === 'PermissionRequest' && result.exitCode === 2)
        ? {} : failed(say('The hook exited with code ' + result.exitCode + '.', 'O hook saiu com o código ' + result.exitCode + '.'), false);
    }
    let json: Record<string, unknown> | undefined;
    try {
      const parsed: unknown = JSON.parse(stdout);
      if (looksLikePostJson && Array.isArray(parsed)) return {};
      json = object(parsed);
    } catch {
      return failed(badJson(),result.exitCode === 0);
    }
    if (!json) return failed(badJson(),result.exitCode === 0);
    const output = object(json.hookSpecificOutput);
    if (json.hookSpecificOutput !== undefined && output?.hookEventName !== event) {
      return failed(say('The hook returned an unexpected event name.', 'O hook devolveu um nome de evento inesperado.'),result.exitCode === 0);
    }
    const permission = event === 'PermissionRequest' ? object(output?.decision) : undefined;
    const decision = json.continue === false || json.decision === 'block' ? 'deny'
      : event === 'PermissionRequest' ? permission?.behavior
      : output?.permissionDecision ?? (json.decision === 'approve' ? 'allow' : undefined);
    if (decision !== undefined && !['allow', 'deny', 'ask', 'defer'].includes(String(decision))) {
      return failed(say('The hook returned an invalid permission decision.', 'O hook devolveu uma decisão de permissão inválida.'),result.exitCode === 0);
    }
    const reason = json.continue === false ? json.stopReason : permission?.message ?? output?.permissionDecisionReason ?? json.reason;
    const context = output?.additionalContext ?? json.additionalContext;
    return {
      decision: decision as HookResult['decision'],
      reason: typeof reason === 'string' ? reason : undefined,
      input: event === 'PermissionRequest' ? object(permission?.updatedInput) : object(output?.updatedInput),
      context: typeof context === 'string' ? context.slice(0, 10_000) : undefined,
      replacement: output !== undefined && Object.hasOwn(output, 'updatedToolOutput') ? { data: output.updatedToolOutput } : undefined,
    };
  }));
  return results.concat(finished);
}

async function permittedPath(settings: Settings, target: Target | undefined) {
  if (!target || target.unresolved) return false;
  const aliases = await Promise.all(settings.directories.map((path) => canonical(path)));
  return target.paths.every((path) => [...settings.directories, ...aliases]
    .some((root) => root !== undefined && inside(root, path)));
}

async function readOnlyBash(call: InnerCall, facts: Facts, cwd: string, settings: Settings): Promise<boolean> {
  const source = call.input.command;
  if (!facts.shell || facts.shell.complex || typeof source !== 'string' || /(?![ \t\n])[\s\p{Cc}]/u.test(source)) return false;
  if (!SHELL || facts.shell.redirects.some((r) => r.write)) return false;
  const paths = new Map<string, { filesOnly: boolean; reads: boolean }>();
  if (facts.base) paths.set(facts.base, { filesOnly: false, reads: false });
  for (const { path } of facts.shell.redirects) paths.set(resolveToolPath(facts.base ?? cwd, path, false), { filesOnly: true, reads: true });
  for (const [index, command] of facts.shell.commands.entries()) {
    if (index === 0 && facts.base) continue;
    const read = readOnlyPaths(command);
    if (!read) return false;
    for (const path of read.paths) {
      if (!path) return false;
      const absolute = resolveToolPath(facts.base ?? cwd, path, false);
      const seen = paths.get(absolute);
      paths.set(absolute, { filesOnly: seen?.filesOnly || read.filesOnly === true, reads: seen?.reads || !read.listsOnly });
    }
  }
  const targets = await Promise.all([...paths].map(async ([path, { filesOnly, reads }]) => {
    const target = await targetFor(path, true, true);
    if (target.unresolved || (filesOnly && !(await stat(path).catch(() => undefined))?.isFile())) return undefined;
    return reads ? target : { ...target, listing: true };
  }));
  if (!(await Promise.all(targets.map((target) => permittedPath(settings, target)))).every(Boolean)) return false;
  const scopedRules = [...settings.rules.deny, ...settings.rules.ask].some(({ text }) => /^(?:Read|Edit)\(/.test(text.trim()));
  if (!scopedRules) return true;
  const bashPaths = targets.filter((target) => target !== undefined);
  // A directory operand can reach entries that the shell path matcher cannot enumerate.
  if (bashPaths.some((target) => target.directory && !target.listing)) return false;
  for (const kind of ['deny', 'ask'] as const) {
    const restrictive = await rulesFor(settings, kind, call, { ...facts, bashPaths }, cwd);
    if (restrictive.match || restrictive.unknown) return false;
  }
  return true;
}

async function evaluate(call: InnerCall, ctx: GateContext, settings: Settings, approved?: 'user' | 'hook'): Promise<Decision> {
  const context: string[] = [];
  const deny = (message: string): Decision => ({ allow: false, message, context });
  if (ctx.signal.aborted) return deny(cancelled());
  if (call.tool === 'Bash' && settings.sandbox) {
    return deny(say('Code Mode cannot run Bash inside the Claude Code sandbox; use Bash with run_in_background or turn Code Mode off.',
      'O Code Mode não consegue rodar Bash dentro do sandbox do Claude Code; use Bash com run_in_background ou desligue o Code Mode.'));
  }
  const initial = call;
  const hooks = await runHooks('PreToolUse', call, ctx, settings);
  for (const hook of hooks) {
    if (hook.decision !== 'defer' && hook.context) context.push(hook.context);
  }
  if (ctx.signal.aborted) return deny(cancelled());
  const blocked = hooks.find((hook) => hook.decision === 'deny');
  if (blocked) return deny(blocked.reason || say('A PreToolUse hook blocked the call.', 'Um hook PreToolUse bloqueou a chamada.'));
  const deferred = hooks.find((hook) => hook.decision === 'defer');
  const asked = hooks.find((hook) => hook.decision === 'ask');
  const allowed = hooks.find((hook) => hook.decision === 'allow');
  // With rewrites off, a hook's decision on a command still counts but the command runs as the program wrote it.
  const inputOf = (hook: HookResult) => (call.tool === 'Bash' && !ctx.hookRewrites ? undefined : hook.input);
  const rewrites = hooks.flatMap((hook) => inputOf(hook) && hook.decision !== 'defer'
    ? [normalize({ ...call, input: inputOf(hook)! }, ctx.cwd)] : []);
  const preferred = asked ? inputOf(asked) : allowed ? inputOf(allowed) : undefined;
  if (preferred) call = normalize({ ...call, input: preferred }, ctx.cwd);
  else call = rewrites.at(-1) ?? call;
  const conflict = rewrites.some((rewrite) => !isDeepStrictEqual(rewrite.input, call.input));
  if (call.tool === 'Bash' && call.input.command !== initial.input.command) context.push(rewriteNote());
  const read = call.tool === 'Read' && typeof call.input.file_path === 'string' && call.input.file_path
    ? await readTarget(call.input.file_path) : null;
  const facts = await factsFor(call, ctx.cwd, settings);
  if (read && typeof call.input.file_path === 'string') {
    const path = call.input.file_path;
    facts.target = { paths: read.path === path ? [path] : [path, read.path], directory: false, unresolved: false };
  }
  const allow = (): Decision => {
    if (call.tool === 'Read') approveRead(call.input, read);
    const filter = (call.tool === 'Glob' || call.tool === 'Grep') && settings.rules.deny.some(({ text }) => {
      const name = /^[\w*]+/.exec(text.trim())?.[0];
      return name !== undefined && wildcard(name, 'Read');
    });
    let unknown: string | undefined;
    return { allow: true, input: call.input, context, ...(filter && {
      searchPathAllowed: async (path: string) => {
        const target = await targetFor(path, false, true);
        if (target.unresolved) return false;
        const denied = await rulesFor(settings, 'deny', { ...call, tool: 'Read' }, { ...facts, target }, ctx.cwd);
        if (!denied.match && denied.unknown) unknown ??= denied.unknown.text;
        return !denied.match && !denied.unknown;
      },
      // Skipped files would otherwise read as "no matches".
      searchNote: () => unknown && say(`Some files were skipped because Code Mode could not evaluate the deny rule ${unknown}.`, `Alguns arquivos foram pulados porque o Code Mode não conseguiu avaliar a regra deny ${unknown}.`),
    }) };
  };
  const denied = await rulesFor(settings, 'deny', call, facts, ctx.cwd);
  if (denied.match) {
    const search = call.tool === 'Bash' && /^(?:Read|Edit)\(/.test(denied.match.text.trim()) &&
      facts.bashPaths.some((target) => target.directory && !target.listing);
    return deny(say('Denied by rule ', 'Negado pela regra ') + denied.match.text + '.' +
      (search ? say(' This folder holds files that rule protects and a shell search would read them; grep() and glob() skip those files.',
        ' Esta pasta tem arquivos que essa regra protege, e uma busca pelo shell os leria; grep() e glob() pulam esses arquivos.') : ''));
  }
  // A Bash rule can only be dodged by a hidden command; a file rule by a path the parser cannot see.
  const unsure = (rules: Rule[]) => Boolean(facts.shell && rules.some(({ text }) =>
    /^Bash\(/.test(text.trim()) ? facts.shell!.complex : /^(?:Read|Edit)\(/.test(text.trim()) && facts.uncertainBashPaths));
  if (unsure(settings.rules.deny)) {
    return deny(say('Code Mode could not rule out a deny rule for this shell command: a variable, $(…), loop or mid-chain cd hides which files it touches.' +
      ' Write the paths out, or use read(), grep() or glob().',
    'O Code Mode não conseguiu descartar uma regra deny para este comando de shell: uma variável, $(…), um laço ou um cd no meio da cadeia esconde quais arquivos ele toca.' +
      ' Escreva os caminhos por extenso, ou use read(), grep() ou glob().'));
  }
  const inScope = await permittedPath(settings, facts.target);
  if (call.tool !== 'Bash' && settings.blockOutside && !inScope) return deny(say('Reads outside the working directories are blocked.', 'Leituras fora das pastas de trabalho estão bloqueadas.'));
  const toAsk = await rulesFor(settings, 'ask', call, facts, ctx.cwd);
  const remove = facts.shell?.commands.some((command) =>
    shellVariants(command, 'deny').some((variant) => /^(?:\S*\/)?rm(?:dir)?(?:\s|$)/.test(variant)));
  const criticalRemoval = remove && facts.shell?.commands.some((command) =>
    /(?:^|\s)["']?(?:\/(?:\s|["']|$)|\/(?:home|etc|usr|bin|boot|lib|lib64|sbin|var|dev|proc|sys|root|opt|run|mnt|media|tmp)\/?(?:["']|\s|$)|~\/?(?:["']|\s|$)|\$(?:HOME|\{HOME\})(?:["']|\s|$))/.test(command));
  if (criticalRemoval && (ctx.mode === 'auto' || ctx.mode === 'plan')) {
    return deny(say('Code Mode blocked a potentially critical path removal.', 'O Code Mode bloqueou a remoção de um caminho possivelmente crítico.'));
  }
  const bashOutside = Boolean(facts.shell && settings.blockOutside &&
    (facts.shell.complex || facts.uncertainBashPaths || !(await Promise.all(
      facts.bashPaths.map((target) => permittedPath(settings, target)),
    )).every(Boolean)));
  const bypass = ctx.mode === 'bypassPermissions' && !settings.disableBypass;
  const unknownRule = denied.unknown ?? toAsk.unknown;
  const planBash = call.tool === 'Bash' && ctx.mode === 'plan';
  const restrictions = [
    toAsk.match ? say('Approval required by rule ', 'Aprovação exigida pela regra ') + toAsk.match.text + '.' : undefined,
    unknownRule ? say('Code Mode cannot evaluate rule ', 'O Code Mode não consegue avaliar a regra ') + unknownRule.text + '.' : undefined,
    deferred ? deferred.reason || say('A hook deferred the call, which Code Mode cannot resume.', 'Um hook adiou a chamada, e o Code Mode não consegue retomá-la.') : undefined,
    asked ? asked.reason || say('A PreToolUse hook requested approval.', 'Um hook PreToolUse pediu aprovação.') : undefined,
    conflict ? say('PreToolUse hooks returned different inputs.', 'Os hooks PreToolUse devolveram entradas diferentes.') : undefined,
    ...settings.gaps,
    facts.target?.unresolved ? say('Code Mode could not verify the file path.', 'O Code Mode não conseguiu verificar o caminho do arquivo.') : undefined,
    // In bypass an unparsed command only matters when an ask rule could match it (deny rules were handled above).
    // An ask rule's command name that appears nowhere in the text cannot be the hidden part.
    (facts.shell?.complex || facts.uncertainBashPaths) && (!bypass || unsure(settings.rules.ask.filter(({ text }) => {
      const name = /^Bash\(\s*([^\s*:)]+)/.exec(text.trim())?.[1];
      return !name || (call.input.command as string).includes(name);
    })))
      ? say('Code Mode could not fully analyze the shell command.', 'O Code Mode não conseguiu analisar por completo o comando de shell.') : undefined,
    bashOutside ? say('Code Mode could not verify that Bash reads stay inside the working directories.', 'O Code Mode não conseguiu verificar se as leituras do Bash ficam dentro das pastas de trabalho.') : undefined,
    // Bypass runs removals like the CLI does; only critical paths still ask there.
    remove && (!bypass || criticalRemoval) ? say('Code Mode requires approval for shell removals.', 'O Code Mode exige aprovação para remoções pelo shell.') : undefined,
  ].filter(Boolean);
  const reason = [...restrictions, ...(planBash ? [say('Bash requires approval in plan mode.', 'Bash exige aprovação no modo plan.')] : [])].join(' ');
  const modeAllows = bypass || (call.tool !== 'Bash' && inScope);
  const allowRule = !reason && !modeAllows && !allowed ? (await rulesFor(settings, 'allow', call, facts, ctx.cwd)).match : undefined;
  const readOnly = !restrictions.length && !approved && !modeAllows && !allowRule && (!allowed || planBash) &&
    call.tool === 'Bash' && ctx.mode !== 'bypassPermissions' && await readOnlyBash(call, facts, ctx.cwd, settings);
  if (ctx.signal.aborted) return deny(cancelled());
  if (approved && !isDeepStrictEqual(call.input, initial.input)) {
    return deny(say('A hook changed the approved edit. Submit the updated call for approval.', 'Um hook mudou a edição aprovada. Envie a chamada atualizada para aprovação.'));
  }
  if (readOnly || approved === 'user' || (approved === 'hook' && !reason) ||
      (!reason && (modeAllows || allowed || allowRule))) return allow();
  if (settings.denyInsteadOfPrompting) return deny(reason || say('This call requires approval and permission prompts are disabled.', 'Esta chamada exige aprovação, e os pedidos de permissão estão desativados.'));
  if (!approved) {
    const responses = await runHooks('PermissionRequest', call, ctx, settings);
    if (ctx.signal.aborted) return deny(cancelled());
    for (const hook of responses) if (hook.context) context.push(hook.context);
    const refusal = responses.find((hook) => hook.decision === 'deny');
    if (refusal) return deny(refusal.reason || say('A PermissionRequest hook denied the call.', 'Um hook PermissionRequest negou a chamada.'));
    const approvals = responses.filter((hook) => hook.decision === 'allow');
    if (approvals.length) {
      const edits = approvals.map((hook) => {
        const input = inputOf(hook);
        return input ? normalize({ ...call, input }, ctx.cwd) : call;
      });
      if (edits.every((edit) => isDeepStrictEqual(edit.input, edits[0].input))) {
        if (isDeepStrictEqual(call.input, edits[0].input)) return allow();
        if (call.tool === 'Bash' && edits[0].input.command !== call.input.command) context.push(rewriteNote());
        const result = await evaluate(edits[0], ctx, settings, 'hook');
        return { ...result, context: [...context, ...result.context] };
      }
    }
  }
  const answer = await askUntilAbort(ctx, call, reason || null);
  if (!answer.allow) return deny(answer.message);
  const edited = normalize({ ...call, input: answer.input }, ctx.cwd);
  if (isDeepStrictEqual(call.input, edited.input)) return allow();
  const result = await evaluate(edited, ctx, settings, 'user');
  return { ...result, context: [...context, ...result.context] };
}

async function askUntilAbort(ctx: GateContext, call: InnerCall, reason: string | null) {
  const interrupted = { allow: false, message: cancelled() } as const;
  if (ctx.signal.aborted) return interrupted;
  let abort: () => void = () => {};
  const stopped = new Promise<typeof interrupted>((resolve) => {
    abort = () => resolve(interrupted);
    ctx.signal.addEventListener('abort', abort, { once: true });
  });
  try {
    const answer = await Promise.race([ctx.ask(call, reason), stopped]);
    return ctx.signal.aborted ? interrupted : answer;
  } finally {
    ctx.signal.removeEventListener('abort', abort);
  }
}

// A foreground command Code Mode lets through as plain Bash: read-only and clear of every file rule.
export async function plainReadOnly(command: string, cwd: string, accountId = 'main'): Promise<boolean> {
  const settings = await settingsFor(cwd, accountId);
  const call = normalize({ id: 'bash', tool: 'Bash', input: { command } }, cwd);
  return readOnlyBash(call, await factsFor(call, cwd, settings), cwd, settings);
}

export async function before(call: InnerCall, ctx: GateContext): Promise<Decision> {
  if (ctx.signal.aborted) return { allow: false, message: cancelled(), context: [] };
  ctx = { ...ctx };
  const settings = await settingsFor(ctx.cwd, ctx.accountId);
  return evaluate(normalize(call, ctx.cwd), ctx, settings);
}

export async function after(call: InnerCall, input: Record<string, unknown>, out: ToolOutput, ctx: GateContext): Promise<{ context: string[] }> {
  const context: string[] = [];
  const withhold = () => {
    const message = say('A PostToolUse hook replaced this output with a format Code Mode cannot return.', 'Um hook PostToolUse trocou esta saída por um formato que o Code Mode não consegue devolver.');
    Object.assign(out, failure(call.tool, message));
    context.push(message);
  };
  if (ctx.signal.aborted || out.isError) return { context };
  try {
    ctx = { ...ctx };
    const settings = await settingsFor(ctx.cwd, ctx.accountId);
    const hooks = await runHooks('PostToolUse', normalize({ ...call, input }, ctx.cwd), ctx, settings, out);
    for (const hook of hooks) {
      if (hook.context) context.push(hook.context);
      if (hook.decision === 'deny' || hook.decision === 'ask') context.push(hook.reason || say('A PostToolUse hook reported a problem.', 'Um hook PostToolUse relatou um problema.'));
    }
    const replacements = hooks.flatMap((hook) => hook.replacement ? [hook.replacement] : []);
    if (hooks.some((hook) => hook.withhold)) withhold();
    else if (replacements.length) {
      const data = object(replacements[0].data);
      if (call.tool === 'Bash' && replacements.length === 1 && 'exitCode' in out.data &&
          typeof data?.stdout === 'string' && typeof data.stderr === 'string' && typeof data.interrupted === 'boolean') {
        out.data = { stdout: data.stdout, stderr: data.stderr, interrupted: data.interrupted, exitCode: out.data.exitCode };
      } else withhold();
    }
  } catch {
    console.warn('Code Mode could not evaluate PostToolUse hooks.');
    withhold();
  }
  return { context };
}
