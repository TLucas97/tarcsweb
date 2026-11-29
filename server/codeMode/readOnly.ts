import { homedir } from 'node:os';

// `value` options take a free-form argument (a pattern or glob), never a path; `count` allows `-20`.
type Options = { short?: string; long?: string; numeric?: string; value?: string; count?: boolean };

const options: Record<string, Options> = {
  ls: { short: '1aAdFhlrRSt', long: '--all --almost-all --classify --directory --human-readable --recursive --reverse' },
  cat: { short: 'AbEensTtuv', long: '--number --number-nonblank --show-all --show-ends --show-tabs --squeeze-blank' },
  head: { short: 'qv', long: '--quiet --silent --verbose', numeric: '-n -c --lines --bytes', count: true },
  tail: { short: 'qv', long: '--quiet --silent --verbose', numeric: '-n -c --lines --bytes', count: true },
  wc: { short: 'clLmw', long: '--bytes --chars --lines --max-line-length --words' },
  pwd: { short: 'LP' },
  echo: { short: 'eEn' },
  printf: {},
  which: { short: 'a', long: '--all' },
  file: { short: 'bhiLNv', long: '--brief --mime --mime-type --mime-encoding --dereference --no-dereference' },
  stat: { short: 'fLt', long: '--file-system --dereference --terse' },
  du: { short: 'achskmx', long: '--all --apparent-size --human-readable --one-file-system --summarize --total', numeric: '-d --max-depth' },
  df: { short: 'ahilPT', long: '--all --human-readable --inodes --local --portability --print-type' },
  date: { short: 'Iu', long: '--iso-8601 --utc --universal' },
  uname: { short: 'amnrspvio', long: '--all --machine --nodename --kernel-release --kernel-name --kernel-version --processor --hardware-platform --operating-system' },
  grep: {
    short: 'abcEFHhIiLlnoPqrsvwx',
    long: '--color --colour --count --extended-regexp --files-with-matches --files-without-match --fixed-strings --ignore-case --line-number --only-matching --quiet --recursive --word-regexp',
    numeric: '-A -B -C -m --after-context --before-context --context --max-count',
    value: '-e --regexp --include --exclude --exclude-dir --color --colour',
  },
  rg: {
    short: 'abcFHhIilNnoPqSsUuvwx',
    long: '--color --count --files --files-with-matches --fixed-strings --hidden --ignore-case --line-number --no-config --no-heading --no-ignore --only-matching --quiet --smart-case --word-regexp',
    numeric: '-A -B -C -m -M --after-context --before-context --context --max-count --max-columns',
    value: '-e --regexp -g --glob --iglob -t --type -T --type-not --color --sort',
  },
  find: {},
  sort: { short: 'bCcdfgiMhnruV', long: '--check --check=diagnose-first --check=quiet --check=silent --ignore-case --numeric-sort --reverse --unique' },
  uniq: { short: 'cdiu', long: '--count --repeated --ignore-case --unique', numeric: '-f -s -w --skip-fields --skip-chars --check-chars' },
  diff: { short: 'abBiqsuw', long: '--brief --ignore-case --ignore-all-space --ignore-blank-lines --report-identical-files --unified', numeric: '-U --width' },
  cmp: { short: 'bls', long: '--print-bytes --verbose --silent --quiet', numeric: '-n --bytes' },
  realpath: { short: 'ePq', long: '--canonicalize-existing --physical --quiet' },
  git: {},
  sed: {},
  dirname: { short: 'z', long: '--zero' },
  basename: { short: 'z', long: '--zero' },
};

const lookup = (list: string | undefined, flag: string) => list?.split(' ').includes(flag) ?? false;

