import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from 'react';
import type { CodexLimitWindow, CodexStatus, ConnectStatus, OpencodeStatus } from '../../server/protocol.ts';
import { CopyBtn } from './bits.tsx';
import { locale, tr, trx } from './i18n.ts';
import { cancelCodexLogin, cancelLogin, checkCodex, checkOpencode, codexLogout, logout, sendLoginCode, startCodexLogin, startLogin, useSetup } from './setup.ts';

export const ExternalIcon = () => (
  <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M4.5 2.5h5v5M9.5 2.5 3 9" /></svg>
);

// The browser half of `claude auth login`: the CLI opens the page, the user pastes back the code it shows.
function CodeForm({ url, error, verifying }: { url: string | null; error: string | null; verifying: boolean }) {
  const id = useId();
  const [code, setCode] = useState('');
  const [empty, setEmpty] = useState(false);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (verifying) return;
    if (!code.trim()) return setEmpty(true);
    sendLoginCode(code.trim());
  };
  const msg = empty ? tr('Paste the code first') : error;
  return (
    <div className="si">
      <div className="si-head">
        <b>{tr('Finish signing in in your browser')}</b>
        <button type="button" className="set-clear" onClick={cancelLogin}>{tr('Cancel')}</button>
      </div>
      {url && (
        <p className="set-hint">
          {trx("Browser didn't open? {link}", { link: <a className="si-link" href={url} target="_blank" rel="noreferrer">{tr('Open sign-in page')}<ExternalIcon /></a> })}
        </p>
      )}
      <form className="si-form" onSubmit={submit} noValidate>
        <label htmlFor={id}>{tr('Paste the code shown after signing in')}</label>
        <div className="set-row">
          <input
            id={id} className="set-in mono" autoComplete="off" autoCapitalize="off" spellCheck={false} autoFocus value={code} readOnly={verifying}
            aria-invalid={!!msg} aria-describedby={msg ? `${id}-msg` : undefined} onChange={(e) => { setCode(e.target.value); setEmpty(false); }}
          />
          <button type="submit" className="set-btn" disabled={verifying} aria-busy={verifying}>
            {verifying && <span className="g spin"></span>}
            {tr(verifying ? 'Checking…' : 'Continue')}
          </button>
        </div>
        {msg && <p id={`${id}-msg`} className="set-err" role="alert">{msg}</p>}
      </form>
    </div>
  );
}

// Sign in from the app; the server runs the CLI and every open window follows along.
export function SignInFlow() {
  const { state, url, error } = useSetup((s) => s.login);
  if (state === 'waiting' || state === 'verifying') return <CodeForm url={url} error={error} verifying={state === 'verifying'} />;
  const starting = state === 'starting';
  return (
    <div className="si">
      <div className="si-acts">
        <button type="button" className="set-btn" onClick={startLogin} disabled={state !== 'idle'} aria-busy={starting}>
          {starting && <span className="g spin"></span>}
          {tr(starting ? 'Opening sign-in…' : 'Sign in with Claude')}
        </button>
        {starting && <button type="button" className="set-clear" onClick={cancelLogin}>{tr('Cancel')}</button>}
      </div>
      {error && state === 'idle' && <p className="set-err" role="alert">{error}</p>}
    </div>
  );
}

export function SignedIn({ status }: { status: ConnectStatus }) {
  const { state, error } = useSetup((s) => s.login);
  return (
    <AccountCard
      email={status.email} plan={status.plan} busy={state === 'signing-out'} error={state === 'idle' ? error : null}
      product="Claude" cli="claude" onSignOut={logout}
    />
  );
}

type CardProps = {
  email: string | null; plan: string | null; busy: boolean; error: string | null;
  product: string; cli: string; onSignOut: () => void; children?: ReactNode;
};

