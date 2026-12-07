import { unwatchFile, watchFile } from 'node:fs';
import { fileURLToPath } from 'node:url';
import * as en from '../prompt.ts';
import * as ptBR from '../prompt.pt-BR.ts';
import { LANGUAGES, type Language } from '../config.ts';
import { modelLanguage } from '../modelText.ts';
import { onPerfChange, tuning } from '../profile.ts';

// Every export of prompt.ts, strings widened; typing both modules as this keeps the two files in step.
type Prompts = { [K in keyof typeof en]: (typeof en)[K] extends string ? string : (typeof en)[K] };
const same: (keyof typeof ptBR extends keyof Prompts ? true : false) = true;
void same;

// Re-read on edit, so a reloaded session gets the new prompt without restarting the server.
const live: Record<Language, Prompts> = { en, 'pt-BR': ptBR };
// The prompts in the language picked in Settings, or a live CLI's own inside inLanguage (modelText.ts).
export const livePrompt = () => live[modelLanguage()];

const urls: Record<Language, URL> = { en: new URL('../prompt.ts', import.meta.url), 'pt-BR': new URL('../prompt.pt-BR.ts', import.meta.url) };
const refresh = Object.fromEntries(LANGUAGES.map((l) => [l, () => {
  import(`${urls[l].href}?t=${Date.now()}`).then((m: Prompts) => { live[l] = m; }, () => {});
}])) as Record<Language, () => void>;
const watchPrompt = () => {
  for (const l of LANGUAGES) {
    if (tuning().promptWatch) watchFile(fileURLToPath(urls[l]), { interval: 1500 }, refresh[l]).unref();
    else unwatchFile(fileURLToPath(urls[l]), refresh[l]);
  }
};
watchPrompt();
onPerfChange((profile, prev) => { if (profile !== prev) watchPrompt(); });
