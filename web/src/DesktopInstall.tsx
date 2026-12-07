import { tr } from './i18n.ts';
import { useEffect, useState, type CSSProperties } from 'react';
import { create } from 'zustand';
import type { ClientMessage, DesktopInstallState, DesktopPart, DesktopShellBuild, DesktopShellMessage, DesktopShellStatus, ServerMessage } from '../../server/protocol.ts';
import { errorText, inTauri, installDesktopUpdate, invoke, listenDesktopUpdate } from './tauri.ts';
import { useLayoutVars } from './layoutVars.ts';
import { updateNoticeKind, useUpdate } from './releases.ts';

type ShellBuild = DesktopShellBuild | {
  version: string;
  kind?: DesktopShellBuild['kind'];
  canRebuild: boolean;
  commit: string | null;
  dirty: boolean;
};
type ShellMessage = Omit<DesktopShellMessage, 'build'> & { build: ShellBuild };

const useDesktop = create<{ state: DesktopInstallState; dismissed: boolean; dismissing: boolean; shell: ShellMessage | null; connected: boolean; attached: boolean }>(() => ({
  state: { phase: 'checking' }, dismissed: true, dismissing: false, shell: null, connected: false, attached: false,
}));
let socket: WebSocket | null = null;
let users = 0;
let retry = 0;

