import { useEffect, useRef, useState } from 'react';
import { watchNear } from '../near.ts';
import { openPdf } from './engine.ts';

// Tile side in CSS px; the first page is drawn to fit it at the device pixel ratio.
const TILE = 320;

// A PDF in a gallery: its first page as white paper, loaded near the viewport, under a PDF badge.
export default function PdfTile({ src, className }: { src: string; className?: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  const holder = useRef<HTMLSpanElement>(null);
  const [near, setNear] = useState(false);
  const [bad, setBad] = useState(false);

  useEffect(() => {
    const el = ref.current;
    if (near || !el) return;
    return watchNear(el, () => setNear(true));
  }, [near]);

  useEffect(() => {
    const el = holder.current;
    if (!near || !el) return;
    const h = openPdf(src);
    let live = true;
    let cancel = () => {};
    h.doc.then((d) => d.getPage(1)).then((page) => {
      if (!live) return;
      const one = page.getViewport({ scale: 1 });
      const d = Math.min(globalThis.devicePixelRatio || 1, 2);
      const vp = page.getViewport({ scale: (TILE / Math.max(one.width, one.height)) * d });
      const c = document.createElement('canvas');
      c.width = Math.floor(vp.width);
      c.height = Math.floor(vp.height);
      const task = page.render({ canvas: c, viewport: vp });
      cancel = () => task.cancel();
      return task.promise.then(() => live && el.replaceChildren(c));
    }).catch(() => live && setBad(true));
    return () => {
      live = false;
      cancel();
      for (const c of el.querySelectorAll('canvas')) c.width = 0;
      el.replaceChildren();
      h.release();
    };
  }, [near, src]);

  return (
    <span ref={ref} className={`pdf-tile${bad ? ' bad' : ''}${className ? ` ${className}` : ''}`}>
      <span className="pdf-tile-page" ref={holder} />
      <span className="pdf-badge">PDF</span>
    </span>
  );
}