// A signed-in account, with a sign-out that asks first in place.
function AccountCard({ email, plan, busy, error, product, cli, onSignOut, children }: CardProps) {
  const [confirm, setConfirm] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);
  // The asking button is replaced, so focus moves to the safe answer.
  useEffect(() => {
    if (confirm) cancelRef.current?.focus();
  }, [confirm]);
  return (
    <div className="acct">
      <div className="acct-row">
        <div className="acct-who">
          <span className="acct-email" title={email ?? undefined}>{email ?? tr('Signed in')}</span>
          {plan && <span className="acct-plan">{plan}</span>}
        </div>
        {!confirm && (
          <button type="button" className="set-clear" onClick={() => setConfirm(true)} disabled={busy} aria-busy={busy}>
            {tr(busy ? 'Signing out…' : 'Sign out')}
          </button>
        )}
      </div>
      {children}
      {confirm && (
        <div className="acct-ask" role="group" aria-label={tr('Sign out')}>
          <div className="acct-q">
            <span>{tr('Sign out of {product} on this computer?', { product })}</span>
            <small>{tr('This also signs out the {cli} CLI.', { cli })}</small>
          </div>
          {/* Cancel sits where Sign out was, so a double click does not confirm. */}
          <button type="button" className="set-btn danger" onClick={() => { setConfirm(false); onSignOut(); }}>{tr('Sign out')}</button>
          <button type="button" className="set-clear" ref={cancelRef} onClick={() => setConfirm(false)}>{tr('Cancel')}</button>
        </div>
      )}
      {error && <p className="set-err" role="alert">{error}</p>}
    </div>
  );
}

export const CODEX_INSTALL = 'npm install -g @openai/codex';

// Codex signs in through its app-server: a browser page whose callback lands on this machine, or a one-time code for remote ones.
export function CodexSignIn() {
  const { state, flow, url, code, error } = useSetup((s) => s.codexLogin);
  if (state === 'waiting' && flow === 'device' && url && code) {
    return (
      <div className="si">
        <div className="si-head">
          <b>{tr('Enter this code on the sign-in page')}</b>
          <button type="button" className="set-clear" onClick={cancelCodexLogin}>{tr('Cancel')}</button>
        </div>
        <div className="set-topic acct-cmd">
          <code className="mono">{code}</code>
          <CopyBtn text={code} what="code" />
        </div>
        <a className="si-link" href={url} target="_blank" rel="noreferrer">{tr('Open sign-in page')}<ExternalIcon /></a>
      </div>
    );
  }
  if (state === 'waiting') {
    return (
      <div className="si">
        <div className="si-head">
          <b>{tr('Finish signing in in your browser')}</b>
          <button type="button" className="set-clear" onClick={cancelCodexLogin}>{tr('Cancel')}</button>
        </div>
        {url && (
          <p className="set-hint">
            {trx("Browser didn't open? {link}", { link: <a className="si-link" href={url} target="_blank" rel="noreferrer">{tr('Open sign-in page')}<ExternalIcon /></a> })}
          </p>
        )}
      </div>
    );
  }
  const starting = state === 'starting';
  return (
    <div className="si">
      <div className="si-acts">
        <button type="button" className="set-btn" onClick={() => startCodexLogin('browser')} disabled={state !== 'idle'} aria-busy={starting}>
          {starting && <span className="g spin"></span>}
          {tr(starting ? (flow === 'device' ? 'Getting a code…' : 'Opening sign-in…') : 'Sign in with ChatGPT')}
        </button>
        {starting
          ? <button type="button" className="set-clear" onClick={cancelCodexLogin}>{tr('Cancel')}</button>
          : <button type="button" className="set-clear" onClick={() => startCodexLogin('device')} disabled={state !== 'idle'}>{tr('Use a code instead')}</button>}
      </div>
      <p className="set-hint">{tr('Use a code when tarcsweb runs on another computer: you sign in from any browser.')}</p>
      {error && state === 'idle' && <p className="set-err" role="alert">{error}</p>}
    </div>
  );
}

const windowName = (mins: number | null) =>
  mins === null ? tr('Usage##limit') : mins >= 10_080 ? tr('Weekly##limit') : mins >= 1440
    ? tr(Math.round(mins / 1440) === 1 ? '{n}-day##singular' : '{n}-day', { n: Math.round(mins / 1440) })
    : tr(Math.round(mins / 60) === 1 ? '{n}-hour##singular' : '{n}-hour', { n: Math.round(mins / 60) });
