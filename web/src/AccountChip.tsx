import { useEffect } from 'react';
import { tr } from './i18n.ts';
import { openSettings } from './SettingsEntry.tsx';
import { loadAccounts, useSetup, wantAccount } from './setup.ts';
import { useStore } from './store.ts';

// Which Claude account this session runs on; hidden while there is only one.
export function AccountChip() {
  const id = useStore((s) => s.roster.find((r) => r.id === s.current)?.accountId);
  const stored = useStore((s) => s.roster.find((r) => r.id === s.current)?.accountName);
  const connected = useStore((s) => s.connected);
  const known = useSetup((s) => !!s.accounts);
  const account = useSetup((s) => s.accounts?.find((a) => a.id === id));
  useEffect(() => {
    if (stored && connected && !known) loadAccounts();
  }, [stored, connected, known]);
  const raw = account?.name ?? stored;
  if (!id || !raw) return null;
  const name = id === 'main' && raw === 'Personal' ? tr('Personal') : raw;
  const out = account?.loggedIn === false;
  const label = out ? tr('Sign in to {name}', { name }) : tr('Account: {name}', { name });
  return (
    <button type="button" className={`seg acc-seg${out ? ' out' : ''}`} aria-label={label} title={label} onClick={() => { wantAccount(id); openSettings(); }}>
      <svg width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M7 6.6a2.4 2.4 0 1 0 0-4.8 2.4 2.4 0 0 0 0 4.8zM2.6 12.2c.5-2.4 2.2-3.8 4.4-3.8s3.9 1.4 4.4 3.8" /></svg>
      <span className="md">{out ? label : name}</span>
    </button>
  );
}
