import { tr } from '../i18n.ts';
import { useEffect, useRef, useState, type FormEvent, type PointerEvent } from 'react';
import type { BrowserFeedback, BrowserVideo } from '../../../server/protocol.ts';
import { drawEl } from '../board/render.ts';
import type { El, Pt } from '../board/types.ts';
import { Chev, PencilIcon, TrashIcon, XIcon, useEscape } from '../bits.tsx';
import { attachFeedback } from '../SendToChat.tsx';
import { openSession } from '../socket.ts';
import { useStore } from '../store.ts';

// A capture waiting in the dock. marks: the user's drawings, kept between edits. at: a frame's time in its recording.
export type Capture = BrowserFeedback & { marks: El[]; at?: number; comment?: string };
const captureLabel = (c: Capture) => c.at === undefined ? c.name : tr('Frame {time}s', { time: c.at.toFixed(3) });

type Tool = 'stroke' | 'arrow' | 'rect' | 'ellipse' | 'text';
const palette = { ink: '#e23d35', grid: '#fff', accent: '#e23d35' };
const MESSAGE_FILES = 10;

const glyph = (d: string) => () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={d} /></svg>
);
const ArrowIcon = glyph('M3 11 11 3M6 3h5v5');
const RectIcon = glyph('M2.5 3.5h9v7h-9z');
const EllipseIcon = glyph('M7 3.3c2.6 0 4.6 1.6 4.6 3.7S9.6 10.7 7 10.7 2.4 9.1 2.4 7 4.4 3.3 7 3.3z');
const TextIcon = glyph('M3 3.5h8M7 3.5v7.5M5.5 11h3');
const UndoIcon = glyph('M4.5 3 2 5.5 4.5 8M2 5.5h6.3a3 3 0 0 1 0 6H6');
const PlayIcon = glyph('M4.5 2.8v8.4L11 7z');
const PauseIcon = glyph('M5 3v8M9 3v8');
const CheckIcon = glyph('M3.2 7.3 5.8 9.8 10.8 4.2');
const TOOLS: [Tool, string, typeof PencilIcon][] = [
  ['stroke', tr("Draw"), PencilIcon], ['arrow', tr("Arrow"), ArrowIcon], ['rect', tr("Rectangle"), RectIcon], ['ellipse', tr("Ellipse"), EllipseIcon], ['text', tr("Text note"), TextIcon],
];

const load = async (src: string) => {
  const img = new Image();
  img.src = src;
  await img.decode();
  return img;
};

function paint(ctx: CanvasRenderingContext2D, img: HTMLImageElement, marks: El[]) {
  ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
  ctx.drawImage(img, 0, 0);
  for (const el of marks) drawEl(ctx, el, palette);
}

// The capture with its marks drawn in, at the capture's own size.
async function flatten(c: Capture) {
  const img = await load(c.src);
  const cv = document.createElement('canvas');
  cv.width = img.naturalWidth;
  cv.height = img.naturalHeight;
  paint(cv.getContext('2d')!, img, c.marks);
  return cv;
}

