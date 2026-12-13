import type { ClientMessage } from '../../../server/protocol.ts';
import { send } from '../socket.ts';

export type ContentSend = Extract<ClientMessage, { type: 'content-providers-load' | 'content-provider-set' | 'content-assets-load' | 'content-asset-note' | 'content-job-answer' | 'content-job-cancel' | 'review-answer' }>;

// Every content message goes out here, so a dev fixture can answer in the server's place.
let mock: ((m: ContentSend) => void) | null = null;
export const setContentMock = (fn: typeof mock) => void (mock = fn);
export function ctSend(m: ContentSend) {
  if (mock) {
    mock(m);
    return true;
  }
  return send(m);
}
