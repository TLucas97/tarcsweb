import type { Language } from '../config.ts';
import { modelLanguage } from '../modelText.ts';

export const PROGRESS_TOOL = 'mcp__agents-panel__progress';
// The pt-BR note also sets a subagent's language, which the main thread's prompt does not reach.
const PROGRESS_NOTES: Record<Language, string> = {
  en: `\n\nProgress reporting: call ${PROGRESS_TOOL} once at the start with {task, total, done: 0, step}, then after each step with done + 1 and a short name for the next step.`,
  'pt-BR': `\n\nRelato de progresso: chame ${PROGRESS_TOOL} uma vez no começo com {task, total, done: 0, step} e depois de cada passo com done + 1 e um nome curto para o próximo passo. Escreva suas mensagens e o relatório final em português do Brasil; código, identificadores e conteúdo de arquivos mantêm o idioma que o projeto já usa.`,
};
export const progressNote = () => PROGRESS_NOTES[modelLanguage()];
// Saved prompts end with the note of either language.
export function withoutProgressNote(text: string) {
  const note = Object.values(PROGRESS_NOTES).find((n) => text.endsWith(n));
  return note ? text.slice(0, -note.length) : text;
}

// A sync throw in a timer callback reaches uncaughtException, which nothing handles, and stops the server.
export function guard(what: string, fn: () => void) {
  try {
    fn();
  } catch (err) {
    console.error(`${what} failed:`, err);
  }
}

// Cap for the per-session id and prompt memories that tell Remote Control turns apart.
export const ID_CAP = 200;
export function capAdd(set: Set<string>, id: string) {
  set.add(id);
  if (set.size > ID_CAP) set.delete(set.values().next().value!);
}
