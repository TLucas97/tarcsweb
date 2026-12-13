import { mkdir, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { say } from './modelText.ts';
import type { PairDraft } from './protocol.ts';

// User data next to the content folder, not cache: the log is the grader's calibration record.
const EVAL_DIR = process.env.CW_EVAL_DIR || join(homedir(), '.local/share/tarcsweb/evals');
const GRADER = fileURLToPath(new URL('../mods/tarcsweb/skills/pair-brief/grader.md', import.meta.url));
// An open_session handoff can reach 100k; past this it stays in its file so the report keeps the room.
const INLINE_MAX = 8000;

// The controller's note for an evaluated handoff: where its grading steps are, and the brief exactly as the user sent it.
export function evalNote(draft: PairDraft, owner: string, worker: { id: string; model: string; family: string }) {
  const file = join(EVAL_DIR, 'briefs', `${draft.id}.md`);
  void mkdir(join(EVAL_DIR, 'briefs'), { recursive: true }).then(() => writeFile(file, draft.text)).catch(console.error);
  const log = join(EVAL_DIR, 'log.jsonl');
  const ids = JSON.stringify({ handoff: draft.id, owner, worker: worker.id, worker_model: worker.model, at: new Date().toISOString() });
  const grader = worker.family === 'codex' ? say('a Claude model (the Agent tool, or claude_agent from a Codex session)', 'um modelo Claude (a ferramenta Agent, ou claude_agent numa sessão Codex)')
    : worker.family === 'other' ? say('a model family other than the worker\'s', 'uma família de modelos diferente da do worker')
    : say('Codex (codex_agent)', 'Codex (codex_agent)');
  const brief = draft.text.length <= INLINE_MAX ? draft.text : say('Too long to repeat here: read the file.', 'Longo demais para repetir aqui: leia o arquivo.');
  return `\n<tarcsweb_pair_eval handoff="${draft.id}">\n${say(
    `The user chose eval for this handoff. Grade it before you report it as done: read ${GRADER} and follow it. If this turn is read-only, report as usual, say the grader starts on the user's next message, and end the turn.\nGrader: ${grader}. Log file: ${log}. Ids for its line: ${ids}\nThe brief as the user sent it is in ${file}. Give the grader that file; its criteria stand as written.`,
    `O usuário escolheu eval para este handoff. Avalie antes de dar como pronto: leia ${GRADER} e siga-o. Se este turno só permite leitura, relate como sempre, diga que o avaliador começa na próxima mensagem do usuário e encerre o turno.\nAvaliador: ${grader}. Arquivo de log: ${log}. Ids da linha: ${ids}\nO brief, como o usuário o enviou, está em ${file}. Passe esse arquivo ao avaliador; os critérios valem como estão escritos.`,
  )}\n<brief>\n${brief}\n</brief>\n</tarcsweb_pair_eval>`;
}
