import { useEffect, useId, useState } from 'react';
import type { ContentAssetView, ContentRevisionView, ReviewAsset } from '../../../server/protocol.ts';
import { tr } from '../i18n.ts';
import { folderOf, useStore } from '../store.ts';
import { Pending } from '../bits.tsx';
import { thumbUrl } from '../LocalImage.tsx';
import { VideoTile } from '../browser/Video.tsx';
import { WaveIcon } from '../AudioMedia.tsx';
import { bytesText, useContent, useProviderName, usd, when } from './state.ts';
import { ctSend } from './send.ts';
import { RevisionMedia } from './Media.tsx';
import { AssetsIcon } from './AssetsIcon.tsx';

type Kind = ReviewAsset['kind'];
type Filter = 'all' | Kind;
const FILTERS: Filter[] = ['all', 'video', 'image', 'audio'];
const FILTER_NAME: Record<Filter, string> = { all: 'All', video: 'Video', image: 'Images', audio: 'Audio' };
const KIND_NAME: Record<Kind, string> = { video: 'Video', image: 'Image', audio: 'Audio' };

const totalCost = (a: ContentAssetView) => a.revisions.reduce((n, r) => n + (r.source?.costMicroUsd ?? 0), 0);

function Thumb({ rev }: { rev: ContentRevisionView | undefined }) {
  if (!rev) return <span className="ct-thumb" />;
  if (rev.kind === 'video') return <span className="ct-thumb"><VideoTile src={rev.url} className="sm" /></span>;
  if (rev.kind === 'audio') return <span className="ct-thumb au"><WaveIcon /></span>;
  return <span className="ct-thumb"><img src={thumbUrl(rev.url)} alt="" loading="lazy" decoding="async" draggable={false} /></span>;
}

