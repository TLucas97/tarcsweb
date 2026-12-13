import type { PastSession } from '../../server/protocol.ts';
import { currentSummary, useStore } from './store.ts';

type State = ReturnType<typeof useStore.getState>;

// Past sessions follow the active session's Claude account; with none open, the main one.
export const activeAccount = (s: State) => currentSummary(s)?.accountId ?? 'main';
export const inAccount = (p: Pick<PastSession, 'accountId'>, account: string) => (p.accountId ?? 'main') === account;

export function useAccountPast(accountOverride?: string) {
  const past = useStore((s) => s.past);
  const account = useStore((s) => accountOverride ?? activeAccount(s));
  return past.filter((p) => inAccount(p, account));
}
