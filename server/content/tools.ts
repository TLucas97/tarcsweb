import { randomUUID } from 'node:crypto';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { resolve } from 'node:path';
import { tool } from '@anthropic-ai/claude-agent-sdk';
import { z } from 'zod';
import { REVIEW_CANDIDATES_MAX, REVIEW_TEXT_MAX, ROUND_CANCELLED, type ReviewSpec, type ServerEvent } from '../protocol.ts';
import { tr } from '../i18n.ts';
import { say } from '../modelText.ts';
import type { Brokers } from '../appTools.ts';
import { projectOf } from './paths.ts';
import { assets, importMedia, projectInfo, saveReview } from './store.ts';
import { broadcast, providerViews, submit } from './jobs.ts';
import { answerReview, askReview, feedback } from './reviews.ts';
import { ContentError, type GenRequest } from './providers/types.ts';

type Host = { id: string; cwd: string; push: (event: ServerEvent) => void; notify: (text: string) => void };
type Call = { signal?: AbortSignal; id?: string };
export const contentNames = ['project', 'import', 'video', 'image', 'voice', 'voice_clone', 'voice_design', 'sfx', 'music', 'transcribe', 'review'].map(n => 'mcp__app__content_' + n);
let lookup: (guard: NonNullable<Brokers['guardFile']>) => Host | undefined;
export function bindContent(find: typeof lookup) { lookup = find; }

const response = (text: string, isError = false) => ({ content: [{ type: 'text' as const, text }], isError });
const load = { alwaysLoad: true };
const required = z.string().trim().min(1);
const seconds = z.number().positive();
const base = { title: required.max(160), provider: required.optional(), assetId: required.optional() };
type Options = z.infer<z.ZodObject<typeof base>>;

