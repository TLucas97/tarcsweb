import { locale, tr } from './i18n.ts';
import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { create } from 'zustand';
import { useStore } from './store.ts';
import { openSession, send } from './socket.ts';
import { clearEnv, reveal, useLinkReplies } from './linkReplies.ts';
import { useAutosize } from './autosize.ts';
import type { LinkAgentMode, LinkFeedItem, LinkPeer, LinkState } from '../../server/protocol.ts';

// The linked view's pieces, shared by the title-bar popover (Link.tsx) and the expanded chat (LinkWide.tsx).
export type LinkedState = Extract<LinkState, { phase: 'linked' }>;

export const LockIcon = ({ size = 12 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="2.3" y="5.2" width="7.4" height="5.3" rx="1.3" /><path d="M3.9 5.2V3.9a2.1 2.1 0 0 1 4.2 0v1.3" />
  </svg>
);

// The session menu or a heads-up asks the title-bar chip to open its popover; n makes a repeat ask count.
export const useAsk = create<{ id: string | null; n: number }>(() => ({ id: null, n: 0 }));
// The session whose expanded chat is open; secrets counts asks to bring its live secrets forward.
export const useWide = create<{ id: string | null; secrets: number }>(() => ({ id: null, secrets: 0 }));
// The note being typed, shared by the popover and the expanded chat; sending or unlinking drops it.
export const useNoteText = create<Record<string, string>>(() => ({}));
export const dropNote = (id: string) => useNoteText.setState((s) => {
  if (!(id in s)) return s;
  const { [id]: _gone, ...rest } = s;
  return rest;
}, true);

// Opens the popover on that session, or the expanded chat at its secrets. Only "Invite someone" creates an invite.
export function openLink(sessionId: string, at?: 'secrets') {
  if (useStore.getState().current !== sessionId) openSession(sessionId);
  if (at === 'secrets' && useStore.getState().links[sessionId]?.phase === 'linked') {
    useWide.setState((w) => ({ id: sessionId, secrets: w.secrets + 1 }));
  } else useAsk.setState((a) => ({ id: sessionId, n: a.n + 1 }));
}

const CONTENT_MAX = 12_000;
const SECRET_NAME_MAX = 100;
const SECRET_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
const FORWARD_MAX = 50;
const EMPTY: ReadonlySet<string> = new Set();
// How far above the newest message the reader may be before new ones raise "Jump to latest".
const AWAY_PX = 48;
export const clock = (t: number) => new Date(t).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' });
export const mmss = (ms: number) => {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
};
export const reduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
export const isUnread = (f: LinkFeedItem) => f.from === 'peer' && f.author !== 'app' && !f.seen;
// A received secret whose value the server will still hand over.
export const isLiveSecret = (f: LinkFeedItem, now: number) => f.kind === 'secret' && f.from === 'peer' && !!f.live && (f.expiresAt ?? 0) > now;
const hasLive = (feed: LinkFeedItem[]) => feed.some((f) => f.kind === 'secret' && f.live);

// Ticks once a second only while on: the view is open and the tab visible.
export function useNow(on: boolean) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!on) return;
    let t = 0;
    const sync = () => {
      clearInterval(t);
      if (document.hidden) return;
      setNow(Date.now());
      t = window.setInterval(() => setNow(Date.now()), 1000);
    };
    sync();
    document.addEventListener('visibilitychange', sync);
    return () => {
      clearInterval(t);
      document.removeEventListener('visibilitychange', sync);
    };
  }, [on]);
  return now;
}

// A button label that reads "Copied" for a moment after it worked.
export function useFlip(ms = 1400): [boolean, () => void] {
  const [on, setOn] = useState(false);
  const t = useRef(0);
  useEffect(() => () => clearTimeout(t.current), []);
  return [on, () => {
    setOn(true);
    clearTimeout(t.current);
    t.current = window.setTimeout(() => setOn(false), ms);
  }];
}

