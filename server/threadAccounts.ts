import { existsSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { DatabaseSync, type StatementSync } from 'node:sqlite';
import { CONFIG_PATH } from './config.ts';
import { tr } from './i18n.ts';

const directory = join(dirname(CONFIG_PATH), 'claude-accounts');
const file = join(directory, 'threads.sqlite');
let db: DatabaseSync | undefined;
let lookup: StatementSync | undefined;
let insert: StatementSync | undefined;

export function threadAccountReader(): (id: string) => string {
  if (!db && !existsSync(file)) return () => 'main';
  db ??= new DatabaseSync(file);
  lookup ??= db.prepare('SELECT owner FROM thread_accounts WHERE id = ?');
  return id => String(lookup!.get(id)?.owner ?? 'main');
}

export const threadAccount = (id: string) => threadAccountReader()(id);

export function pinThread(id: string, owner = 'main') {
  if (owner === 'main') return;
  if (!insert) {
    mkdirSync(directory, { recursive: true, mode: 0o700 });
    db ??= new DatabaseSync(file);
    db.exec('CREATE TABLE IF NOT EXISTS thread_accounts (id TEXT PRIMARY KEY, owner TEXT NOT NULL)');
    insert = db.prepare('INSERT OR IGNORE INTO thread_accounts VALUES (?, ?)');
  }
  if (!insert.run(id, owner).changes && threadAccount(id) !== owner) throw new Error(tr('The target session is unavailable in this Claude account.'));
}
