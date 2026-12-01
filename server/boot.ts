import { enableCompileCache } from 'node:module';
import { join } from 'node:path';
import { enrichLoginPath } from './loginPath.ts';

const loginPath = enrichLoginPath();
// Imports are hoisted, so the cache must be on before index.ts and its graph load.
const { CACHE_DIR } = await import('./config.ts');
enableCompileCache(join(CACHE_DIR, 'v8'));
// Browser detection and tool lookup already use PATH during the import.
await loginPath;
if (process.env.CW_SHELL === 'tauri') {
  void import('./userChrome.ts').then(({ findUserChrome }) => findUserChrome());
}
await import('./index.ts');