export const Emojis = ({ sas, className = '' }: { sas: string[]; className?: string }) => (
  <span className={`lk-sas ${className}`} role="img" aria-label={tr('Link emojis: {emojis}', { emojis: sas.join(' ') })}>
    {sas.map((e, i) => <span key={i} aria-hidden="true">{e}</span>)}
  </span>
);

export const Avatar = ({ name }: { name: string }) => <span className="lk-av" aria-hidden="true">{(name.trim()[0] ?? '?').toUpperCase()}</span>;

// Copy fetches the value on demand and keeps none of it; gone turns true once the server says it is no longer there.
export function useSecretCopy(sessionId: string, itemId: string): [copied: boolean, gone: boolean, copy: (have?: string | null) => void] {
  const [copied, flip] = useFlip();
  const [gone, setGone] = useState(false);
  const copy = (have?: string | null) => {
    const got = have ? Promise.resolve(have) : reveal(sessionId, itemId);
    void got.then((v) => (v === null ? setGone(true) : navigator.clipboard?.writeText(v).then(flip)));
  };
  return [copied, gone, copy];
}

const STATE: Record<LinkPeer['state'], string> = { working: 'Working', waiting: 'Waiting', idle: 'Idle', offline: 'Offline' };

const ExpandIcon = ({ out }: { out?: boolean }) => (
  <svg width="13" height="13" viewBox="0 0 13 13" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    {out ? <path d="M7.5 5.5H11M7.5 5.5V2M5.5 7.5H2M5.5 7.5V11M7.5 5.5l4-4M5.5 7.5l-4 4" /> : <path d="M8 1.5h3.5V5M5 11.5H1.5V8M11.5 1.5 7.5 5.5M1.5 11.5l4-4" />}
  </svg>
);

function Header({ link, wide, onExpand, onCollapse, onClose }: { link: LinkedState; wide: boolean; onExpand?: () => void; onCollapse?: () => void; onClose?: () => void }) {
  const { peer, sas } = link;
  return (
    <header className="lk-hd">
      <Avatar name={peer.name} />
      <div className="lk-hd-id">
        <b title={peer.name}>{peer.name}</b>
        <div className={`lk-hd-l ${peer.state}`} title={peer.state !== 'offline' && peer.line ? peer.line : undefined}>
          <i aria-hidden="true"></i>
          <span className="s">{peer.state === 'offline' ? tr('Offline since {time}', { time: clock(peer.lastSeen) }) : tr(STATE[peer.state])}</span>
          {peer.title && <span className="t">· {peer.title}</span>}
          {peer.sameRepo && peer.branch && <span className="b">· <span className="mono">{peer.branch}</span></span>}
          {peer.sameRepo && <em className="lk-tag repo">{tr("same repo")}</em>}
        </div>
      </div>
      <Emojis sas={sas} />
      {wide ? (
        <>
          <button type="button" className="lk-ib" aria-label={tr("Collapse")} onClick={onCollapse}><ExpandIcon out /></button>
          <button type="button" className="lk-ib" aria-label={tr("Close")} onClick={onClose}>
            <svg width="11" height="11" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" aria-hidden="true"><path d="M2 2l6 6M8 2 2 8" /></svg>
          </button>
        </>
      ) : (
        <button type="button" className="lk-ib" aria-label={tr("Expand")} onClick={onExpand}><ExpandIcon /></button>
      )}
    </header>
  );
}

function dayOf(t: number, now: number) {
  const start = (x: number) => new Date(x).setHours(0, 0, 0, 0);
  const days = Math.round((start(now) - start(t)) / 86_400_000);
  if (days === 0) return tr('Today');
  if (days === 1) return tr('Yesterday');
  return new Date(t).toLocaleDateString(locale, { weekday: 'short', day: 'numeric', month: 'short' });
}

const Stamp = ({ at }: { at: number }) => <time className="num" dateTime={new Date(at).toISOString()}>{clock(at)}</time>;

