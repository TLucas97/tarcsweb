import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { sharingKeys, type ClaudeAccountView } from '../../server/protocol.ts';
import { ExternalIcon } from './Account.tsx';
import { Check, Chev, tilde } from './bits.tsx';
import { FolderIcon } from './DockFolders.tsx';
import { tr } from './i18n.ts';
import { accountLogin, accountLoginCode, accountLoginCancel, accountLogout, createAccount, editAccount, removeAccount, takeAccount, useSetup } from './setup.ts';
import { useStore } from './store.ts';
import { FolderPick } from './SubsessionDialog.tsx';

const SHARED = { instructions: 'Instructions', skills: 'Skills', agentsCommands: 'Agents', hooks: 'Hooks', mcp: 'Tools' } as const;
// Main keeps its stock name until the user changes it, so that one follows the language.
export const accountName = (a: { id?: string; name: string }) => (a.id === 'main' && a.name === 'Personal' ? tr('Personal') : a.name);

const Plus = () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" aria-hidden="true"><path d="M7 2.5v9M2.5 7h9" /></svg>
);
const Cross = () => (
  <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" aria-hidden="true"><path d="M3 3l8 8M11 3l-8 8" /></svg>
);

function Folders({ folders, onChange }: { folders: string[]; onChange: (folders: string[]) => void }) {
  const id = useId();
  const home = useStore((s) => s.home);
  return (
    <div className="ac-f">
      <span id={id} className="ac-lab">{tr('Folders')}</span>
      <div className="ac-folders">
        {folders.map((f) => (
          <div key={f} className="ac-folder">
            <FolderIcon /><span title={f}>{tilde(f, home)}</span>
            <button type="button" className="ac-x" aria-label={tr('Remove {name}', { name: tilde(f, home) })} title={tr('Remove')} onClick={() => onChange(folders.filter((x) => x !== f))}><Cross /></button>
          </div>
        ))}
        <FolderPick
          labelledBy={id} value="" onPick={(p) => {
            const path = p.replace(/^~(?=\/|$)/, home).replace(/(.)\/+$/, '$1');
            if (!folders.includes(path)) onChange([...folders, path]);
          }}
          add={<><Plus />{tr('Add folder')}</>}
        />
      </div>
    </div>
  );
}

// The browser half of signing in to one account: open the page, paste back the code it shows.
function LoginForm({ account }: { account: ClaudeAccountView }) {
  const id = useId();
  const login = useSetup((s) => s.accountLogins[account.id]);
  const [code, setCode] = useState('');
  const [empty, setEmpty] = useState(false);
  if (!login) return null;
  const verifying = login.state === 'verifying';
  const starting = login.state === 'starting';
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (verifying) return;
    if (!code.trim()) return setEmpty(true);
    accountLoginCode(account.id, code.trim());
  };
  const msg = empty ? tr('Paste the code first') : login.error;
  return (
    <div className="si">
      <div className="si-head">
        <b>{tr(starting ? 'Opening sign-in…' : 'Sign in to {name}', { name: accountName(account) })}</b>
        <button type="button" className="set-clear" onClick={() => accountLoginCancel(account.id)}>{tr('Cancel')}</button>
      </div>
      {!starting && (
        <>
          {login.url && <a className="si-link ac-link" href={login.url} target="_blank" rel="noreferrer">{tr('Open sign-in page')}<ExternalIcon /></a>}
          <form className="si-form" onSubmit={submit} noValidate>
            <label htmlFor={id}>{tr('Code from the sign-in page')}</label>
            <div className="set-row">
              <input
                id={id} className="set-in mono" autoComplete="off" autoCapitalize="off" spellCheck={false} autoFocus value={code} readOnly={verifying}
                aria-invalid={!!msg} aria-describedby={msg ? `${id}-msg` : undefined} onChange={(e) => { setCode(e.target.value); setEmpty(false); }}
              />
              <button type="submit" className="set-btn ac-continue" disabled={verifying} aria-busy={verifying}>
                {verifying && <span className="g spin"></span>}{tr(verifying ? 'Checking…' : 'Continue')}
              </button>
            </div>
            {msg && <p id={`${id}-msg`} className="set-err" role="alert">{msg}</p>}
          </form>
        </>
      )}
    </div>
  );
}

