import { tr } from './i18n.ts';
import { Suspense, lazy, useEffect, useRef, useState, type MouseEvent } from 'react';
import { currentSummary, useStore } from './store.ts';
import { CallIcon } from './bits.tsx';
import { FindIcon, openFind } from './Find.tsx';
import { FolderIcon, openFiles, prefetchFiles } from './FileTree.tsx';
import { BrowserIcon, toggleBrowser, useBrowserState } from './browser/Entry.tsx';
import { WatchIcon, setWatch, useWatchable } from './watch/Entry.tsx';
import { GearIcon, SettingsHost, openSettings, warmSettings } from './SettingsEntry.tsx';
import { herePath, openSurface, useSetup } from './setup.ts';
import { setCallFull, startCall, useCallActive, warmCall } from './call.ts';

const QuitDialog = lazy(() => import('./QuitDialog.tsx'));

let quitOpener: (() => void) | null = null;
export const askQuit = () => quitOpener?.();

function QuitHost() {
  const [quitting, setQuitting] = useState(false);
  const stopped = useStore((s) => s.quit !== null);
  useEffect(() => {
    quitOpener = () => setQuitting(true);
    return () => {
      quitOpener = null;
    };
  }, []);
  return quitting && !stopped && <Suspense fallback={null}><QuitDialog onClose={() => setQuitting(false)} /></Suspense>;
}

// The Settings gear ends the header tools, set off by a line; one click opens Settings, which grows out of it.
function SettingsGear() {
  const btn = useRef<HTMLButtonElement>(null);
  return (
    <>
      <i className="hdr-sep" aria-hidden="true" />
      <button ref={btn} type="button" className="hdr-gear" aria-label={tr('Settings')} title={tr('Settings')} onPointerEnter={warmSettings} onFocus={warmSettings} onClick={() => openSettings()}>
        <GearIcon />
      </button>
      <SettingsHost origin={btn} />
      <QuitHost />
    </>
  );
}

// Opens this session in the native (Rust) client without changing the saved engine; shown only where it is installed.
function RustAppOpen() {
  const native = useSetup((s) => !!s.settings?.engines?.some((e) => e.mode === 'native' && e.available));
  const [busy, setBusy] = useState(false);
  if (!native) return null;
  const open = async () => {
    setBusy(true);
    const error = await openSurface('native', herePath());
    setBusy(false);
    if (error) useStore.setState({ notice: error, noticeInfo: false });
  };
  return (
    <button type="button" aria-label={tr('Open in the Rust app')} title={tr('Open in the Rust app')} disabled={busy} aria-busy={busy || undefined} onClick={() => void open()}>
      <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <rect x="1.75" y="2.75" width="12.5" height="10.5" rx="2" /><path d="M1.75 5.75h12.5M6.5 8.25l-1.5 1.5 1.5 1.5M9.5 8.25l1.5 1.5-1.5 1.5" />
      </svg>
    </button>
  );
}

// The tools used mid-task, as icons at the top right, then Settings.
export function HeaderActions() {
  const summary = useStore(currentSummary);
  const watchable = useWatchable();
  const brw = useBrowserState();
  // Unknown until something asks Codex, so only a known sign-out hides the call; starting one checks the sign-in.
  const codexIn = useSetup((s) => s.codex?.signedIn !== false);
  const calling = useCallActive();
  const run = (fn: (from: HTMLElement) => void) => (e: MouseEvent<HTMLButtonElement>) => fn(e.currentTarget);
  return (
    <div className="hdr-acts" role="toolbar" aria-label={tr("Session tools")}>
      {summary && (
        <>
          <button type="button" aria-label={tr("Find in conversation")} title={tr("Find in conversation (Ctrl F)")} onClick={openFind}><FindIcon /></button>
          <button type="button" aria-label={tr("Browse files")} title={tr("Browse files")} onPointerEnter={prefetchFiles} onClick={run(openFiles)}><FolderIcon /></button>
        </>
      )}
      {/* During a call it brings the call back full screen, whichever session is open. */}
      {summary && codexIn && (
        <button
          type="button" aria-label={tr(calling ? 'Show the voice call' : 'Voice call with Codex')}
          title={tr(calling ? 'Show the call full screen' : 'Voice call with Codex about this session')}
          onPointerEnter={() => warmCall(summary.id)} onPointerLeave={() => warmCall(null)}
          onClick={() => (calling ? setCallFull(true) : void startCall(summary.id, summary.name))}
        >
          <CallIcon />
          {calling && <i className="mcp-dot" aria-hidden="true" />}
        </button>
      )}
      <button type="button" aria-label={tr("Browser")} title={brw.title} aria-pressed={brw.going} onClick={run(toggleBrowser)}>
        <BrowserIcon />{brw.going && <i className={`mcp-dot${brw.live ? '' : ' wait'}`} aria-label={tr(brw.live ? 'running' : 'starting')} />}
      </button>
      <RustAppOpen />
      {summary && watchable && <button type="button" aria-label={tr("Watch")} title={tr("Watch")} onClick={run((from) => setWatch(true, from))}><WatchIcon /></button>}
      <SettingsGear />
    </div>
  );
}
