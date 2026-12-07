import { tr } from './i18n.ts';
import { lazy, Suspense, useEffect, useState, type ReactNode } from 'react';
import { currentSummary, currentViewRoot, displayNotice, onCommander, practiceShown, sessionOrder, setPalette, useStore } from './store.ts';
import { WorkRootChip } from './WorkRootChip.tsx';
import { openSession, send } from './socket.ts';
import { closeByKey, renameSession } from './actions.ts';
import { overlayOpen } from './escape.ts';
import { Conversation } from './Conversation.tsx';
import { Composer } from './Composer.tsx';
import { Dock } from './Dock.tsx';
import { SideCard } from './SideCard.tsx';
import { RunBar } from './runbar/RunBar.tsx';
import { BranchIcon, PencilIcon, RenameInput, baseName } from './bits.tsx';
import { ownsCtrlKeys } from './appWindow.ts';
import { getPins } from './prefs.ts';
import { FocusView, loadFocusBody } from './Focus.tsx';
import { VoicePlayer, VoiceQueue } from './Voice.tsx';
import { Toasts } from './HandoffCard.tsx';
import { HeadsUps } from './HeadsUps.tsx';
import { TurnStrip } from './Working.tsx';
import { loadUiDraw } from './UiBlock.tsx';
import { Backdrop } from './Backdrop.tsx';
import { ClickRipple } from './Ripple.tsx';
import { useDesktopNotices } from './Notify.ts';
import { useRobotSounds } from './Sounds.ts';
import { HeaderActions, HeaderMenu } from './HeaderMenu.tsx';
import { ConnectGate } from './SettingsEntry.tsx';
import { useFavicon } from './favicon.ts';
import { Boot } from './Boot.tsx';
import { WatchMount } from './watch/Entry.tsx';
import { RunnerMount } from './runner/Entry.tsx';
import { BrowserMount } from './browser/Entry.tsx';
import { RemoteChip } from './Remote.tsx';
import { LinkChip } from './Link.tsx';
import { UpdateNotice } from './Update.tsx';
import { useLayoutVars } from './layoutVars.ts';
import { usePills } from './narrow.ts';
import { WidgetsMount } from './widgets/Entry.tsx';
import { TourMount } from './tour/Entry.tsx';
import { LiteSuggest } from './LiteEntry.tsx';
import { ChunkGuard, StaleBar } from './Stale.tsx';
import { Stopped } from './Stopped.tsx';
import { EngineAway } from './EngineAway.tsx';
import { useSetup } from './setup.ts';
import { answerAsk, answerTerminal, isAnswering } from './answering.ts';
import { terminalAsks, useTerminal } from './terminal.ts';
import { useCallOpen } from './call.ts';

// Not on the first paint: these load after it, or on first use.
const loadPalette = () => import('./Palette.tsx');
const Palette = lazy(() => loadPalette().then((m) => ({ default: m.Palette })));
const ReplayViewer = lazy(() => import('./Replay.tsx').then((m) => ({ default: m.ReplayViewer })));
const ExplainPanel = lazy(() => import('./Explain.tsx').then((m) => ({ default: m.ExplainPanel })));
const ExplainButton = lazy(() => import('./Explain.tsx').then((m) => ({ default: m.ExplainButton })));
const loadImageViewer = () => import('./ImageViewer.tsx');
const ImageViewer = lazy(() => loadImageViewer().then((m) => ({ default: m.ImageViewer })));
const CallHost = lazy(() => import('./CallPanel.tsx'));
const CommanderBar = lazy(() => import('./Commander.tsx'));
const ConfirmDialog = lazy(() => import('./ConfirmDialog.tsx'));
const CommanderActivity = lazy(() => import('./Commander.tsx').then((m) => ({ default: m.CommanderActivity })));
const Practice = lazy(() => import('./Practice.tsx'));

// Mounts its child the first time `on` is true and keeps it, so its close animation still plays.
function Later({ on, children }: { on: boolean; children: ReactNode }) {
  const [ever, setEver] = useState(on);
  if (on && !ever) setEver(true);
  return ever || on ? <ChunkGuard><Suspense fallback={null}>{children}</Suspense></ChunkGuard> : null;
}