function connect() {
  if (socket || !users) return;
  const ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws?desktop-install=1`);
  socket = ws;
  ws.onopen = () => ws.send(JSON.stringify({ type: inTauri() ? 'desktop-shell-status' : 'desktop-install-status' } satisfies ClientMessage));
  ws.onmessage = (event) => {
    const message: ServerMessage | ShellMessage = JSON.parse(event.data);
    if (message.type === 'desktop-install') useDesktop.setState({ state: message.state, dismissed: message.dismissed, dismissing: false });
    if (message.type === 'desktop-shell') useDesktop.setState({ shell: message, connected: true, attached: false });
    if (message.type === 'desktop-shell-unavailable') useDesktop.setState({ shell: null, attached: true });
  };
  ws.onclose = () => {
    if (socket !== ws) return;
    socket = null;
    useDesktop.setState({ state: { phase: 'failed', message: 'The connection closed. Check that tarcsweb is running and try again.' }, dismissing: false, connected: false });
    if (users) retry = window.setTimeout(connect, 3000);
  };
}

function useDesktopInstall(enabled = true) {
  useEffect(() => {
    if (!enabled) return;
    users++;
    connect();
    return () => {
      if (--users) return;
      clearTimeout(retry);
      const ws = socket;
      socket = null;
      ws?.close();
      useDesktop.setState({ connected: false });
    };
  }, [enabled]);
  return useDesktop();
}

function start() {
  const phase = useDesktop.getState().state.phase;
  if (phase === 'checking' || phase === 'downloading' || phase === 'opening' || phase === 'done' || phase === 'unavailable') return;
  if (socket?.readyState !== WebSocket.OPEN) {
    useDesktop.setState({ state: { phase: 'failed', message: 'Could not connect. Check that tarcsweb is running and try again.' } });
    connect();
    return;
  }
  useDesktop.setState({ state: { phase: 'downloading', progress: 0 } });
  socket.send(JSON.stringify({ type: 'desktop-install-start' } satisfies ClientMessage));
}

function dismiss() {
  if (useDesktop.getState().dismissing) return;
  if (socket?.readyState !== WebSocket.OPEN) {
    useDesktop.setState({ state: { phase: 'failed', message: 'Could not save this choice. Check that tarcsweb is running and try again.' } });
    return;
  }
  useDesktop.setState({ dismissing: true });
  socket.send(JSON.stringify({ type: 'desktop-install-dismiss' } satisfies ClientMessage));
}

const buttonStyle: CSSProperties = { width: 200, maxWidth: '100%', fontVariantNumeric: 'tabular-nums' };

function InstallButton({ state, notice = false }: { state: DesktopInstallState; notice?: boolean }) {
  const pending = state.phase === 'checking' || state.phase === 'downloading' || state.phase === 'opening';
  const label = state.phase === 'checking' ? 'Checking release…'
    : state.phase === 'downloading' ? tr('Downloading… {n}%', { n: state.progress ?? 0 })
      : state.phase === 'opening' ? 'Opening installer…'
        : state.phase === 'done' ? 'Installer opened'
          : state.phase === 'failed' ? 'Try again'
            : notice ? 'Install' : 'Install desktop app';
  return <button type="button" className="set-btn" style={buttonStyle} disabled={pending || state.phase === 'done'} aria-busy={pending} onClick={start}>{tr(label)}</button>;
}

function InstallFeedback({ state }: { state: DesktopInstallState }) {
  if (state.phase !== 'failed' && state.phase !== 'done' && state.phase !== 'unavailable') return null;
  const next = state.platform === 'macos' ? 'Drag tarcsweb to Applications, then open it.'
    : state.platform === 'wsl' ? 'Follow the installer, then open tarcsweb from the Start menu.'
      : 'Open tarcsweb from the app launcher.';
  return <p className={state.phase === 'failed' ? 'set-err' : 'set-hint'} style={{ marginTop: 8 }}>
    {tr(state.message || (state.phase === 'done' ? next : state.phase === 'unavailable' ? 'The latest release has no desktop installer for this platform.' : 'Could not install the desktop app. Try again.'))}
  </p>;
}

const parts: [DesktopPart, string][] = [['server', 'Server'], ['web', 'Web'], ['tauri', 'Tauri'], ['native', 'Native']];

function DesktopVersions({ build }: { build: ShellBuild }) {
  // Older servers send only commit/dirty; current ones (and Tauri's desktop_info) send parts.
  if (!('parts' in build && build.parts) && 'commit' in build) return <p className="set-hint">
    {build.commit ? <code title={build.commit}>{build.commit.slice(0, 12)}</code> : tr('Commit unavailable')}{build.dirty && <> · {tr('Modified')}</>}
  </p>;
  const versions: DesktopShellBuild['parts'] = build.parts ?? {};
  const records = Object.values(versions);
  const mismatch = records.some((part) => part.commit !== records[0].commit || part.dirty !== records[0].dirty);
  return <div className="set-desktop-versions">
    {mismatch && <p className="set-err">{tr("Versions differ")}</p>}
    <table aria-label={tr("Component versions")}>
      <thead><tr><th scope="col">{tr("Component")}</th><th scope="col">Commit</th><th scope="col">{tr("Built (UTC)")}</th></tr></thead>
      <tbody>{parts.map(([id, name]) => {
        const part = versions[id];
        return <tr key={id}>
          <th scope="row">{tr(name)}</th>
          <td>{part ? <><code title={part.commit}>{part.commit.slice(0, 12)}</code>{part.dirty && <> · {tr('Modified')}</>}</> : tr('Unknown')}</td>
          <td>{part && <time dateTime={part.builtAt}>{part.builtAt.slice(0, 16).replace('T', ' ')}</time>}</td>
        </tr>;
      })}</tbody>
    </table>
  </div>;
}

type DesktopAction = 'rebuild' | 'check-update' | 'install-update';

function DesktopUpdateSection({ build, status, connected, run }: {
  build: ShellBuild; status: DesktopShellStatus; connected: boolean; run: (action: DesktopAction) => void;
}) {
  const source = build.kind === 'source' || (build.kind === undefined && build.canRebuild);
  const pending = ['checking', 'building', 'downloading', 'installing', 'restarting'].includes(status.phase);
  const action = source ? 'rebuild' : status.phase === 'available' ? 'install-update' : 'check-update';
  const label = status.phase === 'checking' ? 'Checking…'
    : status.phase === 'building' ? 'Rebuilding…'
      : status.phase === 'downloading' ? status.progress == null ? tr('Downloading…') : tr('Downloading… {n}%', { n: status.progress })
        : status.phase === 'installing' ? 'Installing…'
          : status.phase === 'restarting' ? 'Restarting…'
            : status.phase === 'available' ? 'Update and restart'
              : status.phase === 'failed' ? 'Try again'
                : source ? 'Rebuild from source' : 'Check for updates';
  const feedback = !connected && status.phase !== 'restarting' ? 'Disconnected'
    : status.phase === 'available' ? tr('Version {version} available', { version: status.version ?? '' })
      : status.phase === 'latest' ? 'Up to date'
        : status.phase === 'failed' ? status.message || (source ? 'Rebuild failed' : 'Update failed') : undefined;
  return <div className="set-f">
    <div className="set-card">
      <p className="set-hint">{build.version ? tr('Version {version}', { version: build.version }) : tr('Desktop app')}</p>
      {(source ? build.canRebuild : build.kind === 'release') && <button
        type="button" className="set-btn" style={buttonStyle} disabled={pending || !connected} aria-busy={pending}
        onClick={() => run(action)}
      >{tr(label)}</button>}
      <div role="status" hidden={!feedback} className={status.phase === 'failed' || !connected ? 'set-err' : 'set-hint'}>
        {feedback && tr(feedback)}
      </div>
      <DesktopVersions build={build} />
    </div>
  </div>;
}

function AttachedDesktopUpdateSection() {
  const [build, setBuild] = useState<ShellBuild | null>(null);
  const [status, setStatus] = useState<DesktopShellStatus>({ phase: 'idle' });
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    void listenDesktopUpdate((event) => {
      if (active) setStatus({ ...event, progress: event.progress ?? undefined });
    }).then((stop) => {
      if (active) unlisten = stop;
      else stop();
    });
    void Promise.all([invoke<ShellBuild>('desktop_info'), invoke<DesktopShellStatus | null>('update_status')])
      .then(([info, current]) => {
        if (!active) return;
        setBuild(info);
        setStatus(current ?? { phase: 'idle' });
      }).catch(() => {
        if (active) setStatus({ phase: 'failed' });
      });
    return () => { active = false; unlisten?.(); };
  }, []);
  if (!build) return <p className="set-hint" role="status">{tr(status.phase === 'failed' ? 'Desktop information unavailable' : 'Loading…')}</p>;
  const run = (action: DesktopAction) => {
    setStatus({ phase: action === 'rebuild' ? 'building' : action === 'install-update' ? 'downloading' : 'checking' });
    const request = action === 'install-update' ? installDesktopUpdate() : invoke(action === 'rebuild' ? 'rebuild' : 'check_update');
    void request.catch((error) => setStatus({ phase: 'failed', message: errorText(error, 'Update failed') }));
  };
  return <DesktopUpdateSection build={build} status={status} connected run={run} />;
}

export function DesktopInstallSection() {
  const { state, shell, connected, attached } = useDesktopInstall();
  if (shell) return <DesktopUpdateSection build={shell.build} status={shell.status} connected={connected} run={(action) => {
    if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ type: `desktop-shell-${action}` } satisfies ClientMessage));
  }} />;
  if (inTauri() && attached) return <AttachedDesktopUpdateSection />;
  if (inTauri()) return <p className="set-hint" role="status">{tr(state.phase === 'failed' ? 'Disconnected' : 'Loading…')}</p>;
  return <div className="set-f" data-desktop-install={state.phase}>
    <div className="set-card" aria-live="polite" aria-atomic="true">
      {state.phase !== 'unavailable' && <InstallButton state={state} />}
      <InstallFeedback state={state} />
    </div>
  </div>;
}

export function DesktopInstallNotice() {
  const { state, dismissed, dismissing } = useDesktopInstall(!inTauri());
  const updateVisible = useUpdate((s) => updateNoticeKind(s) !== null);
  const [offered, setOffered] = useState(false);
  const notice = useLayoutVars<HTMLElement>();
  useEffect(() => {
    if (state.phase === 'ready' && !dismissed) setOffered(true);
  }, [state.phase, dismissed]);
  const visible = !inTauri() && !dismissed && offered && !updateVisible;
  if (!visible) return null;
  return <aside ref={notice} className="stale" aria-label={tr("Desktop app")} data-desktop-notice onKeyDown={(event) => {
    if (event.key !== 'Escape' || event.defaultPrevented || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    dismiss();
  }} style={{
    left: 'auto', top: 'auto', right: 20, bottom: 'calc(var(--ch,54px) + var(--gap) * 2 + 40px)', transform: 'none', zIndex: 2,
    width: 360, maxWidth: 'calc(100vw - 40px)', alignItems: 'stretch', flexDirection: 'column', padding: 14,
  }}>
    <p style={{ margin: 0 }}>{tr("Install tarcsweb as a desktop app. It stays available in Settings.")}</p>
    <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }} aria-live="polite" aria-atomic="true">
      {state.phase !== 'unavailable' && <InstallButton state={state} notice />}
      <button type="button" disabled={dismissing} onClick={dismiss}>{tr(dismissing ? 'Saving…' : 'Not now')}</button>
      <InstallFeedback state={state} />
    </div>
  </aside>;
}
