import { execFile } from 'node:child_process';
import { mkdir, readFile, stat, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { basename, isAbsolute, join, resolve } from 'node:path';
import { CACHE_DIR } from '../config.ts';
import { imageSize } from '../files.ts';
import { oneLine } from '../text.ts';
import { tr } from '../i18n.ts';
import { say } from '../modelText.ts';
import { IMAGE_STARTED } from '../tools.ts';
import { tuning } from '../profile.ts';
import { codexAccount } from './account.ts';
import { codexMissing, codexSignedOut } from './agents.ts';
import { resetText } from './main.ts';
import { startThread, type CodexPolicy, type CodexThread } from './threads.ts';
import type { ThreadItem, Turn, UserInput } from './types.ts';

const TIMEOUT_MS = 6 * 60_000;
export const IMAGE_COUNT_MAX = 4;
const REFS_MAX = 10;
const NAMES_MAX = 1000;
// The image tool needs no approval, and a read-only sandbox keeps Codex off the user's files.
const POLICY: CodexPolicy = { approvalPolicy: 'never', approvalsReviewer: 'user', sandbox: 'read-only', sandboxPolicy: { type: 'readOnly', networkAccess: false } };
// An empty folder as the thread's cwd, so no project config or files come along.
const SCRATCH = resolve(CACHE_DIR, 'codex-image');

const devNote = () => say(`You make raster images for another agent (Claude Code in the tarcsweb web UI) with your built-in image generation tool.
- Call the image generation tool once per requested image, with the brief as its prompt. Keep the brief's intent and add nothing unrelated.
- Attached images are references, numbered Image 1, Image 2 and so on in the order given.
- Do not run commands, edit files, or make the image any other way (no SVG, HTML, canvas or scripts). Do not copy or move the results; the host saves them.
- When done, reply with one short line.`,
`Você faz imagens raster para outro agente (Claude Code, na interface web tarcsweb) com a sua ferramenta embutida de geração de imagens.
- Chame a ferramenta de geração de imagens uma vez por imagem pedida, com o briefing como prompt. Mantenha a intenção do briefing e não acrescente nada alheio a ele.
- As imagens anexadas são referências, numeradas Image 1, Image 2 e assim por diante, na ordem dada.
- Não rode comandos, não edite arquivos nem faça a imagem de nenhum outro jeito (nada de SVG, HTML, canvas ou scripts). Não copie nem mova os resultados; o host os salva.
- Ao terminar, responda com uma linha curta.`);
const stoppedText = () => tr('Image generation was stopped.');

export type ImageArgs = { prompt: string; filename?: string; output_dir?: string; reference_images?: string[]; count?: number };
type SavedImage = { path: string; width: number | null; height: number | null };
type ImageRun = { images: SavedImage[]; asked: number; revised: string[]; ms: number };
type ImageItem = Extract<ThreadItem, { type: 'imageGeneration' }>;

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const isDir = (p: string) => stat(p).then((s) => s.isDirectory(), () => false);
const expandHome = (p: string) => (p === '~' ? homedir() : p.startsWith('~/') || process.platform === 'win32' && p.startsWith('~\\') ? join(homedir(), p.slice(2)) : p);

// The localized desktop folder, like the codex-image-generation skill; looked up once.
let desktop: Promise<string> | null = null;
function desktopDir() {
  desktop ??= (async () => {
    const xdg = process.platform === 'win32'
      ? await new Promise<string>((done) => execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', '[Environment]::GetFolderPath("Desktop")'], { timeout: 5000 }, (err, out) => done(err ? '' : String(out).trim())))
      : await new Promise<string>((done) => execFile('xdg-user-dir', ['DESKTOP'], { timeout: 5000 }, (err, out) => done(err ? '' : String(out).trim())));
    for (const d of [xdg, join(homedir(), 'Desktop'), join(homedir(), 'Área de trabalho')]) if (d && d !== homedir() && (await isDir(d))) return d;
    return homedir();
  })();
  return desktop;
}

const FILLER = new Set(['a', 'an', 'the', 'of', 'on', 'in', 'at', 'with', 'and', 'for', 'to', 'by', 'from', 'into', 'over', 'under']);
// "small-amber-square-dark-background-flat" from the prompt, or the caller's filename without its extension.
function stemOf(prompt: string, filename: string | undefined) {
  const own = filename ? basename(filename).replace(/\.[a-z0-9]{2,5}$/i, '').replace(/[\0-\x1f/\\]+/g, ' ').trim() : '';
  if (own) return own.slice(0, 120);
  const words = prompt.normalize('NFKD').replace(/[̀-ͯ]/g, '').toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim().split(' ');
  return words.filter((w) => w && !FILLER.has(w)).slice(0, 6).join('-').slice(0, 60).replace(/-+$/, '') || 'codex-image';
}

function mimeOf(b: Buffer) {
  if (b[0] === 0x89 && b.toString('latin1', 1, 4) === 'PNG') return { mime: 'image/png', ext: '.png' };
  if (b[0] === 0xff && b[1] === 0xd8) return { mime: 'image/jpeg', ext: '.jpg' };
  if (b.toString('latin1', 0, 4) === 'RIFF' && b.toString('latin1', 8, 12) === 'WEBP') return { mime: 'image/webp', ext: '.webp' };
  return null;
}

// Codex saves the file itself (savedPath); result is the same picture as base64.
async function bytesOf(item: ImageItem): Promise<Buffer | null> {
  if (item.savedPath) {
    const b = await readFile(item.savedPath).catch(() => null);
    if (b?.length) return b;
  }
  const r = item.result?.trim();
  if (!r) return null;
  if (isAbsolute(r)) return readFile(r).catch(() => null);
  const b = Buffer.from(r.replace(/^data:[^,]*,/, ''), 'base64');
  return b.length ? b : null;
}

// Writes under the first free name (stem, stem-2, …); an existing file is never replaced.
async function place(dir: string, stem: string, ext: string, data: Buffer) {
  for (let i = 1; i <= NAMES_MAX; i++) {
    const path = join(dir, `${stem}${i > 1 ? `-${i}` : ''}${ext}`);
    try {
      await writeFile(path, data, { flag: 'wx' });
      return path;
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== 'EEXIST') throw e;
    }
  }
  throw new Error(tr('No free file name for {name} in {folder}.', { name: stem + ext, folder: dir }));
}

// A Codex main thread's own image, copied into the folder generate_image uses so every picture lands in one place.
export async function keepImage(item: ImageItem): Promise<string | null> {
  const data = await bytesOf(item);
  const kind = data && mimeOf(data);
  if (!data || !kind) return null;
  const dir = join(await desktopDir(), 'AI Images');
  await mkdir(dir, { recursive: true });
  return place(dir, stemOf(item.revisedPrompt ?? '', undefined), kind.ext, data);
}

async function references(paths: string[], cwd: string) {
  if (paths.length > REFS_MAX) throw new Error(say(`At most ${REFS_MAX} reference images.`, `No máximo ${REFS_MAX} imagens de referência.`));
  const out: string[] = [];
  for (const p of paths) {
    const full = resolve(cwd, expandHome(p));
    const head = await readFile(full).then((b) => b.subarray(0, 16), () => null);
    if (!head) throw new Error(say(`Reference image not found: ${full}`, `Imagem de referência não encontrada: ${full}`));
    if (!mimeOf(head) && head.toString('latin1', 0, 3) !== 'GIF') throw new Error(say(`Reference is not a PNG, JPEG, WebP or GIF image: ${full}`, `A referência não é uma imagem PNG, JPEG, WebP ou GIF: ${full}`));
    out.push(full);
  }
  return out;
}

type Outcome = { turn: Turn; items: ImageItem[]; said: string; error: string | null };

// Runs one turn and collects its image items; rejects on timeout, abort, or the thread going away.
function runTurn(thread: CodexThread, input: UserInput[], signal: AbortSignal | undefined) {
  return new Promise<Outcome>((done, fail) => {
    const items: ImageItem[] = [];
    let said = '';
    let error: string | null = null;
    const stop = (e: Error) => {
      end();
      fail(e);
    };
    const timer = setTimeout(() => stop(new Error(tr('Image generation took longer than {n} minutes and was stopped.', { n: TIMEOUT_MS / 60_000 }))), TIMEOUT_MS);
    const onAbort = () => stop(new Error(stoppedText()));
    const unsub = thread.subscribe((e) => {
      if (e.type === 'item-completed' && e.item.type === 'imageGeneration') items.push(e.item);
      else if (e.type === 'item-completed' && e.item.type === 'agentMessage') said = e.item.text;
      else if (e.type === 'error' && !e.willRetry) error = e.error.message;
      else if (e.type === 'turn-completed') {
        end();
        done({ turn: e.turn, items, said, error });
      } else if (e.type === 'closed') stop(new Error(e.reason));
    });
    function end() {
      clearTimeout(timer);
      signal?.removeEventListener('abort', onAbort);
      unsub();
    }
    if (signal?.aborted) return onAbort();
    signal?.addEventListener('abort', onAbort, { once: true });
    thread.startTurn(input).catch((e: unknown) => stop(e instanceof Error ? e : new Error(String(e))));
  });
}

type Plan = { prompt: string; count: number; refs: string[]; dir: string; filename?: string };

// The brief, references and sign-in, checked before the call answers, so those errors come back from the call itself.
async function planImages(args: ImageArgs, cwd: string): Promise<Plan> {
  const prompt = args.prompt?.trim();
  if (!prompt) throw new Error(say('The prompt is empty.', 'O prompt está vazio.'));
  const count = Math.min(IMAGE_COUNT_MAX, Math.max(1, Math.round(args.count ?? 1)));
  const refs = await references(args.reference_images ?? [], cwd);
  const dir = args.output_dir ? resolve(cwd, expandHome(args.output_dir)) : join(await desktopDir(), 'AI Images');
  const status = codexAccount.status?.signedIn ? codexAccount.status : await codexAccount.check();
  if (!status.installed) throw new Error(codexMissing());
  if (!status.signedIn) throw new Error(codexSignedOut(status.error));
  await mkdir(dir, { recursive: true });
  await mkdir(SCRATCH, { recursive: true });
  return { prompt, count, refs, dir, filename: args.filename };
}

// The lines tools.ts reads back for the card ("Generated … in Ns.", "Saved: …") stay English.
function runText(r: ImageRun) {
  const n = r.images.length;
  return [
    `Generated ${n} image${n > 1 ? 's' : ''} in ${Math.round(r.ms / 1000)}s.${n < r.asked ? say(` Codex returned ${n} of the ${r.asked} asked for.`, ` O Codex devolveu ${n} das ${r.asked} pedidas.`) : ''}`,
    ...r.images.map((i) => `Saved: ${i.path}${i.width && i.height ? ` (${i.width}x${i.height})` : ''}`),
    ...r.revised.map((p, i) => `${say('Revised prompt', 'Prompt revisado')}${r.revised.length > 1 ? ` ${i + 1}` : ''}: ${p}`),
  ].join('\n');
}

// Why a job was aborted: the card's Stop or its session closing.
type EndWhy = 'user' | 'session';

// generate_image runs here in the background: the call answers at once, and each job ends in a task-notification
// (`note`) that the session also reads back as the call's late result, which fills the card.
export class ImageJobs {
  private jobs = new Map<string, AbortController>();
  private cwd: string;
  private accountId: string;
  private note: (text: string) => void;
  private closed = false;

  constructor(cwd: string, note: (text: string) => void, accountId = 'main') {
    this.accountId = accountId;
    this.cwd = cwd;
    this.note = note;
  }

  async start(args: ImageArgs, id: string, look: boolean) {
    if (this.closed) throw new Error(tr('The session tab was closed.'));
    const max = tuning().imageJobs;
    if (this.jobs.size >= max) throw new Error(say(`${max} image job${max > 1 ? 's are' : ' is'} already running in this tab. Wait for a task-notification, then call again.`,
      `${max > 1 ? `${max} trabalhos de imagem já estão` : '1 trabalho de imagem já está'} rodando nesta aba. Espere uma task-notification e chame de novo.`));
    // Registered before the checks, so a close or Stop meanwhile cancels it before any quota is spent.
    const ctl = new AbortController();
    this.jobs.set(id, ctl);
    const plan = await planImages(args, this.cwd).catch((e: unknown) => {
      this.jobs.delete(id);
      throw e;
    });
    if (ctl.signal.aborted) {
      this.jobs.delete(id);
      throw new Error(tr('Image generation was stopped before it started.'));
    }
    const brief = oneLine(plan.prompt, 60);
    // The summary's opening words are read back (IMAGE_NOTE in tools.ts), so the summary stays English.
    const tell = (status: string, how: string, body: string, tail: string) => this.note([
      '<task-notification>', `<task-id>${id}</task-id>`, `<tool-use-id>${id}</tool-use-id>`, `<status>${status}</status>`,
      `<summary>Image generation "${brief}" ${how}</summary>`, `<result>\n${body}\n</result>`, '</task-notification>', tail,
    ].join('\n'));
    const stopped = say('Do not start it again unless the user asks.', 'Não comece de novo, a menos que o usuário peça.');
    // The abort reason decides the status: a Stop after some threads finished still reports the pictures already saved.
    void generateImages(plan, ctl.signal, this.accountId).then(
      (r) => {
        const why = ctl.signal.reason as EndWhy | undefined;
        if (why === 'session') return;
        if (why === 'user') tell('killed', 'was stopped by the user', runText(r), stopped);
        else tell('completed', 'completed', runText(r), look ? say('Read each saved path to look at the images; the user already sees them in the chat.', 'Abra cada caminho salvo com Read para ver as imagens; o usuário já as vê no chat.') : say('The user already sees the images in the chat.', 'O usuário já vê as imagens no chat.'));
      },
      (e: unknown) => {
        const why = ctl.signal.reason as EndWhy | undefined;
        if (why === 'session') return;
        if (why === 'user') tell('killed', 'was stopped by the user', stoppedText(), stopped);
        else tell('failed', 'failed', errText(e), say('The user sees this error on the image card.', 'O usuário vê este erro no card da imagem.'));
      },
    ).finally(() => this.jobs.delete(id));
    const n = plan.count;
    return `${IMAGE_STARTED} ${say(`${n} image${n > 1 ? 's' : ''}, job ${id}. The user sees the progress and then the images in the chat. `
      + `A task-notification brings the saved paths when it ends${look ? '; Read them then to look at the images' : ''}. Do not poll or wait for it.`,
    `${n > 1 ? `${n} imagens` : '1 imagem'}, trabalho ${id}. O usuário vê o progresso e depois as imagens no chat. `
      + `Uma task-notification traz os caminhos salvos quando terminar${look ? '; abra-os então com Read para ver as imagens' : ''}. Não fique consultando nem esperando por ela.`)}`;
  }

  // The card's Stop; false when the job already ended.
  stop(id: string) {
    const ctl = this.jobs.get(id);
    ctl?.abort('user' satisfies EndWhy);
    return !!ctl;
  }

  closeAll() {
    this.closed = true;
    for (const ctl of this.jobs.values()) ctl.abort('session' satisfies EndWhy);
  }
}

// One ephemeral Codex thread per image calls its image tool; the pictures are copied out under new names.
async function generateImages({ prompt, count, refs, dir, filename }: Plan, signal: AbortSignal, accountId: string): Promise<ImageRun> {
  const started = Date.now();
  const named = `(Image 1${refs.length > 1 ? `-Image ${refs.length}` : ''})`;
  const att = refs.length ? say(` ${refs.length} reference image${refs.length > 1 ? 's are' : ' is'} attached ${named}.`, refs.length > 1 ? ` ${refs.length} imagens de referência estão anexadas ${named}.` : ` 1 imagem de referência está anexada ${named}.`) : '';
  const input: UserInput[] = [
    { type: 'text', text: say(`Generate one image.${att}\n\n--- BRIEF ---\n${prompt}\n--- END BRIEF ---`, `Gere uma imagem.${att}\n\n--- BRIEFING ---\n${prompt}\n--- FIM DO BRIEFING ---`), text_elements: [] },
    ...refs.map((path) => ({ type: 'localImage' as const, path })),
  ];
  // One thread per image: in a shared thread Codex feeds each result into the next call, so variants come out near-identical.
  const runs = await Promise.allSettled(Array.from({ length: count }, () => oneImage(input, signal, accountId)));
  const done = runs.flatMap((r) => (r.status === 'fulfilled' ? [r.value] : []));
  if (!done.length) throw (runs[0] as PromiseRejectedResult).reason;
  const out = done[0];
  const items = done.flatMap((o) => o.items);

  const limit = items.find((i) => i.failure)?.failure;
  const stem = stemOf(prompt, filename);
  const images: SavedImage[] = [];
  for (const item of items) {
    if (item.failure || images.length >= count) continue;
    const data = await bytesOf(item);
    const kind = data && mimeOf(data);
    if (!data || !kind) continue;
    const path = await place(dir, count > 1 ? `${stem}-${images.length + 1}` : stem, kind.ext, data);
    const size = imageSize(data);
    images.push({ path, width: size?.w ?? null, height: size?.h ?? null });
  }
  if (!images.length) {
    const at = limit?.resetsAt;
    if (limit) throw new Error(`${tr('Codex hit its image generation limit ({limit}).', { limit: limit.limitId })}${resetText(at ? (at > 1e12 ? at : at * 1000) : null)}`);
    const why = out.error ?? out.turn.error?.message ?? (out.said ? tr('Codex said: {text}', { text: oneLine(out.said, 300) }) : null);
    const made = out.turn.status !== 'completed' ? tr('Codex made no image (turn {status}).', { status: out.turn.status }) : tr('Codex made no image.');
    throw new Error(`${made}${why ? ` ${why}` : ''}`);
  }
  return { images, asked: count, revised: items.flatMap((i) => (i.revisedPrompt ? [i.revisedPrompt] : [])), ms: Date.now() - started };
}

async function oneImage(input: UserInput[], signal: AbortSignal | undefined, accountId: string) {
  const thread = await startThread({ accountId, cwd: SCRATCH, mode: 'default', policy: POLICY, ephemeral: true, effort: 'low', developerInstructions: devNote() });
  try {
    return await runTurn(thread, input, signal);
  } catch (e) {
    await thread.interrupt().catch(() => {});
    throw e;
  } finally {
    await thread.close();
  }
}
