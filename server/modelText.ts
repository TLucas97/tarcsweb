import { config, type Language } from './config.ts';

let scoped: Language | null = null;

// The language of text written for a model: the one in Settings, or a live CLI's while inLanguage runs.
export const modelLanguage = () => scoped ?? config.agentLanguage;
export const forModel = <T>(by: Record<Language, T>): T => by[modelLanguage()];

// Text for a model in both languages. Call it when the text is sent or a tool server is built, never into a constant.
export const say = (en: string, pt: string) => (modelLanguage() === 'pt-BR' ? pt : en);

// A subagent's task-notification, shared by the Claude and Codex runners; text.ts and voiceCall.ts match how the summary opens.
export const agentSummary = (who: 'Claude' | 'Codex', name: string, model: string, state: string, error: string | null) => say(
  `${who} agent "${name}" (${model}) ${state === 'done' ? 'completed' : state === 'stopped' ? 'was stopped by the user' : `failed${error ? `: ${error}` : ''}`}`,
  `Agente ${who} "${name}" (${model}) ${state === 'done' ? 'terminou' : state === 'stopped' ? 'foi parado pelo usuário' : `falhou${error ? `: ${error}` : ''}`}`);
export const reportCut = () => say('[cut; the full report is in the agents panel]', '[cortado; o relatório completo está no painel de agentes]');
export const agentResultNote = (who: string, id: string, followUp: string | null) =>
  say(`This is the result of ${who} agent ${id}.`, `Este é o resultado do agente ${who} ${id}.`)
  + (followUp ? say(` Send it a follow-up with ${followUp} if needed.`, ` Mande uma continuação a ele com ${followUp} se precisar.`) : '');

// Runs fn in a CLI's own language, so a fork's prompt and tools match the CLI it copies. fn must be synchronous.
export function inLanguage<T>(language: Language, fn: () => T): T {
  const prev = scoped;
  scoped = language;
  try {
    return fn();
  } finally {
    scoped = prev;
  }
}
