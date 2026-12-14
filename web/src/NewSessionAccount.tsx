import { useId, useLayoutEffect, useRef, useState } from 'react';
import { baseName, Seg } from './bits.tsx';
import { tr } from './i18n.ts';
import { useSetup } from './setup.ts';
import { useStore } from './store.ts';

type Ask = NonNullable<ReturnType<typeof useStore.getState>['newIn']>;
const close = () => useStore.setState({ newIn: null });

// A new session in a folder an extra Claude account owns: that account, or the main one.
export default function NewSessionAccount({ ask }: { ask: Ask }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useId();
  const label = useId();
  const [pick, setPick] = useState<'owner' | 'main'>('owner');
  const main = useSetup((s) => s.accounts?.find((a) => a.id === 'main')?.name) ?? 'Personal';
  // A layout effect closes it while it is still in the page, so the focus goes back where it was.
  useLayoutEffect(() => {
    const node = dialog.current!;
    node.showModal();
    node.querySelector<HTMLElement>('[type=submit]')!.focus();
    return () => node.close();
  }, []);
  return <dialog ref={dialog} className="pal quit-dialog" aria-labelledby={title} onCancel={(e) => { e.preventDefault(); close(); }}>
    <form className="qd" onSubmit={(e) => {
      e.preventDefault();
      close();
      ask.open(pick === 'main' ? 'main' : undefined);
    }}>
      <h2 id={title} title={ask.cwd}>{tr('New session in {folder}', { folder: baseName(ask.cwd) })}</h2>
      <div className="set-fl" onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), dialog.current!.querySelector('form')!.requestSubmit())}>
        <span id={label}>{tr('Account')}</span>
        {/* The suffix keeps a name the user chose from being translated; only the stock one is. */}
        <Seg labelledBy={label} value={pick} options={[['owner', `${ask.owner.name}##account`], ['main', main === 'Personal' ? main : `${main}##account`]]} onPick={setPick} />
      </div>
      <div className="qd-acts">
        <button type="button" className="set-clear" onClick={close}>{tr('Cancel')}</button>
        <button type="submit" className="set-btn">{tr('Open')}</button>
      </div>
    </form>
  </dialog>;
}
