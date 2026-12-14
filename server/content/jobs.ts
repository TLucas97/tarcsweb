import { randomUUID } from 'node:crypto';
import { join } from 'node:path';
import { setTimeout } from 'node:timers/promises';
import type { ContentJob, ContentProviderView, ServerMessage } from '../protocol.ts';
import { config, type Language } from '../config.ts';
import { tr } from '../i18n.ts';
import { readKey, setKey } from './keys.ts';
import { finishSpend, recoverLedger, reserve, spend } from './ledger.ts';
import { contentRoot, projectOf } from './paths.ts';
import { assets, readList, replaceJson, saveOutputs, saveVoice } from './store.ts';
import { providers } from './providers/index.ts';
import { ContentError, PollError, type ContentProvider, type GenRequest, type PollResult } from './providers/types.ts';

type Task = {
  job: ContentJob; request: GenRequest; provider: ContentProvider; target?: string; controller: AbortController;
  approved?: 'cap' | 'step'; saving?: boolean; busy?: boolean;
  done: (job: ContentJob, paths: string[]) => void;
};
const active = new Map<string, Task>(); // At most 64 pending, including approval cards.
const history: ContentJob[] = []; // Newest 100 finished jobs.
const BALANCE_TTL = 60_000;
const balances = new Map<string, { language: Language; text: string | null; expires: number; pending?: Promise<void> }>();
const path = join(contentRoot, 'jobs.json');
export let broadcast: (message: ServerMessage) => void;
let snapshots: Promise<void> = Promise.resolve();

export function currentJobs() {
  return [...active.values()].map(t => t.job).concat(history);
}

function snapshot() {
  const save = snapshots.then(() => replaceJson(path, currentJobs()));
  snapshots = save.catch(() => broadcast({ type: 'notice', message: tr('Could not save content jobs.') }));
  return save;
}

export async function initContent(send: typeof broadcast) {
  broadcast = send;
  await recoverLedger();
  const saved = await readList<ContentJob>(path);
  for (const job of saved) {
    if (!job.endedAt) {
      job.state = 'failed';
      job.error = tr('Generation interrupted by a server restart.');
      delete job.approval;
      job.endedAt = Date.now();
    }
    if (history.length < 100) history.push(job);
  }
  if (saved.length) await snapshot();
}

export async function providerViews(balance = false): Promise<ContentProviderView[]> {
  return Promise.all([...providers.values()].map(async p => {
    const view: ContentProviderView = { id: p.id, label: p.label, kinds: p.kinds, key: 'missing', zeroMeansPlan: p.zeroMeansPlan, ...spend(p.id) };
    try {
      const { key, value } = await readKey(p);
      view.key = key;
      if (p.balance) {
        let cached = balances.get(p.id);
        if (!value || cached?.language !== config.language) {
          balances.delete(p.id);
          cached = undefined;
        }
        if (value && balance) {
          const entry = cached ?? { language: config.language, text: null, expires: 0 };
          balances.set(p.id, entry);
          if (Date.now() >= entry.expires) {
            entry.pending ??= p.balance(value, AbortSignal.timeout(8000)).then(text => {
              if (config.language === entry.language) entry.text = text?.includes(value) ? null : text;
            }).finally(() => {
              entry.expires = Date.now() + BALANCE_TTL;
              delete entry.pending;
            });
            try {
              await entry.pending;
            } finally {
              view.balance = balances.get(p.id) === entry ? entry.text : null;
            }
          }
        }
        view.balance ??= balances.get(p.id)?.text ?? null;
      }
    } catch (error) {
      // A provider's own reason (a key without plan access, say) explains a missing balance better.
      view.error = error instanceof ContentError ? error.message : tr('Could not read provider details.');
    }
    return view;
  }));
}

export async function configure(id: string, key?: string | null, cap?: number) {
  const { checkPatch, saveSettings } = await import('../settings.ts');
  const provider = providers.get(id);
  const patch = { contentCaps: { [id]: cap ?? 0 } };
  if (!provider || checkPatch(patch)) return tr('Unknown setting');
  try {
    if (key !== undefined) {
      await setKey(provider, key?.trim() || null);
      balances.delete(id);
    }
    if (cap !== undefined && await saveSettings(patch)) return tr('Could not save the monthly cap.');
    return null;
  } catch {
    return tr('Could not save provider settings.');
  }
}