function Body({ account, main }: { account: ClaudeAccountView; main: ClaudeAccountView }) {
  const id = useId();
  const [ask, setAsk] = useState<'out' | 'remove' | null>(null);
  const [error, setError] = useState('');
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (ask) cancel.current?.focus();
  }, [ask]);
  const name = accountName(account);
  const extra = account.id !== 'main';
  const rename = (el: HTMLInputElement) => {
    const next = el.value.trim();
    if (!next) el.value = name;
    else if (next !== name) editAccount(account.id, { name: next });
  };
  const confirm = () => {
    setAsk(null);
    if (ask === 'out') return accountLogout(account.id);
    if (useStore.getState().roster.some((r) => r.accountId === account.id)) return setError(tr('Close this account’s sessions before removing it.'));
    removeAccount(account.id);
  };
  return (
    <div className="ac-body">
      <div className="ac-f">
        <label className="ac-lab" htmlFor={`${id}-n`}>{tr('Name')}</label>
        <input
          id={`${id}-n`} className="set-in" defaultValue={name} maxLength={100} spellCheck={false} autoComplete="off"
          onBlur={(e) => rename(e.target)} onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
        />
      </div>
      {extra && (
        <>
          <Folders folders={account.folders} onChange={(folders) => editAccount(account.id, { folders })} />
          <div className="set-swrow">
            <div className="set-l"><label htmlFor={`${id}-s`}>{tr('Ask before leaving these folders')}</label></div>
            <button id={`${id}-s`} type="button" role="switch" className="set-sw" aria-checked={account.stayInside} onClick={() => editAccount(account.id, { stayInside: !account.stayInside })}><i></i></button>
          </div>
          <div className="ac-f" role="group" aria-labelledby={`${id}-sh`}>
            <span id={`${id}-sh`} className="ac-lab">{tr('Shared from {name}', { name: accountName(main) })}</span>
            <div className="ac-pills">
              {sharingKeys.map((k) => (
                <button key={k} type="button" className="ac-pill" aria-pressed={account.sharing[k]} onClick={() => editAccount(account.id, { sharing: { ...account.sharing, [k]: !account.sharing[k] } })}>
                  <Check />{tr(SHARED[k])}
                </button>
              ))}
            </div>
          </div>
        </>
      )}
      <div className="ac-f">
        {account.loggedIn && <span className="ac-lab">{[account.email, account.plan].filter(Boolean).join(' · ') || tr('Signed in')}</span>}
        {ask ? (
          <div className="acct-ask" role="group" aria-label={tr(ask === 'out' ? 'Sign out' : 'Remove account')}>
            <div className="acct-q">
              <span>{tr(ask === 'out' ? 'Sign out of “{name}”?' : 'Remove “{name}”?', { name })}</span>
              {ask === 'out' && !extra && <small>{tr('This also signs out the {cli} CLI.', { cli: 'claude' })}</small>}
            </div>
            <button type="button" className="set-btn danger" onClick={confirm}>{tr(ask === 'out' ? 'Sign out' : 'Remove account')}</button>
            <button type="button" className="set-clear" ref={cancel} onClick={() => setAsk(null)}>{tr('Cancel')}</button>
          </div>
        ) : (
          <div className="ac-acts">
            {account.loggedIn && <button type="button" className="set-clear" onClick={() => setAsk('out')}>{tr('Sign out')}</button>}
            {extra && <button type="button" className="set-clear ac-red" onClick={() => setAsk('remove')}>{tr('Remove account')}</button>}
          </div>
        )}
        {error && <p className="set-err" role="alert">{error}</p>}
      </div>
    </div>
  );
}

