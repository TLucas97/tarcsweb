import { useEffect, useRef, useState, type PointerEvent } from 'react';
import type { ReviewAnchor } from '../../server/protocol.ts';
import { tr } from './i18n.ts';
import { attachText } from './SendToChat.tsx';
import { onTheme } from './theme.ts';
import { tip } from './Tip.ts';

const footIcon = (d: string) => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={d} /></svg>
);
const PLAY_RANGE = footIcon('M2.5 3v10M13.5 3v10M6.5 5.2v5.6L11 8z');
const CLEAR_RANGE = footIcon('M4.5 4.5l7 7M11.5 4.5l-7 7');
const COMMENT_ICON =footIcon('M2.5 3.5h11v7H7l-3 2.5v-2.5H2.5zM8 5.2v3.6M6.2 7h3.6');

const BARS = 160;
const DECODE_RATE = 48_000;
// The bars need no more than this; a low rate keeps a 10 min track near 40 MB of PCM.
const PEAK_RATE = 8_000;
const WAVE_MAX_SECONDS = 600;
const WAVE_MAX_BYTES = 16 * 1024 * 1024;
// known: the rate came from the file's own header, not the fallback.
type AudioInfo = { peaks: Float32Array | null; sampleRate: number; known?: boolean };
type Range = { start: number; end: number };

// Cache metadata and the envelope, and decode one file at a time when cards enter view.
const waves = new Map<string, AudioInfo>();
const WAVES_MAX = 48;
let decodeQueue = Promise.resolve();

function sourceSampleRate(bytes: ArrayBuffer) {
  const header = new DataView(bytes);
  if (header.byteLength >= 12 && header.getUint32(0) === 0x52494646 && header.getUint32(8) === 0x57415645) {
    // RIFF/WAVE pads each chunk to an even byte boundary.
    for (let offset = 12; offset + 8 <= header.byteLength;) {
      const size = header.getUint32(offset + 4, true);
      if (offset + 8 + size > header.byteLength) return;
      if (header.getUint32(offset) === 0x666d7420 && size >= 16) {
        return header.getUint32(offset + 12, true) || undefined;
      }
      offset += 8 + size + (size % 2);
    }
    return;
  }

  let frame = 0;
  if (header.byteLength >= 10 && header.getUint16(0) === 0x4944 && header.getUint8(2) === 0x33) {
    // The ID3v2 length uses seven bits per byte. A v2.4 footer adds ten bytes.
    let size = 0;
    for (let i = 6; i < 10; i++) {
      const byte = header.getUint8(i);
      if (byte & 0x80) return;
      size = (size << 7) | byte;
    }
    frame = 10 + size + (header.getUint8(3) === 4 && (header.getUint8(5) & 0x10) ? 10 : 0);
  }
  if (frame + 4 > header.byteLength) return;
  const bits = header.getUint32(frame);
  const version = (bits >>> 19) & 3;
  const layer = (bits >>> 17) & 3;
  const bitrate = (bits >>> 12) & 15;
  const rate = [44100, 48000, 32000][(bits >>> 10) & 3];
  if (bits >>> 21 !== 0x7ff || version === 1 || layer !== 1 || bitrate === 15 || !rate) return;
  return rate / (version === 3 ? 1 : version === 2 ? 2 : 4);
}

async function decodePeaks(bytes: ArrayBuffer, signal: AbortSignal) {
  const context = new OfflineAudioContext(1, 1, PEAK_RATE);
  const audio = await context.decodeAudioData(bytes);
  signal.throwIfAborted();
  const worker = new Worker(new URL('./audioPeaks.worker.ts', import.meta.url), { type: 'module' });
  const result = Promise.withResolvers<Float32Array>();
  const abort = () => result.reject(signal.reason);
  signal.addEventListener('abort', abort);
  try {
    worker.onmessage = (event: MessageEvent<Float32Array>) => result.resolve(event.data);
    worker.onerror = result.reject;
    const channels = Array.from({ length: audio.numberOfChannels }, (_, channel) => audio.getChannelData(channel));
    worker.postMessage({ channels, bars: BARS }, channels.map((channel) => channel.buffer));
    return await result.promise;
  } finally {
    signal.removeEventListener('abort', abort);
    worker.terminate();
  }
}

