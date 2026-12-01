import { parentPort } from 'node:worker_threads';
import { countEdits } from './diff.ts';

const port = parentPort!;
port.on('message', ([before, after]: [string, string]) => port.postMessage(countEdits(before, after)));
