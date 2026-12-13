import type { MouseEvent } from 'react';
import { useStore, type ViewPage } from './store.ts';

// Apart from ImageViewer.tsx so that viewer loads lazily on first open.
export function openImage(e: MouseEvent<HTMLImageElement>, full?: string) {
  const img = e.currentTarget;
  e.stopPropagation();
  useStore.setState({
    viewer: { src: img.currentSrc || img.src, full: full ?? null, alt: img.alt, from: img.getBoundingClientRect(), ratio: img.naturalWidth / img.naturalHeight || 1 },
  });
}

// Opens page `index` of a gallery from the clicked image; the viewer pages through list.
export function openGallery(img: HTMLImageElement, list: ViewPage[], index: number, origin: (i: number) => DOMRect | null) {
  const ratio = img.naturalWidth / img.naturalHeight || list[index].ratio || 1;
  const pages = list.map((p, i) => (i === index ? { ...p, ratio } : p));
  useStore.setState({ viewer: { ...pages[index], from: img.getBoundingClientRect(), list: pages, index, origin } });
}
