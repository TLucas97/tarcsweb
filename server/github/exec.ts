import { execFile } from 'node:child_process';

// Every git and gh call of the GitHub pane: no shell, bounded time and output, never a prompt.
export const LOCAL_MS = 4000;
export const NETWORK_MS = 30_000;
// Commands that rewrite the working tree get room to finish: killing one midway leaves a half-switched tree.
export const WRITE_MS = 120_000;
const OUT_MAX = 4_000_000;

// LC_ALL=C keeps git's messages in English, since they reach the UI as errors. GH_HOST pins gh to github.com.
const ENV = { ...process.env, GH_PROMPT_DISABLED: '1', GIT_TERMINAL_PROMPT: '0', GH_NO_UPDATE_NOTIFIER: '1', GH_HOST: 'github.com', LC_ALL: 'C' };

// overflow: the output passed OUT_MAX and was cut; exit is the process's exit code when it ran to the end.
export type Run = { ok: boolean; out: string; err: string; missing: boolean; timedOut: boolean; overflow: boolean; exit: number | null };

export function run(bin: 'git' | 'gh', cwd: string, args: string[], timeout = LOCAL_MS) {
  return new Promise<Run>((done) =>
    execFile(bin, args, { cwd, timeout, maxBuffer: OUT_MAX, encoding: 'utf8', env: ENV }, (e, out, err) => {
      const code = (e as NodeJS.ErrnoException | null)?.code as string | number | undefined;
      const overflow = code === 'ERR_CHILD_PROCESS_STDIO_MAXBUFFER';
      done({
        ok: !e, out: out ?? '', err: err ?? '', missing: code === 'ENOENT', timedOut: !!e && !overflow && (e as { killed?: boolean }).killed === true,
        overflow, exit: !e ? 0 : typeof code === 'number' ? code : null,
      });
    }),
  );
}

export const git = (cwd: string, args: string[], timeout = LOCAL_MS) => run('git', cwd, ['-c', 'core.quotepath=off', ...args], timeout);
export const gh = (cwd: string, args: string[], timeout = NETWORK_MS) => run('gh', cwd, args, timeout);

// Known git/gh failures in the words the pane shows; anything else is its first meaningful line.
const KNOWN: [RegExp, string][] = [
  [/could not resolve to a repository/i, 'GitHub has no repository at this remote, or your gh login cannot see it.'],
  [/couldn't find remote ref refs\/pull\//i, 'GitHub has no pull request with that number.'],
  [/not possible to fast-forward|diverging branches/i, 'The branch has diverged from its upstream, so it cannot fast-forward. Pull or rebase in a terminal.'],
  [/no tracking information|no upstream/i, 'This branch has no upstream yet. Push it first.'],
  [/\[rejected\].*\(fetch first\)|\(non-fast-forward\)|updates were rejected/i, 'The remote has commits you do not have. Pull first.'],
  [/untracked working tree files would be overwritten/i, 'Untracked or ignored files here would be overwritten. Move them first.'],
  [/would be overwritten by (checkout|merge)/i, 'Your changed files would be overwritten. Commit or stash them first.'],
  [/already (used by worktree|checked out) at '([^']+)'/i, 'This branch is checked out in $2.'],
  [/cannot delete branch '[^']+' (used by worktree|checked out) at '([^']+)'/i, 'This branch is checked out in $2.'],
  [/not fully merged/i, 'This branch has commits that are not merged. Delete it in a terminal if you are sure.'],
  [/a branch named '[^']+' already exists|already exists/i, 'A branch with this name already exists.'],
  [/invalid reference|did not match any|not a valid branch name|branch '[^']+' not found/i, 'No branch with this name.'],
  [/could not resolve host|could not read from remote|connection (timed out|refused)|network is unreachable|dial tcp/i, 'Could not reach GitHub. Check your connection.'],
  [/permission denied|authentication failed|HTTP 403/i, 'GitHub refused access. Check that your gh login can push to this repo.'],
  [/no commits between/i, 'This branch has no commits that are not on the base branch.'],
  [/HTTP 401|bad credentials|gh auth login/i, 'gh is logged out. Run gh auth login in a terminal.'],
];

export function failText(r: Run, what: string) {
  if (r.missing) return 'gh is not installed.';
  if (r.timedOut) return `${what} took too long and was stopped.`;
  // A remote URL can carry a user and token (https://user:token@host); only the host reaches the UI.
  const text = `${r.err}\n${r.out}`.replace(/([a-z][a-z0-9+.-]*:\/\/)[^\s/@'"]*@/gi, '$1***@');
  for (const [re, msg] of KNOWN) {
    const m = re.exec(text);
    if (m) return msg.replace('$2', m[2] ?? '');
  }
  const line = text.split('\n').map((l) => l.replace(/^(fatal|error|hint|warning):\s*/i, '').trim()).find((l) => l && !/^(usage|to |see )/i.test(l));
  const s = line ? `${what} failed: ${line}` : `${what} failed.`;
  return s.length > 200 ? `${s.slice(0, 199)}…` : s;
}
