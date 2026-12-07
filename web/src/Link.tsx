import { tr } from './i18n.ts';
import { Suspense, lazy, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { useStore } from './store.ts';
import { send } from './socket.ts';
import { LinkRelayField } from './LinkRelayField.tsx';
import { useSetup } from './setup.ts';
import { ChunkGuard } from './Stale.tsx';
import { Avatar, Chat, Emojis, dropNote, isUnread, mmss, reduced, useAsk, useFlip, useNow, useWide } from './LinkChat.tsx';
import type { LinkState } from '../../server/protocol.ts';

export { openLink } from './LinkChat.tsx';
const LinkWide = lazy(() => import('./LinkWide.tsx'));

export const LinkIcon = ({ size = 12 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M4.9 7.1 7.1 4.9M4.4 5.4 3.1 6.7a1.9 1.9 0 0 0 2.7 2.7l1.3-1.3M7.6 6.6l1.3-1.3a1.9 1.9 0 0 0-2.7-2.7L4.9 3.9" />
  </svg>
);

const FAIL = "This code didn't work. Ask for a new one";
const CHARS = /[^A-Z0-9]/g;
// A bare code, or the full invite line: code, then the relay address.
const INVITE = /^\s*([A-Z0-9]{3}-?[A-Z0-9]{3})(?:\s+(\S+))?\s*$/i;
const W = 340;
// The linked view is a chat: wider, and as tall as the window allows.
const W_LINKED = 440;
const H_LINKED = 820;
// The server may send the code with or without its dash.
const pretty = (raw: string) => {
  const code = raw.toUpperCase().replace(CHARS, '');
  return code.length > 3 ? `${code.slice(0, 3)}-${code.slice(3)}` : code;
};
const closePop = (el: HTMLElement) => el.closest<HTMLElement>('[popover]')?.hidePopover();

function chipOf(link: LinkState | undefined): { cls: string; label: string } {
  if (!link) return { cls: 'idle', label: tr('Link##noun') };
  if (link.phase === 'inviting') return link.request ? { cls: 'req', label: tr('{name} wants to link', { name: link.request.name }) } : { cls: 'wait', label: tr('Waiting for link') };
  if (link.phase === 'joining') return { cls: link.status === 'failed' ? 'idle' : 'wait', label: tr('Link##noun') };
  const st = link.peer.state;
  return { cls: st === 'offline' ? 'off' : st === 'working' ? 'work' : 'on', label: link.peer.name };
}

// The session list's mark for a live link: the peer's state, name and unread notes.
export function RowLink({ id, unread }: { id: string; unread?: number }) {
  const link = useStore((s) => s.links[id]);
  if (link?.phase !== 'linked') return null;
  const chip = chipOf(link);
  return (
    <span className={`lk-tab ${chip.cls}`} title={tr(chip.cls === 'off' ? 'Linked with {name} (offline)' : 'Linked with {name}', { name: chip.label })}>
      <i aria-hidden="true"></i><span>{chip.label}</span>
      {!!unread && <b className="lk-count">{unread}</b>}
    </span>
  );
}

// Title-bar chip for the current session's link, the popover with the start, invite, request and chat views, and the expanded chat.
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
    if (phase !== 'linked' && was === 'linked') {
      pop.current?.hidePopover();
      dropNote(id);
      if (useWide.getState().id === id) useWide.setState({ id: null });
    }
  }, [phase, id]);
  // The expanded chat belongs to this session's chip; switching away closes it.
  useEffect(() => () => {
    if (useWide.getState().id === id) useWide.setState({ id: null });
  }, [id]);
  const wide = useWide((w) => w.id === id);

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

  const linkedView = link?.phase === 'linked' && !hold;
  const place = () => {
    const p = pop.current!;
    const r = btn.current!.getBoundingClientRect();
    const top = r.bottom + 8;
    const w = linkedView ? W_LINKED : W;
    const room = Math.max(160, innerHeight - top - 12);
    p.style.left = Math.max(12, Math.min(r.left + r.width / 2 - w / 2, innerWidth - w - 12)) + 'px';
    p.style.top = top + 'px';
    p.style.maxHeight = room + 'px';
    // A definite height, so a growing composer shrinks the feed instead of the popover.
    p.style.height = linkedView ? Math.min(room, H_LINKED) + 'px' : '';
  };
  // The join's hold ends inside an open popover: the chat takes the wider, taller box.
  useEffect(() => {
    if (!btn.current || !pop.current?.matches(':popover-open')) return;
    const raf = requestAnimationFrame(place);
    return () => cancelAnimationFrame(raf);
  }, [linkedView]);
  const show = () => {
    const p = pop.current!;
    place();
    if (!p.matches(':popover-open')) p.showPopover();
    const first = p.querySelector<HTMLElement>('[data-first]:not([hidden] *)');
    (first?.matches('button, input, textarea') ? first : first?.querySelector('button'))?.focus({ preventScroll: true });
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
  const chip = chipOf(link);
  const joining = link?.phase === 'joining' ? link : null;
  const expand = () => {
    pop.current?.hidePopover();
    useWide.setState({ id });
  };

  return (
    <>
      {(link || asked || open) && (
        <button
          ref={btn} type="button" className={`lk-chip ${chip.cls}`} aria-haspopup="dialog" aria-expanded={open}
          aria-label={[
            tr('Session link: {name}', { name: chip.label }),
            chip.cls === 'off' ? tr('offline') : chip.cls === 'work' ? tr('working') : '',
            unread ? tr(unread > 1 ? '{n} new notes' : '{n} new note', { n: unread }) : '',
          ].filter(Boolean).join(', ')} title={tr("Session link")} onPointerDown={() => (wasOpen.current = !!pop.current?.matches(':popover-open'))} onClick={toggle}
        >
          <i aria-hidden="true"></i><span>{chip.label}</span>
          {unread > 0 && <b className="lk-count" aria-hidden="true">{unread}</b>}
        </button>
      )}
      <div className={`pop lk-pop${linkedView ? ' linked' : ''}`} popover="auto" ref={pop} role="dialog" aria-label={tr("Session link")}>
        {link?.phase === 'linked' && !hold ? (
          <Chat
            id={id} link={link} open={open} cwd={cwd} onExpand={expand}
            onUnlink={() => (send({ type: 'link-close', sessionId: id }), pop.current?.hidePopover())}
          />
        ) : link?.phase === 'inviting' ? (
          link.request ? <Request id={id} request={link.request} /> : <Invite id={id} invite={link} ticking={open} />
        ) : (
          <Start
            id={id} open={open} status={hold ? 'linked' : joining?.status ?? null} error={joining?.error} joinCode={joining?.code ?? ''}
            sas={joining?.sas ?? (hold && link?.phase === 'linked' ? link.sas : null)}
          />
        )}
      </div>
      {wide && link?.phase === 'linked' && (
        <ChunkGuard><Suspense fallback={null}><LinkWide id={id} link={link} cwd={cwd} /></Suspense></ChunkGuard>
      )}
    </>
  );
}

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
          <button type="button" className="lk-btn go wide" data-first="" onClick={invite}>{tr("Invite someone")}</button>
          <hr className="lk-sep" />
        </>
      )}
      <div className={`lk-paste${shown && !locked ? ' has' : ''}${failed ? ' bad' : ''}`} ref={field}>
        <input
          id={`${uid}-inv`} className={`lk-in${shown ? ' mono' : ''}`} value={shown} placeholder={tr("Paste an invite")} aria-label={tr("Invite")}
          onChange={(e) => (setText(e.target.value), setCleared(true))} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), go())}
          autoComplete="off" autoCapitalize="off" autoCorrect="off" spellCheck={false} enterKeyHint="go"
          readOnly={locked} aria-invalid={failed} aria-describedby={failed ? `${uid}-err` : undefined}
        />
        {shown && !locked && <button type="button" className="lk-btn go" aria-disabled={!code} onClick={go}>{tr("Link")}</button>}
      </div>
      {failed && <p className="lk-err" id={`${uid}-err`} role="alert">{error || tr(FAIL)}</p>}
      {sas && <Emojis sas={sas} className="mid" />}
      {locked && (
        <button type="button" className={`lk-btn go wide ${busy ? 'busy' : 'ok'}`} aria-disabled="true">
          {tr(status === 'linked' ? '✓ Linked' : 'Waiting for approval')}
        </button>
      )}
      {busy && (
        <div className="lk-acts">
          <button type="button" className="lk-btn" data-first="" onClick={() => send({ type: 'link-close', sessionId: id })}>{tr("Cancel")}</button>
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
        <span className="mono" aria-label={expired ? tr('No code') : tr('Code {code}', { code: code.split('').join(' ') })}>{expired ? '···-···' : code}</span>
        {!expired && <Pie frac={left / span.total} />}
      </div>
      {!expired && invite.relay && <p className="lk-full mono" title={full}>{full}</p>}
      {expired ? (
        <button type="button" className="lk-btn go wide" data-first="" onClick={newInvite}>{tr("New code")}</button>
      ) : (
        <button type="button" className={`lk-btn go wide${copied ? ' ok' : ''}`} data-first="" onClick={() => navigator.clipboard?.writeText(full).then(flip)}>
          {tr(copied ? 'Copied' : 'Copy invite')}
        </button>
      )}
      <div className="lk-row">
        <span className="num">{expired ? tr('Expired') : mmss(left)}</span>
        <button type="button" className="lk-btn" onClick={(e) => (send({ type: 'link-close', sessionId: id }), closePop(e.currentTarget))}>{tr("Cancel")}</button>
      </div>
    </div>
  );
}

// Accept and Decline name the request they answer; the server ignores an answer to one that is no longer current.
function Request({ id, request }: { id: string; request: { id: string; name: string; sas: string[] } }) {
  const answer = (accept: boolean) => send({ type: 'link-answer', sessionId: id, accept, requestId: request.id });
  return (
    <div className="lk-reqv">
      <div className="lk-who"><Avatar name={request.name} /><b>{request.name}</b></div>
      <Emojis sas={request.sas} />
      <div className="lk-two">
        <button type="button" className="lk-btn" data-first="" onClick={() => answer(false)}>{tr("Decline")}</button>
        <button type="button" className="lk-btn go" onClick={() => answer(true)}>{tr("Accept")}</button>
      </div>
    </div>
  );
}