// GNU tools take options after operands too (`grep -r x src -l`), so every word before `--` is checked as an option.
function operandsFor(args: string[], spec: Options) {
  const flags = new Set<string>();
  const operands: string[] = [];
  for (let index = 0; index < args.length; index++) {
    const arg = args[index];
    if (arg === '--') {
      operands.push(...args.slice(index + 1));
      break;
    }
    if (arg === '-' || !arg.startsWith('-')) {
      operands.push(arg);
      continue;
    }
    if (lookup(spec.long, arg)) {
      flags.add(arg);
      continue;
    }
    const [flag, attached] = arg.startsWith('--')
      ? arg.split(/=(.*)/s, 2) : [arg.slice(0, 2), arg.slice(2) || undefined];
    if (spec.count && /^-\d+$/.test(arg)) continue;
    if (lookup(spec.numeric, flag)) {
      const value = attached ?? args[++index];
      if (!value || !/^\d+$/.test(value)) return undefined;
    } else if (lookup(spec.value, flag)) {
      if ((attached ?? args[++index]) === undefined) return undefined;
      flags.add(flag);
    } else {
      const letters = arg.slice(1);
      if (!/^[A-Za-z0-9]+$/.test(letters) || [...letters].some((letter) => !spec.short?.includes(letter))) return undefined;
      for (const letter of letters) flags.add('-' + letter);
    }
  }
  return { flags, operands };
}

// listsOnly: the command prints names or sizes of what it walks, never file contents.
type ReadOnlyPaths = { paths: string[]; filesOnly?: boolean; listsOnly?: boolean };

const FIND_VALUE = new Set(['-name', '-iname', '-path', '-ipath', '-wholename', '-iwholename', '-regex', '-iregex', '-regextype',
  '-type', '-xtype', '-maxdepth', '-mindepth', '-size', '-mtime', '-mmin', '-atime', '-amin', '-ctime', '-cmin',
  '-perm', '-user', '-group', '-links', '-inum', '-printf']);
const FIND_FLAG = new Set(['-empty', '-prune', '-print', '-print0', '-ls', '-o', '-or', '-a', '-and', '-not', '!', '(', ')',
  '-readable', '-writable', '-executable', '-depth', '-xdev', '-mount', '-true', '-false', '-quit', '-nouser', '-nogroup']);

// Anything else (-exec, -delete, -fprint, -L, -newer…) makes the command unknown.
function findPaths(args: string[]): ReadOnlyPaths | undefined {
  let index = 0;
  while (args[index] === '-H' || args[index] === '-P') index++;
  const paths: string[] = [];
  for (; index < args.length && !/^[-!()]/.test(args[index]); index++) paths.push(args[index]);
  for (; index < args.length; index++) {
    if (FIND_VALUE.has(args[index])) {
      if (args[++index] === undefined) return undefined;
    } else if (!FIND_FLAG.has(args[index])) {
      return undefined;
    }
  }
  return { paths: paths.length ? paths : ['.'], listsOnly: true };
}

// Subcommands that only read the repository; each maps its operands to the paths it reads.
const GIT_READ = new Set(['status', 'log', 'diff', 'show', 'rev-parse', 'ls-files', 'ls-tree', 'blame', 'describe', 'merge-base',
  'shortlog', 'rev-list', 'for-each-ref', 'name-rev', 'count-objects', 'cat-file', 'grep', 'branch', 'tag', 'remote', 'config',
  'reflog', 'stash', 'worktree']);
// Options that write a file, run a program, change config or read a file outside the repository are never read-only.
const GIT_UNSAFE = ['output', 'output-directory', 'ext-diff', 'textconv', 'exec', 'upload-pack', 'receive-pack', 'config-env',
  'open-files-in-pager', 'edit', 'global', 'system', 'add', 'unset', 'replace-all', 'rename-section', 'remove-section',
  'no-index', 'file', 'blob', 'contents'];
// git takes any unambiguous prefix of a long option (`--open`), and bundled short flags (`-lOrm` is -l -O rm).
const gitUnsafe = (arg: string) => {
  const long = /^--([^=]+)/.exec(arg)?.[1];
  if (long) return GIT_UNSAFE.some((name) => name.startsWith(long));
  // -O runs a pager program, -f reads another file, -c sets config.
  return /^-[^-]/.test(arg) && /[Ofc]/.test(arg.slice(1));
};
// These print file contents; without pathspecs they reach the whole repository.
const GIT_CONTENT = new Set(['log', 'diff', 'show', 'grep', 'cat-file', 'blame', 'reflog', 'stash']);

