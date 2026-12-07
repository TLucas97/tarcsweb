import { tr } from '../i18n.ts';
import { Suspense, lazy, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useLayoutVars } from '../layoutVars.ts';
import { anchorOf } from '../Menus.tsx';
import { useStore } from '../store.ts';
import { SkillIcon, type SkillRef } from './ref.tsx';

// The library and its tree load on the first open.
const Library = lazy(() => import('./Library.tsx'));

type Props = { sessionId: string | null; chips: SkillRef[]; onToggle: (r: SkillRef) => void; draft: () => string; slashOn: boolean };

// The + menu's Skills row and its card; the card sits over the composer and follows its height through --ch.
export function SkillsButton(props: Props) {
  const btnRef = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  const bindVars = useLayoutVars(popRef);
  const [open, setOpen] = useState(false);
  // Stays mounted after the first open, so a reopen keeps the folder and search.
  const [ever, setEver] = useState(false);
  // Skills in effect in this chat, as the footer's badges show them; dropped ones do not count.
  const inEffect = useStore((s) => (props.sessionId ? s.maps[props.sessionId]?.skills : undefined));
  const active = inEffect?.filter((s) => !s.lost).length ?? 0;
  useEffect(() => {
    const pop = popRef.current!;
    const onToggle = (e: Event) => {
      const next = (e as ToggleEvent).newState === 'open';
      setOpen(next);
      if (!next) return;
      setEver(true);
      // As wide as the composer allows, its left edge on the + button's, clamped to the window.
      const form = (btnRef.current!.closest('form') ?? btnRef.current!).getBoundingClientRect();
      const r = anchorOf(btnRef.current!).getBoundingClientRect();
      const w = Math.min(620, form.width, innerWidth - 24);
      pop.style.width = `${w}px`;
      pop.style.left = `${Math.max(12, Math.min(r.left, innerWidth - w - 12))}px`;
    };
    pop.addEventListener('beforetoggle', onToggle);
    return () => pop.removeEventListener('beforetoggle', onToggle);
  }, []);
  return (
    <>
      <button
        type="button" ref={btnRef} className="mi" role="menuitem" popoverTarget="skillsPop" aria-haspopup="dialog" aria-expanded={open}
        title={active ? tr(active === 1 ? "Skills library · {n} active in this chat##singular" : "Skills library · {n} active in this chat", { n: active }) : tr("Skills library")}
      >
        <span className="nm2"><SkillIcon size={14} />{tr("Skills")}</span>
        {(props.chips.length > 0 || active > 0) && (
          <span className="side">
            {props.chips.length > 0 && `${props.chips.length} attached`}
            {active > 0 && <span className="mi-n" aria-label={`${active} active`}>{active}</span>}
          </span>
        )}
      </button>
      {createPortal(
        <div className="sk-pop" id="skillsPop" popover="auto" ref={bindVars} role="dialog" aria-label={tr("Skills library")}>
          {ever && (
            <Suspense fallback={<div className="sk-wait" role="status">{tr("Loading skills…")}</div>}>
              <Library {...props} open={open} />
            </Suspense>
          )}
        </div>,
        document.body,
      )}
    </>
  );
}
