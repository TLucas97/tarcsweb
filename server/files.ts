import { execFile } from 'node:child_process';
import { createHash, createHmac, randomBytes, randomUUID } from 'node:crypto';
import { accessSync, constants, createReadStream, createWriteStream } from 'node:fs';
import { link, mkdir, open, readdir, readFile, realpath, rename, rm, stat, writeFile } from 'node:fs/promises';
import { delimiter, dirname, extname, isAbsolute, relative, resolve, sep } from 'node:path';
import { Transform } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import { fileURLToPath, pathToFileURL } from 'node:url';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { THUMB_SIDE, type AskedFile, type ReplayInfo, type ReplayPage, type Upload } from './protocol.ts';
import { CACHE_DIR } from './config.ts';
import { contentRoot } from './content/paths.ts';
import { tuning } from './profile.ts';

const MANIFEST_MAX = 1 << 20;
const FILE_MAX = 32 << 20;
const SHOWN_VIDEO_MAX = 64 << 20;
const SHOWN_PDF_MAX = 32 << 20;
const SHOWN_AUDIO_MAX = 16 << 20;
const SESSION_MEDIA_MAX = 1 << 30;
const SESSION_FILES = resolve(CACHE_DIR, 'session-files');
const PAGES_MAX = 60;
const CANVAS = { width: 880, height: 800 };
const TITLE_MAX = 120;

// A long title stops at a word boundary with an ellipsis, never mid-word.
function cutTitle(s: string) {
  if (s.length <= TITLE_MAX) return s;
  const at = s.lastIndexOf(' ', TITLE_MAX - 1);
  return `${s.slice(0, at > TITLE_MAX / 2 ? at : TITLE_MAX - 1).trimEnd()}…`;
}

// A folder a tool call in a live session pointed at; served read-only under an unguessable token.
// themed: the replay.json that granted it has "theme": "auto", so its pages may be served marked dark.
type Grant = { dir: string; owner: string; themed: boolean };
const grants = new Map<string, Grant>();

const TYPES: Record<string, string> = {
  '.html': 'text/html; charset=utf-8', '.htm': 'text/html; charset=utf-8', '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8', '.mjs': 'text/javascript; charset=utf-8', '.json': 'application/json',
  '.svg': 'image/svg+xml', '.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg', '.gif': 'image/gif',
  '.webp': 'image/webp', '.avif': 'image/avif', '.woff': 'font/woff', '.woff2': 'font/woff2', '.ttf': 'font/ttf',
  '.mp4': 'video/mp4', '.webm': 'video/webm', '.mov': 'video/quicktime', '.txt': 'text/plain; charset=utf-8',
  '.pdf': 'application/pdf',
  '.mp3': 'audio/mpeg', '.wav': 'audio/wav',
};

// Media, stylesheets, scripts and iframe pages a render_ui or replay page may pull from disk by file:// URL.
// The replay mod's check mirrors this list to flag what the viewer cannot load.
export const MEDIA = new Set(['.png', '.jpg', '.jpeg', '.gif', '.webp', '.avif', '.svg', '.mp4', '.webm', '.mov', '.woff', '.woff2', '.ttf', '.css', '.js', '.mjs', '.html', '.htm']);
// Served text whose own file:// links are rewritten too, so a shared CSS or JS file can name fonts and images.
const REWRITTEN = new Set(['.html', '.htm', '.css', '.js', '.mjs']);
const FONTS = new Set(['.woff', '.woff2', '.ttf']);
const STATIC_ASSETS = new Map([
  ['/pdfjs/pdf.mjs', 'pdfjs-dist/build/pdf.mjs'],
  ['/pdfjs/pdf.worker.mjs', 'pdfjs-dist/build/pdf.worker.mjs'],
  ['/figure-assets/pele.mjs', 'pele'],
  ['/figure-assets/purify.mjs', 'dompurify'],
  ['/figure-assets/katex.mjs', 'katex/dist/katex.mjs'],
  ['/figure-assets/katex.min.css', 'katex/dist/katex.min.css'],
]);
for (const face of [
  'AMS-Regular', 'Caligraphic-Bold', 'Caligraphic-Regular', 'Fraktur-Bold', 'Fraktur-Regular',
  'Main-Bold', 'Main-BoldItalic', 'Main-Italic', 'Main-Regular', 'Math-BoldItalic', 'Math-Italic',
  'SansSerif-Bold', 'SansSerif-Italic', 'SansSerif-Regular', 'Script-Regular',
  'Size1-Regular', 'Size2-Regular', 'Size3-Regular', 'Size4-Regular', 'Typewriter-Regular',
]) {
  const font = `KaTeX_${face}.woff2`;
  STATIC_ASSETS.set(`/figure-assets/fonts/${font}`, `katex/dist/fonts/${font}`);
}
const PDF_CORS = {
  'access-control-allow-origin': '*',
  'access-control-expose-headers': 'Accept-Ranges, Content-Range, Content-Length',
};
// Local videos (the Browser panel's recordings) may pass FILE_MAX; they stream in ranges.
const VIDEO = new Set(['.mp4', '.webm', '.mov']);
const AUDIO = new Set(['.mp3', '.wav']);
const VIDEO_MAX = 2 * 2 ** 30;

