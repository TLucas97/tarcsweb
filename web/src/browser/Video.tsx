import { tr } from '../i18n.ts';
import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react';
import type { BrowserVideo } from '../../../server/protocol.ts';
import { ExpandIcon, tilde } from '../bits.tsx';
import { useSession, useStore } from '../store.ts';
import { send } from '../socket.ts';
import { watchNear } from '../near.ts';
import { CopyImageBtn } from '../CopyImage.tsx';
import { tip } from '../Tip.ts';
import { enterFull, leaveFull } from '../fullscreen.ts';
import type { MediaPage } from '../Gallery.tsx';
import type { Viewing } from '../store.ts';

export const clock = (ms: number) => {
  const s = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
};

// show_image marks videos with kind; the extension covers results from a server without that field.
const VIDEO_PATH = /\.(mp4|webm|mov|m4v)$/i;
export const isVideo = (x: { path: string; kind?: string }) => x.kind === 'video' || VIDEO_PATH.test(x.path);

// Arrow keys jump this far.
const SKIP_S = 5;

// A looping clip stops when the tab hides; one listener for every player.
const looping = new Set<HTMLVideoElement>();
let hideHooked = false;
function watchHidden(v: HTMLVideoElement) {
  looping.add(v);
  if (hideHooked) return;
  hideHooked = true;
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) for (const x of looping) x.pause();
  });
}

const PlayIcon = () => (
  <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true"><path d="M6 3.8v10.4a.6.6 0 0 0 .9.5l8-5.2a.6.6 0 0 0 0-1L6.9 3.3a.6.6 0 0 0-.9.5z" fill="currentColor" /></svg>
);
const PauseIcon = () => (
  <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true"><path d="M5 3.5h2.6v11H5zM10.4 3.5H13v11h-2.6z" fill="currentColor" /></svg>
);
const LoopIcon = () => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M3 7.5a4 4 0 0 1 4-4h5.5M10.5 1.5l2 2-2 2M13 8.5a4 4 0 0 1-4 4H3.5M5.5 14.5l-2-2 2-2" />
  </svg>
);
const OutIcon = () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M8 2h4v4M12 2 6.5 7.5M10 8.5V12H2V4h3.5" />
  </svg>
);

// start: where playback picks up, in seconds (a clip handed over from a card to the viewer).
export type VideoSrc = { src: string; path: string; localPath?: string; poster?: string | null; w?: number; h?: number; ms?: number; start?: number };

