import { create } from 'zustand';
import { send } from './socket.ts';
import type { ServerMessage } from '../../server/protocol.ts';

type Reply<T extends string> = Extract<ServerMessage, { type: T }>;
export type EnvReply = Omit<Reply<'link-env-result'>, 'type'>;
export type SecretReply = Omit<Reply<'link-secret-result'>, 'type'> & { n: number };

// Replies that go to the asking socket only. Secret values never land here: reveal() hands them to the caller.
export const useLinkReplies = create<{ env: Record<string, EnvReply>; secret: Record<string, SecretReply> }>(() => ({ env: {}, secret: {} }));

const waiting = new Map<string, { calls: ((v: string | null) => void)[]; timer: number }>();
const REVEAL_MS = 5000;

// A secret's value from the server, or null when it expired, is gone or no answer comes in time.
export function reveal(sessionId: string, itemId: string): Promise<string | null> {
  const key = `${sessionId}\n${itemId}`;
  return new Promise((done) => {
    const ask = waiting.get(key);
    if (ask) return void ask.calls.push(done);
    if (!send({ type: 'link-reveal', sessionId, itemId })) return done(null);
    waiting.set(key, { calls: [done], timer: window.setTimeout(() => settle(key, null), REVEAL_MS) });
  });
}

function settle(key: string, value: string | null) {
  const ask = waiting.get(key);
  if (!ask) return;
  waiting.delete(key);
  clearTimeout(ask.timer);
  ask.calls.forEach((done) => done(value));
}

// Each .env attempt starts from a clean slate, so whatever lands next is its answer.
export function clearEnv(itemId: string) {
  useLinkReplies.setState((s) => {
    if (!(itemId in s.env)) return s;
    const { [itemId]: _gone, ...env } = s.env;
    return { env };
  });
}

let secretN = 0;
export function applyLinkReply(msg: Reply<'link-reveal'> | Reply<'link-env-result'> | Reply<'link-secret-result'>) {
  if (msg.type === 'link-reveal') return settle(`${msg.sessionId}\n${msg.itemId}`, msg.value);
  if (msg.type === 'link-env-result') {
    const { type: _t, ...r } = msg;
    return useLinkReplies.setState((s) => ({ env: { ...s.env, [msg.itemId]: r } }));
  }
  const { type: _t, ...r } = msg;
  useLinkReplies.setState((s) => ({ secret: { ...s.secret, [msg.sessionId]: { ...r, n: ++secretN } } }));
}
