import { create } from 'zustand';
import { pref } from './bits.tsx';

export type SideTab = 'tasks' | 'agents' | 'procs' | 'files' | 'call' | 'github' | 'metrics' | 'assets' | 'pair';

// Kept separate so the card and its panels share counts without an import cycle.
type Side = {
  sessionId: string | null; tab: SideTab; min: boolean; full: boolean;
  agents: number; agentState: 'idle' | 'running' | 'waiting' | 'failed' | 'done'; files: number; procs: number;
};

export const MIN_KEY = 'side.min.sessions';
const TAB_KEY = 'side.tab';
// Tabs that come and go with their source (a call, a pair) are never saved as the last tab.
const SAVED: readonly SideTab[] = ['tasks', 'agents', 'procs', 'files', 'github', 'metrics', 'assets'];

export function savedTab(): SideTab {
  const t = pref.get<string>(TAB_KEY, 'tasks');
  return SAVED.find((s) => s === t) ?? 'tasks';
}

export const useSide = create<Side>(() => ({
  sessionId: null,
  tab: savedTab(),
  min: false,
  full: false,
  agents: 0,
  agentState: 'idle',
  files: 0,
  procs: 0,
}));

export function setMin(min: boolean) {
  const { sessionId } = useSide.getState();
  if (sessionId) {
    const ids = pref.get<string[]>(MIN_KEY, []).filter((id) => id !== sessionId);
    // Keep only the 200 most recently minimized sessions, including across reloads.
    pref.set(MIN_KEY, min ? [...ids, sessionId].slice(-200) : ids);
  }
  useSide.setState({ min, full: false });
}

export function pickTab(tab: SideTab) {
  useSide.setState({ tab });
  if (SAVED.includes(tab)) pref.set(TAB_KEY, tab);
}

// Opens the card on a tab for something that just moved there (the call screen folding away), without saving it as open.
export function showTab(tab: SideTab) {
  useSide.setState({ tab, min: false, full: false });
}

// The card's box before a full-screen switch, measured here so SideCard can morph from it after the commit.
export const morph: { el: HTMLElement | null; from: DOMRect | null } = { el: null, from: null };

export function setFull(full: boolean, tab?: SideTab) {
  const s = useSide.getState();
  if (morph.el && !s.min && s.full !== full) morph.from = morph.el.getBoundingClientRect();
  if (tab && s.min) setMin(false);
  useSide.setState(tab ? { full, tab, min: false } : { full });
}
