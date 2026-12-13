import { appendFile, mkdir, open } from 'node:fs/promises';
import { join } from 'node:path';
import { contentRoot } from './paths.ts';
import { obj, rawConfig } from '../config.ts';

type Entry = { action: 'reserve' | 'settle' | 'release'; provider: string; month: string; jobId: string; microUsd: number; creditsUsed?: number };
const path = join(contentRoot, 'ledger.jsonl');
const holds = new Map<string, Entry>();
const totals = new Map<string, { spentMicroUsd: number; reservedMicroUsd: number; spentCredits: number }>();
const monthOf = (d = new Date()) => d.getFullYear() + '-' + String(d.getMonth() + 1).padStart(2, '0');

function apply(row: Entry) {
  const key = row.provider + ':' + row.month;
  const total = totals.get(key) ?? { spentMicroUsd: 0, reservedMicroUsd: 0, spentCredits: 0 };
  if (row.action === 'reserve') {
    holds.set(row.jobId, row);
    total.reservedMicroUsd += row.microUsd;
  } else {
    total.reservedMicroUsd -= holds.get(row.jobId)?.microUsd ?? 0;
    holds.delete(row.jobId);
    if (row.action === 'settle') {
      total.spentMicroUsd += row.microUsd;
      total.spentCredits += row.creditsUsed ?? 0;
    }
  }
  totals.set(key, total);
}

async function append(row: Entry) {
  await appendFile(path, JSON.stringify(row) + '\n', { mode: 0o600, flush: true });
  apply(row);
}

export async function recoverLedger() {
  await mkdir(contentRoot, { recursive: true, mode: 0o700 });
  const file = await open(path, 'a+', 0o600);
  try {
    const { size } = await file.stat();
    let offset = 0;
    const skipped = '\t#truncated';
    for await (const line of file.readLines({ autoClose: false })) {
      offset += Buffer.byteLength(line) + 1;
      if (!line || line.endsWith(skipped)) continue;
      try {
        apply(JSON.parse(line));
      } catch (error) {
        if (!(error instanceof SyntaxError) || offset <= size) throw error;
        console.warn('Skipping truncated final content ledger entry.');
        // Mark the fragment so later appends and subsequent boots still see a clear record boundary.
        await file.appendFile(skipped);
      }
    }
    if (offset > size) await file.appendFile('\n');
  } finally {
    await file.close();
  }
  for (const row of holds.values()) await append({ ...row, action: 'release' });
}

export function spend(provider: string) {
  const month = monthOf();
  const value = obj(rawConfig.value.contentCaps)[provider];
  const capMicroUsd = typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : provider === 'pika' ? 30_000_000 : 0;
  return { month, capMicroUsd, spentMicroUsd: 0, reservedMicroUsd: 0, spentCredits: 0, ...totals.get(provider + ':' + month) };
}

let queue: Promise<unknown> = Promise.resolve();
function serialize<T>(fn: () => Promise<T>) {
  const result = queue.then(fn);
  queue = result.catch(() => undefined);
  return result;
}

// Check again after a step approval: another job may have used the remaining budget.
export function reserve(provider: string, jobId: string, microUsd: number, step: boolean, approved?: 'cap' | 'step', zeroMeansPlan = false) {
  return serialize(async () => {
    const { month, spentMicroUsd, reservedMicroUsd, capMicroUsd } = spend(provider);
    const limited = !(zeroMeansPlan && capMicroUsd === 0);
    if (approved !== 'cap' && limited && microUsd > 0 && microUsd > capMicroUsd - spentMicroUsd - reservedMicroUsd) return 'cap' as const;
    if (step && !approved) return 'step' as const;
    await append({ provider, jobId, month, microUsd, action: 'reserve' });
  });
}

export function finishSpend(jobId: string, cost?: number, creditsUsed?: number) {
  return serialize(async () => {
    const row = holds.get(jobId);
    if (row) await append({ ...row, action: cost === undefined ? 'release' : 'settle', microUsd: cost ?? row.microUsd, creditsUsed });
  });
}
