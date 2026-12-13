import { randomUUID } from 'node:crypto';
import { openAsBlob } from 'node:fs';
import { extname } from 'node:path';
import type { ContentProvider, GenRequest, PollResult, ProviderFile } from './types.ts';
import { ContentError } from './types.ts';
import { formatNumber, tr } from '../../i18n.ts';

const API = 'https://api.elevenlabs.io';
const MP3 = '?output_format=mp3_44100_128';
const SFX_MODEL = 'eleven_text_to_sound_v3';
const MUSIC_MODEL = 'music_v2_5';
const SCRIBE_MODEL = 'scribe_v2';
const MAX_TRANSCRIPT_SECONDS = 10 * 60 * 60; // https://elevenlabs.io/insights/speech-to-text-api-integration (2026-12-13).

// API micro-USD rates and Creator conversion, https://elevenlabs.io/pricing/api (2026-12-13).
const MICRO_USD_PER_CREDIT = 80;
const SFX_PER_MINUTE = 120_000;
const MUSIC_PER_MINUTE = 150_000;
const SCRIBE_PER_HOUR = 200_000;
const TTS = {
  eleven_flash_v2_5: { creditsPerCharacter: 0.5, maxCharacters: 40_000 },
  eleven_turbo_v2_5: { creditsPerCharacter: 0.5, maxCharacters: 40_000 },
  eleven_multilingual_v2: { creditsPerCharacter: 1, maxCharacters: 10_000 },
};

export type ElevenVoiceSettings = {
  stability?: number; similarity_boost?: number; style?: number; use_speaker_boost?: boolean; speed?: number;
};
type ElevenRequest = GenRequest & { voiceSettings?: ElevenVoiceSettings };
type TimedWord = { type: 'word' | 'spacing' | 'audio_event'; text: string; start?: number | null; end?: number | null };
type Transcript = { text: string; words: TimedWord[]; audio_duration_secs?: number | null };
type Done = Extract<PollResult, { state: 'done' }>;
type CompletedJob = { result: Done; cleanup: () => void };
const completed = new Map<string, CompletedJob>(); // Each result is removed on poll, abort, or expiry.

function estimate(req: ElevenRequest): { microUsd: number; model: string } {
  switch (req.kind) {
    case 'voice': {
      if (req.operation === 'clone') return { model: 'instant-voice-cloning', microUsd: 0 };
      if (req.operation === 'design') {
        const characters = req.text ? Array.from(req.text).length : 1000;
        return { model: 'eleven_ttv_v3', microUsd: characters * MICRO_USD_PER_CREDIT };
      }
      const model = req.model ?? 'eleven_flash_v2_5';
      if (!Object.hasOwn(TTS, model)) throw new ContentError(tr('Unsupported ElevenLabs speech model.'));
      const price = TTS[model as keyof typeof TTS];
      const characters = Array.from(req.text).length;
      if (!req.voiceId || !req.text.trim() || characters > price.maxCharacters) {
        throw new ContentError(tr('ElevenLabs requires a voice ID and up to {max} characters.', { max: price.maxCharacters }));
      }
      return { model, microUsd: Math.ceil(characters * price.creditsPerCharacter) * MICRO_USD_PER_CREDIT };
    }
    case 'sfx':
      if (!Number.isFinite(req.seconds) || req.seconds < 0.5 || req.seconds > 30) {
        throw new ContentError(tr('ElevenLabs sound effects must run between 0.5 and 30 seconds.'));
      }
      return { model: SFX_MODEL, microUsd: Math.ceil(req.seconds * SFX_PER_MINUTE / 60) };
    case 'music':
      if (!Number.isFinite(req.seconds) || req.seconds < 3 || req.seconds > 600) {
        throw new ContentError(tr('ElevenLabs music must run between 3 and 600 seconds.'));
      }
      return { model: MUSIC_MODEL, microUsd: Math.ceil(Math.round(req.seconds * 1_000) * MUSIC_PER_MINUTE / 60_000) };
    case 'transcript': {
      const seconds = req.seconds;
      if (!Number.isFinite(seconds) || seconds < 0.1 || seconds > MAX_TRANSCRIPT_SECONDS) {
        throw new ContentError(tr('ElevenLabs requires audio between 0.1 seconds and 10 hours for transcription.'));
      }
      return { model: SCRIBE_MODEL, microUsd: Math.ceil(seconds * SCRIBE_PER_HOUR / 3_600) };
    }
    default:
      throw new Error('ElevenLabs supports voice, sound effects, music, and transcription requests.');
  }
}

