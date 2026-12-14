import { useState, type ReactNode } from 'react';
import { tr } from './i18n.ts';

// Tools.tsx's chevron, drawn here so the two files do not import each other.
const ChevSmall = () => (
  <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M3.5 2 6.5 5l-3 3" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
);

const Picture = () => (
  <svg width="13" height="13" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round">
    <rect x="2" y="3" width="12" height="10" rx="2" /><path d="m2.5 11.5 3.5-3.5 3 3 1.5-1.5 3 3" /><circle cx="10.5" cy="6.5" r="1" />
  </svg>
);

// An earlier render of a file its turn shows again further down: one muted line that mounts the card only when opened.
export function ShownBelow({ name, children }: { name: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="shown-dup">
      <button type="button" className="shown-dup-row" aria-expanded={open} onClick={() => setOpen(!open)}>
        <ChevSmall />
        <Picture />
        <span>{tr('Shown below')}</span>
        {name && <span className="n mono" title={name}>{name}</span>}
      </button>
      {open && <div className="shown-dup-body">{children}</div>}
    </div>
  );
}
