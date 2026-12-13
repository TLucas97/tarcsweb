import { createHash, randomUUID } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { mkdir, readFile, readdir, rename, rm, stat, writeFile } from 'node:fs/promises';
import { extname, join } from 'node:path';
import { contentMedia, localUrl } from '../files.ts';
import { tr } from '../i18n.ts';
import type { ContentAssetView, ContentJob, ContentRevisionView, ReviewAnswer, ReviewSpec } from '../protocol.ts';
import { ContentError, type ProviderFile, type SavedVoice } from './providers/types.ts';
import { contentRoot, projectOf } from './paths.ts';

function directory(project: string) {
  if (!/^[a-z0-9-]+-[a-f0-9]{12}$/.test(project)) throw new Error('Invalid project');
  return join(contentRoot, project);
}

export async function projectInfo(folder: string) {
  const project = projectOf(folder);
  const root = directory(project);
  const brand = join(root, 'brand');
  const voices = join(brand, 'voices');
  const batches = join(root, 'batches');
  const today = new Date();
  const batch = join(batches, [today.getFullYear(), today.getMonth() + 1, today.getDate()].map(n => String(n).padStart(2, '0')).join('-'));
  await Promise.all([voices, batch, join(root, 'reviews'), join(root, 'assets')].map(path => mkdir(path, { recursive: true })));
  const records = (await readdir(voices)).filter(name => name.endsWith('.json'));
  const savedVoices: SavedVoice[] = await Promise.all(records.map(async name => JSON.parse(await readFile(join(voices, name), 'utf8'))));
  return { folder, project, root, brand: join(brand, 'brand.md'), strategy: join(brand, 'strategy.md'),
    voices, savedVoices, batches, batch };
}

export async function saveVoice(job: ContentJob, voice: SavedVoice) {
  const voices = join(directory(job.project), 'brand', 'voices');
  await mkdir(voices, { recursive: true });
  const path = join(voices, job.id + '.json');
  await replaceJson(path, { ...voice, provider: job.provider });
  return path;
}

export async function readList<T>(path: string): Promise<T[]> {
  try {
    return JSON.parse(await readFile(path, 'utf8'));
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code === 'ENOENT') return [];
    throw e;
  }
}

export async function replaceJson(path: string, data: unknown) {
  const tmp = path + '.' + randomUUID();
  await writeFile(tmp, JSON.stringify(data), { mode: 0o600 });
  await rename(tmp, path);
}

export async function assets(project: string) {
  const index = await readList<ContentAssetView>(join(directory(project), 'assets.json'));
  for (const asset of index) for (const rev of asset.revisions) rev.url = localUrl(rev.path);
  return index.sort((a, b) => b.updatedAt - a.updatedAt);
}

// Notes and generations share the same read-modify-write cycle.
let writes: Promise<unknown> = Promise.resolve();
function edit(project: string, change: (index: ContentAssetView[]) => Promise<ContentAssetView[]>) {
  const result = writes.then(async () => {
    const index = await assets(project);
    const changed = await change(index);
    await replaceJson(join(directory(project), 'assets.json'), index);
    return changed;
  });
  writes = result.catch(() => undefined);
  return result;
}

export function addNote(project: string, id: string, text: string, revision?: number) {
  return edit(project, async index => {
    const asset = index.find(a => a.id === id);
    if (!asset || (revision !== undefined && !asset.revisions.some(r => r.revision === revision))) throw new Error('Invalid revision');
    asset.updatedAt = Date.now();
    asset.notes.push({ id: randomUUID(), author: 'owner', text, revision, at: asset.updatedAt });
    return [asset];
  });
}

type LocalFile = { ext: string; path: string; signal?: AbortSignal };
async function publishFile(path: string, file: ProviderFile | LocalFile) {
  const tmp = path + '.' + randomUUID();
  const hash = createHash('sha256');
  let bytes = 0;
  async function* chunks() {
    const data = 'bytes' in file ? [file.bytes] : createReadStream(file.path, { signal: file.signal });
    for await (const chunk of data) {
      bytes += chunk.length;
      hash.update(chunk);
      yield chunk;
    }
  }
  try {
    await writeFile(tmp, chunks(), { flag: 'wx', mode: 0o600 });
    await rename(tmp, path);
    return { bytes, sha256: hash.digest('hex') };
  } catch (error) {
    await rm(tmp, { force: true });
    throw error;
  }
}

export async function saveOutputs(job: ContentJob, files: ProviderFile[], target?: string) {
  const root = directory(job.project);
  const paths: string[] = [];
  if (!files.length) throw new Error('Empty output');
  if (job.kind === 'transcript') {
    const dir = join(root, 'assets', job.id);
    await mkdir(dir, { recursive: true });
    for (const file of files) {
      if (!['.json', '.srt'].includes(file.ext)) throw new Error('Invalid transcript format');
      const path = join(dir, 'r1' + file.ext);
      await publishFile(path, file);
      paths.push(path);
    }
    return { changed: [], paths };
  }
  const kind = job.kind === 'image' || job.kind === 'video' ? job.kind : 'audio';
  const source = { provider: job.provider, model: job.model, costMicroUsd: job.costMicroUsd, jobId: job.id };
  return saveMedia(job.project, job.title, kind, source, files, target);
}

export async function importMedia(project: string, title: string, path: string, target?: string, signal?: AbortSignal) {
  const ext = extname(path).toLowerCase();
  const media = contentMedia(ext);
  if (!media) throw new ContentError(tr('Unsupported media format.'));
  const info = await stat(path);
  if (!info.isFile() || !info.size || info.size > media.max) throw new ContentError(tr('Choose a nonempty file up to {max} MiB.', { max: media.max / 2 ** 20 }));
  const output = await saveMedia(project, title, media.kind, { provider: 'local', costMicroUsd: 0 }, [{ ext, path, signal }], target);
  return output.changed[0];
}

async function saveMedia(project: string, title: string, kind: ContentAssetView['kind'], source: ContentRevisionView['source'],
  files: (ProviderFile | LocalFile)[], target?: string) {
  const root = directory(project);
  const paths: string[] = [];
  const changed = await edit(project, async index => {
    const result: ContentAssetView[] = [];
    for (const [i, file] of files.entries()) {
      const ext = file.ext.replace(/^\./, '').toLowerCase();
      if (!/^[a-z0-9]+$/.test(ext)) throw new Error('Invalid extension');
      const createdAt = Date.now();
      const asset: ContentAssetView | undefined = !i && target ? index.find(a => a.id === target) : {
        id: randomUUID(), project, title, kind, createdAt, updatedAt: createdAt, notes: [], revisions: [],
      };
      if (!asset || asset.kind !== kind) throw new ContentError(tr('Choose an asset of the same type.'));
      const dir = join(root, 'assets', asset.id);
      await mkdir(dir, { recursive: true });
      const revision = asset.revisions.length + 1;
      const path = join(dir, 'r' + revision + '.' + ext);
      const saved = await publishFile(path, file);
      paths.push(path);
      const rev: ContentRevisionView = {
        id: asset.id, revision, path, kind, createdAt, ...saved, url: localUrl(path), source,
      };
      if (!asset.revisions.length) index.push(asset);
      asset.revisions.push(rev);
      asset.updatedAt = createdAt;
      result.push(asset);
    }
    return result;
  });
  return { changed, paths };
}

export async function saveReview(project: string, review: ReviewSpec, answer: ReviewAnswer) {
  const dir = join(directory(project), 'reviews');
  await mkdir(dir, { recursive: true });
  await replaceJson(join(dir, randomUUID() + '.json'), { review, answer });
}
