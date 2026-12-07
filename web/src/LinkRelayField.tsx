import { tr } from './i18n.ts';
import { useId, useState } from 'react';
import { saveSettings, useSetup } from './setup.ts';

export function LinkRelayField({ onSaved }: { onSaved?: () => void }) {
  const id = useId();
  const settings = useSetup((s) => s.settings);
  const relay = settings?.linkRelay ?? '';
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const value = (draft ?? relay).trim();
  const disabled = !settings || settings.linkRelayForced || saving;
  return (
    <form className="set-f" onSubmit={async (e) => {
      e.preventDefault();
      if (disabled || value === relay) return;
      setSaving(true);
      setError(null);
      const error = await saveSettings({ linkRelay: value });
      setSaving(false);
      setError(error);
      if (!error) {
        setDraft(null);
        onSaved?.();
      }
    }}>
      <div className="set-l"><label htmlFor={id}>{tr("Link relay")}</label></div>
      <div className="set-row">
        <input
          id={id} data-first="" className="set-in mono" inputMode="url" value={draft ?? relay}
          autoComplete="off" spellCheck={false} disabled={disabled} aria-invalid={!!error}
          onChange={(e) => { setDraft(e.target.value); setError(null); }}
        />
        <button type="submit" className="set-btn" disabled={disabled || value === relay}>
          {tr(saving ? 'Saving…' : 'Save')}
        </button>
      </div>
      {error && <p className="set-err" role="alert">{error}</p>}
    </form>
  );
}
