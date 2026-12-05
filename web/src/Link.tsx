import { useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import { create } from 'zustand';
import { useStore } from './store.ts';
import { openSession, send } from './socket.ts';
import { LinkRelayField } from './LinkRelayField.tsx';
import { useSetup } from './setup.ts';
import type { LinkFeedItem, LinkPeer, LinkState } from '../../server/protocol.ts';

export const LinkIcon = ({ size = 12 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M4.9 7.1 7.1 4.9M4.4 5.4 3.1 6.7a1.9 1.9 0 0 0 2.7 2.7l1.3-1.3M7.6 6.6l1.3-1.3a1.9 1.9 0 0 0-2.7-2.7L4.9 3.9" />
  </svg>
);

const LockIcon = ({ size = 12 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="2.3" y="5.2" width="7.4" height="5.3" rx="1.3" /><path d="M3.9 5.2V3.9a2.1 2.1 0 0 1 4.2 0v1.3" />
  </svg>
);

// The session menu asks the title-bar chip to open its popover; n makes a repeat ask count.
const useAsk = create<{ id: string | null; n: number }>(() => ({ id: null, n: 0 }));

// Opens the popover on that session. Only the "Invite someone" button creates an invite.
export function openLink(sessionId: string) {
  if (useStore.getState().current !== sessionId) openSession(sessionId);
  useAsk.setState((a) => ({ id: sessionId, n: a.n + 1 }));
}

const FAIL = "This code didn't work. Ask for a new one";
const CHARS = /[^A-Z0-9]/g;
// A bare code, or the full invite line: code, then the relay address.
const INVITE = /^\s*([A-Z0-9]{3}-?[A-Z0-9]{3})(?:\s+(\S+))?\s*$/i;
const W = 340;
const CONTENT_MAX = 12_000;
const SECRET_NAME_MAX = 100;
const SECRET_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
const EMPTY: ReadonlySet<string> = new Set();
const clock = (t: number) => new Date(t).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
const mmss = (ms: number) => {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
};
// The server may send the code with or without its dash.
const pretty = (raw: string) => {
  const code = raw.toUpperCase().replace(CHARS, '');
  return code.length > 3 ? `${code.slice(0, 3)}-${code.slice(3)}` : code;
};
// Keeps a key's kind prefix (sk_live_) readable; the rest never shows unless asked.
const mask = (v: string) => (/^[a-z]{2,6}_(?:[a-z]{2,6}_)?/i.exec(v)?.[0] ?? '') + '•'.repeat(12);
const reduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
const isUnread = (f: LinkFeedItem) => f.from === 'peer' && f.author !== 'app' && !f.seen;
const hasSecretValue = (f: LinkFeedItem) => f.kind === 'secret' && f.from === 'peer' && !!f.text;
export const isLiveLinkSecret = (f: LinkFeedItem, now: number) => hasSecretValue(f) && (f.expiresAt ?? 0) > now;
const closePop = (el: HTMLElement) => el.closest<HTMLElement>('[popover]')?.hidePopover();

// Ticks once a second only while on: the popover is open and the tab visible.
function useNow(on: boolean) {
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
function useFlip(): [boolean, () => void] {
  const [on, setOn] = useState(false);
  const t = useRef(0);
  useEffect(() => () => clearTimeout(t.current), []);
  return [on, () => {
    setOn(true);
    clearTimeout(t.current);
    t.current = window.setTimeout(() => setOn(false), 1400);
  }];
}

function chipOf(link: LinkState | undefined): { cls: string; label: string } {
  if (!link) return { cls: 'idle', label: 'Link' };
  if (link.phase === 'inviting') return link.request ? { cls: 'req', label: `${link.request.name} wants to link` } : { cls: 'wait', label: 'Waiting for link' };
  if (link.phase === 'joining') return { cls: link.status === 'failed' ? 'idle' : 'wait', label: 'Link' };
  const st = link.peer.state;
  return { cls: st === 'offline' ? 'off' : st === 'working' ? 'work' : 'on', label: link.peer.name };
}

// Title-bar chip for the current session's link, and the popover with the start, invite, request and linked views.
export function LinkChip() {
  const id = useStore((s) => s.current) ?? '';
  const link = useStore((s) => s.links[id]);
  const cwd = useStore((s) => s.roster.find((r) => r.id === id)?.cwd) ?? '';
  const askId = useAsk((a) => a.id);
  const askN = useAsk((a) => a.n);
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [asked, setAsked] = useState(false);
  // "✓ Linked" stays on the join button briefly before the linked view takes over.
  const [hold, setHold] = useState(false);
  const phase = link?.phase;
  const prevPhase = useRef(phase);
  // Set during render, so the linked view never mounts for a frame before the hold starts.
  const [seenPhase, setSeenPhase] = useState(phase);
  if (seenPhase !== phase) {
    setSeenPhase(phase);
    if (phase === 'linked' && seenPhase === 'joining' && open) setHold(true);
  }

  useEffect(() => {
    if (!hold) return;
    const t = setTimeout(() => setHold(false), 1200);
    return () => clearTimeout(t);
  }, [hold]);

  useEffect(() => {
    const was = prevPhase.current;
    prevPhase.current = phase;
    // The link ended while its view was open: nothing is left to show.
    if (!phase && was === 'linked') pop.current?.hidePopover();
  }, [phase]);

  useEffect(() => {
    const p = pop.current!;
    const onToggle = (e: Event) => {
      const on = (e as ToggleEvent).newState === 'open';
      setOpen(on);
      if (on) return;
      setAsked(false);
      setHold(false);
      // The browser would send focus back to the closed menu item; the chip opened it.
      const a = document.activeElement;
      if (!a || a === document.body || p.contains(a)) btn.current?.focus({ preventScroll: true });
    };
    p.addEventListener('toggle', onToggle);
    return () => p.removeEventListener('toggle', onToggle);
  }, []);

  const place = () => {
    const p = pop.current!;
    const r = btn.current!.getBoundingClientRect();
    const top = r.bottom + 8;
    p.style.left = Math.max(12, Math.min(r.left + r.width / 2 - W / 2, innerWidth - W - 12)) + 'px';
    p.style.top = top + 'px';
    p.style.maxHeight = Math.max(160, innerHeight - top - 12) + 'px';
  };
  const show = () => {
    const p = pop.current!;
    place();
    if (!p.matches(':popover-open')) p.showPopover();
    const first = p.querySelector<HTMLElement>('[data-first]:not([hidden] *)');
    (first?.matches('button, input') ? first : first?.querySelector('button'))?.focus({ preventScroll: true });
  };

  // An ask from the session menu or a heads-up, once this session is the current one.
  useEffect(() => {
    if (!askId || askId !== id) return;
    useAsk.setState({ id: null });
    setAsked(true);
  }, [askId, askN, id]);
  useLayoutEffect(() => {
    if (!asked || !btn.current) return;
    const raf = requestAnimationFrame(show);
    return () => cancelAnimationFrame(raf);
  }, [asked]);

  // Light dismiss closes the popover on pointerdown, before the chip's click; that click must not reopen it.
  const wasOpen = useRef(false);
  const toggle = () => {
    const p = pop.current!;
    if (wasOpen.current || p.matches(':popover-open')) p.hidePopover();
    else show();
    wasOpen.current = false;
  };
  const unread = link?.phase === 'linked' ? link.feed.filter(isUnread).length : 0;
  // Opening the linked view is what counts as seeing a note; notes that land while it is open count too.
  useEffect(() => {
    if (open && unread) send({ type: 'link-seen', sessionId: id });
  }, [open, unread, id]);
  const chip = chipOf(link);
  const linkedView = link?.phase === 'linked' && !hold;
  const joining = link?.phase === 'joining' ? link : null;

  return (
    <>
      {(link || asked || open) && (
        <button
          ref={btn} type="button" className={`lk-chip ${chip.cls}`} aria-haspopup="dialog" aria-expanded={open}
          aria-label={`Session link: ${chip.label}${chip.cls === 'off' ? ', offline' : chip.cls === 'work' ? ', working' : ''}${unread ? `, ${unread} new ${unread > 1 ? 'notes' : 'note'}` : ''}`} title="Session link" onPointerDown={() => (wasOpen.current = !!pop.current?.matches(':popover-open'))} onClick={toggle}
        >
          <i aria-hidden="true"></i><span>{chip.label}</span>
          {unread > 0 && <b className="lk-count" aria-hidden="true">{unread}</b>}
        </button>
      )}
      <div className={`pop lk-pop${linkedView ? ' linked' : ''}`} popover="auto" ref={pop} role="dialog" aria-label="Session link">
        {link?.phase === 'linked' && !hold ? (
          <Linked id={id} link={link} open={open} cwd={cwd} />
        ) : link?.phase === 'inviting' ? (
          link.request ? <Request id={id} request={link.request} /> : <Invite id={id} invite={link} ticking={open} />
        ) : (
          <Start
            id={id} open={open} status={hold ? 'linked' : joining?.status ?? null} error={joining?.error} joinCode={joining?.code ?? ''}
            sas={joining?.sas ?? (hold && link?.phase === 'linked' ? link.sas : null)}
          />
        )}
      </div>
    </>
  );
}

const Emojis = ({ sas, className = '' }: { sas: string[]; className?: string }) => (
  <span className={`lk-sas ${className}`} role="img" aria-label={`Link emojis: ${sas.join(' ')}`}>
    {sas.map((e, i) => <span key={i} aria-hidden="true">{e}</span>)}
  </span>
);

const Avatar = ({ name }: { name: string }) => <span className="lk-av" aria-hidden="true">{(name.trim()[0] ?? '?').toUpperCase()}</span>;

type JoinStatus = Extract<LinkState, { phase: 'joining' }>['status'] | 'linked' | null;

// No link yet: one button creates an invite, the field below joins someone else's.
function Start({ id, open, status, sas, error, joinCode }: { id: string; open: boolean; status: JoinStatus; sas: string[] | null; error?: string; joinCode: string }) {
  const uid = useId();
  const relaySet = useSetup((s) => s.settings?.linkRelay);
  const [askRelay, setAskRelay] = useState(false);
  const [text, setText] = useState('');
  // Editing the invite hides the failure, which lives in server state until the next try.
  const [cleared, setCleared] = useState(false);
  const field = useRef<HTMLDivElement>(null);
  if (!open && askRelay) setAskRelay(false);
  const failed = status === 'failed' && !cleared;
  const busy = status === 'connecting' || status === 'waiting-approval';
  const locked = busy || status === 'linked';
  const m = INVITE.exec(text);
  const code = m ? m[1].toUpperCase().replace(CHARS, '') : '';
  // After a reload or a session switch the typed invite is gone; the join in progress still shows its code.
  const shown = locked && !text ? pretty(joinCode) : text;

  useEffect(() => {
    if (status !== 'failed') return;
    setCleared(false);
    if (reduced()) return;
    // Each swing eases out on its own; one curve over the whole set would squeeze the shake into its first frames.
    field.current?.animate(
      [0, -6, 5, -3, 2, 0].map((x) => ({ transform: `translateX(${x}px)`, easing: 'ease-out' })),
      { duration: 280 },
    );
  }, [status]);

  const invite = () => (relaySet ? send({ type: 'link-invite', sessionId: id }) : setAskRelay(true));
  const go = () => {
    if (!code || locked) return;
    setCleared(false);
    send({ type: 'link-join', sessionId: id, code, relay: m?.[2] });
  };
  if (askRelay && !relaySet) return <LinkRelayField onSaved={() => (setAskRelay(false), send({ type: 'link-invite', sessionId: id }))} />;
  return (
    <div className="lk-start">
      {!locked && (
        <>
          <button type="button" className="lk-btn go wide" data-first="" onClick={invite}>Invite someone</button>
          <hr className="lk-sep" />
        </>
      )}
      <div className={`lk-paste${shown && !locked ? ' has' : ''}${failed ? ' bad' : ''}`} ref={field}>
        <input
          id={`${uid}-inv`} className={`lk-in${shown ? ' mono' : ''}`} value={shown} placeholder="Paste an invite" aria-label="Invite"
          onChange={(e) => (setText(e.target.value), setCleared(true))} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), go())}
          autoComplete="off" autoCapitalize="off" autoCorrect="off" spellCheck={false} enterKeyHint="go"
          readOnly={locked} aria-invalid={failed} aria-describedby={failed ? `${uid}-err` : undefined}
        />
        {shown && !locked && <button type="button" className="lk-btn go" aria-disabled={!code} onClick={go}>Link</button>}
      </div>
      {failed && <p className="lk-err" id={`${uid}-err`} role="alert">{error || FAIL}</p>}
      {sas && <Emojis sas={sas} className="mid" />}
      {locked && (
        <button type="button" className={`lk-btn go wide ${busy ? 'busy' : 'ok'}`} aria-disabled="true">
          {status === 'linked' ? '✓ Linked' : 'Waiting for approval'}
        </button>
      )}
      {busy && (
        <div className="lk-acts">
          <button type="button" className="lk-btn" data-first="" onClick={() => send({ type: 'link-close', sessionId: id })}>Cancel</button>
        </div>
      )}
    </div>
  );
}

// Remaining time as a filled slice; r 3.5 with a 7px stroke paints a full disc of radius 7.
const Pie = ({ frac }: { frac: number }) => (
  <svg className="lk-pie" width="18" height="18" viewBox="0 0 18 18" aria-hidden="true">
    <circle cx="9" cy="9" r="8" fill="none" stroke="currentColor" strokeWidth="1" opacity=".45" />
    <circle cx="9" cy="9" r="3.5" fill="none" stroke="currentColor" strokeWidth="7" strokeDasharray={`${(Math.max(0, Math.min(1, frac)) * 21.99).toFixed(2)} 22`} transform="rotate(-90 9 9)" />
  </svg>
);

function Invite({ id, invite, ticking }: { id: string; invite: Extract<LinkState, { phase: 'inviting' }>; ticking: boolean }) {
  const relay = useSetup((s) => s.settings?.linkRelay);
  const now = useNow(ticking);
  const [copied, flip] = useFlip();
  // The invite's lifetime, rounded up to the minute, taken when its code first shows.
  const [span, setSpan] = useState({ code: '', total: 1 });
  if (span.code !== invite.code) setSpan({ code: invite.code, total: Math.max(60_000, Math.ceil((invite.expiresAt - now) / 60_000) * 60_000) });
  const left = Math.max(0, invite.expiresAt - now);
  const expired = left <= 0;
  const code = pretty(invite.code);
  const full = invite.relay ? `${code} ${invite.relay}` : code;
  const newInvite = () => send({ type: 'link-invite', sessionId: id });
  if (!relay && expired) return <LinkRelayField onSaved={newInvite} />;
  return (
    <div className="lk-inv">
      <div className={`lk-big${expired ? ' none' : ''}`}>
        <span className="mono" aria-label={expired ? 'No code' : `Code ${code.split('').join(' ')}`}>{expired ? '···-···' : code}</span>
        {!expired && <Pie frac={left / span.total} />}
      </div>
      {!expired && invite.relay && <p className="lk-full mono" title={full}>{full}</p>}
      {expired ? (
        <button type="button" className="lk-btn go wide" data-first="" onClick={newInvite}>New code</button>
      ) : (
        <button type="button" className={`lk-btn go wide${copied ? ' ok' : ''}`} data-first="" onClick={() => navigator.clipboard?.writeText(full).then(flip)}>
          {copied ? 'Copied' : 'Copy invite'}
        </button>
      )}
      <div className="lk-row">
        <span className="num">{expired ? 'Expired' : mmss(left)}</span>
        <button type="button" className="lk-btn" onClick={(e) => (send({ type: 'link-close', sessionId: id }), closePop(e.currentTarget))}>Cancel</button>
      </div>
    </div>
  );
}

function Request({ id, request }: { id: string; request: { name: string; sas: string[] } }) {
  return (
    <div className="lk-reqv">
      <div className="lk-who"><Avatar name={request.name} /><b>{request.name}</b></div>
      <Emojis sas={request.sas} />
      <div className="lk-two">
        <button type="button" className="lk-btn" data-first="" onClick={() => send({ type: 'link-answer', sessionId: id, accept: false })}>Decline</button>
        <button type="button" className="lk-btn go" onClick={() => send({ type: 'link-answer', sessionId: id, accept: true })}>Accept</button>
      </div>
    </div>
  );
}

const STATE: Record<LinkPeer['state'], string> = { working: 'Working', waiting: 'Waiting', idle: 'Idle', offline: 'Offline' };
const FILES_SHOWN = 4;

function tagsOf(it: LinkFeedItem, name: string): [label: string, cls: string][] {
  if (it.author === 'app') return [];
  const peer = it.from === 'peer';
  const kind: [string, string] | null = it.kind === 'waiting' ? [peer ? 'Waiting on you' : `Waiting on ${name}`, 'wait'] : it.kind === 'tests' ? ['Tests', 'tests'] : null;
  // Their agent's waiting and test lines speak for themselves, as in the approved mockup.
  if (peer && kind) return [kind];
  const who: [string, string] = peer ? [it.author === 'agent' ? `${name}'s agent` : name, 'peer'] : [it.author === 'agent' ? 'Your agent' : 'You', 'me'];
  return kind ? [who, kind] : [who];
}

// A received secret while it lasts: copy, show, or write it to a .env file. Sent and expired ones show the name only.
function Secret({ id, it, now, cwd }: { id: string; it: LinkFeedItem; now: number; cwd: string }) {
  const [shown, setShown] = useState(false);
  const [path, setPath] = useState<string | null>(null);
  const [copied, flipCopied] = useFlip();
  const name = it.name || 'Secret';
  const left = (it.expiresAt ?? 0) - now;
  if (!isLiveLinkSecret(it, now)) {
    return <span className={`lk-secn${it.from === 'peer' ? ' gone' : ''}`}><LockIcon /><span className="mono">{name}</span></span>;
  }
  const save = (e: FormEvent) => {
    e.preventDefault();
    const p = path?.trim();
    if (!p || !isLiveLinkSecret(it, Date.now())) return;
    // The server answers with a notice, written or not.
    send({ type: 'link-env', sessionId: id, itemId: it.id, path: p });
    setPath(null);
  };
  return (
    <div className="lk-sec">
      <div className="lk-sec-h"><LockIcon /><span className="mono nm" title={name}>{name}</span><span className="num t">{mmss(left)}</span></div>
      <div className={`lk-sec-v mono${shown ? ' shown' : ''}`}>{shown ? it.text : mask(it.text)}</div>
      {path === null ? (
        <div className="lk-sec-a">
          <button type="button" className={`lk-btn go cp${copied ? ' ok' : ''}`} onClick={() => {
            if (isLiveLinkSecret(it, Date.now())) void navigator.clipboard?.writeText(it.text).then(flipCopied);
          }}>{copied ? 'Copied' : 'Copy'}</button>
          <button type="button" className="lk-btn" aria-pressed={shown} onClick={() => {
            if (isLiveLinkSecret(it, Date.now())) setShown(!shown);
          }}>{shown ? 'Hide' : 'Show'}</button>
          <button type="button" className="lk-btn" onClick={() => {
            if (isLiveLinkSecret(it, Date.now())) setPath(cwd ? `${cwd.replace(/\/+$/, '')}/.env` : '.env');
          }}>Add to .env</button>
        </div>
      ) : (
        <form className="lk-env" onSubmit={save}>
          <input
            className="lk-in mono" value={path} onChange={(e) => setPath(e.target.value)} aria-label=".env file" autoFocus autoComplete="off" spellCheck={false}
            onKeyDown={(e) => e.key === 'Escape' && (e.preventDefault(), setPath(null))}
          />
          <button type="submit" className="lk-btn go" aria-disabled={!path.trim()}>Save</button>
          <button type="button" className="lk-btn" onClick={() => setPath(null)}>Cancel</button>
        </form>
      )}
    </div>
  );
}

function Linked({ id, link, open, cwd }: { id: string; link: Extract<LinkState, { phase: 'linked' }>; open: boolean; cwd: string }) {
  const { peer, feed, sas } = link;
  const uid = useId();
  const [note, setNote] = useState('');
  const [sentTo, setSentTo] = useState<ReadonlySet<string>>(EMPTY);
  // link-seen clears the unseen flag right away, so notes unseen while the view is open keep their wash until it closes.
  const [wash, setWash] = useState<ReadonlySet<string>>(EMPTY);
  const fresh = open ? feed.filter((f) => isUnread(f) && !wash.has(f.id)) : [];
  if (!open && wash.size) setWash(EMPTY);
  else if (fresh.length) setWash(new Set([...wash, ...fresh.map((f) => f.id)]));
  const [lock, setLock] = useState(false);
  const [sname, setSname] = useState('');
  const [sval, setSval] = useState('');
  // A typed secret never lingers in a closed popover.
  if (!open && (lock || sname || sval)) {
    setLock(false);
    setSname('');
    setSval('');
  }
  const refocus = useRef(false);
  const nameRef = useRef<HTMLInputElement>(null);
  const valRef = useRef<HTMLInputElement>(null);
  const noteRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!refocus.current) return;
    refocus.current = false;
    (lock ? nameRef : noteRef).current?.focus({ preventScroll: true });
  }, [lock]);
  // The switch moves on click; the server's next state replaces the guess.
  const [wakeWant, setWakeWant] = useState<boolean | null>(null);
  const [wakeSeen, setWakeSeen] = useState(link.wake);
  if (wakeSeen !== link.wake) {
    setWakeSeen(link.wake);
    setWakeWant(null);
  }
  const wake = wakeWant ?? !!link.wake;
  const now = useNow(open && feed.some(hasSecretValue));
  const off = peer.state === 'offline';
  const overlap = new Set(peer.overlap);
  const files = peer.sameRepo ? [...peer.overlap, ...peer.files.filter((f) => !overlap.has(f))] : [];
  const held = feed.filter((f) => f.held && f.kind !== 'secret' && !sentTo.has(f.id));

  const flipLock = (on: boolean) => {
    refocus.current = true;
    setLock(on);
  };
  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key !== 'Enter' || e.nativeEvent.isComposing) return;
    e.preventDefault();
    const text = note.trim();
    if (!text || text.length > CONTENT_MAX) return;
    send({ type: 'link-note', sessionId: id, text });
    setNote('');
  };
  const okSecret = sname.length <= SECRET_NAME_MAX && SECRET_NAME.test(sname) && !!sval.trim() && sval.length <= CONTENT_MAX;
  const sendSecret = () => {
    if (!okSecret) return;
    send({ type: 'link-secret', sessionId: id, name: sname, value: sval });
    setSname('');
    setSval('');
    flipLock(false);
  };
  // Keep the confirmation when the next server snapshot clears the held flag.
  const forward = (itemId: string) => {
    if (!send({ type: 'link-forward', sessionId: id, itemId })) return;
    setSentTo((s) => new Set(feed.filter((f) => s.has(f.id) || f.id === itemId).map((f) => f.id)));
  };
  const forwardAll = () => held.forEach((item) => forward(item.id));
  const flipWake = () => {
    setWakeWant(!wake);
    send({ type: 'link-wake', sessionId: id, on: !wake });
  };
  return (
    <>
      <div className={`lk-peer${off ? ' off' : ''}`}>
        <div className="lk-who">
          <Avatar name={peer.name} /><b>{peer.name}</b>
          <span className={`lk-st ${peer.state}`}><i aria-hidden="true"></i>{STATE[peer.state]}</span>
        </div>
        <div className="lk-title"><span>{peer.title}</span>{peer.sameRepo && <em className="lk-tag repo">same repo</em>}</div>
        {off ? <p className="lk-line">Last seen {clock(peer.lastSeen)}</p> : peer.line && <p className="lk-line">{peer.line}</p>}
        {peer.sameRepo && (peer.branch || files.length > 0) && (
          <div className="lk-repo mono">
            {peer.branch && <span className="lk-br">{peer.branch}</span>}
            {files.slice(0, FILES_SHOWN).map((f) => (
              <span key={f} className={overlap.has(f) ? 'ov' : undefined} title={f}>{f}{overlap.has(f) && ' · you too'}</span>
            ))}
            {files.length > FILES_SHOWN && <span className="more">+{files.length - FILES_SHOWN} more</span>}
          </div>
        )}
      </div>
      {feed.length > 0 && (
        <ul className={`lk-feed${off ? ' off' : ''}`} aria-label={`Activity with ${peer.name}`}>
          {feed.map((it) => {
            const card = isLiveLinkSecret(it, now);
            return (
              <li key={it.id} className={it.author === 'app' ? 'app' : wash.has(it.id) ? 'new' : undefined}>
                <time className="num" dateTime={new Date(it.at).toISOString()}>{clock(it.at)}</time>
                <div className="lk-msg">
                  {!card && tagsOf(it, peer.name).map(([l, c]) => <em key={c} className={`lk-tag ${c}`}>{l}</em>)}
                  {it.kind === 'secret' ? <Secret id={id} it={it} now={now} cwd={cwd} /> : <span className="tx">{it.text}</span>}
                  {sentTo.has(it.id) ? (
                    <span className="lk-fwd done">Sent to your agent</span>
                  ) : (
                    it.held && it.kind !== 'secret' && <span className="lk-fwds">
                      <button type="button" className="lk-btn lk-fwd" onClick={() => forward(it.id)}>Send to my agent</button>
                      {held.length > 1 && held[0] === it && (
                        <button type="button" className="lk-btn lk-fwd" aria-label={`Send all ${held.length} to my agent`} onClick={forwardAll}>Send all</button>
                      )}
                    </span>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}
      <div className="lk-comp">
        <button
          type="button" className="lk-lock" aria-pressed={lock} aria-label="Secret" title={lock ? 'Back to a note' : 'Send a secret'}
          onClick={() => flipLock(!lock)}
        ><LockIcon size={13} /></button>
        {lock ? (
          <input
            ref={nameRef} data-first="" className="lk-in mono lk-name" value={sname} placeholder="NAME" aria-label="Secret name" maxLength={SECRET_NAME_MAX}
            onChange={(e) => setSname(e.target.value.replace(/[^A-Za-z0-9_]/g, '').replace(/^\d+/, ''))} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), valRef.current?.focus())}
            autoComplete="off" autoCapitalize="characters" autoCorrect="off" spellCheck={false} enterKeyHint="next"
          />
        ) : (
          <div className="lk-note">
            <input
              ref={noteRef} data-first="" className="lk-in" value={note} onChange={(e) => setNote(e.target.value)} onKeyDown={onKey} maxLength={CONTENT_MAX}
              placeholder={`Note to ${peer.name}`} aria-label={`Note to ${peer.name}`} autoComplete="off" enterKeyHint="send"
            />
            <kbd aria-hidden="true">Enter</kbd>
          </div>
        )}
      </div>
      {lock && (
        <>
          <input
            ref={valRef} type="password" className="lk-in mono" value={sval} placeholder="Value" aria-label="Secret value" maxLength={CONTENT_MAX}
            onChange={(e) => setSval(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), sendSecret())}
            autoComplete="off" spellCheck={false} enterKeyHint="send" data-1p-ignore="" data-lpignore="true"
          />
          <div className="lk-sendrow">
            <button type="button" className="lk-btn go" aria-disabled={!okSecret} onClick={sendSecret}>Send secret</button>
          </div>
        </>
      )}
      <div className="lk-foot">
        <span className="lk-wake">
          <button id={`${uid}-wake`} type="button" role="switch" className="set-sw" aria-checked={wake} onClick={flipWake}><i></i></button>
          <label htmlFor={`${uid}-wake`}>Wake on notes</label>
        </span>
        <Emojis sas={sas} />
        <button type="button" className="lk-btn" onClick={(e) => (send({ type: 'link-close', sessionId: id }), closePop(e.currentTarget))}>Unlink</button>
      </div>
    </>
  );
}
