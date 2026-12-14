import { z } from 'zod';
import { REVIEW_CANDIDATES_MAX, REVIEW_COMMENTS_MAX, type ReviewAnswer, type ReviewSpec } from '../protocol.ts';
import { say } from '../modelText.ts';
import { tr } from '../i18n.ts';
import { ContentError } from './providers/types.ts';

const unit = z.number().min(0).max(1);
const sample = z.number().int().nonnegative();
const anchor = z.discriminatedUnion('kind', [
  z.object({ kind: z.literal('time'), ptsUs: sample, streamId: sample.optional() }),
  z.object({ kind: z.literal('time-range'), startUs: sample, endUs: sample, streamId: sample.optional() }),
  z.object({ kind: z.literal('range'), startSample: sample, endSample: sample, sampleRate: z.number().int().positive() }),
  z.object({ kind: z.literal('point'), x: unit, y: unit, w: unit.optional(), h: unit.optional() }),
]);
const id = z.string().min(1).max(200);
const revision = z.number().int().positive();
const ref = z.object({ assetId: id, revision });
const text = z.string().max(4000);
export const reviewAnswer = z.object({
  note: text.optional(),
  pick: z.object({ id, at: sample, chosen: id, chosenRevision: revision.optional(), candidates: z.array(ref).max(REVIEW_CANDIDATES_MAX), note: text.optional() }).optional(),
  comments: z.array(ref.extend({ id, at: sample, text, author: z.literal('owner'), resolved: z.boolean().optional(),
    anchors: z.array(anchor).max(2) })).max(REVIEW_COMMENTS_MAX),
});

type Open = { session: string; alive: () => boolean; finish: (answer?: ReviewAnswer) => boolean; detach: () => void };
const open = new Map<string, Open>(); // Up to 64 open reviews; detached ones of closed tabs go first.

// Stop and turn ends end the call but leave the card open: a later answer reaches the agent another way (see askReview).
export function cancelReviews(session: string) {
  for (const review of [...open.values()]) if (review.session === session) review.detach();
}

export function answerReview(session: string, id: string, answer?: ReviewAnswer) {
  return open.get(JSON.stringify([session, id]))?.finish(answer);
}

// The pick names exactly one candidate (by revision when one asset shows twice) and comments sit on candidates.
function accept(spec: ReviewSpec, answer: ReviewAnswer) {
  const { pick, comments } = answer;
  const chosen = pick ? spec.candidates.filter(c => c.id === pick.chosen && (pick.chosenRevision === undefined || c.revision === pick.chosenRevision)) : [];
  if (spec.pick && !pick || pick && chosen.length !== 1) return false;
  if (comments.some(m => !spec.candidates.some(c => c.id === m.assetId && c.revision === m.revision)
    || m.anchors.some(a => a.kind === 'range' && a.endSample <= a.startSample || a.kind === 'time-range' && a.endUs <= a.startUs))) return false;
  if (pick) {
    pick.candidates = spec.candidates.map(c => ({ assetId: c.id, revision: c.revision }));
    pick.chosenRevision = chosen[0]!.revision;
  }
  return true;
}

// answer settles with the owner's answer, or null when the card closed or the call ended first.
// onClose runs once the card closes; late: the call had already ended, so nothing awaits the answer.
// ready(): the candidates are loaded and the card is shown; before that, an ended call closes the card too.
export function askReview(session: string, id: string, spec: ReviewSpec, opts: {
  signal?: AbortSignal; alive: () => boolean; onClose: (answer: ReviewAnswer | null, late: boolean) => void;
}) {
  const key = JSON.stringify([session, id]);
  if (open.size >= 64) for (const [k, review] of open) if (!review.alive()) open.delete(k);
  if (open.size >= 64 || open.has(key)) throw new ContentError(tr('Too many pending reviews.'));
  const { signal } = opts;
  let shown = false;
  let late = false;
  let settle!: (answer: ReviewAnswer | null) => void;
  const answer = new Promise<ReviewAnswer | null>(resolve => { settle = resolve; });
  function finish(given?: ReviewAnswer) {
    if (given && !(shown && accept(spec, given))) return false;
    open.delete(key);
    signal?.removeEventListener('abort', detach);
    settle(given ?? null);
    opts.onClose(given ?? null, late);
    return true;
  }
  function detach() {
    signal?.removeEventListener('abort', detach);
    if (!shown) return void finish();
    late = true;
    settle(null);
  }
  open.set(key, { session, alive: opts.alive, finish, detach });
  if (signal?.aborted) detach();
  else signal?.addEventListener('abort', detach, { once: true });
  return { answer, ready: () => { shown = true; } };
}

export function feedback(spec: ReviewSpec, answer: ReviewAnswer) {
  const describe = (id: string, revision?: number) => {
    const c = spec.candidates.find(a => a.id === id && (!revision || revision === a.revision))!;
    return c.path + ' (r' + c.revision + ')';
  };
  const pick = answer.pick;
  const lines = [pick && say('Chosen: ', 'Escolha: ') + describe(pick.chosen, pick.chosenRevision), pick?.note, answer.note];
  for (const comment of answer.comments) {
    const anchors = comment.anchors.map(a => {
      if (a.kind === 'time') return say('video at ', 'vídeo em ') + (a.ptsUs / 1e6).toFixed(2) + ' s';
      if (a.kind === 'time-range') return say('video ', 'vídeo ') + (a.startUs / 1e6).toFixed(2) + '–' + (a.endUs / 1e6).toFixed(2) + ' s';
      if (a.kind === 'range') return say('audio ', 'áudio ') + (a.startSample / a.sampleRate).toFixed(2) + '–' + (a.endSample / a.sampleRate).toFixed(2) + ' s';
      const region = a.w === undefined ? '' : ' w=' + a.w + ' h=' + a.h;
      return say('image point ', 'ponto da imagem ') + 'x=' + a.x + ' y=' + a.y + region;
    });
    lines.push([describe(comment.assetId, comment.revision), ...anchors, comment.text].join(' · '));
  }
  return lines.filter(Boolean).join('\n') || say('Approved without comments.', 'Aprovado sem comentários.');
}