// Sets a .env line from a received secret: path, then the server's answer inline (Replace confirm, refusal, done).
export function EnvFlow({ id, it, cwd, onDone }: { id: string; it: LinkFeedItem; cwd: string; onDone: () => void }) {
  const reply = useLinkReplies((s) => s.env[it.id]);
  const [path, setPath] = useState(() => (cwd ? `${cwd.replace(/\/+$/, '')}/.env` : '.env'));
  const [busy, setBusy] = useState(false);
  if (busy && reply) setBusy(false);
  // The answer replaces the form in place; keep the whole card in view for it.
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (reply) box.current?.parentElement?.scrollIntoView({ block: 'nearest' });
  }, [reply]);
  // Leaving drops the old answer, so the next attempt starts clean.
  useEffect(() => () => clearEnv(it.id), [it.id]);
  const ok = !!reply?.ok;
  // The parent re-renders every second while a secret counts down; the timer must not restart with it.
  const done = useRef(onDone);
  useEffect(() => {
    done.current = onDone;
  });
  useEffect(() => {
    if (!ok) return;
    const t = setTimeout(() => done.current(), 2400);
    return () => clearTimeout(t);
  }, [ok]);
  const go = (replace?: true) => {
    const p = path.trim();
    if (!p || busy) return;
    clearEnv(it.id);
    if (send({ type: 'link-env', sessionId: id, itemId: it.id, path: p, ...(replace ? { replace } : {}) })) setBusy(true);
  };
  let body;
  if (reply?.ok) body = <p className="lk-envmsg ok" role="status">{reply.message}</p>;
  else if (reply?.confirm === 'replace') {
    const file = reply.path.split('/').pop() || reply.path;
    body = (
      <div className="lk-envq" role="group" aria-label={tr("Replace")}>
        <p>{reply.message || tr('Replace {name} in {file}?', { name: it.name ?? '', file })}</p>
        <div className="lk-envq-a">
          <button type="button" className="lk-btn sm" onClick={onDone}>{tr("Cancel")}</button>
          <button type="button" className="lk-btn sm go" disabled={busy} onClick={() => go(true)} autoFocus>{tr("Replace")}</button>
        </div>
      </div>
    );
  } else body = (
    <form className="lk-env" onSubmit={(e) => (e.preventDefault(), go())}>
      <input
        className="lk-in mono" value={path} onChange={(e) => setPath(e.target.value)} aria-label={tr(".env file")} autoFocus autoComplete="off" spellCheck={false}
        aria-invalid={!!reply && !reply.ok} onKeyDown={(e) => e.key === 'Escape' && (e.preventDefault(), e.stopPropagation(), onDone())}
      />
      {reply && !reply.ok && <p className="lk-err" role="alert">{reply.message}</p>}
      <div className="lk-env-a">
        <button type="button" className="lk-btn sm" onClick={onDone}>{tr("Cancel")}</button>
        <button type="submit" className="lk-btn sm go" disabled={busy || !path.trim()} aria-busy={busy || undefined}>{tr("Save")}</button>
      </div>
    </form>
  );
  return <div ref={box}>{body}</div>;
}

