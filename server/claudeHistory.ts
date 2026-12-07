import { fork } from 'node:child_process';
import { accountEnv } from './claudeAccounts.ts';
import { operations, type HistoryOperation } from './claudeHistoryWorker.ts';

// The SDK's filesystem operations read CLAUDE_CONFIG_DIR from their own process.
export async function claudeHistory<K extends HistoryOperation>(id: string, op: K, ...args: Parameters<typeof operations[K]>): Promise<Awaited<ReturnType<typeof operations[K]>>> {
  if (id === 'main') return Reflect.apply(operations[op], undefined, args);
  const child = fork(new URL('./claudeHistoryWorker.ts', import.meta.url), ['claude-history'], {
    env: accountEnv(id), execArgv: [], stdio: ['ignore', 'ignore', 'ignore', 'ipc'], timeout: 30_000,
  });
  return new Promise<Awaited<ReturnType<typeof operations[K]>>>((resolve, reject) => {
    child.once('error', reject);
    child.once('exit', () => reject(new Error('Claude history process exited before replying')));
    child.once('message', (reply: { error?: string; value: Awaited<ReturnType<typeof operations[K]>> }) => {
      if (reply.error !== undefined) reject(new Error(reply.error));
      else resolve(reply.value);
    });
    child.send({ op, args });
  });
}