// The one video player: show_image clips, the gallery viewer and Browser recordings. Never autoplays; plays with sound.
// head: the card's title row (show_image), which then holds Open outside and full screen; fill: takes its container's box.
// fullRoot: what full screen covers instead of the player, so a viewer's paging and close stay on screen.
export function VideoPlayer({ v, head, fill = false, autoPlay = false, sessionId, onRatio, onFail, fullRoot }: {
  v: VideoSrc; head?: ReactNode; fill?: boolean; autoPlay?: boolean; sessionId?: string | null; onRatio?: (r: number) => void; onFail?: () => void;
  fullRoot?: () => HTMLElement | null;
}) {
  const contextSession = useSession();
  const owner = sessionId === undefined ? contextSession : sessionId;
  const root = useRef<HTMLDivElement>(null);
  const vid = useRef<HTMLVideoElement>(null);
  const [near, setNear] = useState(fill || autoPlay);
  const [playing, setPlaying] = useState(false);
  const [t, setT] = useState(0);
  const [d, setD] = useState((v.ms ?? 0) / 1000);
  const [size, setSize] = useState(v.w && v.h ? { w: v.w, h: v.h } : null);
  const [loop, setLoop] = useState(true);
  const [full, setFull] = useState(false);
  // Native full screen was refused inside a viewer, which already fills the window.
  const [noNative, setNoNative] = useState(false);
  const [bad, setBad] = useState(false);
  const started = useRef(false);

  useEffect(() => {
    const el = root.current;
    if (near || !el) return;
    return watchNear(el, () => setNear(true));
  }, [near]);

  const fullTarget = () => fullRoot?.() ?? root.current;
  useEffect(() => {
    const el = fullTarget();
    if (!el) return;
    const on = () => setFull(document.fullscreenElement === el);
    on();
    el.addEventListener('fullscreenchange', on);
    return () => el.removeEventListener('fullscreenchange', on);
    // The target is fixed for the player's life.
  }, []);

  useEffect(() => {
    const el = vid.current;
    if (!el) return;
    if (playing && loop) watchHidden(el);
    else looping.delete(el);
    return () => void looping.delete(el);
  }, [playing, loop]);

  // While playing, each presented frame moves the bar, so it glides instead of stepping on timeupdate.
  useEffect(() => {
    const el = vid.current;
    if (!playing || !el || !('requestVideoFrameCallback' in el)) return;
    let id = 0;
    const onFrame = (_: number, m: VideoFrameCallbackMetadata) => {
      setT(m.mediaTime);
      id = el.requestVideoFrameCallback(onFrame);
    };
    id = el.requestVideoFrameCallback(onFrame);
    return () => el.cancelVideoFrameCallback(id);
  }, [playing]);

  const readMeta = (el: HTMLVideoElement) => {
    if (Number.isFinite(el.duration)) setD(el.duration);
    if (v.start && !started.current) {
      started.current = true;
      el.currentTime = v.start;
      setT(v.start);
    }
    if (el.videoWidth) {
      setSize({ w: el.videoWidth, h: el.videoHeight });
      onRatio?.(el.videoWidth / el.videoHeight);
    }
  };
  // A cached clip can load its metadata before the player mounts, and React then drops loadedmetadata.
  useEffect(() => {
    const el = vid.current;
    if (near && el && el.readyState >= 1) readMeta(el);
    // Only when the video element appears.
  }, [near]);

  const toggle = () => {
    const el = vid.current;
    if (!el) return setNear(true);
    if (el.paused) void el.play().catch(() => {});
    else el.pause();
  };
  const seek = (s: number) => {
    const el = vid.current;
    if (!el) return;
    el.currentTime = Math.max(0, Math.min(d || el.duration || 0, s));
    setT(el.currentTime);
  };
  // The paused frame at the clip's own size.
  const frameOf = async () => {
    const el = vid.current;
    if (!el?.videoWidth) return null;
    const c = document.createElement('canvas');
    c.width = el.videoWidth;
    c.height = el.videoHeight;
    c.getContext('2d')!.drawImage(el, 0, 0);
    return c.toDataURL('image/png');
  };
  // Refused native full screen: a card hands the clip, at its position, to the in-app viewer.
  const openViewer = () => {
    const el = vid.current;
    const box = root.current?.getBoundingClientRect();
    if (!box) return;
    const start = el?.currentTime ?? t;
    el?.pause();
    const page: MediaPage & Viewing = { src: v.src, full: null, alt: name, ratio, from: box, video: true, path: v.path, localPath: v.localPath, sessionId: owner, start };
    useStore.setState({ viewer: page });
  };
  const goFull = () => {
    const el = fullTarget();
    if (!el) return;
    if (document.fullscreenElement === el) return void leaveFull();
    enterFull(el, () => (fullRoot ? setNoNative(true) : openViewer()));
  };
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return;
    const tag = (e.target as HTMLElement).tagName;
    if ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && tag !== 'INPUT') {
      e.preventDefault();
      // Keeps the viewer from turning the page under a focused player.
      e.stopPropagation();
      seek((vid.current?.currentTime ?? t) + (e.key === 'ArrowRight' ? SKIP_S : -SKIP_S));
    } else if (e.key === ' ' && e.target === e.currentTarget) {
      e.preventDefault();
      toggle();
    }
  };

  const ratio = size ? size.w / size.h : 16 / 9;
  const p = d > 0 ? Math.min(1, t / d) : 0;
  const name = v.path.split('/').pop() || v.path;
  const fullLabel = tr(full ? 'Exit full screen' : 'Full screen');
  const fullButton = !(fullRoot && (noNative || !document.fullscreenEnabled)) && (
    <button type="button" className="vp-ic" {...tip(fullLabel)} onClick={goFull}>
      <ExpandIcon out={full} />
    </button>
  );
  const outsideLabel = tr('Open outside');
  // Without an owning session the server has no folder to allow, so there is nothing to open.
  const outsideButton = owner && (
    <button type="button" className="vp-ic" {...tip(outsideLabel)}
      onClick={() => send({ type: 'open-local', sessionId: owner, path: v.localPath ?? v.path })}>
      <OutIcon />
    </button>
  );

  return (
    <div ref={root} className={`vp${fill ? ' fill' : ''}${full ? ' full' : ''}`} tabIndex={0} role="group" aria-label={name} onKeyDown={onKey}>
      {head && (
        <div className="fh">
          {head}
          <span className="fh-acts keep">
            {outsideButton}
            {fullButton}
          </span>
        </div>
      )}
      <div className="vp-screen" style={fill || full ? undefined : { aspectRatio: `${ratio}` }} onClick={toggle}>
        {bad ? (
          <div className="vmsg bad">{tr('Could not load the video')}</div>
        ) : near ? (
          <video
            ref={vid} src={v.src} poster={v.poster ?? undefined} preload={v.poster ? 'none' : 'metadata'} playsInline loop={loop} autoPlay={autoPlay}
            onLoadedMetadata={(e) => readMeta(e.currentTarget)}
            onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)} onEnded={() => setPlaying(false)}
            onSeeked={(e) => setT(e.currentTarget.currentTime)} onTimeUpdate={(e) => playing || setT(e.currentTarget.currentTime)}
            onError={() => {
              setBad(true);
              onFail?.();
            }}
          />
        ) : (
          v.poster && <img src={v.poster} alt="" loading="lazy" decoding="async" />
        )}
        {!playing && !bad && <span className="vp-badge" aria-hidden="true"><PlayIcon /></span>}
      </div>
      <div className="vp-ctl">
        <button type="button" className={`vp-ic main${playing ? '' : ' play'}`} {...tip(tr(playing ? 'Pause' : 'Play'))} disabled={bad} onClick={toggle}>
          {playing ? <PauseIcon /> : <PlayIcon />}
        </button>
        <span className="vp-time mono">{clock(t * 1000)} / {clock(d * 1000)}</span>
        <div className="vp-bar" style={{ '--p': p } as CSSProperties}>
          <i className="vp-fill" />
          <i className="vp-knob"><b /></i>
          <input
            type="range" min={0} max={d || 1} step="any" value={t} disabled={bad || !d} aria-label={tr('Position')}
            aria-valuetext={tr('{current} of {total}', { current: clock(t * 1000), total: clock(d * 1000) })} onChange={(e) => seek(Number(e.currentTarget.value))}
          />
        </div>
        <button type="button" className="vp-ic" aria-pressed={loop} {...tip(tr('Loop'))} onClick={() => setLoop((x) => !x)}><LoopIcon /></button>
        {!playing && near && !bad && size && <CopyImageBtn src={frameOf} className="vp-ic" />}
        {!head && outsideButton}
        {!head && fullButton}
      </div>
    </div>
  );
}