// One "bytes=a-b" range: null for none or one this server ignores (several), false when it lies past the end.
function byteRange(header: string | undefined, size: number): { start: number; end: number } | null | false {
  const m = header ? /^bytes=(\d*)-(\d*)$/.exec(header.trim()) : null;
  if (!m || (!m[1] && !m[2])) return null;
  const start = m[1] ? Number(m[1]) : Math.max(0, size - Number(m[2]));
  const end = m[1] && m[2] ? Math.min(size - 1, Number(m[2])) : size - 1;
  return start <= end && start < size ? { start, end } : false;
}
const SECRET = randomBytes(32);
const sign = (path: string) => createHmac('sha256', SECRET).update(path).digest('base64url').slice(0, 32);

// The browser cannot open file:// from a sandboxed frame, so local media in model HTML goes through /files, signed per path.
export function localUrls(html: string) {
  const urls = process.platform === 'win32' ? /file:\/\/([^"'`()<>\n]+)/g : /file:\/\/(\/[^"'`()<>\n]+)/g;
  return html.replace(urls, (m, raw: string) => {
    const enc = raw.trimEnd();
    let path: string;
    try {
      path = process.platform === 'win32' ? fileURLToPath(`file://${enc}`) : decodeURI(enc);
    } catch {
      return m;
    }
    if (!MEDIA.has(extname(path).toLowerCase()) || path.includes('\0')) return m;
    return `${localUrl(path)}${raw.slice(enc.length)}`;
  });
}

export const localUrl = (path: string) => process.platform === 'win32'
  ? `/files/local/${sign(path)}/${encodeURIComponent(path).replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16)}`)}`
  : `/files/local/${sign(path)}${path.split('/').map(encodeURIComponent).join('/')}`;
// localUrl's inverse, for text that outlives this process: its signatures die with it.
export const fileUrls = (text: string) => process.platform === 'win32'
  ? text.replace(/\/files\/local\/[\w-]{32}\/([^\s"'`<>?#)]+)/g, (_match, path: string) => pathToFileURL(decodeURIComponent(path)).href)
  : text.replace(/\/files\/local\/[\w-]{32}(?=\/)/g, 'file://');

// A signed URL for a local image whose size is already known, so no file read is needed.
export const localImageUrl = (path: string, w: number, h: number) => (w > 0 && h > 0 ? `${localUrl(path)}#wh=${w}x${h}` : localUrl(path));

const IMG_DIR = resolve(CACHE_DIR, 'img');
const IMG_EXT: Record<string, string> = { 'image/png': '.png', 'image/jpeg': '.jpg', 'image/webp': '.webp', 'image/gif': '.gif' };

// Image cache files this process wrote or saw, newest last; the write itself never blocks the caller.
const cached = new Map<string, Promise<void>>();
const CACHED_MAX = 2000;
let imgDir: Promise<unknown> | null = null;

function cacheImage(path: string, b64: string) {
  if (cached.has(path)) return;
  if (cached.size >= CACHED_MAX) cached.delete(cached.keys().next().value!);
  imgDir ??= mkdir(IMG_DIR, { recursive: true });
  const done = imgDir
    .then(() => writeFile(path, Buffer.from(b64, 'base64'), { flag: 'wx' }))
    .catch((err: NodeJS.ErrnoException) => {
      if (err?.code !== 'EEXIST') cached.delete(path);
    });
  cached.set(path, done);
}

// Sent images go to a content-addressed cache so the bubble can open them full size; null when the type is unknown.
export function imageUrl(mime: string | undefined, b64: string): string | null {
  const ext = mime && IMG_EXT[mime];
  if (!ext) return null;
  const path = `${IMG_DIR}/${createHash('sha1').update(b64).digest('hex')}${ext}`;
  cacheImage(path, b64);
  return sized(localUrl(path), Buffer.from(b64.slice(0, HEAD_MAX * 4 / 3), 'base64'));
}

// Every cached image can be rebuilt: transcripts keep the base64 and history rewrites the file on load.
// Signed URLs die with the process, so only files this process handed out (cached) must stay.
const IMG_BYTES = 300 << 20;
// Other servers on this cache (dev, test ports) may have handed out recent files, so those always stay.
const IMG_KEEP_MS = 24 * 3600_000;

// Least recently used first (atime, else mtime) until the folder fits its byte cap.
export async function pruneImages() {
  try {
    const names = await readdir(IMG_DIR);
    const files = (await Promise.all(names.map((n) => {
      const path = `${IMG_DIR}/${n}`;
      return stat(path).then((s) => (s.isFile() ? { path, t: Math.max(s.atimeMs, s.mtimeMs), b: s.size } : null), () => null);
    }))).filter((f) => f !== null).sort((a, b) => a.t - b.t);
    let bytes = files.reduce((s, f) => s + f.b, 0);
    const keepFrom = Date.now() - IMG_KEEP_MS;
    for (const f of files) {
      if (bytes <= IMG_BYTES || f.t >= keepFrom) break;
      if (cached.has(f.path)) continue;
      await rm(f.path, { force: true });
      // Written again by the next imageUrl for it.
      cached.delete(f.path);
      bytes -= f.b;
    }
  } catch {}
}

// A data: URL (a composer thumbnail) stored like any sent image.
export function dataUrlImage(url: string) {
  const m = /^data:(image\/[a-z+.-]+);base64,/.exec(url);
  return m ? imageUrl(m[1], url.slice(m[0].length)) : null;
}

// Enough of the file to find a JPEG's frame header past its metadata.
const HEAD_MAX = 192 << 10;

