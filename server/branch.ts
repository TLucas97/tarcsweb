import { mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tr } from './i18n.ts';
import { join, sep } from 'node:path';
import { projectsDir, transcriptPath } from './watch.ts';

// The CLI hashes project folder names past this length, so a longer worktree path would not be found by resume.
const PROJECT_NAME_MAX = 200;

export const canMoveTranscript = (cwd: string) => cwd.length <= PROJECT_NAME_MAX;

// The fork lands in the source's project folder. A worktree branch moves to the worktree's, with each entry's cwd
// rewritten, so the session list, a restart and `claude --resume` there all see the worktree as its folder.
export async function moveTranscript(id: string, from: string, to: string, accountId = 'main') {
  if (!canMoveTranscript(to)) throw new Error(tr('The worktree path is too long for Claude Code to find the branch there.'));
  const name = to.replace(/[^a-zA-Z0-9]/g, '-');
  const src = await transcriptPath(from, id, accountId);
  if (!src) throw new Error(tr('The forked transcript was not found.'));
  const remap = (cwd: unknown) => (cwd === from ? to : typeof cwd === 'string' && (cwd.startsWith(from + sep) || cwd.startsWith(from + '/')) ? to + cwd.slice(from.length) : null);
  const lines = (await readFile(src, 'utf8')).split('\n').map((line) => {
    if (!line.includes('"cwd"')) return line;
    try {
      const o = JSON.parse(line) as { cwd?: unknown };
      const cwd = remap(o.cwd);
      if (cwd) return JSON.stringify({ ...o, cwd });
    } catch {}
    return line;
  });
  const dir = join(projectsDir(accountId), name);
  const dest = join(dir, `${id}.jsonl`);
  await mkdir(dir, { recursive: true });
  await writeFile(dest, lines.join('\n'));
  if (dest !== src) await rm(src);
}