// A video in a gallery: its first frame, loaded near the viewport, under a play badge.
export function VideoTile({ src, className }: { src: string; className?: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [near, setNear] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (near || !el) return;
    return watchNear(el, () => setNear(true));
  }, [near]);
  return (
    <span ref={ref} className={`vp-tile${className ? ` ${className}` : ''}`}>
      {near && <video src={src.includes('#') ? src : `${src}#t=0.1`} preload="metadata" muted playsInline tabIndex={-1} />}
      <span className="vp-badge"><PlayIcon /></span>
    </span>
  );
}

// show_image with one video: the card frame around the player.
export function VideoCard({ id, v, title, tool }: { id: string; v: VideoSrc; title: string; tool: string }) {
  const home = useStore((s) => s.home);
  return (
    <div className="frame ig pic vcard" data-id={id}>
      <VideoPlayer v={v} head={<><span className="tool mono">{tool}</span><span className="n" title={title}>{title}</span></>} />
      <div className="vp-path mono" title={v.path}>{tilde(v.path, home)}</div>
    </div>
  );
}

// A saved Browser panel recording: its first frame until played, then the shared player.
// fill: it takes its container's box (the panel's player) instead of sizing itself from the video.
export function RecVideo({ v, autoPlay = false, fill = false }: { v: BrowserVideo; autoPlay?: boolean; fill?: boolean }) {
  const home = useStore((s) => s.home);
  const [gone, setGone] = useState(false);
  const path = tilde(v.path, home);
  if (gone) return <span className="limg miss" title={v.path}>{path}{" "}{tr("(deleted)")}</span>;
  return (
    <figure className={`rvid${fill ? ' fill' : ''}`}>
      <VideoPlayer v={v} fill={fill} autoPlay={autoPlay} sessionId={null} onFail={() => setGone(true)} />
      <figcaption className="mono" title={v.path}>{path} · {clock(v.ms)}</figcaption>
    </figure>
  );
}