// Pixel size from the file header, so the page can reserve the image's box before it loads.
export function imageSize(b: Buffer): { w: number; h: number } | null {
  try {
    if (b[0] === 0x89 && b.toString('latin1', 12, 16) === 'IHDR') return { w: b.readUInt32BE(16), h: b.readUInt32BE(20) };
    if (b.toString('latin1', 0, 3) === 'GIF') return { w: b.readUInt16LE(6), h: b.readUInt16LE(8) };
    if (b.toString('latin1', 0, 4) === 'RIFF' && b.toString('latin1', 8, 12) === 'WEBP') {
      const kind = b.toString('latin1', 12, 16);
      if (kind === 'VP8 ') return { w: b.readUInt16LE(26) & 0x3fff, h: b.readUInt16LE(28) & 0x3fff };
      if (kind === 'VP8L') {
        const v = b.readUInt32LE(21);
        return { w: (v & 0x3fff) + 1, h: ((v >> 14) & 0x3fff) + 1 };
      }
      if (kind === 'VP8X') return { w: b.readUIntLE(24, 3) + 1, h: b.readUIntLE(27, 3) + 1 };
      return null;
    }
    if (b[0] === 0xff && b[1] === 0xd8) {
      for (let i = 2; i + 9 < b.length && b[i] === 0xff; ) {
        const m = b[i + 1];
        if (m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc) return { w: b.readUInt16BE(i + 7), h: b.readUInt16BE(i + 5) };
        i += 2 + b.readUInt16BE(i + 2);
      }
    }
  } catch {}
  return null;
}

// The size rides in the fragment, which never reaches the server or changes the signature.
const sized = (url: string, head: Buffer) => {
  const s = imageSize(head);
  return s && s.w > 0 && s.h > 0 ? `${url}#wh=${s.w}x${s.h}` : url;
};

export const inside = (dir: string, path: string) => path === dir || path.startsWith(dir.endsWith(sep) ? dir : dir + sep);

// A reload of the manifest refreshes themed, so an edited opt-in takes effect on the next replay-load.
function grant(dir: string, owner: string, themed: boolean) {
  for (const [token, g] of grants) {
    if (g.dir === dir && g.owner === owner) {
      g.themed = themed;
      return token;
    }
  }
  const token = randomUUID();
  grants.set(token, { dir, owner, themed });
  return token;
}

export function revokeAll(owner: string) {
  for (const [token, g] of grants) if (g.owner === owner) grants.delete(token);
}

const clamp = (v: unknown, min: number, max: number, fallback: number) => {
  const n = typeof v === 'number' && Number.isFinite(v) ? Math.round(v) : fallback;
  return Math.min(max, Math.max(min, n));
};

type ManifestPage = { id: string; title: string; full: string; raw: Record<string, unknown> };

// Parses a replay.json; a string is the error to show. Pages outside the manifest folder are skipped.
// themed: "theme": "auto", the opt-in that lets the pages follow the app's theme.
async function readManifest(manifest: string): Promise<{ title: string; dir: string; pages: ManifestPage[]; themed: boolean } | string> {
  if (!isAbsolute(manifest) || extname(manifest).toLowerCase() !== '.json') return 'The manifest path is not an absolute .json file';
  let real: string;
  try {
    real = await realpath(manifest);
    const st = await stat(real);
    if (!st.isFile() || st.size > MANIFEST_MAX) return 'The manifest is missing or too large';
  } catch {
    return 'The manifest is gone';
  }
  let raw: { title?: unknown; pages?: unknown; theme?: unknown };
  try {
    raw = JSON.parse(await readFile(real, 'utf8'));
  } catch {
    return 'The manifest is not valid JSON';
  }
  if (!Array.isArray(raw.pages) || !raw.pages.length) return 'The manifest has no pages';
  const dir = dirname(real);
  const pages: ManifestPage[] = [];
  for (const [i, p] of (raw.pages as Record<string, unknown>[]).slice(0, PAGES_MAX).entries()) {
    if (typeof p?.file !== 'string') continue;
    const full = resolve(dir, p.file);
    if (!inside(dir, full)) continue;
    pages.push({ id: typeof p.id === 'string' && p.id ? p.id : `P${i + 1}`, title: typeof p.title === 'string' ? cutTitle(p.title) : `P${i + 1}`, full, raw: p });
  }
  const title = typeof raw.title === 'string' && raw.title ? cutTitle(raw.title) : 'Replay';
  return { title, dir, pages, themed: raw.theme === 'auto' };
}

// Reads a replay.json the session's tool call named, and grants its folder (only) to the page iframes.
export async function loadReplay(manifest: string, owner: string): Promise<ReplayInfo> {
  const m = await readManifest(manifest);
  if (typeof m === 'string') return { title: 'Replay', pages: [], error: m };
  const token = grant(m.dir, owner, m.themed);
  const pages: ReplayPage[] = m.pages.map(({ id, title, full, raw: p }) => {
    const fixed = p.width !== undefined || p.height !== undefined;
    return {
      id, title,
      url: `/files/${token}/${relative(m.dir, full).split(sep).map(encodeURIComponent).join('/')}`,
      width: fixed ? clamp(p.width, 320, 1300, CANVAS.width) : CANVAS.width,
      height: fixed ? clamp(p.height, 120, 1300, CANVAS.height) : CANVAS.height,
    };
  });
  const quiz = resolve(m.dir, 'quiz.json');
  const hasQuiz = await stat(quiz).then((s) => s.isFile(), () => false);
  return { title: m.title, pages, error: pages.length ? null : 'No page file is inside the manifest folder', ...(hasQuiz ? { quiz } : {}), ...(m.themed ? { theme: 'auto' as const } : {}) };
}

export type ManifestRender = { id: string; title: string; full: string; width: number; height: number; fixed: boolean; durationMs: number };