// A received secret while it lasts: Copy, Show (fetched on demand, dropped on Hide) and Add to .env.
function SecretBubble({ id, it, name, now, cwd, open, fresh }: { id: string; it: LinkFeedItem; name: string; now: number; cwd: string; open: boolean; fresh: boolean }) {
  const connected = useStore((s) => s.connected);
  const [value, setValue] = useState<string | null>(null);
  const [envOpen, setEnvOpen] = useState(false);
  const [copied, gone, copy] = useSecretCopy(id, it.id);
  const [refused, setRefused] = useState(false);
  const ask = useRef(0);
  const dead = !isLiveSecret(it, now) || gone || refused;
  // A shown value never outlives the secret, the connection or the open view.
  if (value !== null && (dead || !connected || !open)) setValue(null);
  if (envOpen && (dead || !open)) setEnvOpen(false);
  const show = () => {
    const token = ++ask.current;
    if (value !== null) return setValue(null);
    void reveal(id, it.id).then((v) => {
      if (token !== ask.current) return;
      if (v === null) setRefused(true);
      else setValue(v);
    });
  };
  const by = it.author === 'agent' ? tr("{name}'s agent", { name }) : name;
  return (
    <div className={`lk-b in sec${dead ? ' gone' : ''}${fresh ? ' new' : ''}`}>
      <div className="lk-by">{by}</div>
      <div className="lk-sec-h">
        <LockIcon /><span className="mono nm" title={it.name}>{it.name || tr('Secret')}</span>
        <span className="num t">{dead ? tr('Expired') : tr('{time} left', { time: mmss((it.expiresAt ?? 0) - now) })}</span>
      </div>
      {!dead && (
        <>
          <div className={`lk-sec-v mono${value !== null ? ' shown' : ''}`}>{value ?? '•'.repeat(16)}</div>
          {envOpen ? (
            <EnvFlow id={id} it={it} cwd={cwd} onDone={() => setEnvOpen(false)} />
          ) : (
            <div className="lk-b-acts">
              <button type="button" className={`lk-btn sm go cp${copied ? ' ok' : ''}`} onClick={() => copy(value)}>{tr(copied ? 'Copied' : 'Copy')}</button>
              <button type="button" className="lk-btn sm" aria-pressed={value !== null} onClick={show}>{tr(value !== null ? 'Hide' : 'Show')}</button>
              <button type="button" className="lk-btn sm" onClick={() => setEnvOpen(true)}>{tr("Add to .env")}</button>
            </div>
          )}
        </>
      )}
      <Stamp at={it.at} />
    </div>
  );
}

// An agent draft: nothing leaves until Send. A refused Send keeps it and the feed says why, so a new snapshot frees the buttons.
function Draft({ id, it }: { id: string; it: LinkFeedItem }) {
  const [busyOn, setBusyOn] = useState<LinkFeedItem | null>(null);
  const busy = busyOn === it;
  const act = (go: boolean) => send({ type: 'link-draft', sessionId: id, itemId: it.id, send: go }) && setBusyOn(it);
  const secret = it.kind === 'secret';
  return (
    <div className={`lk-b draft${secret ? ' sec' : ''}`}>
      <div className="lk-by">{tr(secret ? 'Draft secret from your agent' : 'Draft from your agent')}</div>
      {secret ? <span className="lk-secn"><LockIcon /><span className="mono">{it.name}</span></span> : <p className="lk-tx">{it.text}</p>}
      <div className="lk-b-acts">
        <button type="button" className="lk-btn sm" disabled={busy} onClick={() => act(false)}>{tr("Discard")}</button>
        <button type="button" className="lk-btn sm go" disabled={busy} aria-busy={busy || undefined} onClick={() => act(true)}>{tr("Send")}</button>
      </div>
    </div>
  );
}

type RowProps = { id: string; it: LinkFeedItem; name: string; now: number; cwd: string; open: boolean; fresh: boolean; fwd: ReactNode };

function Row({ id, it, name, now, cwd, open, fresh, fwd }: RowProps) {
  if (it.author === 'app' || it.kind === 'event') return <li className="lk-ev">{it.text} · <Stamp at={it.at} /></li>;
  const peer = it.from === 'peer';
  let body: ReactNode;
  if (it.draft) body = <Draft id={id} it={it} />;
  else if (it.kind === 'secret' && peer) body = <SecretBubble id={id} it={it} name={name} now={now} cwd={cwd} open={open} fresh={fresh} />;
  else if (it.kind === 'secret') {
    body = (
      <div className="lk-b out sent">
        <span className="lk-secn"><LockIcon /><span className="mono">{it.name}</span></span>
        <span className="lk-sent-t">{tr('secret')} · <Stamp at={it.at} /></span>
      </div>
    );
  } else {
    const who = peer ? (it.author === 'agent' ? tr("{name}'s agent", { name }) : name) : tr(it.author === 'agent' ? 'Your agent' : 'You');
    const tag = it.kind === 'waiting' ? [peer ? tr('Waiting on you') : tr('Waiting on {name}', { name }), 'wait'] : it.kind === 'tests' ? [tr('Tests'), 'tests'] : null;
    body = (
      <div className={`lk-b ${peer ? 'in' : 'out'}${it.author === 'agent' ? ' agent' : ''}${fresh ? ' new' : ''}`}>
        <div className="lk-by">{who}{tag && <em className={`lk-tag ${tag[1]}`}>{tag[0]}</em>}</div>
        <p className="lk-tx">{it.text}</p>
        <Stamp at={it.at} />
        {fwd}
      </div>
    );
  }
  return <li className={`lk-row ${peer ? 'in' : 'out'}`}>{body}</li>;
}

