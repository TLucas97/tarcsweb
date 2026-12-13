// The one way media views enter and leave native full screen.

// Native full screen for el; onRefused runs when the browser says no, so the caller shows its in-app full view.
export function enterFull(el: HTMLElement, onRefused: () => void) {
  if (!document.fullscreenEnabled || typeof el.requestFullscreen !== 'function') return onRefused();
  el.requestFullscreen().catch(onRefused);
}

// Leaves native full screen when something holds it. True when it did, so an Esc stops there instead of closing the view.
export function leaveFull() {
  if (!document.fullscreenElement) return false;
  void document.exitFullscreen().catch(() => {});
  return true;
}
