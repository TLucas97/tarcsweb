import { useEffect, useId, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import type { Settings } from '../../server/protocol.ts';
import { ownerOf } from './actions.ts';
import { PairIcon, Seg } from './bits.tsx';
import { loadAccounts, useSetup } from './setup.ts';
import { tr } from './i18n.ts';
import { ModelMenu } from './Menus.tsx';
import { requestOpen, type OpenValues } from './pairing.ts';
import { currentSummary, useStore } from './store.ts';
import { FolderPick } from './SubsessionDialog.tsx';

// "New linked session": folder, model, own worktree. From the composer and the Linked tab it asks the agent for a draft;
// from an open draft's chip (initial + onSave) it changes that draft instead.
export function NewLinkedPop({ anchor, sessionId, initial, onSave, onClose }: {
  anchor: RefObject<HTMLElement | null>; sessionId: string; initial?: OpenValues; onSave?: (v: OpenValues) => void; onClose: () => void;
}) {
  const pop = useRef<HTMLFormElement>(null);
  const title = useId();
  const folderLabel = useId();
  const modelPop = useId();
  const sw = useId();
  const session = useStore((s) => s.roster.find((r) => r.id === sessionId));
  const [folder, setFolder] = useState(initial?.folder ?? session?.cwd ?? '');
  const [settings, setSettings] = useState<Settings>({ mode: session?.mode ?? 'default', model: initial?.model ?? session?.model ?? '', effort: (initial?.effort ?? session?.effort ?? 'high') as Settings['effort'] });
  const [worktree, setWorktree] = useState(initial?.worktree ?? false);
  const accounts = useSetup((s) => s.accounts);
  const accountLabel = useId();
  // Follows the folder's owner until the user picks one.
  const [picked, setPicked] = useState<string | null>(initial?.account ?? null);
  const account = picked ?? (accounts ? ownerOf(folder, accounts)?.id ?? 'main' : undefined);
  // Only a server with extra accounts names them on the roster; loading checks each sign-in.
  const extra = useStore((s) => !!s.roster.find((r) => r.id === sessionId)?.accountName);
  useEffect(() => { if (extra && !accounts) loadAccounts(); }, [extra, accounts]);

  // Opens over its trigger: above it in the lower half of the window, below it otherwise.
  useLayoutEffect(() => {
    const p = pop.current!;
    const r = anchor.current!.getBoundingClientRect();
    const up = r.top > innerHeight / 2;
    p.style.left = `${Math.max(12, Math.min(r.left, innerWidth - 352))}px`;
    p.style.top = up ? '' : `${r.bottom + 8}px`;
    p.style.bottom = up ? `${innerHeight - r.top + 8}px` : '';
    p.style.transformOrigin = up ? 'bottom left' : 'top left';
    p.showPopover();
    const shut = (e: Event) => (e as ToggleEvent).newState === 'closed' && onClose();
    p.addEventListener('toggle', shut);
    return () => p.removeEventListener('toggle', shut);
  }, []);

  const submit = () => {
    const v = { folder, model: settings.model, effort: settings.effort, worktree, ...(account && account !== 'main' ? { account } : {}) };
    if (onSave) onSave(v);
    else {
      const box = document.querySelector<HTMLTextAreaElement>('form.input > textarea');
      if (!requestOpen(sessionId, v, box?.value.trim() ?? '')) return;
      // The composer's text went out as the request.
      if (box) {
        box.value = '';
        box.dispatchEvent(new Event('input', { bubbles: true }));
      }
    }
    pop.current!.hidePopover();
  };

  // In the body: a draft card is a form, and forms cannot nest.
  return createPortal(
    <form ref={pop} className="pop pl-pop" popover="auto" aria-labelledby={title} onSubmit={(e) => { e.preventDefault(); submit(); }}>
      <b id={title} className="pl-pop-t">{tr('New linked session')}</b>
      <div className="pl-pop-r"><span id={folderLabel}>{tr('Folder')}</span><FolderPick labelledBy={folderLabel} value={folder} source={session?.cwd} onPick={setFolder} /></div>
      <div className="pl-pop-r"><span>{tr('Model')}</span><ModelMenu own={{ id: modelPop, value: settings, set: (patch) => setSettings((s) => ({ ...s, ...patch })) }} /></div>
      {accounts && accounts.length > 1 && account && (
        <div className="pl-pop-r">
          <span id={accountLabel}>{tr('Account')}</span>
          {/* The suffix keeps a name the user chose from being translated; only the stock one is. */}
          <Seg small labelledBy={accountLabel} value={account} options={accounts.map((a): [string, string] => [a.id, a.id === 'main' && a.name === 'Personal' ? a.name : `${a.name}##account`])} onPick={setPicked} />
        </div>
      )}
      <div className="pl-pop-r">
        <label htmlFor={sw}>{tr('Own worktree')}</label>
        <button id={sw} type="button" role="switch" className="set-sw" aria-checked={worktree} onClick={() => setWorktree(!worktree)}><i></i></button>
      </div>
      <div className="pl-pop-acts">
        <button type="submit" className="go2" disabled={!folder || !settings.model}>{tr(onSave ? 'Save' : 'Open with the draft')}</button>
      </div>
    </form>,
    document.body,
  );
}

// The composer's chain button, shown in a session that can control others.
export function PairOpenButton() {
  const sessionId = useStore((s) => currentSummary(s)?.id);
  const btn = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  if (!sessionId) return null;
  return (
    <>
      <button type="button" ref={btn} className="cmp-pair" aria-label={tr('New linked session')} title={tr('New linked session')} aria-expanded={open} onClick={() => setOpen(!open)}><PairIcon /></button>
      {open && <NewLinkedPop anchor={btn} sessionId={sessionId} onClose={() => setOpen(false)} />}
    </>
  );
}
