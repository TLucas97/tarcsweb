import { useState } from 'react';
import { dur } from './Working.tsx';
import { tr } from './i18n.ts';
import { useStore } from './store.ts';

function Counts({ add, rm }: { add: number; rm: number }) {
  return <span className="rc-counts"><span>+{add}</span> <span>−{rm}</span></span>;
}

export function Receipt({ id }: { id: string }) {
  const receipt = useStore(s => {
    const item = s.items[id];
    return item?.kind === 'agent' ? item.receipt : undefined;
  });
  const [open, setOpen] = useState(false);
  if (!receipt) return null;
  const { ms, files, add, rm, plan, checks } = receipt;
  const statuses = { ran: tr('Ran'), passed: tr('Passed'), failed: tr('Failed') };
  const failed = checks.filter(c => c.status === 'failed').length;
  return (
    <div className="rc-receipt">
      <button type="button" className="rc-summary" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span aria-hidden="true">{open ? '▾' : '▸'}</span>
        <span>{dur(ms)}</span>
        <span>{files.length === 1 ? tr('1 file') : tr('{n} files', { n: files.length })}</span>
        <Counts add={add} rm={rm} />
        {plan && <span>{tr('Plan {done}/{total}', plan)}</span>}
        {!!checks.length && <span className={failed ? 'rc-failed' : ''}>
          {tr('Checks {n}', { n: checks.length })}{failed > 0 && ' · ' + tr('{n} failed', { n: failed })}
        </span>}
      </button>
      {open && <div className="rc-details">
        {files.map(f => <div key={f.path}><span>{f.path}</span><Counts {...f} /></div>)}
        {checks.map((c, i) => <div key={i}><span>{c.command}</span><span className={'rc-' + c.status}>{statuses[c.status]}</span></div>)}
      </div>}
    </div>
  );
}
