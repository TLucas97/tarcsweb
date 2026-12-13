import { randomUUID } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { extname } from 'node:path';
import type { ContentProvider, GenRequest, PollResult, ProviderFile } from './types.ts';
import { ContentError, PollError } from './types.ts';
import { formatNumber, tr } from '../../i18n.ts';

const API = 'https://api.dev.pika.art';

// Member micro-USD/second at the selected resolutions, https://dev.pika.art/pricing (2026-12-13).
const VIDEO = {
  'pika/pika-h3-flex': { rate: 20_000, resolution: '768p', min: 3, max: 15 },
  'sand-ai/magi-2': { rate: 80_000, resolution: '1080p', min: 4, max: 30 },
  'bytedance/seedance-2.5': { rate: 231_120, resolution: '720p', min: 4, max: 30 },
  'kling/kling-4.0': { rate: 157_000, resolution: '720p', min: 3, max: 30 },
  'minimax/h3': { rate: 80_000, resolution: '768P', min: 4, max: 15 },
};

// Member micro-USD/image, or micro-USD/token where metered, https://dev.pika.art/pricing (2026-12-13).
const IMAGE = {
  'openai/gpt-image-2': { count: 10, refs: 16, tokens: { output: 22.5, editOutput: 30, input: 3.75, editInput: 5, reference: 8 } },
  'google/gemini-nano-banana-3': { count: 1, refs: 14, tokens: { output: 30, reasoning: 7.5, input: 1.5 } },
  'ideogram/ideogram-4.5': { count: 8, refs: 5, rate: 54_000 },
  'recraft/recraft-4.1': { count: 6, refs: 0, rate: 42_000 },
};

const ASPECTS = ['1:1', '2:3', '3:2', '3:4', '4:3', '4:5', '5:4', '9:16', '16:9', '21:9'];
const STANDARD_VIDEO_ASPECTS = ['1:1', '3:4', '4:3', '9:16', '16:9', '21:9'];
const IDEOGRAM_SIZES: Record<string, string> = {
  '1:1': '1024x1024', '2:3': '832x1248', '3:2': '1248x832', '3:4': '864x1152',
  '4:3': '1152x864', '4:5': '896x1120', '5:4': '1120x896', '9:16': '720x1280', '16:9': '1280x720',
};
const IMAGE_MIME: Record<string, string> = { '.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg', '.webp': 'image/webp' };
const OUTPUT_EXT: Record<string, string> = { 'video/mp4': '.mp4', 'video/webm': '.webm', 'image/png': '.png', 'image/jpeg': '.jpg', 'image/webp': '.webp' };
const PIKA_ERRORS: Record<string, string> = {
  invalid_input: 'Pika rejected the generation settings.',
  content_moderation: 'Pika rejected the content.',
  provider_timeout: 'The Pika model timed out.',
  timed_out: 'The Pika job timed out.',
  provider_unavailable: 'The Pika model is unavailable.',
  rate_limited: 'Pika rate limit reached.',
  insufficient_balance: 'Pika balance is insufficient.',
  membership_required: 'Pika API Club membership is required.',
  cycle_limit_exceeded: 'Pika billing cycle limit reached.',
};

type PikaMedia = { url?: string; content_type?: string };
type PikaCharge = { state?: string; charge_micro_usd?: number };
type PikaJob = {
  id?: string;
  status?: string;
  output?: string | { video?: PikaMedia; images?: PikaMedia[] };
  error?: string | { code?: string };
  billing?: PikaCharge;
  cost?: PikaCharge;
  free_generation?: boolean | string;
};
type PikaUpload = { upload_url: string; headers: Record<string, string>; url: string };
type PikaOperation = { model: string; microUsd: number; inputs: Record<string, unknown>; refs: string[]; refField?: string };

