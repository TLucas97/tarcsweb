// Dev only (state.ts loads it under import.meta.env.DEV): window.__ct drives every content state for captures
// without a model turn. mock() answers content messages in the server's place; card() feeds job and review cards.
import type { ContentAssetView, ContentJob, ContentProviderView, ContentRevisionView, ReviewAnswer, RichDetail, ServerMessage } from '../../../server/protocol.ts';
import { applyMessage, useStore } from '../store.ts';
import { applyContent, useContent } from './state.ts';
import { setContentMock, type ContentSend } from './send.ts';
import { openSession, send } from '../socket.ts';

const month = () => { const d = new Date(); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`; };
const PROVIDERS: Record<string, ContentProviderView[]> = {
  missing: [
    { id: 'pika', label: 'Pika', kinds: ['video', 'image'], key: 'missing', capMicroUsd: 30_000_000, spentMicroUsd: 0, reservedMicroUsd: 0, month: month() },
    { id: 'elevenlabs', label: 'ElevenLabs', kinds: ['voice', 'sfx', 'music', 'transcript'], key: 'missing', capMicroUsd: 0, spentMicroUsd: 0, reservedMicroUsd: 0, month: month() },
  ],
  spend: [
    { id: 'pika', label: 'Pika', kinds: ['video', 'image'], key: 'keyring', capMicroUsd: 30_000_000, spentMicroUsd: 8_420_000, reservedMicroUsd: 1_500_000, month: month(), balance: '1,240 credits' },
    { id: 'elevenlabs', label: 'ElevenLabs', kinds: ['voice', 'sfx', 'music', 'transcript'], key: 'file', capMicroUsd: 10_000_000, spentMicroUsd: 1_180_000, reservedMicroUsd: 0, month: month(), balance: '86,300 characters left' },
  ],
  near: [
    { id: 'pika', label: 'Pika', kinds: ['video', 'image'], key: 'keyring', capMicroUsd: 30_000_000, spentMicroUsd: 25_900_000, reservedMicroUsd: 2_000_000, month: month(), balance: '212 credits' },
    { id: 'elevenlabs', label: 'ElevenLabs', kinds: ['voice', 'sfx', 'music', 'transcript'], key: 'keyring', capMicroUsd: 5_000_000, spentMicroUsd: 5_240_000, reservedMicroUsd: 0, month: month(), error: 'Could not read provider details.' },
  ],
};

let seq = 0;
// Feeds an event to the open session as the server would; its seq jumps past the session's own.
function feed(e: Record<string, unknown>) {
  const s = useStore.getState();
  if (!s.current) throw new Error('open a session first');
  seq = Math.max(seq, s.lastSeq) + 1;
  applyMessage({ ...e, sessionId: s.current, seq } as unknown as ServerMessage);
}

const revs = (kind: ContentRevisionView['kind']) => Object.values(useContent.getState().byId).filter((a) => a.kind === kind).map((a) => a.revisions.at(-1)!);

function job(state: ContentJob['state'], over: Partial<ContentJob> = {}): ContentJob {
  return {
    id: over.id ?? crypto.randomUUID(), sessionId: useStore.getState().current, project: 'demo', provider: 'pika', model: 'pika-2.2', kind: 'video',
    title: 'Launch teaser, 16:9', state, estimateMicroUsd: 400_000, createdAt: Date.now(), ...over,
  };
}

// The job card in one state; for done, the newest asset of the job's kind gives the result.
function jobCard(state: ContentJob['state'], kind: 'video' | 'image' | 'audio' = 'video') {
  const asset = Object.values(useContent.getState().byId).find((a) => a.kind === kind);
  const ck = kind === 'audio' ? 'voice' : kind;
  const base = job(state, {
    kind: ck, title: kind === 'video' ? 'Launch teaser, 16:9' : kind === 'image' ? 'Hero still, warm light' : 'Voiceover, take 2',
    provider: kind === 'audio' ? 'elevenlabs' : 'pika', model: kind === 'audio' ? 'eleven_multilingual_v2' : kind === 'image' ? 'pika-image' : 'pika-2.2',
    estimateMicroUsd: kind === 'video' ? 400_000 : 60_000,
    ...(state === 'awaiting-approval' ? { approval: { reason: 'step' as const, text: 'Approve this generation?' } } : {}),
    ...(state === 'running' ? { progress: 0.42 } : {}),
    ...(state === 'done' ? { costMicroUsd: kind === 'video' ? 380_000 : 0, assetId: asset?.id, revision: asset?.revisions.at(-1)?.revision, endedAt: Date.now() } : {}),
    ...(state === 'failed' ? { error: 'Pika rejected the content.', endedAt: Date.now() } : {}),
    ...(state === 'cancelled' ? { endedAt: Date.now() } : {}),
  });
  // The server's card id is "content:" + the tool use id.
  const toolUseId = crypto.randomUUID();
  const detail: RichDetail = { kind: 'content-job', job: { ...base, toolUseId } };
  feed({ type: 'tool', id: `content:${toolUseId}`, name: `mcp__app__content_${kind === 'audio' ? 'voice' : kind}`, verb: '', summary: '', detail });
  if (state === 'done' || state === 'failed' || state === 'cancelled') feed({ type: 'tool-result', id: `content:${toolUseId}`, job: detail.job, error: detail.job.error ?? null });
  return base.id;
}

const CAPTION = 'Your week, planned in one tap.\n\nDrag a task onto a day and the app finds the free slot for it.\n\nTry it free → link in bio';

// revisions: the first image asset's last two revisions (v1 against v2). text: the caption only, no candidates.
function reviewCard(kind: 'image' | 'video' | 'audio' | 'mixed' | 'vertical' | 'revisions' | 'text' = 'image', pick = true, text?: string) {
  // vertical: the 9:16 clip first, letterboxed in the card's 16:9 stage.
  const tall = (r: ContentRevisionView) => /916|seed-2/.test(r.path) ? 0 : 1;
  const twice = Object.values(useContent.getState().byId).find((a) => a.kind === 'image' && a.revisions.length > 1)?.revisions.slice(-2) ?? [];
  const candidates = kind === 'mixed' ? [...revs('image').slice(0, 1), ...revs('video').slice(0, 1), ...revs('audio').slice(0, 1)]
    : kind === 'vertical' ? revs('video').sort((a, b) => tall(a) - tall(b)).slice(0, 2)
    : kind === 'revisions' ? twice
    : kind === 'text' ? []
    : revs(kind).slice(0, 3);
  const id = crypto.randomUUID();
  const words = kind === 'text' ? CAPTION : text;
  const detail: RichDetail = { kind: 'review', review: {
    title: kind === 'text' ? 'Approve the caption' : kind === 'image' ? 'Pick the hero still' : 'Review the cuts',
    ...(kind === 'text' ? {} : { question: 'Which one reads best at thumbnail size?' }),
    pick: kind === 'text' ? false : pick, ...(words ? { text: words } : {}), candidates,
  } };
  feed({ type: 'tool', id, name: 'content_review', verb: '', summary: '', detail });
  return id;
}

// Answers the way the server does, from fixture data.
function mockServer(m: ContentSend) {
  const st = useContent.getState();
  switch (m.type) {
    case 'content-providers-load':
      return setTimeout(() => applyContent({ type: 'content-providers', providers: st.providers ?? PROVIDERS.missing! }), 300);
    case 'content-provider-set': {
      const list = (st.providers ?? []).map((p) => p.id !== m.provider ? p : {
        ...p, ...(m.key !== undefined ? { key: m.key === null ? 'missing' as const : 'keyring' as const } : {}), ...(m.capMicroUsd !== undefined ? { capMicroUsd: m.capMicroUsd } : {}),
      });
      return setTimeout(() => applyContent({ type: 'content-providers', providers: list, reply: { id: m.id, error: null } }), 500);
    }
    case 'content-job-answer':
    case 'content-job-cancel': {
      const j = st.jobs[m.jobId];
      if (!j) return;
      const next: ContentJob = m.type === 'content-job-cancel' || !m.approve ? { ...j, state: 'cancelled', endedAt: Date.now() } : { ...j, state: 'running', progress: 0.1, approval: undefined };
      // Through the store too, as socket.ts routes it, so the card's own row follows.
      return setTimeout(() => {
        applyContent({ type: 'content-job', job: next });
        applyMessage({ type: 'content-job', job: next });
      }, 400);
    }
    case 'review-answer': {
      const id = m.id;
      return setTimeout(() => feed({ type: 'tool-result', id, error: m.answer ? null : 'The user did not answer.', review: m.answer ?? null }), 500);
    }
    default:
      return;
  }
}

const api = {
  providers: (name: keyof typeof PROVIDERS) => applyContent({ type: 'content-providers', providers: PROVIDERS[name]! }),
  // mock(true) also clears the providers so the next open shows the loading state first.
  mock: (on = true) => setContentMock(on ? mockServer : null),
  job: (state: ContentJob['state'], kind?: 'video' | 'image' | 'audio') => {
    const id = jobCard(state, kind);
    // The live store copy lets mock answers move the card.
    const item = Object.values(useStore.getState().items).findLast((it) => it.kind === 'rich' && it.detail.kind === 'content-job' && it.detail.job.id === id);
    if (item?.kind === 'rich' && item.detail.kind === 'content-job') applyContent({ type: 'content-job', job: item.detail.job });
    return id;
  },
  jobUpdate: (id: string, patch: Partial<ContentJob>) => {
    const j = useContent.getState().jobs[id];
    if (!j) return;
    applyContent({ type: 'content-job', job: { ...j, ...patch } });
    applyMessage({ type: 'content-job', job: { ...j, ...patch } });
  },
  review: reviewCard,
  answer: (id: string, review: ReviewAnswer | null) => feed({ type: 'tool-result', id, error: review ? null : 'The user did not answer.', review }),
  assets: (list: ContentAssetView[], folder: string) => applyContent({ type: 'content-assets', folder, project: 'demo', assets: list }),
  // The app's own module instances (a page-side import can get a second copy after HMR).
  load: (folder: string) => send({ type: 'content-assets-load', folder }),
  open: (cwd: string) => send({ type: 'open', cwd }),
  switchTo: (id: string) => openSession(id),
  state: () => ({ current: useStore.getState().current, lists: useContent.getState().lists, assets: Object.keys(useContent.getState().byId).length }),
};
(window as unknown as { __ct: typeof api }).__ct = api;