// A replay.json's pages with their canvas, for the server-side render a Codex tab's replay tool reports on.
export async function manifestPages(manifest: string): Promise<{ title: string; pages: ManifestRender[]; themed: boolean } | string> {
  const m = await readManifest(manifest);
  if (typeof m === 'string') return m;
  if (!m.pages.length) return 'No page file is inside the manifest folder';
  const pages = m.pages.map(({ id, title, full, raw: p }) => {
    const fixed = p.width !== undefined || p.height !== undefined;
    return {
      id, title, full, fixed,
      width: fixed ? clamp(p.width, 320, 1300, CANVAS.width) : CANVAS.width,
      height: fixed ? clamp(p.height, 120, 1300, CANVAS.height) : CANVAS.height,
      durationMs: clamp(p.duration_ms, 0, 20000, 0),
    };
  });
  return { title: m.title, pages, themed: m.themed };
}

// Input budget for the spoken replay summary; a page past this size is not read at all.
const SPOKEN_TEXT_MAX = 12_000;
const PAGE_HTML_MAX = 2 << 20;
const ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', mdash: '—', ndash: '–', hellip: '…', rarr: '→', larr: '←', middot: '·' };

function pageText(html: string) {
  return html
    .replace(/<(script|style|noscript|template)\b[\s\S]*?<\/\1\s*>/gi, ' ')
    .replace(/<!--[\s\S]*?-->/g, ' ')
    .replace(/<\/?(p|div|li|h[1-6]|tr|br|section|article|header|footer|pre|blockquote|figcaption|dt|dd)\b[^>]*>/gi, '\n')
    .replace(/<\/t[dh]\s*>/gi, ' | ')
    .replace(/<[^>]*>/g, ' ')
    .replace(/&(#x[\da-f]+|#\d+|\w+);/gi, (m, e: string) => {
      if (e[0] !== '#') return ENTITIES[e.toLowerCase()] ?? m;
      const n = e[1] === 'x' || e[1] === 'X' ? parseInt(e.slice(2), 16) : Number(e.slice(1));
      return n > 0 && n <= 0x10ffff ? String.fromCodePoint(n) : m;
    })
    .replace(/[ \t\r\f\v]+/g, ' ')
    .replace(/ *\n\s*/g, '\n')
    .trim();
}

// The readable text of every replay page in order; the shortest pages keep all of theirs and the rest split what is left.
export async function readReplayText(manifest: string): Promise<{ title: string; pages: { title: string; text: string }[] } | null> {
  const m = await readManifest(manifest);
  if (typeof m === 'string') return null;
  const pages = await Promise.all(m.pages.map(async (p) => {
    try {
      const st = await stat(p.full);
      return { title: p.title, text: st.isFile() && st.size <= PAGE_HTML_MAX ? pageText(await readFile(p.full, 'utf8')) : '' };
    } catch {
      return { title: p.title, text: '' };
    }
  }));
  let left = SPOKEN_TEXT_MAX;
  const bySize = pages.map((_, i) => i).sort((a, b) => pages[a]!.text.length - pages[b]!.text.length);
  for (const [k, i] of bySize.entries()) {
    const p = pages[i]!;
    const share = Math.max(0, Math.floor(left / (bySize.length - k)));
    if (p.text.length > share) p.text = `${p.text.slice(0, share).replace(/\s+\S*$/, '')} …`;
    left -= p.text.length;
  }
  return { title: m.title, pages };
}

const RASTER = new Set(['.png', '.jpg', '.jpeg', '.gif', '.webp']);

export function contentMedia(ext: string) {
  if (VIDEO.has(ext)) return { kind: 'video' as const, max: VIDEO_MAX };
  if (AUDIO.has(ext)) return { kind: 'audio' as const, max: SHOWN_AUDIO_MAX };
  if (RASTER.has(ext) || ext === '.avif') return { kind: 'image' as const, max: FILE_MAX };
  return null;
}
const isImage = (h: Buffer) =>
  (h[0] === 0x89 && h.toString('latin1', 1, 4) === 'PNG') || (h[0] === 0xff && h[1] === 0xd8) || h.toString('latin1', 0, 3) === 'GIF' ||
  (h.toString('latin1', 0, 4) === 'RIFF' && h.toString('latin1', 8, 12) === 'WEBP');

// Only the page this server hosts (or Vite's proxy for it); EventSource GETs carry no Origin, only Sec-Fetch-Site.
// An opaque Origin ("null") fails the URL parse and is refused.
export function sameOrigin(req: IncomingMessage) {
  const origin = req.headers.origin;
  if (!origin) return req.headers['sec-fetch-site'] === 'same-origin';
  try {
    return new URL(origin).host === req.headers.host;
  } catch {
    return false;
  }
}

// POST /files/sign {path}: a signed URL for a local raster image the conversation mentions; same-origin pages only.
async function signImage(req: IncomingMessage, res: ServerResponse) {
  const reply = (code: number, body = '') => void res.writeHead(code, { 'content-type': 'application/json' }).end(body);
  if (req.method !== 'POST' || !sameOrigin(req)) return reply(403);
  let body = '';
  for await (const c of req) if ((body += c).length > 4096) return reply(413);
  let path: unknown;
  try {
    path = JSON.parse(body).path;
  } catch {
    return reply(400);
  }
  if (typeof path !== 'string') return reply(404);
  const head = await imageHead(path);
  if (typeof head === 'string') return reply(404);
  reply(200, JSON.stringify({ url: sized(localUrl(path), head) }));
}