function loadWave(src: string, duration: number, signal: AbortSignal) {
  const job = decodeQueue.then(async () => {
    signal.throwIfAborted();
    const cached = waves.get(src);
    if (cached) return cached;
    const response = await fetch(src, { signal });
    if (!response.ok) throw new Error('Audio fetch failed');
    const bytes = await response.arrayBuffer();
    signal.throwIfAborted();
    const read = sourceSampleRate(bytes);
    const sampleRate = read ?? DECODE_RATE;
    const known = read !== undefined;
    let peaks: Float32Array | null = null;
    if (duration <= WAVE_MAX_SECONDS && bytes.byteLength <= WAVE_MAX_BYTES) {
      try {
        peaks = await decodePeaks(bytes, signal);
      } catch {
        signal.throwIfAborted();
        return { peaks: null, sampleRate, known };
      }
    }
    const wave = { peaks, sampleRate, known };
    waves.set(src, wave);
    if (waves.size > WAVES_MAX) waves.delete(waves.keys().next().value!);
    return wave;
  });
  decodeQueue = job.then(() => {}, () => {});
  return job;
}

function timeLabel(seconds: number) {
  const cents = Math.max(0, Math.round(seconds * 100));
  const part = (value: number) => String(value).padStart(2, '0');
  return `${Math.floor(cents / 6000)}:${part(Math.floor(cents / 100) % 60)}.${part(cents % 100)}`;
}

function applyRange(el: HTMLAudioElement, start: number, end: number, loop: boolean) {
  if (el.paused || el.currentTime < end) return;
  if (loop) el.currentTime = start;
  else {
    el.pause();
    el.currentTime = end;
  }
}

