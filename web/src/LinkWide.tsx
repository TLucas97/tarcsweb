import { tr } from './i18n.ts';
import { useEffect, useRef, useState } from 'react';
import { send } from './socket.ts';
import { Chat, EnvFlow, LockIcon, clock, isLiveSecret, mmss, openLink, useNow, useSecretCopy, useWide, type LinkedState } from './LinkChat.tsx';
import type { LinkFeedItem } from '../../server/protocol.ts';

const THEIRS_SHOWN = 2;
// Sent secrets carry no expiry; the rail lists the newest few.
const SENT_SHOWN = 3;
const closeWide = () => useWide.setState({ id: null });

// The expanded link chat: the same chat column, with a rail of live secrets and the files both sides touch.
export default function LinkWide({ id, link, cwd }: { id: string; link: LinkedState; cwd: string }) {
  const ref = useRef<HTMLDialogElement>(null);
  const secrets = useWide((w) => w.secrets);
  const rail = useRef<HTMLElement>(null);
  useEffect(() => {
    const d = ref.current!;
    if (!d.open) d.showModal();
    return () => d.close();
  }, []);
  // A heads-up asked for the secrets: bring them to the top of the rail.
  useEffect(() => {
    if (secrets) rail.current?.querySelector('.lk-rsec')?.scrollIntoView({ block: 'start' });
  }, [secrets]);
  const collapse = () => {
    closeWide();
    openLink(id);
  };
  return (
    <dialog
      ref={ref} className="lk-wide" aria-label={tr('Link with {name}', { name: link.peer.name })}
      onCancel={(e) => (e.preventDefault(), closeWide())} onClose={closeWide}
    >
      <div className="lk-main">
        <Chat
          id={id} link={link} open cwd={cwd} wide onCollapse={collapse} onClose={closeWide}
          onUnlink={() => (send({ type: 'link-close', sessionId: id }), closeWide())}
        />
      </div>
      <aside className="lk-rail" ref={rail} aria-label={tr("Link details")}><Rail id={id} link={link} cwd={cwd} /></aside>
    </dialog>
  );
}

function Rail({ id, link, cwd }: { id: string; link: LinkedState; cwd: string }) {
  const { feed, peer } = link;
  const now = useNow(feed.some((f) => f.kind === 'secret' && f.live));
  const [allTheirs, setAllTheirs] = useState(false);
  const live = feed.filter((f) => isLiveSecret(f, now));
  const sent = feed.filter((f) => f.kind === 'secret' && f.from === 'me' && !f.draft).slice(0, SENT_SHOWN);
  const overlap = new Set(peer.overlap);
  const theirs = peer.sameRepo ? peer.files.filter((f) => !overlap.has(f)) : [];
  const shown = allTheirs ? theirs : theirs.slice(0, THEIRS_SHOWN);
  return (
    <>
      {live.length + sent.length > 0 && (
        <section className="lk-rsec">
          <h3>{tr("Live secrets")}</h3>
          {live.map((it) => <RailSecret key={it.id} id={id} it={it} from={peer.name} now={now} cwd={cwd} />)}
          {sent.map((it) => (
            <div key={it.id} className="lk-rs">
              <span className="lk-rs-k" aria-hidden="true"><LockIcon /></span>
              <div className="lk-rs-id"><b className="mono">{it.name}</b><span>{tr('sent · {time}', { time: clock(it.at) })}</span></div>
            </div>
          ))}
        </section>
      )}
      {peer.sameRepo && peer.overlap.length > 0 && (
        <section>
          <h3>{tr('You both changed')} <span className="num">{peer.overlap.length}</span></h3>
          <ul className="lk-files ov">{peer.overlap.map((f) => <li key={f} title={f}><span className="mono">{f}</span></li>)}</ul>
        </section>
      )}
      {theirs.length > 0 && (
        <section>
          <h3>{tr('Their changes')} <span className="num">{theirs.length}</span></h3>
          <ul className="lk-files">{shown.map((f) => <li key={f} title={f}><span className="mono">{f}</span></li>)}</ul>
          {theirs.length > THEIRS_SHOWN && (
            <button type="button" className="lk-more" aria-expanded={allTheirs} onClick={() => setAllTheirs(!allTheirs)}>
              {allTheirs ? tr('Show less') : tr('+{n} more', { n: theirs.length - THEIRS_SHOWN })}
            </button>
          )}
        </section>
      )}
    </>
  );
}

function RailSecret({ id, it, from, now, cwd }: { id: string; it: LinkFeedItem; from: string; now: number; cwd: string }) {
  const [copied, gone, copy] = useSecretCopy(id, it.id);
  const [env, setEnv] = useState(false);
  if (gone) return null;
  return (
    <div className="lk-rs">
      <span className="lk-rs-k" aria-hidden="true"><LockIcon /></span>
      <div className="lk-rs-id"><b className="mono" title={it.name}>{it.name}</b><span className="num">{tr('from {name} · {time} left', { name: from, time: mmss((it.expiresAt ?? 0) - now) })}</span></div>
      {!env && (
        <span className="lk-rs-a">
          <button type="button" className={`lk-btn sm${copied ? ' ok' : ''}`} onClick={() => copy()}>{tr(copied ? 'Copied' : 'Copy')}</button>
          <button type="button" className="lk-btn sm" aria-label={tr('Add {name} to .env', { name: it.name ?? '' })} onClick={() => setEnv(true)}>.env</button>
        </span>
      )}
      {env && <div className="lk-rs-env"><EnvFlow id={id} it={it} cwd={cwd} onDone={() => setEnv(false)} /></div>}
    </div>
  );
}