// The conversation, oldest at the top. The reversed scroller keeps it pinned to the newest message as items arrive.
function Feed({ id, link, open, cwd, now, wash }: { id: string; link: LinkedState; open: boolean; cwd: string; now: number; wash: ReadonlySet<string> }) {
  const { peer, feed } = link;
  const scroller = useRef<HTMLDivElement>(null);
  const [sentTo, setSentTo] = useState<ReadonlySet<string>>(EMPTY);
  // The newest id when the reader scrolled away from the bottom; a newer one raises the pill.
  const [away, setAway] = useState<string | null>(null);
  const newest = feed[0]?.id ?? '';
  const latest = useRef(newest);
  useEffect(() => {
    latest.current = newest;
  }, [newest]);
  // Opening always lands on the newest message.
  useLayoutEffect(() => {
    if (!open || !scroller.current) return;
    scroller.current.scrollTop = 0;
    setAway(null);
  }, [open]);
  const onScroll = () => {
    const up = scroller.current!.scrollTop < -AWAY_PX;
    setAway((a) => (up ? a ?? latest.current : null));
  };
  const jump = () => scroller.current?.scrollTo({ top: 0, behavior: reduced() ? 'auto' : 'smooth' });

  const held = feed.filter((f) => f.held && f.kind !== 'secret' && !sentTo.has(f.id));
  // Keep the confirmation when the next server snapshot clears the held flag.
  const mark = (ids: string[]) => setSentTo((s) => new Set(feed.filter((f) => s.has(f.id) || ids.includes(f.id)).map((f) => f.id)));
  const forward = (itemId: string) => send({ type: 'link-forward', sessionId: id, itemId }) && mark([itemId]);
  // The server forwards only these ids, and only the ones still held.
  const forwardAll = () => {
    const ids = held.slice(0, FORWARD_MAX).map((f) => f.id);
    if (send({ type: 'link-forward-all', sessionId: id, itemIds: ids })) mark(ids);
  };

  const rows: ReactNode[] = [];
  let day = '';
  for (let i = feed.length - 1; i >= 0; i--) {
    const it = feed[i];
    const d = dayOf(it.at, now);
    if (d !== day) rows.push(<li key={`day:${it.id}`} className="lk-day" role="separator">{(day = d)}</li>);
    const fwd = sentTo.has(it.id) ? (
      <span className="lk-fwd done">{tr("Sent to your agent")}</span>
    ) : it.held && it.kind !== 'secret' ? (
      <div className="lk-b-acts">
        <button type="button" className="lk-btn sm" onClick={() => forward(it.id)}>{tr("Send to my agent")}</button>
      </div>
    ) : null;
    rows.push(<Row key={it.id} id={id} it={it} name={peer.name} now={now} cwd={cwd} open={open} fresh={wash.has(it.id)} fwd={fwd} />);
  }
  return (
    <>
      <div className={`lk-feedw${peer.state === 'offline' ? ' off' : ''}`}>
        <div className="lk-scroll" ref={scroller} onScroll={onScroll}>
          <ol className="lk-log" aria-label={tr('Messages with {name}', { name: peer.name })}>{rows}</ol>
        </div>
        {away !== null && away !== newest && <button type="button" className="lk-jump" onClick={jump}>{tr("Jump to latest")}</button>}
      </div>
      {held.length > 1 && (
        <div className="lk-held" role="status">
          <span className="num">{tr('{n} notes waiting', { n: held.length })}</span>
          <button type="button" className="lk-btn sm" onClick={forwardAll}>{tr("Send all to my agent")}</button>
        </div>
      )}
    </>
  );
}

