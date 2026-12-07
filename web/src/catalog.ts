// Loaded only in pt-BR. The same files feed the server and the desktop client.
const files = import.meta.glob<Record<string, string>>('../../server/locales/pt-BR/*.json', { eager: true, import: 'default' });
const catalog: Record<string, string> = Object.assign({}, ...Object.values(files));
export default catalog;