function gitPaths(args: string[]): ReadOnlyPaths | undefined {
  let index = 0;
  let root = '';
  for (; index < args.length && args[index].startsWith('-'); index++) {
    if (args[index] === '-C' && args[index + 1] !== undefined) root = args[++index] + '/';
    else if (!/^--(?:no-pager|no-optional-locks|literal-pathspecs|no-replace-objects)$/.test(args[index])) return undefined;
  }
  const sub = args[index];
  const rest = args.slice(index + 1);
  if (!GIT_READ.has(sub) || rest.some(gitUnsafe)) return undefined;
  const words = rest.filter((arg) => !arg.startsWith('-'));
  // Commands with a write form are read-only only in their listing form.
  if (sub === 'branch' || sub === 'tag') {
    if (words.length && !rest.some((arg) => /^(?:-l|--list|-a|--all|-r|--remotes|--contains|--merged|--no-merged|--points-at)$/.test(arg))) return undefined;
    if (rest.some((arg) => /^-[dDmMcCf]$|^--(?:delete|move|copy|force|set-upstream-to|unset-upstream|edit-description)/.test(arg))) return undefined;
  }
  if (sub === 'remote' && (words.length > 1 || (words.length === 1 && !['show', 'get-url'].includes(words[0])))) return undefined;
  if (sub === 'config' && !rest.some((arg) => /^(?:--get|--get-all|--get-regexp|-l|--list)$/.test(arg))) return undefined;
  // A bare `git stash` is `git stash push`.
  if (sub === 'stash' && !['list', 'show'].includes(words[0])) return undefined;
  if ((sub === 'worktree' || sub === 'reflog') && !['list', 'show', undefined].includes(words[0])) return undefined;
  // Pathspecs after `--`, and `rev:path` blobs, are what the command can print.
  const dash = rest.indexOf('--');
  const specs = dash >= 0 ? rest.slice(dash + 1) : [];
  const blobs = words.flatMap((word) => /^[^:\s]*:(.+)$/.exec(word)?.[1] ?? []);
  const files = sub === 'blame' || sub === 'ls-files' || sub === 'ls-tree' ? words.filter((word) => !/^[0-9a-f]{7,40}$|^HEAD/.test(word)) : [];
  // The repository counts as a read directory, so blockOutside checks -C and scoped Read rules make the gate ask.
  const repo = root || (GIT_CONTENT.has(sub) && !specs.length) ? [root || '.'] : [];
  return { paths: [...[...specs, ...blobs, ...files].map((path) => root + path), ...repo] };
}