function operation(req: GenRequest): PikaOperation {
  if (req.kind === 'video') {
    const family = req.model?.replace(/\/(?:image|text)-to-video$/, '') || 'pika/pika-h3-flex';
    if (!Object.hasOwn(VIDEO, family)) throw new ContentError(tr('Unsupported Pika video model.'));
    const tier = VIDEO[family as keyof typeof VIDEO];
    if (!Number.isInteger(req.seconds) || req.seconds < tier.min || req.seconds > tier.max) {
      throw new ContentError(tr('Pika requires a whole number of seconds from {min} to {max}.', { min: tier.min, max: tier.max }));
    }

    const i2v = Boolean(req.imagePath);
    const model = family + (i2v ? '/image-to-video' : '/text-to-video');
    const inputs: Record<string, unknown> = { prompt: req.prompt, duration: req.seconds, resolution: tier.resolution };
    let refField = 'image_url';
    let aspects = STANDARD_VIDEO_ASPECTS;
    if (family === 'pika/pika-h3-flex') {
      inputs.aspect_ratio = req.aspect;
      aspects = [...ASPECTS, 'auto', '9:21'];
      refField = 'image';
    } else if (family === 'kling/kling-4.0') {
      if (!i2v) {
        inputs.aspect_ratio = req.aspect;
        aspects = ['1:1', '9:16', '16:9', '21:9'];
      }
    } else if (family === 'minimax/h3') {
      if (!i2v) inputs.ratio = req.aspect;
      refField = 'first_frame_image';
    } else {
      inputs.ratio = req.aspect;
    }
    const sourceAspect = i2v && (family === 'kling/kling-4.0' || family === 'minimax/h3');
    if (!sourceAspect && !aspects.includes(req.aspect)) throw new ContentError(tr('Unsupported Pika video aspect ratio.'));
    return { model, microUsd: tier.rate * req.seconds, inputs, refs: req.imagePath ? [req.imagePath] : [], refField };
  }

  if (req.kind !== 'image') throw new Error('Pika supports video and image requests.');
  const family = req.model?.replace(/\/(?:image|text)-to-image$/, '') || 'openai/gpt-image-2';
  if (!Object.hasOwn(IMAGE, family)) throw new ContentError(tr('Unsupported Pika image model.'));
  const tier = IMAGE[family as keyof typeof IMAGE];
  const refs = req.refs ?? [];
  if (!Number.isInteger(req.count) || req.count < 1 || req.count > tier.count) {
    throw new ContentError(tr('This Pika model accepts between 1 and {max} images per job.', { max: tier.count }));
  }
  if (refs.length > tier.refs) throw new ContentError(tr('This Pika model accepts at most {max} reference images.', { max: tier.refs }));
  if (!ASPECTS.includes(req.aspect)) throw new ContentError(tr('Unsupported Pika image aspect ratio.'));

  const inputs: Record<string, unknown> = { prompt: req.prompt, num_images: req.count };
  const model = family + (refs.length ? '/image-to-image' : '/text-to-image');
  let microUsd: number;
  if (family === 'ideogram/ideogram-4.5') {
    const size = IDEOGRAM_SIZES[req.aspect];
    if (!size) throw new ContentError(tr('Unsupported Ideogram image aspect ratio.'));
    Object.assign(inputs, { size, quality: 'medium' });
    microUsd = IMAGE[family].rate * req.count;
  } else if (family === 'recraft/recraft-4.1') {
    if (req.aspect === '21:9') throw new ContentError(tr('Recraft does not support 21:9 images.'));
    inputs.size = req.aspect;
    microUsd = IMAGE[family].rate * req.count;
  } else {
    Object.assign(inputs, { aspect_ratio: req.aspect, resolution: '1K' });
    // Budget for variable 1K output and references with token allowances, then settle from Pika billing.
    const promptTokens = Buffer.byteLength(req.prompt, 'utf8');
    if (family === 'openai/gpt-image-2') {
      Object.assign(inputs, { quality: 'medium', output_format: 'png' });
      const rates = IMAGE[family].tokens;
      microUsd = refs.length
        ? 2_000 * rates.editOutput * req.count + promptTokens * rates.editInput + 2_000 * rates.reference * refs.length
        : 2_000 * rates.output * req.count + promptTokens * rates.input;
    } else {
      inputs.thinking_level = 'minimal';
      const rates = IMAGE['google/gemini-nano-banana-3'].tokens;
      microUsd = 2_000 * rates.output + 1_000 * rates.reasoning + (promptTokens + 2_000 * refs.length) * rates.input;
    }
  }
  return { model, microUsd: Math.ceil(microUsd), inputs, refs };
}

