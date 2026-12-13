import { reduceMotion } from './perf.ts';

// One shared tooltip for icon-only controls: spread tip(label) on the control. The label is its accessible name too.
// The first one opens after a hover pause; a neighbour hovered while one is open, or just after, opens at once with no animation.
export const tip = (label: string) => ({ 'aria-label': label, 'data-tooltip': label });

const OPEN_MS = 500;
const WARM_MS = 300;
const ENTER_MS = 125;
const GAP = 6;
const EDGE = 8;

let node: HTMLDivElement | null = null;
// Text and visibility change in place: inserting nodes or toggling display under body re-styles the whole page (:has rules).
let label: Text | null = null;
let current: HTMLElement | null = null;
let pending: HTMLElement | null = null;
// A pressed control stays quiet until the pointer leaves it.
let pressed: HTMLElement | null = null;
let timer = 0;
let closedAt = -Infinity;
let watch: MutationObserver | null = null;

const triggerOf = (t: EventTarget | null) => (t instanceof Element ? t.closest<HTMLElement>('[data-tooltip]') : null);

function place(el: HTMLElement, n: HTMLDivElement) {
  const r = el.getBoundingClientRect();
  const w = n.offsetWidth;
  const h = n.offsetHeight;
  const below = r.top - h - GAP < EDGE;
  const cx = r.left + r.width / 2;
  const left = Math.min(innerWidth - EDGE - w, Math.max(EDGE, cx - w / 2));
  n.style.left = `${left}px`;
  n.style.top = `${below ? r.bottom + GAP : r.top - h - GAP}px`;
  n.style.transformOrigin = `${cx - left}px ${below ? 0 : h}px`;
}

function show(el: HTMLElement, instant: boolean) {
  const text = el.dataset.tooltip;
  if (!text || !el.isConnected) return;
  if (!node) {
    node = document.createElement('div');
    node.className = 'tip';
    // The control's aria-label already says this.
    node.setAttribute('aria-hidden', 'true');
    label = node.appendChild(document.createTextNode(''));
    watch = new MutationObserver(() => {
      const t = current?.dataset.tooltip;
      if (!current || !t) return hide();
      label!.data = t;
      place(current, node!);
    });
  }
  // Only the full-screen element's subtree paints in full screen, so the tooltip lives there meanwhile.
  const host = document.fullscreenElement ?? document.body;
  if (node.parentNode !== host) host.appendChild(node);
  current = el;
  watch!.disconnect();
  watch!.observe(el, { attributes: true, attributeFilter: ['data-tooltip'] });
  label!.data = text;
  node.style.visibility = 'visible';
  place(el, node);
  for (const a of node.getAnimations()) a.cancel();
  if (!instant) {
    node.animate(reduceMotion() ? [{ opacity: 0 }, { opacity: 1 }] : [{ opacity: 0, transform: 'scale(.97)' }, { opacity: 1, transform: 'none' }],
      { duration: ENTER_MS, easing: 'cubic-bezier(.23,1,.32,1)' });
  }
}

function hide() {
  clearTimeout(timer);
  pending = null;
  if (current) closedAt = performance.now();
  current = null;
  watch?.disconnect();
  if (node) node.style.visibility = 'hidden';
}

function enter(el: HTMLElement) {
  clearTimeout(timer);
  pending = null;
  if (current || performance.now() - closedAt < WARM_MS) return show(el, true);
  pending = el;
  timer = window.setTimeout(() => {
    pending = null;
    show(el, false);
  }, OPEN_MS);
}

function install() {
  document.addEventListener('pointerover', (e) => {
    if (e.pointerType === 'touch') return;
    const el = triggerOf(e.target);
    if (el && el !== current && el !== pending && el !== pressed) enter(el);
  });
  document.addEventListener('pointerout', (e) => {
    const el = triggerOf(e.target);
    if (!el || triggerOf(e.relatedTarget) === el) return;
    if (el === pressed) pressed = null;
    if (el === current || el === pending) hide();
  });
  document.addEventListener('pointerdown', (e) => {
    pressed = triggerOf(e.target);
    if (current || pending) hide();
  }, true);
  document.addEventListener('focusin', (e) => {
    const el = triggerOf(e.target);
    if (el && el === e.target && el !== current && el.matches(':focus-visible')) {
      clearTimeout(timer);
      show(el, !!current || performance.now() - closedAt < WARM_MS);
    }
  });
  document.addEventListener('focusout', (e) => {
    if (e.target === current) hide();
  });
  // On window, ahead of the Esc stack (escape.ts), which stops the key from going further.
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && (current || pending)) hide();
  }, true);
  document.addEventListener('scroll', () => (current || pending) && hide(), { capture: true, passive: true });
  // Back to body when full screen ends, also when its element left the page, so the node never holds a detached tree.
  document.addEventListener('fullscreenchange', () => {
    hide();
    const host = document.fullscreenElement ?? document.body;
    if (node && node.parentNode !== host) host.appendChild(node);
  });
}

if (typeof document !== 'undefined') install();
