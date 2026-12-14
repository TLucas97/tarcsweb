import { readFile } from 'node:fs/promises';
import { extname, join } from 'node:path';
import { setTimeout } from 'node:timers/promises';
import type { ContentProvider } from './types.ts';

export const fake: ContentProvider = {
  id: 'fake', label: 'Fake', keyAccount: '', zeroMeansPlan: true, kinds: ['video', 'image', 'voice', 'sfx', 'music', 'transcript'],
  estimate: req => ({ model: 'fake', microUsd: req.kind === 'video' ? 100_000 : 10_000 }),
  async start(req) {
    if (req.kind === 'voice' && req.operation === 'clone') {
      return { providerJobId: JSON.stringify({ voice: { name: req.name, voiceId: 'fake-voice', requiresVerification: false } }) };
    }
    const files = req.kind === 'video' ? [req.aspect === '9:16' ? 'flex-916.mp4' : 'flex-169.mp4']
      : req.kind === 'voice' && req.operation === 'design' ? Array<string>(3).fill('flex-169.mp3')
      : req.kind === 'image' ? Array.from({ length: req.count }, (_, i) => i % 2 ? 'frame-b.png' : 'frame-a.png')
      : req.kind === 'transcript' ? ['transcript.json', 'transcript.srt'] : ['flex-169.mp3'];
    return { providerJobId: JSON.stringify({ files, costMicroUsd: this.estimate(req).microUsd }) };
  },
  async poll(id, _key, signal) {
    await setTimeout(3000, undefined, { signal });
    const { files, costMicroUsd, voice } = JSON.parse(id) as { files: string[]; costMicroUsd: number; voice?: import('./types.ts').SavedVoice };
    if (voice) return { state: 'done', files: [], voice, costMicroUsd: 0 };
    return { state: 'done', costMicroUsd, files: await Promise.all(files.map(async name => ({
      ext: extname(name), bytes: name === 'transcript.json' ? Buffer.from('{"text":"Fake transcript"}')
        : name === 'transcript.srt' ? Buffer.from('1\n00:00:00,000 --> 00:00:01,000\nFake transcript\n')
        : await readFile(join(process.env.CW_CONTENT_FIXTURES ?? join(import.meta.dirname, 'fixtures'), name), { signal }),
    }))) };
  },
};