function PaletteMount() {
  const on = useStore((s) => s.palette !== null);
  return <Later on={on}><Palette /></Later>;
}

function ImageViewerMount() {
  const on = useStore((s) => s.viewer !== null);
  return <Later on={on}><ImageViewer /></Later>;
}

// Unmounted on answer: the dialog closes in its cleanup, like the Quit dialog.
function ConfirmMount() {
  const ask = useStore((s) => s.confirm);
  return ask ? <ChunkGuard><Suspense fallback={null}><ConfirmDialog ask={ask} /></Suspense></ChunkGuard> : null;
}

function CallMount() {
  return <Later on={useCallOpen()}><CallHost /></Later>;
}

function ReplayMount() {
  const on = useStore((s) => s.replayView !== null);
  return <Later on={on}><ReplayViewer /></Later>;
}

// Practice mode covers the conversation column; unmounting on leave hands focus back to the opener.
function PracticeMount() {
  const on = useStore(practiceShown);
  return on ? <ChunkGuard><Suspense fallback={null}><Practice /></Suspense></ChunkGuard> : null;
}

// The commander's Activity card; under 1024px its notes are rows of the conversation instead (store.ts, notesAside).
function ActivityMount() {
  const on = useStore(onCommander);
  const pills = usePills();
  return on && !pills ? <ChunkGuard><Suspense fallback={null}><CommanderActivity /></Suspense></ChunkGuard> : null;
}

// Ctrl+K, the first reader, image or ui block should not wait on the network.
function usePreload() {
  useEffect(() => {
    const run = () => void Promise.all([loadPalette(), loadFocusBody(), loadUiDraw(), loadImageViewer()]).catch(() => {});
    if (typeof requestIdleCallback === 'function') {
      const id = requestIdleCallback(run, { timeout: 4000 });
      return () => cancelIdleCallback(id);
    }
    const t = setTimeout(run, 1500);
    return () => clearTimeout(t);
  }, []);
}

// Its own component, so a favicon state change never re-renders the App tree.
function Favicon() {
  useFavicon();
  return null;
}

function Title() {
  const summary = useStore(currentSummary);
  const viewRoot = useStore(currentViewRoot);
  const selected = summary?.workRoots?.find((root) => root.path === viewRoot);
  const branch = selected ? selected.branch ?? tr('Detached HEAD') : summary?.branch;
  const connected = useStore((s) => s.connected);
  // Errors from dock actions; the palette shows its own.
  const notice = useStore((s) => (s.palette ? null : s.notice));
  const info = useStore((s) => s.noticeInfo);
  const noticeLabel = notice && displayNotice(notice);
  const name = summary?.kind === 'commander' ? tr(summary.name) : summary?.name;
  const folder = summary ? baseName(summary.cwd) : '';
  // A dot in the tab title when any session waits for an answer, so a background tab still says so.
  const waiting = useStore((s) => s.roster.some((r) => r.needsYou));
  const [editing, setEditing] = useState(false);
  useEffect(() => setEditing(false), [summary?.id]);
  const titleEl = useLayoutVars();

  useEffect(() => {
    if (!notice) return;
    const t = setTimeout(() => useStore.setState({ notice: null }), 6000);
    return () => clearTimeout(t);
  }, [notice]);

  useEffect(() => {
    document.title = `${waiting ? '● ' : ''}${name ? `${name} · ${folder}` : tr('agent')}`;
  }, [name, folder, waiting]);

  return (
    <div className="title rise" ref={titleEl}>
      <VoicePlayer />
      {/* Its own row only while the voice player sits above it; otherwise display: contents. */}
      <div className="trow">
        {/* The commander keeps its fixed name, as its dock entry does. */}
        {summary?.kind === 'commander' ? <span className="ttl-b"><b>{name}</b></span> : summary && (editing ? (
          <RenameInput className="ttl-nm" value={summary.name} onDone={(n) => { if (n) renameSession(summary.id, n); setEditing(false); }} />
        ) : (
          <button
            type="button" className="ttl-b" title={tr("Rename session")}
            onClick={() => setEditing(true)} onContextMenu={(e) => { e.preventDefault(); setEditing(true); }}
          >
            <b>{summary.name}</b><PencilIcon />
          </button>
        ))}
        <HeaderMenu />
        {branch && (
          <span className="br mono ttl-repo" title={`${selected ? baseName(selected.path) : folder} · ${branch}`}>
            <span className="bt">{selected ? baseName(selected.path) : folder}</span><BranchIcon /><span className="bt">{branch}</span>
          </span>
        )}
        {!!summary?.workRoots?.length && <WorkRootChip key={`roots:${summary.id}`} session={summary} roots={summary.workRoots} selected={selected} />}
        {summary && <RemoteChip />}
        {/* Keyed so a note draft or typed code never carries over to another session's link. */}
        {summary && <LinkChip key={summary.id} />}
        {!connected && <span className="br">{tr("Reconnecting…")}</span>}
        {summary?.kind === 'commander' && <ChunkGuard><Suspense fallback={null}><CommanderBar /></Suspense></ChunkGuard>}
      </div>
      {noticeLabel && (info ? <span className="br tn" role="status" title={noticeLabel}>{noticeLabel}</span> : <span className="br tn bad" role="alert" title={noticeLabel}>{noticeLabel}</span>)}
    </div>
  );
}

