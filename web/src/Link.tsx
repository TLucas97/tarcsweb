import { useEffect, useId, useLayoutEffect, useRef, useState, type ChangeEvent, type KeyboardEvent } from 'react';
import { create } from 'zustand';
import { useStore } from './store.ts';
import { openSession, send } from './socket.ts';
import { CopyBtn } from './bits.tsx';
import { LinkRelayField } from './LinkRelayField.tsx';
import { useSetup } from './setup.ts';
import type { LinkFeedItem, LinkPeer, LinkState } from '../../server/protocol.ts';

export const LinkIcon = ({ size = 12 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M4.9 7.1 7.1 4.9M4.4 5.4 3.1 6.7a1.9 1.9 0 0 0 2.7 2.7l1.3-1.3M7.6 6.6l1.3-1.3a1.9 1.9 0 0 0-2.7-2.7L4.9 3.9" />
  </svg>
);

type Tab = 'invite' | 'join';
// The session menu asks the title-bar chip to open its popover; n makes a repeat ask count.
const useAsk = create<{ id: string | null; n: number }>(() => ({ id: null, n: 0 }));

// The menu item: opens the popover on that session, and starts an invite only when it has no link yet.
export function openLink(sessionId: string) {
  const s = useStore.getState();
  if (!s.links[sessionId] && useSetup.getState().settings?.linkRelay) send({ type: 'link-invite', sessionId });
  if (s.current !== sessionId) openSession(sessionId);
  useAsk.setState((a) => ({ id: sessionId, n: a.n + 1 }));
}

const FAIL = "This code didn't work. Ask for a new one";
const CHARS = /[^A-Z0-9]/g;
const W = 340;
const clock = (t: number) => new Date(t).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
// The server may send the code with or without its dash.
const pretty = (raw: string) => {
  const code = raw.toUpperCase().replace(CHARS, '');
  return code.length > 3 ? `${code.slice(0, 3)}-${code.slice(3)}` : code;
};
const reduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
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

function chipOf(link: LinkState | undefined): { cls: string; label: string } {
  if (!link) return { cls: 'idle', label: 'Link' };
  if (link.phase === 'inviting') return link.request ? { cls: 'req', label: '1 request' } : { cls: 'wait', label: 'Waiting for link' };
  if (link.phase === 'joining') return { cls: link.status === 'failed' ? 'idle' : 'wait', label: 'Link' };
  return link.peer.state === 'offline' ? { cls: 'off', label: link.peer.name } : { cls: 'on', label: link.peer.name };
}

// Title-bar chip for the current session's link, and the popover with Invite, Join and the linked view.
export function LinkChip() {
  const id = useStore((s) => s.current) ?? '';
  const link = useStore((s) => s.links[id]);
  const askId = useAsk((a) => a.id);
  const askN = useAsk((a) => a.n);
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [asked, setAsked] = useState(false);
  const [tab, setTab] = useState<Tab>('invite');
  // "✓ Linked" stays on the Join button briefly before the linked view takes over.
  const [hold, setHold] = useState(false);
  const phase = link?.phase;
  const request = link?.phase === 'inviting' ? link.request : null;
  const prev = useRef<{ phase?: string; request: boolean }>({ phase, request: !!request });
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
    const was = prev.current;
    prev.current = { phase, request: !!request };
    if (phase === 'joining') setTab('join');
    if (request && !was.request) setTab('invite');
    // The link ended while its view was open: nothing is left to show.
    if (!phase && was.phase === 'linked') pop.current?.hidePopover();
  }, [phase, request]);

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

  // An ask from the session menu, once this session is the current one.
  useEffect(() => {
    if (!askId || askId !== id) return;
    useAsk.setState({ id: null });
    setTab('invite');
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
  const chip = chipOf(link);
  const linkedView = link?.phase === 'linked' && !hold;

  return (
    <>
      {(link || asked || open) && (
        <button
          ref={btn} type="button" className={`lk-chip ${chip.cls}`} aria-haspopup="dialog" aria-expanded={open}
          aria-label={`Session link: ${chip.label}${chip.cls === 'off' ? ', offline' : ''}`} title="Session link" onPointerDown={() => (wasOpen.current = !!pop.current?.matches(':popover-open'))} onClick={toggle}
        >
          <i aria-hidden="true"></i><span>{chip.label}</span>
        </button>
      )}
      <div className={`pop lk-pop${linkedView ? ' linked' : ''}`} popover="auto" ref={pop} role="dialog" aria-label="Session link">
        {link?.phase === 'linked' && !hold ? (
          <Linked id={id} link={link} />
        ) : (
          <Tabs id={id} link={link} tab={tab} setTab={setTab} open={open} hold={hold} />
        )}
      </div>
    </>
  );
}

function Tabs({ id, link, tab, setTab, open, hold }: { id: string; link: LinkState | undefined; tab: Tab; setTab: (t: Tab) => void; open: boolean; hold: boolean }) {
  const uid = useId();
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    e.preventDefault();
    const next = tab === 'invite' ? 'join' : 'invite';
    setTab(next);
    document.getElementById(`${uid}-${next}`)?.focus();
  };
  const tabBtn = (t: Tab, label: string) => (
    <button
      id={`${uid}-${t}`} type="button" role="tab" aria-selected={tab === t} aria-controls={`${uid}-${t}-p`} tabIndex={tab === t ? 0 : -1}
      onClick={() => setTab(t)}
    >{label}</button>
  );
  const invite = link?.phase === 'inviting' ? link : null;
  const joining = link?.phase === 'joining' ? link : null;
  return (
    <>
      <div className="lk-tabs" role="tablist" aria-label="Link" onKeyDown={onKey}>
        {tabBtn('invite', 'Invite')}
        {tabBtn('join', 'Join')}
      </div>
      <div id={`${uid}-invite-p`} role="tabpanel" aria-labelledby={`${uid}-invite`} hidden={tab !== 'invite'}>
        <Invite id={id} invite={invite} ticking={open && tab === 'invite' && !!invite} />
      </div>
      <div id={`${uid}-join-p`} role="tabpanel" aria-labelledby={`${uid}-join`} hidden={tab !== 'join'}>
        <Join id={id} status={hold ? 'linked' : joining?.status ?? null} sas={joining?.sas ?? (hold && link?.phase === 'linked' ? link.sas : null)} error={joining?.error} joinCode={joining?.code ?? ''} />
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

function Invite({ id, invite, ticking }: { id: string; invite: Extract<LinkState, { phase: 'inviting' }> | null; ticking: boolean }) {
  const relay = useSetup((s) => s.settings?.linkRelay);
  const now = useNow(ticking);
  const left = invite ? Math.max(0, invite.expiresAt - now) : 0;
  const expired = !!invite && left <= 0;
  const secs = Math.ceil(left / 1000);
  const code = invite ? pretty(invite.code) : '';
  const newInvite = () => send({ type: 'link-invite', sessionId: id });
  if (!relay && (!invite || expired)) return <LinkRelayField onSaved={newInvite} />;
  return (
    <div className="lk-inv">
      <div className={`lk-code${invite && !expired ? '' : ' none'}`}>
        <span className="mono" aria-label={invite ? `Code ${code.split('').join(' ')}` : 'No code'}>{invite && !expired ? code : '···-···'}</span>
        {invite && !expired ? (
          <span data-first=""><CopyBtn text={invite.relay ? `${code} ${invite.relay}` : code} what="invite" /></span>
        ) : (
          <button type="button" className="lk-btn" data-first="" onClick={newInvite}>New code</button>
        )}
      </div>
      {invite && (
        <p className="lk-exp">{expired ? 'Expired' : <>Expires in <span className="num">{Math.floor(secs / 60)}:{String(secs % 60).padStart(2, '0')}</span></>}</p>
      )}
      {invite?.request ? (
        <>
          <div className="lk-req">
            <div className="lk-who"><Avatar name={invite.request.name} /><b>{invite.request.name}</b><span>wants to link</span></div>
            <Emojis sas={invite.request.sas} />
          </div>
          <div className="lk-acts">
            <button type="button" className="lk-btn" onClick={() => send({ type: 'link-answer', sessionId: id, accept: false })}>Decline</button>
            <button type="button" className="lk-btn go" onClick={() => send({ type: 'link-answer', sessionId: id, accept: true })}>Accept</button>
          </div>
        </>
      ) : invite ? (
        <div className="lk-acts">
          <button type="button" className="lk-btn" onClick={(e) => (send({ type: 'link-close', sessionId: id }), closePop(e.currentTarget))}>Cancel</button>
        </div>
      ) : null}
    </div>
  );
}

type JoinStatus = Extract<LinkState, { phase: 'joining' }>['status'] | 'linked' | null;

function Join({ id, status, sas, error, joinCode }: { id: string; status: JoinStatus; sas: string[] | null; error?: string; joinCode: string }) {
  const uid = useId();
  const [code, setCode] = useState('');
  const [relay, setRelay] = useState<string>();
  // Editing the code hides the failure, which lives in server state until the next try.
  const [cleared, setCleared] = useState(false);
  const slots = useRef<HTMLDivElement>(null);
  const failed = status === 'failed' && !cleared;
  const busy = status === 'connecting' || status === 'waiting-approval';
  const locked = busy || status === 'linked';
  // After a reload or a session switch the typed code is gone; the join in progress still shows its code.
  const shown = busy && !code ? joinCode.toUpperCase().replace(CHARS, '') : code;

  useEffect(() => {
    if (status !== 'failed') return;
    setCleared(false);
    if (reduced()) return;
    // Each swing eases out on its own; one curve over the whole set would squeeze the shake into its first frames.
    slots.current?.animate(
      [0, -6, 5, -3, 2, 0].map((x) => ({ transform: `translateX(${x}px)`, easing: 'ease-out' })),
      { duration: 280 },
    );
  }, [status]);

  const onChange = (e: ChangeEvent<HTMLInputElement>) => {
    setCode(e.target.value.toUpperCase().replace(CHARS, '').slice(0, 6));
    setRelay(undefined);
    setCleared(true);
  };
  const go = () => {
    if (code.length !== 6 || locked) return;
    setCleared(false);
    send({ type: 'link-join', sessionId: id, code, relay });
  };
  const label = status === 'linked' ? '✓ Linked' : busy ? 'Waiting for approval' : 'Link';
  return (
    <div className="lk-join">
      <div className={`lk-slots${failed ? ' bad' : ''}`} ref={slots}>
        <label className="sr" htmlFor={`${uid}-code`}>Code</label>
        <input
          id={`${uid}-code`} data-first="" value={code} onChange={onChange} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), go())}
          onPaste={(e) => {
            if (locked) return;
            const text = e.clipboardData.getData('text').trim();
            const invite = /^([A-Z0-9]{3}-?[A-Z0-9]{3})\s+(.+)$/is.exec(text);
            e.preventDefault();
            setCode((invite?.[1] ?? text).toUpperCase().replace(CHARS, '').slice(0, 6));
            setRelay(invite?.[2]);
            setCleared(true);
          }}
          onSelect={(e) => e.currentTarget.setSelectionRange(code.length, code.length)}
          autoComplete="off" inputMode="text" autoCapitalize="characters" autoCorrect="off" spellCheck={false} enterKeyHint="go"
          readOnly={locked} aria-invalid={failed} aria-describedby={failed ? `${uid}-err` : undefined}
        />
        {[0, 1, 2, 3, 4, 5].map((i) => (
          <span key={i} className={`slot${i === code.length && !locked ? ' cur' : ''}${i === 3 ? ' gap' : ''}`} aria-hidden="true">{shown[i] ?? ''}</span>
        ))}
      </div>
      {failed && <p className="lk-err" id={`${uid}-err`} role="alert">{error || FAIL}</p>}
      {sas && <Emojis sas={sas} className="mid" />}
      <button
        type="button" className={`lk-btn go wide${busy ? ' busy' : ''}${status === 'linked' ? ' ok' : ''}`} aria-disabled={locked || code.length !== 6}
        onClick={go}
      >{label}</button>
      {busy && (
        <div className="lk-acts">
          <button type="button" className="lk-btn" onClick={() => send({ type: 'link-close', sessionId: id })}>Cancel</button>
        </div>
      )}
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

function Linked({ id, link }: { id: string; link: Extract<LinkState, { phase: 'linked' }> }) {
  const { peer, feed, sas } = link;
  const [note, setNote] = useState('');
  const [sentTo, setSentTo] = useState<ReadonlySet<string>>(() => new Set());
  const off = peer.state === 'offline';
  const overlap = new Set(peer.overlap);
  const files = peer.sameRepo ? [...peer.overlap, ...peer.files.filter((f) => !overlap.has(f))] : [];
  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key !== 'Enter' || e.nativeEvent.isComposing) return;
    e.preventDefault();
    const text = note.trim();
    if (!text) return;
    send({ type: 'link-note', sessionId: id, text });
    setNote('');
  };
  // Keeps only ids still held in the feed, so it never outgrows the feed's 50 items; held itself comes from the item.
  const forward = (itemId: string) => {
    send({ type: 'link-forward', sessionId: id, itemId });
    setSentTo((s) => new Set(feed.filter((f) => f.held && (s.has(f.id) || f.id === itemId)).map((f) => f.id)));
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
          {feed.map((it) => (
            <li key={it.id} className={it.author === 'app' ? 'app' : undefined}>
              <time className="num" dateTime={new Date(it.at).toISOString()}>{clock(it.at)}</time>
              <div className="lk-msg">
                {tagsOf(it, peer.name).map(([l, c]) => <em key={c} className={`lk-tag ${c}`}>{l}</em>)}
                <span className="tx">{it.text}</span>
                {it.held && (sentTo.has(it.id)
                  ? <span className="lk-fwd done">Sent to your agent</span>
                  : <button type="button" className="lk-btn lk-fwd" onClick={() => forward(it.id)}>Send to my agent</button>)}
              </div>
            </li>
          ))}
        </ul>
      )}
      <div className="lk-note">
        <input
          data-first="" value={note} onChange={(e) => setNote(e.target.value)} onKeyDown={onKey} maxLength={2000}
          placeholder={`Note to ${peer.name}`} aria-label={`Note to ${peer.name}`} autoComplete="off" enterKeyHint="send"
        />
        <kbd aria-hidden="true">Enter</kbd>
      </div>
      <div className="lk-foot">
        <Emojis sas={sas} />
        <button type="button" className="lk-btn" onClick={(e) => (send({ type: 'link-close', sessionId: id }), closePop(e.currentTarget))}>Unlink</button>
      </div>
    </>
  );
}