const png = (cv: HTMLCanvasElement) => new Promise<Blob>((ok, no) => cv.toBlob((b) => (b ? ok(b) : no(new Error(tr("Could not encode an image")))), 'image/png'));
const safe = (s: string) => s.replace(/[\\/:*?"<>|\u0000-\u001f]+/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 60) || 'Capture';
const notesOf = (c: Capture) => c.marks.flatMap((m) => (m.kind === 'text' && m.text.trim() ? [JSON.stringify(m.text.trim())] : []));

// One image per mark plus one text file, laid out like the desktop client's: the note, then each mark's request and details.
async function attachCaptures(owner: string, captures: Capture[], note: string) {
  if (captures.length + 1 > MESSAGE_FILES) {
    return tr("That makes {n} files and a message takes {limit}. Remove some captures.", { n: captures.length + 1, limit: MESSAGE_FILES });
  }
  const files: File[] = [];
  const text = ['Browser feedback'];
  if (captures.some((c) => c.marks.length)) text.push('Red marks and notes on the images were drawn by the user.');
  if (note.trim()) text.push('', `Note: ${note.trim()}`);
  for (const [i, c] of captures.entries()) {
    const base = safe(c.name);
    let name = `${base}.png`;
    for (let k = 2; files.some((f) => f.name === name); k++) name = `${base} (${k}).png`;
    files.push(new File([await png(await flatten(c))], name, { type: 'image/png' }));
    text.push('', `[${i + 1}] ${name}`);
    if (c.comment?.trim()) text.push(`Requested change: ${c.comment.trim()}`);
    text.push(c.text);
    const notes = notesOf(c);
    if (notes.length) text.push(`Notes written on it: ${notes.join('; ')}`);
  }
  files.push(new File([text.join('\n')], 'Browser feedback.txt', { type: 'text/plain' }));
  return attachFeedback(owner, files);
}

export default function Editor({ item, n, onChange, onClose, onRemove }: { item: Capture; n: number; onChange: (marks: El[]) => void; onClose: () => void; onRemove: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const noteRef = useRef<HTMLInputElement>(null);
  const image = useRef<HTMLImageElement | null>(null);
  const gesture = useRef<{ start: Pt; pts: number[] } | null>(null);
  const elements = item.marks;
  const [draft, setDraft] = useState<El | null>(null);
  const [tool, setTool] = useState<Tool>('stroke');
  const [note, setNote] = useState('');
  const [size, setSize] = useState<{ w: number; h: number } | null>(null);
  const [error, setError] = useState('');
  const [details, setDetails] = useState(false);
  // Esc closes the editor before anything under it and keeps the drawings, like Done.
  useEscape(true, onClose);
  useEffect(() => {
    const back = document.activeElement;
    box.current?.focus({ preventScroll: true });
    return () => {
      if (back instanceof HTMLElement && back.isConnected) back.focus({ preventScroll: true });
    };
  }, []);
  useEffect(() => {
    let live = true;
    load(item.src).then((img) => {
      if (!live) return;
      image.current = img;
      const c = canvas.current!;
      c.width = img.naturalWidth;
      c.height = img.naturalHeight;
      setSize({ w: img.naturalWidth, h: img.naturalHeight });
    }, () => live && setError(tr("Could not load this capture. Capture it again.")));
    return () => {
      live = false;
      image.current = null;
    };
  }, [item.src]);
  useEffect(() => {
    const c = canvas.current;
    if (c && image.current) paint(c.getContext('2d')!, image.current, draft ? [...elements, draft] : elements);
  }, [size, elements, draft]);

  // The image is fitted with object-fit: contain, so the letterbox comes out before scaling to canvas px.
  const point = (e: PointerEvent<HTMLCanvasElement>) => {
    const c = e.currentTarget;
    const r = c.getBoundingClientRect();
    const k = Math.min(r.width / c.width, r.height / c.height);
    return { x: (e.clientX - r.left - (r.width - c.width * k) / 2) / k, y: (e.clientY - r.top - (r.height - c.height * k) / 2) / k };
  };
  const shape = (p: Pt): El => {
    const g = gesture.current!;
    const a = g.start;
    const w = canvas.current!.width;
    const x = Math.min(a.x, p.x), y = Math.min(a.y, p.y), bw = Math.abs(a.x - p.x), bh = Math.abs(a.y - p.y);
    const base = { id: crypto.randomUUID(), z: elements.length, bbox: { x0: x, y0: y, x1: x + bw, y1: y + bh }, color: '#e23d35', size: Math.max(3, w / 400) };
    if (tool === 'stroke') return { ...base, kind: 'stroke', pts: [...g.pts, p.x, p.y] };
    if (tool === 'arrow') return { ...base, kind: 'arrow', x1: a.x, y1: a.y, x2: p.x, y2: p.y };
    if (tool === 'text') return { ...base, kind: 'text', x: a.x, y: a.y, w: 300, h: 40, fontSize: Math.max(20, w / 50), text: note };
    return { ...base, kind: tool, x, y, w: bw, h: bh, r: 0, rot: 0 };
  };

  return (
    <div ref={box} className="brw-fbe" role="dialog" aria-label={tr("Annotate capture {n}", { n })} tabIndex={-1}>
      <div className="brw-play-bar">
        <b title={captureLabel(item)}>{n}. {captureLabel(item)}</b>
        <button type="button" className="brw-lib-btn" title={tr("Remove this capture")} onClick={onRemove}>{tr("Remove")}</button>
        <button type="button" className="set-btn" title={tr("Back to the captures (esc)")} onClick={onClose}>{tr("Done")}</button>
      </div>
      <div className="brw-fbe-tools" role="toolbar" aria-label={tr("Drawing tools")}>
        {TOOLS.map(([t, name, Icon]) => (
          <button type="button" key={t} className="brw-nav" aria-pressed={tool === t} aria-label={name} title={name} onClick={() => setTool(t)}><Icon /></button>
        ))}
        <i aria-hidden="true"></i>
        <button type="button" className="brw-nav" aria-label={tr("Undo")} title={tr("Undo")} disabled={!elements.length} onClick={() => onChange(elements.slice(0, -1))}><UndoIcon /></button>
        <button type="button" className="brw-nav" aria-label={tr("Clear drawings")} title={tr("Clear drawings")} disabled={!elements.length} onClick={() => onChange([])}><TrashIcon /></button>
      </div>
      {tool === 'text' && (
        <div className="brw-url brw-fbe-note">
          <input ref={noteRef} autoFocus value={note} maxLength={1000} aria-label={tr("Note")} placeholder={tr("Type a note, then click where it goes")} onChange={(e) => setNote(e.target.value)} />
        </div>
      )}
      <div className="brw-fbe-canvas">
        <canvas
          ref={canvas} aria-label={tr("Drawing canvas")} style={size ? { maxWidth: size.w * 3, maxHeight: size.h * 3 } : undefined}
          onPointerDown={(e) => {
            if (!size || e.button !== 0 || elements.length >= 200) return;
            if (tool === 'text' && !note.trim()) return void noteRef.current?.focus();
            e.currentTarget.setPointerCapture(e.pointerId);
            const p = point(e);
            gesture.current = { start: p, pts: [p.x, p.y] };
            setDraft(shape(p));
          }}
          onPointerMove={(e) => {
            if (!gesture.current) return;
            const p = point(e);
            if (gesture.current.pts.length < 20000) gesture.current.pts.push(p.x, p.y);
            setDraft(shape(p));
          }}
          onPointerUp={(e) => {
            if (!gesture.current) return;
            const el = shape(point(e));
            onChange([...elements, el]);
            gesture.current = null;
            setDraft(null);
            if (tool === 'text') setNote('');
          }}
          onPointerCancel={() => {
            gesture.current = null;
            setDraft(null);
          }}
        />
        {error && <p role="alert">{error}</p>}
      </div>
      <button type="button" className="brw-fbe-more" aria-expanded={details} onClick={() => setDetails(!details)}><Chev />{tr("Details sent with it")}</button>
      {details && <pre className="brw-fbe-details">{item.text}</pre>}
    </div>
  );
}

// Browsers without field-sizing: the comment grows with its text, up to the CSS max-height of 3 lines.
const grow = (el: HTMLTextAreaElement) => {
  if (CSS.supports('field-sizing', 'content')) return;
  el.style.height = 'auto';
  el.style.height = `${el.scrollHeight + 2}px`;
};

type MarksProps = {
  captures: Capture[];
  owner: string | null;
  note: string;
  fresh: string | null;
  onFocused: () => void;
  onNote: (note: string) => void;
  onComment: (id: string, comment: string) => void;
  onEdit: (id: string) => void;
  onRemove: (id: string) => void;
  onOwner: (id: string) => void;
  onAttached: () => void;
};

// The dock's numbered marks, the note and Send. They go to the composer of the session that owns them; switching
// sessions shows it and never moves them.
export function Marks({ captures, owner, note, fresh, onFocused, onNote, onComment, onEdit, onRemove, onOwner, onAttached }: MarksProps) {
  const current = useStore((s) => s.current);
  // Captures taken with no session open follow the one shown.
  const target = owner ?? current;
  const targetName = useStore((s) => (target ? s.roster.find((r) => r.id === target)?.name ?? null : null));
  const currentName = useStore((s) => s.roster.find((r) => r.id === s.current)?.name ?? tr("another session"));
  const noteRef = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const gone = !!target && targetName === null;
  const away = !!current && target !== current;
  const why = !target ? tr("Open a session to attach these") : gone ? tr("Its session is closed") : away ? tr("Open {name} to attach these", { name: targetName! }) : '';

  const attach = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || why) return;
    setBusy(true);
    setError('');
    try {
      const failed = await attachCaptures(target!, captures, note);
      if (failed) setError(failed);
      else onAttached();
    } catch (e) {
      setError(e instanceof Error ? e.message : tr("Could not attach the captures"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="brw-marks" role="group" aria-label={tr("Captures")}>
      <ol className="brw-mk-list">
        {captures.map((c, i) => (
          <li key={c.id} className="brw-mk">
            <i className="brw-mk-n" aria-hidden="true">{i + 1}</i>
            <button
              type="button" className={`brw-mk-thumb${c.marks.length ? ' marked' : ''}`} aria-label={tr("Annotate capture {n}", { n: i + 1 })}
              title={tr("Annotate capture")} onClick={() => onEdit(c.id)}
            >
              <img src={c.src} alt="" decoding="async" />
            </button>
            <div className="brw-mk-body">
              <textarea
                value={c.comment ?? ''} placeholder={tr("What should change here?")} aria-label={tr("What should change here?")}
                rows={1} maxLength={2000} spellCheck autoComplete="off" enterKeyHint="next"
                // Focused once on arrival; a remount (the frames view) leaves focus alone.
                ref={c.id === fresh ? (el) => {
                  if (!el) return;
                  el.focus();
                  onFocused();
                } : undefined}
                onChange={(e) => {
                  onComment(c.id, e.target.value);
                  grow(e.currentTarget);
                }}
                onKeyDown={(e) => {
                  // The app's shortcuts stay out of typing; Enter moves to the next field, Shift+Enter is a new line.
                  e.stopPropagation();
                  if (e.key === 'Escape') e.currentTarget.blur();
                  if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                    e.preventDefault();
                    const fields = [...e.currentTarget.closest('.brw-marks')!.querySelectorAll<HTMLElement>('textarea, .brw-mk-send input')];
                    fields[fields.indexOf(e.currentTarget) + 1]?.focus();
                  }
                }}
              />
              <small title={captureLabel(c)}>{captureLabel(c)}</small>
            </div>
            <button type="button" className="brw-x" aria-label={tr("Remove capture {n}", { n: i + 1 })} title={tr("Remove capture")} onClick={() => onRemove(c.id)}><XIcon /></button>
          </li>
        ))}
      </ol>
      {(away || gone) && current && (
        <div className="brw-fbt-away" role="status">
          <span title={currentName}>{gone ? tr("That session is closed.") : tr("You're viewing {name}.", { name: currentName })}</span>
          {!gone && target && <button type="button" className="brw-lib-btn" title={tr("Open {name}", { name: targetName! })} onClick={() => openSession(target)}>{tr("Switch back")}</button>}
          <button type="button" className="brw-lib-btn" title={tr("Attach these to {name} instead", { name: currentName })} onClick={() => onOwner(current)}>{tr("Move here")}</button>
        </div>
      )}
      <form className="brw-mk-send" onSubmit={attach}>
        <input
          ref={noteRef} value={note} placeholder={tr("Anything else for the agent?")} aria-label={tr("Anything else for the agent?")}
          maxLength={4000} spellCheck autoComplete="off" enterKeyHint="send"
          onChange={(e) => onNote(e.target.value)}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === 'Escape') e.currentTarget.blur();
          }}
        />
        <button type="submit" className="brw-send" disabled={busy || !!why} title={why || tr("Add to {name}'s message", { name: targetName! })}>
          {tr(busy ? "Attaching…" : "Send")}
        </button>
      </form>
      {error && <p className="brw-mk-err" role="alert">{error}</p>}
    </div>
  );
}