// The oldest open permission whose card is on screen in the conversation; questions and plans answer from their own card.
function visibleAsk(s: ReturnType<typeof useStore.getState>) {
  if (!s.asks) return null;
  const conv = document.querySelector('.conv')?.getBoundingClientRect();
  if (!conv) return null;
  for (const k of s.order) {
    const it = s.items[k];
    if (it?.kind !== 'permission' || it.answer !== null || it.questions || it.plan !== undefined) continue;
    const id = CSS.escape(it.id);
    const el = document.querySelector(`.conv .ask[data-id="${id}"], .conv .askd[data-id="${id}"] > .ask`);
    const r = el?.getBoundingClientRect();
    // Skipped while an answer is on its way or the Deny… reason box is open.
    if (r && r.bottom > conv.top && r.top < conv.bottom) return isAnswering(it.id) || el!.querySelector('.ask-why') ? null : it;
  }
  return null;
}

// Digit picks an open session by its number in the folder menu, [ ] or Tab the one beside the current (any folder),
// ` the session shown before it. True when it acted.
function dockKey(e: KeyboardEvent, current: string | null, recent: string[], tabs: string[]) {
  const go = (id: string | undefined) => {
    if (id && id !== current) openSession(id);
    return true;
  };
  // macOS Option+digit types a character (¡, ™…); only the plain digit or a non-printing key counts.
  if (/^Digit[1-9]$/.test(e.code) && (e.key === e.code[5] || e.key.length !== 1)) return go(tabs[Number(e.code[5]) - 1]);
  if (e.key === '`' || (e.key.length !== 1 && e.code === 'Backquote')) return go(recent.find((id) => id !== current));
  const dir = e.key === 'Tab' ? (e.shiftKey ? -1 : 1)
    : e.key === '[' || (e.key.length !== 1 && e.code === 'BracketLeft') ? -1 : e.key === ']' || (e.key.length !== 1 && e.code === 'BracketRight') ? 1 : 0;
  if (!dir || !tabs.length) return false;
  const i = current ? tabs.indexOf(current) : -1;
  return go(tabs[i < 0 ? (dir > 0 ? 0 : tabs.length - 1) : (i + dir + tabs.length) % tabs.length]);
}