const RESET = { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' } as const;

function LimitLine({ w }: { w: CodexLimitWindow }) {
  return (
    <p className="set-hint">
      {tr('{window} limit: {used}% used', { window: windowName(w.windowMins), used: Math.round(w.usedPercent) })}
      {w.resetsAt ? tr(', resets {time}', { time: new Date(w.resetsAt).toLocaleString(locale, RESET) }) : ''}
    </p>
  );
}

// The Codex half of the Account pane, from the status the server read through `account/read`.
export function CodexAccount({ status }: { status: CodexStatus }) {
  const checking = useSetup((s) => s.codexChecking);
  const login = useSetup((s) => s.codexLogin);
  const recheck = (
    <button type="button" className="set-clear" onClick={checkCodex} disabled={checking} aria-busy={checking}>{tr(checking ? 'Checking…' : 'Check again')}</button>
  );
  if (!status.installed) {
    return (
      <>
        <div className="set-acct">
          <span className="set-state">{tr('Not installed')}</span>
          {recheck}
        </div>
        <p className="set-hint">{tr('Install the codex CLI in a terminal, then check again.')}</p>
        <div className="set-topic acct-cmd">
          <code className="mono">{CODEX_INSTALL}</code>
          <CopyBtn text={CODEX_INSTALL} what="command" />
        </div>
      </>
    );
  }
  const warn = !status.versionOk && (
    <p className="set-hint" role="status">
      {tr('codex-cli {version} is untested here. tarcsweb is built for {tested}.x, so some features may not work.', { version: status.version ?? tr('(unknown version)'), tested: status.testedVersion })}
    </p>
  );
  if (status.signedIn) {
    const l = status.limits;
    return (
      <>
        <AccountCard
          email={status.email} plan={status.plan} busy={login.state === 'signing-out'} error={login.state === 'idle' ? login.error : null}
          product="Codex" cli="codex" onSignOut={codexLogout}
        >
          {l?.primary && <LimitLine w={l.primary} />}
          {l?.secondary && <LimitLine w={l.secondary} />}
        </AccountCard>
        {warn}
      </>
    );
  }
  return (
    <>
      <div className="set-acct">
        <span className="set-state">{tr('Not signed in')}</span>
        {recheck}
      </div>
      <CodexSignIn />
      {warn}
      {status.error && <p className="set-err" role="status">{tr("Couldn't check: {error}", { error: status.error })}</p>}
    </>
  );
}

export const OPENCODE_LOGIN = 'opencode auth login';

// The OpenCode half of the Account pane. Sign-in stays in OpenCode itself, so this only reads the status.
export function OpencodeAccount({ status }: { status: OpencodeStatus }) {
  const checking = useSetup((s) => s.opencodeChecking);
  const recheck = (
    <button type="button" className="set-clear" onClick={checkOpencode} disabled={checking} aria-busy={checking}>{tr(checking ? 'Checking…' : 'Check again')}</button>
  );
  if (!status.installed) {
    return (
      <>
        <div className="set-acct">
          <span className="set-state">{tr('Not installed')}</span>
          {recheck}
        </div>
        <p className="set-hint">{tr('Install the opencode CLI, version 2 or later, then check again.')}</p>
      </>
    );
  }
  const connected = status.integrations.filter((i) => i.connected);
  const needsAuth = status.integrations.filter((i) => !i.connected && i.needsAuth);
  return (
    <>
      <div className="set-acct">
        <span className="set-state">{connected.length ? tr('Connected to {providers}', { providers: connected.map((i) => i.name).join(', ') }) : tr('No provider connected')}</span>
        {recheck}
      </div>
      <p className="set-hint">
        {tr(status.models === 1 ? 'opencode {version} · {n} model available' : 'opencode {version} · {n} models available', { version: status.version ?? tr('(unknown version)'), n: status.models })}
      </p>
      {!status.versionOk && <p className="set-hint" role="status">{tr('tarcsweb needs OpenCode 2.x. Update opencode, then check again.')}</p>}
      {needsAuth.length > 0 && <p className="set-hint">{tr('Needs sign-in again: {providers}', { providers: needsAuth.map((i) => i.name).join(', ') })}</p>}
      {(!connected.length || needsAuth.length > 0) && (
        <>
          <p className="set-hint">{tr('Run this in a terminal to connect a provider, then check again.')}</p>
          <div className="set-topic acct-cmd">
            <code className="mono">{OPENCODE_LOGIN}</code>
            <CopyBtn text={OPENCODE_LOGIN} what="command" />
          </div>
        </>
      )}
      {status.error && <p className="set-err" role="status">{tr("Couldn't check: {error}", { error: status.error })}</p>}
    </>
  );
}
