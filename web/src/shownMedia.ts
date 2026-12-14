import type { Item } from './store.ts';

// Where relative and ~ paths in tool rows point: the session folder and the home folder ('' when not known).
export type PathRoot = { cwd: string; home: string };

const ASSET_FILE = /\/assets\/([0-9a-f-]{36})\/r(\d+)\.\w+$/i;
const HOME_DIR = /^\/(?:home|Users)\/[^/]+(?=\/)|^\/root(?=\/)/;
// A line that is only an absolute image path, or a Markdown image of one: what a reply draws as a picture (mdBlocks.ts).
const IMAGE_LINE = String.raw`^\s*(?:[-*]\s+)?(\/.+\.(?:png|jpe?g|webp|gif))\s*$|!\[[^\]\n]*\]\(<?((?:\/|~\/)[^)>\n]+)>?\)`;
const IMAGE_LINES = new RegExp(IMAGE_LINE, 'gim');
const HAS_IMAGE_LINE = new RegExp(IMAGE_LINE, 'im');

// Every name one file goes by: its absolute path, the same under ~, and a content asset's id and revision.
function fileKeys(path: string, root: PathRoot | null): string[] {
  let p = path.trim();
  if (p.startsWith('~/') && root?.home) p = root.home + p.slice(1);
  else if (!p.startsWith('/') && !p.startsWith('~/') && root?.cwd) p = `${root.cwd}/${p.replace(/^\.\//, '')}`;
  const keys = [p];
  const home = root?.home && p.startsWith(root.home + '/') ? root.home : HOME_DIR.exec(p)?.[0];
  if (home) keys.push('~' + p.slice(home.length));
  const asset = ASSET_FILE.exec(p);
  if (asset) keys.push(`asset:${asset[1]}:${asset[2]}`);
  return keys;
}

// The files a row draws while the agent works, each with all its keys; null when it draws none or still waits on the user.
export function mediaOf(it: Item, root: PathRoot | null): string[][] | null {
  if (it.kind === 'tool') return it.name === 'Read' && it.result?.img ? [fileKeys(it.summary, root)] : null;
  if (it.kind !== 'rich' || it.relay || it.replaced || !it.result || it.result.error) return null;
  const d = it.detail;
  if (d.kind === 'picture' || d.kind === 'image') return it.result.images?.length ? it.result.images.map((g) => fileKeys(g.path, root)) : null;
  if (d.kind === 'content-job') {
    const job = it.result.job ?? d.job;
    return job.assetId && job.revision ? [[`asset:${job.assetId}:${job.revision}`]] : null;
  }
  if (d.kind === 'review') return d.review.candidates.length ? d.review.candidates.map((c) => [`asset:${c.id}:${c.revision}`, ...fileKeys(c.path, root)]) : null;
  return null;
}

// Keys of the files a row hands to the user: show_image, content_review, an image line in a reply.
export function deliveredBy(it: Item, root: PathRoot | null): string[] {
  if (it.kind === 'agent') return HAS_IMAGE_LINE.test(it.text) ? [...it.text.matchAll(IMAGE_LINES)].flatMap((m) => fileKeys(m[1] ?? m[2], root)) : [];
  if (it.kind !== 'rich' || it.relay || it.replaced) return [];
  const d = it.detail;
  if (d.kind === 'picture') return it.result && !it.result.error ? (it.result.images ?? []).flatMap((g) => fileKeys(g.path, root)) : [];
  if (d.kind === 'review') return d.review.candidates.flatMap((c) => [`asset:${c.id}:${c.revision}`, ...fileKeys(c.path, root)]);
  return [];
}

export const hasImageLine = (text: string) => HAS_IMAGE_LINE.test(text);

// True when every file of the row is shown again later in its turn.
export const shownLater = (media: string[][] | null, later: Set<string>) => !!media && media.every((keys) => keys.some((k) => later.has(k)));

// The one-line label of a folded row: the file name, or the card's own title.
export function shownName(it: Item): string {
  const base = (p: string) => p.split('/').pop() || p;
  if (it.kind === 'tool') return base(it.summary);
  if (it.kind !== 'rich') return '';
  const d = it.detail;
  if (d.kind === 'content-job') return d.job.title;
  if (d.kind === 'review') return d.review.title;
  const images = it.result?.images ?? [];
  return images.length > 1 ? `${base(images[0].path)} +${images.length - 1}` : base(images[0]?.path ?? '');
}