// Print-only scripts: line or regex addresses with p, l, =, q. Anything that writes (w, s///w) or runs (e) is out.
function sedPaths(args: string[]): ReadOnlyPaths | undefined {
  const scripts: string[] = [];
  const operands: string[] = [];
  for (let index = 0; index < args.length; index++) {
    const arg = args[index];
    if (arg === '-e' || arg === '--expression') scripts.push(args[++index] ?? '');
    else if (/^-[nEsuz]+$|^--(?:quiet|silent|regexp-extended|separate|unbuffered|null-data)$/.test(arg)) continue;
    else if (arg.startsWith('-')) return undefined;
    else operands.push(arg);
  }
  if (!scripts.length) {
    const first = operands.shift();
    if (first === undefined) return undefined;
    scripts.push(first);
  }
  const plain = scripts.map((script) => script.replace(/\/(?:[^/\\\n]|\\.)*\//g, ''));
  if (plain.some((script) => !/^[\s\d,$!~+;{}pPlq=]*$/.test(script))) return undefined;
  return { paths: operands.filter((path) => path !== '-') };
}

export function readOnlyPaths(command: string): ReadOnlyPaths | undefined {
  const program = /^[a-z]+(?=[ \t]|$)/.exec(command)?.[0];
  if (!program || !Object.hasOwn(options, program)) return undefined;

  // splitShell has already rejected substitutions, redirections and unquoted globs outside `--name=`.
  const words = command.slice(program.length).match(/(?:[^ \t\n'"]+|'[^']*'|"[^"]*")+/g) ?? [];
  // git revisions use `~` and `^` mid-word (HEAD~3), where no shell expands them.
  const tilde = program === 'git' ? /^[=~^]|[=:]~/ : /^=|[~^]/;
  if (words.some((word) => tilde.test(word.replace(/^~(?=\/|$)/, '').replace(/'[^']*'|"[^"]*"/g, '')))) return undefined;
  const args = words.map((word) => (/^~(?=\/|$)/.test(word) ? homedir() + word.slice(1) : word === '\\(' || word === '\\)' ? word.slice(1) : word)
    .replace(/'([^']*)'|"([^"]*)"/g, (_, single, double) => single ?? double));
  if (program === 'find') return findPaths(args);
  if (program === 'git') return gitPaths(args);
  if (program === 'sed') return sedPaths(args);
  const parsed = operandsFor(args, options[program]);
  if (!parsed) return undefined;
  const { flags, operands } = parsed;
  const [first] = operands;
  switch (program) {
    case 'pwd':
    case 'uname':
      return operands.length === 0 ? { paths: [] } : undefined;
    case 'echo':
      return { paths: [] };
    case 'printf':
      return first !== undefined && !first.replace(/%%|%[sbcdiouxX]/g, '').includes('%') ? { paths: [] } : undefined;
    case 'date':
      return operands.length === 0 || (operands.length === 1 && first.startsWith('+')) ? { paths: [] } : undefined;
    case 'which':
      return operands.every((name) => /^[\w.+][\w.+-]*$/.test(name)) ? { paths: [] } : undefined;
    case 'df':
      return operands.length || flags.has('-l') || flags.has('--local') ? { paths: operands } : undefined;
    case 'ls':
    case 'du':
      return { paths: operands.length ? operands : ['.'], listsOnly: true };
    case 'sort':
      // Sorting can spill to temporary files. Checking order only reads input.
      if (![...flags].some((flag) => flag === '-c' || flag === '-C' || flag.startsWith('--check'))) return undefined;
      break;
    case 'uniq':
      if (operands.length > 1) return undefined;
      break;
    case 'diff':
    case 'cmp':
      if (operands.length !== 2) return undefined;
      return { paths: operands.filter((path) => path !== '-'), filesOnly: true };
    case 'basename':
    case 'dirname':
      if (operands.length === 0 || (program === 'basename' && operands.length > 2)) return undefined;
      return { paths: program === 'basename' ? [first] : operands };
    case 'rg': {
      if (process.env.RIPGREP_CONFIG_PATH && !flags.has('--no-config')) return undefined;
      if (flags.has('--files')) return { paths: operands.length ? operands : ['.'], listsOnly: true };
      const pattern = flags.has('-e') || flags.has('--regexp');
      if (!pattern && first === undefined) return undefined;
      const paths = pattern ? operands : operands.slice(1);
      return { paths: paths.length ? paths.filter((path) => path !== '-') : ['.'] };
    }
    case 'grep': {
      const pattern = flags.has('-e') || flags.has('--regexp');
      if (!pattern && first === undefined) return undefined;
      const recursive = flags.has('-r') || flags.has('--recursive');
      const named = pattern ? operands : operands.slice(1);
      const paths = named.length ? named : recursive ? ['.'] : [];
      return { paths: paths.filter((path) => path !== '-') };
    }
  }
  const readsStdin = ['cat', 'head', 'tail', 'wc', 'sort', 'uniq', 'file'].includes(program);
  return { paths: readsStdin ? operands.filter((path) => path !== '-') : operands };
}
