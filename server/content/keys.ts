import { execFile } from 'node:child_process';
import { mkdir, readFile, rename, rm, writeFile } from 'node:fs/promises';
import { randomUUID } from 'node:crypto';
import { homedir } from 'node:os';
import { join } from 'node:path';
import type { ContentProvider } from './providers/types.ts';

const dir = join(homedir(), '.config/tarcsweb/keys');

function secret(provider: ContentProvider, action: 'lookup' | 'store' | 'clear', value?: string) {
  const args = [action, ...(action === 'store' ? ['--label=tarcsweb ' + provider.label] : []),
    'service', process.env.CW_CONTENT_KEY_SERVICE || 'tarcsweb', 'account', provider.keyAccount];
  return new Promise<string | null>((resolve) => {
    const child = execFile('secret-tool', args, { timeout: 8000, maxBuffer: 16384 }, (error, stdout, stderr) => {
      if (!error) return resolve(stdout.trim());
      resolve(error.code === 1 && !stderr && action !== 'store' ? '' : null);
    });
    child.stdin?.on('error', () => resolve(null)).end(value);
  });
}

export async function readKey(provider: ContentProvider) {
  if (provider.keyAccount) {
    try {
      const value = (await readFile(join(dir, provider.id), 'utf8')).trim();
      return { key: 'file' as const, value };
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== 'ENOENT') throw e;
    }
    const value = await secret(provider, 'lookup');
    if (value) return { key: 'keyring' as const, value };
  }
  return { key: 'missing' as const, value: '' };
}

export async function setKey(provider: ContentProvider, value: string | null) {
  if (!provider.keyAccount) throw new Error('No key account');
  const file = join(dir, provider.id);
  if (!value) {
    const cleared = await secret(provider, 'clear');
    if (cleared === null && (await readKey(provider)).key !== 'file') throw new Error('Keyring unavailable');
    await rm(file, { force: true });
  } else if (await secret(provider, 'store', value) !== null) {
    await rm(file, { force: true });
  } else {
    await mkdir(dir, { recursive: true, mode: 0o700 });
    const tmp = file + '.' + randomUUID();
    await writeFile(tmp, value, { mode: 0o600, flag: 'wx' });
    await rename(tmp, file);
  }
}