// A local raster image whole, when it is at most max bytes, or why not; the bytes checked are the bytes returned.
export const readImage = (path: string, max: number) => imageHead(path, max);

// The first bytes of a local raster image, or why the path cannot show as one; the rules /files/sign applies.
// whole: every byte instead, read from the handle its size is taken from, refused past that many.
async function imageHead(path: string, whole?: number): Promise<Buffer | string> {
  // U+2028/2029 end a line for the result parser too, so a name holding one could smuggle in a second path.
  if (!isAbsolute(path) || /[\0\n\r]/.test(path) || /\p{Zl}|\p{Zp}/u.test(path)) return 'The path is not an absolute file path.';
  if (!RASTER.has(extname(path).toLowerCase())) return 'Only png, jpg, jpeg, gif and webp files can be shown.';
  try {
    const real = await realpath(path);
    if (!RASTER.has(extname(real).toLowerCase())) return 'The path links to a file that is not a png, jpg, gif or webp.';
    const st = await stat(real);
    if (!st.isFile()) return 'The path is not a file.';
    // The /files route refuses bigger files (413), so the picture would never load.
    if (st.size > FILE_MAX) return `The image is larger than ${FILE_MAX >> 20} MiB, the most that can be shown.`;
    const fh = await open(real, 'r');
    try {
      const size = whole === undefined ? HEAD_MAX : (await fh.stat()).size;
      if (whole !== undefined && size > whole) return `The image is larger than ${(whole / 1e6).toFixed(0)} MB, the most a message can carry.`;
      const buf = Buffer.alloc(size);
      const { bytesRead } = await fh.read(buf, 0, size, 0);
      const head = buf.subarray(0, bytesRead);
      return isImage(head) ? head : 'The file is not a valid png, jpg, gif or webp image.';
    } finally {
      await fh.close();
    }
  } catch {
    return 'No such file.';
  }
}

// show_image: the picture's pixel size (0 when its header does not say), or why it cannot be shown.
export async function checkImage(path: string): Promise<{ w: number; h: number } | string> {
  const head = await imageHead(path);
  return typeof head === 'string' ? head : imageSize(head) ?? { w: 0, h: 0 };
}

export const sessionFileDir = (id: string) => /^[\w-]+$/.test(id) ? resolve(SESSION_FILES, id) : null;

export async function removeSessionFiles(id: string) {
  const dir = sessionFileDir(id);
  if (dir) await rm(dir, { recursive: true, force: true });
}

export function isSessionMedia(path: string) {
  const parts = relative(SESSION_FILES, path).split(sep);
  return parts.length === 2 && /^[\w-]+$/.test(parts[0])
    && /^[a-f0-9]{64}\.(?:png|jpg|gif|webp|mp4|webm|mov|pdf|mp3|wav)$/.test(parts[1]);
}

// The PDF header may follow a little junk; readers accept it anywhere in the first KiB.
async function isPdf(path: string) {
  const fh = await open(path, 'r');
  try {
    const buf = Buffer.alloc(1024);
    const { bytesRead } = await fh.read(buf, 0, 1024, 0);
    return buf.subarray(0, bytesRead).includes('%PDF-');
  } finally {
    await fh.close();
  }
}

export type SessionMedia = { copy: string; kind: 'image' | 'video' | 'pdf' | 'audio'; w: number; h: number };

export async function keepSessionMedia(id: string, path: string, signal?: AbortSignal): Promise<SessionMedia | string> {
  const dir = sessionFileDir(id);
  if (!dir) return 'The session does not have a file folder.';
  if (!isAbsolute(path) || /[\0\n\r]|\p{Zl}|\p{Zp}/u.test(path)) return 'The path is not an absolute file path.';
  const requestedExt = extname(path).toLowerCase();
  const kind = VIDEO.has(requestedExt) ? 'video' : requestedExt === '.pdf' ? 'pdf' : AUDIO.has(requestedExt) ? 'audio' : RASTER.has(requestedExt) ? 'image' : null;
  if (!kind) return 'Only png, jpg, gif, webp, mp4, webm, mov, pdf, mp3 and wav files can be shown.';
  const allowed = (ext: string) => (kind === 'video' ? VIDEO.has(ext) : kind === 'pdf' ? ext === '.pdf' : kind === 'audio' ? AUDIO.has(ext) : RASTER.has(ext));
  const max = kind === 'video' ? SHOWN_VIDEO_MAX : kind === 'pdf' ? SHOWN_PDF_MAX : kind === 'audio' ? SHOWN_AUDIO_MAX : FILE_MAX;
  const tooLarge = 'The file is larger than ' + (max >> 20) + ' MiB, the most that can be shown.';
  let temp: string | undefined;
  try {
    const real = await realpath(path);
    const realExt = extname(real).toLowerCase();
    if (!allowed(realExt)) return 'The path links to an unsupported file type.';
    const st = await stat(real);
    if (!st.isFile() || st.size === 0) return 'The path is not a non-empty file.';
    if (st.size > max) return tooLarge;
    signal?.throwIfAborted();
    await mkdir(dir, { recursive: true, mode: 0o700 });
    // A cap per session, so a long one cannot fill the disk; dot names are hard links or temp files.
    const names = (await readdir(dir)).filter((n) => !n.startsWith('.'));
    const used = (await Promise.all(names.map((n) => stat(resolve(dir, n)).then((s) => s.size, () => 0)))).reduce((a, b) => a + b, 0);
    if (used + st.size > SESSION_MEDIA_MAX) return `The session's file folder is full (${SESSION_MEDIA_MAX >> 30} GiB).`;
    const ext = realExt === '.jpeg' ? '.jpg' : realExt;
    temp = resolve(dir, '.' + randomUUID() + ext);
    const hash = createHash('sha256');
    let bytes = 0;
    await pipeline(createReadStream(real), new Transform({
      transform(chunk: Buffer, _encoding, done) {
        bytes += chunk.length;
        if (bytes > max) return done(new Error(tooLarge));
        hash.update(chunk);
        done(null, chunk);
      },
    }), createWriteStream(temp, { flags: 'wx', mode: 0o600 }), { signal });
    if (!bytes) return 'The file is empty.';
    if (kind === 'pdf' && !(await isPdf(temp))) return 'The file is not a PDF.';
    const size = kind === 'image' ? await checkImage(temp) : { w: 0, h: 0 };
    if (typeof size === 'string') return size;
    const digest = hash.digest('hex');
    const content = resolve(dir, '.' + digest);
    const copy = resolve(dir, digest + ext);
    const publish = (source: string, target: string) => link(source, target).catch((err: NodeJS.ErrnoException) => {
      if (err.code !== 'EEXIST') throw err;
    });
    // Extension-specific names share the same stored bytes even when calls overlap.
    await publish(temp, content);
    await publish(content, copy);
    return { copy, kind, ...size };
  } catch (err) {
    const e = err as NodeJS.ErrnoException;
    if (e.message === tooLarge) return tooLarge;
    return e.code === 'ENOENT' ? 'No such file.' : 'The file could not be copied into the session.';
  } finally {
    if (temp) await rm(temp, { force: true });
  }
}

