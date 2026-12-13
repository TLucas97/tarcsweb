import { tr } from './i18n.ts';
import { useEffect, useRef, useState, type MouseEvent } from 'react';
import { Check, CopyIcon } from './bits.tsx';
import { tip } from './Tip.ts';

// Chrome's clipboard takes only PNG, so other formats are redrawn at their own size, transparency kept.
async function pngOf(src: string): Promise<Blob> {
  const r = await fetch(src);
  if (!r.ok) throw new Error(String(r.status));
  const blob = await r.blob();
  if (blob.type === 'image/png') return blob;
  const bmp = await createImageBitmap(blob);
  const c = document.createElement('canvas');
  c.width = bmp.width;
  c.height = bmp.height;
  c.getContext('2d')!.drawImage(bmp, 0, 0);
  bmp.close();
  return new Promise((ok, no) => c.toBlob((b) => (b ? ok(b) : no(new Error('encode'))), 'image/png'));
}

// The blob goes in as a promise, so the click still counts as the user's gesture after the fetch.
export function copyImage(src: string | (() => Promise<string | null>)) {
  const blob = (async () => {
    const url = typeof src === 'string' ? src : await src();
    if (!url) throw new Error('no image');
    return pngOf(url);
  })();
  return navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
}

const DONE_MS = 1400;
const ERROR_MS = 2600;

// "Copy image" for a card header or a viewer bar: a check for a moment, or the error in red.
// icon: the label is for screen readers only, as in the headers; the viewer shows it.
export function CopyImageBtn({ src, className, icon = true }: { src: string | (() => Promise<string | null>); className?: string; icon?: boolean }) {
  const [state, setState] = useState<'idle' | 'busy' | 'done' | 'error'>('idle');
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  const go = (e: MouseEvent) => {
    e.stopPropagation();
    if (state === 'busy') return;
    setState('busy');
    copyImage(src).then(() => 'done' as const, () => 'error' as const).then((s) => {
      setState(s);
      clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setState('idle'), s === 'done' ? DONE_MS : ERROR_MS);
    });
  };
  const error = state === 'error';
  const label = tr('Copy image');
  return (
    <button
      type="button" className={`stc-img${icon ? ' stc-ic' : ''} cpi${className ? ` ${className}` : ''}${error ? ' bad' : state === 'done' ? ' done' : ''}`}
      data-state={state} aria-busy={state === 'busy'} {...(icon ? tip(label) : { title: label })} onClick={go}
    >
      {!error && (state === 'done' ? <Check /> : <CopyIcon />)}
      <span aria-live="polite">{error ? tr("Couldn't copy the image") : tr(state === 'done' ? 'Copied' : 'Copy image')}</span>
    </button>
  );
}
