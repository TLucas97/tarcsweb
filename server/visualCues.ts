import { appendFile, mkdir, readFile, rename, stat, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { CACHE_DIR } from './config.ts';
import { say } from './modelText.ts';

export const cueLog = join(CACHE_DIR, 'visual-cues.jsonl');
export type VisualCue = 'diagnosis' | 'end-of-task';

export function diagnosis(prompt: string) {
  return /\b(?:por ?qu[eê]|como (?:isso |esse |essa )?funciona|me explica|explica(?:r|ção)?|diagn[oó]stic[oa]|diagnosticar|qual (?:[ée] )?a causa|n[aã]o entendi|why|explain|diagnos(?:e|is)|how does|root cause)(?!\p{L})/u.test(prompt.trim().toLowerCase().slice(0, 500));
}

let logging = Promise.resolve();

export function recordVisualCue(cue: VisualCue, turn: string, session: string) {
  const line = JSON.stringify({ at: Date.now(), session, turn, cue });
  // Serialize trims with appends so concurrent sessions keep their newest records.
  logging = logging.then(async () => {
    await mkdir(CACHE_DIR, { recursive: true });
    await appendFile(cueLog, line + '\n', { mode: 0o600 });
    if ((await stat(cueLog)).size <= 1024 * 1024) return;
    const tail = (await readFile(cueLog)).subarray(-512 * 1024);
    await writeFile(cueLog + '.tmp', tail.subarray(tail.indexOf(10) + 1), { mode: 0o600 });
    await rename(cueLog + '.tmp', cueLog);
  }).catch(err => console.error('Could not record visual cue', err));
}

export function visualCue(cue: VisualCue) {
  return cue === 'diagnosis'
    ? say('For this explanation or diagnosis, show the mechanism with a diagram or beforeafter ui block.',
      'Para esta explicação ou diagnóstico, mostre o mecanismo com um bloco ui diagram ou beforeafter.')
    : say('End of task: give the takeaway and one ui block (files, beforeafter, diagram or layout). The app shows duration, files, diff totals, plan and checks. Do not repeat them.',
      'Fim da tarefa: dê a conclusão e um bloco ui (files, beforeafter, diagram ou layout). O app mostra duração, arquivos, totais do diff, plano e verificações. Não os repita.');
}
