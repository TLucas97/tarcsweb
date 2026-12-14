import { useSyncExternalStore } from 'react';
import type { BrowserServerMessage, BrowserStatus, BrowserWhy } from '../../../server/protocol.ts';
import { useStore } from '../store.ts';
import { openBrowser } from './open.ts';
import { browserSocketUrl, onBrowserKey } from './key.ts';

// A small watch socket that stays open while the panel is closed: whether Chrome runs and why, and the agents switch,
// for the header icon, plus the server's request to show the panel.
type Run = { status: BrowserStatus; why: BrowserWhy | null; agents: boolean };
let run: Run = { status: 'stopped', why: null, agents: false };
const runSubs = new Set<() => void>();

let started = false;
// Set while another view engine shows tarcsweb; the watch socket stays closed.
let parked = false;
let ws: WebSocket | null = null;
let timer = 0;
let reconnect = () => {};

export function parkBrowserWatch(park: boolean) {
  parked = park;
  clearTimeout(timer);
  if (!park) return reconnect();
  const old = ws;
  ws = null;
  old?.close();
}

export function watchBrowser() {
  if (started) return;
  started = true;
  let retry = 0;
  const connect = () => {
    if (parked) return;
    clearTimeout(timer);
    // Without a key yet, the main socket's hello calls back through onBrowserKey.
    const url = browserSocketUrl(true);
    if (!url) return;
    const sock = new WebSocket(url);
    ws = sock;
    sock.onopen = () => (retry = 0);
    sock.onmessage = (e) => {
      if (typeof e.data !== 'string') return;
      const m = JSON.parse(e.data) as BrowserServerMessage;
      if (m.type === 'show') {
        if (m.session === useStore.getState().current) openBrowser(null);
      } else if (m.type === 'run') setRun({ status: m.status, why: m.why, agents: m.agents === true });
    };
    sock.onclose = () => {
      if (ws !== sock) return;
      ws = null;
      setRun({ status: 'stopped', why: null, agents: run.agents });
      // After Quit tarcsweb the server is gone for good.
      if (!useStore.getState().quit) timer = window.setTimeout(connect, Math.min(10_000, 500 * 2 ** retry++));
    };
  };
  reconnect = connect;
  // A new key means a restarted server, so a pending retry goes now.
  onBrowserKey(() => {
    if (ws?.readyState === WebSocket.OPEN) return;
    const old = ws;
    ws = null;
    old?.close();
    retry = 0;
    connect();
  });
  connect();
}

function setRun(next: Run) {
  if (next.status === run.status && next.why === run.why && next.agents === run.agents) return;
  run = next;
  for (const fn of runSubs) fn();
}
const subscribeRun = (fn: () => void) => {
  runSubs.add(fn);
  return () => void runSubs.delete(fn);
};
export const useBrowserRun = () => useSyncExternalStore(subscribeRun, () => run);
