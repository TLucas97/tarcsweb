import { useEffect, useId, useRef, useState, type CSSProperties } from 'react';
import type { ContentKind, ContentProviderView } from '../../../server/protocol.ts';
import { locale, tr } from '../i18n.ts';
import { useStore } from '../store.ts';
import { useContent, usd } from './state.ts';
import { ctSend } from './send.ts';

const KIND: Record<ContentKind, string> = { video: 'Video', image: 'Image', voice: 'Voice', sfx: 'Sound effects', music: 'Music', transcript: 'Transcripts' };
const KEY_STATE = { keyring: 'Key in keyring', file: 'Key in file', missing: 'No key' } as const;
// The meter turns amber from this share of the cap.
const NEAR = 0.8;
// A remove waits for a second click this long.
const ARM_MS = 3000;

const monthName = (m: string) => {
  const [y, mo] = m.split('-').map(Number);
  return y && mo ? new Date(y, mo - 1, 1).toLocaleDateString(locale, { month: 'long', year: 'numeric' }) : m;
};

// Settings → Integrations: one card per content provider, with its key, monthly cap and this month's spend.
export function ContentProviders() {
  const providers = useContent((s) => s.providers);
  const connected = useStore((s) => s.connected);
  useEffect(() => {
    if (connected) ctSend({ type: 'content-providers-load' });
  }, [connected]);
  if (!providers) {
    return (
      <div className="set-card ct-prov" aria-busy="true">
        <div className="set-skrow tall"><span className="set-sk" style={{ width: '40%', height: 14 }} /><span className="set-sk" style={{ width: 90, height: 14 }} /></div>
        <span className="set-sk" style={{ width: '100%', height: 34 }} />
        <span className="set-sk" style={{ width: '100%', height: 8 }} />
      </div>
    );
  }
  if (!providers.length) return <div className="set-card"><span className="set-state">{tr('No content providers')}</span></div>;
  return <>{providers.map((p) => <ProviderCard key={p.id} p={p} />)}</>;
}