export async function submit(request: GenRequest, args: {
  sessionId: string; folder: string; toolUseId: string; title: string; provider?: string; assetId?: string; signal?: AbortSignal;
}, done: Task['done']) {
  const provider = args.provider ? providers.get(args.provider) : [...providers.values()].find(p => p.kinds.includes(request.kind));
  if (!provider?.kinds.includes(request.kind)) throw new ContentError(tr('No provider for this format.'));
  const project = projectOf(args.folder);
  const kind = request.kind === 'video' || request.kind === 'image' ? request.kind : 'audio';
  if (args.assetId && (request.kind === 'transcript' || !(await assets(project)).some(a => a.id === args.assetId && a.kind === kind))) {
    throw new ContentError(tr('Choose an asset of the same type.'));
  }
  const estimate = provider.estimate(request);
  if (!Number.isSafeInteger(estimate.microUsd) || estimate.microUsd < 0) throw new ContentError(tr('Invalid cost estimate.'));
  let price = estimate.free ? 0 : estimate.microUsd;
  if (provider.quote) {
    try {
      const { value } = await readKey(provider);
      const timeout = AbortSignal.timeout(5000);
      const signal = args.signal ? AbortSignal.any([args.signal, timeout]) : timeout;
      signal.throwIfAborted();
      const quote = value && await provider.quote(request, value, signal);
      if (quote) price = quote.microUsd;
    } catch {
      // Keep the local estimate when quoting is unavailable.
    }
  }
  args.signal?.throwIfAborted();
  if (active.size >= 64) throw new ContentError(tr('Too many pending content jobs.'));
  const job: ContentJob = {
    id: randomUUID(), sessionId: args.sessionId, toolUseId: args.toolUseId, project, title: args.title,
    provider: provider.id, model: estimate.model, kind: request.kind, state: 'queued', createdAt: Date.now(),
    estimateMicroUsd: price, free: estimate.free,
  };
  active.set(job.id, { job, request, provider, target: args.assetId, controller: new AbortController(), done });
  void snapshot();
  broadcast({ type: 'content-job', job });
  setImmediate(() => dispatch(provider.id));
  return { ...job };
}

function dispatch(provider: string) {
  const tasks = [...active.values()].filter(t => t.provider.id === provider);
  let slots = 2 - tasks.filter(t => t.busy).length;
  for (const task of tasks) {
    if (!slots) break;
    if (task.busy || task.job.state !== 'queued') continue;
    slots--;
    task.busy = true;
    void execute(task).finally(() => {
      task.busy = false;
      dispatch(provider);
    });
  }
}

export function answerJob(id: string, approve: boolean) {
  const task = active.get(id);
  if (!task?.job.approval) return;
  if (!approve) return cancelJob(id);
  task.approved = task.job.approval.reason;
  delete task.job.approval;
  task.job.state = 'queued';
  broadcast({ type: 'content-job', job: task.job });
  dispatch(task.provider.id);
}

export function cancelJob(id: string) {
  const task = active.get(id);
  if (!task || task.saving) return;
  task.controller.abort();
  if (!task.busy) complete(task, 'cancelled', []);
}

function complete(task: Task, state: 'cancelled' | 'done' | 'failed', paths: string[]) {
  const { job } = task;
  job.state = state;
  job.endedAt = Date.now();
  delete job.approval;
  active.delete(job.id);
  history.unshift(job);
  if (history.length > 100) history.pop();
  void snapshot();
  broadcast({ type: 'content-job', job });
  task.done(job, paths);
}

