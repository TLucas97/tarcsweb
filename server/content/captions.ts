import { randomUUID } from 'node:crypto';
import { stat } from 'node:fs/promises';
import { isAbsolute } from 'node:path';
import type { CaptionsDraft } from '../protocol.ts';
import { tr } from '../i18n.ts';
import { readKey } from './keys.ts';
import { finishSpend, reserve } from './ledger.ts';
import { elevenlabs, transcribeCues } from './providers/elevenlabs.ts';
import { ContentError } from './providers/types.ts';

const MAX_BYTES = 1_000_000_000; // ElevenLabs speech-to-text upload limit.

export async function draftCaptions(path: string): Promise<CaptionsDraft> {
  try {
    const info = isAbsolute(path) ? await stat(path).catch(() => null) : null;
    if (!info?.isFile() || info.size > MAX_BYTES) throw new ContentError(tr('Could not load the audio'));
    const { key, value } = await readKey(elevenlabs);
    if (key === 'missing') throw new ContentError(tr('Add an ElevenLabs key in Integrations to draft captions.'));
    const jobId = 'captions-' + randomUUID();
    if (await reserve('elevenlabs', jobId, 0, false, undefined, true)) throw new ContentError(tr('Could not transcribe the audio'));
    try {
      const { durationMs, segments, costMicroUsd, creditsUsed } = await transcribeCues(path, value, AbortSignal.timeout(10 * 60_000));
      await finishSpend(jobId, costMicroUsd, creditsUsed);
      return { type: 'captions-draft', path, durationMs, segments };
    } catch (error) {
      await finishSpend(jobId);
      throw error;
    }
  } catch (error) {
    return { type: 'captions-draft', path, error: error instanceof ContentError ? error.message : tr('Could not transcribe the audio') };
  }
}