// Side tab: the current session's content assets, newest first; a row opens its revisions, player and notes.
export default function AssetsPane({ on, live }: { on: boolean; live: boolean }) {
  const uid = useId();
  const folder = useStore((s) => folderOf(s, s.current));
  const connected = useStore((s) => s.connected);
  // A list shows from the cache at once on a switch back, then the load below refreshes it.
  const mine = useContent((s) => (folder ? s.lists[folder] : undefined)) ?? null;
  const byId = useContent((s) => s.byId);
  const [filter, setFilter] = useState<Filter>('all');
  const [open, setOpen] = useState<string | null>(null);
  useEffect(() => {
    if (live && connected && folder) ctSend({ type: 'content-assets-load', folder });
  }, [live, connected, folder]);
  useEffect(() => setOpen(null), [folder]);

  const all = mine ? mine.ids.map((id) => byId[id]).filter((a): a is ContentAssetView => !!a) : null;
  const shown = all?.filter((a) => filter === 'all' || a.kind === filter) ?? null;
  const count = (f: Filter) => (all ? (f === 'all' ? all.length : all.filter((a) => a.kind === f).length) : 0);

  return (
    <section className="ghp ct-assets" id="sc-assets" role="tabpanel" aria-labelledby="sc-t-assets" hidden={!on}>
      <div className="ghp-tabs" role="tablist" aria-label={tr('Filter by kind')}>
        {FILTERS.map((f) => (
          <button key={f} type="button" role="tab" id={`${uid}-${f}`} aria-selected={filter === f} aria-controls={`${uid}-list`} tabIndex={filter === f ? 0 : -1} onClick={() => setFilter(f)}>
            {tr(FILTER_NAME[f])}{all && <em>{count(f)}</em>}
          </button>
        ))}
      </div>
      <div className="ghp-list" id={`${uid}-list`} role="tabpanel" aria-labelledby={`${uid}-${filter}`} aria-busy={!shown && !!folder}>
        {!folder ? (
          <div className="ct-empty"><AssetsIcon /><p>{tr('Open a session to see its assets')}</p></div>
        ) : !shown ? (
          <ul className="ct-rows" aria-hidden="true">
            {[0, 1, 2].map((i) => <li key={i} className="ct-row sk"><span className="set-sk" style={{ width: 44, height: 44 }} /><span className="set-sk" style={{ width: `${60 - i * 10}%`, height: 14 }} /></li>)}
          </ul>
        ) : !shown.length ? (
          <div className="ct-empty"><AssetsIcon /><p>{tr(filter === 'all' ? 'No assets in this project yet' : 'No assets of this kind')}</p></div>
        ) : (
          <ul className="ct-rows">
            {shown.map((a) => (
              <AssetRow key={a.id} a={a} open={open === a.id} onToggle={() => setOpen(open === a.id ? null : a.id)} />
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}

function AssetRow({ a, open, onToggle }: { a: ContentAssetView; open: boolean; onToggle: () => void }) {
  const uid = useId();
  const last = a.revisions.at(-1);
  const cost = totalCost(a);
  return (
    <li className={`ct-row${open ? ' open' : ''}`}>
      <button type="button" className="ct-row-b" aria-expanded={open} aria-controls={`${uid}-d`} onClick={onToggle}>
        <Thumb rev={last} />
        <span className="m">
          <b title={a.title}>{a.title}</b>
          <span className="ct-row-meta">
            {tr(KIND_NAME[a.kind])}
            {' · '}{tr(a.revisions.length === 1 ? '{n} revision' : '{n} revisions', { n: a.revisions.length })}
            {cost > 0 && <> · <span className="mono">{usd(cost)}</span></>}
            {a.notes.length > 0 && <> · {tr(a.notes.length === 1 ? '{n} note' : '{n} notes', { n: a.notes.length })}</>}
          </span>
        </span>
        <time className="ct-when" dateTime={new Date(a.updatedAt).toISOString()}>{when(a.updatedAt)}</time>
      </button>
      {open && <AssetDetail id={`${uid}-d`} a={a} />}
    </li>
  );
}

function AssetDetail({ id, a }: { id: string; a: ContentAssetView }) {
  const [revision, setRevision] = useState(() => a.revisions.at(-1)?.revision ?? 1);
  const [note, setNote] = useState('');
  const [adding, setAdding] = useState<number | null>(null);
  const rev = a.revisions.find((r) => r.revision === revision) ?? a.revisions.at(-1);
  // A new revision arriving while open becomes the one shown.
  const newest = a.revisions.at(-1)?.revision;
  useEffect(() => {
    if (newest) setRevision(newest);
  }, [newest]);
  // The asset message with one more note ends the wait.
  useEffect(() => {
    if (adding !== null && a.notes.length > adding) setAdding(null);
  }, [a.notes.length, adding]);
  const add = () => {
    const text = note.trim();
    if (!text || adding !== null) return;
    if (!ctSend({ type: 'content-asset-note', project: a.project, assetId: a.id, revision: rev?.revision, text })) return;
    setAdding(a.notes.length);
    setNote('');
  };
  const src = rev?.source;
  // content_import: a file made outside the providers (a render, a slide), with no cost to show.
  const local = src?.provider === 'local';
  const provider = useProviderName(src?.provider ?? '');
  return (
    <div className="ct-detail" id={id}>
      {a.revisions.length > 1 && (
        <div className="ct-revs" role="radiogroup" aria-label={tr('Revisions')}>
          {a.revisions.map((r) => (
            <button key={r.revision} type="button" role="radio" aria-checked={r.revision === rev?.revision} onClick={() => setRevision(r.revision)}>r{r.revision}</button>
          ))}
        </div>
      )}
      {rev && <div className="ct-player"><RevisionMedia key={rev.url} rev={rev} title={a.title} /></div>}
      {rev && (
        <dl className="ct-facts">
          {src && <><dt>{tr('Made with')}</dt><dd>{local ? tr('Local file') : src.model ? `${provider} · ${src.model}` : provider}</dd></>}
          {!local && src?.costMicroUsd !== undefined && <><dt>{tr('Cost')}</dt><dd className="mono">{src.costMicroUsd ? usd(src.costMicroUsd) : tr('Free')}</dd></>}
          <dt>{tr('Size')}</dt><dd className="mono">{bytesText(rev.bytes)}{rev.width && rev.height ? ` · ${rev.width}×${rev.height}` : ''}</dd>
          <dt>{tr('Saved')}</dt><dd>{when(rev.createdAt)}</dd>
        </dl>
      )}
      {a.notes.length > 0 && (
        <ul className="ct-notes" aria-label={tr('Notes')}>
          {a.notes.map((n) => (
            <li key={n.id}>
              <span className="ct-note-h">
                <b>{tr(n.author === 'owner' ? 'You' : 'Agent')}</b>
                {n.revision !== undefined && <span className="mono">r{n.revision}</span>}
                <time dateTime={new Date(n.at).toISOString()}>{when(n.at)}</time>
              </span>
              <p>{n.text}</p>
            </li>
          ))}
        </ul>
      )}
      <form className="ct-noteform" onSubmit={(e) => { e.preventDefault(); add(); }}>
        <input className="set-in" value={note} maxLength={4000} placeholder={tr('Add a note to r{n}', { n: rev?.revision ?? 1 })} aria-label={tr('Note')} onChange={(e) => setNote(e.currentTarget.value)} />
        {adding !== null ? <Pending text={tr('Adding…')} /> : <button type="submit" className="set-btn" disabled={!note.trim()}>{tr('Add note')}</button>}
      </form>
    </div>
  );
}
