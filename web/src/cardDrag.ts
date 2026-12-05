import type { PointerEvent as ReactPointerEvent } from 'react';
import { pref } from './bits.tsx';

// The Work card's width, rail included, set by dragging its left edge and kept in this browser (styles.css --cardw).
const W_MIN = 400;
const W_MAX = 800;
const MAX_SHARE = 0.5;
const KEY = 'card.width';
// Less movement than this is a click on the edge, not a drag.
const SLOP = 3;

const clamp = (w: number) => Math.round(Math.max(W_MIN, Math.min(W_MAX, innerWidth * MAX_SHARE, w)));

// Set once per release, never per frame: the chat column reads it and moves once the drag ends.
function commit(w: number | null) {
  const root = document.documentElement.style;
  if (w === null) root.removeProperty('--cardw');
  else root.setProperty('--cardw', `${w}px`);
}

const saved = pref.get<unknown>(KEY, null);
if (typeof saved === 'number') commit(Math.round(saved));

// While the pointer holds the edge only the card resizes; Escape or a lost pointer puts it back.
export function cardEdgeDown(ev: ReactPointerEvent<HTMLElement>) {
  const card = ev.currentTarget.closest<HTMLElement>('.scard');
  if (ev.button !== 0 || !card) return;
  ev.preventDefault();
  const edge = ev.currentTarget;
  const { pointerId: id, clientX: x0 } = ev;
  const w0 = card.getBoundingClientRect().width;
  let w = w0;
  let moved = false;
  edge.setPointerCapture(id);
  edge.dataset.held = '';
  const move = (e: PointerEvent) => {
    if (e.pointerId !== id || (!moved && Math.abs(e.clientX - x0) < SLOP)) return;
    moved = true;
    w = clamp(w0 + x0 - e.clientX);
    card.style.width = `${w}px`;
  };
  const end = (keep: boolean) => {
    edge.removeEventListener('pointermove', move);
    edge.removeEventListener('pointerup', up);
    edge.removeEventListener('lostpointercapture', cancel);
    removeEventListener('keydown', key, true);
    delete edge.dataset.held;
    if (keep && moved) {
      pref.set(KEY, w);
      commit(w);
    }
    card.style.width = '';
  };
  const up = (e: PointerEvent) => e.pointerId === id && end(true);
  const cancel = () => end(false);
  const key = (e: KeyboardEvent) => {
    if (e.key !== 'Escape') return;
    e.stopPropagation();
    end(false);
  };
  edge.addEventListener('pointermove', move);
  edge.addEventListener('pointerup', up);
  edge.addEventListener('lostpointercapture', cancel);
  addEventListener('keydown', key, true);
}

// A double click on the edge goes back to the default width.
export function cardEdgeReset() {
  pref.set(KEY, null);
  commit(null);
}