// onAnchor: a review takes the range anchor instead of the composer; null hides the comment button.
// marks: ranges already commented, in seconds, drawn on the wave with their number.
export default function AudioPlayer({ src, name, onComment, onAnchor, marks }: {
  src: string; name: string; onComment?: () => void;
  onAnchor?: ((anchor: ReviewAnchor, label: string) => void) | null; marks?: { key: string; start: number; end: number; n: number }[];
}) {
  const audio = useRef<HTMLAudioElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const seekInput = useRef<HTMLInputElement>(null);
  const playhead = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; left: number; width: number; time: number } | null>(null);
  const [info, setInfo] = useState<AudioInfo | null>(null);
  const [failed, setFailed] = useState(false);
  const [total, setTotal] = useState(0);
  const [time, setTime] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [loop, setLoop] = useState(false);
  const [range, setRange] = useState<Range | null>(null);
  const [commentFailed, setCommentFailed] = useState(false);

  useEffect(() => {
    const el = audio.current;
    if (!el) return;
    const syncDuration = () => setTotal(Number.isFinite(el.duration) ? el.duration : 0);
    el.addEventListener('durationchange', syncDuration);
    syncDuration();
    return () => {
      el.removeEventListener('durationchange', syncDuration);
      el.pause();
    };
  }, [src]);

  useEffect(() => {
    if (!total) return;
    const abort = new AbortController();
    void loadWave(src, total, abort.signal).then(
      (next) => { if (!abort.signal.aborted) setInfo(next); },
      () => { if (!abort.signal.aborted) setInfo({ peaks: null, sampleRate: DECODE_RATE }); },
    );
    return () => abort.abort();
  }, [src, total]);

  const peaks = info?.peaks;
  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext('2d');
    if (!el || !ctx || !peaks) return;
    const draw = () => {
      ctx.clearRect(0, 0, el.width, el.height);
      ctx.fillStyle = getComputedStyle(el).getPropertyValue('--muted').trim();
      peaks.forEach((peak, i) => {
        const height = Math.max(3, Math.min(1, peak) * (el.height - 8));
        ctx.fillRect(i * 4 + 1, (el.height - height) / 2, 2, height);
      });
    };
    draw();
    return onTheme(draw);
  }, [peaks]);

  const rangeStart = range?.start ?? 0;
  const rangeEnd = range?.end ?? total;
  const sampleRate = info?.sampleRate ?? DECODE_RATE;
  const startSample = Math.round(rangeStart * sampleRate);
  const endSample = Math.round(rangeEnd * sampleRate);
  // A review anchor counts real samples, so it waits for a rate read from the file; the composer note does not need one.
  const canComment = !!range && !!info && startSample < endSample && (!onAnchor || !!info.known);
  const playLabel = tr(playing ? 'Pause' : 'Play');
  const loopLabel = tr(loop ? 'Stop looping' : 'Loop range');

  useEffect(() => {
    const el = audio.current;
    if (!el || !playing || !total) return;
    let frame = 0;
    const tick = () => {
      if (range) applyRange(el, rangeStart, rangeEnd, loop);
      const fraction = Math.min(1, el.currentTime / total);
      if (playhead.current) playhead.current.style.transform = `translateX(${100 * fraction}%)`;
      if (!el.paused) frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [playing, loop, range, rangeStart, rangeEnd, total]);

  const seek = (next: number) => {
    const el = audio.current;
    if (!el) return;
    el.currentTime = Math.min(total, next);
    setTime(el.currentTime);
  };
  const play = (el: HTMLAudioElement) => {
    void el.play().catch((error: DOMException) => {
      if (error.name !== 'AbortError') setFailed(true);
    });
  };
  const toggle = () => {
    const el = audio.current;
    if (!el) return;
    if (!el.paused) return el.pause();
    if (range) seek(rangeStart);
    play(el);
  };
  const playRange = (repeat: boolean) => {
    const el = audio.current;
    if (!el || !range) return;
    setLoop(repeat);
    seek(rangeStart);
    play(el);
  };
  const clearRange = () => {
    if (range) audio.current?.pause();
    setRange(null);
    setLoop(false);
    setCommentFailed(false);
  };
  const timeAt = (x: number, left: number, width: number) =>
    Math.min(1, Math.max(0, (x - left) / width)) * total;
  const down = (e: PointerEvent<HTMLDivElement>) => {
    if (!total || failed || !e.isPrimary || e.button !== 0) return;
    const { left, width } = e.currentTarget.getBoundingClientRect();
    drag.current = { x: e.clientX, left, width, time: timeAt(e.clientX, left, width) };
    audio.current?.pause();
    clearRange();
    e.currentTarget.setPointerCapture(e.pointerId);
    seekInput.current?.focus({ preventScroll: true });
  };
  const move = (e: PointerEvent<HTMLDivElement>) => {
    const from = drag.current;
    if (!from || !e.isPrimary) return;
    const to = timeAt(e.clientX, from.left, from.width);
    setRange(Math.abs(e.clientX - from.x) >= 3 && to !== from.time
      ? { start: Math.min(from.time, to), end: Math.max(from.time, to) } : null);
  };
  const up = (e: PointerEvent<HTMLDivElement>) => {
    const from = drag.current;
    if (!from || !e.isPrimary) return;
    move(e);
    drag.current = null;
    seek(Math.min(from.time, timeAt(e.clientX, from.left, from.width)));
  };

  const addComment = () => {
    if (!canComment) return;
    const anchor: ReviewAnchor = { kind: 'range', startSample, endSample, sampleRate };
    const note = `${name} · ${timeLabel(rangeStart)}–${timeLabel(rangeEnd)}`;
    if (onAnchor) {
      onAnchor(anchor, note);
      return clearRange();
    }
    const added = attachText(`${note}\nanchors: ${JSON.stringify([anchor])}`, note);
    setCommentFailed(!added);
    if (added) onComment?.();
  };

  return (
    <div className="am-player" role="group" aria-label={name}>
      <audio
        ref={audio} src={src} preload="metadata"
        onTimeUpdate={(e) => {
          if (range) applyRange(e.currentTarget, rangeStart, rangeEnd, loop);
          setTime(e.currentTarget.currentTime);
        }}
        onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)}
        onEnded={(e) => {
          setPlaying(false);
          if (loop && range) {
            seek(rangeStart);
            play(e.currentTarget);
          }
        }}
        onError={() => setFailed(true)}
      />
      <div className="am-controls">
        <button type="button" className="vp-ic main" disabled={!total || failed} onClick={toggle} {...tip(playLabel)}>
          {playing ? (
            <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="currentColor"><path d="M4 3h3v10H4zm5 0h3v10H9z" /></svg>
          ) : (
            <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="currentColor"><path d="m5 3 8 5-8 5z" /></svg>
          )}
        </button>
        <span className="am-name" title={name}>{name}</span>
        <span className="am-time mono">{timeLabel(time)} / {timeLabel(total)}</span>
      </div>
      <div
        className="am-wave" data-ready={total > 0 && !failed}
        onPointerDown={down} onPointerMove={move} onPointerUp={up}
        onPointerCancel={() => { drag.current = null; setRange(null); }}
        onLostPointerCapture={() => { if (drag.current) { drag.current = null; setRange(null); } }}
      >
        {peaks && <canvas ref={canvas} width={BARS * 4} height={100} aria-hidden="true" />}
        {total > 0 && marks?.map((m) => (
          <span key={m.key} className="am-mark" style={{ left: `${100 * Math.min(1, m.start / total)}%`, width: `${100 * Math.max(0, Math.min(total, m.end) - m.start) / total}%` }}><b>{m.n}</b></span>
        ))}
        {range && <div className="am-range" style={{ left: `${100 * range.start / total}%`, width: `${100 * (range.end - range.start) / total}%` }} />}
        <div className="am-playhead" ref={playhead} style={playing ? undefined : { transform: `translateX(${total ? 100 * Math.min(1, time / total) : 0}%)` }} />
        <input
          type="range" ref={seekInput} min={0} max={total || 1} step="any" value={Math.min(time, total)}
          disabled={!total || failed} aria-label={tr('Position')} aria-valuetext={timeLabel(time)}
          onChange={(e) => { clearRange(); seek(Number(e.currentTarget.value)); }}
        />
        {(failed || !peaks) && <span className="am-wave-status">{tr(failed ? 'Could not load the audio' : info ? 'Waveform unavailable' : 'Loading waveform…')}</span>}
        <div className="am-wave-status" role="status" style={{ zIndex: 2 }}>
          {commentFailed && <span style={{ background: 'var(--surface)', color: 'var(--red)', padding: '4px 8px', borderRadius: 6 }}>
            {tr('No composer open')}
          </span>}
        </div>
      </div>
      <div className="am-foot" data-selected={!!range && !failed}>
        <button type="button" className="vp-ic am-play-range" disabled={!range || failed} {...tip(tr('Play range'))} onClick={() => playRange(false)}>{PLAY_RANGE}</button>
        <button type="button" className="vp-ic am-loop" disabled={!range || failed} aria-pressed={loop} {...tip(loopLabel)} onClick={() => {
          if (loop) {
            audio.current?.pause();
            setLoop(false);
          } else playRange(true);
        }}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M3 7.5a4 4 0 0 1 4-4h5.5M10.5 1.5l2 2-2 2M13 8.5a4 4 0 0 1-4 4H3.5M5.5 14.5l-2-2 2-2" />
          </svg>
        </button>
        <button type="button" className="vp-ic am-clear" disabled={!range || failed} {...tip(tr('Clear range'))} onClick={clearRange}>{CLEAR_RANGE}</button>
        {onAnchor !== null && <button type="button" className="vp-ic am-comment" disabled={!canComment || failed} {...tip(tr('Comment on range'))} onClick={addComment}>{COMMENT_ICON}</button>}
        <span className="am-selection mono">{timeLabel(rangeStart)}–{timeLabel(rangeEnd)}</span>
      </div>
    </div>
  );
}
