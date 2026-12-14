import { createHash } from 'node:crypto';
import { homedir } from 'node:os';
import { basename, resolve } from 'node:path';

export const contentRoot = resolve(process.env.CW_CONTENT_DIR || resolve(homedir(), '.local/share/tarcsweb/content'));
export function projectOf(folder: string) {
  const path = resolve(folder);
  const slug = basename(path).toLowerCase().replace(/[^a-z0-9]+/g, '-').slice(0, 80) || 'project';
  return slug + '-' + createHash('sha256').update(path).digest('hex').slice(0, 12);
}