export function contentTools(guard: Brokers['guardFile'], callOf: (extra: unknown) => Call) {
  async function run(fn: (host: Host) => Promise<string>) {
    const host = guard && lookup?.(guard);
    if (!host) return response(tr('Content tools need an open session.'), true);
    try {
      return response(await fn(host));
    } catch (error) {
      if (error instanceof ContentError) return response(error.message, true);
      return response(error === ROUND_CANCELLED ? ROUND_CANCELLED : tr('Could not complete the content request.'), true);
    }
  }
  function generate(input: Exclude<GenRequest, { kind: 'transcript' }> | Omit<Extract<GenRequest, { kind: 'transcript' }>, 'seconds'>, args: Options, extra: unknown) {
    return run(async host => {
      const { signal, id } = callOf(extra);
      const toolUseId = id ?? randomUUID();
      // The immediate MCP result closes the ordinary call row. The card lives until the job finishes.
      const card = 'content:' + toolUseId;
      const read = async (path: string) => {
        const file = resolve(host.cwd, path);
        await guard!(file, 'Read', signal);
        return file;
      };
      let req: GenRequest;
      if (input.kind === 'transcript') {
        const audioPath = await read(input.audioPath);
        const { stdout } = await promisify(execFile)('ffprobe', ['-v', 'error', '-protocol_whitelist', 'file',
          '-show_entries', 'format=duration', '-of', 'default=noprint_wrappers=1:nokey=1', audioPath], { signal, timeout: 15000 });
        req = { ...input, audioPath, seconds: seconds.parse(Number(stdout)) };
      } else req = input;
      if (req.kind === 'video' && req.imagePath) req.imagePath = await read(req.imagePath);
      if (req.kind === 'image' && req.refs) req.refs = await Promise.all(req.refs.map(read));
      if (req.kind === 'voice' && req.operation === 'clone') req.samples = await Promise.all(req.samples.map(read));
      signal?.throwIfAborted();
      const job = await submit(req, { ...args, sessionId: host.id, folder: host.cwd, toolUseId, signal }, (ended, paths) => {
        host.push({ type: 'tool-result', id: card, job: ended, error: ended.error ?? null });
        const status = ended.state === 'done' ? 'completed' : ended.state === 'cancelled' ? 'killed' : 'failed';
        host.notify(['<task-notification>', '<task-id>' + ended.id + '</task-id>', '<tool-use-id>' + toolUseId + '</tool-use-id>',
          '<status>' + status + '</status>', '<summary>Content ' + ended.kind + ' ' + status + '</summary>',
          '<result>', ...paths, ended.assetId ? ended.assetId + ' r' + ended.revision : '', ended.error ?? '', '</result>', '</task-notification>'].join('\n'));
      });
      const name = req.kind === 'voice' && req.operation ? 'voice_' + req.operation : req.kind === 'transcript' ? 'transcribe' : req.kind;
      host.push({ type: 'tool', id: card, name: 'mcp__app__content_' + name,
        verb: job.kind, summary: job.title, detail: { kind: 'content-job', job } });
      return say('Job ', 'Trabalho ') + job.id + say('. Saved paths will arrive in a task-notification.', '. Os caminhos salvos chegam em uma task-notification.');
    });
  }
  return [
    tool('content_project', say('Read project and brand paths, saved voices, assets, providers and monthly spend.',
      'Consulta caminhos do projeto e da marca, vozes, mídias, provedores e gastos do mês.'), {}, () => run(async host => {
      const project = await projectInfo(host.cwd);
      const items = (await assets(project.project)).map(a => ({ id: a.id, title: a.title, kind: a.kind, revision: a.revisions.length }));
      // With balance: the agent reports what the owner's plan has left, as Integrations does.
      return JSON.stringify({ ...project, assets: items, providers: await providerViews(true) });
    }), load),
    tool('content_import', say('Copy local image, video or audio into this project for review. Pass assetId to add a revision at no cost.',
      'Copia uma imagem, um vídeo ou áudio local para revisão no projeto. Use assetId para adicionar uma revisão sem custo.'),
      { path: required, title: base.title, assetId: base.assetId }, (args, extra) => run(async host => {
        const path = resolve(host.cwd, args.path);
        const { signal } = callOf(extra);
        await guard!(path, 'Read', signal);
        const asset = await importMedia(projectOf(host.cwd), args.title, path, args.assetId, signal);
        broadcast({ type: 'content-asset', asset });
        const rev = asset.revisions.at(-1)!;
        return JSON.stringify({ assetId: asset.id, revision: rev.revision, path: rev.path });
      }), load),
    tool('content_video', say('Generate a video in the background, optionally from an image. Pass assetId for a new revision.',
      'Gera um vídeo em segundo plano, com imagem opcional. Use assetId para uma nova revisão.'),
      { ...base, prompt: required, imagePath: required.optional(), aspect: required, seconds, model: required.optional() },
      (a, e) => generate({ kind: 'video', ...a }, a, e), load),
    tool('content_image', say('Generate project images. Pass assetId to revise the first output.',
      'Gera imagens do projeto. Use assetId para revisar a primeira imagem.'),
      { ...base, prompt: required, refs: z.array(required).max(12).optional(), aspect: required, count: z.number().int().min(1).max(12).default(1), model: required.optional() },
      (a, e) => generate({ kind: 'image', ...a }, a, e), load),
    tool('content_voice', say('Narrate text with a saved voice.', 'Narra o texto com uma voz salva.'),
      { ...base, text: required, voiceId: required, model: z.enum(['eleven_flash_v2_5', 'eleven_turbo_v2_5', 'eleven_multilingual_v2']).optional() },
      (a, e) => generate({ kind: 'voice', ...a }, a, e), load),
    tool('content_voice_clone', say('Clone a voice from authorized audio samples after approval. Saves the voice ID in the brand kit.',
      'Clona uma voz a partir de amostras autorizadas após aprovação. Salva o ID da voz no kit da marca.'),
      { name: required.max(160), samples: z.array(required).min(1), description: required.optional(), provider: base.provider },
      (a, e) => generate({ kind: 'voice', operation: 'clone', ...a }, { title: a.name, provider: a.provider }, e), load),
    tool('content_voice_design', say('Design a voice from a prompt and save paid audio previews. Optionally provide preview text.',
      'Cria uma voz pela descrição e salva as prévias de áudio pagas. O texto da prévia é opcional.'),
      { prompt: required.min(20).max(1000), text: required.min(100).max(1000).optional(), title: base.title.optional(), provider: base.provider },
      (a, e) => generate({ kind: 'voice', operation: 'design', ...a }, { title: a.title ?? a.prompt.slice(0, 100), provider: a.provider }, e), load),
    tool('content_sfx', say('Generate a sound effect.', 'Gera um efeito sonoro.'),
      { ...base, prompt: required, seconds }, (a, e) => generate({ kind: 'sfx', ...a }, a, e), load),
    tool('content_music', say('Generate a music track.', 'Gera uma faixa musical.'),
      { ...base, prompt: required, seconds }, (a, e) => generate({ kind: 'music', ...a }, a, e), load),
    tool('content_transcribe', say('Transcribe audio, optionally with word timestamps.', 'Transcreve áudio, com tempos por palavra opcionais.'),
      { title: base.title, provider: base.provider, audioPath: required, words: z.boolean().default(false) },
      (a, e) => generate({ kind: 'transcript', ...a }, a, e), load),
    tool('content_review', say('Wait for the owner to approve, pick and comment on project assets (anchored comments). Omit revision for the latest; revisions of one asset can be compared. Put words approved with them (caption, script, outline) in text; text alone makes a text approval.',
      'Espera o dono aprovar, escolher e comentar as mídias (comentários marcados). Omita revision para usar a versão mais recente; dá para comparar revisões da mesma mídia. Ponha em text as palavras aprovadas junto (legenda, roteiro, estrutura); só text vira uma aprovação de texto.'),
      { title: base.title, question: required.optional(), pick: z.boolean().default(false), text: required.max(REVIEW_TEXT_MAX).optional(),
        candidates: z.array(z.object({ assetId: required, revision: z.number().int().positive().optional() })).max(REVIEW_CANDIDATES_MAX).default([]) },
      (args, extra) => run(async host => {
        if (!args.candidates.length && (args.pick || !args.text)) throw new ContentError(tr('Give candidates to review, or text to approve.'));
        const project = projectOf(host.cwd);
        const call = callOf(extra);
        const id = 'review:' + (call.id ?? randomUUID());
        const review: ReviewSpec = { ...args, candidates: [] };
        // A turn can end while the index loads. On tab close the result must arrive before the event log closes.
        let closed = false;
        let shown = false;
        const { answer: waiting, ready } = askReview(host.id, id, review, {
          signal: call.signal,
          alive: () => !!lookup?.(guard!),
          onClose: (answer, late) => {
            closed = true;
            if (!shown) return;
            host.push({ type: 'tool-result', id, review: answer, error: answer ? null : ROUND_CANCELLED });
            // Sent after Stop or a turn end: the answer wakes the agent like a finished background task.
            if (late && answer) void saveReview(project, review, answer).catch(() => {}).then(() => host.notify(
              say('Late answer to content_review "', 'Resposta atrasada ao content_review "') + review.title + say('" (its call had ended):\n', '" (a chamada já tinha terminado):\n') + feedback(review, answer)));
          },
        });
        try {
          const index = await assets(project);
          if (closed) throw ROUND_CANCELLED;
          const candidates = args.candidates.map(ref => {
            const rev = index.find(a => a.id === ref.assetId)?.revisions.at(ref.revision ? ref.revision - 1 : -1);
            if (!rev) throw new ContentError(tr('Unknown asset revision.'));
            return rev;
          });
          // Revisions of one asset may be compared; the same revision twice may not.
          if (new Set(candidates.map(c => c.id + ':' + c.revision)).size !== candidates.length) throw new ContentError(tr('Choose distinct revisions for a review.'));
          review.candidates = candidates;
        } catch (error) {
          answerReview(host.id, id);
          throw error;
        }
        ready();
        shown = true;
        host.push({ type: 'tool', id, name: 'mcp__app__content_review', verb: 'review', summary: review.title, detail: { kind: 'review', review } });
        const answer = await waiting;
        if (!answer) throw ROUND_CANCELLED;
        await saveReview(project, review, answer);
        return feedback(review, answer);
      }), load),
  ];
}