// Ctrl/Cmd+K switches, Alt+N starts a session, Alt+W closes it; Enter allows and n denies a visible ask; Esc stops a turn.
function useGlobalKeys() {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (document.querySelector('.input[data-focus=expanded]')) return;
      const s = useStore.getState();
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        return setPalette(s.palette ? null : 'switch');
      }
      if (e.altKey && (e.key.toLowerCase() === 'n' || e.code === 'KeyN')) {
        e.preventDefault();
        return setPalette('folder');
      }
      if (s.palette || s.replayView || document.querySelector(':popover-open')) return;
      const covered = () => e.defaultPrevented || !!s.viewer || overlayOpen() || !!document.querySelector('[aria-modal="true"]');
      // Alt works everywhere except Tab (the window manager's); Ctrl+Tab and Ctrl+digit only where the browser does not use them.
      const jump = !e.metaKey && (e.altKey ? !e.ctrlKey && e.key !== 'Tab' : e.ctrlKey && (e.key === 'Tab' || /^Digit[1-9]$/.test(e.code)) && ownsCtrlKeys());
      if (jump && !covered() && dockKey(e, s.current, s.recent, sessionOrder(s, getPins()))) return e.preventDefault();
      if (s.current && e.key === 'Escape' && s.status === 'working') return void send({ type: 'interrupt', sessionId: s.current });
      // Not Ctrl+W: the browser closes the tab on that.
      if (s.current && e.altKey && e.code === 'KeyW') {
        e.preventDefault();
        return closeByKey(s.current);
      }
      if (e.ctrlKey || e.metaKey || e.altKey || e.isComposing) return;
      const prompt = document.querySelector<HTMLTextAreaElement>('.input textarea');
      const active = document.activeElement;
      if (active !== document.body && active !== prompt) return;
      const keyed = (e.key === 'Enter' || e.key === 'n') && !prompt?.value && !document.querySelector('.input .pchip');
      const ask = keyed && s.current ? visibleAsk(s) : null;
      if (ask && e.key === 'Enter' && !ask.defaultToNo) {
        e.preventDefault();
        return void answerAsk(s.current!, ask.id, true);
      }
      if (ask && e.key === 'n' && active !== prompt) {
        e.preventDefault();
        return void answerAsk(s.current!, ask.id, false);
      }
      // A terminal session's ask takes the keys only while this conversation has none open.
      const ext = keyed && !s.asks && !covered() ? terminalAsks(useTerminal.getState().sessions).find((x) => !isAnswering(x.ask.id)) : undefined;
      if (ext && (e.key === 'Enter' || active !== prompt)) {
        e.preventDefault();
        return void answerTerminal(ext.ask.id, e.key === 'Enter');
      }
      if (!s.current) return;
      // Typing with nothing focused goes to the message box. Space stays a page key.
      if (active === document.body && prompt && e.key.length === 1 && e.key !== ' ' && !covered()) {
        e.preventDefault();
        prompt.focus();
        prompt.setSelectionRange(prompt.value.length, prompt.value.length);
        // execCommand fires the input event the composer saves drafts from, and keeps Ctrl+Z.
        if (!document.execCommand('insertText', false, e.key)) {
          prompt.setRangeText(e.key, prompt.value.length, prompt.value.length, 'end');
          prompt.dispatchEvent(new Event('input', { bubbles: true }));
        }
      }
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);
}

export function App() {
  // Another view engine took over: only the notice stays, the app and its socket are gone.
  if (useSetup((s) => s.engineAway)) return <EngineAway />;
  return <LiveApp />;
}

function LiveApp() {
  useGlobalKeys();
  useDesktopNotices();
  useRobotSounds();
  usePreload();
  return (
    <>
      <Backdrop />
      <ClickRipple />
      <Dock />
      <Title />
      <HeaderActions />
      <Conversation />
      <PracticeMount />
      <SideCard />
      <ActivityMount />
      <VoiceQueue />
      <Toasts />
      <UpdateNotice />
      <LiteSuggest />
      <HeadsUps />
      <TurnStrip />
      <ChunkGuard>
        <Suspense fallback={null}>
          <ExplainPanel />
          <ExplainButton />
        </Suspense>
      </ChunkGuard>
      <WidgetsMount />
      <Composer />
      <RunBar />
      <PaletteMount />
      <ConfirmMount />
      <ReplayMount />
      <CallMount />
      <FocusView />
      <ImageViewerMount />
      <WatchMount />
      <RunnerMount />
      <BrowserMount />
      <ConnectGate />
      <TourMount />
      <Favicon />
      <StaleBar />
      <Stopped />
      <Boot />
    </>
  );
}