// Enter sends a note, Shift+Enter breaks the line; the lock turns it into name + masked value, answered by link-secret-result.
function Composer({ id, name, open }: { id: string; name: string; open: boolean }) {
  const text = useNoteText((s) => s[id] ?? '');
  const ta = useRef<HTMLTextAreaElement>(null);
  useAutosize(ta, text);
  const [lock, setLock] = useState(false);
  const [sname, setSname] = useState('');
  const [sval, setSval] = useState('');
  const [err, setErr] = useState<string | null>(null);
  // The reply count when this secret went out; the next reply settles it.
  const [waitN, setWaitN] = useState<number | null>(null);
  const reply = useLinkReplies((s) => s.secret[id]);
  if (waitN !== null && reply && reply.n > waitN) {
    setWaitN(null);
    if (reply.ok) {
      setSname('');
      setSval('');
      setErr(null);
      setLock(false);
    } else setErr(reply.error || tr('Not sent'));
  }
  // A typed secret never lingers in a closed view.
  if (!open && (lock || sname || sval || err)) {
    setLock(false);
    setSname('');
    setSval('');
    setErr(null);
  }
  const refocus = useRef(false);
  const nameRef = useRef<HTMLInputElement>(null);
  const valRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!refocus.current) return;
    refocus.current = false;
    (lock ? nameRef : ta).current?.focus({ preventScroll: true });
  }, [lock]);
  const flipLock = () => {
    refocus.current = true;
    setErr(null);
    setLock(!lock);
  };
  const sendNote = () => {
    const t = text.trim();
    if (!t || t.length > CONTENT_MAX) return;
    if (send({ type: 'link-note', sessionId: id, text: t })) dropNote(id);
  };
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key !== 'Enter' || e.shiftKey || e.nativeEvent.isComposing) return;
    e.preventDefault();
    sendNote();
  };
  const busy = waitN !== null;
  const okSecret = sname.length <= SECRET_NAME_MAX && SECRET_NAME.test(sname) && !!sval.trim() && sval.length <= CONTENT_MAX;
  const sendSecret = () => {
    if (!okSecret || busy) return;
    if (send({ type: 'link-secret', sessionId: id, name: sname, value: sval })) {
      setErr(null);
      setWaitN(reply?.n ?? 0);
    }
  };
  return (
    <div className={`lk-cmp${lock ? ' lock' : ''}`}>
      <button type="button" className="lk-lock" aria-pressed={lock} aria-label={tr(lock ? 'Back to a note' : 'Send a secret')} onClick={flipLock}><LockIcon size={13} /></button>
      {lock ? (
        <div className="lk-secf">
          <input
            ref={nameRef} data-first="" className="lk-in mono" value={sname} placeholder={tr("NAME")} aria-label={tr("Secret name")} maxLength={SECRET_NAME_MAX}
            onChange={(e) => (setSname(e.target.value.replace(/[^A-Za-z0-9_]/g, '').replace(/^\d+/, '')), setErr(null))}
            onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), valRef.current?.focus())}
            autoComplete="off" autoCapitalize="characters" autoCorrect="off" spellCheck={false} enterKeyHint="next" aria-invalid={!!err}
          />
          <input
            ref={valRef} type="password" className="lk-in mono" value={sval} placeholder={tr("Value")} aria-label={tr("Secret value")} maxLength={CONTENT_MAX}
            onChange={(e) => (setSval(e.target.value), setErr(null))} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), sendSecret())}
            autoComplete="off" spellCheck={false} enterKeyHint="send" data-1p-ignore="" data-lpignore="true" aria-invalid={!!err}
          />
          <button type="button" className="lk-btn go" aria-disabled={!okSecret || busy} aria-busy={busy || undefined} onClick={sendSecret}>{tr("Send")}</button>
          {err && <p className="lk-err" role="alert">{err}</p>}
        </div>
      ) : (
        <div className="lk-ta">
          <textarea
            ref={ta} data-first="" rows={1} value={text} onChange={(e) => useNoteText.setState({ [id]: e.target.value })} onKeyDown={onKey} maxLength={CONTENT_MAX}
            placeholder={tr('Note to {name}', { name })} aria-label={tr('Note to {name}', { name })} autoComplete="off" enterKeyHint="send"
          />
          <button type="button" className="lk-send" aria-label={tr("Send note")} aria-disabled={!text.trim()} onClick={sendNote}>
            <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M6 10V2M2.5 5.5 6 2l3.5 3.5" /></svg>
          </button>
        </div>
      )}
    </div>
  );
}