async function request(path: string, key: string, signal: AbortSignal, body?: FormData | Record<string, unknown>) {
  const multipart = body instanceof FormData;
  const headers: Record<string, string> = { 'xi-api-key': key };
  if (body && !multipart) headers['Content-Type'] = 'application/json';
  const response = await fetch(API + path, {
    method: body ? 'POST' : 'GET', headers, signal, redirect: 'error',
    body: multipart ? body : body ? JSON.stringify(body) : undefined,
  }).catch(() => { throw new Error('ElevenLabs request failed.'); });
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    const code = body?.detail?.status ?? body?.error?.code;
    if (code === 'quota_exceeded' || code === 'insufficient_balance') throw new ContentError(tr('Not enough ElevenLabs credits.'));
    if (code === 'content_moderation' || code === 'voice_not_allowed') throw new ContentError(tr('ElevenLabs rejected the content.'));
    if (code === 'invalid_input' || response.status === 422) throw new ContentError(tr('ElevenLabs rejected the generation settings.'));
    throw new ContentError(tr('ElevenLabs request failed (HTTP {status}).', { status: response.status }));
  }
  return response;
}

async function responseJson<T>(response: Response): Promise<T> {
  return response.json().catch(() => { throw new Error('ElevenLabs returned an invalid response.'); }) as Promise<T>;
}

function creditsUsed(response: Response): number | undefined {
  const value = response.headers.get('character-cost');
  if (!value?.trim()) return undefined;
  const credits = Number(value);
  return Number.isFinite(credits) && credits >= 0 ? credits : undefined;
}

function srtTimestamp(seconds: number): string {
  const milliseconds = Math.max(0, Math.round(seconds * 1_000));
  const hours = Math.floor(milliseconds / 3_600_000);
  const minutes = Math.floor(milliseconds / 60_000) % 60;
  const wholeSeconds = Math.floor(milliseconds / 1_000) % 60;
  const time = [hours, minutes, wholeSeconds].map(value => String(value).padStart(2, '0')).join(':');
  return time + ',' + String(milliseconds % 1_000).padStart(3, '0');
}

function subtitles(words: TimedWord[]): string {
  return cues(words).map((cue, index) =>
    `${index + 1}\n${srtTimestamp(cue.start)} --> ${srtTimestamp(Math.max(cue.end, cue.start + 0.001))}\n${cue.text}\n`).join('\n');
}

function cues(words: TimedWord[]) {
  const out: { start: number; end: number; text: string }[] = [];
  let start = 0;
  let end = 0;
  let text = '';
  function flush() {
    if (text.trim()) out.push({ start, end, text: text.trim() });
    text = '';
  }
  for (const word of words) {
    if (word.type === 'spacing') {
      if (text) text += ' ';
      continue;
    }
    if (typeof word.start !== 'number' || typeof word.end !== 'number') continue;
    if (text && (word.start - end >= 1 || word.end - start > 4 || text.length + word.text.length > 48)) flush();
    if (!text) start = word.start;
    end = word.end;
    text += word.text.replace(/\s+/g, ' ');
  }
  flush();
  return out;
}