// Files the user gave ask_upload, one folder per ask; the oldest asks go once the folder passes ASKED_BYTES.
const ASKED_DIR = resolve(CACHE_DIR, 'asked');
const ASKED_BYTES = 500 << 20;
const EXT_OF: Record<string, string> = { 'image/webp': '.webp', 'image/png': '.png', 'image/jpeg': '.jpg', 'image/gif': '.gif' };

// A name safe on disk and in the tool's reply line; a picture the composer re-encoded gets its real extension.
function askedName(name: string, mime: string, taken: Set<string>) {
  let n = (name.split(/[\\/]/).pop() ?? '').replace(/[^\w.-]+/g, '_').replace(/^\.+/, '').slice(-120) || 'file';
  const ext = EXT_OF[mime];
  if (ext && !(ext === '.jpg' ? /\.jpe?g$/i.test(n) : n.toLowerCase().endsWith(ext))) n = n.replace(/\.[^.]*$/, '') + ext;
  let out = n;
  for (let i = 2; taken.has(out.toLowerCase()); i++) out = n.replace(/(\.[^.]*)?$/, (e) => `-${i}${e}`);
  taken.add(out.toLowerCase());
  return out;
}

export async function saveAsked(files: Upload[]): Promise<AskedFile[]> {
  const dir = resolve(ASKED_DIR, `${Date.now().toString(36)}-${randomBytes(4).toString('hex')}`);
  await mkdir(dir, { recursive: true });
  const taken = new Set<string>();
  const out: AskedFile[] = [];
  for (const f of files) {
    const path = resolve(dir, askedName(f.name, f.mime, taken));
    const data = f.kind === 'text' ? Buffer.from(f.data, 'utf8') : Buffer.from(f.data, 'base64');
    await writeFile(path, data, { flag: 'wx' });
    out.push({ path, name: f.name, bytes: data.length });
  }
  void pruneAsked(dir);
  return out;
}

async function pruneAsked(keep: string) {
  try {
    const dirs = (await Promise.all((await readdir(ASKED_DIR)).map(async (n) => {
      const dir = resolve(ASKED_DIR, n);
      const names = await readdir(dir).catch(() => [] as string[]);
      const sizes = await Promise.all(names.map((f) => stat(resolve(dir, f)).then((s) => s.size, () => 0)));
      return { dir, t: (await stat(dir).catch(() => null))?.mtimeMs ?? 0, b: sizes.reduce((a, b) => a + b, 0) };
    }))).sort((a, b) => a.t - b.t);
    let bytes = dirs.reduce((s, d) => s + d.b, 0);
    for (const d of dirs) {
      if (bytes <= ASKED_BYTES) break;
      if (d.dir === keep) continue;
      await rm(d.dir, { recursive: true, force: true });
      bytes -= d.b;
    }
  } catch {}
}

// Pages opened in the user's Chrome (open-html), served signed from here; only the newest tuning().tabsKept stay.
const TABS_DIR = resolve(CACHE_DIR, 'tabs');

export async function saveTab(html: string, title: string) {
  await mkdir(TABS_DIR, { recursive: true });
  const slug = title.toLowerCase().replace(/[^a-z0-9]+/g, '-').slice(0, 40).replace(/^-+|-+$/g, '') || 'page';
  // The 13-digit time leads, so a name sort is oldest first.
  const path = resolve(TABS_DIR, `${Date.now()}-${randomBytes(3).toString('hex')}-${slug}.html`);
  await writeFile(path, html, { flag: 'wx' });
  void pruneTabs();
  return localUrl(path);
}

async function pruneTabs() {
  try {
    const names = (await readdir(TABS_DIR)).filter((n) => n.endsWith('.html')).sort();
    for (const n of names.slice(0, -tuning().tabsKept)) await rm(resolve(TABS_DIR, n), { force: true });
  } catch {}
}