const MODES: [LinkAgentMode, string, string][] = [
  ['off', 'Off', "Notes wait for you. Your agent's notes are drafts you send."],
  ['tell', 'Tell me', 'Your agent tells you when a note arrives. Its notes are drafts you send.'],
  ['auto', 'Auto-send', 'Your agent tells you when notes arrive and sends its notes without asking.'],
];

// One per-link mode for the agent; the pick moves on click and the server's next state replaces the guess.
function AgentSelect({ id, mode }: { id: string; mode: LinkAgentMode }) {
  const uid = useId();
  const group = useRef<HTMLDivElement>(null);
  const [want, setWant] = useState<LinkAgentMode | null>(null);
  const [seen, setSeen] = useState(mode);
  if (seen !== mode) {
    setSeen(mode);
    setWant(null);
  }
  const cur = want ?? mode;
  const pick = (m: LinkAgentMode) => m !== cur && send({ type: 'link-agent', sessionId: id, mode: m }) && setWant(m);
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const i = (MODES.findIndex(([m]) => m === cur) + step + MODES.length) % MODES.length;
    pick(MODES[i][0]);
    group.current?.querySelectorAll<HTMLButtonElement>('[role=radio]')[i]?.focus();
  };
  return (
    <div className="lk-agent">
      <span id={`${uid}l`}>{tr("Your agent")}</span>
      <div className="lk-seg" role="radiogroup" aria-labelledby={`${uid}l`} ref={group} onKeyDown={onKey}>
        {MODES.map(([m, label, tip]) => (
          <span key={m} className="lk-seg-i">
            <button type="button" role="radio" aria-checked={cur === m} tabIndex={cur === m ? 0 : -1} aria-describedby={`${uid}${m}`} onClick={() => pick(m)}>{tr(label)}</button>
            <span role="tooltip" id={`${uid}${m}`} className="lk-tip">{tr(tip)}</span>
          </span>
        ))}
      </div>
    </div>
  );
}

// The whole chat column: header, feed, composer, then the agent selector and Unlink.
export function Chat({ id, link, open, cwd, wide = false, onExpand, onCollapse, onClose, onUnlink }: {
  id: string; link: LinkedState; open: boolean; cwd: string; wide?: boolean;
  onExpand?: () => void; onCollapse?: () => void; onClose?: () => void; onUnlink: () => void;
}) {
  const { feed, peer } = link;
  // link-seen clears the unseen flag right away, so notes unseen while the view is open keep their wash until it closes.
  const [wash, setWash] = useState<ReadonlySet<string>>(EMPTY);
  const fresh = open ? feed.filter((f) => isUnread(f) && !wash.has(f.id)) : [];
  if (!open && wash.size) setWash(EMPTY);
  else if (fresh.length) setWash(new Set([...wash, ...fresh.map((f) => f.id)]));
  const unread = feed.filter(isUnread).length;
  // Opening the view is what counts as seeing a note; notes that land while it is open count too.
  useEffect(() => {
    if (open && unread) send({ type: 'link-seen', sessionId: id });
  }, [open, unread, id]);
  const now = useNow(open && hasLive(feed));
  return (
    <>
      <Header link={link} wide={wide} onExpand={onExpand} onCollapse={onCollapse} onClose={onClose} />
      <Feed id={id} link={link} open={open} cwd={cwd} now={now} wash={wash} />
      <Composer id={id} name={peer.name} open={open} />
      <div className="lk-foot">
        <AgentSelect id={id} mode={link.agent ?? (link.wake ? 'tell' : 'off')} />
        <button type="button" className="lk-btn sm" onClick={onUnlink}>{tr("Unlink")}</button>
      </div>
    </>
  );
}