// Caption drafts for the native client's media cards; the caller settles the cost in the ledger.
export async function transcribeCues(path: string, key: string, signal: AbortSignal) {
  const form = new FormData();
  form.append('file', await openAsBlob(path), 'audio' + extname(path).toLowerCase());
  form.append('model_id', SCRIBE_MODEL);
  form.append('timestamps_granularity', 'word');
  form.append('tag_audio_events', 'false');
  const response = await request('/v1/speech-to-text', key, signal, form);
  const transcript = await responseJson<Transcript>(response);
  if (typeof transcript.text !== 'string' || !Array.isArray(transcript.words)) throw new Error('ElevenLabs returned an invalid transcript.');
  const seconds = typeof transcript.audio_duration_secs === 'number' && Number.isFinite(transcript.audio_duration_secs)
    ? transcript.audio_duration_secs : 0;
  const credits = creditsUsed(response);
  return {
    durationMs: Math.round(seconds * 1_000),
    segments: cues(transcript.words).map(cue => ({ text: cue.text, startMs: Math.round(cue.start * 1_000), endMs: Math.round(Math.max(cue.end, cue.start + 0.001) * 1_000) })),
    creditsUsed: credits,
    costMicroUsd: credits === undefined ? Math.ceil(seconds * SCRIBE_PER_HOUR / 3_600) : Math.ceil(credits * MICRO_USD_PER_CREDIT),
  };
}

export const elevenlabs = {
  id: 'elevenlabs', label: 'ElevenLabs', kinds: ['voice', 'sfx', 'music', 'transcript'], keyAccount: 'elevenlabs', zeroMeansPlan: true,
  estimate,
  async start(req: ElevenRequest, key, signal) {
    const { model } = estimate(req);
    let response: Response;
    let files: ProviderFile[];
    let durationCost: number | undefined;
    switch (req.kind) {
      case 'voice':
        if (req.operation === 'clone') {
          const cloned = await cloneVoice(req, key, signal);
          if (!cloned.voice_id || cloned.voice_id.includes(key)) throw new Error('Invalid voice ID');
          return remember({ state: 'done', files: [], voice: {
            name: req.name, voiceId: cloned.voice_id, requiresVerification: cloned.requires_verification,
          } }, signal);
        }
        if (req.operation === 'design') {
          const result = await designVoice({ description: req.prompt, text: req.text }, key, signal);
          const credits = result.creditsUsed;
          return remember({ state: 'done', files: result.previews.map(p => p.file), creditsUsed: credits,
            costMicroUsd: Math.ceil((credits ?? Array.from(result.text).length) * MICRO_USD_PER_CREDIT) }, signal);
        }
        response = await request('/v1/text-to-speech/' + encodeURIComponent(req.voiceId) + MP3, key, signal, {
          text: req.text, model_id: model, voice_settings: req.voiceSettings,
        });
        break;
      case 'sfx':
        response = await request('/v1/sound-generation' + MP3, key, signal, {
          text: req.prompt, duration_seconds: req.seconds, model_id: model,
        });
        break;
      case 'music':
        response = await request('/v1/music' + MP3, key, signal, {
          prompt: req.prompt, music_length_ms: Math.round(req.seconds * 1_000), model_id: model,
        });
        break;
      case 'transcript': {
        const form = new FormData();
        const ext = extname(req.audioPath).toLowerCase();
        form.append('file', await openAsBlob(req.audioPath), 'audio' + ext);
        form.append('model_id', model);
        form.append('timestamps_granularity', 'word');
        form.append('tag_audio_events', 'false');
        response = await request('/v1/speech-to-text', key, signal, form);
        break;
      }
      default:
        throw new Error('Unsupported ElevenLabs generation.');
    }
    if (req.kind === 'transcript') {
      const transcript = await responseJson<Transcript>(response);
      if (typeof transcript.text !== 'string' || !Array.isArray(transcript.words)) {
        throw new Error('ElevenLabs returned an invalid transcript.');
      }
      files = [
        { ext: '.json', bytes: Buffer.from(JSON.stringify(transcript, null, 2) + '\n') },
        { ext: '.srt', bytes: Buffer.from(subtitles(transcript.words)) },
      ];
      const duration = transcript.audio_duration_secs;
      if (typeof duration === 'number' && Number.isFinite(duration) && duration >= 0) {
        durationCost = Math.ceil(duration * SCRIBE_PER_HOUR / 3_600);
      }
    } else {
      const bytes = new Uint8Array(await response.arrayBuffer().catch(() => { throw new Error('ElevenLabs audio download failed.'); }));
      files = [{ ext: '.mp3', bytes }];
    }

    signal.throwIfAborted();
    const credits = creditsUsed(response);
    const costMicroUsd = credits === undefined ? durationCost : Math.ceil(credits * MICRO_USD_PER_CREDIT);
    return remember({ state: 'done', files, costMicroUsd, creditsUsed: credits }, signal);
  },
  async poll(providerJobId, _key, signal): Promise<PollResult> {
    signal.throwIfAborted();
    const job = completed.get(providerJobId);
    if (!job) return { state: 'failed', error: 'ElevenLabs result is unavailable.' };
    job.cleanup();
    return job.result;
  },
  async balance(key, signal) {
    const response = await request('/v1/user/subscription', key, signal);
    const { character_limit, character_count } = await responseJson<{ character_limit: number; character_count: number }>(response);
    if (!Number.isSafeInteger(character_limit) || !Number.isSafeInteger(character_count)) return null;
    return tr('{count} credits remaining', { count: formatNumber(Math.max(0, character_limit - character_count)) });
  },
} satisfies ContentProvider;