// Inline images load a small copy (?w=640) so the page decodes 640px pictures, not full-size screenshots.
const THUMB_DIR = resolve(CACHE_DIR, 'thumbs');
const THUMB_EXT = new Set(['.png', '.jpg', '.jpeg', '.webp']);
const THUMBS_MAX = 2000;
const THUMBS_BYTES = 200 << 20;
const PRUNE_EVERY = 50;
// Optional (libvips); without it inline images load at full size.
const VIPS = (process.env.PATH ?? '').split(delimiter).filter(Boolean).map((d) => resolve(d, process.platform === 'win32' ? 'vipsthumbnail.exe' : 'vipsthumbnail')).find((p) => {
  try {
    accessSync(p, process.platform === 'win32' ? constants.F_OK : constants.X_OK);
    return true;
  } catch {
    return false;
  }
}) ?? null;
let vipsWarned = false;
const VIPS_MAX = 2;
const VIPS_MS = 20_000;
// Cache key -> thumbnail path, or null when the original is served (small, animated, or vips failed).
const thumbs = new Map<string, Promise<string | null>>();
const THUMB_KEYS_MAX = 2000;
let thumbDir: Promise<unknown> | null = null;
let thumbSeq = 0;
let made = 0;
let pruning = false;

// At most VIPS_MAX vips processes; a finished one hands its slot to the next waiter.
let vipsBusy = 0;
const vipsWait: (() => void)[] = [];
async function vips(args: string[]) {
  if (vipsBusy >= VIPS_MAX) await new Promise<void>((r) => vipsWait.push(r));
  else vipsBusy++;
  try {
    await new Promise<void>((ok, no) => execFile(VIPS!, args, { timeout: VIPS_MS }, (err) => (err ? no(err) : ok())));
  } finally {
    const next = vipsWait.shift();
    if (next) next();
    else vipsBusy--;
  }
}

// Oldest thumbnails go first once the folder passes its count or byte cap.
async function pruneThumbs() {
  if (pruning) return;
  pruning = true;
  try {
    const names = (await readdir(THUMB_DIR)).filter((n) => n.endsWith('.webp'));
    const files = (await Promise.all(names.map((n) => stat(`${THUMB_DIR}/${n}`).then((s) => ({ n, t: s.mtimeMs, b: s.size }), () => null))))
      .filter((f) => f !== null)
      .sort((a, b) => a.t - b.t);
    let count = files.length;
    let bytes = files.reduce((s, f) => s + f.b, 0);
    for (const f of files) {
      if (count <= THUMBS_MAX && bytes <= THUMBS_BYTES) break;
      await rm(`${THUMB_DIR}/${f.n}`, { force: true });
      count--;
      bytes -= f.b;
    }
  } catch {} finally {
    pruning = false;
  }
}

async function makeThumb(real: string, key: string, side: number): Promise<string | null> {
  const out = `${THUMB_DIR}/${key}.webp`;
  if (await stat(out).then(() => true, () => false)) return out;
  const tmp = `${THUMB_DIR}/${key}.${process.pid}-${++thumbSeq}.webp`;
  try {
    const fh = await open(real, 'r');
    const buf = Buffer.alloc(HEAD_MAX);
    const { bytesRead } = await fh.read(buf, 0, HEAD_MAX, 0).finally(() => fh.close());
    const head = buf.subarray(0, bytesRead);
    const size = imageSize(head);
    // GIFs and animated WebPs keep their frames.
    const animated = head.toString('latin1', 0, 3) === 'GIF' || (head.toString('latin1', 12, 16) === 'VP8X' && (head[20] & 0x02) !== 0);
    if (!isImage(head) || animated || !size || Math.max(size.w, size.h) <= side) return null;
    thumbDir ??= mkdir(THUMB_DIR, { recursive: true });
    await thumbDir;
    await vips([real, '--size', `${side}x${side}>`, '-o', `${tmp}[Q=82]`]);
    await rename(tmp, out);
    if (made++ % PRUNE_EVERY === 0) void pruneThumbs();
    return out;
  } catch {
    await rm(tmp, { force: true }).catch(() => {});
    return null;
  }
}

// The thumbnail for a file version (path, mtime, size), made once; null means serve the original.
async function thumbOf(real: string, mtime: number, bytes: number, side: number) {
  if (!VIPS) {
    if (!vipsWarned) console.log('vipsthumbnail not found on PATH: inline images load at full size');
    vipsWarned = true;
    return null;
  }
  const key = createHash('sha1').update(`${real}\0${mtime}\0${bytes}\0${side}`).digest('hex');
  let p = thumbs.get(key);
  if (!p) {
    p = makeThumb(real, key, side);
    thumbs.set(key, p);
    if (thumbs.size > THUMB_KEYS_MAX) thumbs.delete(thumbs.keys().next().value!);
  }
  const path = await p;
  if (!path) return null;
  const st = await stat(path).catch(() => null);
  // Pruned since: make it again on the next request.
  if (!st) thumbs.delete(key);
  return st && { path, size: st.size };
}

// A themed replay page opened in a browser tab (?theme=dark): its stylesheet's dark tokens key off data-theme on <html>.
// The script goes after any doctype, so the page keeps its rendering mode.
function darkPage(html: string) {
  const tag = '<script>document.documentElement.dataset.theme="dark"</script>';
  const at = /<head(\s[^>]*)?>/i.exec(html) ?? /<html(\s[^>]*)?>/i.exec(html) ?? /^\s*<!doctype[^>]*>/i.exec(html);
  const end = at ? at.index + at[0].length : 0;
  return html.slice(0, end) + tag + html.slice(end);
}

