import { useEffect, useState, type CSSProperties } from 'react';
import type { ContentJob, ContentJobState, RichDetail } from '../../../server/protocol.ts';
import { locale, tr } from '../i18n.ts';
import { folderOf, useSession, useStore, type RichItem } from '../store.ts';
import { Pending, tilde } from '../bits.tsx';
import { useContent, useProviderName, usd } from './state.ts';
import { ctSend } from './send.ts';
import { RevisionMedia } from './Media.tsx';

type Detail = Extract<RichDetail, { kind: 'content-job' }>;

const STATE: Record<ContentJobState, string> = {
  'awaiting-approval': 'Waiting for approval', queued: 'Queued', running: 'Generating', done: 'Done', failed: 'Failed', cancelled: 'Cancelled',
};
// Folders whose assets a finished card asked for, so many cards ask once.
const asked = new Set<string>();
const ASKED_MAX = 50;

// Progress may come as a fraction or a percent.
const fraction = (p: number | undefined) => (p === undefined ? null : Math.max(0, Math.min(1, p > 1 ? p / 100 : p)));

export function costText(job: ContentJob) {
  // A plan that bills in credits (ElevenLabs) shows what the plan counted, not dollars.
  if (job.state === 'done' && job.creditsUsed !== undefined) return tr(job.creditsUsed === 1 ? '{n} credit' : '{n} credits', { n: job.creditsUsed.toLocaleString(locale) });
  if (job.state === 'done' && job.costMicroUsd !== undefined) return job.costMicroUsd === 0 ? tr('Free') : usd(job.costMicroUsd);
  if (job.free) return tr('Free');
  return tr('Estimate {amount}', { amount: usd(job.estimateMicroUsd) });
}

// A content tool's job: waits for approval, runs, then shows its result in the matching player. content-job messages keep it live.
export function JobCard({ item }: { item: RichItem }) {
  const d = item.detail as Detail;
  const sessionId = useSession();
  const live = useContent((s) => s.jobs[d.job.id]);
  const job = live ?? item.result?.job ?? d.job;
  const asset = useContent((s) => (job.assetId ? s.byId[job.assetId] : undefined));
  const provider = useProviderName(job.provider);
  const folder = useStore((s) => folderOf(s, sessionId));
  const home = useStore((s) => s.home);
  const connected = useStore((s) => s.connected);
  const [acting, setActing] = useState<'approve' | 'deny' | 'cancel' | null>(null);

  // A new state answers the click, so the buttons come back for the next one.
  useEffect(() => setActing(null), [job.state]);
  // The result's player needs the revision's signed URL, which the asset list carries.
  const needAsset = job.state === 'done' && !!job.assetId && !asset;
  useEffect(() => {
    if (!needAsset || !folder || !connected || asked.has(folder)) return;
    asked.add(folder);
    if (asked.size > ASKED_MAX) asked.delete(asked.values().next().value!);
    ctSend({ type: 'content-assets-load', folder });
  }, [needAsset, folder, connected]);

  const answer = (approve: boolean) => {
    if (acting) return;
    if (ctSend({ type: 'content-job-answer', jobId: job.id, approve })) setActing(approve ? 'approve' : 'deny');
  };
  const cancel = () => {
    if (acting) return;
    if (ctSend({ type: 'content-job-cancel', jobId: job.id })) setActing('cancel');
  };

  const rev = asset ? asset.revisions.find((r) => r.revision === job.revision) ?? asset.revisions.at(-1) : undefined;
  const p = fraction(job.progress);
  const working = job.state === 'queued' || job.state === 'running';
  const status = tr(STATE[job.state]);

  return (
    <div className="frame ct-job" data-id={item.id} data-state={job.state}>
      <div className="fh">
        <span className="tool mono">{item.name.replace(/^mcp__app__/, '')}</span>
        <span className="n" title={job.title}>{job.title}</span>
        <span className="end ct-chip" data-state={job.state} title={status}>{status}</span>
      </div>
      <div className="ct-job-meta">
        <span>{job.model ? `${provider} · ${job.model}` : provider}</span>
        <span className="mono ct-cost">{costText(job)}</span>
      </div>
      {job.state === 'awaiting-approval' && job.approval && (
        <div className="ct-ask" data-reason={job.approval.reason}>
          <p>{job.approval.text}</p>
        </div>
      )}
      {working && (
        <div className="ct-prog">
          <div
            className={`ct-track${p === null ? ' ind' : ''}`} role="progressbar" aria-label={status}
            aria-valuemin={0} aria-valuemax={100} aria-valuenow={p === null ? undefined : Math.round(p * 100)}
            style={p === null ? undefined : ({ '--p': p } as CSSProperties)}
          >
            <i />
          </div>
          <span className="mono">{p === null ? '' : `${Math.round(p * 100)}%`}</span>
        </div>
      )}
      {job.state === 'done' && (
        rev ? <div className="ct-result"><RevisionMedia rev={rev} title={job.title} /></div>
          : job.output ? <div className="ct-out mono" title={job.output}>{tilde(job.output, home)}</div>
          : job.assetId ? <div className="vmsg"><Pending text={tr('Loading the result…')} /></div>
          : null
      )}
      {job.state === 'failed' && <div className="vmsg bad">{job.error || tr('The job failed.')}</div>}
      {job.state === 'cancelled' && job.error && <div className="vmsg">{job.error}</div>}
      {(job.state === 'awaiting-approval' || working) && (
        <div className="cf">
          {acting ? <Pending text={tr(acting === 'approve' ? 'Approving…' : acting === 'deny' ? 'Denying…' : 'Cancelling…')} /> : <span />}
          <span className="rnd-acts">
            {job.state === 'awaiting-approval' ? (
              <>
                <button type="button" className="opt" disabled={!!acting} onClick={() => answer(false)}>{tr('Deny')}</button>
                <button type="button" className="go2" disabled={!!acting} onClick={() => answer(true)}>{tr(job.approval?.reason === 'cap' ? 'Approve over cap' : 'Approve')}</button>
              </>
            ) : (
              <button type="button" className="opt" disabled={!!acting} onClick={cancel}>{tr('Cancel')}</button>
            )}
          </span>
        </div>
      )}
    </div>
  );
}