type FramesProps = { video: BrowserVideo; picked: Capture[]; full: boolean; onAdd: (c: Capture) => void; onRemove: (id: string) => void };

// Previews decode the saved video's timeline, not screencast arrival indexes; only 12 small ones are kept.
export function Frames({ video, picked, full, onAdd, onRemove }: FramesProps) {
  const ref = useRef<HTMLVideoElement>(null);
  const [previews, setPreviews] = useState<{ src: string; time: number }[]>([]);
  const [status, setStatus] = useState(tr("Loading frames…"));
  const [time, setTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    const v = document.createElement('video');
    v.muted = true;
    v.preload = 'auto';
    let live = true;
    let index = 0;
    const c = document.createElement('canvas');
    const next = () => { v.currentTime = Math.min(Math.max(0, v.duration - 0.05), (++index / 12) * v.duration); };
    v.onloadeddata = () => { if (index === 0) next(); };
    v.onseeked = () => {
      if (!live) return;
      c.width = 180; c.height = Math.max(1, Math.round(180 * v.videoHeight / v.videoWidth));
      c.getContext('2d')!.drawImage(v, 0, 0, c.width, c.height);
      const frame = { src: c.toDataURL('image/jpeg', 0.7), time: v.currentTime };
      setPreviews((f) => [...f, frame]);
      if (index < 12) next(); else setStatus('');
    };
    v.onerror = () => setStatus(tr("Could not load recording frames"));
    v.src = video.src;
    return () => { live = false; v.onloadeddata = v.onseeked = v.onerror = null; v.removeAttribute('src'); v.load(); };
  }, [video.src]);
  // Metadata can load before the player mounts, and React then drops its loadedmetadata event.
  useEffect(() => {
    const v = ref.current;
    if (v && v.readyState >= 1) setDuration(v.duration);
  }, []);

  const idAt = (t: number) => `${video.path}@${t.toFixed(3)}`;
  const has = (t: number) => picked.some((c) => c.id === idAt(t));
  const toggle = async (t: number) => {
    if (has(t)) return onRemove(idAt(t));
    if (full) return setStatus(tr("The tray is full. Attach or remove captures first."));
    const v = ref.current!;
    const ac = new AbortController();
    setBusy(true);
    v.pause();
    try {
      if (Math.abs(v.currentTime - t) > 1e-3 || v.seeking || v.readyState < 2) {
        v.currentTime = t;
        await new Promise((ok, no) => {
          v.addEventListener('seeked', ok, { signal: ac.signal });
          v.addEventListener('error', no, { signal: ac.signal });
        });
      }
      const c = document.createElement('canvas');
      c.width = v.videoWidth;
      c.height = v.videoHeight;
      c.getContext('2d')!.drawImage(v, 0, 0);
      const stamp = t.toFixed(3);
      onAdd({ id: idAt(t), src: c.toDataURL('image/png'), name: `Frame ${stamp}s`, marks: [], at: t,
        text: `Frame at ${stamp} s of the recording ${video.title ? `"${video.title}" ` : ''}(${video.path})` });
    } catch {
      setStatus(tr("Could not read this frame"));
    } finally {
      ac.abort();
      setBusy(false);
    }
  };
  const on = has(time);

  return (
    <div className="brw-frames">
      <div className="brw-frames-view">
        <video
          ref={ref} src={video.src} muted playsInline preload="auto"
          onLoadedMetadata={(e) => setDuration(e.currentTarget.duration)} onTimeUpdate={(e) => setTime(e.currentTarget.currentTime)}
          onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)} onError={() => setStatus(tr("Could not decode this recording"))}
        />
      </div>
      <div className="brw-frames-bar">
        <button type="button" className="brw-nav" aria-label={tr(playing ? "Pause" : "Play")} title={tr(playing ? "Pause" : "Play")} onClick={() => (playing ? ref.current!.pause() : void ref.current!.play())}>
          {playing ? <PauseIcon /> : <PlayIcon />}
        </button>
        <div className="hpl-bar">
          <i style={{ transform: `scaleX(${duration ? time / duration : 0})` }}></i>
          <input
            type="range" min={0} max={duration || 0} step="any" value={time} aria-label={tr("Position")} aria-valuetext={`${time.toFixed(3)} seconds`}
            onChange={(e) => {
              const v = ref.current!;
              v.pause();
              v.currentTime = Number(e.currentTarget.value);
              setTime(v.currentTime);
            }}
          />
        </div>
        <time>{time.toFixed(3)}s</time>
        <button type="button" className="brw-lib-btn" aria-pressed={on} disabled={busy} onClick={() => toggle(time)}>{tr(on ? "Remove frame" : "Add frame")}</button>
      </div>
      <ol className="brw-frames-grid" aria-label={tr("Frames")}>
        {previews.map((f) => {
          const sel = has(f.time);
          return (
            <li key={f.time}>
              <button
                type="button" className="brw-frame" aria-pressed={sel} aria-label={tr("Frame at {time} seconds", { time: f.time.toFixed(3) })} disabled={busy}
                title={tr(sel ? "Remove this frame from the captures" : "Add this frame to the captures")} onClick={() => toggle(f.time)}
              >
                <img src={f.src} alt="" />
                <span>{f.time.toFixed(3)}s</span>
                {sel && <b aria-hidden="true"><CheckIcon /></b>}
              </button>
            </li>
          );
        })}
      </ol>
      {status && <p className="brw-frames-note" role="status">{status}</p>}
    </div>
  );
}