// Serves read-only files and allowlisted package assets; false when the URL is not ours.
export async function serveFile(req: IncomingMessage, res: ServerResponse): Promise<boolean> {
  const url = new URL(req.url ?? '/', 'http://local');
  const packageAsset = url.pathname.startsWith('/pdfjs/') || url.pathname.startsWith('/figure-assets/');
  if (!packageAsset && !url.pathname.startsWith('/files/')) return false;
  if (url.pathname === '/files/sign') return await signImage(req, res), true;
  const end = (code: number) => void res.writeHead(code, { 'content-type': 'text/plain' }).end(String(code));
  if (req.method !== 'GET' && req.method !== 'HEAD') return end(405), true;
  if (packageAsset) {
    const asset = STATIC_ASSETS.get(url.pathname);
    if (!asset) return end(404), true;
    try {
      const body = await readFile(new URL(import.meta.resolve(asset)));
      res.writeHead(200, {
        'content-type': TYPES[extname(url.pathname)],
        'content-length': body.length,
        'access-control-allow-origin': '*',
        'cache-control': 'no-cache',
        'x-content-type-options': 'nosniff',
      }).end(req.method === 'HEAD' ? undefined : body);
    } catch {
      end(404);
    }
    return true;
  }
  const [token, ...rest] = url.pathname.slice('/files/'.length).split('/');
  let rel: string;
  try {
    rel = rest.map(decodeURIComponent).join('/');
  } catch {
    return end(400), true;
  }
  if (!rel || rel.includes('\0')) return end(404), true;
  // /files/local/<sig>/<abs path>: one media file a render_ui page named.
  const local = token === 'local' ? { sig: rest[0], path: (process.platform === 'win32' ? '' : '/') + rel.split('/').slice(1).join('/') } : null;
  const g = local ? null : grants.get(token);
  if (!local && !g) return end(404), true;
  // Audio may also be a signed content revision.
  const localExt = local ? extname(local.path).toLowerCase() : '';
  const pdf = localExt === '.pdf';
  const audio = AUDIO.has(localExt);
  if (local && (local.sig !== sign(local.path) || !(pdf || audio || MEDIA.has(localExt)))) return end(404), true;
  const full = local ? local.path : resolve(g!.dir, rel);
  if (g && !inside(g.dir, full)) return end(403), true;
  try {
    // A just-sent image may still be on its way to the cache.
    if (local) await cached.get(full);
    // Symlinks must not lead out of the folder either.
    const real = await realpath(full);
    if (g && !inside(g.dir, real)) return end(403), true;
    const ext = extname(real).toLowerCase();
    const content = local && inside(contentRoot, full);
    if (content && !inside(await realpath(contentRoot), real)) return end(403), true;
    if ((pdf || audio) && (ext !== localExt || !(audio && content) && !isSessionMedia(real))) return end(404), true;
    if (local && !pdf && !audio && !MEDIA.has(ext)) return end(403), true;
    const st = await stat(real);
    if (!st.isFile()) return end(404), true;
    const limit = local && VIDEO.has(ext) ? (isSessionMedia(real) ? SHOWN_VIDEO_MAX : VIDEO_MAX) : pdf ? SHOWN_PDF_MAX : audio ? SHOWN_AUDIO_MAX : FILE_MAX;
    if (st.size > limit) return end(413), true;
    const thumb = local && Number(url.searchParams.get('w')) === THUMB_SIDE && THUMB_EXT.has(ext)
      ? await thumbOf(real, st.mtimeMs, st.size, THUMB_SIDE)
      : null;
    // Replay pages name the shared stylesheet and images by file://, which a sandboxed frame cannot open.
    const text = REWRITTEN.has(ext) ? localUrls(await readFile(real, 'utf8')) : null;
    // Only a page of an opted-in replay's folder; a signed local file or an old replay stays as written.
    const dark = !!g?.themed && text !== null && (ext === '.html' || ext === '.htm') && url.searchParams.get('theme') === 'dark';
    const body = text === null ? null : Buffer.from(dark ? darkPage(text) : text);
    const ranged = VIDEO.has(ext) || pdf || audio || (!!content && !thumb && contentMedia(ext)?.kind === 'image');
    const range = ranged ? byteRange(req.headers.range, st.size) : null;
    if (range === false) return void res.writeHead(416, {
      'content-range': `bytes */${st.size}`,
      ...(pdf ? PDF_CORS : {}),
    }).end(), true;
    res.writeHead(range ? 206 : 200, {
      'content-type': thumb ? 'image/webp' : TYPES[ext] ?? 'application/octet-stream',
      'content-length': body?.length ?? thumb?.size ?? (range ? range.end - range.start + 1 : st.size),
      ...(ranged ? { 'accept-ranges': 'bytes' } : {}),
      ...(range ? { 'content-range': `bytes ${range.start}-${range.end}/${st.size}` } : {}),
      // A sandboxed frame has an opaque origin, and fonts load only with CORS.
      ...(FONTS.has(ext) ? { 'access-control-allow-origin': '*' } : {}),
      ...(pdf ? PDF_CORS : {}),
      // Sandboxed even when opened directly, and never sniffed into another type. The browser's PDF viewer refuses a sandboxed page.
      ...(pdf ? {} : { 'content-security-policy': 'sandbox allow-scripts' }),
      'x-content-type-options': 'nosniff',
      'cache-control': 'no-store',
    });
    if (req.method === 'HEAD') return res.end(), true;
    if (body) return res.end(body), true;
    createReadStream(thumb?.path ?? real, range ?? undefined).on('error', () => res.destroy()).pipe(res);
  } catch {
    end(404);
  }
  return true;
}
