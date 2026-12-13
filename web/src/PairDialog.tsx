import { useId, useLayoutEffect, useRef, useState } from 'react';
import type { SessionSummary } from '../../server/protocol.ts';
import { Check, PairIcon, ProviderTag, baseName } from './bits.tsx';
import { FolderIcon } from './DockFolders.tsx';
import { tr } from './i18n.ts';
import { isPills } from './narrow.ts';
import { accountLabel, canControl, controllerOf, controlsOf, savePair, showPair } from './pairing.ts';
import { showTab } from './sideState.ts';
import { folderTabs, useStore } from './store.ts';

const close = () => useStore.setState({ pairing: null });

// Which open sessions this one controls; App mounts it, keyed by session, while the store holds one.
export default function PairDialog({ session }: { session: SessionSummary }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useId();
  const tabs = useStore(folderTabs);
  const past = useStore((s) => s.past);
  // Opened on a session that cannot control, it picks that session's controller instead.
  const [incoming] = useState(() => !canControl(session));
  const by = controllerOf(session);
  const now = !incoming ? controlsOf(session) : by ? [by] : [];
  const [picked, setPicked] = useState(() => {
    const open = tabs.find((r) => r.id === useStore.getState().current);
    return incoming && !by && open && canControl(open) ? [open.id] : now;
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  // A layout effect closes it while it is still in the page, so the focus goes back where it was.
  useLayoutEffect(() => { const node = dialog.current!; node.showModal(); return () => node.close(); }, []);

  const free = tabs.filter((r) => r.id !== session.id && (incoming
    ? (by ? r.id === by : canControl(r))
    : !controlsOf(r).length && (controllerOf(r) ?? session.id) === session.id));
  // A closed session stays in its pair, so it stays in the list.
  const closed = incoming ? [] : past.filter((p) => now.includes(p.id) && !tabs.some((r) => r.id === p.id));
  const rows = [...free, ...closed];
  const folders = [...new Set([session.cwd, ...rows.map((r) => r.cwd)])].flatMap((cwd) => {
    const list = rows.filter((r) => r.cwd === cwd);
    return list.length ? [{ cwd, list }] : [];
  });
  const targets = [...now, ...rows.map((r) => r.id).filter((id) => !now.includes(id))].filter((id) => picked.includes(id));
  const changed = targets.length !== now.length || targets.some((id) => !now.includes(id));
  const toggle = (id: string) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : incoming ? [id] : [...p, id]));

  const save = async () => {
    if (!changed || busy) return;
    setError('');
    setBusy(true);
    const owner = incoming ? by ?? targets[0] : session.id;
    const others = controlsOf(tabs.find((r) => r.id === owner)).filter((id) => id !== session.id);
    const controls = !incoming ? targets : by ? others : [...others, session.id];
    const failed = await savePair(owner, controls);
    setBusy(false);
    if (failed) return setError(failed);
    showPair(owner, controls);
    const { current } = useStore.getState();
    if (targets.length && (current === session.id || current === owner) && !isPills()) showTab('pair');
    if (useStore.getState().pairing === session.id) close();
  };

  const own = (
    <div className="set-fl">
      <span>{tr(incoming ? 'Controls' : 'Controller')}</span>
      <div className="pair-own">
        <PairIcon /><b dir="auto" title={session.name}>{session.name}</b><small>{accountLabel(session)}</small>
      </div>
    </div>
  );

  return <dialog ref={dialog} className="pal sub-session-dialog pair-dlg" aria-labelledby={title} onCancel={(e) => { e.preventDefault(); close(); }}>
    <form className="ssd" onSubmit={(e) => { e.preventDefault(); void save(); }}>
      <h2 id={title}>{tr('Pair sessions')}</h2>
      {!incoming && own}
      <fieldset className="set-fl pair-fs">
        <legend>{tr(incoming ? 'Controller' : 'Controls')}</legend>
        {folders.length ? (
          <div className="pair-list">
            {folders.map(({ cwd, list }, i) => (
              <div key={cwd} role="group" aria-label={baseName(cwd)}>
                <div className="pair-dir" title={cwd}><FolderIcon size={12} /><span>{baseName(cwd)}</span></div>
                {list.map((r, k) => (
                  <label key={r.id} className="pair-pick">
                    <input type="checkbox" className="sr" autoFocus={!i && !k} checked={picked.includes(r.id)} onChange={() => toggle(r.id)} />
                    <i className="pair-ck" aria-hidden="true"><Check /></i>
                    <span className="pair-nm" dir="auto" title={r.name}>{r.name}</span>
                    <ProviderTag p={r.provider} />
                    <small>{accountLabel(r)}</small>
                  </label>
                ))}
              </div>
            ))}
          </div>
        ) : <p className="pair-none">{tr('No sessions to pair')}</p>}
      </fieldset>
      {incoming && own}
      {error && <p className="set-err" role="alert">{error}</p>}
      <div className="ssd-acts">
        <button type="button" className="set-clear" onClick={close}>{tr('Cancel')}</button>
        <button type="submit" className="set-btn" disabled={!changed || busy} aria-busy={busy || undefined}>{tr(now.length && !targets.length ? 'Unpair' : 'Pair')}</button>
      </div>
    </form>
  </dialog>;
}
