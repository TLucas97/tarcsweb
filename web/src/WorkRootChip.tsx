import { tr } from './i18n.ts';
import { useEffect, useId, useRef, useState } from 'react';
import type { SessionSummary, WorkRoot } from '../../server/protocol.ts';
import { baseName, BranchIcon, Check, Chev } from './bits.tsx';
import { roveMenu } from './Menus.tsx';
import { send } from './socket.ts';
import { selectViewRoot, useStore } from './store.ts';

function label(root: WorkRoot) {
  return `${baseName(root.path)} · ${root.branch ?? tr('Detached HEAD')}`;
}

export function WorkRootChip({ session, roots, selected }: {
  session: SessionSummary; roots: WorkRoot[]; selected?: WorkRoot;
}) {
  const root = selected ?? roots[0];
  const canContinue = useStore((s) => s.connected && s.status === 'idle') && !!root.canContinue;
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const pop = menu.current;
    if (!pop) return;
    const place = (event: Event) => {
      const shown = (event as ToggleEvent).newState === 'open';
      setOpen(shown);
      if (!shown || !trigger.current) return;
      const bounds = trigger.current.getBoundingClientRect();
      const width = Math.min(360, innerWidth - 24);
      pop.style.left = `${Math.max(12, Math.min(bounds.left, innerWidth - width - 12))}px`;
      pop.style.top = `${bounds.bottom + 8}px`;
    };
    pop.addEventListener('beforetoggle', place);
    return () => pop.removeEventListener('beforetoggle', place);
  }, []);

  const pick = (path?: string) => {
    menu.current?.hidePopover();
    selectViewRoot(session.id, path);
  };
  const original = [baseName(session.cwd), session.branch].filter(Boolean).join(' · ');
  const row = (path: string | undefined, text: string, checked: boolean, fullPath: string) => (
    <button key={fullPath} type="button" className="mi" role="menuitemradio" aria-checked={checked} title={fullPath} onClick={() => pick(path)}>
      <span className="nm2 mono">{text}</span>{checked && <Check />}
    </button>
  );
  return (
    <>
      <button ref={trigger} type="button" className="br mono ttl-repo ttl-root" title={tr("Choose panel folder")} aria-label={tr("Choose panel folder")}
        aria-haspopup="menu" aria-expanded={open} data-selected={!!selected} popoverTarget={id}>
        <span aria-hidden="true">↳</span><span className="bt">{selected ? baseName(session.cwd) : label(root)}</span>
        <Chev />
      </button>
      <div id={id} ref={menu} className="pop ctx ttl-root-menu" popover="auto" role="menu" aria-label={tr("Panel folder")} onKeyDown={roveMenu}>
        {row(undefined, original, !selected, session.cwd)}
        {roots.map((r) => row(r.path, label(r), r.path === selected?.path, r.path))}
        <div className="sep" role="separator" />
        <button className="mi" type="button" role="menuitem" disabled={!canContinue} onClick={() => {
          menu.current?.hidePopover();
          send({ type: 'continue-in-worktree', sessionId: session.id, viewRoot: root.path });
        }}>
          <span className="nm2"><BranchIcon />{tr("Continue in worktree")}</span>
        </button>
      </div>
    </>
  );
}
