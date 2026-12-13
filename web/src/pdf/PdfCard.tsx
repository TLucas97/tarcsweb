import { useState } from 'react';
import { createPortal } from 'react-dom';
import { useEscape, tilde } from '../bits.tsx';
import { useStore } from '../store.ts';
import PdfView from './PdfView.tsx';

// The full-screen PDF: the same viewer over a scrim, with the rail. Esc, the close button or the scrim close it.
export function PdfFull({ src, path, page = 0, onClose }: { src: string; path: string; page?: number; onClose: () => void }) {
  useEscape(true, onClose);
  const name = path.split('/').pop() || path;
  return createPortal(
    <div className="pdfx" role="dialog" aria-modal="true" aria-label={name}>
      <div className="iv-scrim" onClick={onClose} />
      <div className="pdfx-box">
        <PdfView src={src} full startPage={page} onClose={onClose} head={<span className="n" title={path}>{name}</span>} />
      </div>
    </div>,
    document.body,
  );
}

// show_image with one PDF: the first page inline with the compact toolbar; full screen adds the thumbnail rail.
export default function PdfCard({ id, src, path, title, tool }: { id: string; src: string; path: string; title: string; tool: string }) {
  const home = useStore((s) => s.home);
  const [full, setFull] = useState<number | null>(null);
  return (
    <div className="frame ig pic pdfcard" data-id={id}>
      <PdfView src={src} onFull={setFull} head={<><span className="tool mono">{tool}</span><span className="n" title={title}>{title}</span></>} />
      <div className="vp-path mono" title={path}>{tilde(path, home)}</div>
      {full !== null && <PdfFull src={src} path={path} page={full} onClose={() => setFull(null)} />}
    </div>
  );
}
