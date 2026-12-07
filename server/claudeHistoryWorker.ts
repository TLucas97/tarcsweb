import { deleteSession, forkSession, getSessionInfo, getSessionMessages, listSessions, renameSession, tagSession } from '@anthropic-ai/claude-agent-sdk';

export const operations = { deleteSession, forkSession, getSessionInfo, getSessionMessages, listSessions, renameSession, tagSession };
export type HistoryOperation = keyof typeof operations;

if (process.send && process.argv[2] === 'claude-history') {
  process.once('message', async ({ op, args }: { op: HistoryOperation; args: unknown[] }) => {
    try {
      if (!Object.hasOwn(operations, op)) throw new Error('Unknown Claude history operation');
      const value = await Reflect.apply(operations[op], undefined, args);
      process.send!({ value }, () => process.disconnect?.());
    } catch (error) {
      process.send!({ error: error instanceof Error ? error.message : String(error) }, () => process.disconnect?.());
    }
  });
}
