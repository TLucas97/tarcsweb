import { create } from 'zustand';
import type { PairOpen, SessionSummary } from '../../server/protocol.ts';
import { resumeSession } from './actions.ts';
import { isAnswering, markAnswering } from './answering.ts';
import { tr } from './i18n.ts';
import { onPairSet, openSession, send } from './socket.ts';
import { patchSummary, useStore } from './store.ts';

// Paired sessions: one session (the controller) writes messages the user sends to others (its targets).

export const controlsOf = (r: SessionSummary | undefined) => (r?.pair && 'controls' in r.pair ? r.pair.controls : []);
export const controllerOf = (r: SessionSummary | undefined) => (r?.pair && 'by' in r.pair ? r.pair.by : undefined);
export const canControl = (r: SessionSummary | undefined) => !!r && (r.accountId ?? 'main') === 'main' && !controllerOf(r);
export const autopilotOf = (r: SessionSummary | undefined) => !!(r?.pair && 'controls' in r.pair && r.pair.autopilot);

export type OpenValues = Omit<PairOpen, 'instruction'>;

// Main keeps its stock name until the user changes it, so that one follows the language.
export const accountLabel = (r: Pick<SessionSummary, 'accountId' | 'accountName'> | undefined) =>
  r?.accountId === 'main' && r.accountName === 'Personal' ? tr('Personal') : r?.accountName;

const notConnected = () => useStore.setState({ notice: tr('Not connected'), noticeInfo: false });

// A session as the open tabs or the saved list know it.
export function usePeer(id: string): { row?: SessionSummary; name?: string; account?: string } {
  const row = useStore((s) => s.roster.find((r) => r.id === id));
  const saved = useStore((s) => (row ? undefined : s.past));
  const past = saved?.find((p) => p.id === id);
  return { row, name: row?.name ?? past?.name, account: accountLabel(row ?? past) };
}

export function openPeer(id: string) {
  if (useStore.getState().roster.some((r) => r.id === id)) openSession(id);
  else resumeSession(id);
}

// Answers come back in order, so each one settles the oldest save of its controller.
const PAIR_WAIT_MS = 8000;
const waiting = new Map<string, ((error: string | null) => void)[]>();
onPairSet((m) => waiting.get(m.sessionId)?.shift()?.(m.error));

// Resolves with the server's error, or null once saved.
export function savePair(sessionId: string, targets: string[]): Promise<string | null> {
  if (!send({ type: 'pair-set', sessionId, targets })) return Promise.resolve(tr('Not connected'));
  return new Promise((done) => {
    const queue = waiting.get(sessionId) ?? [];
    waiting.set(sessionId, queue);
    const timer = setTimeout(() => {
      queue.splice(queue.indexOf(settle), 1);
      done(tr('The server did not answer'));
    }, PAIR_WAIT_MS);
    const settle = (error: string | null) => {
      clearTimeout(timer);
      done(error);
    };
    queue.push(settle);
  });
}

// The rows change at once, so the pane is there to show; the server's next list corrects them.
export function showPair(id: string, targets: string[]) {
  for (const t of controlsOf(useStore.getState().roster.find((r) => r.id === id))) if (!targets.includes(t)) patchSummary(t, { pair: undefined });
  for (const t of targets) patchSummary(t, { pair: { by: id } });
  const autopilot = autopilotOf(useStore.getState().roster.find((r) => r.id === id));
  patchSummary(id, { pair: targets.length || autopilot ? { controls: targets, ...(autopilot && { autopilot: true as const }) } : undefined });
}

export async function unpair(controller: string, target: string) {
  const was = controlsOf(useStore.getState().roster.find((r) => r.id === controller));
  const left = was.filter((t) => t !== target);
  showPair(controller, left);
  const error = await savePair(controller, left);
  if (!error) return;
  showPair(controller, was);
  useStore.setState({ notice: error, noticeInfo: false });
}

// What the user typed over a draft, by its id; outlives the row, which unmounts on a long scroll or a session switch.
const EDITS_MAX = 30;
export const useDraftEdits = create<Record<string, string>>(() => ({}));
export const editDraft = (id: string, text: string) =>
  useDraftEdits.setState(({ [id]: _, ...rest }) => ({ ...Object.fromEntries(Object.entries(rest).slice(1 - EDITS_MAX)), [id]: text }), true);

// A pending draft moved to another target, or an open draft's folder, model and worktree changed; a refusal lands as its error.
export function retargetDraft(sessionId: string, id: string, patch: { target: string } | { open: OpenValues }) {
  if (!send({ type: 'pair-retarget', sessionId, id, ...patch })) notConnected();
}

// The composer popover: the agent drafts a paired session with these values; false when the socket is down.
export function requestOpen(sessionId: string, open: OpenValues, text: string) {
  if (send({ type: 'pair-open-request', sessionId, open, text })) return true;
  notConnected();
  return false;
}

// Flips at once; the server's next roster carries the saved value.
export function setAutopilot(sessionId: string, on: boolean) {
  const row = useStore.getState().roster.find((r) => r.id === sessionId);
  if (!send({ type: 'pair-autopilot', sessionId, on })) return notConnected();
  if (row?.pair && 'controls' in row.pair) patchSummary(sessionId, { pair: { controls: row.pair.controls, ...(on ? { autopilot: true as const } : {}) } });
}

// A result saved before summaries existed: its first 3 lines, without Markdown marks.
export function summaryOf(text: string) {
  return text.replace(/```[^]*?```/g, '').split('\n')
    .map((l) => l.replace(/^\s*(?:#+|[-*+]|\d+\.|>)\s*/, '').replace(/\*\*|__/g, '').trim())
    .filter((l) => l && !l.startsWith('|') && !l.startsWith('[Image:')).slice(0, 3);
}

// Sends at most one answer per draft; the buttons stay off until its new state lands.
export function answerDraft(sessionId: string, id: string, text: string | null) {
  if (isAnswering(id)) return;
  if (!send(text === null ? { type: 'pair-discard', sessionId, id } : { type: 'pair-send', sessionId, id, text })) return notConnected();
  markAnswering(id);
}
