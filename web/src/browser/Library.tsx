import { tr, locale } from '../i18n.ts';
import { useState } from 'react';
import type { BrowserRecording } from '../../../server/protocol.ts';
import { ChevLeft, TrashIcon, useEscape } from '../bits.tsx';
import { clock } from './Video.tsx';

const when = new Intl.DateTimeFormat(locale, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });

type Props = {
  list: BrowserRecording[] | null;
  // Paths sent for deletion whose removal the server has not confirmed yet.
  deleting: ReadonlySet<string>;
  clearing: boolean;
  onPlay: (r: BrowserRecording) => void;
  onDelete: (r: BrowserRecording) => void;
  onClear: () => void;
  onClose: () => void;
};

// The panel's saved recordings over the stage, newest first. Deletes wait for the server's new list instead of
// vanishing at once, since they cannot be undone.
export function Library({ list, deleting, clearing, onPlay, onDelete, onClear, onClose }: Props) {
  const [confirm, setConfirm] = useState(false);
  const n = list?.length ?? 0;
  const asking = confirm && n > 0 && !clearing;
  useEscape(asking, () => setConfirm(false));

  return (
    <div className="brw-lib" role="dialog" aria-label={tr("Recordings")}>
      <div className="brw-play-bar">
        <button type="button" className="brw-lib-back" title={tr("Back (esc)")} onClick={onClose}><ChevLeft />{tr("Back")}</button>
        <b>{tr("Recordings")}</b>
        {asking ? (
          <span className="brw-lib-ask" role="group" aria-label={tr("Confirm delete all")}>
            <span>{tr(n === 1 ? "Delete {n} recording?" : "Delete {n} recordings?", { n })}</span>
            <button
              type="button" className="brw-lib-btn danger"
              onClick={() => {
                setConfirm(false);
                onClear();
              }}
            >{tr("Delete")}</button>
            {/* Focus lands on the safe choice, so a stray Enter cancels. */}
            <button type="button" className="brw-lib-btn" autoFocus onClick={() => setConfirm(false)}>{tr("Cancel")}</button>
          </span>
        ) : n > 0 && (
          <button type="button" className="brw-lib-btn" disabled={clearing} onClick={() => setConfirm(true)}>{tr(clearing ? "Deleting…" : "Delete all")}</button>
        )}
      </div>
      {!list ? (
        <p className="brw-lib-empty">{tr("Loading…")}</p>
      ) : !n ? (
        <p className="brw-lib-empty">{tr("No recordings yet")}</p>
      ) : (
        <ul className="brw-lib-list">
          {list.map((r) => {
            const title = r.title || tr("Recording");
            const gone = clearing || deleting.has(r.path);
            return (
              <li key={r.path} className={gone ? 'gone' : undefined} aria-busy={gone}>
                <button type="button" className="brw-lib-row" disabled={gone} onClick={() => onPlay(r)}>
                  <span className="brw-lib-thumb">
                    {r.poster && <img src={r.poster} alt="" loading="lazy" decoding="async" />}
                  </span>
                  <span className="brw-lib-text">
                    <b>{title}</b>
                    <small>{[when.format(r.at), r.ms > 0 ? clock(r.ms) : ''].filter(Boolean).join(' · ')}</small>
                  </span>
                </button>
                <button type="button" className="brw-x" aria-label={tr("Delete {name}", { name: title })} title={tr("Delete from disk")} disabled={gone} onClick={() => onDelete(r)}><TrashIcon /></button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