function ProviderCard({ p }: { p: ContentProviderView }) {
  const uid = useId();
  const [key, setKey] = useState('');
  const [req, setReq] = useState<{ id: string; what: 'key' | 'remove' | 'cap' } | null>(null);
  const [armed, setArmed] = useState(false);
  const [cap, setCap] = useState(() => (p.capMicroUsd / 1e6).toString());
  const capFocus = useRef(false);
  const reply = useContent((s) => (req ? s.replies[req.id] : undefined));
  const done = req && reply !== undefined;
  const busy = req !== null && !done;

  // The saved cap shows again whenever the field is not being edited.
  useEffect(() => {
    if (!capFocus.current) setCap((p.capMicroUsd / 1e6).toString());
  }, [p.capMicroUsd]);
  useEffect(() => {
    if (!armed) return;
    const t = setTimeout(() => setArmed(false), ARM_MS);
    return () => clearTimeout(t);
  }, [armed]);

  const set = (what: 'key' | 'remove' | 'cap', patch: { key?: string | null; capMicroUsd?: number }) => {
    const id = crypto.randomUUID();
    if (!ctSend({ type: 'content-provider-set', id, provider: p.id, ...patch })) return;
    setReq({ id, what });
  };
  const saveKey = () => {
    const v = key.trim();
    if (!v || busy) return;
    set('key', { key: v });
    // The value leaves the page once; the field never shows it again.
    setKey('');
  };
  const remove = () => {
    if (busy) return;
    if (!armed) return setArmed(true);
    setArmed(false);
    set('remove', { key: null });
  };
  const capValue = Number(cap.replace(',', '.'));
  const capMicro = Math.round(capValue * 1e6);
  // A tiny positive cap must not round down to 0, which means "no cap" here.
  const capOk = cap.trim() !== '' && Number.isFinite(capValue) && capValue >= 0 && Number.isSafeInteger(capMicro) && !(capValue > 0 && capMicro === 0);
  const commitCap = () => {
    if (!capOk) return setCap((p.capMicroUsd / 1e6).toString());
    if (capMicro !== p.capMicroUsd && !busy) set('cap', { capMicroUsd: capMicro });
  };

  const used = p.spentMicroUsd + p.reservedMicroUsd;
  // Cap 0 has no ceiling to fill: Pika then asks before every paid job, ElevenLabs spends the plan's credits.
  const noCap = p.capMicroUsd === 0;
  const share = noCap ? 0 : used / p.capMicroUsd;
  const level = share >= 1 ? 'over' : share >= NEAR ? 'near' : 'ok';
  const spentF = p.capMicroUsd > 0 ? Math.min(1, p.spentMicroUsd / p.capMicroUsd) : 0;
  const usedF = Math.min(1, share);
  const has = p.key !== 'missing';
  const status = !req ? null
    : !done ? tr('Saving…')
    : reply ? null
    : tr(req.what === 'remove' ? 'Key removed' : req.what === 'key' ? 'Key saved' : 'Cap saved');

  return (
    <section className="set-card ct-prov" aria-labelledby={`${uid}-n`}>
      <header className="ct-prov-h">
        <b id={`${uid}-n`}>{p.label}</b>
        <span className="ct-kinds">{p.kinds.map((k) => tr(KIND[k])).join(' · ')}</span>
        <span className={`ct-key ${p.key}`}>{tr(KEY_STATE[p.key])}</span>
        {p.balance && <span className="ct-bal" title={tr('Balance')}>{p.balance}</span>}
      </header>
      <div className="ct-prov-row">
        <label htmlFor={`${uid}-k`} className="ct-lab">{tr('API key')}</label>
        <form className="ct-keyf" onSubmit={(e) => { e.preventDefault(); saveKey(); }}>
          <input
            id={`${uid}-k`} className="set-in mono" type="password" autoComplete="off" spellCheck={false} value={key}
            placeholder={has ? '••••••••••••' : tr('Paste the key')} onChange={(e) => setKey(e.currentTarget.value)}
          />
          <button type="submit" className="set-btn" disabled={!key.trim() || busy}>{tr(has ? 'Replace key' : 'Save key')}</button>
        </form>
        {has && (
          <button type="button" className={`set-clear ct-rm${armed ? ' armed' : ''}`} disabled={busy} onClick={remove}>
            {/* Both labels share one cell, so arming never changes the button's width. */}
            <span className="ct-swap"><span aria-hidden={armed}>{tr('Remove key')}</span><span aria-hidden={!armed}>{tr('Confirm removal')}</span></span>
          </button>
        )}
      </div>
      <div className="ct-prov-row">
        <label htmlFor={`${uid}-c`} className="ct-lab">{tr('Monthly cap')}</label>
        <span className="ct-capf">
          <span aria-hidden="true">US$</span>
          <input
            id={`${uid}-c`} className="set-in mono" inputMode="decimal" value={cap} aria-invalid={!capOk || undefined}
            onFocus={() => (capFocus.current = true)}
            onBlur={() => { capFocus.current = false; commitCap(); }}
            onChange={(e) => setCap(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') e.currentTarget.blur();
              if (e.key === 'Escape') { setCap((p.capMicroUsd / 1e6).toString()); e.stopPropagation(); }
            }}
          />
        </span>
        <span className="ct-status" role="status">{status}</span>
      </div>
      <div className="ct-meter" data-level={level}>
        <div className="ct-meter-h">
          <span>{monthName(p.month)}</span>
          {noCap ? <span>{tr(p.zeroMeansPlan ? 'Use plan credits' : 'Ask before any spend')}</span> : <span className="mono">{tr('{used} of {cap}', { used: usd(used), cap: usd(p.capMicroUsd) })}</span>}
        </div>
        {!noCap && <div
          className="ct-bar" role="meter" aria-label={tr('Spent and reserved this month')} aria-valuemin={0} aria-valuemax={p.capMicroUsd / 1e6} aria-valuenow={used / 1e6}
          aria-valuetext={tr('{spent} spent, {reserved} reserved, cap {cap}', { spent: usd(p.spentMicroUsd), reserved: usd(p.reservedMicroUsd), cap: usd(p.capMicroUsd) })}
          style={{ '--u': usedF, '--s': spentF } as CSSProperties}
        >
          <i className="ct-res" /><i className="ct-spent" />
        </div>}
        <div className="ct-legend mono">
          <span><i className="dot spent" />{p.zeroMeansPlan && p.spentCredits !== undefined
            ? tr('{n} credits used', { n: p.spentCredits.toLocaleString(locale) })
            : tr('{amount} spent', { amount: usd(p.spentMicroUsd) })}</span>
          {p.reservedMicroUsd > 0 && <span><i className="dot res" />{tr('{amount} reserved', { amount: usd(p.reservedMicroUsd) })}</span>}
        </div>
      </div>
      {p.error && <p className="set-err" role="alert">{p.error}</p>}
      {done && reply && <p className="set-err" role="alert">{reply}</p>}
    </section>
  );
}
