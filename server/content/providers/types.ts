import type { ContentKind } from '../../protocol.ts';

export type GenRequest =
  | { kind: 'video'; prompt: string; imagePath?: string; aspect: string; seconds: number; model?: string }
  | { kind: 'image'; prompt: string; refs?: string[]; aspect: string; count: number; model?: string }
  | { kind: 'voice'; operation?: 'speech'; text: string; voiceId: string; model?: 'eleven_flash_v2_5' | 'eleven_turbo_v2_5' | 'eleven_multilingual_v2' }
  | { kind: 'voice'; operation: 'clone'; name: string; samples: string[]; description?: string }
  | { kind: 'voice'; operation: 'design'; prompt: string; text?: string }
  | { kind: 'sfx'; prompt: string; seconds: number }
  | { kind: 'music'; prompt: string; seconds: number }
  | { kind: 'transcript'; audioPath: string; words: boolean; seconds: number };

export type ProviderFile = { ext: string; bytes: Uint8Array };
export type PollResult =
  | { state: 'running'; progress?: number }
  | { state: 'done'; files: ProviderFile[]; costMicroUsd?: number; creditsUsed?: number; free?: boolean; voice?: SavedVoice }
  | { state: 'failed'; error: string; costMicroUsd?: number };

export type SavedVoice = { name: string; voiceId: string; requiresVerification: boolean };

// Only local messages, never HTTP bodies, headers or filesystem errors.
export class ContentError extends Error {}
export class PollError extends Error {
  retryAfterMs?: number;
  costMicroUsd?: number;
}

export interface ContentProvider {
  id: string; label: string; kinds: ContentKind[]; keyAccount: string;
  zeroMeansPlan?: boolean;
  cancel?(providerJobId: string, key: string, signal: AbortSignal): Promise<void>;
  estimate(req: GenRequest): { microUsd: number; free?: boolean; model: string };
  quote?(req: GenRequest, key: string, signal: AbortSignal): Promise<{ microUsd: number } | null>;
  start(req: GenRequest, key: string, signal: AbortSignal): Promise<{ providerJobId: string }>;
  poll(providerJobId: string, key: string, signal: AbortSignal): Promise<PollResult>;
  balance?(key: string, signal: AbortSignal): Promise<string | null>;
}
