import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import { tr } from './i18n.ts';
import { watchNear } from './near.ts';
import { useLite } from './perf.ts';

const AudioPlayer = lazy(() => import('./AudioPlayer.tsx'));

export const audioName = (path: string) => path.split(/[\\/]/).pop() || path;

export function WaveIcon() {
  return (
    <svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true">
      <path d="M2 9v2m4-5v8m4-12v16m4-12v8m4-5v2" />
    </svg>
  );
}

const pauseOnRemove = (el: HTMLAudioElement | null) => () => el?.pause();

export function AudioMedia({ src, path, onComment }: { src: string; path: string; onComment?: () => void }) {
  const root = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);
  const lite = useLite();
  const name = audioName(path);
  useEffect(() => {
    const el = root.current;
    if (near || !el) return;
    return watchNear(el, () => setNear(true), '200px 0px');
  }, [near]);
  const waiting = <div className="am-wait"><WaveIcon /><span>{tr('Loading audio…')}</span></div>;
  return (
    <div ref={root} className="am-media">
      {!near ? waiting : lite ? (
        <audio ref={pauseOnRemove} className="am-basic" src={src} aria-label={name} controls preload="none" />
      ) : (
        <Suspense fallback={waiting}><AudioPlayer key={src} src={src} name={name} onComment={onComment} /></Suspense>
      )}
    </div>
  );
}