function Row({ account, main, open, onToggle }: { account: ClaudeAccountView; main: ClaudeAccountView; open: boolean; onToggle: () => void }) {
  const id = useId();
  const home = useStore((s) => s.home);
  const login = useSetup((s) => s.accountLogins[account.id]);
  const signing = !!login && login.state !== 'idle' && login.state !== 'signing-out';
  const shown = open || signing;
  const [first, ...rest] = account.folders;
  return (
    <div className="ac-item">
      <div className="cla-head">
        <button type="button" className="cla-row" aria-expanded={shown} aria-controls={id} onClick={onToggle}>
          <span className="cla-who">
            <b>{accountName(account)}</b>
            <span>
              {first ? <><FolderIcon /><em>{tilde(first, home)}{rest.length > 0 && ` +${rest.length}`}</em></>
                : <em>{account.loggedIn === false ? tr('Signed out') : [account.email, account.plan].filter(Boolean).join(' · ') || ' '}</em>}
            </span>
          </span>
          <Chev />
        </button>
        {account.loggedIn === false && !signing && <button type="button" className="set-btn cla-in" onClick={() => accountLogin(account.id)}>{tr('Sign in')}</button>}
      </div>
      <div className="cla-more" id={id} data-open={shown || undefined}>
        <div>
          {signing ? <div className="ac-body"><LoginForm account={account} /></div> : <Body account={account} main={main} />}
        </div>
      </div>
      {login?.error && !signing && <p className="set-err cla-err" role="alert">{login.error}</p>}
    </div>
  );
}

function Draft({ onDone }: { onDone: (id: string | null) => void }) {
  const id = useId();
  const accounts = useSetup((s) => s.accounts)!;
  const [name, setName] = useState('');
  const [folders, setFolders] = useState<string[]>([]);
  const [error, setError] = useState<'name' | 'folders' | 'failed' | null>(null);
  const [known, setKnown] = useState<string[] | null>(null);
  // The server answers with the new list, so the account is the id that was not there.
  useEffect(() => {
    if (!known) return;
    const made = accounts.find((a) => !known.includes(a.id));
    if (made) {
      accountLogin(made.id);
      return onDone(made.id);
    }
    const t = setTimeout(() => { setKnown(null); setError('failed'); }, 6000);
    return () => clearTimeout(t);
  }, [accounts, known, onDone]);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (known) return;
    const bad = !name.trim() ? 'name' : !folders.length ? 'folders' : null;
    setError(bad);
    if (bad === 'name') document.getElementById(id)?.focus();
    if (bad || !createAccount(name.trim(), folders)) return;
    setKnown(accounts.map((a) => a.id));
  };
  return (
    <form className="ac-item ac-body ac-draft" onSubmit={submit} noValidate>
      <div className="ac-f">
        <label className="ac-lab" htmlFor={id}>{tr('Name')}</label>
        <input id={id} className="set-in" autoFocus maxLength={100} spellCheck={false} autoComplete="off" placeholder={tr('Work')} value={name} aria-invalid={error === 'name'} aria-describedby={error === 'name' ? `${id}-e` : undefined} onChange={(e) => { setName(e.target.value); setError(null); }} />
        {error === 'name' && <p id={`${id}-e`} className="set-err" role="alert">{tr('Enter a name')}</p>}
      </div>
      <Folders folders={folders} onChange={(f) => { setFolders(f); setError(null); }} />
      {error === 'folders' && <p className="set-err" role="alert">{tr('Add a folder')}</p>}
      {error === 'failed' && <p className="set-err" role="alert">{tr('The account was not added. Check the folder and try again.')}</p>}
      <div className="ac-acts ac-end">
        <button type="button" className="set-clear" onClick={() => onDone(null)}>{tr('Cancel')}</button>
        <button type="submit" className="set-btn ac-signin" disabled={!!known} aria-busy={!!known}>{known && <span className="g spin"></span>}{tr(known ? 'Opening…' : 'Sign in with Claude')}</button>
      </div>
    </form>
  );
}

// The Claude half of the Account pane: main first, then the extra accounts and the folders they own.
export function ClaudeAccounts({ accounts }: { accounts: ClaudeAccountView[] }) {
  const [open, setOpen] = useState<string | null>(takeAccount);
  const [adding, setAdding] = useState(false);
  return (
    <div className="cla-list">
      {accounts.map((a) => <Row key={a.id} account={a} main={accounts[0]} open={open === a.id} onToggle={() => setOpen(open === a.id ? null : a.id)} />)}
      {adding
        ? <Draft onDone={(id) => { setAdding(false); if (id) setOpen(id); }} />
        : <button type="button" className="ac-item ac-add" onClick={() => { setAdding(true); setOpen(null); }}><Plus />{tr('Add account')}</button>}
    </div>
  );
}