function remember(result: Done, signal: AbortSignal) {
  const providerJobId = randomUUID();
  const expiry = setTimeout(() => cleanup(), 5 * 60_000).unref();
  const cleanup = () => {
    clearTimeout(expiry);
    signal.removeEventListener('abort', cleanup);
    completed.delete(providerJobId);
  };
  signal.addEventListener('abort', cleanup, { once: true });
  completed.set(providerJobId, { result, cleanup });
  return { providerJobId };
}

type Voice = { voice_id: string; name?: string; category?: string; preview_url?: string | null };

export async function listVoices(key: string, signal: AbortSignal): Promise<Voice[]> {
  const voices: Voice[] = [];
  const query = new URLSearchParams({ page_size: '100' });
  for (;;) {
    const response = await request('/v2/voices?' + query, key, signal);
    const page = await responseJson<{ voices: Voice[]; has_more: boolean; next_page_token?: string | null }>(response);
    voices.push(...page.voices);
    if (!page.has_more) return voices;
    if (!page.next_page_token || page.next_page_token === query.get('next_page_token')) {
      throw new Error('ElevenLabs returned an invalid voices page.');
    }
    query.set('next_page_token', page.next_page_token);
  }
}

// Call from the tools layer after approving the voice clone and samples.
export async function cloneVoice(input: { name: string; samples: string[]; description?: string }, key: string, signal: AbortSignal) {
  if (!input.name.trim() || !input.samples.length) throw new Error('ElevenLabs requires a voice name and at least one sample.');
  const form = new FormData();
  form.append('name', input.name);
  if (input.description) form.append('description', input.description);
  for (const [index, path] of input.samples.entries()) {
    form.append('files', await openAsBlob(path), 'sample-' + (index + 1) + extname(path).toLowerCase());
  }
  const response = await request('/v1/voices/add', key, signal, form);
  return responseJson<{ voice_id: string; requires_verification: boolean }>(response);
}

export async function designVoice(input: { description: string; text?: string }, key: string, signal: AbortSignal) {
  const response = await request('/v1/text-to-voice/design' + MP3, key, signal, {
    voice_description: input.description, model_id: 'eleven_ttv_v3',
    text: input.text, auto_generate_text: !input.text,
  });
  const result = await responseJson<{
    text: string;
    previews: { generated_voice_id: string; audio_base_64: string; media_type: string; duration_secs: number }[];
  }>(response);
  return {
    text: result.text, creditsUsed: creditsUsed(response),
    previews: result.previews.map(preview => ({
      generatedVoiceId: preview.generated_voice_id, durationSeconds: preview.duration_secs,
      file: { ext: '.mp3', bytes: Buffer.from(preview.audio_base_64, 'base64') },
    })),
  };
}

export async function createDesignedVoice(input: { name: string; description: string; generatedVoiceId: string }, key: string, signal: AbortSignal) {
  const response = await request('/v1/text-to-voice', key, signal, {
    voice_name: input.name, voice_description: input.description, generated_voice_id: input.generatedVoiceId,
  });
  return responseJson<Voice>(response);
}
