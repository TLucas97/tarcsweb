import { readFileSync, readdirSync } from 'node:fs';
import { config } from './config.ts';

const dir = new URL('./locales/pt-BR/', import.meta.url);
const catalog: Record<string, string> = Object.assign({}, ...readdirSync(dir).filter((f) => f.endsWith('.json'))
  .map((f) => JSON.parse(readFileSync(new URL(f, dir), 'utf8')) as Record<string, string>));

// Text the user reads (toasts, errors, notifications); the English text is the key, as in web/src/i18n.ts.
// Call it when the text is sent, not at module load: the language changes live.
export function tr(key: string, vars: Record<string, string | number> = {}) {
  const text = (config.language === 'pt-BR' ? catalog[key] : undefined) ?? key.split('##', 1)[0]!;
  return text.replace(/\{(\w+)\}/g, (m, k: string) => String(vars[k] ?? m));
}

export function formatNumber(value: number, options?: Intl.NumberFormatOptions) {
  return value.toLocaleString(config.language === 'pt-BR' ? 'pt-BR' : 'en-US', options);
}