function pikaError(job: PikaJob, fallback: string): string {
  const code = typeof job.error === 'object' ? job.error?.code : job.error;
  return code && Object.hasOwn(PIKA_ERRORS, code) ? tr(PIKA_ERRORS[code]) : fallback;
}

async function request<T>(path: string, key: string, signal: AbortSignal, body?: unknown, idempotencyKey?: string): Promise<T> {
  const headers: Record<string, string> = { 'X-API-Key': key };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (idempotencyKey) headers['Idempotency-Key'] = idempotencyKey;
  const response = await fetch(API + path, {
    method: body === undefined ? 'GET' : 'POST',
    headers, signal, redirect: 'error', body: body === undefined ? undefined : JSON.stringify(body),
  }).catch(() => { throw new Error('Pika request failed.'); });
  const data = await response.json().catch(() => undefined);
  if (!response.ok) {
    const message = pikaError(data ?? {}, tr('Pika request failed (HTTP {status}).', { status: response.status }));
    if (response.status !== 429 && response.status < 500) throw new ContentError(message);
    const error = new PollError(message);
    const after = response.headers.get('Retry-After');
    if (after) {
      const delay = /^\d+$/.test(after) ? Number(after) * 1000 : Date.parse(after) - Date.now();
      if (Number.isFinite(delay)) error.retryAfterMs = Math.max(0, delay);
    }
    throw error;
  }
  if (!data) throw new Error('Pika returned an invalid response.');
  return data as T;
}

async function upload(path: string, key: string, signal: AbortSignal): Promise<string> {
  const contentType = IMAGE_MIME[extname(path).toLowerCase()];
  if (!contentType) throw new ContentError(tr('Pika references must be PNG, JPEG, or WebP images.'));
  const bytes = await readFile(path, { signal });
  const target = await request<PikaUpload>('/v1/media/uploads', key, signal, { content_type: contentType, size_bytes: bytes.length });
  if (!target.upload_url?.startsWith('https://') || !target.url?.startsWith('https://') || !target.headers) {
    throw new Error('Pika returned an invalid upload target.');
  }
  const result = await fetch(target.upload_url, {
    method: 'PUT', body: bytes, headers: target.headers, signal, redirect: 'error',
  }).catch(() => { throw new Error('Pika upload failed.'); });
  if (!result.ok) throw new Error(`Pika upload failed (HTTP ${result.status}).`);
  return target.url;
}

async function download(media: PikaMedia, video: boolean, key: string, signal: AbortSignal): Promise<ProviderFile> {
  if (!media.url?.startsWith('https://')) throw new Error('Pika returned an invalid output URL.');
  try {
    const url = new URL(media.url);
    const authenticated = url.origin === API;
    let response = await fetch(url, {
      signal, headers: authenticated ? { 'X-API-Key': key } : undefined, redirect: authenticated ? 'manual' : 'follow',
    });
    const location = response.headers.get('location');
    if (authenticated && response.status >= 300 && response.status < 400 && location) {
      const target = new URL(location, url);
      if (target.protocol !== 'https:') throw new Error();
      response = await fetch(target, { signal });
    }
    if (!response.ok) throw new Error();
    const mime = response.headers.get('content-type')?.split(';', 1)[0] ?? '';
    const ext = OUTPUT_EXT[mime] || OUTPUT_EXT[media.content_type ?? ''] || (video ? '.mp4' : '.png');
    return { ext, bytes: new Uint8Array(await response.arrayBuffer()) };
  } catch {
    throw new Error('Pika output download failed.');
  }
}

