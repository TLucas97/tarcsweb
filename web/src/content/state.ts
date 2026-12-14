import { create } from 'zustand';
import type { ContentAssetView, ContentJob, ContentProviderView, ServerMessage } from '../../../server/protocol.ts';
import { locale, tr } from '../i18n.ts';

// socket.ts hands these here; this file imports nothing from it, so there is no cycle.
export type ContentMessage = Extract<ServerMessage, { type: 'content-providers' | 'content-assets' | 'content-asset' | 'content-job' }>;

// lists: each folder's asset ids, newest first, keyed by folder so a late answer never replaces another folder's list.
// byId: the assets those lists name, plus a few loose ones (job results, other projects).
export type AssetList = { project: string; ids: string[] };
type Content = {
  providers: ContentProviderView[] | null;
  replies: Record<string, string | null>;
  lists: Record<string, AssetList>;
  byId: Record<string, ContentAssetView>;
  jobs: Record<string, ContentJob>;
};
export const useContent = create<Content>(() => ({ providers: null, replies: {}, lists: {}, byId: {}, jobs: {} }));

// Jobs seen this page life; the oldest drop first.
const JOBS_MAX = 200;
// Folder lists kept (least recently answered drops first), the newest assets per list, and loose assets outside lists.
const LISTS_MAX = 4;
const LIST_MAX = 300;
const LOOSE_MAX = 100;
const REPLIES_MAX = 20;

// Keeps every asset a list names and only the newest loose ones, so the index and the lists never disagree.
function prune(lists: Record<string, AssetList>, byId: Record<string, ContentAssetView>) {
  const named = new Set(Object.values(lists).flatMap((l) => l.ids));
  const loose = Object.keys(byId).filter((id) => !named.has(id));
  if (loose.length <= LOOSE_MAX) return byId;
  const out = { ...byId };
  for (const id of loose.slice(0, loose.length - LOOSE_MAX)) delete out[id];
  return out;
}
const trim = <T,>(rec: Record<string, T>, max: number) => {
  const keys = Object.keys(rec);
  if (keys.length <= max) return rec;
  const out = { ...rec };
  for (const k of keys.slice(0, keys.length - max)) delete out[k];
  return out;
};

export function applyContent(m: ContentMessage) {
  const s = useContent.getState();
  switch (m.type) {
    case 'content-providers':
      return useContent.setState({ providers: m.providers, ...(m.reply ? { replies: trim({ ...s.replies, [m.reply.id]: m.reply.error }, REPLIES_MAX) } : {}) });
    case 'content-assets': {
      const newest = [...m.assets].sort((a, b) => b.updatedAt - a.updatedAt).slice(0, LIST_MAX);
      const byId = { ...s.byId };
      for (const a of newest) byId[a.id] = a;
      const { [m.folder]: _old, ...others } = s.lists;
      const lists = trim({ ...others, [m.folder]: { project: m.project, ids: newest.map((a) => a.id) } }, LISTS_MAX);
      return useContent.setState({ lists, byId: prune(lists, byId) });
    }
    case 'content-asset': {
      const a = m.asset;
      let lists = s.lists;
      for (const [folder, l] of Object.entries(s.lists)) {
        if (l.project === a.project) lists = { ...lists, [folder]: { ...l, ids: [a.id, ...l.ids.filter((id) => id !== a.id)].slice(0, LIST_MAX) } };
      }
      // Re-inserted at the end, so a loose asset that just changed is the last to drop.
      const { [a.id]: _old, ...rest } = s.byId;
      return useContent.setState({ lists, byId: prune(lists, { ...rest, [a.id]: a }) });
    }
    case 'content-job': {
      const { [m.job.id]: _old, ...rest } = s.jobs;
      return useContent.setState({ jobs: trim({ ...rest, [m.job.id]: m.job }, JOBS_MAX) });
    }
  }
}

const fmt = new Intl.NumberFormat(locale, { style: 'currency', currency: 'USD', currencyDisplay: 'symbol', minimumFractionDigits: 2, maximumFractionDigits: 2 });
const fine = new Intl.NumberFormat(locale, { style: 'currency', currency: 'USD', currencyDisplay: 'symbol', minimumFractionDigits: 2, maximumFractionDigits: 4 });
// Micro-USD to "US$ 1.20"; sums under a cent keep up to four decimals so they never read as zero.
export const usd = (micro: number) => (micro > 0 && micro < 10_000 ? fine : fmt).format(micro / 1e6);

// Provider names before the provider list has loaded (it loads with Settings).
const NAMES: Record<string, string> = { pika: 'Pika', elevenlabs: 'ElevenLabs', fake: 'Fake' };
export const useProviderName = (id: string) => useContent((s) => s.providers?.find((p) => p.id === id)?.label) ?? NAMES[id] ?? id;

export const bytesText = (b: number) => (b < 1024 ? `${b} B` : b < 1 << 20 ? `${Math.round(b / 1024)} KB` : `${(b / (1 << 20)).toFixed(1)} MB`);

const clock = (t: number) => new Date(t).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' });
export const when = (t: number) => (new Date(t).toDateString() === new Date().toDateString()
  ? tr('today {time}', { time: clock(t) })
  : `${new Date(t).toLocaleDateString(locale, { day: 'numeric', month: 'short' })} ${clock(t)}`);

// Fixtures for captures (window.__ct); never in a production build.
if (import.meta.env.DEV) void import('./dev.ts');

// m:ss.cc, for anchors.
export function stamp(seconds: number) {
  const cs = Math.max(0, Math.round(seconds * 100));
  return `${Math.floor(cs / 6000)}:${String(Math.floor(cs / 100) % 60).padStart(2, '0')}.${String(cs % 100).padStart(2, '0')}`;
}