async function poll(task: Task, id: string, key: string, deadline: AbortSignal) {
  const { provider, job, controller: { signal: stop } } = task;
  // Pika may finish even after a cancel request. Keep reading until billing is final.
  const signal = provider.cancel ? deadline : AbortSignal.any([stop, deadline]);
  const cancel = () => {
    void provider.cancel?.(id, key, AbortSignal.any([deadline, AbortSignal.timeout(15_000)])).catch(() => {
      broadcast({ type: 'notice', message: tr('Cancellation unconfirmed. Checking the final result.') });
    });
  };
  if (stop.aborted) cancel();
  else stop.addEventListener('abort', cancel, { once: true });
  let delay = 1500;
  try {
    for (;;) {
      signal.throwIfAborted();
      let result: PollResult;
      try {
        result = await provider.poll(id, key, signal);
      } catch (error) {
        if (error instanceof ContentError) throw error;
        const retry = error instanceof PollError ? error : undefined;
        if (retry?.costMicroUsd !== undefined) job.costMicroUsd = retry.costMicroUsd;
        await setTimeout(Math.min(1_200_000, Math.max(delay, retry?.retryAfterMs ?? 0)), undefined, { signal });
        delay = Math.min(30_000, delay * 2);
        continue;
      }
      if (result.state !== 'running') return result;
      if (result.progress !== undefined && result.progress !== job.progress) {
        job.progress = result.progress;
        broadcast({ type: 'content-job', job });
      }
      delay = 1500;
      await setTimeout(delay, undefined, { signal });
    }
  } finally {
    stop.removeEventListener('abort', cancel);
  }
}

async function execute(task: Task) {
  const { job, provider, request, controller: { signal } } = task;
  let paths: string[] = [];
  let creditsUsed: number | undefined;
  let deadline: AbortSignal | undefined;
  let state: 'done' | 'failed' | 'cancelled' = 'failed';
  try {
    const { value } = await readKey(provider);
    signal.throwIfAborted();
    if (provider.keyAccount && !value) {
      job.error = tr('Set the provider key in Settings.');
      throw new Error('Missing key');
    }
    const price = job.estimateMicroUsd;
    const clone = request.kind === 'voice' && request.operation === 'clone';
    const step = clone || !job.free && (job.kind === 'video' || price >= 500_000);
    const reason = await reserve(provider.id, job.id, price, step, task.approved, provider.zeroMeansPlan);
    signal.throwIfAborted();
    if (reason) {
      job.state = 'awaiting-approval';
      job.approval = { reason, text: reason === 'cap' ? tr('Allow this job above the monthly cap?') : tr('Approve this generation?') };
      broadcast({ type: 'content-job', job });
      void snapshot();
      return;
    }
    job.state = 'running';
    await snapshot();
    signal.throwIfAborted();
    broadcast({ type: 'content-job', job });
    deadline = AbortSignal.timeout(20 * 60_000);
    const { providerJobId } = await provider.start(request, value, AbortSignal.any([signal, deadline]));
    // Once accepted, a failed read is not evidence that the provider waived the charge.
    job.costMicroUsd = job.estimateMicroUsd;
    const result = await poll(task, providerJobId, value, deadline);
    const actual = result.costMicroUsd;
    if (actual !== undefined && Number.isSafeInteger(actual) && actual >= 0) job.costMicroUsd = actual;
    if (result.state === 'failed') throw new ContentError(result.error);
    task.saving = true;
    creditsUsed = result.creditsUsed;
    if (creditsUsed !== undefined) job.creditsUsed = creditsUsed;
    if (result.free) job.free = true;
    if (result.voice) {
      job.output = await saveVoice(job, result.voice);
      paths = [job.output, result.voice.voiceId];
    } else {
      const output = await saveOutputs(job, result.files, task.target);
      paths = output.paths;
      const first = output.changed[0]?.revisions.at(-1);
      if (first) {
        job.assetId = first.id;
        job.revision = first.revision;
      } else job.output = paths[0];
      for (const asset of output.changed) broadcast({ type: 'content-asset', asset });
    }
    state = signal.aborted ? 'cancelled' : 'done';
  } catch (error) {
    if (signal.aborted) state = 'cancelled';
    else job.error ??= deadline?.aborted ? tr('Generation timed out.') :
      error instanceof ContentError || error instanceof PollError && error.message ? error.message : tr('Content generation failed.');
  }
  // A completed provider call still costs money when saving its files fails.
  try {
    await finishSpend(job.id, job.costMicroUsd, creditsUsed);
  } catch {
    state = 'failed';
    job.error = tr('Could not record generation cost.');
  }
  complete(task, state, paths);
}