export const pika = {
  id: 'pika', label: 'Pika API Club', kinds: ['video', 'image'], keyAccount: 'pika-api',
  estimate(req) {
    const { model, microUsd } = operation(req);
    return { model, microUsd };
  },
  async quote(req, key, signal) {
    const { model, inputs, refs, refField } = operation(req);
    if (refs.length) {
      // Quotes validate URL fields without uploading local references.
      const placeholder = 'https://example.invalid/reference.png';
      if (refField) inputs[refField] = placeholder;
      else inputs.image_urls = refs.map(() => placeholder);
    }
    const { micro_usd: microUsd } = await request<{ micro_usd: number }>('/catalog/apis/' + model + '/quote', key, signal, inputs);
    return Number.isSafeInteger(microUsd) && microUsd >= 0 ? { microUsd } : null;
  },
  async start(req, key, signal) {
    const { model, inputs, refs, refField } = operation(req);
    if (refs.length) {
      const urls: string[] = [];
      for (const path of refs) urls.push(await upload(path, key, signal));
      if (refField) inputs[refField] = urls[0];
      else inputs.image_urls = urls;
    }
    const job = await request<PikaJob>('/v1/media/' + model, key, signal, inputs, randomUUID());
    if (job.status === 'failed' || job.status === 'cancelled' || !job.id) {
      throw new ContentError(pikaError(job, tr('Pika could not start the generation.')));
    }
    return { providerJobId: job.id };
  },
  async cancel(providerJobId, key, signal) {
    // A 202 only records intent. The same job read confirms cancellation or retrieves the finished media.
    await request('/v1/media/jobs/' + encodeURIComponent(providerJobId) + '/cancel', key, signal, {});
  },
  async poll(providerJobId, key, signal): Promise<PollResult> {
    const path = '/v1/media/jobs/' + encodeURIComponent(providerJobId);
    const job = await request<PikaJob>(path, key, signal);
    if (job.status === 'queued' || job.status === 'running') return { state: 'running' };
    if (!['completed', 'failed', 'cancelled'].includes(job.status ?? '')) throw new PollError();

    const billing = job.billing ?? job.cost;
    if (billing?.state === 'pending') return { state: 'running' };
    const settled = billing?.state === 'settled' ? billing.charge_micro_usd : undefined;
    let costMicroUsd = typeof settled === 'number' && Number.isSafeInteger(settled) && settled >= 0 ? settled : undefined;
    const reportedFree = job.free_generation === true || job.free_generation === 'daily-free-api-2026';
    if (costMicroUsd === undefined && reportedFree) costMicroUsd = 0;
    if (job.status !== 'completed') {
      const error = job.status === 'cancelled' ? tr('Pika cancelled the generation.') : pikaError(job, tr('Pika generation failed.'));
      return { state: 'failed', error, costMicroUsd };
    }
    const output = job.output;
    const video = typeof output === 'object' && Boolean(output?.video);
    const media = typeof output === 'string' ? [{ url: output }] : output?.video ? [output.video] : output?.images;
    if (!media?.length) return { state: 'failed', error: tr('Pika completed without a media file.'), costMicroUsd };
    const files: ProviderFile[] = [];
    try {
      for (const item of media) files.push(await download(item, video, key, signal));
    } catch {
      const error = new PollError(tr('Pika output download failed.'));
      error.costMicroUsd = costMicroUsd;
      throw error;
    }
    return { state: 'done', files, costMicroUsd };
  },
  async balance(key, signal) {
    const data = await request<{
      balance_micro_usd?: number;
      postpaid?: { active: boolean; cycle?: { remaining_micro_usd?: number } };
    }>('/billing/balance', key, signal);
    const amount = data.postpaid?.active ? data.postpaid.cycle?.remaining_micro_usd : data.balance_micro_usd;
    return typeof amount === 'number' && Number.isFinite(amount)
      ? tr('US$ {amount}', { amount: formatNumber(amount / 1_000_000, { minimumFractionDigits: 2, maximumFractionDigits: 2 }) })
      : null;
  },
} satisfies ContentProvider;
