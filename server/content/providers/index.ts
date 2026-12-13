import type { ContentProvider } from './types.ts';
import { fake } from './fake.ts';
import { pika } from './pika.ts';
import { elevenlabs } from './elevenlabs.ts';

export const providers = new Map<string, ContentProvider>();
if (process.env.CW_CONTENT_FAKE === '1') providers.set(fake.id, fake);

providers.set(pika.id, pika);
providers.set(elevenlabs.id, elevenlabs);
